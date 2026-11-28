import { useCallback, useEffect, useState, type ReactNode } from "react";
import { api } from "../api";
import type { HealthReport } from "../types";
import { PanelHead } from "./PanelHead";
import { healthIcon, type HealthIcon } from "../health-icons";
import {
  IconBolt,
  IconChip,
  IconClock,
  IconExpand,
  IconHistory,
  IconPackage,
  IconReconnect,
  IconSdCard,
  IconShield,
  IconStream,
  IconThermometer,
  IconVideos,
  IconWifi,
} from "./icons";

const ICONS: Record<HealthIcon, () => ReactNode> = {
  bolt: IconBolt,
  thermometer: IconThermometer,
  sdcard: IconSdCard,
  expand: IconExpand,
  shield: IconShield,
  history: IconHistory,
  clock: IconClock,
  package: IconPackage,
  video: IconVideos,
  stream: IconStream,
  wifi: IconWifi,
  chip: IconChip,
};

const WORDS = {
  ok: "OK",
  warn: "Check",
  bad: "Problem",
  info: "Note",
} as const;

/**
 * Is the box OK before the drive to the field? One tile per fact the Pi can
 * state for certain, with an icon, a status word with a dot (green, amber,
 * red, grey) and one line. Amber and
 * red only for facts such as under-voltage or a nearly full card.
 */
export function Health() {
  const [report, setReport] = useState<HealthReport | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const load = useCallback(async () => {
    setBusy(true);
    setError("");
    try {
      setReport(await api<HealthReport>("health"));
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not check.");
    } finally {
      setBusy(false);
    }
  }, []);
  useEffect(() => {
    void load();
  }, [load]);
  return (
    <section className="panel health" id="health">
      <PanelHead icon={<IconChip />} title="Pi health" wiki="health" />
      {report && (
        <ul className="health-rows">
          {report.rows.map((r) => {
            const Icon = ICONS[healthIcon(r.id)];
            return (
              <li key={r.id} className={`health-row ${r.level}`}>
                <span className="health-icon" aria-hidden="true">
                  <Icon />
                </span>
                <div>
                  <div className="health-title">
                    <strong>{r.label}</strong>
                    <span className="health-level">
                      <i aria-hidden="true" />
                      {WORDS[r.level]}
                    </span>
                  </div>
                  <p>{r.text}</p>
                </div>
              </li>
            );
          })}
        </ul>
      )}
      {!report && !error && <p role="status">Checking…</p>}
      {error && (
        <p role="alert" className="error">
          {error}
        </p>
      )}
      <div className="actions">
        <button disabled={busy} onClick={() => void load()}>
          <IconReconnect /> {busy ? "Checking…" : "Check again"}
        </button>
      </div>
    </section>
  );
}
