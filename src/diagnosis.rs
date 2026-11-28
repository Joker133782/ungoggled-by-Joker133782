//! What happened to the receiver in the last weeks, counted from the service
//! log. The lines are the ones `diag.rs` and `session.rs` write; the tests at
//! the bottom produce them with the real writers, so a changed line format
//! breaks a test instead of silently emptying this report.
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader},
    process::{Command, Stdio},
};

/// How many of the newest journal lines are read (about 30 days of an
/// unusually busy log; the journal itself is capped at 100 MB).
const MAX_LINES: &str = "400000";

#[derive(Default)]
pub struct Report {
    lines: u64,
    service_starts: u32,
    picture_started: u32,
    picture_lost: u32,
    usb_attached: u32,
    usb_detached: u32,
    hdmi: Option<bool>,
    hdmi_unplugged: u32,
    /// Seconds from the start of a session to its first video, one per session.
    first_video: Vec<f64>,
    /// Times the receiver gave up on one protocol and tried the other.
    protocol_switches: u32,
    protocols: BTreeMap<String, u32>,
    power_now: u32,
    /// Log lines that say "something happened since boot" (not a count of boots).
    power_seen_since_boot: u32,
    max_temp_c: Option<f64>,
    /// Changes the log did not list because of its rate limit.
    not_listed: u64,
}

/// The message of a journal line (`short-iso` puts "time host unit[pid]: " in
/// front of it); a line without that prefix is taken as it is.
fn message(line: &str) -> &str {
    line.split_once("]: ").map_or(line, |(_, rest)| rest).trim()
}

impl Report {
    pub fn add(&mut self, line: &str) {
        self.lines += 1;
        let m = message(line);
        if m.contains(" more changes in the last minute not listed") {
            // "status phase: 37 more changes in the last minute not listed"
            if let Some(n) = m
                .split(": ")
                .nth(1)
                .and_then(|t| t.split(' ').next())
                .and_then(|t| t.parse::<u64>().ok())
            {
                self.not_listed += n;
            }
        } else if let Some(rest) = m.strip_prefix("status phase: ") {
            if let Some((before, after)) = rest.split_once(" -> ") {
                if after == "streaming" && before != "streaming" {
                    self.picture_started += 1;
                } else if before == "streaming" && after != "streaming" {
                    self.picture_lost += 1;
                }
            }
        } else if let Some(rest) = m.strip_prefix("usb_state: ") {
            if let Some((before, after)) = rest.split_once(" -> ") {
                if before == "not attached" && after != "not attached" {
                    self.usb_attached += 1;
                } else if before != "not attached" && before != "unknown" && after == "not attached"
                {
                    self.usb_detached += 1;
                }
            }
        } else if let Some(rest) = m.strip_prefix("hdmi display connected: ") {
            let now = rest.trim() == "true";
            if self.hdmi == Some(true) && !now {
                self.hdmi_unplugged += 1;
            }
            self.hdmi = Some(now);
        } else if let Some(rest) = m.strip_prefix("Goggles protocol: ") {
            // "Goggles 3 (video, first video 6.4s after the session started)"
            if let Some(seconds) = rest
                .split("first video ")
                .nth(1)
                .and_then(|t| t.split('s').next())
                .and_then(|t| t.trim().parse::<f64>().ok())
            {
                self.first_video.push(seconds);
                let label = rest.split(" (").next().unwrap_or(rest).to_owned();
                *self.protocols.entry(label).or_default() += 1;
            }
        } else if m.starts_with("No video with the ") {
            self.protocol_switches += 1;
        } else if let Some(rest) = m.strip_prefix("power/thermal: ") {
            // "now: under-voltage; since boot: none (0x50000)"
            let now = rest
                .strip_prefix("now: ")
                .and_then(|t| t.split(';').next())
                .unwrap_or("none");
            let since = rest
                .split("since boot: ")
                .nth(1)
                .and_then(|t| t.split(" (0x").next())
                .unwrap_or("none");
            if now != "none" {
                self.power_now += 1;
            }
            if since != "none" {
                self.power_seen_since_boot += 1;
            }
        } else if m.starts_with("heartbeat: ") {
            if let Some(temp) = m
                .split("temp=")
                .nth(1)
                .and_then(|t| t.split('C').next())
                .and_then(|t| t.parse::<f64>().ok())
            {
                self.max_temp_c = Some(self.max_temp_c.map_or(temp, |old| old.max(temp)));
            }
        } else if m.starts_with("ungoggled ") && m.contains(" started: kernel ") {
            self.service_starts += 1;
            // The next heartbeat logs the display state as a first value again:
            // that is not an unplug.
            self.hdmi = None;
        }
    }

