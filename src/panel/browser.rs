//! The browser on the panel: an ordinary Chromium window (kiosk, software
//! rendering) on the panel's display server (`xorg.rs`). It draws straight
//! into the framebuffer the panel shows and gets the touch screen from X; the
//! DevTools protocol on two pipes (`cdp.rs`) is only used to hand it its
//! session, open the page, and forget the history.
use super::cdp::Cdp;
use crate::sync::LockExt;
use anyhow::{Context, Result, anyhow};
use serde_json::{Value, json};
use std::{
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

/// Where Chromium is installed by the `chromium` package.
pub const BINARIES: [&str; 2] = ["/usr/bin/chromium", "/usr/bin/chromium-browser"];

pub fn installed() -> Option<PathBuf> {
    BINARIES.iter().map(PathBuf::from).find(|p| p.is_file())
}

/// The command line. The browser only ever talks to this Pi: every host name
/// fails to resolve (`--host-resolver-rules`), which is also why the Pi's own
/// self-signed certificate may be accepted without asking.
///
/// `--kiosk` fills the X screen, which is the panel (`xorg.rs`); the size
/// setting is the device scale factor (`metrics`).
pub fn args(width: u32, height: u32, scale: u32, profile: &Path) -> Vec<String> {
    let (css_width, css_height, factor) = metrics(width, height, scale);
    vec![
        "--ozone-platform=x11".into(),
        "--kiosk".into(),
        "--remote-debugging-pipe".into(),
        // Runs as root on an appliance; Chromium refuses its sandbox as root.
        "--no-sandbox".into(),
        // Software compositing: the fbdev display server has no GPU access
        // (measured: X11 + fbdev reaches 58-60 pictures a second in software).
        "--disable-gpu".into(),
        format!("--user-data-dir={}", profile.display()),
        "--window-position=0,0".into(),
        format!("--window-size={css_width},{css_height}"),
        format!("--force-device-scale-factor={factor}"),
        "--hide-scrollbars".into(),
        "--ignore-certificate-errors".into(),
        // Without the EXCLUDE even the address literal fails (measured).
        "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1".into(),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-extensions".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--disable-default-apps".into(),
        "--disable-sync".into(),
        "--disable-breakpad".into(),
        "--noerrdialogs".into(),
        // A killed browser would otherwise offer to restore the last pages.
        "--disable-session-crashed-bubble".into(),
        "--hide-crash-restore-bubble".into(),
        "--password-store=basic".into(),
        "--touch-events=enabled".into(),
        "--disable-pinch".into(),
        // Scrolling starts after 4 DIP of finger movement instead of about
        // 15: measured on the panel, the start of a drag 90 -> 32 ms (an
        // undocumented switch of Chromium 156; without it scrolling only
        // starts later).
        "--touch-slop-distance=4".into(),
        // OverscrollHistoryNavigation: a sideways swipe went back and forward
        // through the visited tabs and, past the first, to a white page
        // (measured with Page.getNavigationHistory, 2026-11-26). The page
        // switches tabs by a swipe itself (`PanelChrome.tsx`).
        "--disable-features=Translate,MediaRouter,OptimizationHints,AutofillServerCommunication,OverscrollHistoryNavigation,TouchpadOverscrollHistoryNavigation"
            .into(),
        "--mute-audio".into(),
        "--renderer-process-limit=1".into(),
        "--disk-cache-size=4194304".into(),
        "--js-flags=--max-old-space-size=192".into(),
        "about:blank".into(),
    ]
}

/// The browser's environment: nothing of the service's beyond these. With a
/// user session bus around (`XDG_RUNTIME_DIR`, `DBUS_SESSION_BUS_ADDRESS`)
/// Chromium moves its browser process into a systemd scope of its own and so
/// out of ours, with its weights and device policy (seen in the spike).
pub fn environment(display: &str, xauthority: &Path, temp: &Path) -> Vec<(String, String)> {
    let t = temp.display().to_string();
    vec![
        ("PATH".into(), "/usr/sbin:/usr/bin:/sbin:/bin".into()),
        ("DISPLAY".into(), display.into()),
        ("XAUTHORITY".into(), xauthority.display().to_string()),
        ("TMPDIR".into(), t.clone()),
        // Caches and the like land in the browser's temporary directory
        // (tmpfs, emptied at every start), not in /root on the SD card.
        ("HOME".into(), t.clone()),
        ("XDG_CONFIG_HOME".into(), format!("{t}/config")),
        ("XDG_CACHE_HOME".into(), format!("{t}/cache")),
        ("LANG".into(), "C.UTF-8".into()),
    ]
}

/// What the status shows of the browser and the touch screen.
#[derive(Default)]
pub struct Stats {
    pub version: Mutex<Option<String>>,
    /// The touch screen's name and its event device (`event0`).
    pub touch: Mutex<Option<(String, String)>>,
}

/// A running browser.
pub struct Session {
    cdp: Arc<Cdp>,
    child: Child,
    page: String,
    pub started: Instant,
    url: String,
    /// The size setting in force (percent).
    scale: u32,
}

/// The page's size in CSS pixels and the device scale factor that fill a
/// `width` x `height` panel at `scale` percent.
pub fn metrics(width: u32, height: u32, scale: u32) -> (u32, u32, f64) {
    let factor = f64::from(scale.clamp(50, 400)) / 100.0;
    let css = |px: u32| ((f64::from(px) / factor).round() as u32).max(1);
    (css(width), css(height), factor)
}

pub struct Launch<'a> {
    pub binary: &'a Path,
    /// The display server's `DISPLAY` and authority file.
    pub display: &'a str,
    pub xauthority: &'a Path,
    pub width: u32,
    pub height: u32,
    /// `Settings::panel_scale`.
    pub scale: u32,
    pub profile: &'a Path,
    /// Start from an empty profile.
    pub fresh: bool,
    /// `TMPDIR` of the browser, emptied before it starts.
    pub temp: &'a Path,
    /// The web interface, e.g. `https://127.0.0.1:443/`.
    pub base: &'a str,
    pub token: &'a str,
    pub stats: Arc<Stats>,
}

