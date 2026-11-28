//! "Is my box OK before I drive to the field?": a few rows, each a fact the Pi
//! can state for certain (a green, amber or red dot and one line), for the
//! System tab and the diagnostics download. Amber and red only for facts:
//! the under-voltage bit, a card that is nearly full, a read-only root
//! filesystem, card errors the kernel logged. Everything else is information.
use serde_json::{Value, json};
use std::{
    path::Path,
    process::{Command, Stdio},
};

const GIB: u64 = 1024 * 1024 * 1024;

fn row(id: &str, label: &str, level: &str, text: impl Into<String>) -> Value {
    json!({"id": id, "label": label, "level": level, "text": text.into()})
}

/// `vcgencmd get_throttled` as the status carries it (`power.now`,
/// `power.since_boot`).
pub fn power_row(status: &Value) -> Value {
    let list = |key: &str| -> Vec<String> {
        status["power"][key]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    };
    if status.get("power").is_none() {
        return row(
            "power",
            "Power supply",
            "info",
            "Not reported on this system",
        );
    }
    let (now, since) = (list("now"), list("since_boot"));
    if now.iter().any(|f| f == "under-voltage") {
        return row(
            "power",
            "Power supply",
            "bad",
            "Under-voltage right now. Use a supply with 5 V and at least 3 A.",
        );
    }
    if !now.is_empty() {
        return row(
            "power",
            "Power supply",
            "warn",
            "The Pi is slowing itself down right now (heat or power).",
        );
    }
    if since.iter().any(|f| f == "under-voltage") {
        return row(
            "power",
            "Power supply",
            "warn",
            "Under-voltage happened since the Pi started.",
        );
    }
    if !since.is_empty() {
        return row(
            "power",
            "Power supply",
            "info",
            "The Pi slowed itself down since it started, but not now.",
        );
    }
    row(
        "power",
        "Power supply",
        "ok",
        "No power or heat problems since the Pi started",
    )
}

pub fn temperature_row(status: &Value) -> Value {
    let Some(t) = status["temperature_c"].as_f64() else {
        return row("temperature", "Temperature", "info", "Not reported");
    };
    let level = if t >= 80.0 {
        "bad"
    } else if t >= 70.0 {
        "warn"
    } else {
        "ok"
    };
    let note = match level {
        "bad" => " The Pi slows itself down from here. Shade it or give it a fan.",
        "warn" => " Getting warm.",
        _ => "",
    };
    row(
        "temperature",
        "Temperature",
        level,
        format!("{t:.0} °C.{note}"),
    )
}

fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / GIB as f64)
}

/// Free space on the system card.
pub fn storage_row(avail: u64, total: u64) -> Value {
    let level = if avail < GIB {
        "bad"
    } else if avail < 3 * GIB {
        "warn"
    } else {
        "ok"
    };
    let note = match level {
        "bad" => " Recording stops below 2 GB free. Delete recordings under Videos.",
        "warn" => " Getting full: recording stops below 2 GB free.",
        _ => "",
    };
    row(
        "storage",
        "SD card space",
        level,
        format!("{} free of {}.{note}", gb(avail), gb(total)),
    )
}

/// Whether the root filesystem filled the card (the first boot grows it).
pub fn expansion_row(fs_total: u64, card_bytes: u64) -> Option<Value> {
    if card_bytes < 3 * GIB {
        return None;
    }
    Some(if (fs_total as f64) < card_bytes as f64 * 0.7 {
        row(
            "expansion",
            "Card size",
            "warn",
            format!(
                "The system uses only {} of the {} card: the first start did not finish growing it.",
                gb(fs_total),
                gb(card_bytes)
            ),
        )
    } else {
        row(
            "expansion",
            "Card size",
            "ok",
            format!("The system uses the whole {} card", gb(card_bytes)),
        )
    })
}

