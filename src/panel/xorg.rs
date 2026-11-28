//! The display server behind the touch panel: a plain Xorg with the `fbdev`
//! driver on the console framebuffer (`/dev/fb0`), which the panel's CRTC
//! scans out. The browser is an ordinary X11 window on it, the touch screen
//! an ordinary libinput device: X draws straight into the framebuffer and
//! touches reach the browser natively (no copying of pictures, no gesture code
//! of ours). No DRM, no compositor, no window manager.
//!
//! Xorg must never touch the display card: its start-up probe opens
//! `/dev/dri/card*` read-write, which would make it the DRM master whenever
//! nobody holds it and lock the HDMI output out. It runs in a transient scope
//! whose device policy only allows the framebuffer, input devices and the
//! console ttys (the probe then fails with EPERM). Its framebuffer set-up
//! (FBIOPUT_VSCREENINFO, unblank) makes the kernel's console emulation
//! commit to every screen when no DRM master holds the card; the caller holds
//! one while Xorg starts and stops (`display::hold_master`).
//! Measured on the test Pi (2026-11-27, Xorg 21.1, fbdev 0.5): the X screen
//! comes out at the size the fbdev emulation reports as visible, the smallest
//! output's mode (800x480 with the DSI panel), with the framebuffer's pitch.
use anyhow::{Context, Result, anyhow, bail};
use std::{
    fs,
    io::Read,
    os::fd::{AsRawFd, FromRawFd, RawFd},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

/// The server itself (`/usr/bin/Xorg` is a wrapper that wants a console login).
pub const XORG: &str = "/usr/lib/xorg/Xorg";
/// What it needs besides itself: the framebuffer and the touch driver.
const MODULES: [&str; 2] = [
    "/usr/lib/xorg/modules/drivers/fbdev_drv.so",
    "/usr/lib/xorg/modules/input/libinput_drv.so",
];

/// The display server and the two drivers are installed.
pub fn installed() -> bool {
    std::iter::once(XORG)
        .chain(MODULES)
        .all(|p| Path::new(p).is_file())
}

/// The configuration: only the framebuffer and the touch screen, nothing
/// found automatically (no GPU, no other input device), no screen saver or
/// power saving (blanking goes through the framebuffer to every screen).
/// `matrix`: how the touch screen's range is scaled onto the X screen (x, y),
/// 1 when the X screen is the panel.
pub fn config(framebuffer: &Path, touch: Option<&Path>, matrix: (f64, f64)) -> String {
    let mut c = String::from(
        "# Written by ungoggled for the touch panel (src/panel/xorg.rs); replaced at every start.
Section \"ServerFlags\"
    Option \"AutoAddGPU\" \"false\"
    Option \"AutoBindGPU\" \"false\"
    Option \"AutoAddDevices\" \"false\"
    Option \"AutoEnableDevices\" \"false\"
    Option \"DontVTSwitch\" \"true\"
    Option \"DontZap\" \"true\"
    Option \"BlankTime\" \"0\"
    Option \"StandbyTime\" \"0\"
    Option \"SuspendTime\" \"0\"
    Option \"OffTime\" \"0\"
EndSection
Section \"Module\"
    Disable \"glx\"
EndSection
",
    );
    c += &format!(
        "Section \"Device\"
    Identifier \"panel-fb\"
    Driver \"fbdev\"
    Option \"fbdev\" \"{}\"
    Option \"ShadowFB\" \"true\"
EndSection
Section \"Monitor\"
    Identifier \"panel-monitor\"
    Option \"DPMS\" \"false\"
EndSection
Section \"Screen\"
    Identifier \"panel-screen\"
    Device \"panel-fb\"
    Monitor \"panel-monitor\"
    DefaultDepth 16
    SubSection \"Display\"
        Depth 16
    EndSubSection
EndSection
",
        framebuffer.display()
    );
    if let Some(touch) = touch {
        c += &format!(
            "Section \"InputDevice\"
    Identifier \"panel-touch\"
    Driver \"libinput\"
    Option \"Device\" \"{}\"
    Option \"TransformationMatrix\" \"{:.6} 0 0 0 {:.6} 0 0 0 1\"
EndSection
",
            touch.display(),
            matrix.0,
            matrix.1
        );
    }
    c += "Section \"ServerLayout\"
    Identifier \"panel\"
    Screen \"panel-screen\"
";
    if touch.is_some() {
        c += "    InputDevice \"panel-touch\" \"SendCoreEvents\"\n";
    }
    c += "    Option \"AutoAddDevices\" \"false\"
    Option \"AutoEnableDevices\" \"false\"
EndSection
";
    c
}

/// The touch screen's range covers the whole X screen; the panel is
/// `panel` pixels of the `screen` X shows (the same size, normally).
pub fn touch_matrix(panel: (u32, u32), screen: (u32, u32)) -> (f64, f64) {
    let ratio = |p: u32, s: u32| {
        if s == 0 {
            1.0
        } else {
            f64::from(p) / f64::from(s)
        }
    };
    (ratio(panel.0, screen.0), ratio(panel.1, screen.1))
}

/// Xorg's own arguments. `-sharevts`: it leaves the console's virtual
/// terminal alone (no KD_GRAPHICS, no VT switch, so the console can always
/// come back); `-nocursor`: a touch screen has no pointer to show;
/// `-background none`: the panel keeps our splash until the browser's window
/// covers it; `-displayfd`: it says on that descriptor when it is ready (and
/// picks a free display number itself).
pub fn args(
    config: &Path,
    config_dir: &Path,
    log: &Path,
    auth: &Path,
    displayfd: i32,
) -> Vec<String> {
    let p = |p: &Path| p.display().to_string();
    vec![
        "-config".into(),
        p(config),
        "-configdir".into(),
        p(config_dir),
        "-auth".into(),
        p(auth),
        "-nolisten".into(),
        "tcp".into(),
        "-noreset".into(),
        "-novtswitch".into(),
        "-sharevts".into(),
        "-nocursor".into(),
        "-background".into(),
        "none".into(),
        "-s".into(),
        "0".into(),
        "-dpms".into(),
        "-logfile".into(),
        p(log),
        "-displayfd".into(),
        displayfd.to_string(),
    ]
}

/// The transient scope Xorg runs in (`systemd-run --scope`): small CPU and IO
/// weights like the browser's, and a device policy that lets it open only
/// the framebuffer, input devices and the console ttys: never `/dev/dri`.
pub fn scope(framebuffer: &Path) -> Vec<String> {
    let mut a: Vec<String> = [
        "--scope",
        "--quiet",
        "--collect",
        "--description=ungoggled touch panel display server",
        "--slice=system.slice",
        "--property=CPUWeight=10",
        "--property=IOWeight=10",
        "--property=StartupCPUWeight=10",
        "--property=DevicePolicy=closed",
    ]
    .map(String::from)
    .to_vec();
    for allow in [
        format!("{} rw", framebuffer.display()),
        "char-input rw".into(),
        "/dev/tty0 rw".into(),
        "/dev/tty1 rw".into(),
        "/dev/tty rw".into(),
    ] {
        a.push(format!("--property=DeviceAllow={allow}"));
    }
    a.push("--".into());
    a
}

/// An X authority file with one cookie for every display on this host
/// (FamilyWild): only who can read the file (root) may connect.
pub fn xauthority(cookie: &[u8; 16]) -> Vec<u8> {
    let mut out = Vec::new();
    let field = |out: &mut Vec<u8>, b: &[u8]| {
        out.extend_from_slice(&(b.len() as u16).to_be_bytes());
        out.extend_from_slice(b);
    };
    out.extend_from_slice(&0xffffu16.to_be_bytes());
    field(&mut out, b"");
    field(&mut out, b"");
    field(&mut out, b"MIT-MAGIC-COOKIE-1");
    field(&mut out, cookie);
    out
}

/// The visible size the fbdev emulation reports (FBIOGET_VSCREENINFO
/// xres/yres): the smallest output's mode, which becomes the X screen.
pub fn visible_size(framebuffer: &Path) -> Option<(u32, u32)> {
    let file = fs::File::open(framebuffer).ok()?;
    let mut info = [0u8; 160];
    // SAFETY: the kernel writes at most sizeof(fb_var_screeninfo) = 160 bytes.
    let ok = unsafe { libc::ioctl(file.as_raw_fd(), 0x4600 as _, info.as_mut_ptr()) };
    if ok != 0 {
        return None;
    }
    let word = |i: usize| u32::from_ne_bytes(info[i..i + 4].try_into().unwrap_or_default());
    Some((word(0), word(4)))
}

/// Where Xorg keeps its files (tmpfs): config, empty config directory, log,
/// authority file.
pub struct Files {
    pub dir: PathBuf,
}

impl Files {
    pub fn config(&self) -> PathBuf {
        self.dir.join("xorg.conf")
    }
    pub fn config_dir(&self) -> PathBuf {
        self.dir.join("xorg.conf.d")
    }
    pub fn log(&self) -> PathBuf {
        self.dir.join("Xorg.log")
    }
    pub fn auth(&self) -> PathBuf {
        self.dir.join("Xauthority")
    }
}

/// A running display server.
pub struct Server {
    child: Child,
    /// `:0`, as the browser's `DISPLAY`.
    pub display: String,
    pub auth: PathBuf,
    pub started: Instant,
}

/// What a start needs.
pub struct Start<'a> {
    pub framebuffer: &'a Path,
    pub touch: Option<&'a Path>,
    pub panel: (u32, u32),
    pub files: &'a Files,
}