/// The cookie the web interface logs in with (`api.rs`), for this browser.
pub fn cookie(base: &str, token: &str) -> Value {
    json!({
        "name": "session",
        "value": token,
        "url": base,
        "path": "/",
        "secure": base.starts_with("https:"),
        "httpOnly": true,
        "sameSite": "Strict",
    })
}

/// The page the panel shows: the web interface, told it is on the panel.
pub fn page_url(base: &str) -> String {
    format!(
        "{}?panel=1#live",
        base.trim_end_matches('/').to_owned() + "/"
    )
}

const SHORT: Duration = Duration::from_secs(10);

impl Session {
    pub fn launch(l: Launch) -> Result<Self> {
        // Kept from one start to the next (the keyboard layout, help already
        // seen); a start after a failed one begins with an empty profile, in
        // case a power cut left it damaged.
        if l.fresh {
            let _ = std::fs::remove_dir_all(l.profile);
        }
        for lock in ["SingletonLock", "SingletonSocket", "SingletonCookie"] {
            let _ = std::fs::remove_file(l.profile.join(lock));
        }
        std::fs::create_dir_all(l.profile).context("browser profile")?;
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(l.profile, std::fs::Permissions::from_mode(0o700));
        }
        let _ = std::fs::remove_dir_all(l.temp);
        let _ = std::fs::create_dir_all(l.temp);
        // A scope of its own with a small CPU and IO weight: Chromium sets the
        // nice value of its own threads (as root even to -8, measured), so
        // only the cgroup keeps it behind the receiver. Its device policy lets
        // it open no device at all (with --disable-gpu it needs none), so no
        // part of it can ever open the display card. Without systemd-run (a
        // test machine) it starts directly.
        let mut command = match systemd_run() {
            Some(run) => {
                let mut c = Command::new(run);
                c.args(SCOPE).arg(l.binary);
                c
            }
            None => Command::new(l.binary),
        };
        command
            .env_clear()
            .envs(environment(l.display, l.xauthority, l.temp))
            .args(args(l.width, l.height, l.scale, l.profile))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        // SAFETY: only async-signal-safe calls between fork and exec.
        unsafe {
            command.pre_exec(|| {
                // Gone with the service, first in line for the OOM killer
                // (`demote` repeats that for every process it starts).
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                libc::setpriority(libc::PRIO_PROCESS, 0, 10);
                let path = c"/proc/self/oom_score_adj";
                let fd = libc::open(path.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
                if fd >= 0 {
                    libc::write(fd, b"1000".as_ptr().cast(), 4);
                    libc::close(fd);
                }
                Ok(())
            });
        }
        let (cdp, child) = Cdp::spawn(command, Box::new(|_, _| {}))?;
        let mut session = Self {
            cdp,
            child,
            page: String::new(),
            started: Instant::now(),
            url: page_url(l.base),
            scale: l.scale,
        };
        if let Err(e) = session.open_page(&l) {
            session.close();
            return Err(e);
        }
        Ok(session)
    }

