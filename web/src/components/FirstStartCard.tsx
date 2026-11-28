import { useEffect, useState } from "react";
import { api } from "../api";

const KEY = "ungoggled-wifi-card-dismissed";
function dismissed(): boolean {
  try {
    return localStorage.getItem(KEY) === "1";
  } catch {
    return false;
  }
}

/**
 * A one-time reminder on the Live tab while the Pi's own Wi-Fi still has the
 * published factory password: anyone who has read the README can join it.
 * Dismissed for good with "Not now" (this browser only), gone by itself once
 * the password is changed.
 */
export function FirstStartCard() {
  const [show, setShow] = useState(false);
  useEffect(() => {
    if (dismissed()) return;
    let cancelled = false;
    api<{ available?: boolean; default_password?: boolean }>("wifi")
      .then((w) => {
        if (!cancelled) setShow(!!w.available && w.default_password === true);
      })
      .catch(() => {
        /* A reminder only: nothing to show without an answer. */
      });
    return () => {
      cancelled = true;
    };
  }, []);
  if (!show) return null;
  return (
    <div role="note" className="notice-card">
      <p>
        <strong>The Pi&apos;s Wi-Fi still has the standard password.</strong>{" "}
        Everyone who has read the README can join it. Change it before you take
        the Pi to a busy field.
      </p>
      <div className="actions">
        <a className="button" href="#settings/wifi-panel">
          Change it
        </a>
        <button
          type="button"
          onClick={() => {
            try {
              localStorage.setItem(KEY, "1");
            } catch {
              /* Optional. */
            }
            setShow(false);
          }}
        >
          Not now
        </button>
      </div>
    </div>
  );
}
