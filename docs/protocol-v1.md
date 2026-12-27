# avy-mic protocol v1

> Retired on 2026-12-27 and no longer implemented. See
> [protocol v2](protocol-v2.md).

This document is the wire specification implemented by
`crates/avy-mic-protocol`, `crates/avy-mic-stream` and the Android app
(`apps/android/app/src/main/java/com/avymic/app/AvyProtocol.kt`). It is a
fixed-size binary protocol over UDP with a token-authenticated hello/accept
handshake and AES-256-GCM-encrypted PCM audio datagrams.

## Conventions

- All multi-byte integers are big-endian (network byte order) unless explicitly
  stated as little-endian for PCM sample bytes.
- Ranges are half-open `[start, end)` byte offsets.
- `||` denotes byte concatenation.
- Labels, salts and info strings are ASCII without a trailing NUL byte.
- Protocol version is `1`. Magic bytes are ASCII `AVYM` (`41 56 59 4d`).
- Maximum valid packet length is 994 bytes. Datagrams longer than 994 bytes are
  invalid; the reference receiver reads into a 995-byte buffer to detect
  oversized datagrams.

## Constants

| Name | Value |
| --- | --- |
| Protocol version | `1` |
| Magic | `41 56 59 4d` (`AVYM`) |
| Packet type `HELLO` | `1` |
| Packet type `ACCEPT` | `2` |
| Packet type `AUDIO` | `3` |
| Packet type `CONTROL` | `4` |
| Control action `PLAY` | `1` |
| Control action `STOP` | `2` |
| Control action `STOP_ALL` | `3` |
| Maximum control pad id length | 64 bytes |
| Codec `PCM16` | `0` |
| Token length | 32 bytes (64 hex characters) |
| Client nonce length | 16 bytes |
| Server nonce length | 16 bytes |
| HMAC-SHA256 tag length | 32 bytes |
| AES-GCM tag length | 16 bytes |
| Sample rate | 48000 Hz |
| Frames per audio block | 480 (10 ms) |
| PCM payload length | 960 bytes |
| `HELLO` packet length | 54 bytes |
| `ACCEPT` packet length | 70 bytes |
| `AUDIO` header length | 18 bytes |
| `AUDIO` packet length | 994 bytes |

## Packet layout

### HELLO (client -> server), 54 bytes

| Offset | Size | Field |
| --- | --- | --- |
| 0 | 4 | Magic `AVYM` |
| 4 | 1 | Version `1` |
| 5 | 1 | Type `1` |
| 6 | 16 | Client nonce |
| 22 | 32 | `hello_tag` |

`hello_tag = HMAC-SHA256(auth_key, "avy-mic/v1/hello" || client_nonce)`.

### ACCEPT (server -> client), 70 bytes

| Offset | Size | Field |
| --- | --- | --- |
| 0 | 4 | Magic `AVYM` |
| 4 | 1 | Version `1` |
| 5 | 1 | Type `2` |
| 6 | 16 | Client nonce echoed from `HELLO` |
| 22 | 16 | Server nonce |
| 38 | 32 | `accept_tag` |

`accept_tag = HMAC-SHA256(auth_key, "avy-mic/v1/accept" || client_nonce || server_nonce)`.

### AUDIO (client -> server), 994 bytes

| Offset | Size | Field |
| --- | --- | --- |
| 0 | 4 | Magic `AVYM` |
| 4 | 1 | Version `1` |
| 5 | 1 | Type `3` |
| 6 | 1 | Codec `0` (`PCM16`, mono 48 kHz) |
| 7 | 1 | Reserved, must be `0` |
| 8 | 8 | Sequence number, unsigned big-endian `u64`, non-zero |
| 16 | 2 | Payload length, unsigned big-endian `u16`, must be `960` |
| 18 | 960 | AES-256-GCM ciphertext of the PCM16 block |
| 978 | 16 | AES-256-GCM authentication tag |

- Plaintext is 480 signed 16-bit little-endian samples: sample `i` occupies
  payload bytes `[2*i, 2*i + 2)`.
- The 18-byte header is passed as AES-GCM additional authenticated data (AAD).
- The 12-byte GCM nonce is four zero bytes followed by the 8-byte big-endian
  sequence number: `00 00 00 00 || seq_be8`.
- Sequence numbers start at 1 and increase by 1 for each 10 ms block.
- Encryption uses AES-256-GCM with a 16-byte tag. In JCA terms:
  `AES/GCM/NoPadding` with `GCMParameterSpec(128, nonce)`; the JCA `doFinal`
  output is the 960-byte ciphertext followed by the 16-byte tag.

### CONTROL (client -> server), 9..73 bytes

| Offset | Size | Field |
| --- | --- | --- |
| 0 | 4 | Magic `AVYM` |
| 4 | 1 | Version `1` |
| 5 | 1 | Type `4` |
| 6 | 2 | Pad id length, unsigned big-endian `u16` (`0..=64`) |
| 8 | pad id length | ASCII/UTF-8 pad id bytes |
| 8 + pad id length | 1 | Action (`1` play, `2` stop, `3` stop all) |

