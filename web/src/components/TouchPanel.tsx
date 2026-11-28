import { useState } from "react";
import { api, headers, usePolling } from "../api";
import { onPanel, PANEL_SIZES, panelLine } from "../panel-mode";
import type { PanelStatus, Settings } from "../types";
import { ConfirmDialog } from "./ConfirmDialog";
import { PanelHead } from "./PanelHead";
import { IconDownload, IconReconnect, IconTouchScreen } from "./icons";

/**
 * Settings → Touch screen: the web interface on a touch panel on the Pi's DSI
 * port (`src/panel/` on the Pi). One switch, the size, and a status line from
 * `GET /api/panel`; the software it needs (a browser and a display server)
 * can be installed from here when the Pi has internet.
 */
export function TouchPanel({
  disabled,
  settings,
  onSave,
}: {
  disabled: boolean;
  settings: Settings | null;
  onSave: (patch: Partial<Settings>) => Promise<void>;
}) {
  const { value: status } = usePolling<PanelStatus>("panel", 3000);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [confirmOff, setConfirmOff] = useState(false);
  async function run(task: () => Promise<unknown>) {
    setBusy(true);
    setError("");
    try {
      await task();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }
  if (!settings) return null;
  const line = panelLine(status);
  const install = status?.install ?? null;
  const installing = !!install?.running;
  const missing = status?.state === "no_browser";
  return (
    <section className="panel touch-panel" id="touch-panel">
      <PanelHead
        icon={<IconTouchScreen />}
        title="Touch screen"
        wiki="touch-panel"
      />
      <label className="toggle">
        <input
          type="checkbox"
          checked={settings.panel_enabled}
          disabled={disabled || busy}
          onChange={(e) => {
            const on = e.currentTarget.checked;
            // Switched off here, this screen falls back to the text console.
            if (!on && onPanel) setConfirmOff(true);
            else void run(() => onSave({ panel_enabled: on }));
          }}
        />
        Show the web interface on the touch screen
      </label>
      <p className={`panel-state ${line.tone}`}>
        <i aria-hidden="true" />
        {line.text}
      </p>
      {settings.panel_enabled && status?.panel && (
        <div className="segmented sizes" role="radiogroup" aria-label="Size">
          {PANEL_SIZES.map((s) => (
            <button
              key={s.value}
              type="button"
              role="radio"
              aria-checked={settings.panel_scale === s.value}
              disabled={disabled || busy}
              onClick={() => void run(() => onSave({ panel_scale: s.value }))}
            >
              {s.label}
            </button>
          ))}
        </div>
      )}
      {missing && !installing && (
        <div className="actions">
          <button
            disabled={disabled || busy}
            onClick={() =>
              void run(() =>
                api("panel/install-browser", { method: "POST", headers }),
              )
            }
          >
            <IconDownload /> Install the touch screen software
          </button>
        </div>
      )}
      {missing && !install && (
        <p className="status-line">
          Needs internet on the Pi (Settings → Wi-Fi, join a network) and about{" "}
          {status?.missing?.includes("browser") ? "400" : "20"} MB.
        </p>
      )}
      {install && (
        <p
          className={`status-line${install.ok === false ? " warning-text" : ""}`}
          role="status"
        >
          {install.message}
        </p>
      )}
      {status?.state === "running" && (
        <div className="actions">
          <button
            disabled={disabled || busy}
            onClick={() =>
              void run(() => api("panel/restart", { method: "POST", headers }))
            }
          >
            <IconReconnect /> Restart the touch screen
          </button>
        </div>
      )}
      {status?.error && status.state !== "running" && (
        <p className="status-line warning-text">{status.error}</p>
      )}
      {error && (
        <p role="alert" className="error">
          {error}
        </p>
      )}
      <ConfirmDialog
        open={confirmOff}
        busy={busy}
        title="Switch the touch screen off?"
        body="This screen then shows the Pi's text console. Switch it back on from a phone: Settings → Touch screen."
        confirmLabel="Switch off"
        onCancel={() => setConfirmOff(false)}
        onConfirm={() =>
          void run(async () => {
            await onSave({ panel_enabled: false });
            setConfirmOff(false);
          })
        }
      />
    </section>
  );
}
