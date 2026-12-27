# ADR 0007: Desktop application architecture

- Status: Accepted
- Date: 2026-12-26

## Context

Phase 10 delivers the Linux desktop application for `avy-mic`. The application
must let a user configure and run the authenticated receiver, choose routing
(local monitoring, PipeWire virtual microphone or both), inspect live stream
and playback diagnostics, trigger soundboard pads and browse audio devices. It
must reuse the same engine wiring as the CLI without duplicating receive-session
logic, keep real-time audio callbacks free of allocation, locking or I/O, avoid
`unsafe` in workspace code and keep the dependency set small.

The existing CLI owned the PipeWire virtual-microphone lifecycle and the
receive orchestration. The Android client is the other end of the UDP stream
and needs the same token and protocol as the desktop host.

## Options considered

1. **Duplicate receive orchestration in the desktop backend**: fastest to
   start, but the CLI and desktop would drift on routing, buffering, soundboard
   registration and virtual-microphone cleanup.
2. **Extract a host crate shared by CLI and desktop**: move `Routing`,
   `ReceiveConfig`, `ReceiveSession`, `ReceiveInfo`, `SessionSnapshot`,
   `SoundboardHandle`, `VirtualMic` and `HostError` into `avy-mic-host`. Both
   frontends keep only argument parsing and presentation.
3. **GUI stack: Tauri 2 + React + TypeScript vs. Electron**: Tauri uses the
   system WebKitGTK webview and keeps the backend in Rust, matching the
   workspace and avoiding a bundled Node.js runtime. Electron adds a larger
   runtime and a second process model for an application that only needs a
   local control panel.
4. **Session runtime: dedicated `std` thread vs. async runtime**: the receive
   path is already a blocking `std::net::UdpSocket` with a bounded poll
   interval. A dedicated thread avoids adding `tokio` and keeps the audio and
   streaming code unchanged; Tauri commands are thin wrappers around a
   mutex-protected session manager.
5. **Frontend tests: built-in `node:test` vs. Vitest/Jest**: pure validation
   and formatting helpers can be tested by Node's built-in test runner with
   native TypeScript type stripping. This avoids adding a test runner and DOM
   testing stack for the Phase 10 scope.

## Decision

Use options 2, 3, 4 and 5.

- **Shared host crate**: `crates/avy-mic-host` exposes `Routing`,
  `VirtualMic`/`VirtualMicError`, `SINK_NAME`/`SOURCE_NAME`,
  `SoundboardHandle`, `ReceiveConfig`, `ReceiveInfo`, `SessionSnapshot`,
  `PAD_ID`, `HostError` and `ReceiveSession` with `start`, `step`, `snapshot`,
  `info`, `soundboard` and `virtual_mic_names`. The CLI's former `virtual_mic`
  module was removed; its lifecycle moved into the host crate. `PeakMeter`
  derives `PartialEq` so snapshots can be compared in tests.
- **Desktop backend**: `apps/desktop/src-tauri` is the workspace crate
  `avy-mic-desktop` (library `avy_mic_desktop_lib`, binary
  `avy-mic-desktop`).
  - `SessionManager` owns at most one `RunningSession`. `start` validates the
    request, spawns a thread named `avy-mic-session` and waits on a
    synchronous channel for startup success or a typed error, so startup
    failures surface to the UI without a half-started session.
  - The session thread owns `ReceiveSession`, calls `step(5 ms)` in a loop and
    publishes `SessionSnapshot` plus elapsed time under
    `Arc<Mutex<Option<PublishedSnapshot>>>`. Runtime errors are stored in
    `Arc<Mutex<Option<String>>>` and reported as state `error`.
  - `Drop for RunningSession` sets the stop flag and joins the thread, closing
    playback streams and unloading PipeWire-Pulse modules. `stop` returns the
    manager to idle only after the thread has exited.
  - Tauri commands: `get_status`, `start_session`, `stop_session`,
    `trigger_pad`, `stop_pad`, `stop_all_pads`, `list_hosts`, `list_devices`
    and `generate_token`. Commands that start/stop a session, enumerate devices
    or generate a token are marked `async` so Tauri runs them off the main event
    loop; quick status/soundboard commands stay synchronous. DTOs use camelCase
    JSON; silent dBFS values (`-inf`) are serialized as `null`.
  - The only capability granted to the `main` window is `core:default`; no
    filesystem, shell, HTTP or dialog plugins are added.
  - The session token is generated with the existing OS-backed
    `SessionToken::generate`, passed to the backend in memory, never logged
    or written to disk by the desktop app, and masked by default in the UI.
    It is not persisted between runs; the user must copy it to the Android
    client or paste an existing token.