- Control packets are an unauthenticated protocol v1 PoC extension. The
  receiver accepts them only from the active session's bound peer address
  (source IP and UDP port), so the client must send them through the same UDP
  socket used for its authenticated audio stream.
- `STOP_ALL` uses an empty pad id. Unknown actions are ignored by the CLI
  handler. `encode` truncates pad ids to 64 bytes; `decode` rejects longer
  declared lengths.

## Key schedule

All derivations use HKDF-SHA256 (extract-then-expand, 32-byte output). The token
is the 32-byte decoded session token.

```text
auth_key           = HKDF-SHA256(
                         salt = "avy-mic/v1/auth-salt",
                         ikm  = token,
                         info = "avy-mic/v1/auth-key",
                         L    = 32)

session_root       = HKDF-SHA256(
                         salt = "avy-mic/v1/session-salt",
                         ikm  = token,
                         info = "avy-mic/v1/session-root" || client_nonce || server_nonce,
                         L    = 32)

client_to_server   = HKDF-SHA256(
                         salt = "avy-mic/v1/direction-salt",
                         ikm  = session_root,
                         info = "avy-mic/v1/client-to-server",
                         L    = 32)
```

Only the client-to-server direction key is defined in v1. A future
server-to-client direction must use a different `info` label and must not reuse
this key. HKDF extract is `PRK = HMAC-SHA256(salt, ikm)`; expand for one
32-byte block is `T(1) = HMAC-SHA256(PRK, info || 0x01)`. The Android
implementation computes these directly with `HmacSHA256` and matches the Rust
`hkdf` crate output.

## Handshake and session lifecycle

1. The client generates a fresh random 16-byte client nonce, derives `auth_key`
   from the token, builds `HELLO` and sends it to the server address. It retries
   the same `HELLO` every retry interval (200 ms in the CLI and Android app)
   until a total timeout (3 s in the CLI and Android app) expires.
2. The server applies receiver-local handshake admission control before HMAC
   verification: per-source-IP and global token buckets; excess hellos are
   counted as `handshake_rate_limited` and dropped without a reply. It then
   validates the `HELLO` length, magic, version, type and HMAC tag in constant
   time. On failure it counts `handshake_failures` and sends no reply. On
   success it checks the accepted-handshake cache: a retransmitted hello from
   the same source address is answered with the cached `ACCEPT` and counted as
   `handshake_retransmits` without replacing the session, while a cached nonce
   from another source address is rejected as `handshake_replays`. For a new
   nonce it generates a fresh random 16-byte server nonce, builds `ACCEPT`,
   derives `client_to_server`, increments `session_epoch`, derives a
   diagnostic `session_id`, installs a receiver session bound to the datagram's
   source address, records the accepted nonce and sends `ACCEPT` back to that
   address.
3. The client validates the `ACCEPT` length, magic, version, type, echoed
   client nonce and HMAC tag in constant time. On success it derives
   `client_to_server` and starts sending `AUDIO` packets with sequence 1.
   Wrong-token handshakes time out on the client.
4. Each side's session uses one media key for its lifetime. Reconnecting
   performs a new handshake with new nonces and a new key. A valid new `HELLO`
   with a client nonce not present in the receiver's accepted-handshake cache
   replaces the previous session.
5. While a session is active, the client may send `CONTROL` packets from the
   session socket. The Android app reconnects automatically with exponential
   backoff (1 s to 5 s) after network or handshake errors until stopped, and
   sends soundboard triggers through the active session socket.

## Receiver validation and replay window

Incoming datagrams are processed in this order:

1. Common header: length >= 6, magic `AVYM`, version `1`. Otherwise count as
   `invalid_packets`.
2. Dispatch by type. Unknown types count as `invalid_packets`.
3. `HELLO`: admission control (per-IP and global token buckets) runs before
   HMAC validation; excess packets count as `handshake_rate_limited`. Length
   must be 54, type must be 1, and the HMAC must verify; failures count as
   `handshake_failures`. Accepted handshakes are cached by client nonce:
   same-address retransmission resends the cached accept without a new session
   (`handshake_retransmits`), another-address replay is dropped
   (`handshake_replays`).
4. `AUDIO`:
   - Requires an active session and a source address equal to the bound peer;
     otherwise count as `unauthorized_peer_packets`.
   - Length must be 994, magic/version/type checked, codec must be `0`,
     reserved must be `0`, payload length must be `960`, sequence must be
     non-zero. Violations count as `invalid_packets`.
   - AES-GCM decryption/authentication over header AAD and ciphertext must
     succeed; failures count as `auth_failures`.
   - Replay window check: the 64-bit window tracks authenticated sequence
     numbers relative to the highest accepted sequence. A new highest sequence
     shifts the window (clearing it if the gap is >= 64) and marks bit 0;
     lower sequences within distance 63 are accepted only if their bit is clear.
     Duplicates, stale sequences and distances >= 64 count as `replay_dropped`.
     The window is updated only after AEAD authentication succeeds.
