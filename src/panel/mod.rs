//! The web interface on a touch panel on the DSI port.
//!
//! A display server (`xorg.rs`: Xorg with the fbdev driver) draws into the
//! console framebuffer's window the panel scans out, and an ordinary Chromium
//! window on it (`browser.rs`) shows the same web interface the phone sees, at
//! the panel's size. The touch screen goes to the browser through the
//! display server (libinput), natively: taps, scrolling with its fling, long
//! presses. The DevTools protocol on two pipes (`cdp.rs`) only hands the
//! browser its session. Nothing here takes the DRM master for longer than a
//! moment, so the HDMI output (display.rs, the live decoder's kmssink, mpv)
//! never notices it; for that moment, while the display server starts or
//! stops and while the console is bound or unbound, it holds the master so the
//! kernel's console emulation cannot take the HDMI screens
//! (`display::hold_master`).
//!
//! The loop here decides once a second what the panel should show
//! (`decide`): nothing of ours (switched off, no panel: the kernel console
//! keeps it), a picture of our own (software missing, not enough memory,
//! restarting after a crash), or the browser. When in doubt the panel yields:
//! the browser and its display server run at low priority, first in line for
//! the OOM killer, are stopped when memory runs short, and the browser gets
//! a CPU quota while a live picture runs.
mod browser;
mod cdp;
mod screen;
mod touch;
mod xorg;

use crate::sync::LockExt;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// Free memory (MemAvailable) the browser needs to be started.
pub const START_ABOVE_MB: u64 = 450;
/// Below this the running browser is stopped to leave the rest to the video.
pub const STOP_BELOW_MB: u64 = 120;
/// A browser that grew this big (proportional size of all its processes) is
/// restarted; a fresh one needs about 400 MB.
pub const BROWSER_MAX_MB: u64 = 750;
/// Free room on the root file system the browser install asks for.
const INSTALL_FREE_BYTES: u64 = 1 << 30;
const INSTALL_UNIT: &str = "ungoggled-browser-install";
/// tmpfs outside the service's runtime directory: survives a service restart,
/// not a reboot.
const INSTALL_LOG: &str = "/run/ungoggled-browser-install.log";
const INSTALL_STATUS: &str = "/run/ungoggled-browser-install.status";

/// What the panel is doing, for the web interface and the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Off,
    NoPanel,
    NoFramebuffer,
    NoBrowser,
    LowMemory,
    Restarting,
    Starting,
    Running,
}

impl State {
    pub fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::NoPanel => "no_panel",
            Self::NoFramebuffer => "no_framebuffer",
            Self::NoBrowser => "no_browser",
            Self::LowMemory => "low_memory",
            Self::Restarting => "restarting",
            Self::Starting => "starting",
            Self::Running => "running",
        }
    }
    /// The panel's own picture in this state: a title and one line.
    fn splash(self) -> (&'static str, &'static str) {
        match self {
            Self::NoBrowser => (
                "Touch screen found",
                "Install its software from a phone: Settings \u{2192} Touch screen",
            ),
            Self::LowMemory => (
                "Not enough free memory for the web interface",
                "It starts by itself when there is room again",
            ),
            Self::Restarting => (
                "The web interface stopped",
                "It starts again by itself in a moment",
            ),
            _ => (
                "Starting the web interface\u{2026}",
                "This takes a few seconds",
            ),
        }
    }
}

/// What the panel should show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    /// Nothing of ours: the console has the framebuffer.
    Release,
    /// Our own picture (`State::splash`).
    Splash,
    /// The browser.
    Browser,
}

/// What the loop sees of the Pi.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Observed {
    pub enabled: bool,
    pub panel: bool,
    pub framebuffer: bool,
    /// The browser and the display server are installed.
    pub software: bool,
    pub mem_available_mb: Option<u64>,
}

/// The rule: `running` says the browser is up now, `retry_in` that it
/// crashed and waits before the next try.
pub fn decide(o: &Observed, running: bool, retry_in: Option<Duration>) -> (State, Want) {
    if !o.enabled {
        return (State::Off, Want::Release);
    }
    if !o.panel {
        return (State::NoPanel, Want::Release);
    }
    if !o.framebuffer {
        return (State::NoFramebuffer, Want::Release);
    }
    if !o.software {
        return (State::NoBrowser, Want::Splash);
    }
    let needed = if running {
        STOP_BELOW_MB
    } else {
        START_ABOVE_MB
    };
    if o.mem_available_mb.is_some_and(|m| m < needed) {
        return (State::LowMemory, Want::Splash);
    }
    if running {
        return (State::Running, Want::Browser);
    }
    if retry_in.is_some() {
        return (State::Restarting, Want::Splash);
    }
    (State::Starting, Want::Browser)
}

