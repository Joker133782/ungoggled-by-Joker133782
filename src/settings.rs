use crate::sync::LockExt;
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

/// What a momentary switch on a GPIO pin does.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ButtonAction {
    /// Power the Pi off.
    Shutdown,
    Reboot,
    /// Save the last ~30 seconds of the live picture.
    SaveClip,
    /// Start a recording, or stop the running one.
    ToggleRecording,
    /// Restart the goggles receiver (the "Restart" button of the web interface).
    RestartReceiver,
    /// Show the last 30 seconds of the picture on the screen again.
    ReplayClip,
    /// Switch the spectator stream on or off.
    ToggleStream,
    /// Back from a video played on the screen (a replay, a USB clip).
    StopPlayback,
    /// The next picture or video of the idle-screen library.
    NextIdleScreen,
    /// Run an executable from `button-scripts/` in the data directory.
    Script,
    /// Forgotten passwords: remove the control password and put the Wi-Fi and
    /// SSH passwords back to `ungoggled` (the `reset-password` file on the
    /// boot partition, without taking the card out). Only ever with the
    /// fixed hold `ACCESS_RESET_HOLD_MS`.
    ResetAccess,
}
/// A momentary switch between a GPIO pin and ground.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GpioButton {
    pub pin: u8,
    pub action: ButtonAction,
    /// How long the switch has to be held (milliseconds); 0 is a plain tap.
    /// Shutting down or rebooting by accident (a bag, a vibration) is worse
    /// than a missed clip, so those want a longer hold.
    #[serde(default)]
    pub hold_ms: u32,
    /// For `ButtonAction::Script`: the file name inside `button-scripts/`.
    #[serde(default)]
    pub script: Option<String>,
}
pub const MAX_BUTTONS: usize = 4;
pub const MAX_HOLD_MS: u32 = 10_000;
/// A button that resets the passwords is held this long, always: a knock in a
/// bag or a bounce must never get near it.
pub const ACCESS_RESET_HOLD_MS: u32 = 10_000;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// Which goggles to expect: `auto` (try Goggles 3 first, remember what
    /// worked per pair of goggles), or a fixed `goggles3`, `goggles2` or
    /// `v1v2` that never tries anything else. While this says `auto`, a value
    /// from `/etc/default/dji-hdmi` (`UNGOGGLED_GOGGLES`) still applies.
    pub goggles: String,
    pub hdmi_mode: String,
    /// DRM connector id to render to (as listed by `/api/hdmi-connectors`),
    /// e.g. when two displays are plugged in at once and only one should
    /// show the picture. `None` uses whichever HDMI-A port has a display
    /// connected, trying each in a stable order.
    pub hdmi_connector: Option<u32>,
    pub fallback_image: Option<String>,
    pub preview_enabled: bool,
    /// BCM GPIO pin driving a piezo beeper. None on a new install (nothing
    /// connected); the console's "Board" choice fills in the NuclearHazard
    /// hat's pins (`hardware::DEFAULT_*_PIN`).
    pub beeper_pin: Option<u8>,
    /// BCM GPIO pin for a shutdown button (active low).
    pub power_button_pin: Option<u8>,
    /// BCM GPIO pin driving a plain LED that lights while the goggles are attached.
    pub goggles_led_pin: Option<u8>,
    /// BCM GPIO pin driving a plain LED that lights while video is live.
    pub video_led_pin: Option<u8>,
    /// BCM GPIO pin driving a plain LED that lights while an HDMI display is connected.
    pub hdmi_led_pin: Option<u8>,
    /// Beep every few seconds until the clock has been synced once since boot.
    pub beep_until_time_synced: bool,
    /// More momentary switches, each with its own action (at most four).
    pub buttons: Vec<GpioButton>,
    /// Relay the live feed over the Wi-Fi access point for spectators, at
    /// `stream_quality`. Off by default: this is a deliberate, operator-set
    /// choice, not something that starts on its own.
    pub stream_enabled: bool,
    /// `"high"`: relay the original goggles stream unmodified, for one or
    /// two viewers. `"event"`: transcode to a lower bitrate so the Pi's own
    /// Wi-Fi can carry more viewers at once, at reduced quality.
    pub stream_quality: String,
    /// Buffer every live session (in RAM, under the runtime tmpfs) and save
    /// it to the SD card as soon as the feed drops, keeping the 5 most
    /// recent; no manual start/stop needed. The manual recording button
    /// still works independently of this.
    pub auto_record: bool,
    /// Like the goggles' own instant-replay: the ~30 s ring buffer always
    /// runs in the background regardless of this setting; this only decides
    /// whether a feed drop (e.g. a crash) auto-saves it, keeping the most
    /// recent 3 clips. The "save last 30 seconds" button still works
    /// independently of this.
    pub crash_buffer: bool,
    /// Write recordings to the first detected USB mass-storage drive instead
    /// of the SD card; falls back to the SD card whenever none is mounted.
    pub record_to_usb: bool,
    /// When a Wi-Fi client join (`wifi::join`) is active, keep it from
    /// autoconnecting on a future boot — the Pi always comes back up
    /// broadcasting its own access point until someone explicitly joins a
    /// network again. Off lets it resume the last-joined network instead,
    /// for a Pi that stays put as a stationary review station.
    pub wifi_always_ap: bool,
    /// Whether the browser terminal (a root shell, `terminal.rs`) can be
    /// opened at all. Off by default; even when on, every opening needs the
    /// password again. Turning it off closes an open terminal.
    pub terminal_enabled: bool,
    /// Stretch the live goggles picture over the whole screen instead of
    /// keeping its shape (a 4:3 picture on a 16:9 screen otherwise gets black
    /// bars at the sides). Off by default: the picture is shown as it arrives.
    pub stretch_live: bool,
    /// The same for a video played from a USB drive.
    pub stretch_usb: bool,
    /// Show the web interface on a touch panel on the DSI port (`panel/`). On
    /// by default: without a panel or without the browser nothing happens, so
    /// whoever plugs one in gets the interface on it without looking for a switch.
    pub panel_enabled: bool,
    /// How big the web interface is drawn on the panel, in percent
    /// (`PANEL_SCALES`): a 4.3" panel with 800x480 pixels needs it bigger than
    /// a 7" one with the same pixels.
    pub panel_scale: u32,
}
/// The sizes the panel offers (percent).
pub const PANEL_SCALES: [u32; 4] = [100, 125, 150, 175];
pub fn valid_panel_scale(scale: u32) -> bool {
    PANEL_SCALES.contains(&scale)
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            goggles: "auto".into(),
            hdmi_mode: "auto".into(),
            hdmi_connector: None,
            fallback_image: Some("default-loop.h264".into()),
            preview_enabled: true,
            beeper_pin: None,
            power_button_pin: None,
            goggles_led_pin: None,
            video_led_pin: None,
            hdmi_led_pin: None,
            beep_until_time_synced: false,
            buttons: Vec::new(),
            stream_enabled: false,
            stream_quality: "high".into(),
            auto_record: false,
            crash_buffer: false,
            record_to_usb: false,
            wifi_always_ap: true,
            terminal_enabled: false,
            stretch_live: false,
            stretch_usb: false,
            panel_enabled: true,
            panel_scale: 125,
        }
    }
}
#[derive(Clone)]
pub struct Store {
    pub dir: PathBuf,
    pub value: Arc<Mutex<Settings>>,
}
impl Store {
    pub fn open(dir: PathBuf) -> Result<Self> {
        fs::create_dir_all(dir.join("images/thumbs"))?;
        remove_stale_temp_files(&dir);
        let first_run = !dir.join("settings.json").exists();
        // "No signal" is a permanent built-in like the videos below (see
        // `assets::BUILTINS`); older versions let it be deleted, so put it
        // back if it's missing rather than only on first run.
        let no_signal = dir.join("images/no-signal.png");
        if !no_signal.exists() {
            atomic_write(&no_signal, include_bytes!("../assets/no-signal.png"))?;
        }
        // The three built-in waiting-screen videos are refreshed on every
        // start (not just first run), so an in-place update replaces their
        // content for an already-provisioned Pi, not only a fresh flash.
        // "Refreshed" means: written when the file differs. Writing all of
        // them (about 15 MiB, each with an fsync) on every start would wear
        // the SD card in a restart loop and fail on a full one.
        // They're treated as permanent menu entries, not user content. Their
        // list thumbnails ship as pre-rendered posters: frames from the raw
        // .h264 can't be grabbed with the mpv recipe used for other videos.
        for (id, bytes, poster) in [
            (
                "default-loop.h264",
                &include_bytes!("../assets/default-loop.h264")[..],
                &include_bytes!("../assets/default-loop.jpg")[..],
            ),
            (
                "default-loop-3d.h264",
                &include_bytes!("../assets/default-loop-3d.h264")[..],
                &include_bytes!("../assets/default-loop-3d.jpg")[..],
            ),
            (
                "default-comic.h264",
                &include_bytes!("../assets/default-comic.h264")[..],
                &include_bytes!("../assets/default-comic.jpg")[..],
            ),
        ] {
            write_if_changed(&dir.join("images").join(id), bytes)?;
            write_if_changed(
                &dir.join("images").join(id).with_extension("json"),
                &serde_json::to_vec(&crate::assets::VideoInfo {
                    width: 1920,
                    height: 1080,
                    fps: 30.0,
                })?,
            )?;
            write_if_changed(&crate::assets::thumb_path(&dir.join("images"), id), poster)?;
        }
        let value = match fs::read(dir.join("settings.json")) {
            Ok(bytes) => match parse_stored(&bytes) {
                Ok(value) => value,
                // A damaged or hand-edited file (or one written by a newer
                // release) must not keep the service from starting: no picture
                // and no console, restarted every few seconds, with nothing but
                // SSH to fix it.
                Err(e) => recover_damaged(&dir, &e.to_string()),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Settings::default(),
            Err(e) => return Err(e.into()),
        };
        if first_run {
            atomic_write(
                &dir.join("settings.json"),
                &serde_json::to_vec_pretty(&value)?,
            )?;
        }
        Ok(Self {
            dir,
            value: Arc::new(Mutex::new(value)),
        })
    }
    pub fn get(&self) -> Settings {
        self.value.lock_ok().clone()
    }
    pub fn save(&self, value: Settings) -> Result<()> {
        validate(&value, &self.dir.join("images"))?;
        // Serialize concurrent saves together with the file replacement.
        let mut current = self.value.lock_ok();
        atomic_write(
            &self.dir.join("settings.json"),
            &serde_json::to_vec_pretty(&value)?,
        )?;
        *current = value;
        Ok(())
    }
}
/// `s` with the NuclearHazard hat's pins (what every settings file that existed
/// meant before the hat became optional); the rest as it is.
fn with_hat_pins(mut s: Settings) -> Settings {
    s.beeper_pin = Some(crate::hardware::DEFAULT_BEEPER_PIN);
    s.power_button_pin = Some(crate::hardware::DEFAULT_POWER_BUTTON_PIN);
    s.goggles_led_pin = Some(crate::hardware::DEFAULT_GOGGLES_LED_PIN);
    s.video_led_pin = Some(crate::hardware::DEFAULT_VIDEO_LED_PIN);
    s.hdmi_led_pin = Some(crate::hardware::DEFAULT_HDMI_LED_PIN);
    s
}
/// The pin keys and what a settings file that does not name them meant before
/// the NuclearHazard hat became optional: its pins (a missing key took the
/// default then). Without this an update would switch the hat's beeper, button
/// and LEDs off for an install whose file predates one of the keys.
const LEGACY_PINS: [(&str, u8); 5] = [
    ("beeper_pin", crate::hardware::DEFAULT_BEEPER_PIN),
    (
        "power_button_pin",
        crate::hardware::DEFAULT_POWER_BUTTON_PIN,
    ),
    ("goggles_led_pin", crate::hardware::DEFAULT_GOGGLES_LED_PIN),
    ("video_led_pin", crate::hardware::DEFAULT_VIDEO_LED_PIN),
    ("hdmi_led_pin", crate::hardware::DEFAULT_HDMI_LED_PIN),
];
/// The legacy pin for every pin key a stored settings object lacks. An empty
/// object is not a stored file (nothing to keep), a key that is there, even as
/// `null` (switched off), stays as it is.
fn fill_legacy_pins(object: &mut serde_json::Map<String, serde_json::Value>) {
    if object.is_empty() {
        return;
    }
    for (key, pin) in LEGACY_PINS {
        object
            .entry(key)
            .or_insert_with(|| serde_json::Value::from(pin));
    }
}
/// A `settings.json` that exists, read as the current schema.
fn parse_stored(bytes: &[u8]) -> serde_json::Result<Settings> {
    let mut value: serde_json::Value = serde_json::from_slice(bytes)?;
    if let Some(object) = value.as_object_mut() {
        fill_legacy_pins(object);
    }
    serde_json::from_value(value)
}
/// `settings.json` could not be read as the current schema: keep a copy of it
/// (`settings.json.bad-<time>`, the newest three), take over every field the
/// migration still understands, and write the result back so the next start is
/// clean. Never fails: the worst case is the defaults.
fn recover_damaged(dir: &Path, why: &str) -> Settings {
    let path = dir.join("settings.json");
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    eprintln!(
        "settings.json cannot be read ({why}); keeping a copy and using what can be recovered"
    );
    let _ = fs::copy(&path, dir.join(format!("settings.json.bad-{stamp}")));
    let mut copies: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("settings.json.bad-"))
        })
        .collect();
    copies.sort();
    while copies.len() > 3 {
        let _ = fs::remove_file(copies.remove(0));
    }
    let migrated = dir.join("settings.json.migrated");
    let recovered = migrate(dir, &migrated)
        .ok()
        .and_then(|_| fs::read(&migrated).ok())
        .and_then(|bytes| serde_json::from_slice::<Settings>(&bytes).ok())
        .unwrap_or_else(|| with_hat_pins(Settings::default()));
    let _ = fs::remove_file(&migrated);
    if let Ok(bytes) = serde_json::to_vec_pretty(&recovered) {
        let _ = atomic_write(&path, &bytes);
    }
    recovered
}
/// Fallback library entries: still images (`.png`) and looped videos (`.h264`).
pub fn valid_id(id: &str) -> bool {
    (id.ends_with(".png") || id.ends_with(".h264"))
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
        && !id.contains("..")
}
pub fn valid_pin(pin: u8) -> bool {
    (2..=27).contains(&pin)
}
/// Every GPIO pin the settings use, in no particular order.
fn configured_pins(s: &Settings) -> Vec<u8> {
    [
        s.beeper_pin,
        s.power_button_pin,
        s.goggles_led_pin,
        s.video_led_pin,
        s.hdmi_led_pin,
    ]
    .into_iter()
    .flatten()
    .chain(s.buttons.iter().map(|b| b.pin))
    .collect()
}
/// A script name is a plain file name: no directories, no hidden files.
pub fn valid_script_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}
pub fn validate_buttons(buttons: &[GpioButton]) -> Result<()> {
    if buttons.len() > MAX_BUTTONS {
        bail!("At most {MAX_BUTTONS} extra buttons");
    }
    for b in buttons {
        if b.hold_ms > MAX_HOLD_MS {
            bail!("A button can be held for 10 seconds at most");
        }
        if b.action == ButtonAction::ResetAccess && b.hold_ms != ACCESS_RESET_HOLD_MS {
            bail!("A button that resets the passwords is held for 10 seconds");
        }
        match (&b.action, &b.script) {
            (ButtonAction::Script, Some(name)) if valid_script_name(name) => {}
            (ButtonAction::Script, _) => {
                bail!("A script button needs a plain file name (letters, digits, - _ .)")
            }
            (_, Some(_)) => bail!("Only a script button has a script name"),
            (_, None) => {}
        }
    }
    Ok(())
}
pub fn valid_goggles(mode: &str) -> bool {
    matches!(mode, "auto" | "goggles3" | "goggles2" | "v1v2")
}
pub fn valid_stream_quality(quality: &str) -> bool {
    matches!(quality, "high" | "event")
}
/// A progressive mode 3840 pixels or more across at 50 Hz or more ("3840x2160@60"):
/// only the first HDMI port can do it and it needs a good cable; a screen or
/// cable that cannot blanks the output until the Pi is restarted.
pub fn is_4k60(mode: &str) -> bool {
    let Some((size, rate)) = mode.split_once('@') else {
        return false;
    };
    let width = size
        .split_once('x')
        .and_then(|(w, _)| w.parse::<u32>().ok());
    let hz = rate.parse::<u32>().ok(); // an interlaced "60i" does not parse
    width.is_some_and(|w| w >= 3840) && hz.is_some_and(|r| r >= 50)
}
pub fn valid_mode(mode: &str) -> bool {
    if mode == "auto" {
        return true;
    }
    let Some((size, hz)) = mode.split_once('@') else {
        return false;
    };
    let hz = hz.strip_suffix('i').unwrap_or(hz);
    let Some((w, h)) = size.split_once('x') else {
        return false;
    };
    match (w.parse::<u32>(), h.parse::<u32>(), hz.parse::<u32>()) {
        (Ok(w), Ok(h), Ok(hz)) => {
            (320..=7680).contains(&w) && (200..=4320).contains(&h) && (1..=240).contains(&hz)
        }
        _ => false,
    }
}
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    atomic_write_mode(path, bytes, 0o644)
}
/// Makes an existing secret file (password hash, TLS key) readable by root
/// only. Files written by releases before 0.3.52 are world-readable. Does
/// nothing if there is no such file; a failure is not worth stopping for.
pub fn restrict_to_root(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if path.is_file() {
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
}
/// `atomic_write`, unless the file already holds exactly `bytes`.
fn write_if_changed(path: &Path, bytes: &[u8]) -> Result<()> {
    if fs::read(path).is_ok_and(|old| old == bytes) {
        return Ok(());
    }
    atomic_write(path, bytes)
}
/// Leftovers of an `atomic_write` that never finished (the service was
/// killed, the disk was full): `<name>.tmp-<pid>` next to the settings and
/// in the image folder. Only old ones, so another process that is writing
/// right now keeps its file.
fn remove_stale_temp_files(dir: &Path) {
    let old = |e: &fs::DirEntry| {
        e.metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > Duration::from_secs(60))
    };
    for folder in [dir.to_path_buf(), dir.join("images")] {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            // `.tmp-<pid>` from `atomic_write`; `.upload-<stamp>.mp4/.part` from
            // an idle-screen video conversion that was cut short (up to 64 MiB each).
            let stale = name
                .rsplit_once(".tmp-")
                .is_some_and(|(_, pid)| !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()))
                || (name.starts_with(".upload-")
                    && (name.ends_with(".mp4") || name.ends_with(".part")));
            if stale && entry.path().is_file() && old(&entry) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}
