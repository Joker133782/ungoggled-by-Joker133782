//! A small Chrome DevTools Protocol client over `--remote-debugging-pipe`:
//! Chromium reads commands from its fd 3 and writes answers and events to its
//! fd 4, each message one JSON text ended by a NUL byte. No websocket, no
//! port that anything else on the Pi could connect to.
use crate::sync::LockExt;
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Write},
    os::fd::{FromRawFd, RawFd},
    os::unix::process::CommandExt,
    process::{Child, Command},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

/// What the reader thread does with an event (a message without an `id`).
pub type EventHandler = Box<dyn FnMut(&Cdp, &Value) + Send>;

/// The command side of the connection; cheap to share between threads.
pub struct Cdp {
    writer: Mutex<File>,
    next_id: AtomicU64,
    pending: Mutex<HashMap<u64, mpsc::Sender<Value>>>,
    closed: AtomicBool,
}

/// One command as Chromium reads it, NUL included.
pub fn request(id: u64, method: &str, params: Value, session: Option<&str>) -> Vec<u8> {
    let mut message = json!({"id": id, "method": method, "params": params});
    if let Some(session) = session {
        message["sessionId"] = json!(session);
    }
    let mut bytes = message.to_string().into_bytes();
    bytes.push(0);
    bytes
}

/// Takes every complete (NUL-ended) message off the front of `buffer`.
pub fn split_messages(buffer: &mut Vec<u8>) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    while let Some(end) = buffer.iter().position(|&b| b == 0) {
        let rest = buffer.split_off(end + 1);
        let mut message = std::mem::replace(buffer, rest);
        message.pop();
        out.push(message);
    }
    out
}

/// The result of an answer, or its error as an `Err`.
pub fn result_of(answer: &Value) -> Result<Value> {
    if let Some(error) = answer.get("error") {
        bail!(
            "{}",
            error["message"]
                .as_str()
                .map_or_else(|| error.to_string(), str::to_owned)
        );
    }
    Ok(answer.get("result").cloned().unwrap_or(Value::Null))
}

fn pipe() -> Result<(RawFd, RawFd)> {
    let mut fds = [0 as RawFd; 2];
    // SAFETY: `fds` has room for the two descriptors pipe2 writes.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return Err(std::io::Error::last_os_error()).context("pipe2");
    }
    Ok((fds[0], fds[1]))
}

impl Cdp {
    /// Starts `command` (Chromium with `--remote-debugging-pipe`) with the two
    /// pipes on its fds 3 and 4, and a reader thread that hands answers to
    /// their callers and events to `on_event`.
    pub fn spawn(mut command: Command, on_event: EventHandler) -> Result<(Arc<Self>, Child)> {
        let (to_child_read, to_child_write) = pipe()?;
        let (from_child_read, from_child_write) = pipe()?;
        // SAFETY: between fork and exec only async-signal-safe calls (fcntl,
        // dup2, close) on descriptors this process owns.
        unsafe {
            command.pre_exec(move || {
                // Out of the way first: a descriptor may already be 3 or 4.
                let read = libc::fcntl(to_child_read, libc::F_DUPFD_CLOEXEC, 10);
                let write = libc::fcntl(from_child_write, libc::F_DUPFD_CLOEXEC, 10);
                if read < 0 || write < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                // dup2 clears close-on-exec on the copy, which is what Chromium inherits.
                if libc::dup2(read, 3) < 0 || libc::dup2(write, 4) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let spawned = command.spawn();
        // SAFETY: the child has its copies; these ends are ours to close.
        unsafe {
            libc::close(to_child_read);
            libc::close(from_child_write);
        }
        let child = match spawned {
            Ok(child) => child,
            Err(e) => {
                // SAFETY: as above, nothing else holds these.
                unsafe {
                    libc::close(to_child_write);
                    libc::close(from_child_read);
                }
                return Err(e).context("start the browser");
            }
        };
        // SAFETY: freshly created, owned only here from now on.
        let (writer, reader) = unsafe {
            (
                File::from_raw_fd(to_child_write),
                File::from_raw_fd(from_child_read),
            )
        };
        let cdp = Arc::new(Self {
            writer: Mutex::new(writer),
            next_id: AtomicU64::new(1),
            pending: Mutex::new(HashMap::new()),
            closed: AtomicBool::new(false),
        });
        let shared = cdp.clone();
        thread::Builder::new()
            .name("panel-cdp".into())
            .spawn(move || shared.read_loop(reader, on_event))
            .context("start the browser reader")?;
        Ok((cdp, child))
    }

    fn read_loop(&self, mut reader: File, mut on_event: EventHandler) {
        let mut buffer = Vec::new();
        let mut chunk = vec![0u8; 256 * 1024];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => buffer.extend_from_slice(&chunk[..n]),
            }
            for message in split_messages(&mut buffer) {
                let Ok(value) = serde_json::from_slice::<Value>(&message) else {
                    continue;
                };
                match value.get("id").and_then(Value::as_u64) {
                    Some(id) => {
                        if let Some(waiter) = self.pending.lock_ok().remove(&id) {
                            let _ = waiter.send(value);
                        }
                    }
                    None => on_event(self, &value),
                }
            }
            // A runaway message (nothing CDP sends here is this big) must not
            // grow without end.
            if buffer.len() > 64 * 1024 * 1024 {
                buffer.clear();
            }
        }
        self.closed.store(true, Ordering::Relaxed);
        // Every caller still waiting learns that no answer will come.
        self.pending.lock_ok().clear();
    }

    /// The browser closed its end (it exited or crashed).
    pub fn closed(&self) -> bool {
        self.closed.load(Ordering::Relaxed)
    }

    /// Sends a command without waiting for its answer.
    pub fn send(&self, method: &str, params: Value, session: Option<&str>) -> Result<u64> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.write(&request(id, method, params, session))?;
        Ok(id)
    }

