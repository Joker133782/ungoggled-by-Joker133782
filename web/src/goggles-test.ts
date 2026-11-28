// The guided goggles test: what the Pi sees, step by step, and what to tell the
// pilot when a step does not happen. Pure functions over `/api/status`, so the
// rules can be tested without a screen. Each verdict says what the signal
// proves and then "check", not "is".
import type { Status } from "./types";

export type Observation = Pick<
  Status,
  | "phase"
  | "usb_state"
  | "hdmi"
  | "hdmi_connected"
  | "bitrate_mbps"
  | "decoder_starts"
  | "display_error"
  | "goggles_protocol"
  | "goggles_mode"
  | "power"
  | "input_width"
  | "input_height"
  | "input_fps"
>;

export type StepId = "plug" | "answer" | "drone" | "screen" | "hold";
export const STEPS: { id: StepId; label: string; timeoutMs: number }[] = [
  {
    id: "plug",
    label: "Plug the goggles into the Pi and switch them on",
    timeoutMs: 60_000,
  },
  { id: "answer", label: "The goggles answer the Pi", timeoutMs: 25_000 },
  {
    id: "drone",
    label: "Switch on the drone: its picture arrives",
    timeoutMs: 60_000,
  },
  { id: "screen", label: "The picture shows on the screen", timeoutMs: 20_000 },
  { id: "hold", label: "The picture stays steady", timeoutMs: 20_000 },
];
const SCREEN = 3;
const HOLD = 4;

export type VerdictId =
  | "ok"
  | "no_usb"
  | "no_handshake"
  | "no_video"
  | "goggles2_no_video"
  | "no_screen"
  | "tv_input"
  | "unstable"
  | "usb_drops"
  | "power";
export type Verdict = {
  id: VerdictId;
  level: "ok" | "warn" | "bad";
  title: string;
  detail: string;
  /** Facts of a good run, one line each. */
  facts: string[];
  /** The step that did not happen (an index into STEPS), if one did not. */
  failedStep: number | null;
};

export type Run = {
  step: number;
  stepStart: number;
  started: number;
  doneAt: (number | null)[];
  /** The goggles were already streaming when the test began. */
  skipped: boolean;
  usb: string | null;
  usbChanges: number;
  powerSeen: boolean;
  /** Counters at the start of the last step ("hold"). */
  hold: { decoderStarts: number; usbChanges: number } | null;
  phaseLeft: boolean;
  /** The pilot's answer to "Do you see the picture?". */
  seen: boolean | null;
  verdict: Verdict | null;
};

const ANSWERING = [
  "aoa_negotiation",
  "accessory",
  "waiting_video",
  "streaming",
];
const attached = (o: Observation) =>
  !!o.usb_state && o.usb_state !== "not attached";
const receiving = (o: Observation) =>
  o.phase === "streaming" && (o.bitrate_mbps ?? 0) > 0;
const onScreen = (o: Observation) =>
  o.hdmi === "playing" && o.hdmi_connected === true && !o.display_error;
// Only a weak supply: heat flags ("throttled", "soft temperature limit") have
// other causes and must not be reported as a power problem.
const underVoltage = (o: Observation) =>
  !!o.power?.now.includes("under-voltage");

export function start(o: Observation, now: number): Run {
  const skipped = receiving(o);
  return {
    step: skipped ? SCREEN : 0,
    stepStart: now,
    started: now,
    doneAt: STEPS.map((_, i) => (skipped && i < SCREEN ? now : null)),
    skipped,
    usb: o.usb_state ?? null,
    usbChanges: 0,
    powerSeen: underVoltage(o),
    hold: null,
    phaseLeft: false,
    seen: null,
    verdict: null,
  };
}

/** The pilot's answer to "Do you see the picture?". */
export function answer(run: Run, seen: boolean): Run {
  return { ...run, seen };
}

const POWER_NOTE =
  " The Pi also reported a weak power supply during the test, which alone can cause this.";

function failure(
  run: Run,
  id: VerdictId,
  level: "warn" | "bad",
  title: string,
  detail: string,
): Run {
  return {
    ...run,
    verdict: {
      id,
      level,
      title,
      detail: detail + (run.powerSeen ? POWER_NOTE : ""),
      facts: [],
      failedStep: run.step,
    },
  };
}

function good(run: Run, o: Observation): Run {
  const answered = run.doneAt[1];
  const arrived = run.doneAt[2];
  const facts: string[] = [];
  if (o.goggles_protocol)
    facts.push(o.goggles_protocol === "goggles2" ? "Goggles 2" : "Goggles 3");
  if (!run.skipped && answered != null && arrived != null)
    facts.push(
      `Picture ${Math.max(0, Math.round((arrived - answered) / 1000))} s after the goggles answered`,
    );
  if (o.input_width && o.input_height)
    facts.push(
      `${o.input_width}×${o.input_height}${o.input_fps ? ` at ${Math.round(o.input_fps)} fps` : ""}`,
    );
  if (o.bitrate_mbps) facts.push(`${o.bitrate_mbps.toFixed(0)} Mbit/s`);
  return {
    ...run,
    verdict: {
      id: "ok",
      level: "ok",
      title: "Everything works",
      detail: "",
      facts,
      failedStep: null,
    },
  };
}