/// Like `atomic_write`, for a file that only root may read (password hash,
/// TLS key). The mode is set on the temporary file before any byte is
/// written, so the content is never readable by others, not even briefly.
pub fn atomic_write_mode(path: &Path, bytes: &[u8], mode: u32) -> Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    let written = (|| -> Result<()> {
        let _ = fs::remove_file(&tmp);
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = written {
        // A full disk must not leave a partial file behind for every attempt.
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    fs::File::open(path.parent().unwrap())?.sync_all()?;
    Ok(())
}
/// The settings that have a rule beyond "is the right type"; every other
/// setting is carried over as it is.
const RULED: [&str; 11] = [
    "hdmi_mode",
    "stream_quality",
    "goggles",
    "fallback_image",
    "buttons",
    "beeper_pin",
    "power_button_pin",
    "goggles_led_pin",
    "video_led_pin",
    "hdmi_led_pin",
    "panel_scale",
];
/// The rule of one setting. `images`: the directory the idle-screen library
/// lives in.
fn field_rule(key: &str, value: &Settings, images: &Path) -> Result<()> {
    let pin_ok = |p: Option<u8>| p.is_none_or(valid_pin);
    match key {
        "hdmi_mode" if !valid_mode(&value.hdmi_mode) => bail!("Invalid HDMI mode"),
        "stream_quality" if !valid_stream_quality(&value.stream_quality) => {
            bail!("Invalid stream quality")
        }
        "goggles" if !valid_goggles(&value.goggles) => bail!("Invalid goggles type"),
        "fallback_image"
            if value
                .fallback_image
                .as_ref()
                .is_some_and(|id| !valid_id(id) || !images.join(id).is_file()) =>
        {
            bail!("Unknown fallback image")
        }
        "buttons" => {
            validate_buttons(&value.buttons)?;
            if value.buttons.iter().any(|b| !valid_pin(b.pin)) {
                bail!("GPIO pins must be between 2 and 27");
            }
        }
        "beeper_pin" if !pin_ok(value.beeper_pin) => bail!("GPIO pins must be between 2 and 27"),
        "power_button_pin" if !pin_ok(value.power_button_pin) => {
            bail!("GPIO pins must be between 2 and 27")
        }
        "goggles_led_pin" if !pin_ok(value.goggles_led_pin) => {
            bail!("GPIO pins must be between 2 and 27")
        }
        "video_led_pin" if !pin_ok(value.video_led_pin) => {
            bail!("GPIO pins must be between 2 and 27")
        }
        "hdmi_led_pin" if !pin_ok(value.hdmi_led_pin) => {
            bail!("GPIO pins must be between 2 and 27")
        }
        "panel_scale" if !valid_panel_scale(value.panel_scale) => {
            bail!("Unknown size for the touch screen")
        }
        _ => {}
    }
    Ok(())
}
/// Every rule of every setting, one by one (but not that pins differ from each
/// other, see `validate`).
fn validate_fields(value: &Settings, images: &Path) -> Result<()> {
    RULED
        .iter()
        .try_for_each(|key| field_rule(key, value, images))
}
/// The whole set of rules, as `Store::save` applies them.
fn validate(value: &Settings, images: &Path) -> Result<()> {
    validate_fields(value, images)?;
    let configured = configured_pins(value);
    let distinct: std::collections::HashSet<u8> = configured.iter().copied().collect();
    if distinct.len() != configured.len() {
        bail!("GPIO pins must all be different");
    }
    Ok(())
}
/// Stable updater entry point. Each release owns migration into its own schema.
/// Preserve recognized compatible values; report fields that need defaults.
///
/// Generic on purpose: start from the defaults, put every key of the old file
/// in on its own, and keep it only if the whole object still reads as
/// `Settings` and passes the field rules. A field added later is carried over
/// without anybody having to remember a migration arm for it (the missing arm
/// for `hdmi_connector` once reset that setting at every update).
pub fn migrate(data_dir: &Path, output: &Path) -> Result<Vec<String>> {
    let old: serde_json::Value = match fs::read(data_dir.join("settings.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
        Err(e) => return Err(e.into()),
    };
    let (next, warnings) = merge_into_defaults(&old, &data_dir.join("images"))?;
    atomic_write(output, &serde_json::to_vec_pretty(&next)?)?;
    Ok(warnings)
}
/// Settings that came from somewhere else (an older release, a backup from
/// another Pi): `bytes` is a `settings.json`. What does not fit this release
/// is replaced by its default; the warnings say what. Nothing is saved here.
pub fn parse_import(bytes: &[u8], images: &Path) -> Result<(Settings, Vec<String>)> {
    anyhow::ensure!(
        bytes.len() <= 64 * 1024,
        "That file is too big to be a settings file"
    );
    let value: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|_| anyhow::anyhow!("That is not a settings file (not valid JSON)"))?;
    anyhow::ensure!(
        value.as_object().is_some_and(|o| !o.is_empty()),
        "That is not a settings file"
    );
    let (settings, mut warnings) = merge_into_defaults(&value, images)?;
    // A file from another Pi must not arm the password reset unnoticed.
    if settings
        .buttons
        .iter()
        .any(|b| b.action == ButtonAction::ResetAccess)
    {
        warnings.push(
            "buttons: this file has a button that resets the passwords (held for 10 seconds)"
                .into(),
        );
    }
    Ok((settings, warnings))
}
/// The defaults with every value of `old` that is still valid put over them.
fn merge_into_defaults(old: &serde_json::Value, images: &Path) -> Result<(Settings, Vec<String>)> {
    let mut object = old
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("Settings file must contain an object"))?
        .clone();
    fill_legacy_pins(&mut object);
    let serde_json::Value::Object(mut merged) = serde_json::to_value(Settings::default())? else {
        unreachable!("Settings serialises as an object");
    };
    let mut warnings = Vec::new();
    for (key, value) in &object {
        let Some(slot) = merged.get_mut(key) else {
            warnings.push(format!(
                "{key}: not compatible with this release; default used"
            ));
            continue;
        };
        let kept = std::mem::replace(slot, value.clone());
        let accepted =
            serde_json::from_value::<Settings>(serde_json::Value::Object(merged.clone()))
                .is_ok_and(|candidate| field_rule(key, &candidate, images).is_ok());
        if !accepted {
            merged.insert(key.clone(), kept);
            warnings.push(format!(
                "{key}: not compatible with this release; default used"
            ));
        }
    }
    let mut next: Settings = serde_json::from_value(serde_json::Value::Object(merged))?;
    if next
        .fallback_image
        .as_ref()
        .is_some_and(|id| !images.join(id).is_file())
    {
        next.fallback_image = None;
    }
    // A migrated file could combine old values into a pin clash the current
    // schema forbids; drop to defaults rather than reject the whole migration.
    let configured = configured_pins(&next);
    let distinct: std::collections::HashSet<u8> = configured.iter().copied().collect();
    if distinct.len() != configured.len() {
        // A file that existed meant the hat's pins for what it did not name.
        next = with_hat_pins(next);
        next.buttons.clear();
        warnings.push("conflicting GPIO pins; defaults used".into());
    }
    Ok((next, warnings))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_paths_and_invalid_modes() {
        for s in ["../a.png", "/a.png", "a/b.png", "a.png\n", "a..png"] {
            assert!(!valid_id(s));
        }
        assert!(valid_id("fallback-123.png"));
        for s in [
            "1920x1080@60",
            "1920x1080@60i",
            "3840x2160@30",
            "720x576@50i",
        ] {
            assert!(valid_mode(s));
        }
        for s in [
            "1920x1080@0",
            "1920x1080@600",
            "1920x1080@60p",
            "1920x1080@i",
            "auto\n",
        ] {
            assert!(!valid_mode(s));
        }
    }
    #[test]
    fn a_new_install_has_no_pin_set() {
        let s = Settings::default();
        assert_eq!(
            [
                s.beeper_pin,
                s.power_button_pin,
                s.goggles_led_pin,
                s.video_led_pin,
                s.hdmi_led_pin
            ],
            [None; 5]
        );
        assert!(s.buttons.is_empty());
        // The first start writes exactly that.
        let f = crate::update::tests::Fixture::new();
        let store = Store::open(f.0.clone()).unwrap();
        assert_eq!(store.get(), Settings::default());
    }
    /// A file written before the hat became optional kept the hat's pins for
    /// every key it did not name; an update must not switch them off.
    #[test]
    fn a_stored_file_without_a_pin_key_keeps_the_hat_pins() {
        let hat = [
            Some(crate::hardware::DEFAULT_BEEPER_PIN),
            Some(crate::hardware::DEFAULT_POWER_BUTTON_PIN),
            Some(crate::hardware::DEFAULT_GOGGLES_LED_PIN),
            Some(crate::hardware::DEFAULT_VIDEO_LED_PIN),
            Some(crate::hardware::DEFAULT_HDMI_LED_PIN),
        ];
        let pins = |s: &Settings| {
            [
                s.beeper_pin,
                s.power_button_pin,
                s.goggles_led_pin,
                s.video_led_pin,
                s.hdmi_led_pin,
            ]
        };
        // Start (the file is read as it is) ...
        let f = crate::update::tests::Fixture::new();
        fs::write(f.0.join("settings.json"), br#"{"stream_enabled":true}"#).unwrap();
        let store = Store::open(f.0.clone()).unwrap();
        assert_eq!(pins(&store.get()), hat);
        assert!(store.get().stream_enabled);
        // ... update (migration) and import of such a file ...
        let output = f.0.join("migrated.json");
        assert!(migrate(&f.0, &output).unwrap().is_empty());
        let migrated: Settings = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
        assert_eq!(pins(&migrated), hat);
        let (imported, warnings) =
            parse_import(br#"{"stream_enabled":true}"#, &f.0.join("images")).unwrap();
        assert!(warnings.is_empty());
        assert_eq!(pins(&imported), hat);
        // ... but a key that is there stays: off (null) is a choice, a pin is a pin.
        let source = br#"{"beeper_pin":null,"power_button_pin":3,"goggles_led_pin":null,
            "video_led_pin":null,"hdmi_led_pin":null}"#;
        fs::write(f.0.join("settings.json"), source).unwrap();
        assert!(migrate(&f.0, &output).unwrap().is_empty());
        let migrated: Settings = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
        assert_eq!(pins(&migrated), [None, Some(3), None, None, None]);
        let store = Store::open(f.0.clone()).unwrap();
        assert_eq!(pins(&store.get()), [None, Some(3), None, None, None]);
        // An empty object is no stored file: the defaults of a new install.
        let (empty, _) = merge_into_defaults(&serde_json::json!({}), &f.0.join("images")).unwrap();
        assert_eq!(pins(&empty), [None; 5]);
    }
    #[test]
    fn a_file_beyond_reading_keeps_the_hat_pins_and_an_import_warns_about_a_reset_button() {
        // Not JSON at all: a settings file existed, so the hat's pins, as before.
        let f = crate::update::tests::Fixture::new();
        fs::write(f.0.join("settings.json"), b"{ not json").unwrap();
        let store = Store::open(f.0.clone()).unwrap();
        assert_eq!(
            store.get().beeper_pin,
            Some(crate::hardware::DEFAULT_BEEPER_PIN)
        );
        assert_eq!(
            store.get().power_button_pin,
            Some(crate::hardware::DEFAULT_POWER_BUTTON_PIN)
        );
        // A file from another Pi must not arm the password reset unnoticed.
        let images = f.0.join("images");
        let with = br#"{"buttons":[{"pin":5,"action":"reset_access","hold_ms":10000}]}"#;
        let (imported, warnings) = parse_import(with, &images).unwrap();
        assert_eq!(imported.buttons.len(), 1);
        assert!(
            warnings.iter().any(|w| w.contains("resets the passwords")),
            "{warnings:?}"
        );
        let without = br#"{"buttons":[{"pin":5,"action":"reboot","hold_ms":2000}]}"#;
        assert!(parse_import(without, &images).unwrap().1.is_empty());
    }
    #[test]
    fn rejects_out_of_range_and_conflicting_pins() {
        let f = crate::update::tests::Fixture::new();
        let store = Store::open(f.0.clone()).unwrap();
        let mut s = store.get();
        s.beeper_pin = Some(1);
        assert!(store.save(s.clone()).is_err());
        s.beeper_pin = Some(21);
        s.power_button_pin = Some(21);
        assert!(store.save(s.clone()).is_err());
        s.power_button_pin = Some(19);
        store.save(s).unwrap();
        assert_eq!(store.get().beeper_pin, Some(21));
    }
    #[test]
    fn led_pins_reject_conflicts_across_all_gpio_features() {
        let f = crate::update::tests::Fixture::new();
        let store = Store::open(f.0.clone()).unwrap();
        let mut s = store.get();
        s.goggles_led_pin = Some(20);
        s.video_led_pin = Some(21);
        s.hdmi_led_pin = Some(20);
        assert!(store.save(s.clone()).is_err());
        s.hdmi_led_pin = Some(22);
        store.save(s).unwrap();
        let saved = store.get();
        assert_eq!(saved.goggles_led_pin, Some(20));
        assert_eq!(saved.video_led_pin, Some(21));
        assert_eq!(saved.hdmi_led_pin, Some(22));
    }
    #[test]
    fn migration_preserves_gpio_pins_and_defaults_conflicts() {
        let f = crate::update::tests::Fixture::new();
        let source = br#"{"beeper_pin":6,"power_button_pin":19,"beep_until_time_synced":true}"#;
        fs::write(f.0.join("settings.json"), source).unwrap();
        let output = f.0.join("migrated.json");
        let warnings = migrate(&f.0, &output).unwrap();
        assert!(warnings.is_empty());
        let migrated: Settings = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
        assert_eq!(migrated.beeper_pin, Some(6));
        assert!(migrated.beep_until_time_synced);
        assert!(!Settings::default().beep_until_time_synced);

        // A settings.json from a release that still had the LED feature
        // carries fields this schema no longer recognizes; migration should
        // report them as incompatible and fall back to defaults, not fail.
        let with_removed_led_fields =
            br#"{"beeper_pin":6,"led_pin":10,"led_low_bitrate_mbps":2.5,"led_brightness":45}"#;
        fs::write(f.0.join("settings.json"), with_removed_led_fields).unwrap();
        let warnings = migrate(&f.0, &output).unwrap();
        assert_eq!(warnings.len(), 3);
        let migrated: Settings = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
        assert_eq!(migrated.beeper_pin, Some(6));

        let conflicting = br#"{"beeper_pin":6,"power_button_pin":6}"#;
        fs::write(f.0.join("settings.json"), conflicting).unwrap();
        let warnings = migrate(&f.0, &output).unwrap();
        assert!(warnings.iter().any(|w| w.contains("conflicting")));
        let migrated: Settings = serde_json::from_slice(&fs::read(output).unwrap()).unwrap();
        // A file that existed: the hat's pins, as before pins became optional.
        assert_eq!(
            migrated.beeper_pin,
            Some(crate::hardware::DEFAULT_BEEPER_PIN)
        );
        assert_eq!(
            migrated.power_button_pin,
            Some(crate::hardware::DEFAULT_POWER_BUTTON_PIN)
        );
    }
    /// Every field of the current schema has to survive a migration to the
    /// same schema. `hdmi_connector` was once missing from `migrate`, so each
    /// update (and each switch back) reset a chosen HDMI output to automatic.
    /// The check below fails for any future field added without a `migrate` arm.
    #[test]
    fn migration_keeps_every_field_of_the_current_schema() {
        let f = crate::update::tests::Fixture::new();
        fs::create_dir(f.0.join("images")).unwrap();
        fs::write(f.0.join("images/custom.png"), "image").unwrap();
        let custom = Settings {
            goggles: "goggles2".into(),
            hdmi_mode: "1920x1080@60".into(),
            hdmi_connector: Some(44),
            fallback_image: Some("custom.png".into()),
            preview_enabled: false,
            beeper_pin: Some(5),
            power_button_pin: Some(13),
            goggles_led_pin: Some(20),
            video_led_pin: Some(21),
            hdmi_led_pin: Some(22),
            beep_until_time_synced: true,
            buttons: vec![GpioButton {
                pin: 9,
                action: ButtonAction::SaveClip,
                hold_ms: 1000,
                script: None,
            }],
            stream_enabled: true,
            stream_quality: "event".into(),
            auto_record: true,
            crash_buffer: true,
            record_to_usb: true,
            wifi_always_ap: false,
            terminal_enabled: true,
            stretch_live: true,
            stretch_usb: true,
            panel_enabled: false,
            panel_scale: 150,
        };
        let defaults = serde_json::to_value(Settings::default()).unwrap();
        let wanted = serde_json::to_value(&custom).unwrap();
        for (key, value) in wanted.as_object().unwrap() {
            assert_ne!(
                value, &defaults[key],
                "{key} equals its default in this test, so a missing migrate arm would go unnoticed"
            );
        }
        fs::write(
            f.0.join("settings.json"),
            serde_json::to_vec(&custom).unwrap(),
        )
        .unwrap();
        let output = f.0.join("migrated.json");
        assert!(migrate(&f.0, &output).unwrap().is_empty());
        let migrated: Settings = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
        assert_eq!(migrated, custom);

        fs::write(f.0.join("settings.json"), br#"{"hdmi_connector":null}"#).unwrap();
        assert!(migrate(&f.0, &output).unwrap().is_empty());
        let migrated: Settings = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
        assert_eq!(migrated.hdmi_connector, None);
        fs::write(f.0.join("settings.json"), br#"{"hdmi_connector":"x"}"#).unwrap();
        assert_eq!(migrate(&f.0, &output).unwrap().len(), 1);
    }
    /// The panel switch is on for a settings file from before it existed (an
    /// update), and an "off" survives the next update.
    #[test]
    fn the_touch_panel_is_on_unless_switched_off() {
        assert!(Settings::default().panel_enabled);
        let f = crate::update::tests::Fixture::new();
        let output = f.0.join("migrated.json");
        fs::write(f.0.join("settings.json"), br#"{"stretch_usb":true}"#).unwrap();
        assert!(migrate(&f.0, &output).unwrap().is_empty());
        let migrated: Settings = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
        assert!(migrated.panel_enabled, "an older file gets the default");
        fs::write(f.0.join("settings.json"), br#"{"panel_enabled":false}"#).unwrap();
        assert!(migrate(&f.0, &output).unwrap().is_empty());
        let migrated: Settings = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
        assert!(!migrated.panel_enabled);
        // Read straight from a stored file too (no migration step).
        assert!(
            parse_stored(br#"{"stretch_usb":true}"#)
                .unwrap()
                .panel_enabled
        );
        // A size this release does not offer falls back to the default.
        fs::write(f.0.join("settings.json"), br#"{"panel_scale":333}"#).unwrap();
        assert_eq!(migrate(&f.0, &output).unwrap().len(), 1);
        let migrated: Settings = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
        assert_eq!(migrated.panel_scale, 125);
        assert!(valid_panel_scale(150) && !valid_panel_scale(0));
    }
    #[test]
    fn terminal_is_off_by_default_and_survives_migration() {
        assert!(!Settings::default().terminal_enabled);
        let f = crate::update::tests::Fixture::new();
        fs::write(f.0.join("settings.json"), br#"{"terminal_enabled":true}"#).unwrap();
        let output = f.0.join("migrated.json");
        assert!(migrate(&f.0, &output).unwrap().is_empty());
        let migrated: Settings = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
        assert!(migrated.terminal_enabled);
    }
    #[test]
    fn migration_preserves_images_and_reports_incompatible_values() {
        let f = crate::update::tests::Fixture::new();
        fs::create_dir(f.0.join("images")).unwrap();
        fs::write(f.0.join("images/custom.png"), "image").unwrap();
        let source =
            br#"{"hdmi_mode":"invalid","preview_enabled":false,"fallback_image":"custom.png"}"#;
        fs::write(f.0.join("settings.json"), source).unwrap();
        let output = f.0.join("migrated.json");
        let warnings = migrate(&f.0, &output).unwrap();
        assert_eq!(warnings.len(), 1);
        let migrated: Settings = serde_json::from_slice(&fs::read(output).unwrap()).unwrap();
        assert_eq!(migrated.hdmi_mode, "auto");
        assert!(!migrated.preview_enabled);
        assert_eq!(migrated.fallback_image.as_deref(), Some("custom.png"));
        assert_eq!(fs::read(f.0.join("settings.json")).unwrap(), source);
    }

    fn scratch_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ungoggled-settings-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn built_in_files_are_only_written_when_they_differ() {
        let dir = scratch_dir("write-if-changed");
        let file = dir.join("video.h264");
        write_if_changed(&file, b"first").unwrap();
        let before = fs::metadata(&file).unwrap().modified().unwrap();
        std::thread::sleep(Duration::from_millis(20));
        write_if_changed(&file, b"first").unwrap();
        assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), before);
        write_if_changed(&file, b"second").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"second");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_second_start_leaves_the_built_in_videos_alone() {
        let dir = scratch_dir("second-start");
        Store::open(dir.clone()).unwrap();
        let video = dir.join("images/default-loop.h264");
        let before = fs::metadata(&video).unwrap().modified().unwrap();
        std::thread::sleep(Duration::from_millis(20));
        Store::open(dir.clone()).unwrap();
        assert_eq!(fs::metadata(&video).unwrap().modified().unwrap(), before);
        // A damaged copy is put back.
        fs::write(&video, b"damaged").unwrap();
        Store::open(dir.clone()).unwrap();
        assert!(fs::read(&video).unwrap().len() > 1000);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_failed_write_leaves_no_temporary_file_and_the_old_content() {
        let dir = scratch_dir("failed-write");
        let file = dir.join("settings.json");
        atomic_write(&file, b"old").unwrap();
        // A directory in the way of the final name makes the rename fail.
        let blocked = dir.join("blocked.json");
        fs::create_dir_all(blocked.join("inside")).unwrap();
        assert!(atomic_write(&blocked, b"new").is_err());
        let names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(names.iter().all(|n| !n.contains(".tmp-")), "{names:?}");
        assert_eq!(fs::read(&file).unwrap(), b"old");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn old_temporary_files_of_dead_writes_are_cleaned_up_but_not_fresh_ones() {
        let dir = scratch_dir("stale");
        fs::create_dir_all(dir.join("images")).unwrap();
        let stale = dir.join("images/default-loop.tmp-424242");
        let fresh = dir.join("settings.tmp-515151");
        let keep = dir.join("images/not-a-temp-file.tmp-abc");
        for f in [&stale, &fresh, &keep] {
            fs::write(f, b"x").unwrap();
        }
        let long_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
        fs::File::options()
            .write(true)
            .open(&stale)
            .unwrap()
            .set_modified(long_ago)
            .unwrap();
        remove_stale_temp_files(&dir);
        assert!(!stale.exists());
        assert!(fresh.exists(), "might belong to a write in progress");
        assert!(keep.exists(), "only .tmp-<pid> names are ours");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_cut_short_video_conversion_is_cleaned_up_after_a_minute() {
        let dir = scratch_dir("upload-leftover");
        fs::create_dir_all(dir.join("images")).unwrap();
        let old_mp4 = dir.join("images/.upload-1700000000.mp4");
        let old_part = dir.join("images/.upload-1700000000.part");
        let fresh = dir.join("images/.upload-1800000000.mp4");
        let user_file = dir.join("images/my-upload.mp4");
        for f in [&old_mp4, &old_part, &fresh, &user_file] {
            fs::write(f, b"x").unwrap();
        }
        let long_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
        for f in [&old_mp4, &old_part, &user_file] {
            fs::File::options()
                .write(true)
                .open(f)
                .unwrap()
                .set_modified(long_ago)
                .unwrap();
        }
        remove_stale_temp_files(&dir);
        assert!(!old_mp4.exists() && !old_part.exists());
        assert!(fresh.exists(), "a conversion may be running");
        assert!(user_file.exists(), "only .upload-* names are ours");
        fs::remove_dir_all(&dir).unwrap();
    }

    fn button(pin: u8, action: ButtonAction) -> GpioButton {
        GpioButton {
            pin,
            action,
            hold_ms: 0,
            script: None,
        }
    }
    fn temp_store(name: &str) -> Store {
        let dir = std::env::temp_dir().join(format!("ungoggled-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Store::open(dir).unwrap()
    }

    #[test]
    fn buttons_are_saved_and_survive_a_reload() {
        let store = temp_store("buttons-save");
        let mut s = store.get();
        assert!(s.buttons.is_empty(), "none by default");
        s.buttons = vec![
            GpioButton {
                hold_ms: 2000,
                ..button(5, ButtonAction::Shutdown)
            },
            button(7, ButtonAction::SaveClip),
            GpioButton {
                script: Some("lights.sh".into()),
                ..button(12, ButtonAction::Script)
            },
        ];
        store.save(s.clone()).unwrap();
        assert_eq!(
            Store::open(store.dir.clone()).unwrap().get().buttons,
            s.buttons
        );
        // The wire format the web interface uses.
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["buttons"][0]["action"], "shutdown");
        assert_eq!(json["buttons"][1]["action"], "save_clip");
        assert_eq!(json["buttons"][2]["script"], "lights.sh");
    }

    #[test]
    fn button_settings_are_validated() {
        let store = temp_store("buttons-validate");
        // The hat's pins are set, so a button can clash with each of them.
        let with = |buttons: Vec<GpioButton>| Settings {
            buttons,
            beeper_pin: Some(crate::hardware::DEFAULT_BEEPER_PIN),
            power_button_pin: Some(crate::hardware::DEFAULT_POWER_BUTTON_PIN),
            goggles_led_pin: Some(crate::hardware::DEFAULT_GOGGLES_LED_PIN),
            ..store.get()
        };
        // Pin clash with an LED (17), with the power button (19), between two.
        for clash in [17, 19, 6] {
            assert!(
                store
                    .save(with(vec![button(clash, ButtonAction::Reboot)]))
                    .is_err()
            );
        }
        assert!(
            store
                .save(with(vec![
                    button(5, ButtonAction::Reboot),
                    button(5, ButtonAction::SaveClip)
                ]))
                .is_err()
        );
        assert!(
            store
                .save(with(vec![button(28, ButtonAction::Reboot)]))
                .is_err()
        );
        assert!(
            store
                .save(with(vec![button(1, ButtonAction::Reboot)]))
                .is_err()
        );
        let many: Vec<_> = (0..5)
            .map(|i| button(2 + i, ButtonAction::SaveClip))
            .collect();
        assert!(store.save(with(many)).is_err(), "at most four");
        let held_forever = GpioButton {
            hold_ms: MAX_HOLD_MS + 1,
            ..button(5, ButtonAction::Shutdown)
        };
        assert!(store.save(with(vec![held_forever])).is_err());
        // The password reset is held for exactly ten seconds, never less.
        for hold_ms in [0, 2000, 9999] {
            let quick = GpioButton {
                hold_ms,
                ..button(5, ButtonAction::ResetAccess)
            };
            assert!(store.save(with(vec![quick])).is_err(), "{hold_ms}");
        }
        let reset = GpioButton {
            hold_ms: ACCESS_RESET_HOLD_MS,
            ..button(5, ButtonAction::ResetAccess)
        };
        store.save(with(vec![reset])).unwrap();
        store.save(with(Vec::new())).unwrap();
        // Scripts: a plain file name, only for script buttons.
        for bad in ["", "../x", "a/b", ".hidden", "a b", "x;rm"] {
            let b = GpioButton {
                script: Some(bad.into()),
                ..button(5, ButtonAction::Script)
            };
            assert!(store.save(with(vec![b])).is_err(), "{bad:?}");
        }
        assert!(
            store
                .save(with(vec![button(5, ButtonAction::Script)]))
                .is_err()
        );
        let stray = GpioButton {
            script: Some("a.sh".into()),
            ..button(5, ButtonAction::Reboot)
        };
        assert!(store.save(with(vec![stray])).is_err());
        // The file did not change by any of the refused saves.
        assert!(store.get().buttons.is_empty());
        assert!(
            store
                .save(with(vec![button(5, ButtonAction::Reboot)]))
                .is_ok()
        );
    }

    #[test]
    fn an_old_settings_file_without_buttons_still_loads() {
        let store = temp_store("buttons-old");
        let mut json = serde_json::to_value(store.get()).unwrap();
        json.as_object_mut().unwrap().remove("buttons");
        let s: Settings = serde_json::from_value(json).unwrap();
        assert!(s.buttons.is_empty());
    }

    #[test]
    fn migration_keeps_good_buttons_and_drops_conflicting_ones() {
        let dir =
            std::env::temp_dir().join(format!("ungoggled-buttons-migrate-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let out = dir.join("out.json");
        fs::write(
            dir.join("settings.json"),
            r#"{"buttons":[{"pin":5,"action":"shutdown","hold_ms":2000}]}"#,
        )
        .unwrap();
        assert!(migrate(&dir, &out).unwrap().is_empty());
        let kept: Settings = serde_json::from_slice(&fs::read(&out).unwrap()).unwrap();
        assert_eq!(kept.buttons.len(), 1);
        // A pin used twice falls back to the defaults, buttons included.
        fs::write(
            dir.join("settings.json"),
            r#"{"buttons":[{"pin":17,"action":"reboot"}]}"#,
        )
        .unwrap();
        let warnings = migrate(&dir, &out).unwrap();
        assert!(
            warnings.iter().any(|w| w.contains("conflicting")),
            "{warnings:?}"
        );
        let reset: Settings = serde_json::from_slice(&fs::read(&out).unwrap()).unwrap();
        assert!(reset.buttons.is_empty());
        // Nonsense is reported, not trusted.
        fs::write(
            dir.join("settings.json"),
            r#"{"buttons":[{"pin":5,"action":"format_disk"}]}"#,
        )
        .unwrap();
        assert!(
            migrate(&dir, &out)
                .unwrap()
                .iter()
                .any(|w| w.starts_with("buttons:"))
        );
    }

    #[test]
    fn the_goggles_type_is_validated_saved_and_defaults_to_automatic() {
        let store = temp_store("goggles-type");
        assert_eq!(store.get().goggles, "auto");
        for ok in ["goggles3", "goggles2", "v1v2", "auto"] {
            let s = Settings {
                goggles: ok.into(),
                ..store.get()
            };
            assert!(store.save(s).is_ok(), "{ok}");
            assert_eq!(Store::open(store.dir.clone()).unwrap().get().goggles, ok);
        }
        for bad in ["", "Goggles3", "goggles 2", "v1", "auto\n", "o4"] {
            let s = Settings {
                goggles: bad.into(),
                ..store.get()
            };
            assert!(store.save(s).is_err(), "{bad:?}");
        }
        assert_eq!(store.get().goggles, "auto", "refused saves change nothing");
        // An old settings file without the field is automatic.
        let mut json = serde_json::to_value(store.get()).unwrap();
        json.as_object_mut().unwrap().remove("goggles");
        let old: Settings = serde_json::from_value(json).unwrap();
        assert_eq!(old.goggles, "auto");
    }

    #[test]
    fn a_damaged_settings_file_does_not_stop_the_service() {
        let dir = std::env::temp_dir().join(format!("ungoggled-damaged-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        // Not JSON at all.
        fs::write(dir.join("settings.json"), "{ this is not json").unwrap();
        let store = Store::open(dir.clone()).unwrap();
        // A file existed: the hat's pins, as before pins became optional.
        assert_eq!(store.get(), with_hat_pins(Settings::default()));
        let copies: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("settings.json.bad-")
            })
            .collect();
        assert_eq!(copies.len(), 1, "the damaged file is kept");
        assert_eq!(fs::read(copies[0].path()).unwrap(), b"{ this is not json");
        // The file on disk is clean again.
        assert_eq!(
            serde_json::from_slice::<Settings>(&fs::read(dir.join("settings.json")).unwrap())
                .unwrap(),
            with_hat_pins(Settings::default())
        );
        assert!(!dir.join("settings.json.migrated").exists());
    }

    #[test]
    fn a_settings_file_with_a_field_this_build_does_not_know_keeps_the_rest() {
        let dir = std::env::temp_dir().join(format!("ungoggled-newer-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        // Written by a later release (a downgrade): one unknown field, the owner's real choices.
        fs::write(
            dir.join("settings.json"),
            r#"{"hdmi_mode":"1920x1080@60","goggles":"goggles2","from_the_future":1}"#,
        )
        .unwrap();
        let store = Store::open(dir.clone()).unwrap();
        assert_eq!(store.get().hdmi_mode, "1920x1080@60");
        assert_eq!(store.get().goggles, "goggles2");
        // Many restarts do not pile up copies.
        for _ in 0..6 {
            fs::write(dir.join("settings.json"), "broken").unwrap();
            Store::open(dir.clone()).unwrap();
        }
        let copies = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("settings.json.bad-")
            })
            .count();
        assert!(copies <= 3, "{copies} copies");
    }

    #[test]
    fn only_progressive_4k_at_50_hz_or_more_counts_as_4k60() {
        for yes in [
            "3840x2160@60",
            "3840x2160@50",
            "4096x2160@60",
            "3840x2880@60",
        ] {
            assert!(is_4k60(yes), "{yes}");
        }
        for no in [
            "3840x2160@30",
            "2560x1440@144",
            "1920x1080@60",
            "3840x2160@60i",
            "auto",
            "",
            "x@",
            "3840x2160",
        ] {
            assert!(!is_4k60(no), "{no}");
        }
    }

    #[test]
    fn every_button_action_has_a_stable_name() {
        for (name, action) in [
            ("shutdown", ButtonAction::Shutdown),
            ("reboot", ButtonAction::Reboot),
            ("save_clip", ButtonAction::SaveClip),
            ("toggle_recording", ButtonAction::ToggleRecording),
            ("restart_receiver", ButtonAction::RestartReceiver),
            ("replay_clip", ButtonAction::ReplayClip),
            ("toggle_stream", ButtonAction::ToggleStream),
            ("stop_playback", ButtonAction::StopPlayback),
            ("next_idle_screen", ButtonAction::NextIdleScreen),
            ("script", ButtonAction::Script),
            ("reset_access", ButtonAction::ResetAccess),
        ] {
            let button: GpioButton =
                serde_json::from_str(&format!(r#"{{"pin":26,"action":"{name}"}}"#)).unwrap();
            assert_eq!(button.action, action, "{name}");
            assert_eq!(serde_json::to_value(action).unwrap(), name);
        }
    }

    #[test]
    fn an_imported_file_is_read_as_tolerantly_as_an_update_reads_it() {
        let dir = std::env::temp_dir().join(format!("ungoggled-import-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("images")).unwrap();
        let images = dir.join("images");
        // An export of this release comes back unchanged.
        let mine = Settings {
            auto_record: true,
            hdmi_connector: Some(44),
            stream_quality: "event".into(),
            // The built-in idle videos are not in this test directory.
            fallback_image: None,
            ..Settings::default()
        };
        let (got, warnings) =
            parse_import(&serde_json::to_vec_pretty(&mine).unwrap(), &images).unwrap();
        assert_eq!(got, mine);
        assert!(warnings.is_empty(), "{warnings:?}");
        // A file from elsewhere: good values kept, bad and unknown ones named.
        let (got, warnings) = parse_import(
            br#"{"crash_buffer":true,"beeper_pin":99,"fallback_image":"gone.png","future_thing":1}"#,
            &images,
        )
        .unwrap();
        assert!(got.crash_buffer);
        assert_eq!(got.beeper_pin, Settings::default().beeper_pin);
        assert_eq!(got.fallback_image, None);
        for key in ["beeper_pin", "fallback_image", "future_thing"] {
            assert!(
                warnings.iter().any(|w| w.starts_with(&format!("{key}:"))),
                "{key}: {warnings:?}"
            );
        }
        // Not a settings file at all.
        for bad in [&b"not json"[..], b"[1,2]", b"{}", b"\"text\"", b"null"] {
            assert!(parse_import(bad, &images).is_err(), "{bad:?}");
        }
        assert!(parse_import(&vec![b' '; 70_000], &images).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn migration_is_generic_and_rejects_bad_values_one_field_at_a_time() {
        let dir = std::env::temp_dir().join(format!("ungoggled-generic-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("images")).unwrap();
        let out = dir.join("out.json");
        fs::write(
            dir.join("settings.json"),
            r#"{"hdmi_connector":44,"stream_quality":"bogus","auto_record":true,
                "beeper_pin":99,"stretch_live":"yes","hdmi_led_pin":null,"nonsense":1}"#,
        )
        .unwrap();
        let warnings = migrate(&dir, &out).unwrap();
        let got: Settings = serde_json::from_slice(&fs::read(&out).unwrap()).unwrap();
        assert_eq!(got.hdmi_connector, Some(44), "a good value is carried over");
        assert!(got.auto_record);
        assert_eq!(got.hdmi_led_pin, None, "null for an optional pin is kept");
        assert_eq!(
            got.stream_quality, "high",
            "a bad value falls back to the default"
        );
        assert_eq!(got.beeper_pin, Settings::default().beeper_pin);
        assert!(!got.stretch_live, "wrong type: default");
        for key in ["stream_quality", "beeper_pin", "stretch_live", "nonsense"] {
            assert!(
                warnings.iter().any(|w| w.starts_with(&format!("{key}:"))),
                "{key}: {warnings:?}"
            );
        }
        assert_eq!(warnings.len(), 4, "{warnings:?}");
        let _ = fs::remove_dir_all(&dir);
    }
}

/// The same setting lives in more than one hand-kept place; a field that is in
/// the Rust struct but not in the web types or the screenshot mock is how
/// "Fix missing auto_record field in TypeScript Settings type" happened.
#[cfg(test)]
mod schema_copies {
    use super::*;

    const TYPES_TS: &str = include_str!("../web/src/types.ts");
    const MOCK_API: &str = include_str!("../scripts/readme-screenshots/mock_api.py");
    const DIAG_RS: &str = include_str!("diag.rs");

    /// The part of the mock that answers `/api/settings` (`def settings()`).
    fn mock_settings_function() -> &'static str {
        let from = MOCK_API
            .find("def settings()")
            .expect("mock has no settings()");
        let body = &MOCK_API[from..];
        body.find("\n\n\ndef ").map_or(body, |end| &body[..end])
    }

    /// The status keys diag.rs reads: the `WATCHED` list, and what the
    /// heartbeat summary and the power code look up (`num("k")`, `int("k")`,
    /// `text("k")`, `s["k"]`, `event.get("k")`). Taken from the source itself,
    /// so a key added there is checked without anybody remembering this test.
    fn status_keys_read_by_diag() -> Vec<String> {
        let mut keys = Vec::new();
        let watched = DIAG_RS
            .split("const WATCHED")
            .nth(1)
            .and_then(|s| s.split("];").next())
            .expect("no WATCHED list in diag.rs");
        keys.extend(watched.split('"').skip(1).step_by(2).map(str::to_owned));
        // Only the part before the tests: their own fixtures are not reads.
        let code = DIAG_RS.split("#[cfg(test)]").next().unwrap_or(DIAG_RS);
        for marker in [
            "num(\"",
            "int(\"",
            "text(\"",
            "s[\"",
            "event.get(\"",
            "event[\"",
        ] {
            for chunk in code.split(marker).skip(1) {
                if let Some(key) = chunk.split('"').next()
                    && !key.is_empty()
                    && key
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b == b'_' || b.is_ascii_digit())
                {
                    keys.push(key.to_owned());
                }
            }
        }
        keys.sort();
        keys.dedup();
        keys
    }

    /// The property names of `export type <name> = { ... };` in types.ts.
    fn ts_keys(name: &str) -> Vec<String> {
        let start = TYPES_TS
            .find(&format!("export type {name} = {{"))
            .unwrap_or_else(|| panic!("no type {name} in types.ts"));
        let body = &TYPES_TS[start..];
        let end = body.find("\n};").expect("type does not end");
        body[..end]
            .lines()
            .skip(1)
            .filter_map(|line| {
                let line = line.trim();
                let (key, _) = line.split_once(':')?;
                let key = key.trim_end_matches('?');
                (!key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                    .then(|| key.to_owned())
            })
            .collect()
    }

    #[test]
    fn every_setting_is_in_the_web_types_and_the_screenshot_mock() {
        let json = serde_json::to_value(Settings::default()).unwrap();
        let in_ts = ts_keys("Settings");
        for key in json.as_object().unwrap().keys() {
            assert!(
                in_ts.contains(key),
                "setting `{key}` is missing from `type Settings` in web/src/types.ts"
            );
            assert!(
                mock_settings_function().contains(&format!("\"{key}\"")),
                "setting `{key}` is missing from `def settings()` in scripts/readme-screenshots/mock_api.py"
            );
        }
        for key in &in_ts {
            assert!(
                json.get(key).is_some(),
                "`{key}` is in the web `Settings` type but not a setting any more"
            );
        }
    }

    /// The status is an untyped JSON object that events are merged into; the
    /// keys the log and the beeper read from it must be declared for the web.
    #[test]
    fn the_status_keys_the_log_reads_are_in_the_web_status_type() {
        let in_ts = ts_keys("Status");
        let read = status_keys_read_by_diag();
        assert!(
            read.len() > 12 && read.iter().any(|k| k == "temperature_c"),
            "the key scan found too little: {read:?}"
        );
        for key in &read {
            assert!(
                in_ts.iter().any(|k| k == key),
                "status key `{key}` (read in diag.rs) is missing from `type Status` in web/src/types.ts"
            );
        }
    }
}