    fn open_page(&mut self, l: &Launch) -> Result<()> {
        let version = self
            .cdp
            .call(
                "Browser.getVersion",
                json!({}),
                None,
                Duration::from_secs(40),
            )
            .context("the browser did not start")?;
        *l.stats.version.lock_ok() = version["product"].as_str().map(str::to_owned);
        // The kiosk window's page (a new target would be a second window).
        let mut target = None;
        let deadline = Instant::now() + SHORT;
        while target.is_none() && Instant::now() < deadline {
            let targets = self.cdp.call("Target.getTargets", json!({}), None, SHORT)?;
            target = targets["targetInfos"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|t| t["type"] == "page")
                .and_then(|t| t["targetId"].as_str())
                .map(str::to_owned);
            if target.is_none() {
                thread::sleep(Duration::from_millis(100));
            }
        }
        let target = target.ok_or_else(|| anyhow!("the browser shows no page"))?;
        let attached = self.cdp.call(
            "Target.attachToTarget",
            json!({"targetId": target, "flatten": true}),
            None,
            SHORT,
        )?;
        self.page = attached["sessionId"]
            .as_str()
            .ok_or_else(|| anyhow!("no page session"))?
            .to_owned();
        self.cdp
            .call("Page.enable", json!({}), Some(&self.page), SHORT)?;
        self.set_login(l.base, l.token)?;
        let navigated = self.cdp.call(
            "Page.navigate",
            json!({"url": self.url}),
            Some(&self.page),
            SHORT,
        )?;
        if let Some(e) = navigated["errorText"].as_str() {
            anyhow::bail!("cannot open the web interface: {e}");
        }
        Ok(())
    }

    pub fn scale(&self) -> u32 {
        self.scale
    }

    /// Gives the browser the session cookie (again, after the password changed).
    pub fn set_login(&self, base: &str, token: &str) -> Result<()> {
        self.cdp.call(
            "Storage.setCookies",
            json!({"cookies": [cookie(base, token)]}),
            None,
            SHORT,
        )?;
        Ok(())
    }

    /// Forgets the pages before the current one (the blank start page among
    /// them), so that nothing can ever go back to it.
    pub fn forget_history(&self) {
        let _ = self
            .cdp
            .send("Page.resetNavigationHistory", json!({}), Some(&self.page));
    }

    pub fn reload(&self) -> Result<()> {
        self.cdp.call(
            "Page.navigate",
            json!({"url": self.url}),
            Some(&self.page),
            SHORT,
        )?;
        Ok(())
    }

    /// The browser is still there.
    pub fn alive(&mut self) -> bool {
        !self.cdp.closed() && matches!(self.child.try_wait(), Ok(None))
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Ends the browser: asked to close, killed if it does not.
    pub fn close(&mut self) {
        let _ = self.cdp.send("Browser.close", json!({}), None);
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && matches!(self.child.try_wait(), Ok(None)) {
            thread::sleep(Duration::from_millis(100));
        }
        // The whole process group: the zygote and the renderer too.
        // SAFETY: a plain kill(2) of our own child's group.
        unsafe {
            libc::kill(-(self.child.id() as i32), libc::SIGKILL);
        }
        let _ = self.child.wait();
    }

    pub fn exit_status(&mut self) -> String {
        match self.child.try_wait() {
            Ok(Some(s)) => s.to_string(),
            _ => "closed its connection".into(),
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            self.close();
        }
    }
}

/// Where `systemd-run` is, if anywhere.
pub fn systemd_run() -> Option<&'static str> {
    ["/usr/bin/systemd-run", "/bin/systemd-run"]
        .into_iter()
        .find(|p| Path::new(p).is_file())
}

/// `systemd-run --scope`: runs the command in place (same process, same
/// file descriptors) inside a transient scope with these weights; the
/// default weight of everything else is 100. No device may be opened.
pub const SCOPE: [&str; 10] = [
    "--scope",
    "--quiet",
    "--collect",
    "--description=ungoggled touch panel browser",
    "--property=CPUWeight=10",
    "--property=IOWeight=10",
    "--property=StartupCPUWeight=10",
    "--property=DevicePolicy=closed",
    "--slice=system.slice",
    "--",
];

