# Phase 10 desktop application validation

Date: 2026-12-26

## Environment

- Host: Linux 7.3.10-arch1-1 x86_64, GNOME on Wayland (`XDG_SESSION_TYPE=wayland`,
  `XDG_CURRENT_DESKTOP=GNOME`), PipeWire 1.6.12 with `pipewire-pulse` and
  `pactl`.
- Rust: stable 1.90.0 (`rustfmt`, `clippy`), MSRV check toolchain 1.88.0,
  cargo-audit 0.23.0.
- Frontend: Node v22.24.0, npm 10.9.9, React 19.3.1, Vite 8.4.6, TypeScript
  5.9.3, `@tauri-apps/api` 2.13.0, `@tauri-apps/cli` 2.13.1.
- Backend: Tauri 2.11.6, tauri-build 2.6.3, `avy-mic-host` 0.1.0.
- Audio output used for real-audio tests:
  `pipewire:alsa_output.platform-snd_aloop.0.analog-stereo`.

## Implemented scope

- Shared host crate `crates/avy-mic-host`: `Routing`, `VirtualMic` (moved from
  the CLI), `SoundboardHandle`, `ReceiveConfig`, `ReceiveInfo`,
  `SessionSnapshot`, `PAD_ID`, `HostError` and `ReceiveSession`. The CLI
  `receive`/`send-test`/`soundboard-play` paths now drive this crate.
- Desktop backend `apps/desktop/src-tauri` (`avy-mic-desktop`): `SessionManager`
  and `DesktopState`, a dedicated `avy-mic-session` thread polling the receiver
  every 5 ms, snapshot publication via shared state, runtime error capture,
  thread join and PipeWire module cleanup on stop/drop, and Tauri commands
  `get_status`, `start_session`, `stop_session`, `trigger_pad`, `stop_pad`,
  `stop_all_pads`, `list_hosts`, `list_devices`, `generate_token`.
- Desktop frontend `apps/desktop`: React/TypeScript UI for session
  configuration, token show/hide/generate, routing and device selection, live
  diagnostics, soundboard pad actions and audio-device browsing; status polling
  every 500 ms.
- Dependency audit remediation: lockfile updated to `quick-xml` 0.42.0
  (`plist` 1.11.0) and `time` 0.3.55, resolving RUSTSEC-2026-0194,
  RUSTSEC-2026-0195 and RUSTSEC-2026-0009; workspace MSRV raised to 1.88.

## Automated checks

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Passed (exit 0) |
| `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings` | Passed (exit 0) |
| `cargo test --workspace --all-features --locked` | 73 passed, 0 failed, 1 ignored |
| `cargo +1.88.0 check --workspace --all-targets --locked` | Passed (exit 0) |
| `cargo audit` | Exit 0, 524 crate dependencies scanned against 1691 advisories, no vulnerabilities, 9 allowed warnings |
| `cd apps/desktop && npm ci` | Passed: 31 packages installed, 0 vulnerabilities reported |
| `cd apps/desktop && npm run typecheck` | Passed (exit 0) |
| `cd apps/desktop && npm test` | 5 passed, 0 failed (`node --test src/format.test.ts`) |
| `cd apps/desktop && npm run build` | Passed: `dist/index.html` 0.39 kB, CSS 5.63 kB (gzip 1.87 kB), JS 231.60 kB (gzip 72.01 kB) |
| `cargo build --release -p avy-mic-desktop --locked` | Passed (exit 0; final incremental rebuild 15.06 s); `target/release/avy-mic-desktop` 11,324,144 bytes |

Rust test breakdown: `avy-mic-audio` 6, `avy-mic-core` 11, `avy-mic-audio-io`
18, `avy-mic-host` 6, `avy-mic-desktop` 5 passed + 1 ignored, `avy-mic-mixer`
3, `avy-mic-protocol` 14, `avy-mic-soundboard` 4, `avy-mic-stream` 4,
`avy-mic-voice` 2. The four CLI routing/`pactl` tests moved to
`avy-mic-host`, plus two host session/validation tests.

