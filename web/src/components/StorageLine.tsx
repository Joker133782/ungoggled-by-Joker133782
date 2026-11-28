import type { RecordingStatus } from "../types";

const gb = (n: number) =>
  `${(n / 1024 ** 3).toFixed(n >= 10 * 1024 ** 3 ? 0 : 1)} GB`;
const AMBER = 3 * 1024 ** 3;

/** Where recordings go and how much room is left; amber when it gets tight. */
export function StorageLine({ status }: { status: RecordingStatus | null }) {
  const s = status?.storage;
  if (!s || s.free_bytes == null) return null;
  const tight = s.free_bytes < Math.max(AMBER, s.min_free_bytes);
  return (
    <p className={`status-line${tight ? " warning-text" : ""}`}>
      {s.target === "usb" ? "USB drive" : "SD card"}: {gb(s.free_bytes)} free
      {s.recordings_bytes > 0 &&
        `, ${gb(s.recordings_bytes)} used by recordings`}
      .
      {s.free_bytes < s.min_free_bytes &&
        ` Recording needs ${gb(s.min_free_bytes)} free.`}
    </p>
  );
}

/** The rules that make room by themselves, as one short sentence. */
export function retentionLine(status: RecordingStatus | null): string | null {
  const s = status?.storage;
  return s
    ? `Keeps the ${s.keep_flights} newest auto-recorded flights and ${s.keep_crash_clips} crash clips; manual recordings and saved clips stay until deleted. Auto-record usually saves about once a minute, so cutting the power loses about the last minute.`
    : null;
}
