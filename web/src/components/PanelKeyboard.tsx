import {
  useEffect,
  useRef,
  useState,
  type PointerEvent as ReactPointerEvent,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import {
  edit,
  next,
  REPEAT_DELAY_MS,
  REPEAT_EVERY_MS,
  rows,
  saveLang,
  savedLang,
  START,
  wantsKeyboard,
  type Action,
  type Edit,
  type KeyboardState,
} from "../keyboard";
import {
  IconBackspace,
  IconEnter,
  IconGlobe,
  IconKeyboardHide,
  IconShift,
} from "./icons";

type TextField = HTMLInputElement | HTMLTextAreaElement;
type Target = TextField | HTMLElement;

function focused(): Target | null {
  const el = document.activeElement;
  return wantsKeyboard(el) ? (el as Target) : null;
}

const isText = (el: Target): el is TextField =>
  el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement;

function selection(el: TextField): [number | null, number | null] {
  try {
    return [el.selectionStart, el.selectionEnd];
  } catch {
    return [null, null];
  }
}

/** A key event as a hardware keyboard would send it; `true` when the page
 *  took it over (cancelled it), then the key is not typed as well. */
function keyEvent(el: Target, key: string): boolean {
  const init = { key, bubbles: true, cancelable: true };
  const handled = !el.dispatchEvent(new KeyboardEvent("keydown", init));
  el.dispatchEvent(new KeyboardEvent("keyup", init));
  return handled;
}

/** Puts `e` into a text field the way typing does: React (which watches the
 *  native value setter) sees an input event. */
function put(el: TextField, e: Edit, inputType: string, data: string | null) {
  const proto = Object.getPrototypeOf(el) as object;
  const setter = Object.getOwnPropertyDescriptor(proto, "value")?.set;
  if (setter) setter.call(el, e.value);
  else el.value = e.value;
  el.dispatchEvent(new InputEvent("input", { bubbles: true, inputType, data }));
  try {
    el.setSelectionRange(e.caret, e.caret);
  } catch {
    /* a number field has no caret */
  }
}

/** One key's effect on the focused field. */
function type(el: Target, action: Action) {
  if (action.kind === "enter") {
    if (keyEvent(el, "Enter")) return;
    if (
      el instanceof HTMLTextAreaElement ||
      (!isText(el) && el.isContentEditable)
    ) {
      type(el, { kind: "char", char: "\n" });
    } else if (isText(el) && el.form) el.form.requestSubmit();
    else el.blur();
    return;
  }
  const key =
    action.kind === "char"
      ? action.char
      : action.kind === "space"
        ? " "
        : "Backspace";
  if (keyEvent(el, key)) return;
  if (!isText(el)) {
    // contenteditable: the editing commands keep the selection and undo right.
    if (action.kind === "back") document.execCommand("delete");
    else document.execCommand("insertText", false, key);
    return;
  }
  const [start, end] = selection(el);
  const result = edit({ value: el.value, start, end }, action);
  if (!result) return;
  put(
    el,
    result,
    action.kind === "back" ? "deleteContentBackward" : "insertText",
    action.kind === "back" ? null : key,
  );
}

/**
 * The touch panel's keyboard: at the bottom of the screen while a text field
 * has the focus, German QWERTZ or English QWERTY (the globe key; remembered),
 * Shift (twice: caps lock), digits and every symbol on the second layer,
 * Backspace repeats while held. Keys act on pointerdown and cancel it, so the
 * field keeps the focus and its caret. Inside an open dialog it is drawn in
 * the dialog: the rest of the page is out of reach while one is open.
 */
export function PanelKeyboard() {
  const [field, setField] = useState<Target | null>(null);
  const [state, setState] = useState<KeyboardState>(() => ({
    ...START,
    lang: savedLang(),
  }));
  const [pressed, setPressed] = useState<string | null>(null);
  const last = useRef<Target | null>(null);
  const repeat = useRef<number | null>(null);
  const board = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const update = () => {
      // After the focus has settled (focusout comes before the next focusin).
      window.setTimeout(() => {
        const now = focused();
        // A key took the focus after all: give it back to the field.
        if (
          !now &&
          document.activeElement?.closest(".panel-keyboard") &&
          last.current?.isConnected
        ) {
          last.current.focus({ preventScroll: true });
          return;
        }
        last.current = now;
        setField(now);
      }, 0);
    };
    // A tap anywhere but the keyboard or a text field puts it away (on a
    // touch screen a tap on plain text does not always take the focus).
    const outside = (e: PointerEvent) => {
      const t = e.target instanceof Element ? e.target : null;
      const field = last.current;
      if (!field || !t || t.closest(".panel-keyboard") || wantsKeyboard(t))
        return;
      if (t.closest("label")?.contains(field)) return;
      field.blur();
    };
    document.addEventListener("focusin", update);
    document.addEventListener("focusout", update);
    document.addEventListener("pointerdown", outside, true);
    return () => {
      document.removeEventListener("focusin", update);
      document.removeEventListener("focusout", update);
      document.removeEventListener("pointerdown", outside, true);
    };
  }, []);

  // The page makes room for the keyboard and brings the field above it.
  useEffect(() => {
    const root = document.documentElement;
    root.classList.toggle("keyboard-open", !!field);
    if (!field) {
      setState((s) => ({ ...s, layer: "letters", shift: "off" }));
      return;
    }
    const measure = () => {
      const h = board.current?.offsetHeight ?? 0;
      root.style.setProperty("--kb-height", `${h}px`);
      // Into view (inside a dialog: within the dialog, which ends above the
      // keyboard), then the page up until the field is in the middle of
      // what the keyboard leaves free.
      field.scrollIntoView({ block: "nearest" });
      const r = field.getBoundingClientRect();
      const free = window.innerHeight - h;
      if (r.bottom > free - 8 || r.top < 0)
        window.scrollBy(0, r.top - Math.max(8, (free - r.height) / 2));
    };
    const frame = window.requestAnimationFrame(measure);
    return () => window.cancelAnimationFrame(frame);
  }, [field]);

  useEffect(() => () => stopRepeat(), []);
  function stopRepeat() {
    if (repeat.current !== null) window.clearTimeout(repeat.current);
    repeat.current = null;
  }

  if (!field || !field.isConnected) return null;
  const target = field;

  function act(action: Action) {
    if (action.kind === "hide") {
      target.blur();
      return;
    }
    if (action.kind === "lang") saveLang(state.lang === "de" ? "en" : "de");
    if (["char", "space", "back", "enter"].includes(action.kind))
      type(target, action);
    setState((s) => next(s, action));
  }

  /** Props of a key: acts on pointerdown, shows itself pressed, repeats
   *  (Backspace) while held. */
  const press = (id: string, action: Action, repeats = false) => ({
    type: "button" as const,
    tabIndex: -1,
    className: pressed === id ? "down" : undefined,
    onPointerDown: (e: ReactPointerEvent) => {
      e.preventDefault();
      setPressed(id);
      act(action);
      if (repeats) {
        stopRepeat();
        const again = (delay: number) => {
          repeat.current = window.setTimeout(() => {
            act(action);
            again(REPEAT_EVERY_MS);
          }, delay);
        };
        again(REPEAT_DELAY_MS);
      }
    },
    onPointerUp: () => {
      setPressed(null);
      stopRepeat();
    },
    onPointerCancel: () => {
      setPressed(null);
      stopRepeat();
    },
    onPointerLeave: () => {
      setPressed(null);
      stopRepeat();
    },
  });

  const numeric = target.getAttribute("type") === "number";
  const host = target.closest("dialog[open]") ?? document.body;
  const charRows = numeric
    ? [rows({ ...state, layer: "symbols" })[0]]
    : rows(state);
  const special = (
    id: string,
    action: Action,
    label: ReactNode,
    extra = "",
  ) => (
    <button
      {...press(id, action, action.kind === "back")}
      className={`kb-special ${extra} ${pressed === id ? "down" : ""}`.trim()}
    >
      {label}
    </button>
  );
  return createPortal(
    <div
      ref={board}
      className={`panel-keyboard${numeric ? " numeric" : ""}`}
      role="group"
      aria-label="On-screen keyboard"
      data-lang={state.lang}
      data-layer={state.layer}
      onPointerDown={(e) => e.preventDefault()}
      onMouseDown={(e) => e.preventDefault()}
    >
      {charRows.map((row, i) => (
        <div className="kb-row" key={i}>
          {row.map((k) => (
            <button
              key={k}
              {...press(`c${k}`, { kind: "char", char: k })}
              data-key={k}
            >
              {k}
            </button>
          ))}
          {i === charRows.length - 1 &&
            special("back", { kind: "back" }, <IconBackspace />, "kb-back")}
        </div>
      ))}
      <div className="kb-row kb-bottom">
        {!numeric &&
          special(
            "shift",
            { kind: "shift" },
            <IconShift filled={state.shift === "lock"} />,
            state.shift !== "off" ? "on" : "",
          )}
        {!numeric &&
          special(
            "layer",
            { kind: "layer" },
            state.layer === "letters" ? "?123" : "ABC",
          )}
        {!numeric &&
          special(
            "lang",
            { kind: "lang" },
            <>
              <IconGlobe /> {state.lang === "de" ? "DE" : "EN"}
            </>,
          )}
        {!numeric && special("space", { kind: "space" }, "", "kb-space")}
        {special("enter", { kind: "enter" }, <IconEnter />, "kb-enter")}
        {special("hide", { kind: "hide" }, <IconKeyboardHide />, "kb-hide")}
      </div>
    </div>,
    host,
  );
}
