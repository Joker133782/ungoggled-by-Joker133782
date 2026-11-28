/**
 * The touch panel's on-screen keyboard, the part without a page: layouts,
 * Shift and layer state, and what a key does to a text and its selection.
 * `components/PanelChrome.tsx` draws it and puts the result into the field.
 */

/** German QWERTZ or English QWERTY letters. */
export type Lang = "de" | "en";
/** Letters, or digits and every ASCII symbol. */
export type Layer = "letters" | "symbols";
/** Shift for the next letter only, or for all of them (a second tap). */
export type Shift = "off" | "once" | "lock";

export type KeyboardState = { lang: Lang; layer: Layer; shift: Shift };
export const START: KeyboardState = {
  lang: "de",
  layer: "letters",
  shift: "off",
};

const LETTERS: Record<Lang, string[][]> = {
  de: [
    ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "ß"],
    ["q", "w", "e", "r", "t", "z", "u", "i", "o", "p", "ü"],
    ["a", "s", "d", "f", "g", "h", "j", "k", "l", "ö", "ä"],
    ["y", "x", "c", "v", "b", "n", "m", ",", ".", "-"],
  ],
  en: [
    ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "-"],
    ["q", "w", "e", "r", "t", "y", "u", "i", "o", "p", "@"],
    ["a", "s", "d", "f", "g", "h", "j", "k", "l", "'", "_"],
    ["z", "x", "c", "v", "b", "n", "m", ",", ".", "/"],
  ],
};

/** Digits and all 32 ASCII symbols (everything a WPA password may hold). */
const SYMBOLS: string[][] = [
  ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"],
  ["!", "@", "#", "$", "%", "&", "*", "(", ")", "-", "_"],
  ["+", "=", "/", "\\", "|", "~", "^", "`", "'", '"'],
  ["<", ">", "[", "]", "{", "}", ":", ";", ",", ".", "?"],
];

/** The character a key types with `shift` (ß has no one-letter capital). */
export function shifted(key: string, shift: Shift): string {
  if (shift === "off") return key;
  const upper = key.toUpperCase();
  return Array.from(upper).length === 1 ? upper : key;
}

/** The character keys of a layer, as they are labelled right now. */
export function rows(state: KeyboardState): string[][] {
  if (state.layer === "symbols") return SYMBOLS;
  return LETTERS[state.lang].map((row) =>
    row.map((k) => shifted(k, state.shift)),
  );
}

export type Action =
  | { kind: "char"; char: string }
  | { kind: "space" }
  | { kind: "back" }
  | { kind: "shift" }
  | { kind: "layer" }
  | { kind: "lang" }
  | { kind: "enter" }
  | { kind: "hide" };

/** The keyboard after `action` (what it types is `edit`'s business). */
export function next(state: KeyboardState, action: Action): KeyboardState {
  switch (action.kind) {
    case "shift":
      return {
        ...state,
        layer: "letters",
        shift:
          state.shift === "off"
            ? "once"
            : state.shift === "once"
              ? "lock"
              : "off",
      };
    case "layer":
      return {
        ...state,
        layer: state.layer === "letters" ? "symbols" : "letters",
        shift: "off",
      };
    case "lang":
      return { ...state, lang: state.lang === "de" ? "en" : "de" };
    case "char":
    case "space":
      return state.shift === "once" ? { ...state, shift: "off" } : state;
    default:
      return state;
  }
}

/** A text field's content and selection; the caret is `start === end`. */
export type Field = { value: string; start: number | null; end: number | null };
/** The content after a key, and where the caret goes. */
export type Edit = { value: string; caret: number };

function range(f: Field): [number, number] {
  const clamp = (n: number) => Math.max(0, Math.min(f.value.length, n));
  const s = clamp(f.start ?? f.value.length);
  const e = clamp(f.end ?? s);
  return s <= e ? [s, e] : [e, s];
}

/** `text` typed over the selection (at the end when the field has no caret). */
export function insertText(f: Field, text: string): Edit {
  const [a, b] = range(f);
  return {
    value: f.value.slice(0, a) + text + f.value.slice(b),
    caret: a + text.length,
  };
}

/** Backspace: the selection, or the one character before the caret. */
export function deleteBack(f: Field): Edit {
  const [a, b] = range(f);
  if (a !== b)
    return { value: f.value.slice(0, a) + f.value.slice(b), caret: a };
  if (a === 0) return { value: f.value, caret: 0 };
  // A character outside the basic plane is two code units.
  const before = Array.from(f.value.slice(0, a));
  before.pop();
  const head = before.join("");
  return { value: head + f.value.slice(a), caret: head.length };
}

/** What a key does to the field; `null` for keys that do not type. */
export function edit(f: Field, action: Action): Edit | null {
  switch (action.kind) {
    case "char":
      return insertText(f, action.char);
    case "space":
      return insertText(f, " ");
    case "back":
      return deleteBack(f);
    default:
      return null;
  }
}

/** Key repeat for a held Backspace: first after this long, then this often. */
export const REPEAT_DELAY_MS = 450;
export const REPEAT_EVERY_MS = 70;

const STORE_KEY = "ungoggled-keyboard-lang";
/** The layout chosen last time (`de` until one was chosen). */
export function savedLang(): Lang {
  try {
    return window.localStorage.getItem(STORE_KEY) === "en" ? "en" : "de";
  } catch {
    return "de";
  }
}
export function saveLang(lang: Lang) {
  try {
    window.localStorage.setItem(STORE_KEY, lang);
  } catch {
    /* A browser without storage starts in German next time. */
  }
}

/** Elements the keyboard types into: text-like inputs, textareas, editables. */
export function wantsKeyboard(el: Element | null): boolean {
  if (!el) return false;
  if ((el as HTMLElement).isContentEditable) return true;
  const tag = el.tagName.toLowerCase();
  if (tag === "textarea") return !(el as HTMLTextAreaElement).readOnly;
  if (tag !== "input") return false;
  const input = el as HTMLInputElement;
  if (input.readOnly || input.disabled) return false;
  const type = (el.getAttribute("type") ?? "text").toLowerCase();
  return [
    "text",
    "password",
    "number",
    "search",
    "email",
    "url",
    "tel",
  ].includes(type);
}
