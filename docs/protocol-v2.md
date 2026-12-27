# Protocol v2

UDP protocol between a client (the phone) and a receiver (the desktop).
Reference implementation: `crates/avy-mic-protocol`; Kotlin implementation:
`apps/android/.../AvyProtocol.kt`. Rationale: ADR 0009. Version 1 is retired and
the versions do not interoperate.

All integers are big endian. Peers silently discard anything that is malformed
or fails authentication.

## Common header (6 bytes)

| Offset | Size | Field |
| --- | --- | --- |
| 0 | 4 | Magic `AVYM` |
| 4 | 1 | Version `2` |
| 5 | 1 | Type: 1 HELLO, 2 ACCEPT, 3 AUDIO, 4 CONTROL, 5 SERVER |

## Handshake

Both sides share a 32-byte random token. `HKDF(salt, ikm, info)` is HKDF-SHA256
with 32 bytes of output. All labels are ASCII.

```text
auth_key = HKDF("avy-mic/v2/auth-salt", token, "avy-mic/v2/auth-key")
```

HELLO (client to receiver, 119 bytes):

| Offset | Size | Field |
| --- | --- | --- |
| 0 | 6 | Common header |
| 6 | 16 | Client nonce |
| 22 | 65 | Ephemeral P-256 public key, uncompressed SEC1 |
| 87 | 32 | HMAC-SHA256(auth_key, `avy-mic/v2/hello` ‖ hello_body) |

ACCEPT (receiver to client, 135 bytes):

| Offset | Size | Field |
| --- | --- | --- |
| 0 | 6 | Common header |
| 6 | 16 | Client nonce, echoed |
| 22 | 16 | Receiver nonce |
| 38 | 65 | Ephemeral P-256 public key, uncompressed SEC1 |
| 103 | 32 | HMAC-SHA256(auth_key, `avy-mic/v2/accept` ‖ hello_body ‖ accept_body) |

`hello_body` and `accept_body` are the packets without their tag. Tags are
verified before the public key is used.

```text
ikm        = ECDH x-coordinate (32) ‖ token
transcript = SHA256(hello_body ‖ accept_body)
c2s_key    = HKDF("avy-mic/v2/session-salt", ikm, "avy-mic/v2/client-to-server" ‖ transcript)
s2c_key    = HKDF("avy-mic/v2/session-salt", ikm, "avy-mic/v2/server-to-client" ‖ transcript)
```

The client repeats an unchanged HELLO every 200 ms for up to 3 s. The receiver
answers a repeated HELLO with the cached ACCEPT.

A test vector for the key schedule is part of the Rust and Kotlin unit tests.

## Sealed packets

AUDIO and CONTROL use `c2s_key`, SERVER uses `s2c_key`.

| Offset | Size | Field |
| --- | --- | --- |
| 0 | 6 | Common header |
| 6 | 1 | Kind |
| 7 | 1 | Reserved, `0` |
| 8 | 8 | Sequence, starting at 1 |
| 16 | n | AES-256-GCM ciphertext, n ≤ 1024 |
| 16+n | 16 | GCM tag |

- Additional data: the 16-byte header.
- Nonce: `00 00 00 type` ‖ sequence (8 bytes).
- Every type has its own sequence space and 64-entry replay window, updated only
  after successful decryption. A sequence is never sealed twice with different
  content; retransmissions repeat the identical packet.

### AUDIO

One packet carries 10 ms of 48 kHz mono audio.

| Kind | Payload |
| --- | --- |
| 0 | 480 PCM samples, signed 16-bit little endian (960 bytes) |
| 1 | One Opus packet, normally with in-band FEC for its predecessor |

### CONTROL

The payload is the UTF-8 pad identifier, 1 to 64 bytes (empty for kind 3).

| Kind | Action |
| --- | --- |
| 1 | Play pad |
| 2 | Stop pad |
| 3 | Stop all pads |

The client repeats the packet every 60 ms, at most 15 times in total, until it
is acknowledged. The replay window makes execution happen at most once.

### SERVER

| Kind | Payload | Sent |
| --- | --- | --- |
| 1 STATUS | highest audio sequence (8), recent loss in ‰ (2) | every 500 ms |
| 2 CONTROL_ACK | control sequence (8) | for every CONTROL, including repeats |
| 3 PADS | repeated: id length (1), id, label length (1), label (≤ 48 bytes) | on change and every 2 s |

The client treats 3 s without a valid SERVER packet as a lost connection and
starts a new handshake. STATUS loss controls the strength of the Opus FEC.

## Key renewal

The client performs a new handshake on the same socket every 10 minutes. Both
sides keep using the old keys until the client has the ACCEPT; the receiver
switches when the first packet sealed with the new keys arrives. The audio
sequence continues, so playback is not interrupted.

## Receiver rules

- One client is active at a time. Another address can take over only after the
  active one has been silent for 2 s.
- HELLO packets are rate limited per address before their tag is verified, and
  globally once authenticated.
- A HELLO already accepted from a different address is a replay and is ignored.
