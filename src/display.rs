//! Set the HDMI scanout mode independently of the changing camera resolution.
//!
//! DRM master: whoever holds it may change what the screens show; the live
//! decoder's kmssink and mpv need it while they run. Opening the card makes a
//! file the master by itself when nobody holds it, so every file opened here
//! gives that up at once and takes it only for the moment it sets an output
//! (`MASTER` keeps this process's own users from getting in each other's
//! way). A file that kept it would lock HDMI out (0.3.67-0.3.70).
use anyhow::{Context, Result, bail};
use drm::{
    Device as _,
    buffer::DrmFourcc,
    control::{Device as _, Mode, ModeFlags, connector, crtc, dumbbuffer::DumbBuffer, framebuffer},
};
use std::{
    fs::{self, File, OpenOptions},
    os::fd::{AsFd, BorrowedFd},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

/// Taken around every moment this process holds the DRM master, so the
/// picture, the black outputs and the touch panel's display server never
/// take it from one another (a second taker would just fail).
static MASTER: Mutex<()> = Mutex::new(());

fn master_lock() -> MutexGuard<'static, ()> {
    MASTER.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Opens a DRM card and makes sure the new file is not the master: opening
/// makes it so when nobody holds the master at that moment.
fn open_card(path: &Path) -> Result<Card> {
    let card = Card(
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .with_context(|| format!("open {}", path.display()))?,
    );
    // Not being the master (EINVAL/EACCES) is the normal case and fine.
    let _ = card.release_master_lock();
    Ok(card)
}

struct Card(File);
impl AsFd for Card {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}
impl drm::Device for Card {}
impl drm::control::Device for Card {}

pub struct Display {
    _card: Arc<Card>,
    pub info: serde_json::Value,
    /// The mode on screen, in mpv's `--drm-mode` syntax (see `mpv_mode`).
    pub mpv_mode: String,
    /// The connector the picture is on (KMS id, as kmssink's `connector-id`).
    pub connector: u32,
    upgrade: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    // The DRM file owns the black primary framebuffer and its backing buffer.
    // Keep it open across decoder restarts; kmssink owns only the video overlay.
}

/// One HDMI-A connector as the automatic choice sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Port {
    pub id: u32,
    /// The kernel reads it as connected. The image forces HDMI-A-1 connected
    /// (`video=HDMI-A-1:1920x1080@60D` on the kernel command line, so a Pi
    /// that boots without a monitor still has a mode for the picture), so
    /// this alone does not say that a monitor is there.
    pub connected: bool,
    /// A monitor answers: its EDID could be read (as `monitor_detected` in
    /// main.rs, which the web interface shows).
    pub monitor: bool,
}

/// The connector for the picture. `requested` (chosen in Settings): that one,
/// only while it is connected (otherwise nothing, as before). Automatic: a
/// connector with a monitor wins over one that only reads "connected"; among
/// equals the one in use (`prefer`) stays, else the first. Without a monitor
/// anywhere, the forced connector keeps the picture so a monitor plugged in
/// later shows it at once.
pub fn choose(ports: &[Port], requested: Option<u32>, prefer: Option<u32>) -> Option<u32> {
    if let Some(id) = requested {
        return ports
            .iter()
            .any(|p| p.id == id && p.connected)
            .then_some(id);
    }
    let pick = |want: fn(&Port) -> bool| {
        prefer
            .filter(|id| ports.iter().any(|p| p.id == *id && want(p)))
            .or_else(|| ports.iter().find(|p| want(p)).map(|p| p.id))
    };
    pick(|p| p.connected && p.monitor).or_else(|| pick(|p| p.connected))
}

/// Whether the automatically chosen picture should leave `current`: its
/// monitor went away while another connector has one, or it is not
/// connected any more (then any connected connector is better).
pub fn should_move(ports: &[Port], current: u32) -> bool {
    choose(ports, None, Some(current)) != Some(current)
}

