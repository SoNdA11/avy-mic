import { useState } from "react";

import {
  importSounds,
  playPad,
  removePad,
  stopAllPads,
  updatePad,
  type Pad,
} from "../api.ts";
import { Panel, Toggle } from "../controls.tsx";

type Run = (action: () => Promise<unknown>) => Promise<void>;

/** The built-in pad has no file and cannot be edited. */
const BEEP_ID = "beep";

function PadEditor({ pad, run, onClose }: { pad: Pad; run: Run; onClose: () => void }) {
  const [draft, setDraft] = useState(pad);
  return (
    <form
      className="pad-editor stack"
      onSubmit={(event) => {
        event.preventDefault();
        void run(() => updatePad(draft)).then(onClose);
      }}
    >
      <label className="field">
        <span>Name</span>
        <input
          value={draft.label}
          maxLength={40}
          required
          onChange={(event) => setDraft({ ...draft, label: event.target.value })}
        />
      </label>
      <label className="field">
        <span>Volume: {Math.round(draft.gain * 100)} %</span>
        <input
          type="range"
          min={0}
          max={2}
          step={0.05}
          value={draft.gain}
          onChange={(event) => setDraft({ ...draft, gain: Number(event.target.value) })}
        />
      </label>
      <Toggle
        label="Repeat until stopped"
        checked={draft.looping}
        onChange={(looping) => setDraft({ ...draft, looping })}
      />
      <div className="actions">
        <button
          type="button"
          className="danger"
          onClick={() => void run(() => removePad(pad.id)).then(onClose)}
        >
          Remove
        </button>
        <button type="button" className="secondary" onClick={onClose}>
          Cancel
        </button>
        <button type="submit" className="primary">
          Save
        </button>
      </div>
    </form>
  );
}

export function SoundboardPanel({ pads, active, run }: { pads: Pad[]; active: boolean; run: Run }) {
  const [editing, setEditing] = useState<string | null>(null);
  const [importing, setImporting] = useState(false);
  const edited = pads.find((pad) => pad.id === editing);
  return (
    <Panel
      title="Soundboard"
      action={
        <button
          type="button"
          className="secondary"
          disabled={importing}
          onClick={() => {
            setImporting(true);
            void run(importSounds).finally(() => setImporting(false));
          }}
        >
          Add sounds…
        </button>
      }
    >
      <div className="pads">
        {pads.map((pad) => (
          <div className="pad" key={pad.id}>
            <button
              type="button"
              className="primary"
              disabled={!active}
              onClick={() => void run(() => playPad(pad.id))}
            >
              {pad.label}
              {pad.looping ? " ↻" : ""}
            </button>
            {pad.id === BEEP_ID ? null : (
              <button
                type="button"
                className="secondary"
                aria-label={`Edit ${pad.label}`}
                onClick={() => setEditing(editing === pad.id ? null : pad.id)}
              >
                Edit
              </button>
            )}
          </div>
        ))}
      </div>
      {edited ? (
        <PadEditor key={edited.id} pad={edited} run={run} onClose={() => setEditing(null)} />
      ) : null}
      <div className="actions">
        <button
          type="button"
          className="secondary"
          disabled={!active}
          onClick={() => void run(stopAllPads)}
        >
          Stop all sounds
        </button>
      </div>
      <p className="muted small">
        {active
          ? "Connected phones show the same buttons."
          : "Sounds can be played while listening."}
      </p>
    </Panel>
  );
}
