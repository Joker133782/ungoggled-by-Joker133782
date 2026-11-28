import { useEffect, useRef, useState, type ReactNode } from "react";
import {
  markSeen,
  planAutomatic,
  readSeen,
  safeStore,
  setMuted,
  stepStates,
  welcomePlan,
  whatsNewPlan,
  type Card,
  type IconKey,
  type Plan,
} from "../walkthrough";
import { RELEASES, RELEASE_NOTES } from "../release-notes";
import {
  IconBell,
  IconChart,
  IconCheck,
  IconClock,
  IconCompass,
  IconGoggles,
  IconHdmi,
  IconImage,
  IconLock,
  IconReconnect,
  IconRecord,
  IconSettings,
  IconSparkle,
  IconStream,
  IconTerminal,
  IconUpdate,
  IconUsb,
  IconTouchScreen,
  IconWifi,
} from "./icons";
import { jumpBehavior } from "../route";

const MARKS = { done: "✓", active: "…", pending: "○" } as const;
/** The icon of a card or note; also used by the update panel's note list. */
export const ICONS: Record<IconKey, () => ReactNode> = {
  goggles: IconGoggles,
  stream: IconStream,
  record: IconRecord,
  hdmi: IconHdmi,
  wifi: IconWifi,
  update: IconUpdate,
  settings: IconSettings,
  clock: IconClock,
  lock: IconLock,
  image: IconImage,
  bell: IconBell,
  chart: IconChart,
  terminal: IconTerminal,
  usb: IconUsb,
  touch: IconTouchScreen,
};
/** How long the ring stays around the panel a card pointed at. */
const RING_MS = 8000;
/** The panel may not be on the page yet (a tab that has just opened, a panel
 *  that waits for its settings): look again for this long. */
const FIND_MS = 2400;
/** Let the page show itself before a sheet opens over it, and give the update
 *  panel time to say that an install is running. */
const OPEN_DELAY_MS = 1200;

/** A press of one of the System panel's links; `n` makes every press new. */
export type Press = { kind: "tour" | "news"; n: number };

/**
 * The guided sheet: the first start of a phone (a short tour), and the notes
 * of a new version of the Pi. One card at a time, with "Show me" pointing at
 * the real panel: the sheet closes, the panel gets a short accent ring, and a
 * bubble keeps the card's text readable while you look. Closing marks the
 * sheet as seen, so nobody is walked through the same release twice. What a
 * phone has seen is kept in that phone's own storage; nothing goes to the Pi.
 */