/// The HDMI-A connectors of `card` (`card1`) under `drm_class`
/// (`/sys/class/drm`), HDMI-A-1 first. The EDID there is what the last probe
/// read (a forced probe, `get_connector(_, true)`, reads it again).
pub fn ports(drm_class: &Path, card: &str) -> Vec<Port> {
    let mut dirs: Vec<PathBuf> = fs::read_dir(drm_class)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.starts_with(&format!("{card}-HDMI-A-")))
        })
        .map(|e| e.path())
        .collect();
    dirs.sort();
    dirs.iter()
        .filter_map(|d| {
            Some(Port {
                id: fs::read_to_string(d.join("connector_id"))
                    .ok()?
                    .trim()
                    .parse()
                    .ok()?,
                connected: fs::read_to_string(d.join("status"))
                    .is_ok_and(|s| s.trim() == "connected"),
                monitor: fs::read(d.join("edid")).is_ok_and(|e| e.len() >= 128),
            })
        })
        .collect()
}

const DRM_CLASS: &str = "/sys/class/drm";

/// `card1` for `/dev/dri/card1`.
fn card_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn interlaced(m: &Mode) -> bool {
    m.flags().contains(ModeFlags::INTERLACE)
}

/// `1920x1080@60` for progressive and `1920x1080@60i` for interlaced modes,
/// whose refresh rate is the field rate.
fn mode_id(m: &Mode) -> String {
    let scan = if interlaced(m) { "i" } else { "" };
    format!("{}x{}@{}{scan}", m.size().0, m.size().1, m.vrefresh())
}

/// `m` as mpv's `--drm-mode=WxH@R`, so USB playback keeps the mode already
/// on screen instead of switching to the monitor's preferred one (e.g. 4K
/// at 30 Hz). mpv matches R to within 0.01 Hz of its own refresh
/// calculation, repeated here, and a spec matching no mode fails mpv's
/// video output entirely, so the rounded `vrefresh` (60 for 59.94) won't do.
fn mpv_mode(m: &Mode) -> String {
    let (_, _, htotal) = m.hsync();
    let (_, _, vtotal) = m.vsync();
    let mut hz = f64::from(m.clock()) * 1000.0 / (f64::from(htotal) * f64::from(vtotal));
    if interlaced(m) {
        hz *= 2.0;
    }
    format!("{}x{}@{hz:.2}", m.size().0, m.size().1)
}

fn select_mode(modes: &[Mode], requested: &str) -> Option<Mode> {
    if requested != "auto"
        && let Some(m) = modes.iter().find(|m| mode_id(m) == requested)
    {
        return Some(*m);
    }
    // Automatic selection never picks an interlaced mode.
    let progressive = |m: &&Mode| !interlaced(m);
    modes
        .iter()
        .filter(progressive)
        .filter(|m| m.size() == (1920, 1080) && m.vrefresh() <= 60)
        .max_by_key(|m| m.vrefresh())
        .copied()
        .or_else(|| {
            modes
                .iter()
                .filter(progressive)
                .filter(|m| m.size().0 <= 1920 && m.size().1 <= 1080)
                .max_by_key(|m| (u32::from(m.size().0) * u32::from(m.size().1), m.vrefresh()))
                .copied()
        })
}

/// The display card(s): `/dev/dri/card*`, sorted.
fn card_paths() -> Result<Vec<PathBuf>> {
    let mut paths: Vec<_> = fs::read_dir("/dev/dri")?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("card"))
        .map(|e| e.path())
        .collect();
    paths.sort();
    Ok(paths)
}