    fn write(&self, bytes: &[u8]) -> Result<()> {
        if self.closed() {
            bail!("the browser is gone");
        }
        self.writer
            .lock_ok()
            .write_all(bytes)
            .context("write to the browser")
    }

    /// Sends a command and waits up to `timeout` for its result.
    pub fn call(
        &self,
        method: &str,
        params: Value,
        session: Option<&str>,
        timeout: Duration,
    ) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        self.pending.lock_ok().insert(id, tx);
        if let Err(e) = self.write(&request(id, method, params, session)) {
            self.pending.lock_ok().remove(&id);
            return Err(e);
        }
        match rx.recv_timeout(timeout) {
            Ok(answer) => result_of(&answer).with_context(|| method.to_owned()),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.pending.lock_ok().remove(&id);
                Err(anyhow!("{method}: no answer within {timeout:?}"))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                Err(anyhow!("{method}: the browser is gone"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_json_ended_by_a_nul() {
        let bytes = request(
            7,
            "Page.navigate",
            json!({"url": "about:blank"}),
            Some("S1"),
        );
        assert_eq!(bytes.last(), Some(&0));
        let value: Value = serde_json::from_slice(&bytes[..bytes.len() - 1]).unwrap();
        assert_eq!(value["id"], 7);
        assert_eq!(value["method"], "Page.navigate");
        assert_eq!(value["params"]["url"], "about:blank");
        assert_eq!(value["sessionId"], "S1");
        let browser_level = request(8, "Browser.getVersion", json!({}), None);
        let value: Value =
            serde_json::from_slice(&browser_level[..browser_level.len() - 1]).unwrap();
        assert!(value.get("sessionId").is_none());
    }

    #[test]
    fn messages_are_split_at_nul_and_a_partial_one_waits() {
        let mut buffer = b"{\"id\":1}\0{\"method\":\"x\"}\0{\"id\":".to_vec();
        let messages = split_messages(&mut buffer);
        assert_eq!(
            messages,
            vec![b"{\"id\":1}".to_vec(), b"{\"method\":\"x\"}".to_vec()]
        );
        assert_eq!(buffer, b"{\"id\":".to_vec());
        buffer.extend_from_slice(b"2}\0");
        assert_eq!(split_messages(&mut buffer), vec![b"{\"id\":2}".to_vec()]);
        assert!(buffer.is_empty());
        assert!(split_messages(&mut buffer).is_empty());
    }

    #[test]
    fn an_error_answer_becomes_an_err() {
        assert_eq!(
            result_of(&json!({"id": 1, "result": {"a": 1}})).unwrap(),
            json!({"a": 1})
        );
        let err = result_of(&json!({"id": 1, "error": {"code": -32000, "message": "No target"}}))
            .unwrap_err();
        assert_eq!(err.to_string(), "No target");
        assert_eq!(result_of(&json!({"id": 1})).unwrap(), Value::Null);
    }

    #[test]
    fn talks_to_a_child_over_fds_3_and_4() {
        // A stand-in for Chromium: answers every command on fd 4 with what it
        // read on fd 3 (one message, then it exits).
        // A stand-in for Chromium: reads one command on fd 3, then sends an
        // event and the answer to command 1 on fd 4.
        let mut command = Command::new("bash");
        command.args([
            "-c",
            r#"IFS= read -r -d '' msg <&3; [[ $msg == *'"id":1'* ]] || exit 3; printf '{"method":"Hello.event"}\0{"id":1,"result":{"echo":true}}\0' >&4"#,
        ]);
        let events = Arc::new(Mutex::new(Vec::new()));
        let seen = events.clone();
        let Ok((cdp, mut child)) = Cdp::spawn(
            command,
            Box::new(move |_, event| seen.lock_ok().push(event["method"].clone())),
        ) else {
            return; // no bash on this machine
        };
        let answer = cdp.call("Any.thing", json!({}), None, Duration::from_secs(5));
        assert!(child.wait().unwrap().success());
        assert_eq!(answer.unwrap(), json!({"echo": true}));
        assert_eq!(*events.lock_ok(), vec![json!("Hello.event")]);
        // Once the child is gone, nothing waits forever.
        std::thread::sleep(Duration::from_millis(100));
        assert!(cdp.closed());
        assert!(
            cdp.call("Any.thing", json!({}), None, Duration::from_secs(1))
                .is_err()
        );
    }
}
