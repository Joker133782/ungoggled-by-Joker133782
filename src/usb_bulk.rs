//! The USB side of the goggles session once a transport (FunctionFS,
//! `functionfs.rs`) has opened the two bulk endpoints: it drives the
//! accessory handshake and the time sync (`session.rs`), reads the goggles'
//! framed stream from the OUT endpoint into the video socket, answers the
//! goggles' identity requests, and watches that a write to the host never
//! blocks for good (a host that stopped reading the IN endpoint needs the
//! receiver to start over).
use crate::sync::LockExt;
use crate::{WorkerArgs, protocol, session, video};
use anyhow::{Context, Result};
use serde_json::json;
use std::{
    fs::File,
    io::{Read, Write},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// Status events go to the supervisor as one JSON line each on stdout.
fn event(value: serde_json::Value) {
    println!("{value}");
}

pub(crate) fn start_bulk(mut input: File, output: File, args: WorkerArgs, aoa: Vec<String>) {
    spawn_write_watchdog();
    let output = Arc::new(Mutex::new(output));
    let tx = output.clone();
    let shared = Arc::new(session::Shared::default());
    let driver_state = shared.clone();
    let status_state = shared.clone();
    let config = session::Config {
        mode: args.goggles.clone(),
        g3_port: args.control_port,
        sync_time: args.sync_time,
        clock_marker: std::path::PathBuf::from(crate::clock::SYNCED_MARKER),
        memory: Some(args.goggles_memory.clone()),
        aoa,
    };
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(300));
        let mut send = |packet: &[u8]| write_bulk_watched(&mut *tx.lock_ok(), packet);
        let result = session::drive(
            &config,
            &driver_state,
            &session::Timing::default(),
            &mut send,
            &event,
        );
        if let Err(e) = result {
            eprintln!("USB TX: {e}");
            std::process::exit(1);
        }
    });
    thread::spawn(move || {
        let mut last = 0;
        loop {
            thread::sleep(Duration::from_secs(1));
            let now = status_state.video.load(Ordering::Relaxed);
            event(
                json!({"video_bytes":now,"bitrate_mbps":(now-last) as f64 * 8.0 / 1_000_000.0,"phase":if now > last {"streaming"} else {"waiting_video"}}),
            );
            last = now;
        }
    });
    thread::spawn(move || {
        let result = (|| -> Result<()> {
            let mut framer = protocol::Framer::default();
            let mut buffer = [0u8; 16384];
            let mut capture = args.capture.as_ref().map(File::create).transpose()?;
            let mut captured = 0u64;
            let video = video::Output::connect(&args.video_socket);
            let mut controls = 0u64;
            let mut control_log = crate::diag::ControlLog::default();
            let mut clock_ack = false;
            let mut clock_rejected = false;
            let mut last_log = Instant::now();
            loop {
                let n = match input.read(&mut buffer) {
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                        continue;
                    }
                    result => result.context("Read USB bulk OUT")?,
                };
                if n == 0 {
                    continue;
                }
                for (port, payload) in framer.feed(&buffer[..n]) {
                    if port == protocol::VIDEO {
                        shared
                            .video
                            .fetch_add(payload.len() as u64, Ordering::Relaxed);
                        if captured < args.capture_limit
                            && let Some(file) = capture.as_mut()
                        {
                            let n = payload.len().min((args.capture_limit - captured) as usize);
                            file.write_all(&payload[..n])?;
                            captured += n as u64;
                        }
                        video.send(payload);
                    } else if port == protocol::CONTROL || port == args.control_port {
                        controls += 1;
                        if protocol::valid(&payload) {
                            if protocol::is_time_sync(&payload) {
                                let body = &payload[11..payload.len() - 2];
                                if body == [0] {
                                    if !clock_ack {
                                        eprintln!("air unit clock set");
                                        clock_ack = true;
                                    }
                                } else if !clock_rejected {
                                    // Sent every few seconds: once is enough.
                                    clock_rejected = true;
                                    eprintln!("air unit clock rejected payload={body:02x?}");
                                }
                            } else if let Some(line) = control_log.first_of_kind(port, &payload) {
                                eprintln!("{line}");
                            }
                            if let Some(reply) = protocol::identity_reply(&payload) {
                                // Goggles 2 expect replies on 0x7530; Goggles 3 on
                                // the configured mobile control port.
                                let port = shared.reply_port(args.control_port);
                                // Never wait for the writer here: while the session
                                // thread is stuck in a write the host does not
                                // take, waiting would stop reading the video too.
                                match output.try_lock() {
                                    Ok(mut out) => write_bulk_watched(
                                        &mut *out,
                                        &protocol::wrap(port, &reply),
                                    )?,
                                    Err(_) => eprintln!(
                                        "DUML reply dropped: a USB write is still in progress"
                                    ),
                                }
                            }
                        }
                    }
                }
                if last_log.elapsed() >= Duration::from_secs(2) {
                    event(json!({"control_packets":controls,"discarded_bytes":framer.discarded}));
                    last_log = Instant::now();
                }
            }
        })();
        if let Err(e) = result {
            eprintln!("Bulk receiver: {e:#}");
            std::process::exit(1);
        }
    });
}

