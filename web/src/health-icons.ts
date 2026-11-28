// Which icon each Pi health row gets (`GET /api/health`, rows from
// `src/health.rs`). Pure, so a test can check that every row id the server
// can send has one; an id this table does not know gets the chip.

export type HealthIcon =
  | "bolt"
  | "thermometer"
  | "sdcard"
  | "expand"
  | "shield"
  | "history"
  | "clock"
  | "package"
  | "video"
  | "stream"
  | "wifi"
  | "chip";

export const HEALTH_ICONS: Record<string, HealthIcon> = {
  power: "bolt",
  temperature: "thermometer",
  storage: "sdcard",
  expansion: "expand",
  card: "shield",
  power_cuts: "history",
  clock: "clock",
  software: "package",
  mpv: "video",
  stream: "stream",
  wifi: "wifi",
};

export function healthIcon(id: string): HealthIcon {
  return Object.prototype.hasOwnProperty.call(HEALTH_ICONS, id)
    ? (HEALTH_ICONS[id] as HealthIcon)
    : "chip";
}
