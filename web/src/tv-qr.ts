/** QR codes for spectators on the TV (`/api/stream/tv-qr`, `src/tv_qr.rs`). */
export type TvQrMode = "off" | "beside" | "full";
export type TvQrLayout = Exclude<TvQrMode, "off">;
export interface TvQrState {
  mode: TvQrMode;
  /** A screen is on the Pi's HDMI port. */
  available: boolean;
  /** The picture shows the Pi's Wi-Fi name and password. */
  wifi: boolean;
  /** The Pi has an address to show. */
  address: boolean;
}

/** Why the codes cannot be switched on now, as one short line; "" when they can. */
export function tvQrBlocked(state: TvQrState | null): string {
  if (!state) return "";
  if (!state.available) return "No screen on the HDMI port";
  if (!state.address) return "No address to show yet";
  return "";
}

/** The mode to ask for: on means the chosen layout. */
export function tvQrRequest(on: boolean, layout: TvQrLayout): TvQrMode {
  return on ? layout : "off";
}
