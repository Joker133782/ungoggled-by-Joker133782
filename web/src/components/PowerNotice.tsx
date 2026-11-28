import type { Status } from "../types";

/**
 * What the Pi says about its own power supply and heat (`vcgencmd
 * get_throttled`, read every 30 s). Under-voltage looks like random USB drops
 * and a black picture, so it is shown instead of left in the log.
 */
export function PowerNotice({ status }: { status: Status | null }) {
  const now = status?.power?.now ?? [];
  if (now.length === 0) return null;
  return (
    <p role="alert" className="alert-banner">
      {now.includes("under-voltage")
        ? "Power supply too weak: the Pi reports under-voltage."
        : "The Pi is slowing itself down (heat or power)."}{" "}
      <a href="/wiki.html#faq-power" target="_blank" rel="noreferrer">
        Help
      </a>
    </p>
  );
}

/** A quieter line for what happened since the Pi started, if it is not true now. */
export function powerHistoryNote(status: Status | null): string | undefined {
  const now = status?.power?.now ?? [];
  const since = status?.power?.since_boot ?? [];
  if (now.length > 0 || since.length === 0) return undefined;
  return since.includes("under-voltage")
    ? "Under-voltage happened since the Pi started"
    : "The Pi slowed itself down since it started";
}