5. `CONTROL`:
   - Requires an active session and a source address equal to the bound peer;
     otherwise count as `unauthorized_peer_packets`.
   - Length must be at least 9, pad id length must be `0..=64` and match the
     packet length, and magic/version/type must be valid; violations count as
     `invalid_packets`.
   - Valid control packets increment `control_packets`, increment
     `control_actions` and invoke the registered handler. Control packets are
     not encrypted or authenticated beyond the peer address check.
6. Accepted audio blocks are decoded to mono `f32` and delivered to the caller.

`lost_packets` counts sequence gaps above the highest accepted sequence
(`sequence - (last_sequence + 1)`), so reordering can be counted as a loss even
if the missing block arrives later within the replay window.

## Receiver statistics

`StreamReceiver::stats()` exposes counters for the receiver's lifetime:

| Field | Meaning |
| --- | --- |
| `datagrams` | All datagrams read from the UDP socket |
| `handshake_packets` | Datagrams with a valid common header and type `HELLO` |
| `handshakes_accepted` | Authenticated handshakes that created a session |
| `handshake_failures` | Malformed or unauthenticated `HELLO` packets |
| `handshake_rate_limited` | `HELLO` packets dropped by handshake token buckets |
| `handshake_replays` | Valid `HELLO` replays of an accepted nonce from another address |
| `handshake_retransmits` | Same-address retransmissions answered from the accept cache |
| `audio_packets` | Authenticated `AUDIO` packets accepted from the peer |
| `audio_frames` | Frames delivered (`480` per accepted packet) |
| `auth_failures` | Audio packets failing AES-GCM verification |
| `replay_dropped` | Authenticated audio packets rejected by the replay window |
| `invalid_packets` | Malformed headers, lengths, types, codec, reserved fields or control packets |
| `unauthorized_peer_packets` | Audio or control packets without a session or from another address |
| `control_packets` | Control packets accepted from the active peer |
| `control_actions` | Valid control packets dispatched to the handler |
| `lost_packets` | Sequence gaps counted from the highest accepted sequence |
| `last_sequence` | Highest accepted sequence in the active session |
| `session_epoch` | Monotonic count of accepted new sessions (`0` before the first) |
| `session_id` | Diagnostic 16-hex-character identifier of the active session |

## Receiver-local handshake limits and session identity

These mechanisms do not alter the wire format or key schedule:

- `HandshakeLimits` (defaults) bounds `HELLO` work with token buckets per
  source IP (burst 8, 4/s) and globally (burst 64, 16/s), tracking at most 32
  source IPs. The defaults cover the client's 200 ms retry loop within its 3 s
  handshake timeout. Limits are applied before HMAC verification; excess
  packets still count in `handshake_packets` and `handshake_rate_limited`.
- The accepted-handshake cache retains the last 64 accepted handshakes
  (`replay_cache`), mapping client nonce and source address to the exact
  `ACCEPT` packet. Same-address retransmission is idempotent and preserves the
  session; a nonce presented from a different address is a replay and is
  rejected. A fresh client nonce replaces the active session.
- Each newly accepted handshake increments `session_epoch` and sets
  `session_id` to the first 8 bytes of
  `SHA-256("avy-mic/v1/session-id" || client_nonce || server_nonce)`, rendered
  as 16 lowercase hex characters. The identifier is diagnostic only: it is not
  transmitted, authenticated or used in key derivation. `StreamReceiver` also
  exposes `active_session_id()`; `ReceiveSession` resets its jitter buffer when
  `session_epoch` changes.
- `StreamReceiver::bind_with_limits` configures these limits; `bind` uses the
  defaults. Zero limits are rejected with `StreamError::InvalidConfig`.

## CLI and Android defaults

- The `avy-mic` CLI `receive` command binds `127.0.0.1:47800` unless `--listen`
  explicitly names a LAN address; it requires `--token-file`.
- `avy-mic token --out <path>` creates a new file with mode `0600` (on Unix) and
  prints the 64-character lowercase hex token.
- `avy-mic send-test --peer <addr> --token-file <path>` sends a 1 kHz sine tone
  (configurable frequency and dBFS level) in 480-frame blocks at 100 blocks/s.
- The Android app defaults to host `10.0.2.2` and port `47800` (the Android
  emulator alias for the host loopback), captures mono 48 kHz PCM16 with
  `AudioRecord`, performs the handshake in a worker thread and seals each
  480-frame block with JCA AES-GCM. The remote soundboard UI sends `CONTROL`
  packets through that same streaming socket.

## Versioning and future work

Changing any packet layout, label, key derivation step or validation rule
requires a new protocol version. Reserved header bits/fields must remain zero
until defined. Future work includes jitter buffering, Opus or another compressed
codec, rekeying/ephemeral key exchange, authenticated control messages,
handshake cookie challenges, an optional server-to-client audio direction and
platform-independent token permissions. Handshake token buckets, accepted-nonce
replay rejection/retransmission caching and diagnostic session identifiers are
receiver-local hardening added without a wire change.