impl Display {
    /// `requested`: the connector chosen in Settings (or on the command
    /// line), `None` for automatic; `prefer`: the one the picture was on
    /// last, which an automatic choice keeps while it has a monitor.
    pub fn prepare(
        requested: Option<u32>,
        prefer: Option<u32>,
        mode_request: &str,
        fallback: Option<&Path>,
    ) -> Result<Self> {
        // Only meaningful when nothing matches below: tells a connected cable
        // on the *other* micro-HDMI port apart from no cable anywhere, since
        // the fix ("move it to the port next to the USB-C power input") is
        // different from "plug in a cable".
        let mut other_connector_live = false;
        for path in card_paths()? {
            let card = open_card(&path)?;
            let Ok(resources) = card.resource_handles() else {
                continue;
            };
            let name = card_name(&path);
            // A forced probe of every HDMI-A connector first: it reads each
            // EDID again, the only sign that a monitor left the connector the
            // image forces "connected".
            let mut hdmi = Vec::new();
            for &handle in resources.connectors() {
                let con = card.get_connector(handle, true)?;
                if con.interface() == connector::Interface::HDMIA {
                    hdmi.push((handle, con));
                }
            }
            if hdmi.is_empty() {
                continue;
            }
            let monitors = ports(Path::new(DRM_CLASS), &name);
            let found: Vec<Port> = hdmi
                .iter()
                .map(|(handle, con)| {
                    let id = u32::from(*handle);
                    Port {
                        id,
                        connected: con.state() == connector::State::Connected,
                        monitor: monitors.iter().any(|p| p.id == id && p.monitor),
                    }
                })
                .collect();
            let Some(chosen) = choose(&found, requested, prefer) else {
                other_connector_live |=
                    found.iter().any(|p| p.connected && Some(p.id) != requested);
                continue;
            };
            {
                let Some((handle, con)) = hdmi.into_iter().find(|(h, _)| u32::from(*h) == chosen)
                else {
                    continue;
                };
                let mode = select_mode(con.modes(), mode_request)
                    .context("No supported progressive HDMI mode")?;
                let encoder = con
                    .current_encoder()
                    .or_else(|| con.encoders().first().copied())
                    .context("HDMI encoder missing")?;
                let encoder = card.get_encoder(encoder)?;
                let crtc = encoder
                    .crtc()
                    .or_else(|| {
                        resources
                            .filter_crtcs(encoder.possible_crtcs())
                            .first()
                            .copied()
                    })
                    .context("HDMI CRTC missing")?;
                // Always own a primary framebuffer, including when the mode is already
                // correct. The live decoder uses an overlay; its removal reveals this image.
                // The picture is drawn before the master is taken (a 4K one takes
                // seconds; kmssink or mpv starting meanwhile would find the master
                // taken); only the modeset needs it.
                let fb = (|| -> Result<framebuffer::Handle> {
                    let (w, h) = mode.size();
                    let mut buffer =
                        card.create_dumb_buffer((w.into(), h.into()), DrmFourcc::Xrgb8888, 32)?;
                    use drm::buffer::Buffer as _;
                    let pitch = buffer.pitch() as usize;
                    let pixels = crate::assets::pixels(fallback, w.into(), h.into());
                    let mut mapped = card.map_dumb_buffer(&mut buffer)?;
                    for (y, row) in pixels.chunks_exact(w as usize * 4).enumerate() {
                        mapped.as_mut()[y * pitch..y * pitch + row.len()].copy_from_slice(row);
                    }
                    drop(mapped);
                    Ok(card.add_framebuffer(&buffer, 24, 32)?)
                })()
                .context("Prepare the HDMI picture")?;
                let _master = master_lock();
                card.acquire_master_lock()
                    .context("Acquire DRM for HDMI image")?;
                let result = card.set_crtc(crtc, Some(fb), (0, 0), &[handle], Some(mode));
                let release = card.release_master_lock();
                drop(_master);
                result.context("Set HDMI mode and fallback")?;
                release?;
                let modes: Vec<_> = con.modes().iter().map(mode_id).collect();
                let info = serde_json::json!({"hdmi_width":mode.size().0,"hdmi_height":mode.size().1,"hdmi_hz":mode.vrefresh(),"hdmi_interlaced":interlaced(&mode),"hdmi_modes":modes,"hdmi_requested_mode":mode_request});
                let card = Arc::new(card);
                let upgrade = Arc::new(AtomicBool::new(false));
                let stop = Arc::new(AtomicBool::new(false));
                {
                    let preferred = mode_request.to_owned();
                    // EDID probing may block for a second on this legacy kernel.
                    // Keep it off the decoder thread and reuse the same DRM fd.
                    let probe = card.clone();
                    let pending = upgrade.clone();
                    let stopped = stop.clone();
                    // With no port chosen in settings, losing the display here
                    // may mean it moved to the *other* HDMI-A port: trigger a
                    // full re-scan instead of staying locked onto this now-dark
                    // one forever. A manually selected port, on the other hand,
                    // should keep reporting its own connection state as-is.
                    let auto = requested.is_none();
                    let name = name.clone();
                    thread::spawn(move || {
                        while !stopped.load(Ordering::Relaxed) {
                            thread::sleep(Duration::from_secs(3));
                            if stopped.load(Ordering::Relaxed) {
                                break;
                            }
                            // Forced: reads the EDID again (a monitor unplugged
                            // from the forced HDMI-A-1 shows only in it).
                            let Ok(con) = probe.get_connector(handle, true) else {
                                continue;
                            };
                            let upgraded = select_mode(con.modes(), &preferred).is_some_and(|m| {
                                m != mode && (preferred != "auto" || m.size().0 > mode.size().0)
                            });
                            // The other connectors as the kernel last saw them
                            // (a plugged-in monitor updates them by itself).
                            let moved =
                                auto && should_move(&ports(Path::new(DRM_CLASS), &name), chosen);
                            // Someone else put a framebuffer on the CRTC: the
                            // kernel console after the monitor was switched off
                            // and on (a hotplug gives it the output) or after a
                            // VT switch. Nothing of ours is on screen then, and
                            // nothing else would ever take the output back, so
                            // prepare the display again (a monitor that is
                            // still away makes that fail and be retried).
                            let taken = probe
                                .get_crtc(crtc)
                                .is_ok_and(|c| c.framebuffer() != Some(fb));
                            if upgraded || moved || taken {
                                pending.store(true, Ordering::Relaxed);
                                break;
                            }
                        }
                    });
                }
                return Ok(Self {
                    _card: card,
                    info,
                    mpv_mode: mpv_mode(&mode),
                    connector: chosen,
                    upgrade,
                    stop,
                });
            }
        }
        if requested.is_some() && other_connector_live {
            bail!(
                "A display is connected, but not to the HDMI port selected in \
                 Settings. Pick the other port there, or leave it on \"Automatic\"."
            )
        } else if requested.is_some() {
            bail!("No display connected on the HDMI port selected in Settings")
        } else {
            bail!("No display connected on either HDMI port")
        }
    }