/// Lines of the kernel log that report trouble with the system card (not the
/// Wi-Fi chip, which hangs on the same bus): I/O errors and timeouts on
/// `mmcblk0`, file system errors, a file system turned read-only.
pub fn card_error_lines(kernel_log: &str) -> usize {
    kernel_log
        .lines()
        .filter(|l| {
            let l = l.to_ascii_lowercase();
            // Not every "error" word: a normal mount line says "errors=remount-ro".
            (l.contains("mmcblk0") && (l.contains("i/o error") || l.contains("timeout")))
                || l.contains("ext4-fs error")
                || l.contains("ext4-fs (mmcblk0") && l.contains("read-only")
                || l.contains("remounting filesystem read-only")
        })
        .count()
}

/// Whether the root filesystem is on the SD card (`mmcblk0`).
pub fn root_on_card(mounts: &str) -> bool {
    mounts.lines().any(|l| {
        let mut f = l.split_whitespace();
        let (dev, mount) = (f.next(), f.next());
        mount == Some("/") && dev.is_some_and(|d| d.starts_with("/dev/mmcblk0"))
    })
}
/// Whether `/proc/mounts` says the root filesystem is read-only.
pub fn root_read_only(mounts: &str) -> bool {
    mounts.lines().any(|l| {
        let mut f = l.split_whitespace();
        let (_dev, mount, _fs, opts) = (f.next(), f.next(), f.next(), f.next());
        mount == Some("/") && opts.is_some_and(|o| o.split(',').any(|x| x == "ro"))
    })
}

pub fn card_row(read_only: bool, error_lines: Option<usize>) -> Option<Value> {
    if read_only {
        return Some(row(
            "card",
            "Card health",
            "bad",
            "The system is mounted read-only: the card or its file system has failed. Copy your recordings off and reflash or replace the card.",
        ));
    }
    let n = error_lines?;
    Some(if n > 0 {
        row(
            "card",
            "Card health",
            "warn",
            format!(
                "{n} card error message{} in the kernel log. A worn or loose card is likely: copy your recordings off and consider a new card.",
                if n == 1 { "" } else { "s" }
            ),
        )
    } else {
        row(
            "card",
            "Card health",
            "ok",
            "No card errors in the kernel log",
        )
    })
}

/// Whether the end of a boot's journal shows a regular shutdown.
pub fn ended_with_shutdown(tail: &str) -> bool {
    [
        "Shutting down.",
        "Reached target Power-Off",
        "Reached target System Power Off",
        "Reached target Reboot",
        "Reached target System Reboot",
        "Reached target Final Step",
        "systemd-shutdown",
    ]
    .iter()
    .any(|m| tail.contains(m))
}

pub fn power_cut_row(cuts: usize, checked: usize) -> Option<Value> {
    (checked > 0).then(|| {
        row(
            "power_cuts",
            "Earlier starts",
            "info",
            if cuts == 0 {
                format!("The last {checked} starts all ended with a shutdown")
            } else {
                format!(
                    "{cuts} of the last {checked} starts ended without a shutdown (the power was cut). Normal when you pull the battery; shut down first when you can."
                )
            },
        )
    })
}

pub fn clock_row(status: &Value) -> Value {
    if status["time_synced"].as_bool() == Some(true) {
        row("clock", "Clock", "ok", "Set from a phone or the network")
    } else {
        row(
            "clock",
            "Clock",
            "info",
            "Not set yet: recordings and the log carry a wrong date until a phone opens the console.",
        )
    }
}

pub fn software_row(status: &Value) -> Value {
    let version = status["version"].as_str().unwrap_or("?");
    if status["reboot_required"].as_bool() == Some(true) {
        row(
            "software",
            "Software",
            "warn",
            format!("ungoggled v{version}. Restart the Pi once to finish the last update."),
        )
    } else {
        row(
            "software",
            "Software",
            "ok",
            format!("ungoggled v{version}"),
        )
    }
}

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .any(|d| d.join(program).is_file())
}
fn gst_has(element: &str) -> Option<bool> {
    if !on_path("gst-inspect-1.0") {
        return None;
    }
    Command::new("timeout")
        .args(["5", "gst-inspect-1.0", "--exists", element])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok()
        .map(|s| s.success())
}