/// The systemd unit (`run-p123-i456.scope`) of a process, from the text of
/// its `/proc/<pid>/cgroup` (cgroup v2: `0::/system.slice/<unit>`).
pub fn scope_unit(cgroup: &str) -> Option<String> {
    cgroup
        .lines()
        .find_map(|l| l.strip_prefix("0::"))
        .and_then(|path| path.rsplit('/').next())
        .filter(|unit| unit.ends_with(".scope"))
        .map(str::to_owned)
}

/// How much of the CPU the browser may use while a live picture runs: one
/// core (of four), checked every 10 ms. Its CPU weight already lets the
/// receiver go first; the quota also bounds what it takes when the Pi has
/// room (a heavy page, heat). Measured on the panel (2026-11-27): scrolling
/// stays at about 52 pictures a second with it (60 without); 60 % of a core
/// gave 21-30 with gaps up to 130 ms, and the default 100 ms period stalls
/// it in long steps. The live decoder (kmssink stand-in) dropped no frame
/// while the panel scrolled even without a quota.
pub const LIVE_QUOTA_PERCENT: u32 = 100;
const QUOTA_PERIOD: &str = "10ms";

/// The `systemctl set-property` values for a quota (`None`: lifted).
pub fn quota_properties(quota: Option<u32>) -> [String; 2] {
    match quota {
        Some(q) => [
            format!("CPUQuota={q}%"),
            format!("CPUQuotaPeriodSec={QUOTA_PERIOD}"),
        ],
        None => ["CPUQuota=".into(), "CPUQuotaPeriodSec=".into()],
    }
}

/// Sets (`Some(percent)`) or lifts (`None`) a CPU quota on the scope of
/// `pid`, for this boot only. `Err` when the scope is not found or systemctl
/// fails.
pub fn limit(pid: u32, quota: Option<u32>) -> Result<()> {
    let cgroup = std::fs::read_to_string(format!("/proc/{pid}/cgroup"))
        .with_context(|| format!("cgroup of {pid}"))?;
    let unit = scope_unit(&cgroup).ok_or_else(|| anyhow!("{pid} is in no scope"))?;
    let properties = quota_properties(quota);
    let status = Command::new("systemctl")
        .args(["set-property", "--runtime", &unit])
        .args(&properties)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .context("systemctl")?;
    anyhow::ensure!(
        status.success(),
        "systemctl set-property {unit} {} failed",
        properties.join(" ")
    );
    Ok(())
}

/// The processes of the browser's process group.
fn group(pgid: u32) -> Vec<u32> {
    std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter(|pid| {
            std::fs::read_to_string(format!("/proc/{pid}/stat"))
                .is_ok_and(|stat| process_group(&stat) == Some(pgid))
        })
        .collect()
}

/// Makes every process of the browser the first the kernel's OOM killer
/// takes (Chromium puts its own value back on the processes it starts).
pub fn demote(pgid: u32) {
    for pid in group(pgid) {
        let _ = std::fs::write(format!("/proc/{pid}/oom_score_adj"), "1000");
    }
}

/// The browser's memory (proportional set size, kB, summed over its process
/// group), from `/proc`.
pub fn memory_kb(pgid: u32) -> Option<u64> {
    let mut total = 0;
    let mut any = false;
    for pid in group(pgid) {
        if let Ok(rollup) = std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")) {
            total += pss_kb(&rollup).unwrap_or(0);
            any = true;
        }
    }
    any.then_some(total)
}

/// Field 5 (process group) of `/proc/<pid>/stat`; the name in field 2 may
/// hold spaces and parentheses, so counting starts after its last `)`.
pub fn process_group(stat: &str) -> Option<u32> {
    let rest = &stat[stat.rfind(')')? + 1..];
    rest.split_whitespace().nth(2)?.parse().ok()
}

