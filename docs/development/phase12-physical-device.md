# Phase 12: validation with a physical phone

Date: 2026-12-27

## Environment

- Phone: Xiaomi 23090RA98G, Android 16 (HyperOS), arm64, Wi-Fi. USB was used only
  to install and control the app.
- Computer: Arch Linux x86_64, PipeWire, same Wi-Fi network. The firewall needed
  a rule for UDP 47800.
- The desktop application was driven through WebKitWebDriver, the phone through
  `uiautomator`. Audio was recorded from the virtual microphone (then named `avy_mic_mic`).

"Latency" is the audio buffered on the desktop, not the end-to-end delay.

## Before: protocol v1 (42 s)

Real microphone audio arrived without packet loss, but latency reached 310 ms,
18 buffer underruns occurred, 31 of 2116 recorded blocks were silent and the
session restarted every 5 s.

## After: protocol v2

| Scenario | Result |
| --- | --- |
| Opus, 50 s | 0 lost, no device underrun; latency 119 ms at connection, 66 ms after 8 s |
| PCM, 18 s | 0 lost, 52 ms at the end |
| Opus, 12 min, screen off, app in background | 14 of 71,960 packets lost; median latency 50 ms, 95th percentile 186 ms, maximum 457 ms |
| Relay with 5 % loss and up to 40 ms jitter, 44 s | 203 lost, FEC data available for 191; no interruption; 3 of 3 remote sounds played |
| Key renewal after 10 min | second session, same stream, no additional interruption |
| Session stopped and started on the desktop | phone streaming again within about 1 s |
| Wrong token | rejected; the phone names the possible causes |
| Mute on phone and desktop, remote sound, notification mute and stop | work |
| SIGTERM to the desktop application | virtual microphone removed |

The 12-minute run had 11 interruptions, about 1.7 s of audio in total. They
coincide with the phone's Wi-Fi delaying packets by 100 ms or more. Two builds
ran on the computer at the same time.

The QR code was decoded from a screenshot of the desktop application and passed
to the app as a link. The scanner opens, but scanning with the camera was not
tested because nobody pointed the phone at the screen.

## Local measurements without the phone

- 1 kHz tone at −12 dBFS through the virtual microphone: PCM peak −12.00 dBFS,
  SNR 64.9 dB; Opus peak −11.90 dBFS, SNR 44.3 dB; no gaps.
- Opus used about one sixteenth of the PCM bandwidth for the tone.
- Voice chain: 0.07 ms per 10 ms block.

## Not tested

- End-to-end latency and subjective sound quality with a speaking person.
- Picking files in the *Add sounds* dialog; the import behind it has a unit
  test.
- Installing the packages; other phones and distributions.