/// The tool rows, asked once: what is installed cannot change without an
/// update (which restarts the service), and `gst-inspect-1.0` is slow.
pub fn tools_rows() -> Vec<Value> {
    static TOOLS: std::sync::OnceLock<Vec<Value>> = std::sync::OnceLock::new();
    TOOLS.get_or_init(tools_rows_now).clone()
}
fn tools_rows_now() -> Vec<Value> {
    let mut rows = Vec::new();
    rows.push(if on_path("mpv") {
        row("mpv", "Video player", "ok", "mpv is installed (USB videos, recordings, replay)")
    } else {
        row(
            "mpv",
            "Video player",
            "warn",
            "mpv is missing: USB videos, recordings and replay cannot be played. Install an update or reflash.",
        )
    });
    match (gst_has("x264enc"), gst_has("mpegtsmux")) {
        (Some(true), Some(true)) => rows.push(row(
            "stream",
            "Spectator stream",
            "ok",
            "Both quality levels are available",
        )),
        (Some(_), Some(_)) => rows.push(row(
            "stream",
            "Spectator stream",
            "warn",
            "A GStreamer plugin is missing (x264enc or mpegtsmux): the Reduced quality or the whole stream cannot start.",
        )),
        _ => {}
    }
    rows
}

fn statvfs(path: &str) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let c_path = std::ffi::CString::new(Path::new(path).as_os_str().as_bytes()).ok()?;
    // SAFETY: a zeroed statvfs is a valid out-parameter for the call below.
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    let frsize = stat.f_frsize as u64;
    Some((stat.f_bavail as u64 * frsize, stat.f_blocks as u64 * frsize))
}

fn journal(args: &[&str]) -> Option<String> {
    let out = Command::new("timeout")
        .arg("8")
        .arg("journalctl")
        .args(args)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn wifi_row() -> Option<Value> {
    let share = crate::wifi::share();
    match share["mode"].as_str() {
        Some("ap") => {
            let name = share["ssid"].as_str().unwrap_or("?");
            let clients = Command::new("timeout")
                .args(["3", "iw", "dev", "wlan0", "station", "dump"])
                .stderr(Stdio::null())
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| {
                    String::from_utf8_lossy(&o.stdout)
                        .matches("Station ")
                        .count()
                });
            Some(row(
                "wifi",
                "Wi-Fi",
                "ok",
                match clients {
                    Some(n) => format!(
                        "Own network \"{name}\", {n} device{} connected",
                        if n == 1 { "" } else { "s" }
                    ),
                    None => format!("Own network \"{name}\""),
                },
            ))
        }
        Some("client") => Some(row(
            "wifi",
            "Wi-Fi",
            "ok",
            format!("Joined \"{}\"", share["ssid"].as_str().unwrap_or("?")),
        )),
        _ => None,
    }
}