fn random_cookie() -> [u8; 16] {
    let mut cookie = [0u8; 16];
    // SAFETY: getrandom writes at most `cookie.len()` bytes into it.
    let n = unsafe { libc::getrandom(cookie.as_mut_ptr().cast(), cookie.len(), 0) };
    if n != 16 {
        // Never expected; still a cookie nobody can guess from outside.
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
            .to_le_bytes();
        cookie.copy_from_slice(&t);
    }
    cookie
}

/// The last lines of Xorg's log that say what went wrong.
fn log_errors(log: &Path) -> String {
    let text = fs::read_to_string(log).unwrap_or_default();
    let errors: Vec<&str> = text
        .lines()
        .filter(|l| l.contains("(EE)") && !l.contains("(WW) warning, (EE) error"))
        .collect();
    errors[errors.len().saturating_sub(3)..].join("; ")
}

impl Server {
    pub fn start(s: &Start) -> Result<Self> {
        let files = s.files;
        let _ = fs::remove_dir_all(&files.dir);
        fs::create_dir_all(files.config_dir()).context("display server files")?;
        let screen = visible_size(s.framebuffer).unwrap_or(s.panel);
        if screen != s.panel {
            eprintln!(
                "touch panel: the framebuffer shows {}x{}, the panel is {}x{}; the picture may not fit",
                screen.0, screen.1, s.panel.0, s.panel.1
            );
        }
        fs::write(
            files.config(),
            config(s.framebuffer, s.touch, touch_matrix(s.panel, screen)),
        )
        .context("write the display server configuration")?;
        {
            use std::os::unix::fs::OpenOptionsExt;
            let mut f = fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(files.auth())
                .context("write the display server's authority file")?;
            std::io::Write::write_all(&mut f, &xauthority(&random_cookie()))?;
        }
        let (read, write) = pipe()?;
        let systemd_run = super::browser::systemd_run();
        let mut command = match systemd_run {
            Some(run) => {
                let mut c = Command::new(run);
                c.args(scope(s.framebuffer)).arg(XORG);
                c
            }
            None => Command::new(XORG),
        };
        command
            .args(args(
                &files.config(),
                &files.config_dir(),
                &files.log(),
                &files.auth(),
                3,
            ))
            .env_clear()
            .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        // SAFETY: only async-signal-safe calls between fork and exec.
        unsafe {
            command.pre_exec(move || {
                // Out of the way first (it may be 3 already, and dup2 onto
                // itself would keep close-on-exec), then onto 3.
                let moved = libc::fcntl(write, libc::F_DUPFD_CLOEXEC, 10);
                if moved < 0 || libc::dup2(moved, 3) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                let path = c"/proc/self/oom_score_adj";
                let fd = libc::open(path.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
                if fd >= 0 {
                    libc::write(fd, b"1000".as_ptr().cast(), 4);
                    libc::close(fd);
                }
                Ok(())
            });
        }
        let spawned = command.spawn();
        // SAFETY: the child has its copy; this end is ours to close.
        unsafe {
            libc::close(write);
        }
        // SAFETY: freshly created, owned only here from now on.
        let mut reader = unsafe { fs::File::from_raw_fd(read) };
        let mut child = spawned.context("start the display server")?;
        let started = Instant::now();
        let display = match read_display(&mut reader, Duration::from_secs(20)) {
            Ok(d) => d,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                bail!("{e:#}; {}", log_errors(&files.log()));
            }
        };
        Ok(Self {
            child,
            display: format!(":{display}"),
            auth: files.auth(),
            started,
        })
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// The server is still running.
    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Asked to end (it puts the framebuffer back as it was), killed if it
    /// does not within three seconds.
    pub fn stop(&mut self) {
        // SAFETY: a plain kill(2) of our own child.
        unsafe {
            libc::kill(self.child.id() as i32, libc::SIGTERM);
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && matches!(self.child.try_wait(), Ok(None)) {
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            self.stop();
        }
    }
}

fn pipe() -> Result<(RawFd, RawFd)> {
    let mut fds = [0 as RawFd; 2];
    // SAFETY: `fds` has room for the two descriptors pipe2 writes.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return Err(std::io::Error::last_os_error()).context("pipe2");
    }
    Ok((fds[0], fds[1]))
}

/// The display number Xorg writes to its `-displayfd` once it accepts
/// clients ("0\n"); an error when it exits first or takes too long.
fn read_display(reader: &mut fs::File, limit: Duration) -> Result<u32> {
    let deadline = Instant::now() + limit;
    let mut text = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            bail!("the display server did not start within {limit:?}");
        }
        let mut poll = libc::pollfd {
            fd: reader.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let ms = i32::try_from(left.as_millis()).unwrap_or(i32::MAX);
        // SAFETY: one valid pollfd.
        let ready = unsafe { libc::poll(&mut poll, 1, ms) };
        if ready < 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e).context("wait for the display server");
        }
        if ready == 0 {
            continue;
        }
        let mut chunk = [0u8; 16];
        let n = reader.read(&mut chunk).context("read the display number")?;
        if n == 0 {
            return Err(anyhow!("the display server ended while starting"));
        }
        text.extend_from_slice(&chunk[..n]);
        if text.contains(&b'\n') {
            return parse_display(&text);
        }
    }
}