    pub fn needs_upgrade(&self) -> bool {
        // A headless boot may expose only VGA. Upgrade when EDID arrives, but
        // keep full HD scanout stable when the monitor is temporarily unplugged.
        // Also true when the picture is no longer on the output (see `taken`).
        self.upgrade.load(Ordering::Relaxed)
    }
}
impl Drop for Display {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// No bigger than full HD: a black buffer for a 4K mode would take 33 MB.
fn small(size: (u16, u16)) -> bool {
    size.0 <= 1920 && size.1 <= 1080
}

/// The mode a black output gets: the one it shows now when that is `small`
/// (no new sync for the monitor), else the automatic choice (full HD at
/// most), else the first one listed.
fn black_mode(current: Option<Mode>, modes: &[Mode]) -> Option<Mode> {
    current
        .filter(|m| small(m.size()))
        .or_else(|| select_mode(modes, "auto"))
        .or_else(|| modes.first().copied())
}

/// What the blanker does about the outputs: `targets` are the connected
/// HDMI-A connectors other than the picture's, with the CRTC each one uses and
/// whether our black is on it already; `ours` the connectors it keeps black
/// now. Returns the connectors to set black and those whose black to drop.
pub fn blank_plan(targets: &[(u32, bool)], ours: &[u32]) -> (Vec<u32>, Vec<u32>) {
    let set = targets
        .iter()
        .filter(|(_, black)| !black)
        .map(|(id, _)| *id)
        .collect();
    let stale = ours
        .iter()
        .filter(|id| !targets.iter().any(|(t, _)| t == *id))
        .copied()
        .collect();
    (set, stale)
}

struct Black {
    connector: u32,
    crtc: crtc::Handle,
    fb: framebuffer::Handle,
    buffer: DumbBuffer,
}

/// Black on every connected HDMI output the picture is not on. Without it the
/// kernel's console emulation shows its framebuffer there: the text console,
/// and with a touch panel the panel's picture in the top-left corner (the
/// panel scans out the same framebuffer). It keeps a DRM file of its own for
/// as long as the video thread runs, so the black outlives a `Display` (which
/// is dropped while mpv plays a clip, and rebuilt for every notice). It is the
/// DRM master only for the moment it changes an output, never while kmssink
/// or mpv hold it (then nothing changes and it tries again later).
pub struct Blanker {
    card: Card,
    name: String,
    black: Vec<Black>,
}

impl Blanker {
    /// The first card with HDMI-A connectors.
    pub fn open() -> Option<Self> {
        for path in card_paths().ok()? {
            let name = card_name(&path);
            if ports(Path::new(DRM_CLASS), &name).is_empty() {
                continue;
            }
            let card = open_card(&path).ok()?;
            return Some(Self {
                card,
                name,
                black: Vec::new(),
            });
        }
        None
    }