### Desktop end-to-end (real audio output)

```sh
AVY_MIC_E2E_OUTPUT=pipewire:alsa_output.platform-snd_aloop.0.analog-stereo \
  cargo test -p avy-mic-desktop --locked -- --ignored --nocapture
```

Observed: `session_runs_through_manager_with_real_audio` passed (1 passed,
0 failed, 1.34 s). The test starts `SessionManager` on an ephemeral loopback
UDP port, sends 80 authenticated 10 ms blocks of a 1 kHz sine at 0.25
amplitude through `StreamSender`, and verifies: status `running`, listen
address reported, 1 accepted handshake with 0 handshake/auth/replay/lost
failures, at least 80 received audio packets, played frames > 0 on the loopback
sink, non-silent local meter, soundboard trigger/stop/stop-all commands, and
`stop` returning to `idle` with no session info/snapshot.

### GUI launch smoke test

`timeout 8s ./target/release/avy-mic-desktop` under the GNOME/Wayland session
produced exit code 124 (the event loop stayed alive for the full timeout) with
empty stdout/stderr. A second launch kept the main process plus sandboxed
`bwrap`, `WebKitNetworkProcess` and `WebKitWebProcess` children alive and
terminated cleanly on SIGTERM with no log output. The UI was not clicked
through by an automated GUI driver.

### CLI revalidation after host extraction

After moving receive orchestration and `VirtualMic` into `avy-mic-host`, the
CLI virtual-microphone path was re-run on the local PipeWire loopback: a
150-block 1 kHz `-12 dBFS` `send-test` stream to `receive --virtual-mic` with a
`pw-cat` capture from `avy_mic_mic` ended with `hello=1 accepted=1
audio_pkts=150 frames=72000`, peak `0.251190` (`-12.00 dBFS`),
`pushed=72000 dropped=0 stream_errors=0`, and the Pulse modules were removed on
shutdown.

## Security audit notes

Initial audit after adding Tauri reported:

- `quick-xml` 0.38.4: RUSTSEC-2026-0194 and RUSTSEC-2026-0195 (high).
- `time` 0.3.45: RUSTSEC-2026-0009 (medium).

Updating the lockfile resolved all three vulnerabilities. Remaining warnings
(exit code still 0) are transitive to the latest stable Tauri 2.11.6 tree:
unmaintained `chrono` 0.4.46, `proc-macro-error` 1.0.4 and six `unic-*` 0.9.0
crates; unsound `glib` 0.18.5 (RUSTSEC-2024-0429) and `tao` 0.35.3
(RUSTSEC-2026-0717). Patched `tao`/`glib` versions are not reachable from
Tauri 2.11.6/tauri-runtime-wry 2.11.4/wry 0.55.1 at this time.

## Limitations

- No desktop installer/bundle (`bundle.active = false`); the release binary is
  run directly. Signing and auto-update are not implemented.
- `security.csp` is `null` (template default); the app loads only bundled local
  assets and grants only `core:default` capability permissions.
- The frontend is covered by helper unit tests, typecheck and build; Rust
  service tests cover session lifecycle, validation and real-audio E2E. The
  Tauri command handlers and UI were not exercised by an automated WebView
  driver.
- The soundboard exposes the single demo pad `pad1` ("Beep"); no sound library
  management or settings persistence exists yet.
- The session token lives only in memory; it is not saved to disk by the
  desktop app, so it must be copied to the Android client or pasted again after
  restarting the app.
- Virtual microphone routing requires `pactl` and a running `pipewire-pulse`;
  latency through the null sink/remap source remains unmeasured.
- Linux is the only validated desktop platform. `.github/workflows/ci.yml`
  defines Rust, audit, Android and desktop jobs with the required Linux
  packages, but GitHub Actions has not been executed yet.