    pub fn to_json(&self, boots: Option<u32>) -> Value {
        let mut times = self.first_video.clone();
        times.sort_by(f64::total_cmp);
        let median = match times.len() {
            0 => None,
            n if n % 2 == 1 => Some(times[n / 2]),
            n => Some((times[n / 2 - 1] + times[n / 2]) / 2.0),
        };
        json!({
            "lines": self.lines,
            "boots": boots,
            "service_starts": self.service_starts,
            "picture_started": self.picture_started,
            "picture_lost": self.picture_lost,
            "first_video": {
                "count": times.len(),
                "median_s": median,
                "min_s": times.first(),
                "max_s": times.last(),
            },
            "protocols": self.protocols,
            "protocol_switches": self.protocol_switches,
            "usb_attached": self.usb_attached,
            "usb_detached": self.usb_detached,
            "hdmi_unplugged": self.hdmi_unplugged,
            "power_now_events": self.power_now,
            "power_problem_boots_seen": self.power_seen_since_boot,
            "max_temp_c": self.max_temp_c,
            "not_listed": self.not_listed,
        })
    }
}

/// The report for the last 30 days of this service's journal. Blocking (it runs
/// `journalctl`); without a journal it says `"available": false`.
pub fn from_journal() -> Value {
    let child = Command::new("timeout")
        .args([
            "20",
            "journalctl",
            "-u",
            "dji-hdmi",
            "-o",
            "short-iso",
            "--no-pager",
            "-q",
            "--since",
            "30 days ago",
            "-n",
            MAX_LINES,
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        return json!({"available": false});
    };
    let mut report = Report::default();
    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).split(b'\n').map_while(Result::ok) {
            report.add(&String::from_utf8_lossy(&line));
        }
    }
    // `timeout` ends with 124 when it had to stop journalctl: what was read is
    // only part of the log.
    let truncated = child.wait().is_ok_and(|s| s.code() == Some(124));
    if report.lines == 0 {
        return json!({"available": false});
    }
    let boots = Command::new("timeout")
        .args(["10", "journalctl", "--list-boots", "--no-pager", "-q"])
        .output()
        .ok()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter(|l| !l.trim().is_empty())
                .count() as u32
        });
    let mut value = report.to_json(boots);
    value["available"] = json!(true);
    value["truncated"] = json!(truncated);
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diag::{Heartbeat, Watcher};
    use serde_json::Map;
    use std::time::{Duration, Instant};

    const PREFIX: &str = "2026-11-12T18:27:07+01:00 ungoggled ungoggled[1023157]: ";
    fn report(lines: &[&str]) -> Report {
        let mut r = Report::default();
        for l in lines {
            r.add(&format!("{PREFIX}{l}"));
        }
        r
    }

    #[test]
    fn counts_what_the_log_says_happened() {
        let r = report(&[
            "ungoggled 0.3.54 (0.3.54-fafb0a2f8a36) started: kernel 6.18.50+rpt-rpi-v8 goggles=auto",
            "usb_state: not attached -> configured",
            "status phase: waiting_usb -> accessory",
            crate::session::protocol_line("Goggles 3", "video", Some(6.4)).as_str(),
            "status phase: waiting_video -> streaming",
            "status phase: streaming -> waiting_video",
            "status phase: waiting_video -> streaming",
            "usb_state: configured -> not attached",
            "usb_state: not attached -> configured",
            crate::session::protocol_line("Goggles 3", "video", Some(4.0)).as_str(),
            crate::session::protocol_line("Goggles 3", "remembered", None).as_str(),
            crate::session::no_video_line("Goggles 3", 8, "Goggles 2").as_str(),
            "hdmi display connected: true",
            "hdmi display connected: false",
            "hdmi display connected: true",
            "power/thermal: now: none; since boot: none (0x0)",
            "power/thermal: now: under-voltage; since boot: under-voltage (0x50005)",
            "heartbeat: phase=streaming usb=configured protocol=goggles3/video video=28.1Mbps in_fps=60.0 out_fps=59.9 decoder_starts=1 discarded_bytes=0 control_packets=5 hdmi=playing temp=61.5C throttled=0x5 up=300s",
            "heartbeat: phase=streaming usb=configured protocol=goggles3/video video=28.1Mbps in_fps=60.0 out_fps=59.9 decoder_starts=1 discarded_bytes=0 control_packets=5 hdmi=playing temp=58.0C throttled=0x5 up=360s",
            "status phase: 12 more changes in the last minute not listed",
        ]);
        let j = r.to_json(Some(3));
        assert_eq!(j["service_starts"], 1);
        assert_eq!(j["picture_started"], 2);
        assert_eq!(j["picture_lost"], 1);
        assert_eq!(j["usb_attached"], 2);
        assert_eq!(j["usb_detached"], 1);
        assert_eq!(j["hdmi_unplugged"], 1);
        assert_eq!(j["protocol_switches"], 1);
        assert_eq!(j["power_now_events"], 1);
        assert_eq!(j["power_problem_boots_seen"], 1);
        assert_eq!(j["max_temp_c"], 61.5);
        assert_eq!(j["not_listed"], 12);
        assert_eq!(j["boots"], 3);
        assert_eq!(j["first_video"]["count"], 2);
        assert_eq!(j["first_video"]["median_s"], 5.2);
        assert_eq!(j["first_video"]["min_s"], 4.0);
        assert_eq!(j["first_video"]["max_s"], 6.4);
        assert_eq!(j["protocols"]["Goggles 3"], 2);
    }

    #[test]
    fn a_service_start_forgets_the_display_state() {
        // The display was connected when the log stopped (power cut), and is not
        // when the service starts again: no unplug happened.
        let r = report(&[
            "hdmi display connected: true",
            "ungoggled 0.3.54 (0.3.54-abc) started: kernel 6.18.50+rpt-rpi-v8 goggles=auto",
            "hdmi display connected: false",
        ]);
        assert_eq!(r.to_json(None)["hdmi_unplugged"], 0);
        // A real unplug within one run still counts.
        let r = report(&[
            "ungoggled 0.3.54 (0.3.54-abc) started: kernel 6.18.50+rpt-rpi-v8 goggles=auto",
            "hdmi display connected: true",
            "hdmi display connected: false",
        ]);
        assert_eq!(r.to_json(None)["hdmi_unplugged"], 1);
    }

    #[test]
    fn other_lines_and_odd_input_change_nothing() {
        let r = report(&[
            "message: FunctionFS ready for goggles",
            "status hdmi: idle -> fallback",
            "status phase: -> ",
            "usb_state: unknown -> not attached",
            "heartbeat: temp=hot",
            "Goggles protocol: Goggles 2 (probing)",
            "power/thermal: garbage",
            "",
        ]);
        let j = r.to_json(None);
        for key in [
            "picture_started",
            "picture_lost",
            "usb_attached",
            "usb_detached",
        ] {
            assert_eq!(j[key], 0, "{key}");
        }
        assert_eq!(j["first_video"]["count"], 0);
        assert!(j["first_video"]["median_s"].is_null());
        assert!(j["max_temp_c"].is_null());
        assert!(j["boots"].is_null());
    }

    #[test]
    fn the_report_reads_the_lines_the_real_writers_produce() {
        // The writers: the same code the service runs, fed with status snapshots.
        let t0 = Instant::now();
        let mut watcher = Watcher::default();
        let mut heartbeat = Heartbeat::default();
        let mut lines = Vec::new();
        let mut old = Map::new();
        for (i, phase) in ["waiting_usb", "streaming", "waiting_video", "streaming"]
            .into_iter()
            .enumerate()
        {
            let mut event = Map::new();
            event.insert("phase".into(), json!(phase));
            lines.extend(watcher.changes(&old, &event, t0 + Duration::from_secs(i as u64)));
            old.extend(event);
        }
        let snapshot = |usb: &str, hdmi: bool| {
            json!({"usb_state": usb, "hdmi_connected": hdmi, "phase": "waiting_usb",
                   "time_synced": true, "temperature_c": 47.0})
        };
        for (i, (usb, hdmi)) in [
            ("not attached", true),
            ("configured", true),
            ("not attached", true),
            ("configured", false),
        ]
        .into_iter()
        .enumerate()
        {
            lines.extend(heartbeat.observe(
                &snapshot(usb, hdmi),
                Some(0x50005),
                t0 + Duration::from_secs(10 + i as u64),
            ));
        }
        let mut r = Report::default();
        for l in &lines {
            r.add(&format!("{PREFIX}{l}"));
        }
        let j = r.to_json(None);
        assert_eq!(j["picture_started"], 2, "{lines:#?}");
        assert_eq!(j["picture_lost"], 1, "{lines:#?}");
        assert_eq!(j["usb_attached"], 2, "{lines:#?}");
        assert_eq!(j["usb_detached"], 1, "{lines:#?}");
        assert_eq!(j["hdmi_unplugged"], 1, "{lines:#?}");
        assert_eq!(j["power_now_events"], 1, "{lines:#?}");
        // The heartbeat summary is a line of its own; it carries the temperature.
        let summary = Heartbeat::summary(&snapshot("configured", true), Some(0x5));
        let mut r = Report::default();
        r.add(&format!("{PREFIX}{summary}"));
        assert_eq!(r.to_json(None)["max_temp_c"], 47.0, "{summary}");
    }

    #[test]
    fn the_rate_limit_note_is_read_as_a_count() {
        // Over the budget: the writer says how many changes it left out.
        let t0 = Instant::now();
        let mut watcher = Watcher::default();
        let mut old = Map::new();
        let mut lines = Vec::new();
        for i in 0..40 {
            let mut event = Map::new();
            event.insert(
                "phase".into(),
                json!(if i % 2 == 0 {
                    "streaming"
                } else {
                    "waiting_video"
                }),
            );
            lines.extend(watcher.changes(&old, &event, t0 + Duration::from_millis(i * 100)));
            old.extend(event);
        }
        let mut event = Map::new();
        event.insert("phase".into(), json!("streaming"));
        lines.extend(watcher.changes(&old, &event, t0 + Duration::from_secs(70)));
        let mut r = Report::default();
        for l in &lines {
            r.add(&format!("{PREFIX}{l}"));
        }
        let listed = lines
            .iter()
            .filter(|l| l.starts_with("status phase: ") && l.contains(" -> "))
            .count();
        assert!(r.not_listed > 0, "{lines:#?}");
        assert_eq!(
            listed as u64 + r.not_listed,
            41,
            "listed + not listed = all changes"
        );
    }
}