    /// Makes every connected HDMI-A connector but `keep` black (and forgets
    /// the black of one that is now `keep` or gone). Cheap when nothing
    /// changed: the master is taken only when an output has to be set, and
    /// given back at once. `Ok(false)`: nothing to do, or someone else holds
    /// the master (kmssink, mpv): try again later.
    pub fn update(&mut self, keep: Option<u32>) -> Result<bool> {
        let resources = self.card.resource_handles()?;
        let mut targets = Vec::new();
        for &handle in resources.connectors() {
            let con = self.card.get_connector(handle, false)?;
            let id = u32::from(handle);
            if con.interface() != connector::Interface::HDMIA
                || con.state() != connector::State::Connected
                || Some(id) == keep
            {
                continue;
            }
            let crtc = con
                .current_encoder()
                .or_else(|| con.encoders().first().copied())
                .and_then(|e| self.card.get_encoder(e).ok())
                .and_then(|e| {
                    e.crtc()
                        .or_else(|| resources.filter_crtcs(e.possible_crtcs()).first().copied())
                });
            let Some(crtc) = crtc else { continue };
            let on_screen = self.card.get_crtc(crtc).ok().and_then(|c| c.framebuffer());
            let black = self
                .black
                .iter()
                .any(|b| b.connector == id && b.crtc == crtc && Some(b.fb) == on_screen);
            targets.push((id, crtc, black, con));
        }
        let ours: Vec<u32> = self.black.iter().map(|b| b.connector).collect();
        let summary: Vec<(u32, bool)> = targets.iter().map(|t| (t.0, t.2)).collect();
        let (set, stale) = blank_plan(&summary, &ours);
        if set.is_empty() && stale.is_empty() {
            return Ok(false);
        }
        let _master = master_lock();
        if self.card.acquire_master_lock().is_err() {
            return Ok(false);
        }
        let result = (|| -> Result<()> {
            // A black that is no longer wanted: its output now has the
            // picture (on a buffer of its own), or it is gone.
            for id in &stale {
                if let Some(i) = self.black.iter().position(|b| b.connector == *id) {
                    let b = self.black.remove(i);
                    let _ = self.card.destroy_framebuffer(b.fb);
                    let _ = self.card.destroy_dumb_buffer(b.buffer);
                }
            }
            for (id, crtc, _, con) in targets.iter().filter(|t| set.contains(&t.0)) {
                let current = self.card.get_crtc(*crtc).ok().and_then(|c| c.mode());
                let Some(mode) = black_mode(current, con.modes()) else {
                    continue;
                };
                let (w, h) = mode.size();
                let mut buffer =
                    self.card
                        .create_dumb_buffer((w.into(), h.into()), DrmFourcc::Xrgb8888, 32)?;
                {
                    let mut mapped = self.card.map_dumb_buffer(&mut buffer)?;
                    mapped.as_mut().fill(0);
                }
                let fb = self.card.add_framebuffer(&buffer, 24, 32)?;
                if let Err(e) =
                    self.card
                        .set_crtc(*crtc, Some(fb), (0, 0), &[con.handle()], Some(mode))
                {
                    let _ = self.card.destroy_framebuffer(fb);
                    let _ = self.card.destroy_dumb_buffer(buffer);
                    return Err(e).context("set an unused HDMI output black");
                }
                if let Some(i) = self.black.iter().position(|b| b.connector == *id) {
                    let old = self.black.remove(i);
                    let _ = self.card.destroy_framebuffer(old.fb);
                    let _ = self.card.destroy_dumb_buffer(old.buffer);
                }
                self.black.push(Black {
                    connector: *id,
                    crtc: *crtc,
                    fb,
                    buffer,
                });
            }
            Ok(())
        })();
        let _ = self.card.release_master_lock();
        result.map(|()| true)
    }

