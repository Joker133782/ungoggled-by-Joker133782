import { useEffect, useRef, useState } from "react";
import { IconCheck, IconClose } from "./icons";

const SECONDS = 15;

/**
 * "Keep this mode?": after a 4K60 mode was applied the picture may be gone
 * (a screen or cable that cannot do it blanks the output until the Pi is
 * restarted). Without an answer the previous mode comes back by itself, so
 * the worst case heals itself, as on a desktop computer. The countdown is the
 * page's (15 s); the Pi has its own backstop (20 s) for a page that went away.
 */
export function ModeConfirm({
  open,
  mode,
  previous,
  onKeep,
  onRevert,
}: {
  open: boolean;
  mode: string;
  previous: string;
  onKeep: () => void;
  onRevert: () => void;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const [left, setLeft] = useState(SECONDS);
  const revert = useRef(onRevert);
  useEffect(() => {
    revert.current = onRevert;
  }, [onRevert]);
  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    if (open && !dialog.open) dialog.showModal();
    if (!open && dialog.open) dialog.close();
  }, [open]);
  useEffect(() => {
    if (!open) return;
    setLeft(SECONDS);
    const started = Date.now();
    const id = setInterval(() => {
      // Counted on the clock, so a phone that slept does not give extra time.
      const rest = SECONDS - Math.floor((Date.now() - started) / 1000);
      setLeft(Math.max(0, rest));
      if (rest <= 0) {
        clearInterval(id);
        revert.current();
      }
    }, 500);
    return () => clearInterval(id);
  }, [open]);
  return (
    <dialog
      ref={ref}
      className="confirm"
      onCancel={(e) => {
        e.preventDefault();
        onRevert();
      }}
    >
      <h3>Keep this mode?</h3>
      <p>
        {mode} is on the screen now. Can you see the picture? Without an answer
        the previous mode ({previous}) comes back in {left} seconds.
      </p>
      <div className="actions">
        <button onClick={onRevert}>
          <IconClose /> Go back
        </button>
        <button className="primary" onClick={onKeep}>
          <IconCheck /> Keep it
        </button>
      </div>
    </dialog>
  );
}
