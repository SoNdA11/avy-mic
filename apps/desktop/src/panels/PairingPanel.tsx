import { useCallback, useEffect, useState } from "react";

import { getPairing, renewToken, type Pairing, type Settings } from "../api.ts";
import { Panel } from "../controls.tsx";

export function PairingPanel({
  settings,
  active,
  onError,
}: {
  settings: Settings;
  active: boolean;
  onError: (error: unknown) => void;
}) {
  const [pairing, setPairing] = useState<Pairing | null>(null);
  const [revealed, setRevealed] = useState(false);

  const refresh = useCallback(() => {
    getPairing().then(setPairing).catch(onError);
  }, [onError]);

  // The address may change together with the network while the app is open.
  useEffect(refresh, [refresh, settings.network, settings.port, active]);

  if (settings.network === "local") {
    return null;
  }
  return (
    <Panel
      title="Connect your phone"
      action={
        <button
          type="button"
          className="secondary"
          disabled={active}
          title="Phones paired before must scan the new code"
          onClick={() => {
            renewToken().then(refresh).catch(onError);
          }}
        >
          New code
        </button>
      }
    >
      {pairing ? (
        <div className="pairing">
          {revealed && pairing.qrSvg ? (
            <img
              className="qr"
              src={`data:image/svg+xml;utf8,${encodeURIComponent(pairing.qrSvg)}`}
              alt="Pairing code"
            />
          ) : null}
          <div className="stack">
            <p className="small">
              In the avy-mic Android app tap <strong>Scan pairing code</strong>. Anyone who sees
              the code can connect as your microphone.
            </p>
            <button type="button" className="primary" onClick={() => setRevealed(!revealed)}>
              {revealed ? "Hide code" : "Show code"}
            </button>
            {revealed ? (
              <dl className="details">
                <dt>Address</dt>
                <dd className="mono">{pairing.host}</dd>
                <dt>Port</dt>
                <dd className="mono">{pairing.port}</dd>
                <dt>Token</dt>
                <dd className="mono token">{pairing.token}</dd>
              </dl>
            ) : null}
            <p className="muted small">
              If the phone finds no desktop, allow incoming UDP port {pairing.port} in the firewall
              of this computer.
            </p>
          </div>
        </div>
      ) : (
        <p className="muted small">This computer is not connected to a network.</p>
      )}
    </Panel>
  );
}
