//! Record the live goggles feed to local storage (the SD card), independent
//! of HDMI output and the USB-drive video browser. Four ways to capture,
//! all keeping the H.264 the live decoder already receives, with no
//! re-encoding, as an MP4 (`mp4.rs`; the raw Annex-B stream is only what a
//! manual recording writes while it runs, so a cut power loses nothing, and
//! what stays when no MP4 can be made of a recording):
//! an explicit start/stop recording, an always-on ~30 s ring buffer saved
//! on demand or automatically when the feed drops (like the goggles' own
//! instant-replay), and auto-recording a whole flight (buffered in RAM,
//! under the runtime tmpfs, while the feed is live; written to the SD card,
//! keeping the 5 most recent, as soon as the feed drops).
use crate::sync::LockExt;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    fs::{self, File},
    io::{Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Recording stops (and a new one refuses to start) below this much free
/// space, so the filesystem never actually fills up.
pub const MIN_FREE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const BUFFER_DURATION: Duration = Duration::from_secs(30);
/// Bound the ring buffer in bytes too, in case frames arrive far faster than
/// expected; generous for any realistic goggles bitrate over 30 seconds.
const BUFFER_MAX_BYTES: usize = 64 * 1024 * 1024;
/// How many auto-recorded flights to keep on the SD card; the oldest is
/// deleted once a new one is saved beyond this count.
const MAX_FLIGHTS: usize = 5;
/// How many crash-buffer clips to keep; a much smaller rotation than
/// flights since these are just a safety net, not the whole recording.
const MAX_CRASH_CLIPS: usize = 3;
/// Replays are saved as clips of their own and only the newest few are kept.
const MAX_REPLAY_CLIPS: usize = 2;
/// How far back the camera's frame rate is looked at.
const FPS_WINDOW: Duration = Duration::from_secs(30);
/// A flight part also ends after this long (at the next keyframe header), so
/// cutting the power without a shutdown loses about this much of a flight at
/// most, not up to a quarter gigabyte.
const PART_MAX_AGE: Duration = Duration::from_secs(60);
/// The most that is held back for the next part while the tick has not yet
/// switched over (it runs about once a second).
const CARRY_MAX_BYTES: usize = 32 * 1024 * 1024;

struct Active {
    file: File,
    dir: PathBuf,
    name: String,
    started: Instant,
    bytes: u64,
}
/// A flight (or one part of a long one) currently being buffered in RAM
/// (tmpfs), not yet on the SD card.
///
/// The tmpfs is a fraction of the Pi's RAM and also holds mpv's socket, the
/// thumbnails and GStreamer's registry, while a flight can easily be a
/// gigabyte: so a part ends at `cap` bytes, is saved on its own, and the
/// flight goes on in the next part (`flight-<stamp>-2.h264`, ...).
struct AutoRecording {
    file: File,
    tmp_path: PathBuf,
    /// The start of the flight (its first part), shared by all its parts.
    stamp: u128,
    part: u32,
    bytes: u64,
    /// How much of `bytes` is parameter sets put in front of the part (a part
    /// that holds nothing but those is not saved).
    head: u64,
    cap: u64,
    /// When this part began, and how long it may last.
    started: Instant,
    max_age: Duration,
    /// The part is due to end: what arrives from the next keyframe header on
    /// is held back here and becomes the start of the next part.
    due: bool,
    carry: Vec<u8>,
    /// A write failed (the tmpfs is full): the part is saved as far as it
    /// got and the next one is started.
    failed: bool,
}
#[derive(Default)]
struct Buffer {
    entries: VecDeque<(Instant, Vec<u8>)>,
    bytes: usize,
}
impl Buffer {
    fn push(&mut self, nal: &[u8]) {
        self.entries.push_back((Instant::now(), nal.to_vec()));
        self.bytes += nal.len();
        let cutoff = Instant::now() - BUFFER_DURATION;
        while self
            .entries
            .front()
            .is_some_and(|(t, _)| *t < cutoff || self.bytes > BUFFER_MAX_BYTES)
        {
            let (_, old) = self.entries.pop_front().unwrap();
            self.bytes -= old.len();
        }
    }
    /// Bytes from the first SPS onward, so playback can start cleanly; `None`
    /// if nothing has arrived yet or no SPS is within the buffered window.
    fn snapshot(&self) -> Option<Vec<u8>> {
        let start = self
            .entries
            .iter()
            .position(|(_, n)| n.get(3).map(|b| b & 31) == Some(7))?;
        let mut out = Vec::new();
        for (_, n) in self.entries.iter().skip(start) {
            out.extend_from_slice(n);
        }
        Some(out)
    }
}

#[derive(Default)]
struct Inner {
    active: Option<Active>,
    buffer: Buffer,
    auto: Option<AutoRecording>,
    /// Whether live input was flowing as of the last `crash_tick` call, to
    /// detect the drop that should trigger an auto-save.
    crash_was_live: bool,
    /// Replaces the part size derived from the free tmpfs space (tests).
    cap_override: Option<u64>,
    /// The newest SPS and PPS of the live stream (with start codes), kept while
    /// the picture is there: a recording or a part of a flight that does not
    /// begin with them gets them in front.
    sps: Vec<u8>,
    pps: Vec<u8>,
}
impl Inner {
    fn parameter_sets(&self) -> Vec<u8> {
        let mut both = self.sps.clone();
        both.extend(&self.pps);
        both
    }
}

#[derive(Clone)]
pub struct Controller {
    inner: Arc<Mutex<Inner>>,
    /// Saves to the SD card or a USB drive run on their own threads: a flight
    /// is hundreds of MB, and copying it must neither stall the video loop
    /// nor hold the lock that `feed` and the status request need.
    saving: Arc<Mutex<Vec<JoinHandle<()>>>>,
    /// Under the runtime directory (tmpfs): gone on every reboot or power
    /// loss, so cached thumbnails never accumulate on the SD card.
    thumb_dir: PathBuf,
    /// Counts the flights and crash clips that have reached the card in full
    /// (not the parts of a flight that goes on): the beeper plays a "saved"
    /// tone for each one, so the pilot knows when it is safe to pull the plug.
    saved: Arc<AtomicU32>,
    /// Saves that have started and not finished: the "saved" tone waits until
    /// there are none, so it never sounds while a copy is still running.
    pending: Arc<AtomicU32>,
    /// The camera's frame rate as measured while the picture arrives (one
    /// sample a second, the last 30 s), written beside every recording: a raw
    /// `.h264` file carries no timing the goggles can be trusted on, and the
    /// MP4 made from it needs one.
    fps: Arc<Mutex<VecDeque<(Instant, f64)>>>,
}
impl Controller {
    pub fn new(thumb_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&thumb_dir);
        Self {
            inner: Arc::new(Mutex::new(Inner::default())),
            saving: Arc::new(Mutex::new(Vec::new())),
            thumb_dir,
            saved: Arc::new(AtomicU32::new(0)),
            pending: Arc::new(AtomicU32::new(0)),
            fps: Arc::new(Mutex::new(VecDeque::new())),
        }
    }
    /// How many saves are running (see `pending`).
    pub fn pending_counter(&self) -> Arc<AtomicU32> {
        self.pending.clone()
    }
    /// One more measurement of the camera's frame rate (frames per second
    /// over the last second of live picture).
    pub fn note_fps(&self, measured: f64) {
        if !(1.0..=500.0).contains(&measured) {
            return;
        }
        let now = Instant::now();
        let mut window = self.fps.lock_ok();
        window.push_back((now, measured));
        while window.len() > 60
            || window
                .front()
                .is_some_and(|(at, _)| now.duration_since(*at) > FPS_WINDOW)
        {
            window.pop_front();
        }
    }
    /// The frame rate to write beside a recording being made now: the median
    /// of the last 30 seconds' samples, so a partial first second, a link that
    /// breaks up before a crash or a change of the camera's mode does not
    /// drag it off.
    fn current_fps(&self) -> Option<f64> {
        let now = Instant::now();
        let mut samples: Vec<f64> = self
            .fps
            .lock_ok()
            .iter()
            .filter(|(at, _)| now.duration_since(*at) <= FPS_WINDOW)
            .map(|(_, f)| *f)
            .collect();
        if samples.is_empty() {
            return None;
        }
        samples.sort_by(f64::total_cmp);
        let mid = samples.len() / 2;
        let median = if samples.len() % 2 == 1 {
            samples[mid]
        } else {
            (samples[mid - 1] + samples[mid]) / 2.0
        };
        Some(snap_fps(median))
    }
    /// The counter behind the "saved" tone (see `saved`).
    pub fn saved_counter(&self) -> Arc<AtomicU32> {
        self.saved.clone()
    }
    fn save_in_background(&self, job: impl FnOnce() + Send + 'static) {
        struct Done(Arc<AtomicU32>);
        impl Drop for Done {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::AcqRel);
            }
        }
        self.pending.fetch_add(1, Ordering::AcqRel);
        let done = Done(self.pending.clone());
        let handle = std::thread::spawn(move || {
            let _done = done;
            job();
        });
        let mut saving = self
            .saving
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        saving.retain(|h| !h.is_finished());
        saving.push(handle);
    }
    /// Waits until every save started so far has finished (at shutdown, so
    /// the service is not stopped half way through copying a flight).
    pub fn wait_for_saves(&self) {
        let handles: Vec<_> = self
            .saving
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .drain(..)
            .collect();
        for handle in handles {
            let _ = handle.join();
        }
    }
    /// Start a new continuous recording. Fails without creating a file if
    /// there is already too little free space.
    pub fn start(&self, dir: &Path) -> anyhow::Result<Value> {
        fs::create_dir_all(dir)?;
        if free_bytes(dir).is_some_and(|f| f < MIN_FREE_BYTES) {
            anyhow::bail!("Less than 2 GiB free; free up space before recording");
        }
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let name = format!("recording-{stamp}.h264");
        let mut file = File::create(dir.join(&name))?;
        write_fps(&dir.join(&name), self.current_fps());
        let mut inner = self.inner.lock_ok();
        // Started in the middle of a stream: the parameter sets first, or the
        // recording could not be made into an MP4.
        let params = inner.parameter_sets();
        let bytes = if !params.is_empty() && file.write_all(&params).is_ok() {
            params.len() as u64
        } else {
            0
        };
        inner.active = Some(Active {
            file,
            dir: dir.to_path_buf(),
            name: name.clone(),
            started: Instant::now(),
            bytes,
        });
        Ok(json!({"recording":true,"name":name}))
    }
    /// Stop the active recording, if any, and report how big it ended up.
    pub fn stop(&self) -> Option<Value> {
        let Active {
            file,
            dir,
            name,
            started,
            bytes,
        } = self.inner.lock_ok().active.take()?;
        drop(file);
        let raw = dir.join(&name);
        // The rate as it is now, after the picture has been measured for a while.
        write_fps(&raw, self.current_fps());
        // The raw stream is what survives a cut power while recording; once
        // stopped it becomes the MP4 (a long one takes a while: not here).
        self.save_in_background(move || make_mp4_in_place(&raw));
        Some(json!({
            "name": name,
            "bytes": bytes,
            "seconds": started.elapsed().as_secs(),
        }))
    }
    pub fn status(&self) -> Value {
        match &self.inner.lock_ok().active {
            Some(a) => json!({
                "recording": true,
                "name": a.name,
                "bytes": a.bytes,
                "seconds": a.started.elapsed().as_secs(),
            }),
            None => json!({"recording": false}),
        }
    }
    /// Feed one NAL unit from the live goggles stream: always into the
    /// rolling buffer, and into the active recording file if there is one.
    pub fn feed(&self, nal: &[u8]) {
        let mut inner = self.inner.lock_ok();
        inner.buffer.push(nal);
        match nal.get(3).map(|b| b & 31) {
            Some(7) => inner.sps = nal.to_vec(),
            Some(8) => inner.pps = nal.to_vec(),
            _ => {}
        }
        if let Some(active) = &mut inner.active
            && active.file.write_all(nal).is_ok()
        {
            active.bytes += nal.len() as u64;
        }
        if let Some(auto) = &mut inner.auto
            && !auto.failed
        {
            if !auto.due && auto.started.elapsed() >= auto.max_age && is_sps(nal) {
                auto.due = true;
            }
            if auto.due {
                if auto.carry.len() < CARRY_MAX_BYTES {
                    auto.carry.extend_from_slice(nal);
                }
            } else {
                match auto.file.write_all(nal) {
                    Ok(()) => auto.bytes += nal.len() as u64,
                    Err(_) => auto.failed = true,
                }
            }
        }
    }
    /// Keep auto-recording in sync with whether live input is currently
    /// flowing, when the `auto_record` setting is on: starts buffering a
    /// flight in `tmp_dir` (tmpfs) when input appears, and saves it to
    /// `sd_dir` (pruned to the most recent `MAX_FLIGHTS`) as soon as input
    /// stops. A part that has grown to its size limit is saved meanwhile and
    /// the flight goes on in a new one. Cheap to call every tick either way;
    /// the saving itself runs on another thread (see `wait_for_saves`).
    /// Returns something the owner should be told, if there is.
    pub fn auto_tick(
        &self,
        tmp_dir: &Path,
        sd_dir: &Path,
        enabled: bool,
        input_live: bool,
    ) -> Option<String> {
        let mut message = None;
        let finished = {
            let mut inner = self.inner.lock_ok();
            let mut finished: Vec<(AutoRecording, bool)> = Vec::new();
            if !input_live {
                inner.sps.clear();
                inner.pps.clear();
            }
            if !enabled || !input_live {
                if let Some(mut last) = inner.auto.take() {
                    flush_carry(&mut last);
                    finished.push((last, true));
                }
            } else {
                if inner
                    .auto
                    .as_ref()
                    .is_some_and(|a| a.failed || a.due || a.bytes >= a.cap)
                {
                    let mut old = inner.auto.take().unwrap();
                    if old.failed {
                        message = Some(
                            "Flight recording: the temporary memory is full or not writable; \
                             the flight is saved in parts"
                                .to_owned(),
                        );
                    }
                    inner.auto = start_auto_recording(
                        tmp_dir,
                        Some((old.stamp, old.part + 1)),
                        inner.cap_override,
                    )
                    .ok();
                    // What arrived since the part was due starts the next one;
                    // without a next part it goes on the end of this one.
                    let params = inner.parameter_sets();
                    match inner.auto.as_mut() {
                        Some(next) => {
                            let carry = std::mem::take(&mut old.carry);
                            // A part that begins with a keyframe header stands on
                            // its own; one cut by size gets the parameter sets.
                            let in_front = if is_sps(&carry) { Vec::new() } else { params };
                            let mut head = in_front.clone();
                            head.extend(&carry);
                            if !head.is_empty() {
                                match next.file.write_all(&head) {
                                    Ok(()) => {
                                        next.bytes += head.len() as u64;
                                        next.head = in_front.len() as u64;
                                    }
                                    Err(_) => next.failed = true,
                                }
                            }
                        }
                        None => flush_carry(&mut old),
                    }
                    finished.push((old, false));
                }
                if inner.auto.is_none()
                    && let Ok(auto) = start_auto_recording(tmp_dir, None, inner.cap_override)
                {
                    inner.auto = Some(auto);
                }
            }
            finished
        };
        for (auto, end_of_flight) in finished {
            let sd_dir = sd_dir.to_path_buf();
            let saved = self.saved.clone();
            let fps = self.current_fps();
            self.save_in_background(move || {
                if finalize_flight(auto, &sd_dir, fps) && end_of_flight {
                    saved.fetch_add(1, Ordering::Relaxed);
                }
            });
        }
        message
    }
    /// Keep the crash buffer in sync with live input, when the
    /// `crash_buffer` setting is on. The ~30 s ring buffer itself always
    /// runs regardless of this setting (it also backs the manual "save last
    /// 30 seconds" button); this only decides whether a drop in live input
    /// auto-saves it, like the goggles' own instant-replay, keeping the
    /// most recent `MAX_CRASH_CLIPS`. Cheap to call every tick either way.
    pub fn crash_tick(&self, dir: &Path, enabled: bool, input_live: bool) {
        let snapshot = {
            let mut inner = self.inner.lock_ok();
            let just_dropped = enabled && inner.crash_was_live && !input_live;
            inner.crash_was_live = input_live;
            just_dropped.then(|| inner.buffer.snapshot()).flatten()
        };
        if let Some(bytes) = snapshot {
            let dir = dir.to_path_buf();
            let saved = self.saved.clone();
            let fps = self.current_fps();
            self.save_in_background(move || {
                if save_crash_clip(&dir, &bytes, fps).is_ok() {
                    saved.fetch_add(1, Ordering::Relaxed);
                }
            });
        }
    }
    /// Check free space while a recording is active; stop it and return a
    /// human-readable reason if it just dropped below the minimum. A no-op,
    /// cheap to call every tick, while nothing is recording.
    pub fn enforce_space(&self, dir: &Path) -> Option<String> {
        self.inner.lock_ok().active.as_ref()?;
        if free_bytes(dir).is_some_and(|f| f >= MIN_FREE_BYTES) {
            return None;
        }
        let stopped = self.stop()?;
        Some(format!(
            "Recording stopped: less than 2 GiB free ({})",
            stopped["name"].as_str().unwrap_or("recording")
        ))
    }
    /// Save whatever is currently in the ~30 s ring buffer as its own file.
    pub fn save_buffer(&self, dir: &Path) -> anyhow::Result<Value> {
        self.save_clip(dir, "clip-")
    }
    /// The same for a replay on the screen: a clip of its own that is pruned
    /// (the newest few are kept), so replays never pile up on the card.
    pub fn save_replay(&self, dir: &Path) -> anyhow::Result<Value> {
        let saved = self.save_clip(dir, "replay-")?;
        prune_by_prefix(dir, "replay-", MAX_REPLAY_CLIPS);
        Ok(saved)
    }
    fn save_clip(&self, dir: &Path, prefix: &str) -> anyhow::Result<Value> {
        fs::create_dir_all(dir)?;
        if free_bytes(dir).is_some_and(|f| f < MIN_FREE_BYTES) {
            anyhow::bail!("Less than 2 GiB free; free up space first");
        }
        let bytes = {
            let inner = self.inner.lock_ok();
            inner
                .buffer
                .snapshot()
                .ok_or_else(|| anyhow::anyhow!("Nothing recent to save yet"))?
        };
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let name = save_clip_bytes(dir, &format!("{prefix}{stamp}"), &bytes, self.current_fps())?;
        Ok(json!({"name":name,"bytes":bytes.len()}))
    }
    /// List recordings, clips and saved flights in `dir`, generating any
    /// thumbnail missing from the cache along the way (so the first list
    /// after a new file appears is slower than later ones).
    pub fn list(&self, dir: &Path) -> Vec<Value> {
        let mut entries: Vec<_> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                if !valid_name(&name) {
                    return None;
                }
                let meta = e.metadata().ok()?;
                let modified = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs());
                let thumb = self.thumb_dir.join(format!("{name}.jpg"));
                let marker = self.thumb_dir.join(format!("{name}.failed"));
                let thumbnail = if thumb.exists() {
                    true
                } else if failed_at_size(&marker, meta.len()) {
                    // Tried already: a file mpv cannot open would otherwise cost
                    // up to 20 s on every single list request.
                    false
                } else {
                    let made = crate::storage::ensure_thumbnail(&e.path(), &thumb);
                    if !made {
                        let _ = fs::write(&marker, meta.len().to_string());
                    }
                    made
                };
                Some(json!({"name":name,"size":meta.len(),"modified":modified,"thumbnail":thumbnail}))
            })
            .collect();
        entries.sort_by(|a, b| b["modified"].as_u64().cmp(&a["modified"].as_u64()));
        entries
    }
    /// The cached thumbnail for a recording, if one has been generated.
    pub fn thumbnail(&self, name: &str) -> Option<PathBuf> {
        let path = valid_name(name).then(|| self.thumb_dir.join(format!("{name}.jpg")))?;
        path.exists().then_some(path)
    }
}

