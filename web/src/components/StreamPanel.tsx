import { lazy, Suspense, useEffect, useState, type ReactNode } from "react";
import { api, headers, usePolling } from "../api";
import { spectatorUrl } from "../format";
import {
  tvQrBlocked,
  tvQrRequest,
  type TvQrLayout,
  type TvQrState,
} from "../tv-qr";
import type { Settings } from "../types";
import { PanelHead, SysGroup } from "./PanelHead";
import {
  IconLayoutBeside,
  IconLayoutFull,
  IconQr,
  IconStream,
  IconTv,
} from "./icons";

// The QR code generator only loads once someone opens the share sheet.
const ShareSheet = lazy(() => import("./ShareSheet"));

/**
 * Relay the live feed to spectators' phones over the Pi's own Wi-Fi, as a
 * separate stream from the HDMI output. Bandwidth, not this setting, is the
 * real limit: the Pi's own Wi-Fi radio carries only so much, and that cost
 * is paid per viewer, not per setting. "High" sends the original goggles
 * stream unmodified, only realistic for one or two viewers at once; "Event"
 * trades quality for more simultaneous viewers.
 *
 * Takes `settings`/`onSave` from the parent rather than keeping its own copy
 * — three independent copies of the same server-side Settings object (this,
 * RecordingPanel, App) used to race: saving one here could silently revert
 * a change made moments earlier in another panel, since each POSTs the
 * whole object from its own possibly-stale state. `onSave` now takes only
 * the changed fields; App merges them into freshly fetched settings.
 */
export function StreamPanel({
  disabled,
  settings,
  viewers,
  httpPort,
  onSave,
}: {
  httpPort?: number;
  disabled: boolean;
  settings: Settings | null;
  /** Spectators connected right now, from the status. */
  viewers?: number;
  onSave: (patch: Partial<Settings>) => Promise<void>;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [copied, setCopied] = useState(false);
  const [sharing, setSharing] = useState(false);
  const watchUrl = spectatorUrl(httpPort);

  async function copyLink() {
    try {
      await navigator.clipboard.writeText(watchUrl);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 2000);
    } catch {
      /* Clipboard refused; the link text itself stays selectable. */
    }
  }

  async function save(patch: Partial<Settings>) {
    setBusy(true);
    setError("");
    try {
      await onSave(patch);
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not save.");
    } finally {
      setBusy(false);
    }
  }

  if (!settings) return null;
  return (
    <section className="panel stream" id="stream">
      <PanelHead
        icon={<IconStream />}
        title="Spectator stream"
        experimental
        wiki="stream"
      />
      <label className="toggle">
        <input
          type="checkbox"
          checked={settings.stream_enabled}
          disabled={disabled || busy}
          onChange={(e) =>
            void save({ stream_enabled: e.currentTarget.checked })
          }
        />
        Spectator stream
      </label>
      <label htmlFor="stream-quality">Quality</label>
      <select
        id="stream-quality"
        value={settings.stream_quality}
        disabled={disabled || busy}
        onChange={(e) => void save({ stream_quality: e.currentTarget.value })}
      >
        <option value="high">Original (1–2 viewers)</option>
        <option value="event">
          Reduced (more viewers, may disturb the TV)
        </option>
      </select>
      {settings.stream_enabled && (
        <p className="status-line">
          {viewers === 1
            ? "1 person watching"
            : `${viewers ?? 0} people watching`}
        </p>
      )}
      <p className="status-line">
        Spectators join the Pi&apos;s Wi-Fi and open{" "}
        <a href="/watch.html" target="_blank" rel="noreferrer">
          {watchUrl.replace(/^https?:\/\//, "")}
        </a>
        {navigator.clipboard && (
          <button
            type="button"
            className="link-button"
            onClick={() => void copyLink()}
          >
            {copied ? "Copied" : "Copy link"}
          </button>
        )}
      </p>
      <div className="actions">
        <button onClick={() => setSharing(true)}>
          <IconQr /> Show QR codes for spectators
        </button>
      </div>
      <TvQrControl disabled={disabled} />
      {error && (
        <p role="alert" className="error">
          {error}
        </p>
      )}
      {sharing && (
        <Suspense fallback={null}>
          <ShareSheet
            streamOn={settings.stream_enabled}
            httpPort={httpPort}
            onClose={() => setSharing(false)}
          />
        </Suspense>
      )}
    </section>
  );
}

const LAYOUTS: { value: TvQrLayout; label: string; icon: ReactNode }[] = [
  { value: "beside", label: "Beside the picture", icon: <IconLayoutBeside /> },
  { value: "full", label: "Full screen", icon: <IconLayoutFull /> },
];

/**
 * QR codes for the spectators on the TV itself: switched on by hand only,
 * forgotten at a restart (`src/tv_qr.rs`). Polled so a second phone sees a
 * change made on the first.
 */
function TvQrControl({ disabled }: { disabled: boolean }) {
  const polled = usePolling<TvQrState>("stream/tv-qr", 10000);
  const [state, setState] = useState<TvQrState | null>(null);
  const [layout, setLayout] = useState<TvQrLayout>("beside");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => {
    if (polled.value) setState(polled.value);
  }, [polled.value]);
  useEffect(() => {
    if (state && state.mode !== "off") setLayout(state.mode);
  }, [state]);

  const on = !!state && state.mode !== "off";
  const blocked = tvQrBlocked(state);

  async function send(nextOn: boolean, nextLayout: TvQrLayout) {
    setBusy(true);
    setError("");
    try {
      setState(
        await api<TvQrState>("stream/tv-qr", {
          method: "POST",
          headers,
          body: JSON.stringify({ mode: tvQrRequest(nextOn, nextLayout) }),
        }),
      );
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not switch the codes.");
    } finally {
      setBusy(false);
    }
  }

  function choose(next: TvQrLayout) {
    setLayout(next);
    if (on && next !== state?.mode) void send(true, next);
  }

  return (
    <div className="tv-qr">
      <SysGroup
        id="tv-qr-title"
        icon={<IconTv />}
        title="QR codes on the TV"
        wiki="stream-tv-qr"
      >
        <label className="toggle">
          <input
            type="checkbox"
            checked={on}
            disabled={disabled || busy || !state || (!!blocked && !on)}
            onChange={(e) => void send(e.currentTarget.checked, layout)}
          />
          Show on the TV
        </label>
        <div
          className="segmented"
          role="radiogroup"
          aria-label="Layout on the TV"
        >
          {LAYOUTS.map((l) => (
            <button
              key={l.value}
              type="button"
              role="radio"
              aria-checked={layout === l.value}
              disabled={disabled || busy}
              onClick={() => choose(l.value)}
            >
              {l.icon}
              {l.label}
            </button>
          ))}
        </div>
        {blocked && !on ? (
          <p className="status-line">{blocked}</p>
        ) : (
          state?.wifi && (
            <p className="status-line">
              The TV shows the Wi-Fi name and password
            </p>
          )
        )}
        <p className="status-line">Off again after a restart</p>
        {error && (
          <p role="alert" className="error">
            {error}
          </p>
        )}
      </SysGroup>
    </div>
  );
}