/// "0\n" -> 0.
pub fn parse_display(text: &[u8]) -> Result<u32> {
    String::from_utf8_lossy(text).trim().parse().map_err(|_| {
        anyhow!(
            "the display server said {:?}",
            String::from_utf8_lossy(text)
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_configuration_has_the_framebuffer_and_the_touch_screen_and_nothing_else() {
        let c = config(
            Path::new("/dev/fb0"),
            Some(Path::new("/dev/input/event0")),
            (1.0, 1.0),
        );
        for wanted in [
            "Driver \"fbdev\"",
            "Option \"fbdev\" \"/dev/fb0\"",
            "Option \"ShadowFB\" \"true\"",
            "Option \"AutoAddGPU\" \"false\"",
            "Option \"AutoBindGPU\" \"false\"",
            "Option \"AutoAddDevices\" \"false\"",
            "Option \"BlankTime\" \"0\"",
            "Option \"DPMS\" \"false\"",
            "DefaultDepth 16",
            "Driver \"libinput\"",
            "Option \"Device\" \"/dev/input/event0\"",
            "\"1.000000 0 0 0 1.000000 0 0 0 1\"",
            "InputDevice \"panel-touch\" \"SendCoreEvents\"",
            "Disable \"glx\"",
        ] {
            assert!(c.contains(wanted), "{wanted} missing in\n{c}");
        }
        assert!(!c.contains("modesetting"), "never the DRM driver");
        // Every section is closed.
        let balanced = |c: &str| {
            let count = |w: &str| c.lines().filter(|l| l.trim_start().starts_with(w)).count();
            count("Section ") == count("EndSection")
                && count("SubSection ") == count("EndSubSection")
        };
        assert!(balanced(&c));
        // Without a touch screen: no input device at all.
        let bare = config(Path::new("/dev/fb0"), None, (1.0, 1.0));
        assert!(!bare.contains("libinput"));
        assert!(!bare.contains("panel-touch"));
        assert!(balanced(&bare));
    }

    #[test]
    fn the_touch_range_is_scaled_onto_the_panel_part_of_the_x_screen() {
        assert_eq!(touch_matrix((800, 480), (800, 480)), (1.0, 1.0));
        let (x, y) = touch_matrix((800, 480), (1920, 1080));
        assert!((x - 0.416_667).abs() < 1e-5 && (y - 0.444_444).abs() < 1e-5);
        assert_eq!(touch_matrix((800, 480), (0, 0)), (1.0, 1.0));
    }

    #[test]
    fn xorg_shares_the_console_and_reports_when_it_is_ready() {
        let a = args(
            Path::new("/run/x/xorg.conf"),
            Path::new("/run/x/xorg.conf.d"),
            Path::new("/run/x/Xorg.log"),
            Path::new("/run/x/Xauthority"),
            3,
        );
        let has = |pair: [&str; 2]| a.windows(2).any(|w| w[0] == pair[0] && w[1] == pair[1]);
        assert!(has(["-config", "/run/x/xorg.conf"]));
        assert!(
            has(["-configdir", "/run/x/xorg.conf.d"]),
            "not /etc/X11/xorg.conf.d"
        );
        assert!(has(["-auth", "/run/x/Xauthority"]));
        assert!(has(["-nolisten", "tcp"]));
        assert!(has(["-displayfd", "3"]));
        assert!(has(["-s", "0"]));
        for flag in ["-sharevts", "-novtswitch", "-noreset", "-nocursor", "-dpms"] {
            assert!(a.iter().any(|x| x == flag), "{flag} missing");
        }
        assert!(
            !a.iter().any(|x| x.starts_with(":")),
            "the display number is Xorg's choice"
        );
    }

    #[test]
    fn the_scope_never_lets_xorg_open_the_display_card() {
        let s = scope(Path::new("/dev/fb0"));
        assert!(s.iter().any(|x| x == "--property=DevicePolicy=closed"));
        assert!(s.iter().any(|x| x == "--property=DeviceAllow=/dev/fb0 rw"));
        assert!(
            s.iter()
                .any(|x| x == "--property=DeviceAllow=char-input rw")
        );
        assert!(s.iter().any(|x| x == "--property=CPUWeight=10"));
        assert!(!s.iter().any(|x| x.contains("/dev/dri")));
        assert_eq!(s.last().map(String::as_str), Some("--"));
    }

    #[test]
    fn the_authority_file_is_one_wildcard_cookie() {
        let cookie = [7u8; 16];
        let a = xauthority(&cookie);
        assert_eq!(&a[..2], &[0xff, 0xff], "FamilyWild");
        assert_eq!(&a[2..6], &[0, 0, 0, 0], "no address, no display number");
        assert_eq!(&a[6..8], &[0, 18]);
        assert_eq!(&a[8..26], b"MIT-MAGIC-COOKIE-1");
        assert_eq!(&a[26..28], &[0, 16]);
        assert_eq!(&a[28..], &cookie);
    }

    #[test]
    fn the_display_number_is_read_from_its_line() {
        assert_eq!(parse_display(b"0\n").unwrap(), 0);
        assert_eq!(parse_display(b"12\n").unwrap(), 12);
        assert!(parse_display(b"x\n").is_err());
    }
}