- **Frontend**: `apps/desktop` uses React 19, TypeScript 5 and Vite 8 with
  `@tauri-apps/api` `invoke` wrappers in `src/api.ts`. `App.tsx` provides the
  session form (listen address, token with show/hide/generate, routing, local
  output device, audio host, ring/prefill blocks), session details, live
  diagnostics polled every 500 ms, a soundboard panel for the registered `pad1`
  ("Beep") pad and an audio-device browser. Pure validation/formatting helpers
  in `src/format.ts` are tested with `node --test`.
- **Dependency and toolchain update**: adding Tauri 2.11.6/tauri-build 2.6.3
  surfaced two high-severity `quick-xml` advisories (via `plist`) and one
  medium `time` advisory in the new transitive tree. The lockfile was updated
  to `quick-xml` 0.42.0, `plist` 1.11.0 and `time` 0.3.55; those versions
  require Rust 1.88, so the workspace MSRV is raised from 1.85 (ADR 0001) to
  1.88. `tauri` and `tauri-build` are declared in `[workspace.dependencies]`.
- **Packaging scope**: `bundle.active` is `false`; Phase 10 builds and runs the
  release binary directly. Installers, code signing and auto-update are out of
  scope.
- **CSP**: `security.csp` remains `null` (Tauri template default). The app
  loads only bundled local assets, renders no user-provided HTML and exposes no
  shell/filesystem plugins. A stricter CSP is follow-up hardening.

## Consequences

- The CLI and desktop share one receive implementation; the Phase 8 CLI
  virtual-microphone behavior is preserved and revalidated after the move.
- The engine still owns all real-time audio paths; the desktop thread only
  polls the UDP receiver and mixes blocks outside audio callbacks. Mutexes are
  confined to non-real-time snapshot publication and manager state.
- The desktop requires Linux WebKitGTK/GTK development libraries at build time,
  Node.js/npm for the frontend, and `pactl` + `pipewire-pulse` at runtime for
  virtual-microphone routing.
- `cargo audit` reports no vulnerabilities, but nine transitive warnings remain
  from the Tauri 2.11.6 tree: unmaintained `chrono`, `proc-macro-error` and
  `unic-*` crates, plus unsound `glib 0.18.5` (RUSTSEC-2024-0429) and `tao
  0.35.3` (RUSTSEC-2026-0717). Patched `tao`/`glib` are not reachable through
  the latest stable Tauri 2.x at the time of implementation; revisiting when
  Tauri/wry update their pins is follow-up work.
- The desktop UI currently exposes one fixed demo pad (`pad1`/`Beep`) and no
  sound library management, settings persistence or theme selection.
- Automated coverage is at the service/helper level (Rust session manager with
  an ignored real-audio end-to-end test, TypeScript validation helpers) plus a
  release build and launch smoke test; the WebView UI was not clicked through
  by an automated GUI driver.
- Linux is the only validated desktop platform; Windows and macOS builds remain
  unvalidated, and Phase 9 (Windows virtual microphone driver) still requires a
  Windows environment.

## 2026-12-27 update

The architecture is unchanged; these points of the decision were replaced:

- The backend owns settings, sound library and token. The webview sends
  intentions only; files are picked in the backend (`tauri-plugin-dialog`), so
  no file system path crosses the boundary. The only capability remains
  `core:default`.
- Settings and imported sounds are stored in the application data directory. The
  token is generated at launch, kept in memory and shown only on request as a QR
  code or text.
- The receiver listens on all interfaces when the user presses *Start listening*
  with *Phones on my network* selected, which is the initial selection. Nothing
  listens before that, and every client still needs the token. The CLI default
  remains loopback.
- A restrictive CSP is active and `deb`/`rpm` bundles are built. Bundles are
  unsigned.
- Stopping the application by window, SIGINT or SIGTERM removes the virtual
  microphone. After a crash the next start removes the leftovers.