    /// The mode `Display::prepare` would choose on `connector` for the
    /// `hdmi_mode` setting `request`, in mpv's `--drm-mode` syntax: for a clip
    /// that moves to another monitor without a `Display` on it first.
    pub fn mpv_mode(&self, connector: u32, request: &str) -> Option<String> {
        let handle = drm::control::from_u32::<connector::Handle>(connector)?;
        let con = self.card.get_connector(handle, false).ok()?;
        select_mode(con.modes(), request).map(|m| mpv_mode(&m))
    }

    /// The HDMI-A connectors now, after a forced probe of `probe` (which
    /// reads its EDID again; the others are as the kernel last saw them).
    pub fn ports(&self, probe: Option<u32>) -> Vec<Port> {
        if let Some(handle) = probe.and_then(drm::control::from_u32::<connector::Handle>) {
            let _ = self.card.get_connector(handle, true);
        }
        ports(Path::new(DRM_CLASS), &self.name)
    }
}

/// The DRM master of a card, held for a moment in which the kernel's console
/// emulation would otherwise take every screen: while the touch panel's
/// display server starts or stops on `/dev/fb0` and while the text console is
/// bound to or unbound from it. With a master held those modesets are refused
/// and HDMI keeps what it shows. Given back when dropped.
pub struct MasterHold {
    card: Card,
    _lock: MutexGuard<'static, ()>,
}

impl Drop for MasterHold {
    fn drop(&mut self) {
        let _ = self.card.release_master_lock();
    }
}

/// `None` when someone else holds the master (kmssink, mpv): their master
/// protects the screens just as well. `card`: e.g. `/dev/dri/card1`.
pub fn hold_master(card: &Path) -> Option<MasterHold> {
    let lock = master_lock();
    let file = Card(OpenOptions::new().read(true).write(true).open(card).ok()?);
    // Opening made the file the master if nobody held it; otherwise ask.
    file.acquire_master_lock().ok()?;
    Some(MasterHold {
        card: file,
        _lock: lock,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn port(id: u32, connected: bool, monitor: bool) -> Port {
        Port {
            id,
            connected,
            monitor,
        }
    }

    #[test]
    fn a_connector_with_a_monitor_beats_one_that_is_only_forced_connected() {
        // HDMI-A-1 (35) forced connected by the kernel command line, the
        // monitor on HDMI-A-2 (44).
        let ports = [port(35, true, false), port(44, true, true)];
        assert_eq!(choose(&ports, None, None), Some(44));
        assert_eq!(
            choose(&ports, None, Some(35)),
            Some(44),
            "even the one in use"
        );
        // Both with a monitor: the first, or the one in use.
        let both = [port(35, true, true), port(44, true, true)];
        assert_eq!(choose(&both, None, None), Some(35));
        assert_eq!(choose(&both, None, Some(44)), Some(44), "stays where it is");
        // No monitor anywhere (a Pi that booted without one): the forced
        // connector keeps the picture for a monitor plugged in later.
        let none = [port(35, true, false), port(44, false, false)];
        assert_eq!(choose(&none, None, None), Some(35));
        assert_eq!(choose(&[], None, None), None);
        assert_eq!(choose(&[port(35, false, false)], None, None), None);
    }

    #[test]
    fn a_connector_chosen_in_settings_is_used_only_while_connected() {
        let ports = [port(35, true, false), port(44, true, true)];
        assert_eq!(choose(&ports, Some(35), None), Some(35), "no monitor check");
        assert_eq!(choose(&ports, Some(44), Some(35)), Some(44));
        let gone = [port(35, true, true), port(44, false, false)];
        assert_eq!(choose(&gone, Some(44), None), None, "nothing, as before");
        assert_eq!(choose(&gone, Some(99), None), None);
    }

    #[test]
    fn the_picture_moves_only_when_its_monitor_left_and_another_has_one() {
        // Unplugged from the forced HDMI-A-1: it still reads connected, its
        // EDID is gone, HDMI-A-2 has a monitor.
        assert!(should_move(
            &[port(35, true, false), port(44, true, true)],
            35
        ));
        // Unplugged from HDMI-A-2 (not forced): it reads disconnected.
        assert!(should_move(
            &[port(35, true, true), port(44, false, false)],
            44
        ));
        assert!(
            should_move(&[port(35, true, false), port(44, false, false)], 44),
            "to the forced one even without a monitor, as before"
        );
        // The first monitor returns: the picture stays on the second.
        assert!(!should_move(
            &[port(35, true, true), port(44, true, true)],
            44
        ));
        // Nothing better anywhere: stay.
        assert!(!should_move(
            &[port(35, true, false), port(44, false, false)],
            35
        ));
        assert!(!should_move(&[port(35, true, true)], 35));
        // Nothing connected at all: re-prepare (which then says so).
        assert!(should_move(&[port(35, false, false)], 35));
    }

    #[test]
    fn the_blanker_sets_what_is_not_black_and_drops_what_is_not_wanted() {
        // HDMI-A-2 shows the console: set it. Nothing of ours to drop.
        assert_eq!(blank_plan(&[(44, false)], &[]), (vec![44], vec![]));
        // Black already: nothing to do (no master needed).
        assert_eq!(blank_plan(&[(44, true)], &[44]), (vec![], vec![]));
        // The picture moved to HDMI-A-2: its black goes, HDMI-A-1 gets one.
        assert_eq!(blank_plan(&[(35, false)], &[44]), (vec![35], vec![44]));
        // A monitor unplugged (not connected any more): its black goes.
        assert_eq!(blank_plan(&[], &[44]), (vec![], vec![44]));
        // The console took the output back (a hotplug): set it again.
        assert_eq!(blank_plan(&[(44, false)], &[44]), (vec![44], vec![]));
    }

    #[test]
    fn ports_come_from_sysfs_with_the_edid_as_the_monitor() {
        let root = std::env::temp_dir().join(format!("ungoggled-ports-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for (name, id, status, edid) in [
            ("card1-HDMI-A-2", "44", "disconnected\n", 0),
            ("card1-HDMI-A-1", "35", "connected\n", 256),
            ("card1-DSI-1", "49", "connected\n", 0),
            ("card0-HDMI-A-1", "7", "connected\n", 256),
        ] {
            let d = root.join(name);
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("connector_id"), format!("{id}\n")).unwrap();
            fs::write(d.join("status"), status).unwrap();
            fs::write(d.join("edid"), vec![0u8; edid]).unwrap();
        }
        assert_eq!(
            ports(&root, "card1"),
            vec![port(35, true, true), port(44, false, false)]
        );
        // A forced connector without a monitor: connected, no EDID.
        fs::write(root.join("card1-HDMI-A-1/edid"), b"").unwrap();
        assert_eq!(ports(&root, "card1")[0], port(35, true, false));
        assert!(ports(&root, "card9").is_empty());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_black_output_keeps_a_small_mode() {
        assert!(small((1920, 1080)));
        assert!(small((1280, 720)));
        assert!(!small((3840, 2160)), "a 4K buffer would be 33 MB");
        assert!(!small((2560, 1080)));
    }
}
