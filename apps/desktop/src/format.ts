import type { SessionState } from "./api.ts";

const METER_FLOOR_DB = -60;

export function stateLabel(state: SessionState): string {
  switch (state) {
    case "idle":
      return "Stopped";
    case "waiting":
      return "Waiting for phone";
    case "streaming":
      return "Streaming";
    case "failed":
      return "Failed";
  }
}

export function formatDbfs(value: number | null): string {
  return value === null ? "silent" : `${value.toFixed(0)} dB`;
}

export function meterPercent(value: number | null): number {
  if (value === null) {
    return 0;
  }
  return Math.min(100, Math.max(0, (1 - value / METER_FLOOR_DB) * 100));
}

export function formatElapsed(ms: number): string {
  const total = Math.floor(ms / 1000);
  const pad = (value: number) => String(value).padStart(2, "0");
  const hours = Math.floor(total / 3600);
  const rest = `${pad(Math.floor(total / 60) % 60)}:${pad(total % 60)}`;
  return hours > 0 ? `${hours}:${rest}` : rest;
}

export function formatLoss(lost: number, received: number): string {
  const total = lost + received;
  return `${total === 0 ? "0.0" : ((lost / total) * 100).toFixed(1)} %`;
}

/** Returns the port, or null when the text is not a valid UDP port. */
export function parsePort(text: string): number | null {
  const port = /^\d{1,5}$/.test(text.trim()) ? Number(text) : 0;
  return port >= 1 && port <= 65535 ? port : null;
}