/// When the write in progress began, in `monotonic_ms` (0: none).
static WRITE_STARTED: AtomicU64 = AtomicU64::new(0);
/// A write to the host that takes longer than this means the host stopped
/// reading the IN endpoint; the worker ends and is started again.
const WRITE_STALLED_AFTER_MS: u64 = 10_000;
fn monotonic_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}
/// `write_bulk`, noted for the watchdog (`write_stalled`).
fn write_bulk_watched(writer: &mut impl Write, data: &[u8]) -> std::io::Result<()> {
    WRITE_STARTED.store(monotonic_ms(), Ordering::Relaxed);
    let result = write_bulk(writer, data);
    WRITE_STARTED.store(0, Ordering::Relaxed);
    result
}
fn write_stalled(started: u64, now: u64) -> bool {
    started != 0 && now.saturating_sub(started) > WRITE_STALLED_AFTER_MS
}
/// Ends the worker if a USB write has been blocked for too long: nothing else
/// would notice (the worker looks healthy and "waiting for video"), and only
/// a restart makes the host start over.
fn spawn_write_watchdog() {
    thread::spawn(|| {
        loop {
            thread::sleep(Duration::from_secs(1));
            if write_stalled(WRITE_STARTED.load(Ordering::Relaxed), monotonic_ms()) {
                eprintln!("USB write blocked for more than 10 s; restarting the receiver");
                std::process::exit(1);
            }
        }
    });
}

// FunctionFS can transiently return EAGAIN even on a blocking endpoint. Do not
// tear down a working accessory session on the first temporary backpressure.
fn write_bulk(writer: &mut impl Write, mut data: &[u8]) -> std::io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(2);
    while !data.is_empty() {
        match writer.write(data) {
            Ok(0) => return Err(std::io::ErrorKind::WriteZero.into()),
            Ok(n) => data = &data[n..],
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(2));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn transient_usb_backpressure_preserves_all_bytes() {
        struct Endpoint {
            calls: usize,
            sent: Vec<u8>,
        }
        impl std::io::Write for Endpoint {
            fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
                self.calls += 1;
                match self.calls {
                    1 => Err(std::io::ErrorKind::Interrupted.into()),
                    3 => Err(std::io::ErrorKind::WouldBlock.into()),
                    _ => {
                        self.sent.push(data[0]);
                        Ok(1)
                    }
                }
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut endpoint = Endpoint {
            calls: 0,
            sent: vec![],
        };
        super::write_bulk(&mut endpoint, b"registration").unwrap();
        assert_eq!(endpoint.sent, b"registration");
    }
    #[test]
    fn a_blocked_usb_write_is_noticed_after_ten_seconds() {
        assert!(!super::write_stalled(0, 1_000_000), "no write in progress");
        assert!(!super::write_stalled(5_000, 14_000));
        assert!(!super::write_stalled(5_000, 15_000));
        assert!(super::write_stalled(5_000, 15_001));
    }
}
