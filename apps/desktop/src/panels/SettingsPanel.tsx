import { useEffect, useState } from "react";

import {
  listOutputs,
  type OutputDevice,
  type Routing,
  type Settings,
  type VoiceProfile,
  type VoiceSettings,
} from "../api.ts";
import { Panel, Toggle } from "../controls.tsx";
import { parsePort } from "../format.ts";

interface Props {
  settings: Settings;
  onChange: (settings: Settings) => void;
}

export function VoicePanel({ settings, onChange }: Props) {
  const voice = settings.voice;
  const change = (values: Partial<VoiceSettings>) =>
    onChange({ ...settings, voice: { ...voice, ...values } });
  return (
    <Panel title="Voice">
      <div className="stack">
        <Toggle
          label="Voice processing"
          checked={voice.enabled}
          onChange={(enabled) => change({ enabled })}
        />
        <Toggle
          label="Noise suppression"
          checked={voice.noiseSuppression}
          disabled={!voice.enabled}
          onChange={(noiseSuppression) => change({ noiseSuppression })}
        />
        <Toggle
          label="Automatic loudness"
          checked={voice.autoGain}
          disabled={!voice.enabled}
          onChange={(autoGain) => change({ autoGain })}
        />
        <label className="field">
          <span>Character</span>
          <select
            value={voice.profile}
            disabled={!voice.enabled}
            onChange={(event) => change({ profile: event.target.value as VoiceProfile })}
          >
            <option value="natural">Natural</option>
            <option value="podcast">Podcast</option>
            <option value="gaming">Gaming</option>
          </select>
        </label>
        <label className="field">
          <span>Gain: {voice.gainDb > 0 ? `+${voice.gainDb}` : voice.gainDb} dB</span>
          <input
            type="range"
            min={-24}
            max={24}
            step={1}
            value={voice.gainDb}
            onChange={(event) => change({ gainDb: Number(event.target.value) })}
          />
        </label>
      </div>
    </Panel>
  );
}

export function ConnectionPanel({ settings, onChange, active }: Props & { active: boolean }) {
  const [outputs, setOutputs] = useState<OutputDevice[]>([]);
  const [port, setPort] = useState(String(settings.port));
  const parsedPort = parsePort(port);

  useEffect(() => {
    // Without a list the system default output remains selectable.
    listOutputs()
      .then(setOutputs)
      .catch(() => setOutputs([]));
  }, [active]);

  const missingOutput =
    settings.output !== null && !outputs.some((output) => output.id === settings.output);
  return (
    <Panel title="Connection">
      <fieldset className="stack" disabled={active}>
        <label className="field">
          <span>Send audio to</span>
          <select
            value={settings.routing}
            onChange={(event) => onChange({ ...settings, routing: event.target.value as Routing })}
          >
            <option value="virtualOnly">Virtual microphone</option>
            <option value="both">Virtual microphone and speakers</option>
            <option value="localOnly">Speakers only</option>
          </select>
        </label>
        {settings.routing !== "virtualOnly" ? (
          <label className="field">
            <span>Speakers</span>
            <select
              value={settings.output ?? ""}
              onChange={(event) => onChange({ ...settings, output: event.target.value || null })}
            >
              <option value="">System default</option>
              {missingOutput ? (
                <option value={settings.output ?? ""}>Unavailable device</option>
              ) : null}
              {outputs.map((output) => (
                <option key={output.id} value={output.id}>
                  {output.name}
                </option>
              ))}
            </select>
          </label>
        ) : null}
        <label className="field">
          <span>Accept connections from</span>
          <select
            value={settings.network}
            onChange={(event) =>
              onChange({ ...settings, network: event.target.value as Settings["network"] })
            }
          >
            <option value="lan">Phones on my network</option>
            <option value="local">This computer only</option>
          </select>
        </label>
        <label className="field">
          <span>UDP port</span>
          <input
            inputMode="numeric"
            value={port}
            aria-invalid={parsedPort === null}
            onChange={(event) => {
              setPort(event.target.value);
              const next = parsePort(event.target.value);
              if (next !== null) {
                onChange({ ...settings, port: next });
              }
            }}
          />
        </label>
      </fieldset>
      {active ? <p className="muted small">Stop listening to change these settings.</p> : null}
    </Panel>
  );
}