/// What was held back for a next part that does not come (the flight ended,
/// auto-record was switched off, no scratch file could be made) goes on the end
/// of this part: nothing that arrived is dropped.
fn flush_carry(auto: &mut AutoRecording) {
    if auto.failed || auto.carry.is_empty() {
        return;
    }
    let carry = std::mem::take(&mut auto.carry);
    match auto.file.write_all(&carry) {
        Ok(()) => auto.bytes += carry.len() as u64,
        Err(_) => auto.failed = true,
    }
}
/// Whether this NAL unit is a sequence parameter set, which every keyframe is
/// preceded by (the same test `Buffer::snapshot` uses).
fn is_sps(nal: &[u8]) -> bool {
    nal.get(3).map(|b| b & 31) == Some(7)
}
/// How much of the free tmpfs space one part may take: a third, so the part
/// being written and one still being copied away both fit with room to spare.
fn part_cap(dir: &Path) -> u64 {
    const MIB: u64 = 1024 * 1024;
    free_bytes(dir).map_or(64 * MIB, |free| (free / 3).clamp(8 * MIB, 256 * MIB))
}
/// Create a new tmpfs scratch file: for a flight about to start, or (`next`:
/// the flight's stamp and the part number) for its next part.
fn start_auto_recording(
    tmp_dir: &Path,
    next: Option<(u128, u32)>,
    cap_override: Option<u64>,
) -> std::io::Result<AutoRecording> {
    fs::create_dir_all(tmp_dir)?;
    let (stamp, part) = next.unwrap_or_else(|| {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        (stamp, 1)
    });
    let name = if part == 1 {
        format!("flight-{stamp}.h264")
    } else {
        format!("flight-{stamp}-{part}.h264")
    };
    let tmp_path = tmp_dir.join(name);
    let file = File::create(&tmp_path)?;
    Ok(AutoRecording {
        file,
        tmp_path,
        stamp,
        part,
        bytes: 0,
        head: 0,
        cap: cap_override.unwrap_or_else(|| part_cap(tmp_dir)),
        started: Instant::now(),
        max_age: PART_MAX_AGE,
        due: false,
        carry: Vec::new(),
        failed: false,
    })
}
/// Copy a finished flight (part) from the tmpfs scratch file to the SD card
/// and prune older flights beyond `MAX_FLIGHTS`; always removes the scratch
/// file, whether or not the copy succeeded. The copy goes to a name that is
/// not a recording until it is complete, so a copy that is cut short (the
/// power, a service stop) never looks like a finished file.
fn finalize_flight(auto: AutoRecording, sd_dir: &Path, fps: Option<f64>) -> bool {
    let AutoRecording {
        file,
        tmp_path,
        head,
        ..
    } = auto;
    drop(file);
    let name = tmp_path
        .file_name()
        .map(PathBuf::from)
        .filter(|_| fs::metadata(&tmp_path).is_ok_and(|m| m.len() > head));
    let mut saved = false;
    if let Some(name) = name
        && fs::create_dir_all(sd_dir).is_ok()
    {
        let dest = sd_dir.join(&name);
        // An MP4 of the part; the raw stream only when none can be made.
        let made = match write_mp4_file(&tmp_path, &dest.with_extension("mp4"), fps) {
            Ok(()) => true,
            Err(e) => {
                eprintln!("Recording: no MP4 of {name:?} ({e:#}); kept as the raw stream");
                copy_raw(&tmp_path, &dest, fps)
            }
        };
        if made {
            prune_flights(sd_dir);
            saved = true;
        }
    }
    let _ = fs::remove_file(&tmp_path);
    saved
}
/// The raw stream copied to the card as it is. Written out to the card before
/// it gets its final name, so a power cut right after never leaves a short
/// file that looks finished.
fn copy_raw(from: &Path, dest: &Path, fps: Option<f64>) -> bool {
    write_fps(dest, fps);
    let mut unfinished = dest.as_os_str().to_owned();
    unfinished.push(".part");
    let unfinished = PathBuf::from(unfinished);
    if fs::copy(from, &unfinished).is_ok()
        && File::open(&unfinished).and_then(|f| f.sync_all()).is_ok()
        && fs::rename(&unfinished, dest).is_ok()
    {
        if let Some(dir) = dest.parent() {
            let _ = File::open(dir).and_then(|d| d.sync_all());
        }
        true
    } else {
        let _ = fs::remove_file(&unfinished);
        let _ = fs::remove_file(fps_path(dest));
        false
    }
}
/// Writes the MP4 of the raw recording `raw` to `dest`, under a name that is
/// no recording until the file is complete and on the card. `fps`: the
/// camera's measured rate, else 30.
fn write_mp4_file(raw: &Path, dest: &Path, fps: Option<f64>) -> anyhow::Result<()> {
    let mut unfinished = dest.as_os_str().to_owned();
    unfinished.push(".part");
    let unfinished = PathBuf::from(unfinished);
    let made = (|| {
        let mut out = std::io::BufWriter::with_capacity(1 << 20, File::create(&unfinished)?);
        crate::mp4::write_mp4(raw, &mut out, fps.unwrap_or(DEFAULT_FPS))?;
        out.flush()?;
        out.get_ref().sync_all()?;
        fs::rename(&unfinished, dest)?;
        anyhow::Ok(())
    })();
    match &made {
        Ok(()) => {
            if let Some(dir) = dest.parent() {
                let _ = File::open(dir).and_then(|d| d.sync_all());
            }
        }
        Err(_) => {
            let _ = fs::remove_file(&unfinished);
        }
    }
    made
}
/// A stopped recording becomes an MP4 next to it, and the raw file goes once
/// the MP4 is complete. Whatever cannot be done leaves the raw file as it is.
fn make_mp4_in_place(raw: &Path) {
    let size = fs::metadata(raw).map_or(0, |m| m.len());
    let dir = raw.parent().unwrap_or(Path::new("."));
    if free_bytes(dir).is_some_and(|free| free < size + MIN_FREE_BYTES) {
        eprintln!("Recording: too little room for an MP4 of {raw:?}; kept as the raw stream");
        return;
    }
    match write_mp4_file(raw, &raw.with_extension("mp4"), read_fps(raw)) {
        Ok(()) => remove_media(raw),
        Err(e) => eprintln!("Recording: no MP4 of {raw:?} ({e:#}); kept as the raw stream"),
    }
}
/// Saves a clip held in memory as `<stem>.mp4`, or as the raw stream
/// `<stem>.h264` when no MP4 can be made of it; returns the file's name.
fn save_clip_bytes(
    dir: &Path,
    stem: &str,
    bytes: &[u8],
    fps: Option<f64>,
) -> anyhow::Result<String> {
    let raw = dir.join(format!("{stem}.h264"));
    // `.raw` makes it no recording while it is only the source of the MP4.
    let mut source = raw.as_os_str().to_owned();
    source.push(".raw");
    let source = PathBuf::from(source);
    fs::write(&source, bytes)?;
    let mp4 = raw.with_extension("mp4");
    let made = write_mp4_file(&source, &mp4, fps);
    let _ = fs::remove_file(&source);
    match made {
        Ok(()) => Ok(format!("{stem}.mp4")),
        Err(e) => {
            eprintln!("Recording: no MP4 of {stem} ({e:#}); kept as the raw stream");
            // The note first: when the clip shows, its frame rate is already there.
            write_fps(&raw, fps);
            crate::settings::atomic_write(&raw, bytes)?;
            Ok(format!("{stem}.h264"))
        }
    }
}
/// Keeps the files of the `MAX_FLIGHTS` most recent flights (all parts of a
/// flight count as one) and deletes the rest.
fn prune_flights(dir: &Path) {
    let mut flights: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(rest) = name.strip_prefix("flight-").filter(|_| is_media(&name)) else {
            continue;
        };
        let stamp = rest.split(['-', '.']).next().unwrap_or_default();
        flights.entry(stamp.to_owned()).or_default().push(name);
    }
    // Nanosecond stamps sort chronologically as strings.
    for stamp in flights.keys().rev().skip(MAX_FLIGHTS) {
        for name in &flights[stamp] {
            remove_media(&dir.join(name));
        }
    }
}

