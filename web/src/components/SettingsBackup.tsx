import { useRef, useState } from "react";
import { api, headers } from "../api";
import type { Settings } from "../types";
import { IconDownload, IconUpload } from "./icons";

/**
 * Keep the settings before flashing a new image, or move them to another Pi.
 * An import goes through the same tolerant reading as an update does: what
 * does not fit comes back as a short list and the default is used for it.
 */
export function SettingsBackup({
  disabled,
  onImported,
}: {
  disabled: boolean;
  onImported: (settings: Settings) => void;
}) {
  const input = useRef<HTMLInputElement>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [done, setDone] = useState<string[] | null>(null);
  async function pick(file: File | undefined) {
    if (!file) return;
    setError("");
    setDone(null);
    if (file.size > 64 * 1024) {
      setError("That file is too big to be a settings file.");
      return;
    }
    setBusy(true);
    try {
      const result = await api<{ warnings: string[] }>("settings/import", {
        method: "POST",
        headers,
        body: await file.text(),
      });
      onImported(await api<Settings>("settings"));
      setDone(result.warnings ?? []);
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not import.");
    } finally {
      setBusy(false);
      if (input.current) input.current.value = "";
    }
  }
  return (
    <>
      <div className="actions">
        <a className="button" href="/api/settings/export" download>
          <IconDownload /> Export settings
        </a>
        <button
          type="button"
          disabled={disabled || busy}
          onClick={() => input.current?.click()}
        >
          <IconUpload /> {busy ? "Importing…" : "Import settings"}
        </button>
        <input
          ref={input}
          type="file"
          accept=".json,application/json"
          hidden
          onChange={(e) => void pick(e.currentTarget.files?.[0])}
        />
      </div>
      {error && (
        <p role="alert" className="error">
          {error}
        </p>
      )}
      {done && (
        <div role="status" className="status-line">
          <p>
            {done.length === 0
              ? "Settings imported."
              : "Settings imported. Not everything fitted:"}
          </p>
          {done.length > 0 && (
            <ul>
              {done.map((w) => (
                <li key={w}>{w}</li>
              ))}
            </ul>
          )}
        </div>
      )}
    </>
  );
}
