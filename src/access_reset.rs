//! Forgotten passwords, reset from a GPIO button that is held for ten seconds
//! (`ButtonAction::ResetAccess`): the same as the `reset-password` file on the
//! boot partition (`scripts/prepare-pi.sh`), without taking the card out. The
//! control password is removed (the next visit sets a new one, as on first
//! start), and the SSH/root password and the Pi's own Wi-Fi go back to the
//! published `ungoggled`.
//!
//! The three parts are passed in, so the order, the way a failure is reported
//! and the throwaway-instance rule are tested without touching a system.
use anyhow::Result;

pub struct Parts<'a> {
    /// Removes the control password and signs every session out.
    pub control_password: &'a dyn Fn() -> Result<()>,
    /// Puts the password of `root` (SSH, the console terminal) back.
    pub root_password: &'a dyn Fn() -> Result<()>,
    /// Puts the access point's name and password back; restarts it.
    pub wifi: &'a dyn Fn() -> Result<()>,
    /// This server is a throwaway instance inside a system whose passwords and
    /// Wi-Fi must stay as they are (`system_password::KEEP_ENV`): only the
    /// control password goes.
    pub throwaway: bool,
}

/// Runs every part, whatever the others did: someone who forgot the password
/// is better served by two of three than by none. The Wi-Fi comes last, it
/// takes seconds and drops the connection of anybody who is looking at the
/// console. The text is what goes to the log; an `Err` is a reset that did not
/// complete (a refused tone on the beeper).
pub fn run(parts: &Parts) -> Result<String, String> {
    let mut done = Vec::new();
    let mut failed = Vec::new();
    let mut step = |name: &str, result: Result<()>| match result {
        Ok(()) => done.push(name.to_owned()),
        Err(e) => failed.push(format!("{name}: {e:#}")),
    };
    // The root password first: a first password that somebody sets right after
    // the control password is gone must not have its root sync overwritten.
    if !parts.throwaway {
        step("SSH/root password reset", (parts.root_password)());
    }
    step("control password removed", (parts.control_password)());
    if !parts.throwaway {
        step("Wi-Fi name and password reset", (parts.wifi)());
    }
    if !failed.is_empty() {
        return Err(format!(
            "the access reset is incomplete ({}); failed: {}",
            if done.is_empty() {
                "nothing was done".to_owned()
            } else {
                done.join(", ")
            },
            failed.join("; ")
        ));
    }
    Ok(format!(
        "access reset: {}{}",
        done.join(", "),
        if parts.throwaway {
            " (throwaway instance: the system's passwords and Wi-Fi were left alone)"
        } else {
            ""
        }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn ok() -> Result<()> {
        Ok(())
    }
    fn fail(why: &str) -> Result<()> {
        Err(anyhow::anyhow!(why.to_owned()))
    }

    #[test]
    fn the_root_password_goes_first_and_the_wifi_last() {
        let calls = RefCell::new(Vec::new());
        let control = || {
            calls.borrow_mut().push("control");
            ok()
        };
        let root = || {
            calls.borrow_mut().push("root");
            ok()
        };
        let wifi = || {
            calls.borrow_mut().push("wifi");
            ok()
        };
        let text = run(&Parts {
            control_password: &control,
            root_password: &root,
            wifi: &wifi,
            throwaway: false,
        })
        .unwrap();
        assert_eq!(*calls.borrow(), ["root", "control", "wifi"]);
        assert!(text.contains("control password removed"), "{text}");
        assert!(text.contains("Wi-Fi name and password reset"), "{text}");
    }

    #[test]
    fn a_failing_part_does_not_stop_the_others_and_is_reported() {
        let calls = RefCell::new(Vec::new());
        let control = || {
            calls.borrow_mut().push("control");
            fail("disk is read-only")
        };
        let root = || {
            calls.borrow_mut().push("root");
            ok()
        };
        let wifi = || {
            calls.borrow_mut().push("wifi");
            fail("No managed access point configured")
        };
        let why = run(&Parts {
            control_password: &control,
            root_password: &root,
            wifi: &wifi,
            throwaway: false,
        })
        .unwrap_err();
        assert_eq!(*calls.borrow(), ["root", "control", "wifi"]);
        assert!(why.contains("incomplete"), "{why}");
        assert!(why.contains("SSH/root password reset"), "done: {why}");
        assert!(why.contains("control password removed: disk is read-only"));
        assert!(why.contains("No managed access point configured"));
    }

    #[test]
    fn nothing_done_says_so() {
        let no = || fail("no");
        let why = run(&Parts {
            control_password: &no,
            root_password: &no,
            wifi: &no,
            throwaway: false,
        })
        .unwrap_err();
        assert!(why.contains("nothing was done"), "{why}");
    }

    #[test]
    fn a_throwaway_instance_leaves_the_system_alone() {
        let calls = RefCell::new(Vec::new());
        let control = || {
            calls.borrow_mut().push("control");
            ok()
        };
        let must_not_run = || {
            calls.borrow_mut().push("system");
            fail("must not run")
        };
        let text = run(&Parts {
            control_password: &control,
            root_password: &must_not_run,
            wifi: &must_not_run,
            throwaway: true,
        })
        .unwrap();
        assert_eq!(*calls.borrow(), ["control"]);
        assert!(text.contains("throwaway"), "{text}");
    }
}