/// Save a crash-buffer snapshot as its own file and prune older ones beyond
/// `MAX_CRASH_CLIPS`.
fn save_crash_clip(dir: &Path, bytes: &[u8], fps: Option<f64>) -> anyhow::Result<()> {
    fs::create_dir_all(dir)?;
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    save_clip_bytes(dir, &format!("crash-{stamp}"), bytes, fps)?;
    prune_by_prefix(dir, "crash-", MAX_CRASH_CLIPS);
    Ok(())
}

/// Delete the oldest files in `dir` whose name starts with `prefix`, beyond
/// the most recent `keep`. Nanosecond timestamps in the name sort
/// chronologically as strings.
fn prune_by_prefix(dir: &Path, prefix: &str, keep: usize) {
    let mut names: Vec<String> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            // Only the recordings: the frame-rate notes beside them go with them.
            (name.starts_with(prefix) && is_media(&name)).then_some(name)
        })
        .collect();
    names.sort();
    for old in names.iter().rev().skip(keep) {
        remove_media(&dir.join(old));
    }
}

/// What the console shows about where recordings go: free room, what the
/// recordings already take, and the rules that make room (so storage is not
/// invisible until it is full).
pub fn storage_info(dir: &Path, on_usb: bool) -> Value {
    // The directory may not exist yet (first recording): ask its nearest parent.
    let free = dir.ancestors().find(|p| p.exists()).and_then(free_bytes);
    let used: u64 = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| valid_name(&e.file_name().to_string_lossy()))
        .filter_map(|e| e.metadata().ok())
        .map(|m| m.len())
        .sum();
    json!({
        "target": if on_usb { "usb" } else { "sd" },
        "free_bytes": free,
        "min_free_bytes": MIN_FREE_BYTES,
        "recordings_bytes": used,
        "keep_flights": MAX_FLIGHTS,
        "keep_crash_clips": MAX_CRASH_CLIPS,
    })
}

