import type { ReactNode } from "react";

import { formatDbfs, meterPercent } from "./format.ts";

export function Panel({
  title,
  action,
  children,
}: {
  title: string;
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section className="panel">
      <div className="panel-heading">
        <h2>{title}</h2>
        {action}
      </div>
      {children}
    </section>
  );
}

export function Meter({ label, dbfs }: { label: string; dbfs: number | null }) {
  return (
    <div className="meter">
      <div className="meter-header">
        <span>{label}</span>
        <span className="mono">{formatDbfs(dbfs)}</span>
      </div>
      <div className="meter-track">
        <div className="meter-fill" style={{ width: `${meterPercent(dbfs)}%` }} />
      </div>
    </div>
  );
}

export function Toggle({
  label,
  checked,
  disabled = false,
  onChange,
}: {
  label: string;
  checked: boolean;
  disabled?: boolean;
  onChange: (checked: boolean) => void;
}) {
  return (
    <label className="toggle">
      <input
        type="checkbox"
        checked={checked}
        disabled={disabled}
        onChange={(event) => onChange(event.target.checked)}
      />
      <span>{label}</span>
    </label>
  );
}