/// The `Pss:` line of `smaps_rollup`, in kB.
pub fn pss_kb(rollup: &str) -> Option<u64> {
    rollup
        .lines()
        .find_map(|l| l.strip_prefix("Pss:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_browser_is_a_kiosk_window_at_the_panel_size_and_offline() {
        let a = args(800, 480, 100, Path::new("/var/lib/dji-hdmi/panel-browser"));
        for wanted in [
            "--ozone-platform=x11",
            "--kiosk",
            "--remote-debugging-pipe",
            "--disable-gpu",
            "--window-size=800,480",
            "--window-position=0,0",
            "--force-device-scale-factor=1",
            "--user-data-dir=/var/lib/dji-hdmi/panel-browser",
            "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
            "--touch-slop-distance=4",
            "--touch-events=enabled",
            "--disable-pinch",
        ] {
            assert!(a.iter().any(|x| x == wanted), "{wanted} missing");
        }
        assert!(
            a.iter().any(|x| x.starts_with("--disable-features=")
                && x.contains("OverscrollHistoryNavigation")),
            "no swipe through the history"
        );
        assert!(!a.iter().any(|x| x.starts_with("--headless")));
        assert!(
            !a.iter().any(|x| x.starts_with("--remote-debugging-port")),
            "no port anything else could reach"
        );
        assert_eq!(a.last().map(String::as_str), Some("about:blank"));
        // Bigger: a smaller window at a higher factor, the same panel pixels.
        let a = args(800, 480, 125, Path::new("/x"));
        assert!(a.iter().any(|x| x == "--window-size=640,384"));
        assert!(a.iter().any(|x| x == "--force-device-scale-factor=1.25"));
    }

    #[test]
    fn the_browser_gets_no_session_bus_and_keeps_its_files_in_tmpfs() {
        let env = environment(
            ":0",
            Path::new("/run/x/Xauthority"),
            Path::new("/run/dji-hdmi/panel-tmp"),
        );
        let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("DISPLAY"), Some(":0"));
        assert_eq!(get("XAUTHORITY"), Some("/run/x/Xauthority"));
        assert_eq!(get("HOME"), Some("/run/dji-hdmi/panel-tmp"));
        assert_eq!(get("TMPDIR"), Some("/run/dji-hdmi/panel-tmp"));
        for absent in ["XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"] {
            assert_eq!(get(absent), None, "{absent} would move it out of its scope");
        }
    }

    #[test]
    fn the_browser_scope_allows_no_device() {
        assert!(SCOPE.contains(&"--property=DevicePolicy=closed"));
        assert!(
            !SCOPE
                .iter()
                .any(|x| x.starts_with("--property=DeviceAllow"))
        );
        assert_eq!(SCOPE.last(), Some(&"--"));
    }

    #[test]
    fn the_live_quota_is_one_core_in_short_steps_and_is_lifted_again() {
        assert_eq!(
            quota_properties(Some(LIVE_QUOTA_PERCENT)),
            [
                "CPUQuota=100%".to_owned(),
                "CPUQuotaPeriodSec=10ms".to_owned()
            ]
        );
        assert_eq!(
            quota_properties(None),
            ["CPUQuota=".to_owned(), "CPUQuotaPeriodSec=".to_owned()]
        );
    }

    #[test]
    fn the_scope_is_read_from_the_cgroup() {
        assert_eq!(
            scope_unit("0::/system.slice/run-p282846-i282847.scope\n").as_deref(),
            Some("run-p282846-i282847.scope")
        );
        assert_eq!(scope_unit("0::/system.slice/dji-hdmi.service\n"), None);
        assert_eq!(scope_unit("garbage"), None);
    }

    #[test]
    fn the_cookie_is_the_web_interfaces_own() {
        let c = cookie("https://127.0.0.1:443/", "abc");
        assert_eq!(c["name"], "session");
        assert_eq!(c["value"], "abc");
        assert_eq!(c["secure"], true);
        assert_eq!(c["httpOnly"], true);
        assert_eq!(c["sameSite"], "Strict");
        assert_eq!(cookie("http://127.0.0.1:18191/", "x")["secure"], false);
    }

    #[test]
    fn the_page_is_told_it_is_on_the_panel() {
        assert_eq!(
            page_url("https://127.0.0.1:443/"),
            "https://127.0.0.1:443/?panel=1#live"
        );
        assert_eq!(
            page_url("https://127.0.0.1:18443"),
            "https://127.0.0.1:18443/?panel=1#live"
        );
    }

    #[test]
    fn a_bigger_size_means_fewer_css_pixels() {
        assert_eq!(metrics(800, 480, 100), (800, 480, 1.0));
        assert_eq!(metrics(800, 480, 125), (640, 384, 1.25));
        assert_eq!(metrics(800, 480, 150), (533, 320, 1.5));
        assert_eq!(metrics(1024, 600, 175).0, 585);
    }

    #[test]
    fn process_group_and_pss_come_from_proc_text() {
        let stat = "4242 (chromium (x) y) S 1 4200 4200 0 -1 4194560 ...";
        assert_eq!(process_group(stat), Some(4200));
        assert_eq!(process_group("garbage"), None);
        let rollup = "00400000-7ffc [rollup]\nRss:              250000 kB\nPss:              180123 kB\nPss_Anon: 1 kB\n";
        assert_eq!(pss_kb(rollup), Some(180123));
        assert_eq!(pss_kb("Rss: 1 kB\n"), None);
    }
}
