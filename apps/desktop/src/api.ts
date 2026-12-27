import { invoke } from "@tauri-apps/api/core";

export type Routing = "localOnly" | "virtualOnly" | "both";
export type SessionState = "idle" | "waiting" | "streaming" | "failed";
export type VoiceProfile = "natural" | "podcast" | "gaming";

export interface VoiceSettings {
  enabled: boolean;
  profile: VoiceProfile;
  noiseSuppression: boolean;
  autoGain: boolean;
  gainDb: number;
}

export interface Settings {
  network: "lan" | "local";
  port: number;
  routing: Routing;
  output: string | null;
  voice: VoiceSettings;
}

export interface Pad {
  id: string;
  label: string;
  gain: number;
  looping: boolean;
}

export interface Diagnostics {
  elapsedMs: number;
  peer: string | null;
  sessionId: string | null;
  voiceDbfs: number | null;
  outputDbfs: number | null;
  latencyMs: number;
  jitterMs: number;
  audioPackets: number;
  audioKbps: number;
  lostPackets: number;
  concealedBlocks: number;
  interruptions: number;
  rejectedPackets: number;
  streamErrors: number;
}

export interface Status {
  state: SessionState;
  error: string | null;
  listen: string | null;
  virtualMic: string | null;
  muted: boolean;
  diagnostics: Diagnostics | null;
  pads: Pad[];
}

export interface Pairing {
  host: string;
  port: number;
  token: string;
  qrSvg: string | null;
}

export interface OutputDevice {
  id: string;
  name: string;
}

export const getStatus = () => invoke<Status>("get_status");
export const startSession = () => invoke<void>("start_session");
export const stopSession = () => invoke<void>("stop_session");
export const getSettings = () => invoke<Settings>("get_settings");
export const updateSettings = (settings: Settings) =>
  invoke<void>("update_settings", { settings });
export const setMuted = (muted: boolean) => invoke<void>("set_muted", { muted });
export const getPairing = () => invoke<Pairing | null>("get_pairing");
export const renewToken = () => invoke<void>("renew_token");
export const listOutputs = () => invoke<OutputDevice[]>("list_outputs");
export const playPad = (id: string) => invoke<void>("play_pad", { id });
export const stopAllPads = () => invoke<void>("stop_all_pads");
export const importSounds = () => invoke<void>("import_sounds");
export const updatePad = (pad: Pad) => invoke<void>("update_pad", { pad });
export const removePad = (id: string) => invoke<void>("remove_pad", { id });