/// All rows, for the status `status` (the snapshot `/api/status` gives).
/// Blocking: a few quick commands and file reads; call it off the async runtime.
pub fn collect(status: &Value) -> Value {
    let mut rows = vec![power_row(status), temperature_row(status)];
    let mounts_now = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
    if let Some((avail, total)) = statvfs("/") {
        rows.push(storage_row(avail, total));
        let card_sectors = std::fs::read_to_string("/sys/block/mmcblk0/size")
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok());
        // Only when the system really is on that card (not on a USB disk with an
        // SD card merely inserted).
        if let Some(sectors) = card_sectors
            && root_on_card(&mounts_now)
            && let Some(r) = expansion_row(total, sectors * 512)
        {
            rows.push(r);
        }
    }
    let kernel = journal(&["-k", "--no-pager", "-q", "-o", "cat", "-n", "50000"]);
    if let Some(r) = card_row(
        root_read_only(&mounts_now),
        kernel.as_deref().map(card_error_lines),
    ) {
        rows.push(r);
    }
    // The last few starts before this one: did each end with a shutdown?
    let boots = journal(&["--list-boots", "--no-pager", "-q"]).unwrap_or_default();
    let mut checked = 0;
    let mut cuts = 0;
    for index in 1..=6 {
        let wanted = format!("-{index}");
        if !boots
            .lines()
            .any(|l| l.split_whitespace().next() == Some(wanted.as_str()))
        {
            break;
        }
        if let Some(tail) = journal(&["-b", &wanted, "-n", "60", "--no-pager", "-q", "-o", "cat"]) {
            checked += 1;
            if !ended_with_shutdown(&tail) {
                cuts += 1;
            }
        }
    }
    rows.extend(power_cut_row(cuts, checked));
    rows.push(clock_row(status));
    rows.push(software_row(status));
    rows.extend(tools_rows());
    rows.extend(wifi_row());
    // The worst level, for a single dot somewhere else.
    let worst = ["bad", "warn", "info", "ok"]
        .into_iter()
        .find(|l| rows.iter().any(|r| r["level"] == *l))
        .unwrap_or("ok");
    json!({"rows": rows, "worst": worst})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(now: &[&str], since: &[&str]) -> Value {
        json!({"power": {"now": now, "since_boot": since}, "temperature_c": 55.2,
               "time_synced": true, "version": "0.3.54", "reboot_required": false})
    }

    #[test]
    fn the_power_row_says_only_what_the_flags_prove() {
        assert_eq!(power_row(&status(&[], &[]))["level"], "ok");
        assert_eq!(
            power_row(&status(&["under-voltage"], &["under-voltage"]))["level"],
            "bad"
        );
        assert_eq!(power_row(&status(&["throttled"], &[]))["level"], "warn");
        assert_eq!(power_row(&status(&[], &["under-voltage"]))["level"], "warn");
        // Heat since boot alone is only information, not an alarm.
        assert_eq!(power_row(&status(&[], &["throttled"]))["level"], "info");
        assert_eq!(power_row(&json!({}))["level"], "info");
    }

    #[test]
    fn temperature_and_space_have_thresholds_and_say_so() {
        assert_eq!(
            temperature_row(&json!({"temperature_c": 55.0}))["level"],
            "ok"
        );
        assert_eq!(
            temperature_row(&json!({"temperature_c": 72.0}))["level"],
            "warn"
        );
        assert_eq!(
            temperature_row(&json!({"temperature_c": 81.0}))["level"],
            "bad"
        );
        assert_eq!(temperature_row(&json!({}))["level"], "info");
        assert_eq!(storage_row(20 * GIB, 117 * GIB)["level"], "ok");
        assert_eq!(storage_row(2 * GIB, 117 * GIB)["level"], "warn");
        assert_eq!(storage_row(GIB / 2, 117 * GIB)["level"], "bad");
        assert!(
            storage_row(20 * GIB, 117 * GIB)["text"]
                .as_str()
                .unwrap()
                .contains("20.0 GB free of 117.0 GB")
        );
    }

    #[test]
    fn a_card_that_was_not_grown_is_noticed_but_small_devices_are_not_judged() {
        assert_eq!(
            expansion_row(2 * GIB + 600 * 1024 * 1024, 32 * GIB).unwrap()["level"],
            "warn"
        );
        assert_eq!(expansion_row(29 * GIB, 32 * GIB).unwrap()["level"], "ok");
        assert!(expansion_row(GIB, 2 * GIB).is_none());
    }

    #[test]
    fn card_errors_are_counted_from_the_kernel_log_but_not_the_wifi_chip() {
        let log = "\
mmc1: card 0001 removed
brcmfmac: brcmf_sdio_hostmail: error 1
mmc0: Timeout waiting for hardware interrupt.
blk_update_request: I/O error, dev mmcblk0, sector 123 op 0x0:(READ)
Buffer I/O error on dev mmcblk0p2, logical block 5
EXT4-fs error (device mmcblk0p2): ext4_find_entry:1455: inode #2: comm x
EXT4-fs (mmcblk0p2): Remounting filesystem read-only
usb 1-1: new high-speed USB device
";
        // The Wi-Fi chip's lines (mmc1/brcmfmac) and a bare mmc0 timeout without
        // the block device are not counted; the four lines about mmcblk0 are.
        assert_eq!(card_error_lines(log), 4);
        assert_eq!(card_error_lines("usb 1-1: new device\n"), 0);
    }

    #[test]
    fn a_mount_line_with_errors_remount_ro_is_not_a_card_error() {
        assert_eq!(
            card_error_lines(
                "EXT4-fs (mmcblk0p2): re-mounted. Opts: errors=remount-ro. Quota mode: none.
"
            ),
            0
        );
        assert!(root_on_card(
            "/dev/mmcblk0p2 / ext4 rw 0 0
"
        ));
        assert!(!root_on_card(
            "/dev/sda2 / ext4 rw 0 0
/dev/mmcblk0p1 /boot vfat rw 0 0
"
        ));
    }

    #[test]
    fn a_read_only_root_is_a_failure_and_card_rows_follow() {
        let ok = "/dev/mmcblk0p2 / ext4 rw,noatime 0 0\n/dev/mmcblk0p1 /boot/firmware vfat ro,relatime 0 0\n";
        let ro = "/dev/mmcblk0p2 / ext4 ro,noatime 0 0\n";
        assert!(!root_read_only(ok), "only the root mount counts");
        assert!(root_read_only(ro));
        assert_eq!(card_row(true, Some(0)).unwrap()["level"], "bad");
        assert_eq!(card_row(false, Some(3)).unwrap()["level"], "warn");
        assert_eq!(card_row(false, Some(0)).unwrap()["level"], "ok");
        assert!(
            card_row(false, None).is_none(),
            "no kernel log: nothing is claimed"
        );
    }

    #[test]
    fn a_boot_without_a_shutdown_is_a_power_cut() {
        assert!(ended_with_shutdown("a\nReached target Reboot.\nb"));
        assert!(ended_with_shutdown(
            "systemd-shutdown[1]: Syncing filesystems"
        ));
        assert!(!ended_with_shutdown(
            "heartbeat: phase=streaming\nstatus hdmi: playing -> fallback"
        ));
        assert_eq!(power_cut_row(2, 6).unwrap()["level"], "info");
        assert!(power_cut_row(0, 0).is_none());
        assert!(
            power_cut_row(0, 4).unwrap()["text"]
                .as_str()
                .unwrap()
                .contains("all ended with a shutdown")
        );
    }

    #[test]
    fn clock_and_software_rows() {
        assert_eq!(clock_row(&json!({"time_synced": true}))["level"], "ok");
        assert_eq!(clock_row(&json!({}))["level"], "info");
        assert_eq!(software_row(&status(&[], &[]))["level"], "ok");
        let pending = json!({"version": "0.3.54", "reboot_required": true});
        assert_eq!(software_row(&pending)["level"], "warn");
    }

    #[test]
    fn collect_always_answers_with_rows_and_a_worst_level() {
        let all = collect(&status(&[], &[]));
        let rows = all["rows"].as_array().unwrap();
        assert!(rows.len() >= 4, "{all}");
        for r in rows {
            for key in ["id", "label", "level", "text"] {
                assert!(r[key].is_string(), "{key} in {r}");
            }
        }
        assert!(["ok", "info", "warn", "bad"].contains(&all["worst"].as_str().unwrap()));
    }
}