/// What is missing for the panel, by name for the status (`[]`: nothing).
pub fn missing(browser: bool, display_server: bool) -> Vec<&'static str> {
    let mut m = Vec::new();
    if !browser {
        m.push("browser");
    }
    if !display_server {
        m.push("display server");
    }
    m
}

/// Waits between browser starts after crashes: 2 s, 5 s, 15 s ... 2 min; a
/// browser that ran five minutes starts the count again.
#[derive(Default)]
pub struct Backoff {
    failures: u32,
    until: Option<Instant>,
}

impl Backoff {
    const STEPS: [u64; 6] = [2, 5, 15, 30, 60, 120];
    pub fn failed(&mut self, now: Instant, ran: Duration) {
        if ran > Duration::from_secs(300) {
            self.failures = 0;
        }
        self.failures += 1;
        let step = Self::STEPS[(self.failures as usize - 1).min(Self::STEPS.len() - 1)];
        self.until = Some(now + Duration::from_secs(step));
    }
    pub fn wait(&self, now: Instant) -> Option<Duration> {
        self.until
            .and_then(|u| u.checked_duration_since(now))
            .filter(|d| !d.is_zero())
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    /// The last start (or run) failed.
    pub fn failing(&self) -> bool {
        self.failures > 0
    }
}

/// `MemAvailable` of `/proc/meminfo`, in MB.
pub fn mem_available_mb(meminfo: &str) -> Option<u64> {
    let kb: u64 = meminfo
        .lines()
        .find_map(|l| l.strip_prefix("MemAvailable:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    Some(kb / 1024)
}

/// Where the loop looks; a test points these somewhere else.
#[derive(Clone)]
struct Paths {
    drm: PathBuf,
    graphics: PathBuf,
    dev: PathBuf,
    vtconsole: PathBuf,
    input: PathBuf,
}

impl Paths {
    fn system() -> Self {
        Self {
            drm: "/sys/class/drm".into(),
            graphics: "/sys/class/graphics".into(),
            dev: "/dev".into(),
            vtconsole: "/sys/class/vtconsole".into(),
            input: "/proc/bus/input/devices".into(),
        }
    }
}

/// What everything else needs to start the panel.
pub struct Config {
    pub settings: crate::settings::Store,
    pub auth: crate::auth::Store,
    pub shutdown: Arc<AtomicBool>,
    /// The web interface as the browser reaches it, e.g. `https://127.0.0.1:443/`.
    pub base: String,
    /// The browser's profile (in the data directory: what the page remembers,
    /// such as the keyboard layout, survives a restart).
    pub profile_dir: PathBuf,
    /// The browser's temporary files (tmpfs), emptied at every start: a
    /// killed browser leaves its temporary directories behind.
    pub temp_dir: PathBuf,
    /// The display server's files (tmpfs): configuration, log, authority.
    pub x_dir: PathBuf,
    /// A live picture is running.
    pub live: Arc<dyn Fn() -> bool + Send + Sync>,
    /// This instance drives the screens (`--output hdmi`); a throwaway
    /// instance (`--output none`, the image check) leaves the panel alone.
    pub drives_screens: bool,
}

#[derive(Default)]
struct Snapshot {
    state: Option<State>,
    panel: Option<screen::Dsi>,
    framebuffer: Option<screen::Geometry>,
    browser: Option<PathBuf>,
    display_server: bool,
    mem_available_mb: Option<u64>,
    browser_mb: Option<u64>,
    since: Option<Instant>,
    error: Option<String>,
}

struct Shared {
    snapshot: Mutex<Snapshot>,
    stats: Arc<browser::Stats>,
    restart: AtomicBool,
    enabled: AtomicBool,
}

/// The handle the web interface asks (`/api/panel`).
#[derive(Clone)]
pub struct Panel {
    shared: Arc<Shared>,
}

impl Panel {
    /// The panel's state for `GET /api/panel`.
    pub fn status(&self) -> Value {
        let install = install_status();
        let s = self.shared.snapshot.lock_ok();
        let stats = &self.shared.stats;
        let state = s.state.unwrap_or(State::Off);
        json!({
            "enabled": self.shared.enabled.load(Ordering::Relaxed),
            "state": state.id(),
            "missing": missing(s.browser.is_some(), s.display_server),
            "panel": s.panel.as_ref().map(|p| json!({"name": p.name, "width": p.width, "height": p.height})),
            "framebuffer": s.framebuffer.map(|g| json!({"width": g.width, "height": g.height, "bytes_per_pixel": g.format.bytes()})),
            "touch": stats.touch.lock_ok().as_ref().map(|(name, device)| json!({"name": name, "device": device})),
            "browser": {
                "installed": s.browser.is_some(),
                "version": if matches!(state, State::Running | State::Starting) { stats.version.lock_ok().clone() } else { None },
                "memory_mb": s.browser_mb,
                "running_seconds": s.since.map(|t| t.elapsed().as_secs()),
            },
            "display_server": {
                "installed": s.display_server,
            },
            "mem_available_mb": s.mem_available_mb,
            "error": s.error,
            "install": install,
        })
    }

    /// Starts the browser again (the "Restart" button).
    pub fn restart(&self) {
        self.shared.restart.store(true, Ordering::Relaxed);
    }
}

/// Starts the loop; it ends with `config.shutdown`.
pub fn start(config: Config) -> (Panel, thread::JoinHandle<()>) {
    let shared = Arc::new(Shared {
        snapshot: Mutex::default(),
        stats: Arc::default(),
        restart: AtomicBool::new(false),
        enabled: AtomicBool::new(config.settings.get().panel_enabled),
    });
    let panel = Panel {
        shared: shared.clone(),
    };
    let handle = thread::Builder::new()
        .name("panel".into())
        .spawn(move || {
            if config.drives_screens {
                Loop::new(config, shared).run();
            }
        })
        .expect("start the panel thread");
    (panel, handle)
}

/// The web interface answers (the panel may start before the listener).
fn server_up(base: &str) -> bool {
    let port = base
        .trim_end_matches('/')
        .rsplit(':')
        .next()
        .and_then(|p| p.parse::<u16>().ok())
        .unwrap_or(443);
    std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        Duration::from_millis(300),
    )
    .is_ok()
}

/// The display card a DSI connector belongs to: `/dev/dri/card1` for
/// `card1-DSI-1`.
fn card_of(dev: &Path, dsi: &screen::Dsi) -> PathBuf {
    dev.join("dri")
        .join(dsi.name.split('-').next().unwrap_or("card0"))
}

/// The framebuffer window while we hold it, and what it was opened for.
struct Held {
    key: (screen::Dsi, screen::Geometry),
    device: PathBuf,
    card: PathBuf,
    shown: Option<State>,
}

struct Loop {
    config: Config,
    shared: Arc<Shared>,
    paths: Paths,
    window: Option<screen::Window>,
    held: Option<Held>,
    xorg: Option<xorg::Server>,
    session: Option<browser::Session>,
    token: Option<String>,
    /// The touch screen's event device the display server was started with.
    touch_used: Option<String>,
    /// The browser's CPU quota for a live picture is set.
    limited: bool,
    backoff: Backoff,
    logged: Option<State>,
    console_checked: bool,
    memory_checked: Option<Instant>,
    /// The blank start page was dropped from this browser's history.
    history_cleared: bool,
}

impl Loop {
    fn new(config: Config, shared: Arc<Shared>) -> Self {
        Self {
            config,
            shared,
            paths: Paths::system(),
            window: None,
            held: None,
            xorg: None,
            session: None,
            token: None,
            touch_used: None,
            limited: false,
            backoff: Backoff::default(),
            logged: None,
            console_checked: false,
            memory_checked: None,
            history_cleared: false,
        }
    }

    fn run(mut self) {
        while !self.config.shutdown.load(Ordering::Relaxed) {
            self.step();
            for _ in 0..5 {
                if self.config.shutdown.load(Ordering::Relaxed) {
                    break;
                }
                thread::sleep(Duration::from_millis(100));
            }
        }
        self.stop_browser();
        self.release();
    }

    fn step(&mut self) {
        let settings = self.config.settings.get();
        let (enabled, scale) = (settings.panel_enabled, settings.panel_scale);
        self.shared.enabled.store(enabled, Ordering::Relaxed);
        let dsi = screen::find_dsi(&self.paths.drm);
        let fb = screen::find_framebuffer(&self.paths.graphics, &self.paths.dev);
        let binary = browser::installed();
        let display_server = xorg::installed();
        let mem = std::fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|m| mem_available_mb(&m));
        let observed = Observed {
            enabled,
            panel: dsi.is_some(),
            framebuffer: fb.is_some(),
            software: binary.is_some() && display_server,
            mem_available_mb: mem,
        };
        let touch = touch::find(&self.paths.input);
        *self.shared.stats.touch.lock_ok() =
            touch.as_ref().map(|t| (t.name.clone(), t.handler.clone()));
        if self.shared.restart.swap(false, Ordering::Relaxed) && self.session.is_some() {
            eprintln!("touch panel: restarting the browser (asked in the web interface)");
            self.stop_browser();
            self.backoff.reset();
        }
        // The browser (or its display server) died on its own.
        let died = match (self.session.as_mut(), self.xorg.as_mut()) {
            (Some(s), Some(x)) => {
                if !x.alive() {
                    Some(format!(
                        "the display server ended after {} s",
                        x.started.elapsed().as_secs()
                    ))
                } else if !s.alive() {
                    Some(format!(
                        "the browser ended after {} s ({})",
                        s.started.elapsed().as_secs(),
                        s.exit_status()
                    ))
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(why) = died {
            let ran = self
                .session
                .as_ref()
                .map_or(Duration::ZERO, |s| s.started.elapsed());
            eprintln!("touch panel: {why}; starting it again");
            self.stop_browser();
            self.backoff.failed(Instant::now(), ran);
        }
        // A touch screen that came (or changed) after the display server
        // started: the server reads it from its configuration only.
        if self.session.is_some() && touch.as_ref().map(|t| t.handler.clone()) != self.touch_used {
            eprintln!("touch panel: the touch controller changed; starting the browser again");
            self.stop_browser();
        }
        let now = Instant::now();
        let (mut state, want) = decide(&observed, self.session.is_some(), self.backoff.wait(now));
        // A different panel or framebuffer: start over with it.
        let key = dsi.clone().zip(fb.as_ref().map(|(_, g)| *g));
        if self
            .held
            .as_ref()
            .is_some_and(|h| Some(&h.key) != key.as_ref())
        {
            eprintln!("touch panel: the panel or its framebuffer changed");
            self.stop_browser();
            self.release();
        }
        match want {
            Want::Release => {
                self.stop_browser();
                self.release();
                if !self.console_checked {
                    // A service that was killed with the panel on left the
                    // console switched off.
                    let _ = screen::set_console(&self.paths.vtconsole, true);
                }
            }
            Want::Splash => {
                self.stop_browser();
                if let (Some(dsi), Some((device, g))) = (&dsi, &fb) {
                    self.hold(dsi, device, *g);
                    self.splash(state);
                }
            }
            Want::Browser => {
                if let (Some(dsi), Some((device, g)), Some(binary)) = (&dsi, &fb, &binary) {
                    self.hold(dsi, device, *g);
                    if self.session.is_none() {
                        self.splash(State::Starting);
                        if server_up(&self.config.base) {
                            self.start_browser(dsi, binary, scale, touch.as_ref());
                            if self.session.is_none() {
                                state = State::Restarting;
                                self.splash(state);
                            }
                        }
                    } else if self.session.as_ref().is_some_and(|s| s.scale() != scale) {
                        // A new size is a new window: the browser starts
                        // again with it (a few seconds) at the next step.
                        eprintln!("touch panel: size {scale} %, restarting the browser");
                        self.stop_browser();
                        self.splash(State::Starting);
                    } else {
                        self.keep_logged_in();
                        self.check_memory();
                        self.limit_while_live();
                        if let Some(s) = &self.session
                            && !self.history_cleared
                            && s.started.elapsed() > Duration::from_secs(8)
                        {
                            s.forget_history();
                            self.history_cleared = true;
                        }
                    }
                }
            }
        }
        self.console_checked = true;
        if self.session.is_none() {
            self.memory_checked = None;
        }
        if self.logged != Some(state) {
            eprintln!("touch panel: {}", state.id().replace('_', " "));
            self.logged = Some(state);
        }
        let mut s = self.shared.snapshot.lock_ok();
        s.state = Some(state);
        s.panel = dsi;
        s.framebuffer = fb.map(|(_, g)| g);
        s.browser = binary;
        s.display_server = display_server;
        s.mem_available_mb = mem;
        s.since = self.session.as_ref().map(|x| x.started);
        if self.session.is_none() {
            s.browser_mb = None;
        }
    }

    /// Takes the framebuffer window from the console (once).
    fn hold(&mut self, dsi: &screen::Dsi, device: &Path, g: screen::Geometry) {
        if self.held.is_some() {
            return;
        }
        let mut window = match screen::Window::open(device, g, dsi.width, dsi.height) {
            Ok(w) => w,
            Err(e) => {
                self.note_error(format!("{e:#}"));
                return;
            }
        };
        let card = card_of(&self.paths.dev, dsi);
        {
            let _master = crate::display::hold_master(&card);
            if let Err(e) = screen::set_console(&self.paths.vtconsole, false) {
                eprintln!("touch panel: cannot switch the console off: {e:#}");
            }
        }
        let _ = window.clear_all();
        eprintln!(
            "touch panel: {} {}x{} on the framebuffer ({}x{}, {} bytes a pixel)",
            dsi.name,
            dsi.width,
            dsi.height,
            g.width,
            g.height,
            g.format.bytes(),
        );
        self.window = Some(window);
        self.held = Some(Held {
            key: (dsi.clone(), g),
            device: device.to_owned(),
            card,
            shown: None,
        });
    }

    /// Gives the framebuffer back to the console (blanked first).
    fn release(&mut self) {
        let Some(held) = self.held.take() else {
            return;
        };
        if let Some(mut w) = self.window.take() {
            let _ = w.clear();
        }
        let _master = crate::display::hold_master(&held.card);
        if let Err(e) = screen::set_console(&self.paths.vtconsole, true) {
            eprintln!("touch panel: cannot switch the console back on: {e:#}");
        }
    }

    /// Our own picture for `state`, drawn when it changed (never while the
    /// display server draws there).
    fn splash(&mut self, state: State) {
        if self.xorg.is_some() {
            return;
        }
        let Some(held) = self.held.as_mut() else {
            return;
        };
        if held.shown == Some(state) {
            return;
        }
        held.shown = Some(state);
        let (title, detail) = state.splash();
        let (w, h) = (held.key.0.width, held.key.0.height);
        let picture = crate::tv_picture::panel_splash(w, h, title, detail);
        let rgb = image::DynamicImage::ImageRgba8(picture).to_rgb8();
        if let Some(window) = self.window.as_mut() {
            let _ = window.draw_rgb(rgb.as_raw(), w, h);
        }
    }

    fn start_browser(
        &mut self,
        dsi: &screen::Dsi,
        binary: &Path,
        scale: u32,
        touch: Option<&touch::Found>,
    ) {
        let Some((device, card)) = self
            .held
            .as_ref()
            .map(|h| (h.device.clone(), h.card.clone()))
        else {
            return;
        };
        let touch_path = touch.map(|t| Path::new("/dev/input").join(&t.handler));
        if touch.is_none() {
            eprintln!("touch panel: no touch controller found yet");
        }
        // The display server first, with the DRM master held while it sets
        // the framebuffer up: otherwise the kernel's console emulation would
        // commit to every screen, HDMI included.
        if self.xorg.is_none() {
            let files = xorg::Files {
                dir: self.config.x_dir.clone(),
            };
            let started = {
                let _master = crate::display::hold_master(&card);
                xorg::Server::start(&xorg::Start {
                    framebuffer: &device,
                    touch: touch_path.as_deref(),
                    panel: (dsi.width, dsi.height),
                    files: &files,
                })
            };
            match started {
                Ok(x) => {
                    eprintln!(
                        "touch panel: display server on {} (pid {})",
                        x.display,
                        x.pid()
                    );
                    self.touch_used = touch.map(|t| t.handler.clone());
                    self.xorg = Some(x);
                }
                Err(e) => {
                    self.note_error(format!("the display server did not start: {e:#}"));
                    self.backoff.failed(Instant::now(), Duration::ZERO);
                    return;
                }
            }
        }
        let Some(x) = self.xorg.as_ref() else {
            return;
        };
        let token = match self.config.auth.login_panel() {
            Ok(t) => t,
            Err(e) => {
                self.note_error(format!("{e:#}"));
                self.backoff.failed(Instant::now(), Duration::ZERO);
                return;
            }
        };
        let profile = self.config.profile_dir.clone();
        let launched = browser::Session::launch(browser::Launch {
            binary,
            display: &x.display,
            xauthority: &x.auth,
            width: dsi.width,
            height: dsi.height,
            scale,
            profile: &profile,
            fresh: self.backoff.failing(),
            temp: &self.config.temp_dir,
            base: &self.config.base,
            token: &token,
            stats: self.shared.stats.clone(),
        });
        match launched {
            Ok(session) => {
                eprintln!(
                    "touch panel: browser started (pid {}, {})",
                    session.pid(),
                    self.shared
                        .stats
                        .version
                        .lock_ok()
                        .as_deref()
                        .unwrap_or("unknown version")
                );
                self.session = Some(session);
                self.token = Some(token);
                self.history_cleared = false;
                self.limited = false;
                self.shared.snapshot.lock_ok().error = None;
            }
            Err(e) => {
                self.config.auth.logout_panel();
                self.note_error(format!("the browser did not start: {e:#}"));
                self.backoff.failed(Instant::now(), Duration::ZERO);
                // Started again from the display server on, at the next try.
                self.stop_display_server();
            }
        }
    }

    fn stop_browser(&mut self) {
        if let Some(mut s) = self.session.take() {
            s.close();
        }
        if self.token.take().is_some() {
            self.config.auth.logout_panel();
        }
        self.stop_display_server();
    }

    /// Stops the display server with the DRM master held (it puts the
    /// framebuffer back as it found it, which the console emulation would
    /// otherwise commit to every screen). The splash may draw again after it.
    fn stop_display_server(&mut self) {
        let Some(mut x) = self.xorg.take() else {
            return;
        };
        {
            let card = self.held.as_ref().map(|h| h.card.clone());
            let _master = card.as_deref().and_then(crate::display::hold_master);
            x.stop();
        }
        if let Some(h) = self.held.as_mut() {
            h.shown = None;
        }
        self.touch_used = None;
    }

    /// A password change signs every session out, the panel's too: it gets a
    /// new one, and the page loads again with it.
    fn keep_logged_in(&mut self) {
        let (Some(session), Some(token)) = (&self.session, &self.token) else {
            return;
        };
        if self.config.auth.panel_session_is(token) {
            return;
        }
        let Ok(token) = self.config.auth.login_panel() else {
            return;
        };
        if session.set_login(&self.config.base, &token).is_ok() {
            let _ = session.reload();
            eprintln!("touch panel: signed in again after a password change");
        }
        self.token = Some(token);
        self.history_cleared = false;
    }

    /// A CPU quota on the browser's scope while a live picture runs, lifted
    /// afterwards: its CPU weight already lets the receiver go first; the
    /// quota also caps what it takes when the Pi has room.
    fn limit_while_live(&mut self) {
        let Some(session) = &self.session else {
            return;
        };
        let live = (self.config.live)();
        if live == self.limited {
            return;
        }
        let quota = live.then_some(browser::LIVE_QUOTA_PERCENT);
        match browser::limit(session.pid(), quota) {
            Ok(()) => {
                eprintln!(
                    "touch panel: {}",
                    if live {
                        format!(
                            "live picture: the browser may use {} % of a core",
                            browser::LIVE_QUOTA_PERCENT
                        )
                    } else {
                        "no live picture: the browser's CPU quota is lifted".to_owned()
                    }
                );
                self.limited = live;
            }
            Err(e) => {
                // Once: without systemd-run there is no scope to limit.
                eprintln!("touch panel: cannot set the browser's CPU quota: {e:#}");
                self.limited = live;
            }
        }
    }

    /// Every ten seconds: how big the browser is; too big, it starts again.
    fn check_memory(&mut self) {
        if self
            .memory_checked
            .is_some_and(|t| t.elapsed() < Duration::from_secs(10))
        {
            return;
        }
        self.memory_checked = Some(Instant::now());
        let Some(session) = self.session.as_ref() else {
            return;
        };
        browser::demote(session.pid());
        let mb = browser::memory_kb(session.pid()).map(|kb| kb / 1024);
        self.shared.snapshot.lock_ok().browser_mb = mb;
        if mb.is_some_and(|m| m > BROWSER_MAX_MB) {
            eprintln!(
                "touch panel: the browser uses {} MB, more than {BROWSER_MAX_MB} MB; starting it again",
                mb.unwrap_or_default()
            );
            let ran = session.started.elapsed();
            self.stop_browser();
            self.backoff.failed(Instant::now(), ran);
        }
    }

    fn note_error(&self, message: String) {
        let mut s = self.shared.snapshot.lock_ok();
        if s.error.as_deref() != Some(&message) {
            eprintln!("touch panel: {message}");
        }
        s.error = Some(message);
    }
}

/// What the panel needs from the package sources: the browser, and the display
/// server with its framebuffer and touch drivers (`xorg.rs`). The image
/// installs the same (`scripts/provision-image.sh`, checked by a test).
pub const PACKAGES: [&str; 4] = [
    "chromium",
    "xserver-xorg-core",
    "xserver-xorg-video-fbdev",
    "xserver-xorg-input-libinput",
];

/// What the software install says: running, finished well or badly, and one
/// line for the web interface.
fn install_status() -> Value {
    let running = Command::new("systemctl")
        .args(["is-active", "--quiet", INSTALL_UNIT])
        .status()
        .is_ok_and(|s| s.success());
    let log = std::fs::read_to_string(INSTALL_LOG).unwrap_or_default();
    let code = std::fs::read_to_string(INSTALL_STATUS)
        .ok()
        .and_then(|s| s.trim().parse::<i32>().ok());
    if !running && code.is_none() && log.is_empty() {
        return Value::Null;
    }
    json!({
        "running": running,
        "ok": if running { None } else { code.map(|c| c == 0) },
        "message": install_message(&log, if running { None } else { code }),
    })
}

/// One line about the install from apt's output: progress while it runs, the
/// reason in plain words when it failed.
pub fn install_message(log: &str, code: Option<i32>) -> String {
    let lower = log.to_lowercase();
    match code {
        Some(0) => return "The touch screen software is installed".into(),
        Some(_) => {
            return if lower.contains("temporary failure resolving")
                || lower.contains("could not resolve")
                || lower.contains("failed to fetch")
                || lower.contains("network is unreachable")
            {
                "No internet: join a Wi-Fi with internet first (Settings \u{2192} Wi-Fi), then try again".into()
            } else if lower.contains("no space left") {
                "The SD card is full".into()
            } else if lower.contains("unable to locate package") {
                "The package sources of this Pi do not have the touch screen software".into()
            } else if lower.contains("could not get lock") || lower.contains("unable to acquire") {
                "Another installation is running on the Pi; try again in a few minutes".into()
            } else {
                "The install failed; the log has the details".into()
            };
        }
        None => {}
    }
    let last = log
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    if last.starts_with("Get:") || last.starts_with("Hit:") || last.starts_with("Ign:") {
        "Downloading\u{2026}".into()
    } else if last.starts_with("Unpacking") || last.starts_with("Preparing") {
        "Unpacking\u{2026}".into()
    } else if last.starts_with("Setting up") || last.starts_with("Processing") {
        "Setting up\u{2026}".into()
    } else {
        "Installing\u{2026}".into()
    }
}

/// Starts `apt-get install` of `PACKAGES` in a unit of its own, so that a
/// restart of this service (an update) does not cut it off half way. Needs
/// internet. A Pi that has only the browser (a panel set up with 0.3.54's
/// first version) gets the display server this way.
pub fn install_browser() -> Result<(), String> {
    if browser::installed().is_some() && xorg::installed() {
        return Err("The touch screen software is already installed".into());
    }
    if install_status()["running"] == true {
        return Err("The touch screen software is being installed already".into());
    }
    let free = free_bytes(Path::new("/"));
    if free.is_some_and(|f| f < INSTALL_FREE_BYTES) {
        return Err("The SD card needs about 1 GB free for the touch screen software".into());
    }
    let packages = PACKAGES.join(" ");
    let script = format!(
        "exec >{INSTALL_LOG} 2>&1; rm -f {INSTALL_STATUS}; export DEBIAN_FRONTEND=noninteractive;          dpkg --configure -a && apt-get update && apt-get install -y --no-install-recommends {packages};          echo $? > {INSTALL_STATUS}"
    );
    let _ = std::fs::remove_file(INSTALL_STATUS);
    let _ = std::fs::write(INSTALL_LOG, "");
    let status = Command::new("systemd-run")
        .args([
            "--unit",
            INSTALL_UNIT,
            "--collect",
            "--quiet",
            "--property=Nice=10",
            "--property=IOSchedulingClass=idle",
            "/bin/sh",
            "-c",
            &script,
        ])
        .status()
        .map_err(|e| format!("cannot start the install: {e}"))?;
    if !status.success() {
        return Err("cannot start the install (systemd-run failed)".into());
    }
    eprintln!("touch panel: installing its software (apt-get install {packages})");
    Ok(())
}

fn free_bytes(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: a zeroed statvfs for the kernel to fill, a valid C path.
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    Some(s.f_bavail.saturating_mul(s.f_frsize))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_there() -> Observed {
        Observed {
            enabled: true,
            panel: true,
            framebuffer: true,
            software: true,
            mem_available_mb: Some(1500),
        }
    }

    #[test]
    fn switched_off_or_without_a_panel_the_console_keeps_the_screen() {
        let off = Observed {
            enabled: false,
            ..all_there()
        };
        assert_eq!(decide(&off, false, None), (State::Off, Want::Release));
        assert_eq!(
            decide(&off, true, None),
            (State::Off, Want::Release),
            "a running browser stops"
        );
        let no_panel = Observed {
            panel: false,
            ..all_there()
        };
        assert_eq!(
            decide(&no_panel, false, None),
            (State::NoPanel, Want::Release)
        );
        let no_fb = Observed {
            framebuffer: false,
            ..all_there()
        };
        assert_eq!(
            decide(&no_fb, false, None),
            (State::NoFramebuffer, Want::Release)
        );
    }

    #[test]
    fn without_its_software_the_panel_says_how_to_get_it() {
        let o = Observed {
            software: false,
            ..all_there()
        };
        assert_eq!(decide(&o, false, None), (State::NoBrowser, Want::Splash));
        assert!(State::NoBrowser.splash().1.contains("Touch screen"));
        assert_eq!(missing(true, true), Vec::<&str>::new());
        assert_eq!(missing(true, false), vec!["display server"]);
        assert_eq!(missing(false, false), vec!["browser", "display server"]);
    }

    #[test]
    fn the_image_installs_what_the_install_button_installs() {
        let script = include_str!("../../scripts/provision-image.sh");
        let line = script
            .lines()
            .find(|l| l.contains("apt-get install") && l.contains("chromium"))
            .expect("the image installs the browser");
        for p in PACKAGES {
            assert!(
                line.split_whitespace().any(|w| w == p),
                "{p} missing in provision-image.sh: {line}"
            );
        }
    }

    #[test]
    fn the_display_card_is_the_dsi_connectors_own() {
        let dsi = screen::Dsi {
            name: "card1-DSI-1".into(),
            width: 800,
            height: 480,
        };
        assert_eq!(
            card_of(Path::new("/dev"), &dsi),
            Path::new("/dev/dri/card1")
        );
    }

    #[test]
    fn memory_decides_starting_and_stopping_with_a_gap_between() {
        let with = |mb| Observed {
            mem_available_mb: Some(mb),
            ..all_there()
        };
        assert_eq!(
            decide(&with(START_ABOVE_MB), false, None).0,
            State::Starting
        );
        assert_eq!(
            decide(&with(START_ABOVE_MB - 1), false, None),
            (State::LowMemory, Want::Splash)
        );
        // Running, it keeps going down to the lower mark...
        assert_eq!(
            decide(&with(START_ABOVE_MB - 1), true, None),
            (State::Running, Want::Browser)
        );
        assert_eq!(decide(&with(STOP_BELOW_MB), true, None).0, State::Running);
        // ... and below it gives the memory back.
        assert_eq!(
            decide(&with(STOP_BELOW_MB - 1), true, None),
            (State::LowMemory, Want::Splash)
        );
        // Unknown memory does not keep it from starting.
        let unknown = Observed {
            mem_available_mb: None,
            ..all_there()
        };
        assert_eq!(decide(&unknown, false, None).0, State::Starting);
    }

    #[test]
    fn after_a_crash_it_waits_then_starts_again() {
        let o = all_there();
        assert_eq!(
            decide(&o, false, Some(Duration::from_secs(5))),
            (State::Restarting, Want::Splash)
        );
        assert_eq!(decide(&o, false, None), (State::Starting, Want::Browser));
        assert_eq!(decide(&o, true, None), (State::Running, Want::Browser));
    }

    #[test]
    fn the_wait_grows_and_a_long_run_resets_it() {
        let now = Instant::now();
        let mut b = Backoff::default();
        assert_eq!(b.wait(now), None);
        assert!(!b.failing());
        b.failed(now, Duration::ZERO);
        assert!(b.failing(), "the next start begins with an empty profile");
        assert_eq!(b.wait(now), Some(Duration::from_secs(2)));
        b.failed(now, Duration::from_secs(1));
        assert_eq!(b.wait(now), Some(Duration::from_secs(5)));
        for _ in 0..10 {
            b.failed(now, Duration::from_secs(1));
        }
        assert_eq!(b.wait(now), Some(Duration::from_secs(120)), "capped");
        b.failed(now, Duration::from_secs(600));
        assert_eq!(
            b.wait(now),
            Some(Duration::from_secs(2)),
            "ran long enough: from the start"
        );
        assert_eq!(b.wait(now + Duration::from_secs(3)), None, "waited out");
        b.reset();
        assert_eq!(b.wait(now), None);
    }

    #[test]
    fn mem_available_is_read_from_meminfo() {
        let text = "MemTotal:        1891328 kB\nMemFree:         1231872 kB\nMemAvailable:    1673216 kB\n";
        assert_eq!(mem_available_mb(text), Some(1634));
        assert_eq!(mem_available_mb("MemTotal: 1 kB\n"), None);
    }

    #[test]
    fn the_install_says_what_went_wrong_in_plain_words() {
        assert_eq!(
            install_message("", Some(0)),
            "The touch screen software is installed"
        );
        let offline = "Err:1 http://archive.raspberrypi.com/debian trixie InRelease\n  Temporary failure resolving 'archive.raspberrypi.com'\n";
        assert!(install_message(offline, Some(100)).starts_with("No internet"));
        assert!(
            install_message("E: Failed to fetch http://x", Some(100)).starts_with("No internet")
        );
        assert_eq!(
            install_message("dpkg: error: No space left on device", Some(1)),
            "The SD card is full"
        );
        assert!(
            install_message("E: Unable to locate package chromium", Some(100))
                .contains("package sources")
        );
        assert!(
            install_message(
                "E: Could not get lock /var/lib/dpkg/lock-frontend",
                Some(100)
            )
            .contains("Another installation")
        );
        assert_eq!(
            install_message("weird", Some(2)),
            "The install failed; the log has the details"
        );
        // While it runs: what it is doing.
        assert_eq!(
            install_message("Get:1 http://x chromium 156\n", None),
            "Downloading\u{2026}"
        );
        assert_eq!(
            install_message("Unpacking chromium (156) ...\n\n", None),
            "Unpacking\u{2026}"
        );
        assert_eq!(
            install_message("Setting up chromium (156) ...", None),
            "Setting up\u{2026}"
        );
        assert_eq!(install_message("", None), "Installing\u{2026}");
    }
}