export function Walkthrough({
  locked,
  press,
  automatic = true,
}: {
  /** An update is installing: no sheet in the middle of it. */
  locked: boolean;
  press: Press;
  /** Opens by itself when there is something new (not on the touch panel). */
  automatic?: boolean;
}) {
  const [store] = useState(safeStore);
  const ref = useRef<HTMLDialogElement>(null);
  const [plan, setPlan] = useState<Plan | null>(null);
  const [index, setIndex] = useState(0);
  const [open, setOpen] = useState(false);
  const [spot, setSpot] = useState<Card | null>(null);
  const lit = useRef<{ id: string; timer: number } | null>(null);
  const finder = useRef<number | null>(null);
  const goingTo = useRef("");
  const hint = useRef<HTMLDivElement>(null);
  const lockedNow = useRef(locked);
  lockedNow.current = locked;

  function unlight() {
    if (finder.current !== null) {
      window.clearTimeout(finder.current);
      finder.current = null;
    }
    if (!lit.current) return;
    window.clearTimeout(lit.current.timer);
    document.getElementById(lit.current.id)?.classList.remove("spotlight");
    lit.current = null;
  }
  useEffect(() => () => unlight(), []);

  function show(next: Plan) {
    unlight();
    setSpot(null);
    setPlan(next);
    setIndex(0);
    setOpen(true);
  }

  // The sheet that opens by itself: once the page has settled, and never in
  // the middle of an update. It is not marked as seen until it is closed, so
  // a sheet that never got to open comes back next time.
  useEffect(() => {
    if (locked) {
      setOpen(false);
      setSpot(null);
      unlight();
      return;
    }
    if (!store || !automatic) return;
    const timer = window.setTimeout(() => {
      if (lockedNow.current) return;
      const next = planAutomatic({
        seen: readSeen(store),
        notes: RELEASE_NOTES,
        releases: RELEASES,
      });
      if (next) show(next);
    }, OPEN_DELAY_MS);
    return () => window.clearTimeout(timer);
  }, [locked, store, automatic]);

  // A press of "Show the tour" or "What's new" in the System panel.
  useEffect(() => {
    if (!press.n || lockedNow.current) return;
    const next =
      press.kind === "tour" ? welcomePlan() : whatsNewPlan(RELEASE_NOTES);
    if (next) show(next);
  }, [press.n]);

  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    if (open && !dialog.open) {
      // A browser without <dialog> modals (an old iOS) must not take the
      // console down with it: there is just no sheet.
      try {
        dialog.showModal();
      } catch {
        setOpen(false);
      }
    }
    if (!open && dialog.open) dialog.close();
  }, [open]);

  function showMe(card: Card) {
    if (!card.spot) return;
    unlight();
    setOpen(false);
    setSpot(card);
    const { tab, id } = card.spot;
    goingTo.current = `#${tab}/${id}`;
    // The hash switches the tab and scrolls to the panel (App.tsx); the panel
    // only exists once that tab has rendered, so look for it until it does.
    window.location.hash = goingTo.current;
    const started = Date.now();
    const look = () => {
      finder.current = null;
      const el = document.getElementById(id);
      if (!el) {
        if (Date.now() - started < FIND_MS)
          finder.current = window.setTimeout(look, 150);
        return;
      }
      el.classList.add("spotlight");
      // The top of the panel, under the sticky header (scroll-padding): a
      // panel taller than the screen would lose its head if it were centred.
      el.scrollIntoView({ behavior: jumpBehavior(), block: "start" });
      lit.current = {
        id,
        timer: window.setTimeout(() => {
          // The panel can be replaced in the meantime (tab switch), so look it
          // up again instead of touching a node captured here.
          lit.current = null;
          document.getElementById(id)?.classList.remove("spotlight");
        }, RING_MS),
      };
    };
    finder.current = window.setTimeout(look, 150);
  }

  // Somebody opens another tab while the bubble is up: it has done its job.
  useEffect(() => {
    if (!spot) return;
    const away = () => {
      if (window.location.hash === goingTo.current) return;
      unlight();
      setSpot(null);
    };
    window.addEventListener("hashchange", away);
    return () => window.removeEventListener("hashchange", away);
  }, [spot]);

  function done() {
    if (plan) markSeen(store, plan);
    unlight();
    setSpot(null);
    setOpen(false);
  }

  const card = plan?.cards[index];
  const states = plan ? stepStates(plan, index) : [];
  const last = plan ? index === plan.cards.length - 1 : false;
  const Icon = card ? ICONS[card.icon] : null;

  // "Show me" closes the dialog, so focus would fall back to the page. Give it
  // to the bubble's first button instead.
  useEffect(() => {
    if (spot) hint.current?.querySelector("button")?.focus();
  }, [spot]);

  return (
    <>
      <dialog
        ref={ref}
        className="confirm walkthrough"
        aria-labelledby="walk-title"
        onCancel={(e) => {
          e.preventDefault();
          done();
        }}
        // A browser may close a modal without a cancelable cancel event (the
        // Android back gesture): the app has to notice, or it believes the
        // sheet is still open and cannot open it again.
        onClose={() => {
          if (open) done();
        }}
      >
        {plan && card && (
          <>
            <div className="walk-head">
              <span className="logo">
                <IconGoggles />
              </span>
              <h3 id="walk-title">{plan.title}</h3>
            </div>
            {plan.mode === "welcome" && (
              <ol className="walk-steps" aria-label="Steps">
                {plan.cards.map((c, i) => (
                  <li key={c.id} className={`walk-step ${states[i]}`}>
                    <span className="mark" aria-hidden="true">
                      {MARKS[states[i]]}
                    </span>
                    <span>{c.title}</span>
                  </li>
                ))}
              </ol>
            )}
            <div className="walk-card">
              {card.version && (
                <span className="walk-version">v{card.version}</span>
              )}
              <h4>
                <span className="icon-badge">{Icon ? <Icon /> : null}</span>
                {card.title}
              </h4>
              {card.text && <p>{card.text}</p>}
              {card.wiki && (
                <p className="help">
                  <a
                    href={`/wiki.html#${card.wiki}`}
                    target="_blank"
                    rel="noreferrer"
                  >
                    The long version
                  </a>
                </p>
              )}
            </div>
            <div className="actions">
              {card.spot && (
                <button onClick={() => showMe(card)}>
                  <IconReconnect /> Show me
                </button>
              )}
              {index > 0 && (
                <button onClick={() => setIndex(index - 1)}>Back</button>
              )}
              {!last && <button onClick={done}>Skip</button>}
              <button
                className="primary"
                onClick={() => (last ? done() : setIndex(index + 1))}
              >
                <IconCheck /> {last ? "Done" : "Next"}
              </button>
            </div>
            <p className="status-line centered" role="status">
              {index + 1} of {plan.cards.length}
            </p>
          </>
        )}
      </dialog>
      {spot && (
        <div
          ref={hint}
          className="spot-hint"
          role="group"
          aria-label={spot.title}
        >
          <strong>{spot.title}</strong>
          {spot.text && <p>{spot.text}</p>}
          <div className="actions">
            <button onClick={() => showMe(spot)}>Show again</button>
            <button
              onClick={() => {
                unlight();
                setSpot(null);
                setOpen(true);
              }}
            >
              Back to the list
            </button>
            <button className="primary" onClick={done}>
              <IconCheck /> Done
            </button>
          </div>
        </div>
      )}
    </>
  );
}

/**
 * The System panel's part: the two sheets on demand, and the switch for the
 * ones that open by themselves.
 */
export function WalkthroughLinks({
  disabled,
  onPress,
}: {
  disabled: boolean;
  onPress: (kind: Press["kind"]) => void;
}) {
  const [store] = useState(safeStore);
  const [auto, setAuto] = useState(() => !readSeen(store).muted);
  const notes = RELEASE_NOTES.bullets.length > 0;
  return (
    <>
      <div className="actions">
        <button
          type="button"
          disabled={disabled}
          onClick={() => onPress("tour")}
        >
          <IconCompass /> Show the tour
        </button>
        {notes && (
          <button
            type="button"
            disabled={disabled}
            onClick={() => onPress("news")}
          >
            <IconSparkle /> What&apos;s new
            {RELEASE_NOTES.version ? ` in v${RELEASE_NOTES.version}` : ""}
          </button>
        )}
      </div>
      <label className="toggle">
        <input
          type="checkbox"
          checked={auto && !!store}
          disabled={disabled || !store}
          onChange={(e) => {
            setAuto(e.target.checked);
            setMuted(store, !e.target.checked);
          }}
        />
        Open the tour and the news by themselves
      </label>
    </>
  );
}
