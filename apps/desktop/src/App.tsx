import { useCallback, useEffect, useState } from "react";

import {
  getSettings,
  getStatus,
  startSession,
  stopSession,
  updateSettings,
  type Settings,
  type Status,
} from "./api.ts";
import { formatElapsed, stateLabel } from "./format.ts";
import { PairingPanel } from "./panels/PairingPanel.tsx";
import { SessionPanel } from "./panels/SessionPanel.tsx";
import { ConnectionPanel, VoicePanel } from "./panels/SettingsPanel.tsx";
import { SoundboardPanel } from "./panels/SoundboardPanel.tsx";

const POLL_INTERVAL_MS = 150;

export default function App() {
  const [status, setStatus] = useState<Status | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const report = useCallback((problem: unknown) => setError(String(problem)), []);

  const refresh = useCallback(async () => {
    try {
      setStatus(await getStatus());
    } catch (problem) {
      report(problem);
    }
  }, [report]);

  const run = useCallback(
    async (action: () => Promise<unknown>) => {
      setError(null);
      try {
        await action();
      } catch (problem) {
        report(problem);
      }
      await refresh();
    },
    [refresh, report],
  );

  useEffect(() => {
    getSettings().then(setSettings).catch(report);
    void refresh();
    const timer = window.setInterval(() => void refresh(), POLL_INTERVAL_MS);
    return () => window.clearInterval(timer);
  }, [refresh, report]);

  if (!status || !settings) {
    return <main className="app">{error ?? "Loading…"}</main>;
  }

  const active = status.state === "waiting" || status.state === "streaming";
  const changeSettings = (next: Settings) => {
    setSettings(next);
    updateSettings(next).catch(report);
  };
  const toggleSession = async () => {
    setBusy(true);
    await run(active ? stopSession : startSession);
    setBusy(false);
  };
  const message = error ?? status.error;

  return (
    <main className="app">
      <header className="topbar">
        <div>
          <h1>avy-mic</h1>
          <p className="muted small">Your phone as a wireless microphone</p>
        </div>
        <div className="topbar-actions">
          <div className={`status-pill status-${status.state}`} role="status">
            <span className="dot" />
            {stateLabel(status.state)}
            {active && status.diagnostics ? (
              <span className="mono">{formatElapsed(status.diagnostics.elapsedMs)}</span>
            ) : null}
          </div>
          <button
            type="button"
            className={active ? "danger" : "primary"}
            disabled={busy}
            onClick={() => void toggleSession()}
          >
            {active ? "Stop" : "Start listening"}
          </button>
        </div>
      </header>

      {message ? (
        <div className="banner" role="alert">
          {message}
        </div>
      ) : null}

      <div className="layout">
        <div className="column">
          <SessionPanel status={status} run={run} />
          <SoundboardPanel pads={status.pads} active={active} run={run} />
        </div>
        <div className="column">
          <PairingPanel settings={settings} active={active} onError={report} />
          <VoicePanel settings={settings} onChange={changeSettings} />
          <ConnectionPanel settings={settings} onChange={changeSettings} active={active} />
        </div>
      </div>
    </main>
  );
}