/** Moves the test on with one more look at the status. */
export function advance(run: Run, o: Observation, now: number): Run {
  if (run.verdict) return run;
  let r = run;
  if ((o.usb_state ?? null) !== r.usb) {
    r = { ...r, usb: o.usb_state ?? null, usbChanges: r.usbChanges + 1 };
  }
  if (underVoltage(o) && !r.powerSeen) r = { ...r, powerSeen: true };
  if (r.step === HOLD && o.phase !== "streaming" && !r.phaseLeft)
    r = { ...r, phaseLeft: true };
  const elapsed = now - r.stepStart;
  const timeout = STEPS[r.step]?.timeoutMs ?? 0;
  const next = (): Run => ({
    ...r,
    doneAt: r.doneAt.map((t, i) => (i === r.step ? now : t)),
    step: r.step + 1,
    stepStart: now,
    hold:
      r.step + 1 === HOLD
        ? { decoderStarts: o.decoder_starts ?? 0, usbChanges: r.usbChanges }
        : r.hold,
  });
  switch (STEPS[r.step]?.id) {
    case "plug":
      // FPV Goggles V1/V2 sit on a USB-A port, which the USB-C controller's
      // state does not show: their handshake phases do.
      if (attached(o) || ANSWERING.includes(o.phase)) return next();
      if (elapsed > timeout)
        return failure(
          r,
          "no_usb",
          "bad",
          "The Pi does not see the goggles",
          o.goggles_mode === "v1v2"
            ? "Check the cable (it has to carry data, not only power), that it sits in one of the Pi's USB-A ports, and that the goggles are switched on."
            : "Check the cable (it has to carry data, not only power), that it sits in the Pi's USB-C port and not in a USB-A port, and that the goggles are switched on. An OTG adapter belongs on the goggles' end. (FPV Goggles V1/V2 use a USB-A port instead.)",
        );
      return r;
    case "answer":
      if (ANSWERING.includes(o.phase)) return next();
      if (elapsed > timeout)
        return failure(
          r,
          "no_handshake",
          "bad",
          "The goggles are plugged in but do not start talking",
          "Unplug the cable and plug it in again with the goggles already switched on.",
        );
      return r;
    case "drone":
      if (receiving(o)) return next();
      if (elapsed > timeout)
        return o.goggles_protocol === "goggles2"
          ? failure(
              r,
              "goggles2_no_video",
              "warn",
              "These goggles do not send a picture",
              "Goggles 2 support is experimental. Download the diagnostics below and send them along when you ask for help.",
            )
          : failure(
              r,
              "no_video",
              "warn",
              "The goggles are connected, but no picture arrives",
              "Check that the drone is switched on and linked to these goggles.",
            );
      return r;
    case "screen":
      if (r.seen === false)
        return failure(
          r,
          "tv_input",
          "warn",
          "The screen may be on another input, or does not accept the picture",
          "Switch the screen to the HDMI input the Pi is plugged into. If that does not help, choose Automatic under HDMI, Output mode.",
        );
      if (r.seen === true && onScreen(o)) return next();
      if (elapsed > timeout && !receiving(o))
        return failure(
          r,
          "unstable",
          "warn",
          "The picture stopped before it showed on the screen",
          "Check the cable and the goggles' link to the drone.",
        );
      if (elapsed > timeout && !onScreen(o))
        return failure(
          r,
          "no_screen",
          "bad",
          "The Pi has a picture but cannot show it on a screen",
          "Check the HDMI cable and that it sits in the HDMI port next to the USB-C port; switch the screen on.",
        );
      return r;
    case "hold": {
      if (elapsed < timeout) return r;
      const base = r.hold ?? { decoderStarts: 0, usbChanges: 0 };
      const restarts = (o.decoder_starts ?? 0) - base.decoderStarts;
      const usbMoves = r.usbChanges - base.usbChanges;
      if (r.powerSeen)
        return failure(
          r,
          "power",
          "bad",
          "The Pi's power supply is too weak",
          "A weak supply makes the USB connection drop and the picture go black. Use a supply that gives the Pi 5 V and at least 3 A, with a good cable.",
        );
      if (usbMoves >= 2)
        return failure(
          r,
          "usb_drops",
          "warn",
          "The USB connection keeps dropping",
          "Check the cable and its plugs; try another cable.",
        );
      if (restarts >= 2 || r.phaseLeft) {
        const n = Math.max(restarts, 1);
        return failure(
          r,
          "unstable",
          "warn",
          "The picture is not steady",
          `The picture restarted ${n} time${n === 1 ? "" : "s"} in ${timeout / 1000} seconds. Check the cable and the goggles' link to the drone.`,
        );
      }
      return good(r, o);
    }
    default:
      return r;
  }
}

export type StepState = "done" | "active" | "pending" | "failed";
export function stepStates(run: Run): StepState[] {
  return STEPS.map((_, i) => {
    if (run.verdict?.failedStep === i) return "failed";
    if (run.doneAt[i] != null || (run.verdict?.id === "ok" && i < STEPS.length))
      return "done";
    return !run.verdict && i === run.step ? "active" : "pending";
  });
}
