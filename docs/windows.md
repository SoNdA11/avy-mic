# Windows port: starting point

Read `AGENTS.md` and `docs/PROJECT_CONTEXT.md` first. The Android app and
protocol v2 need no change; only the desktop side has to be ported.

## State

Nothing has been built on Windows. On Linux, `cargo check --target
x86_64-pc-windows-gnu` succeeds for `avy-mic-audio`, `-core`, `-mixer`,
`-protocol`, `-soundboard`, `-stream` and `-voice`. The remaining crates need
native C libraries or system APIs and were not checked.

| Area | Expected work |
| --- | --- |
| `avy-mic-audio-io` | CPAL uses WASAPI. The `pipewire` feature of the workspace dependency and PipeWire-specific host selection must become Linux-only. Shared mode may offer only the mixer rate; the engine requires 48 kHz. |
| `avy-mic-codec` | Bundled libopus: needs CMake and the MSVC build tools. |
| `avy-mic-host` | `virtual_mic.rs` runs `pactl` and reads `/proc`. Put it behind `cfg(target_os = "linux")` and give Windows its own implementation. |
| `apps/desktop` | `icons/icon.ico` and `tauri.windows.conf.json` (NSIS) are prepared. Default routing on Windows is already *Speakers only*; the virtual microphone options must be hidden or adapted. |
| Firewall | Windows asks on first use; UDP 47800 must be allowed for private networks. |
| `token --out` | File permissions are restricted on Unix only. |

## Virtual microphone

Windows has no user-mode equivalent of the PipeWire modules. Options:

1. **Existing virtual cable** such as VB-CABLE, installed by the user. avy-mic
   plays into *CABLE Input*; applications record from *CABLE Output*. With the
   current routing this only means selecting the output device. Check its
   license before bundling it.
2. **Own driver** (WDK, WaveRT, for example derived from Microsoft's SYSVAD
   sample). It must be signed through Microsoft with an EV certificate before
   ordinary computers load it.

Recommendation: deliver option 1 first, with detection of the cable in the
interface, and decide on option 2 in an ADR afterwards.

## Setup

1. Rust 1.90 (MSVC toolchain; the version CI uses, newer Clippy versions report
   additional lints), Visual Studio Build Tools with *Desktop development
   with C++*, CMake, LLVM, Node.js 22+. WebView2 is part of Windows 11.
2. `cd apps/desktop`, `npm ci`, `npm run build`.
3. `cargo test -p avy-mic-protocol -p avy-mic-stream`, then extend to the other
   crates as they are ported.
4. `npx tauri build`.

## Acceptance criteria

- The existing test suite passes on Windows, and Linux still builds.
- A physical phone pairs by QR code and streams for ten minutes.
- Discord or a recorder receives the voice and the soundboard.
- The installer works on a computer without development tools.
- CI gets a Windows job.