fn free_bytes(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c_path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    Some(stat.f_bavail as u64 * stat.f_frsize as u64)
}

/// A thumbnail attempt that failed is remembered with the file's size at the
/// time: a file that is still being written (or was replaced) is tried again
/// once its size differs.
fn failed_at_size(marker: &Path, size: u64) -> bool {
    fs::read_to_string(marker)
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        == Some(size)
}
/// A recording is an MP4, or the raw stream (a recording that was cut short
/// by a power loss, one no MP4 could be made of, one from before 0.3.54).
fn is_media(name: &str) -> bool {
    name.ends_with(".mp4") || name.ends_with(".h264")
}
pub fn valid_name(name: &str) -> bool {
    (name.starts_with("recording-")
        || name.starts_with("clip-")
        || name.starts_with("replay-")
        || name.starts_with("flight-")
        || name.starts_with("crash-"))
        && is_media(name)
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
}
pub fn remove(dir: &Path, name: &str) -> anyhow::Result<()> {
    anyhow::ensure!(valid_name(name), "Invalid recording name");
    fs::remove_file(dir.join(name))?;
    let _ = fs::remove_file(fps_path(&dir.join(name)));
    Ok(())
}
/// Removes a recording and the frame-rate note beside it.
fn remove_media(path: &Path) {
    let _ = fs::remove_file(path);
    let _ = fs::remove_file(fps_path(path));
}

/// Where a recording's measured frame rate is written (`clip-1.h264` ->
/// `clip-1.fps`; not a recording name, so listings never show it).
fn fps_path(media: &Path) -> PathBuf {
    media.with_extension("fps")
}
fn write_fps(media: &Path, fps: Option<f64>) {
    if let Some(fps) = fps {
        let _ = crate::settings::atomic_write(&fps_path(media), format!("{fps}\n").as_bytes());
    }
}
fn read_fps(media: &Path) -> Option<f64> {
    fs::read_to_string(fps_path(media))
        .ok()?
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|f| (1.0..=500.0).contains(f))
}
/// What a recording without a measured rate is taken to run at: 30, the rate
/// the goggles' own stream names, right for most of them.
const DEFAULT_FPS: f64 = 30.0;

/// The rate to play a raw `.h264` recording at: the stream holds no timing and
/// mpv would guess 25. `None` for any other file.
pub fn raw_fps(path: &Path) -> Option<f64> {
    (path.extension()? == "h264").then(|| read_fps(path).unwrap_or(DEFAULT_FPS))
}

/// Length of a raw recording in seconds. mpv cannot tell (no timing in the
/// stream), and the seek bar needs it. Counted once per file; shortcut: a file
/// still being written keeps its first count, play it again to refresh.
pub fn raw_duration(path: &Path) -> Option<f64> {
    static COUNTED: Mutex<Option<(PathBuf, f64)>> = Mutex::new(None);
    let fps = raw_fps(path)?;
    let mut counted = COUNTED.lock_ok();
    if let Some((p, seconds)) = counted.as_ref()
        && p == path
    {
        return Some(*seconds);
    }
    let seconds = crate::mp4::picture_count(path).ok()? as f64 / fps;
    *counted = Some((path.to_owned(), seconds));
    Some(seconds)
}

