import { setMuted, type Status } from "../api.ts";
import { Meter, Panel } from "../controls.tsx";
import { formatLoss } from "../format.ts";

type Run = (action: () => Promise<unknown>) => Promise<void>;

function Stat({ label, value }: { label: string; value: string | number }) {
  return (
    <div className="stat">
      <span className="stat-label">{label}</span>
      <span className="mono">{value}</span>
    </div>
  );
}

export function SessionPanel({ status, run }: { status: Status; run: Run }) {
  const diagnostics = status.diagnostics;
  return (
    <Panel
      title="Microphone"
      action={
        <button
          type="button"
          className={status.muted ? "danger" : "secondary"}
          aria-pressed={status.muted}
          onClick={() => void run(() => setMuted(!status.muted))}
        >
          {status.muted ? "Unmute" : "Mute"}
        </button>
      }
    >
      <Meter label="Voice" dbfs={diagnostics?.voiceDbfs ?? null} />
      <Meter label="Output with sounds" dbfs={diagnostics?.outputDbfs ?? null} />
      {status.virtualMic ? (
        <p className="muted small">
          Choose <strong>avy-mic</strong> as
          the microphone in your call, game or recorder.
        </p>
      ) : null}
      {diagnostics ? (
        <div className="stats-grid">
          <Stat label="Phone" value={diagnostics.peer ?? "none"} />
          <Stat label="Buffer latency" value={`${diagnostics.latencyMs.toFixed(0)} ms`} />
          <Stat label="Network jitter" value={`${diagnostics.jitterMs.toFixed(0)} ms`} />
          <Stat
            label="Packet loss"
            value={formatLoss(diagnostics.lostPackets, diagnostics.audioPackets)}
          />
          <Stat label="Bitrate" value={`${diagnostics.audioKbps.toFixed(0)} kbit/s`} />
          <Stat label="Repaired blocks" value={diagnostics.concealedBlocks} />
          <Stat label="Interruptions" value={diagnostics.interruptions} />
          <Stat label="Rejected packets" value={diagnostics.rejectedPackets} />
          {diagnostics.streamErrors > 0 ? (
            <Stat label="Audio device errors" value={diagnostics.streamErrors} />
          ) : null}
        </div>
      ) : (
        <p className="muted small">Start listening, then connect your phone.</p>
      )}
    </Panel>
  );
}
