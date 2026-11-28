import { useEffect, useRef, useState } from "react";
import { api } from "../api";
import {
  STEPS,
  advance,
  answer,
  start,
  stepStates,
  type Run,
} from "../goggles-test";
import type { DiagnosisSummary, Status } from "../types";
import { IconClose, IconDownload, IconReconnect } from "./icons";

const MARKS = { done: "✓", failed: "✕", active: "…", pending: "○" } as const;

/** One-line facts from the counted log, for people who want to know more. */
function reportLines(s: DiagnosisSummary | null): string[] {
  if (!s) return [];
  if (!s.available) return ["No log history is available on this Pi (yet)."];
  const lines = [
    `The picture started ${s.picture_started} time${s.picture_started === 1 ? "" : "s"} and was lost ${s.picture_lost} time${s.picture_lost === 1 ? "" : "s"}.`,
  ];
  const f = s.first_video;
  if (f.count > 0 && f.median_s != null)
    lines.push(
      `Time to the first picture: usually ${f.median_s.toFixed(0)} s (${(f.min_s ?? 0).toFixed(0)} to ${(f.max_s ?? 0).toFixed(0)} s, ${f.count} start${f.count === 1 ? "" : "s"}).`,
    );
  if (s.usb_attached > 0 || s.usb_detached > 0)
    lines.push(
      `USB plugged in ${s.usb_attached} time${s.usb_attached === 1 ? "" : "s"}, unplugged ${s.usb_detached}.`,
    );
  if (s.hdmi_unplugged > 0)
    lines.push(
      `The screen was unplugged ${s.hdmi_unplugged} time${s.hdmi_unplugged === 1 ? "" : "s"}.`,
    );
  if (s.power_now_events > 0 || s.power_problem_boots_seen > 0)
    lines.push(
      "The Pi reported a weak power supply or heat. Use a supply with 5 V and at least 3 A.",
    );
  if (s.max_temp_c != null)
    lines.push(
      `Hottest while streaming or idle: ${s.max_temp_c.toFixed(0)} °C.`,
    );
  return lines;
}

/**
 * Walks through plugging in, the goggles' answer, the drone's picture, the
 * screen and a short steady hold, ticking each off as the Pi sees it happen,
 * and ends with one verdict and what to check. It only reads the status; it
 * never restarts the receiver.
 */
export function GogglesTest({
  open,
  status,
  connected,
  onClose,
}: {
  open: boolean;
  status: Status | null;
  /** The status is current (the receiver answered the last poll). */
  connected: boolean;
  onClose: () => void;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const [run, setRun] = useState<Run | null>(null);
  const [summary, setSummary] = useState<DiagnosisSummary | null>(null);
  const [now, setNow] = useState(Date.now());
  const latest = useRef({ status, connected });
  useEffect(() => {
    latest.current = { status, connected };
  }, [status, connected]);
  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    if (open && !dialog.open) dialog.showModal();
    if (!open && dialog.open) dialog.close();
  }, [open]);
  // A new test every time the sheet opens; what happened before comes from
  // the log.
  useEffect(() => {
    if (!open) {
      setRun(null);
      setSummary(null);
      return;
    }
    const s = latest.current.status;
    setRun(s ? start(s, Date.now()) : null);
    let cancelled = false;
    api<DiagnosisSummary>("diagnosis/summary")
      .then((d) => {
        if (!cancelled) setSummary(d);
      })
      .catch(() => {
        /* The test works without the history. */
      });
    return () => {
      cancelled = true;
    };
  }, [open]);
  const finished = !!run?.verdict;
  useEffect(() => {
    if (!open || finished) return;
    const id = setInterval(() => {
      const { status: s, connected: ok } = latest.current;
      const t = Date.now();
      setNow(t);
      if (!s || !ok) return;
      setRun((r) => (r ? advance(r, s, t) : start(s, t)));
    }, 500);
    return () => clearInterval(id);
  }, [open, finished]);

  const states = run ? stepStates(run) : [];
  const waitingForAnswer =
    !!run &&
    !run.verdict &&
    run.step === 3 &&
    run.seen === null &&
    status?.hdmi === "playing" &&
    status.hdmi_connected === true;
  return (
    <dialog
      ref={ref}
      className="confirm goggles-test"
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
    >
      <h3>Test my goggles</h3>
      {!run && (
        <p role="status">
          {connected
            ? "Starting…"
            : "Cannot reach the receiver. Check the connection to the Pi."}
        </p>
      )}
      {run && (
        <ol className="test-steps">
          {STEPS.map((step, i) => (
            <li key={step.id} className={`test-step ${states[i]}`}>
              <span className="mark" aria-hidden="true">
                {MARKS[states[i]]}
              </span>
              <span>
                {step.label}
                {states[i] === "active" && step.id !== "screen" && (
                  <small>
                    {" "}
                    · {Math.max(0, Math.round((now - run.stepStart) / 1000))} s
                  </small>
                )}
              </span>
            </li>
          ))}
        </ol>
      )}
      {run?.skipped && !run.verdict && (
        <p className="help">The goggles were already sending a picture.</p>
      )}
      {run && !connected && !run.verdict && (
        <p role="alert" className="error">
          Lost the connection to the Pi. The test waits.
        </p>
      )}
      {waitingForAnswer && (
        <div className="test-question">
          <p>
            <strong>Do you see the goggles&apos; picture on the screen?</strong>
          </p>
          <div className="actions">
            <button onClick={() => setRun((r) => (r ? answer(r, false) : r))}>
              No
            </button>
            <button
              className="primary"
              onClick={() => setRun((r) => (r ? answer(r, true) : r))}
            >
              Yes
            </button>
          </div>
        </div>
      )}
      {run?.verdict && (
        <div role="status" className={`test-verdict ${run.verdict.level}`}>
          <strong>{run.verdict.title}</strong>
          {run.verdict.facts.length > 0 && (
            <ul>
              {run.verdict.facts.map((f) => (
                <li key={f}>{f}</li>
              ))}
            </ul>
          )}
          {run.verdict.detail && <p>{run.verdict.detail}</p>}
          <p>
            <a href="/wiki.html#goggles-test" target="_blank" rel="noreferrer">
              More help
            </a>
            {run.verdict.level !== "ok" && (
              <>
                {" · "}
                <a href="/api/support-bundle">
                  <IconDownload /> Download diagnostics
                </a>
              </>
            )}
          </p>
        </div>
      )}
      {reportLines(summary).length > 0 && (
        <details className="test-report">
          <summary>In the last 30 days</summary>
          <ul>
            {reportLines(summary).map((l) => (
              <li key={l}>{l}</li>
            ))}
          </ul>
        </details>
      )}
      <div className="actions">
        {run?.verdict && (
          <button
            onClick={() => {
              const s = latest.current.status;
              setRun(s ? start(s, Date.now()) : null);
            }}
          >
            <IconReconnect /> Test again
          </button>
        )}
        <button className="primary" onClick={onClose}>
          <IconClose /> Close
        </button>
      </div>
    </dialog>
  );
}