/// A measured rate of 59.7 or 30.2 is the camera's 60 or 30: snap to the
/// usual rates when within 2.5 %, otherwise keep two decimals.
fn snap_fps(measured: f64) -> f64 {
    const USUAL: [f64; 9] = [24.0, 25.0, 30.0, 48.0, 50.0, 60.0, 90.0, 100.0, 120.0];
    USUAL
        .iter()
        .find(|u| (measured - **u).abs() <= **u * 0.025)
        .copied()
        .unwrap_or((measured * 100.0).round() / 100.0)
}

/// Makes an MP4 of the recording `name` in `dir` and hands it back as an open
/// file whose name is already gone from the disk (it vanishes with the last
/// reader), with the name to offer for the download. Blocking, seconds for a
/// long flight.
pub fn to_mp4(dir: &Path, name: &str) -> anyhow::Result<(File, String)> {
    anyhow::ensure!(valid_name(name), "Invalid recording name");
    let input = dir.join(name);
    if name.ends_with(".mp4") {
        return Ok((File::open(&input)?, name.to_owned()));
    }
    let size = fs::metadata(&input)?.len();
    // The MP4 is about as big as the recording, next to it (a flight is far
    // more than the tmpfs can hold).
    // It lives as long as the download does: leave the reserve alone.
    if free_bytes(dir).is_some_and(|free| free < size + MIN_FREE_BYTES) {
        anyhow::bail!("Not enough free space on the drive to make the MP4");
    }
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let path = dir.join(format!(".convert-{stamp}.mp4"));
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)?;
    // Gone from the directory before a byte is written: a crash or a power
    // cut in the middle leaves nothing behind, the open handle keeps the data.
    let _ = fs::remove_file(&path);
    let mut out = std::io::BufWriter::with_capacity(1 << 20, &file);
    crate::mp4::write_mp4(&input, &mut out, read_fps(&input).unwrap_or(DEFAULT_FPS))?;
    out.flush()?;
    drop(out);
    (&file).seek(SeekFrom::Start(0))?;
    let stem = name.trim_end_matches(".h264");
    Ok((file, format!("{stem}.mp4")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ungoggled-recording-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        dir
    }
    fn test_controller(label: &str) -> (Controller, PathBuf) {
        let thumbs = scratch(&format!("{label}-thumbs"));
        (Controller::new(thumbs), scratch(label))
    }

    #[test]
    fn rejects_unsafe_or_unrecognized_names() {
        assert!(valid_name("recording-123.h264"));
        assert!(valid_name("clip-456.h264"));
        assert!(valid_name("flight-789.h264"));
        assert!(valid_name("crash-321.h264"));
        assert!(!valid_name("../etc/passwd"));
        assert!(valid_name("recording-123.mp4"));
        assert!(valid_name("flight-789-2.mp4"));
        assert!(!valid_name("recording-123.mp4.part"));
        assert!(!valid_name("recording-123.h264.raw"));
        assert!(!valid_name("other-123.h264"));
        assert!(!valid_name("other-123.mp4"));
    }

    #[test]
    fn records_and_stops_on_demand() {
        let (c, dir) = test_controller("start-stop");
        assert!(!c.status()["recording"].as_bool().unwrap());
        c.start(&dir).unwrap();
        assert!(c.status()["recording"].as_bool().unwrap());
        c.feed(&[0, 0, 1, 0x67, 1, 2, 3]);
        c.feed(&[0, 0, 1, 0x65, 4, 5]);
        let summary = c.stop().unwrap();
        // Not a stream an MP4 can be made of: it stays as it was written.
        c.wait_for_saves();
        assert_eq!(summary["bytes"], 13);
        assert!(!c.status()["recording"].as_bool().unwrap());
        let name = summary["name"].as_str().unwrap();
        assert_eq!(
            fs::read(dir.join(name)).unwrap(),
            [0, 0, 1, 0x67, 1, 2, 3, 0, 0, 1, 0x65, 4, 5]
        );
        let listed = c.list(&dir);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0]["name"], name);
        remove(&dir, name).unwrap();
        assert!(c.list(&dir).is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn buffer_snapshot_starts_at_the_first_sps() {
        let (c, dir) = test_controller("buffer");
        // A stray slice before any SPS must not appear in the saved clip.
        c.feed(&[0, 0, 1, 0x65, 0xaa]);
        c.feed(&[0, 0, 1, 0x67, 1, 2]);
        c.feed(&[0, 0, 1, 0x68, 3]);
        c.feed(&[0, 0, 1, 0x65, 4]);
        let saved = c.save_buffer(&dir).unwrap();
        let name = saved["name"].as_str().unwrap().to_owned();
        let bytes = fs::read(dir.join(&name)).unwrap();
        assert_eq!(
            bytes,
            [0, 0, 1, 0x67, 1, 2, 0, 0, 1, 0x68, 3, 0, 0, 1, 0x65, 4]
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn save_buffer_fails_cleanly_when_nothing_was_fed() {
        let (c, dir) = test_controller("empty-buffer");
        assert!(c.save_buffer(&dir).is_err());
    }

    #[test]
    fn auto_record_saves_on_feed_loss_and_does_nothing_when_disabled() {
        let (c, sd) = test_controller("auto");
        let tmp = scratch("auto-tmp");
        // Disabled: never starts, even with live input.
        c.auto_tick(&tmp, &sd, false, true);
        c.feed(&[0, 0, 1, 0x67, 1]);
        assert!(c.list(&sd).is_empty());
        // Enabled + live: starts buffering in the tmp dir, not the SD dir.
        c.auto_tick(&tmp, &sd, true, true);
        c.feed(&[0, 0, 1, 0x67, 1, 2]);
        c.feed(&[0, 0, 1, 0x65, 3, 4]);
        assert!(c.list(&sd).is_empty(), "still in tmp, not yet on sd_dir");
        // Feed drops: the flight is saved to sd_dir.
        c.auto_tick(&tmp, &sd, true, false);
        c.wait_for_saves();
        let listed = c.list(&sd);
        assert_eq!(listed.len(), 1);
        let name = listed[0]["name"].as_str().unwrap().to_owned();
        assert!(name.starts_with("flight-"));
        assert_eq!(
            fs::read(sd.join(&name)).unwrap(),
            [0, 0, 1, 0x67, 1, 2, 0, 0, 1, 0x65, 3, 4]
        );
        // The tmp scratch file is cleaned up after saving.
        assert!(fs::read_dir(&tmp).unwrap().next().is_none());
        fs::remove_dir_all(&sd).unwrap();
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn crash_buffer_saves_on_drop_only_when_enabled() {
        let (c, dir) = test_controller("crash");
        // Disabled: a drop in live input saves nothing.
        c.crash_tick(&dir, false, true);
        c.feed(&[0, 0, 1, 0x67, 1, 2]);
        c.crash_tick(&dir, false, false);
        assert!(c.list(&dir).is_empty());
        // Enabled: the drop auto-saves the current ring-buffer snapshot.
        c.crash_tick(&dir, true, true);
        c.feed(&[0, 0, 1, 0x65, 3, 4]);
        c.crash_tick(&dir, true, false);
        c.wait_for_saves();
        let listed = c.list(&dir);
        assert_eq!(listed.len(), 1);
        let name = listed[0]["name"].as_str().unwrap().to_owned();
        assert!(name.starts_with("crash-"));
        // Staying dropped must not save again.
        c.crash_tick(&dir, true, false);
        c.wait_for_saves();
        assert_eq!(c.list(&dir).len(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn crash_buffer_prunes_to_the_most_recent_clips() {
        let (c, dir) = test_controller("crash-prune");
        fs::create_dir_all(&dir).unwrap();
        for i in 0..(MAX_CRASH_CLIPS + 2) {
            c.crash_tick(&dir, true, true);
            c.feed(&[0, 0, 1, 0x67, i as u8]);
            c.crash_tick(&dir, true, false);
            c.wait_for_saves();
        }
        let listed = c.list(&dir);
        assert_eq!(listed.len(), MAX_CRASH_CLIPS);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn auto_record_prunes_to_the_most_recent_flights() {
        let (c, sd) = test_controller("prune");
        let tmp = scratch("prune-tmp");
        fs::create_dir_all(&sd).unwrap();
        for i in 0..(MAX_FLIGHTS + 2) {
            c.auto_tick(&tmp, &sd, true, true);
            c.feed(&[0, 0, 1, 0x67, i as u8]);
            c.auto_tick(&tmp, &sd, true, false);
            c.wait_for_saves();
            // Flight names are nanosecond timestamps: keep them distinct.
            std::thread::sleep(Duration::from_millis(2));
        }
        let listed = c.list(&sd);
        assert_eq!(listed.len(), MAX_FLIGHTS);
        fs::remove_dir_all(&sd).unwrap();
        let _ = fs::remove_dir_all(&tmp);
    }

    fn sps(tag: u8, filler: usize) -> Vec<u8> {
        let mut nal = vec![0, 0, 1, 0x67, tag];
        nal.extend(std::iter::repeat_n(0xab, filler));
        nal
    }

    #[test]
    fn a_long_flight_is_saved_in_parts_that_follow_each_other() {
        let (c, sd) = test_controller("parts");
        let tmp = scratch("parts-tmp");
        c.inner.lock_ok().cap_override = Some(40);
        c.auto_tick(&tmp, &sd, true, true);
        let first = sps(1, 20);
        let second = sps(2, 20);
        let third = sps(3, 5);
        c.feed(&first);
        c.feed(&second);
        // The first part is full: the next tick saves it and carries on.
        c.auto_tick(&tmp, &sd, true, true);
        c.feed(&third);
        c.auto_tick(&tmp, &sd, true, false);
        c.wait_for_saves();
        let mut names: Vec<String> = c
            .list(&sd)
            .iter()
            .map(|r| r["name"].as_str().unwrap().to_owned())
            .collect();
        names.sort();
        assert_eq!(names.len(), 2, "{names:?}");
        let (one, two) = if names[0].contains("-2.") {
            (&names[1], &names[0])
        } else {
            (&names[0], &names[1])
        };
        assert!(valid_name(one) && valid_name(two));
        assert_eq!(
            one.trim_end_matches(".h264"),
            two.trim_end_matches("-2.h264"),
            "same flight"
        );
        assert_eq!(
            fs::read(sd.join(one)).unwrap(),
            [first, second.clone()].concat()
        );
        // The part that was cut by size starts with the parameter set of the
        // stream (the newest one seen), so it can be played on its own.
        assert_eq!(fs::read(sd.join(two)).unwrap(), [second, third].concat());
        assert!(fs::read_dir(&tmp).unwrap().next().is_none(), "scratch gone");
        fs::remove_dir_all(&sd).unwrap();
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_part_ends_after_its_time_at_the_next_keyframe_header() {
        let (c, sd) = test_controller("part-age");
        let tmp = scratch("part-age-tmp");
        c.inner.lock_ok().cap_override = Some(1 << 20);
        c.auto_tick(&tmp, &sd, true, true);
        let start = sps(1, 8);
        let slice = vec![0, 0, 1, 0x41, 9, 9, 9];
        c.feed(&start);
        c.feed(&slice);
        // The part's time is up (set directly: no waiting, no timing in the test).
        c.inner.lock_ok().auto.as_mut().unwrap().max_age = Duration::ZERO;
        // Past its time, but a slice is not a place to cut: it stays in this part.
        c.feed(&slice);
        c.auto_tick(&tmp, &sd, true, true);
        let second = sps(2, 8);
        // The next header starts the next part, and what follows it goes with it.
        c.feed(&second);
        c.feed(&slice);
        c.auto_tick(&tmp, &sd, true, true);
        c.feed(&slice);
        c.auto_tick(&tmp, &sd, true, false);
        c.wait_for_saves();
        let mut names: Vec<String> = c
            .list(&sd)
            .iter()
            .map(|r| r["name"].as_str().unwrap().to_owned())
            .collect();
        names.sort();
        assert_eq!(names.len(), 2, "{names:?}");
        let (one, two) = if names[0].contains("-2.") {
            (&names[1], &names[0])
        } else {
            (&names[0], &names[1])
        };
        assert_eq!(
            fs::read(sd.join(one)).unwrap(),
            [start.clone(), slice.clone(), slice.clone()].concat(),
            "the first part ends right before the header"
        );
        assert_eq!(
            fs::read(sd.join(two)).unwrap(),
            [second, slice.clone(), slice].concat(),
            "the second part begins with the header"
        );
        fs::remove_dir_all(&sd).unwrap();
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn the_measured_frame_rate_snaps_to_the_cameras_rate() {
        assert_eq!(snap_fps(59.7), 60.0);
        assert_eq!(snap_fps(30.4), 30.0);
        assert_eq!(snap_fps(24.1), 24.0);
        assert_eq!(snap_fps(37.3), 37.3, "no usual rate nearby: kept");
        let c = Controller::new(scratch("fps-thumbs"));
        assert_eq!(c.current_fps(), None);
        c.note_fps(0.0);
        c.note_fps(9999.0);
        assert_eq!(c.current_fps(), None, "nonsense is ignored");
        for _ in 0..30 {
            c.note_fps(59.8);
        }
        assert_eq!(c.current_fps(), Some(60.0));
    }

    #[test]
    fn a_recording_keeps_its_frame_rate_beside_it_and_loses_it_with_it() {
        let (c, dir) = test_controller("fps-sidecar");
        for _ in 0..30 {
            c.note_fps(29.9);
        }
        c.feed(&sps(1, 8));
        let saved = c.save_buffer(&dir).unwrap();
        let name = saved["name"].as_str().unwrap().to_owned();
        let media = dir.join(&name);
        assert_eq!(read_fps(&media), Some(30.0));
        assert!(
            c.list(&dir)
                .iter()
                .all(|r| valid_name(r["name"].as_str().unwrap())),
            "the note is not listed as a recording"
        );
        remove(&dir, &name).unwrap();
        assert!(!media.exists() && !fps_path(&media).exists());
        // Pruned crash clips take their notes with them.
        for i in 0..(MAX_CRASH_CLIPS + 2) {
            let bytes = sps(2, 4 + i);
            save_crash_clip(&dir, &bytes, Some(60.0)).unwrap();
            std::thread::sleep(Duration::from_millis(2));
        }
        let notes = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".fps"))
            .count();
        assert_eq!(notes, MAX_CRASH_CLIPS, "one note per kept clip");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_raw_recording_plays_at_its_rate_and_has_a_length() {
        let dir = scratch("raw-play");
        fs::create_dir_all(&dir).unwrap();
        let media = dir.join("clip.h264");
        // The built-in idle video: 480 pictures.
        fs::write(&media, include_bytes!("../assets/default-comic.h264")).unwrap();
        assert_eq!(raw_fps(&media), Some(30.0), "no note: the default");
        assert_eq!(raw_duration(&media), Some(16.0));
        write_fps(&media, Some(60.0));
        assert_eq!(raw_fps(&media), Some(60.0));
        assert_eq!(raw_fps(&dir.join("clip.mp4")), None, "only raw recordings");
        assert_eq!(raw_duration(&dir.join("clip.mp4")), None);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// The built-in idle video (480 pictures) as NAL units with 3-byte start
    /// codes, the way the live stream arrives.
    fn stream_nals() -> Vec<Vec<u8>> {
        const STREAM: &[u8] = include_bytes!("../assets/default-comic.h264");
        let mut starts = Vec::new();
        let mut i = 0;
        while i + 3 <= STREAM.len() {
            if STREAM[i..i + 3] == [0, 0, 1] {
                starts.push(i + 3);
                i += 3;
            } else {
                i += 1;
            }
        }
        starts
            .iter()
            .enumerate()
            .map(|(k, &s)| {
                let mut end = starts.get(k + 1).map_or(STREAM.len(), |n| n - 3);
                while end > s && STREAM[end - 1] == 0 {
                    end -= 1;
                }
                let mut nal = vec![0, 0, 1];
                nal.extend(&STREAM[s..end]);
                nal
            })
            .collect()
    }
    /// What is in `dir`, by name.
    fn names_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn every_way_to_record_keeps_an_mp4() {
        let nals = stream_nals();
        let (c, dir) = test_controller("as-mp4");
        for _ in 0..30 {
            c.note_fps(59.9);
        }
        // The last 30 seconds, saved on demand: an MP4 and nothing beside it.
        for nal in &nals {
            c.feed(nal);
        }
        let clip = c.save_buffer(&dir).unwrap();
        let clip = clip["name"].as_str().unwrap().to_owned();
        assert!(clip.starts_with("clip-") && clip.ends_with(".mp4") && valid_name(&clip));
        assert!(crate::assets::looks_like_mp4(
            &fs::read(dir.join(&clip)).unwrap()
        ));
        assert_eq!(names_in(&dir), std::slice::from_ref(&clip));
        // A manual recording is written raw while it runs and is the MP4 once
        // stopped; the raw file and its note are gone.
        c.start(&dir).unwrap();
        for nal in &nals {
            c.feed(nal);
        }
        let stopped = c.stop().unwrap();
        c.wait_for_saves();
        let raw = stopped["name"].as_str().unwrap();
        let made = raw.replace(".h264", ".mp4");
        assert_eq!(names_in(&dir), [clip.clone(), made.clone()]);
        assert!(crate::assets::looks_like_mp4(
            &fs::read(dir.join(&made)).unwrap()
        ));
        // A flight, in the scratch memory first, then on the card as an MP4.
        let tmp = scratch("as-mp4-tmp");
        c.auto_tick(&tmp, &dir, true, true);
        for nal in &nals {
            c.feed(nal);
        }
        c.auto_tick(&tmp, &dir, true, false);
        c.wait_for_saves();
        let flights: Vec<String> = names_in(&dir)
            .into_iter()
            .filter(|n| n.starts_with("flight-"))
            .collect();
        assert_eq!(flights.len(), 1);
        assert!(flights[0].ends_with(".mp4"), "{flights:?}");
        assert_eq!(c.saved_counter().load(Ordering::Relaxed), 1);
        assert!(fs::read_dir(&tmp).unwrap().next().is_none());
        // The rate of the camera is in the MP4: 480 pictures at 60 are 8 s.
        let mp4 = fs::read(dir.join(&flights[0])).unwrap();
        let mdhd = mp4.windows(4).position(|w| w == b"mdhd").unwrap();
        let timescale = u32::from_be_bytes(mp4[mdhd + 16..mdhd + 20].try_into().unwrap());
        let length = u32::from_be_bytes(mp4[mdhd + 20..mdhd + 24].try_into().unwrap());
        assert_eq!(f64::from(length) / f64::from(timescale), 8.0);
        // Recordings of both kinds are pruned and listed alike.
        for stamp in 100..100 + MAX_FLIGHTS + 2 {
            fs::write(dir.join(format!("flight-{stamp}.mp4")), b"x").unwrap();
        }
        prune_flights(&dir);
        let left = names_in(&dir);
        assert!(!left.contains(&"flight-100.mp4".to_owned()));
        assert!(left.contains(&format!("flight-{}.mp4", 100 + MAX_FLIGHTS + 1)));
        fs::remove_dir_all(&dir).unwrap();
        let _ = fs::remove_dir_all(&tmp);
    }

    /// A recording of real goggles, to see that it becomes an MP4:
    /// `UNGOGGLED_REAL_RECORDING=<file.h264> cargo test real_recording -- --ignored`
    /// writes `<file>.mp4` beside it.
    #[test]
    #[ignore]
    fn a_real_recording_becomes_an_mp4() {
        let raw = PathBuf::from(std::env::var("UNGOGGLED_REAL_RECORDING").unwrap());
        write_mp4_file(&raw, &raw.with_extension("mp4"), Some(30.0)).unwrap();
        println!("pictures: {}", crate::mp4::picture_count(&raw).unwrap());
    }

    #[test]
    fn an_mp4_download_of_an_mp4_is_the_file_itself() {
        let (_, dir) = test_controller("mp4-of-mp4");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("clip-1.mp4"), b"mp4 bytes").unwrap();
        let (mut file, name) = to_mp4(&dir, "clip-1.mp4").unwrap();
        assert_eq!(name, "clip-1.mp4");
        let mut text = String::new();
        std::io::Read::read_to_string(&mut file, &mut text).unwrap();
        assert_eq!(text, "mp4 bytes");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_saved_tone_counts_flights_and_clips_not_parts() {
        let (c, sd) = test_controller("saved-cue");
        let tmp = scratch("saved-cue-tmp");
        let counter = c.saved_counter();
        c.inner.lock_ok().cap_override = Some(40);
        c.auto_tick(&tmp, &sd, true, true);
        c.feed(&sps(1, 20));
        c.feed(&sps(2, 20));
        // The first part is full and goes to the card, but the flight goes on.
        c.auto_tick(&tmp, &sd, true, true);
        c.wait_for_saves();
        assert_eq!(counter.load(Ordering::Relaxed), 0, "a part is not a flight");
        c.feed(&sps(3, 5));
        c.auto_tick(&tmp, &sd, true, false);
        c.wait_for_saves();
        assert_eq!(counter.load(Ordering::Relaxed), 1, "the flight has ended");
        // A crash clip counts as well.
        c.crash_tick(&sd, true, true);
        c.feed(&sps(4, 5));
        c.crash_tick(&sd, true, false);
        c.wait_for_saves();
        assert_eq!(counter.load(Ordering::Relaxed), 2);
        fs::remove_dir_all(&sd).unwrap();
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn the_frame_rate_is_the_median_of_the_recent_samples() {
        let c = Controller::new(scratch("fps-median-thumbs"));
        // A partial first second, then the camera's 60.
        c.note_fps(14.0);
        for _ in 0..20 {
            c.note_fps(59.9);
        }
        assert_eq!(
            c.current_fps(),
            Some(60.0),
            "one partial second does not count"
        );
        // A link that breaks up shortly before a crash does not drag it either.
        for _ in 0..4 {
            c.note_fps(18.0);
        }
        assert_eq!(c.current_fps(), Some(60.0));
        // A camera that switches to 30 fps takes over once most samples say so.
        let c = Controller::new(scratch("fps-median2-thumbs"));
        for _ in 0..6 {
            c.note_fps(60.0);
        }
        for _ in 0..12 {
            c.note_fps(30.1);
        }
        assert_eq!(c.current_fps(), Some(30.0));
    }

    #[test]
    fn a_manual_recording_and_a_cut_part_begin_with_the_parameter_sets() {
        let (c, dir) = test_controller("params");
        let tmp = scratch("params-tmp");
        // Started in the middle of a stream: the SPS and PPS seen so far go first.
        let sps_nal = sps(1, 8);
        let pps_nal = vec![0, 0, 1, 0x68, 9, 9];
        let slice = vec![0, 0, 1, 0x41, 5, 5, 5];
        c.feed(&sps_nal);
        c.feed(&pps_nal);
        c.feed(&slice);
        c.start(&dir).unwrap();
        c.feed(&slice);
        let stopped = c.stop().unwrap();
        let written = fs::read(dir.join(stopped["name"].as_str().unwrap())).unwrap();
        assert_eq!(
            written,
            [sps_nal.clone(), pps_nal.clone(), slice.clone()].concat()
        );
        // Once the picture is gone they are forgotten: the next stream's own
        // come first, not the old stream's.
        c.auto_tick(&tmp, &dir, false, false);
        c.start(&dir).unwrap();
        let stopped = c.stop().unwrap();
        c.wait_for_saves();
        assert_eq!(
            fs::read(dir.join(stopped["name"].as_str().unwrap())).unwrap(),
            b""
        );
        fs::remove_dir_all(&dir).unwrap();
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_part_made_only_of_parameter_sets_is_not_saved() {
        let (c, sd) = test_controller("params-only");
        let tmp = scratch("params-only-tmp");
        c.inner.lock_ok().cap_override = Some(20);
        c.auto_tick(&tmp, &sd, true, true);
        c.feed(&sps(1, 20));
        // The part is full: the next one begins with the parameter set only.
        c.auto_tick(&tmp, &sd, true, true);
        c.auto_tick(&tmp, &sd, true, false);
        c.wait_for_saves();
        assert_eq!(c.list(&sd).len(), 1, "no second file with only a header");
        fs::remove_dir_all(&sd).unwrap();
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn the_saved_tone_waits_until_every_copy_is_finished() {
        let (c, sd) = test_controller("pending");
        let pending = c.pending_counter();
        let gate = Arc::new(std::sync::Barrier::new(2));
        let held = gate.clone();
        c.save_in_background(move || {
            held.wait();
        });
        assert_eq!(pending.load(Ordering::Acquire), 1, "a save is running");
        gate.wait();
        c.wait_for_saves();
        assert_eq!(
            pending.load(Ordering::Acquire),
            0,
            "and it is counted out again"
        );
        let _ = fs::remove_dir_all(&sd);
    }

    #[test]
    fn replays_are_clips_of_their_own_and_only_the_newest_are_kept() {
        let (c, dir) = test_controller("replays");
        for i in 0..4 {
            c.feed(&sps(1, 8 + i));
            c.save_replay(&dir).unwrap();
            std::thread::sleep(Duration::from_millis(2));
        }
        let names: Vec<String> = c
            .list(&dir)
            .iter()
            .map(|r| r["name"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(names.len(), MAX_REPLAY_CLIPS, "{names:?}");
        assert!(
            names
                .iter()
                .all(|n| n.starts_with("replay-") && valid_name(n))
        );
        // The clips of the "save the last 30 seconds" button are not touched.
        c.save_buffer(&dir).unwrap();
        c.save_replay(&dir).unwrap();
        assert!(
            c.list(&dir)
                .iter()
                .any(|r| r["name"].as_str().unwrap().starts_with("clip-"))
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn what_waited_for_the_next_part_is_kept_when_the_flight_ends() {
        let (c, sd) = test_controller("carry-kept");
        let tmp = scratch("carry-kept-tmp");
        c.auto_tick(&tmp, &sd, true, true);
        let start = sps(1, 8);
        let second = sps(2, 8);
        let slice = vec![0, 0, 1, 0x41, 7, 7, 7];
        c.feed(&start);
        c.inner.lock_ok().auto.as_mut().unwrap().max_age = Duration::ZERO;
        // The part is due and what follows is held back for the next one ...
        c.feed(&second);
        c.feed(&slice);
        // ... but the picture stops before the tick starts it: it is not lost.
        c.auto_tick(&tmp, &sd, true, false);
        c.wait_for_saves();
        let names: Vec<String> = c
            .list(&sd)
            .iter()
            .map(|r| r["name"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(names.len(), 1, "{names:?}");
        assert_eq!(
            fs::read(sd.join(&names[0])).unwrap(),
            [start, second, slice].concat()
        );
        fs::remove_dir_all(&sd).unwrap();
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn all_parts_of_a_flight_count_as_one_when_pruning() {
        let dir = scratch("prune-parts");
        fs::create_dir_all(&dir).unwrap();
        for stamp in 100..100 + (MAX_FLIGHTS as u32 + 2) {
            fs::write(dir.join(format!("flight-{stamp}.h264")), b"x").unwrap();
            fs::write(dir.join(format!("flight-{stamp}-2.h264")), b"x").unwrap();
            fs::write(dir.join(format!("flight-{stamp}-3.h264")), b"x").unwrap();
        }
        fs::write(dir.join("recording-1.h264"), b"x").unwrap();
        prune_flights(&dir);
        let mut left: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left.len(), MAX_FLIGHTS * 3 + 1, "{left:?}");
        assert!(left.contains(&"recording-1.h264".to_owned()));
        assert!(left.contains(&format!("flight-{}-3.h264", 100 + MAX_FLIGHTS as u32 + 1)));
        assert!(!left.contains(&"flight-100.h264".to_owned()));
        assert!(!left.contains(&"flight-101-2.h264".to_owned()));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_full_scratch_disk_ends_the_part_and_says_so() {
        let (c, sd) = test_controller("full");
        let tmp = scratch("full-tmp");
        fs::create_dir_all(&tmp).unwrap();
        // /dev/full accepts the open and fails every write with ENOSPC, like
        // a full tmpfs.
        let broken = AutoRecording {
            file: fs::OpenOptions::new()
                .write(true)
                .open("/dev/full")
                .unwrap(),
            tmp_path: tmp.join("flight-5.h264"),
            stamp: 5,
            part: 1,
            bytes: 0,
            head: 0,
            cap: u64::MAX,
            started: Instant::now(),
            max_age: PART_MAX_AGE,
            due: false,
            carry: Vec::new(),
            failed: false,
        };
        fs::write(&broken.tmp_path, b"first part so far").unwrap();
        c.inner.lock_ok().auto = Some(broken);
        c.feed(&sps(1, 10));
        let message = c.auto_tick(&tmp, &sd, true, true);
        assert!(message.is_some_and(|m| m.contains("saved in parts")));
        c.auto_tick(&tmp, &sd, true, false);
        c.wait_for_saves();
        let saved: Vec<_> = c.list(&sd);
        assert_eq!(saved.len(), 1, "what the first part held is kept");
        assert_eq!(
            fs::read(sd.join(saved[0]["name"].as_str().unwrap())).unwrap(),
            b"first part so far"
        );
        fs::remove_dir_all(&sd).unwrap();
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_copy_that_is_not_finished_never_looks_like_a_recording() {
        let (c, sd) = test_controller("unfinished");
        let tmp = scratch("unfinished-tmp");
        fs::create_dir_all(&tmp).unwrap();
        // A destination that cannot be written: the copy fails half way.
        let auto = start_auto_recording(&tmp, None, Some(1 << 20)).unwrap();
        let mut file = auto.file.try_clone().unwrap();
        file.write_all(&sps(1, 10)).unwrap();
        fs::create_dir_all(&sd).unwrap();
        let name = auto.tmp_path.file_name().unwrap().to_owned();
        // A directory in the way of the final name makes the rename fail.
        fs::create_dir_all(sd.join(&name)).unwrap();
        finalize_flight(auto, &sd, None);
        let mut leftovers: Vec<String> = fs::read_dir(&sd)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        leftovers.sort();
        assert_eq!(leftovers, [name.to_string_lossy().into_owned()]);
        assert!(fs::read_dir(&tmp).unwrap().next().is_none());
        assert!(
            c.list(&sd)
                .iter()
                .all(|r| !r["name"].as_str().unwrap().ends_with(".part"))
        );
        fs::remove_dir_all(&sd).unwrap();
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn waiting_for_saves_with_nothing_pending_returns_at_once() {
        let (c, _dir) = test_controller("idle-wait");
        c.wait_for_saves();
    }

    #[test]
    fn a_recording_that_cannot_be_thumbnailed_is_not_retried_until_it_changes() {
        let dir = std::env::temp_dir().join(format!("ungoggled-rec-thumb-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let thumbs = dir.join("thumbs");
        let recs = dir.join("recs");
        fs::create_dir_all(&recs).unwrap();
        let ctl = Controller::new(thumbs.clone());
        let file = recs.join("flight-1.h264");
        fs::write(&file, b"not a video").unwrap();
        let first = ctl.list(&recs);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0]["thumbnail"], false);
        let marker = thumbs.join("flight-1.h264.failed");
        assert_eq!(fs::read_to_string(&marker).unwrap(), "11");
        assert!(failed_at_size(&marker, 11));
        assert!(
            !failed_at_size(&marker, 12),
            "a changed file is tried again"
        );
        assert!(!failed_at_size(&thumbs.join("nothing.failed"), 11));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_storage_summary_counts_recordings_and_names_the_rules() {
        let dir = std::env::temp_dir().join(format!("ungoggled-storage-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        // A directory that does not exist yet still reports free room.
        let info = storage_info(&dir.join("recordings"), false);
        assert!(info["free_bytes"].as_u64().is_some());
        assert_eq!(info["recordings_bytes"], 0);
        assert_eq!(info["target"], "sd");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("flight-1.h264"), vec![0u8; 1000]).unwrap();
        fs::write(dir.join("clip-2.h264"), vec![0u8; 500]).unwrap();
        fs::write(dir.join("notes.txt"), vec![0u8; 9999]).unwrap();
        let info = storage_info(&dir, true);
        assert_eq!(info["recordings_bytes"], 1500, "only recordings count");
        assert_eq!(info["target"], "usb");
        assert_eq!(info["keep_flights"], 5);
        assert_eq!(info["keep_crash_clips"], 3);
        assert_eq!(info["min_free_bytes"], MIN_FREE_BYTES);
        let _ = fs::remove_dir_all(&dir);
    }
}
