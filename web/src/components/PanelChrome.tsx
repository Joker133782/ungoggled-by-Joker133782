import { useEffect, useRef, useState } from "react";
import {
  NATIVE_TOUCH,
  panelLink,
  swipeDirection,
  swipeTarget,
  type TouchPoint,
} from "../panel-mode";
import { wantsKeyboard } from "../keyboard";
import { TABS } from "../route";
import { IconClose } from "./icons";
import { PanelKeyboard } from "./PanelKeyboard";

/**
 * What the page needs on the Pi's own touch panel and nowhere else (only
 * mounted there): the light look (`html.panel-mode` in style.css), help pages
 * in a sheet of their own instead of a new tab nobody could close, a word
 * instead of a download nobody could open, and an on-screen keyboard.
 */
export function PanelChrome() {
  useEffect(() => installTabSwipe(), []);
  const [help, setHelp] = useState<string | null>(null);
  const [toast, setToast] = useState("");
  const toastTimer = useRef<number | null>(null);
  useEffect(() => {
    document.documentElement.classList.add("panel-mode");
    const say = (message: string) => {
      setToast(message);
      if (toastTimer.current !== null) window.clearTimeout(toastTimer.current);
      toastTimer.current = window.setTimeout(() => setToast(""), 3500);
    };
    // Capture: before React's own handlers and before the browser follows.
    const onClick = (e: MouseEvent) => {
      const target = e.target instanceof Element ? e.target : null;
      if (!target) return;
      if (target.matches('input[type="file"]')) {
        e.preventDefault();
        say("Choose files on a phone or computer");
        return;
      }
      const link = target.closest("a");
      if (!link) return;
      const action = panelLink(
        link.getAttribute("href"),
        link.hasAttribute("download"),
        window.location.origin,
      );
      if (action.kind === "follow") return;
      e.preventDefault();
      if (action.kind === "help") setHelp(action.href);
      else say(action.message);
    };
    // A long press would open Chromium's own context menu (Back, Print,
    // Save as...), a window of its own on the panel that leads nowhere. The
    // touch selection in a text field (with its Cut/Copy/Paste) stays.
    const noMenu = (e: Event) => e.preventDefault();
    document.addEventListener("click", onClick, true);
    document.addEventListener("contextmenu", noMenu, true);
    return () => {
      document.removeEventListener("click", onClick, true);
      document.removeEventListener("contextmenu", noMenu, true);
      document.documentElement.classList.remove("panel-mode");
    };
  }, []);
  return (
    <>
      {help && <HelpSheet href={help} onClose={() => setHelp(null)} />}
      {toast && (
        <div className="panel-toast" role="status">
          {toast}
        </div>
      )}
      <PanelKeyboard />
    </>
  );
}

/** The help center inside the page, with a big Close. */
function HelpSheet({ href, onClose }: { href: string; onClose: () => void }) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const dialog = ref.current;
    if (dialog && !dialog.open) dialog.showModal();
  }, []);
  return (
    <dialog
      ref={ref}
      className="panel-help"
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
    >
      <div className="panel-help-bar">
        <strong>Help</strong>
        <button type="button" className="primary" onClick={onClose}>
          <IconClose /> Close
        </button>
      </div>
      <iframe src={href} title="Help" />
    </dialog>
  );
}

/** Inside something that scrolls sideways (a strip of keys, a wide table). */
function scrollsSideways(el: Element | null): boolean {
  for (let e = el; e && e !== document.body; e = e.parentElement) {
    const x = getComputedStyle(e).overflowX;
    if ((x === "auto" || x === "scroll") && e.scrollWidth > e.clientWidth + 1)
      return true;
  }
  return false;
}

/** A swipe that starts here never switches tabs: a dialog, the help sheet
 *  or the keyboard is open, or the finger is on a slider, a graph, the
 *  terminal, the keyboard, the field being typed in, or something that
 *  scrolls sideways. */
function swipeBlocked(el: Element | null): boolean {
  if (document.querySelector("dialog[open], .panel-keyboard")) return true;
  if (!el) return false;
  if (el.closest(NATIVE_TOUCH)) return true;
  if (el === document.activeElement && wantsKeyboard(el)) return true;
  return scrollsSideways(el);
}

/** Goes one tab on (+1) or back (-1) in the tab bar's order, without
 *  wrapping around; the history entry is replaced, not piled up. */
function switchTab(dir: 1 | -1) {
  const current = window.location.hash.replace(/^#\/?/, "").split("/")[0];
  const next = swipeTarget(
    TABS,
    TABS.includes(current as never) ? current : "live",
    dir,
  );
  if (next) window.location.replace(`#${next}`);
}

/**
 * The sideways swipe between the tabs, decided by the page from its own
 * touch events (the browser on the panel gets the touch screen natively).
 * Passive listeners: a tap, a scroll or a long press is never held up or
 * swallowed; only a quick sideways swipe that starts where it may
 * (`swipeBlocked`) switches the tab once the finger lifts.
 */
function installTabSwipe() {
  let start: TouchPoint | null = null;
  const options = { passive: true, capture: true } as const;
  const down = (e: TouchEvent) => {
    const t = e.touches[0];
    const el = e.target instanceof Element ? e.target : null;
    start =
      e.touches.length === 1 && t && !swipeBlocked(el)
        ? { x: t.clientX, y: t.clientY, t: e.timeStamp }
        : null;
  };
  const move = (e: TouchEvent) => {
    if (e.touches.length > 1) start = null;
  };
  const up = (e: TouchEvent) => {
    const from = start;
    start = null;
    const t = e.changedTouches[0];
    if (!from || !t || e.touches.length > 0) return;
    if (document.querySelector("dialog[open], .panel-keyboard")) return;
    const dir = swipeDirection(from, {
      x: t.clientX,
      y: t.clientY,
      t: e.timeStamp,
    });
    if (dir !== 0) switchTab(dir);
  };
  const cancel = () => {
    start = null;
  };
  document.addEventListener("touchstart", down, options);
  document.addEventListener("touchmove", move, options);
  document.addEventListener("touchend", up, options);
  document.addEventListener("touchcancel", cancel, options);
  return () => {
    document.removeEventListener("touchstart", down, options);
    document.removeEventListener("touchmove", move, options);
    document.removeEventListener("touchend", up, options);
    document.removeEventListener("touchcancel", cancel, options);
  };
}
