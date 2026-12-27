//! Server-side UDP session: handshake, audio, control and return channel.

use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use avy_mic_protocol::{
    ControlMessage, FRAMES_PER_BLOCK, MAX_PACKET_LEN, Opened, PACKET_AUDIO, PACKET_CONTROL,
    PACKET_HELLO, PACKET_SERVER, PadInfo, ProtocolError, SecureChannel, ServerHandshake,
    ServerMessage, SessionId, SessionToken, packet_type,
};

use crate::error::StreamError;
use crate::handshake_guard::{CachedHello, HandshakeGuard, HandshakeLimits};
use crate::is_transient;

/// Silence after which another device may take over the session.
const TAKEOVER_IDLE: Duration = Duration::from_secs(2);
/// Silence after which the peer is reported as disconnected.
const PEER_TIMEOUT: Duration = Duration::from_secs(3);
const STATUS_INTERVAL: Duration = Duration::from_millis(500);
const PADS_INTERVAL: Duration = Duration::from_secs(2);
/// Unconfirmed handshakes kept until their first authentic packet arrives.
const MAX_PENDING: usize = 4;
/// Largest sequence jump that still counts as the same stream after a rekey.
const MAX_REKEY_GAP: u64 = 500;

/// One authenticated, still-encoded 10 ms audio block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioPacket {
    /// Sender sequence number.
    pub sequence: u64,
    /// Protocol codec identifier.
    pub codec: u8,
    /// Encoded payload.
    pub payload: Vec<u8>,
}

/// Runtime counters collected by a [`StreamReceiver`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReceiverStats {
    /// Datagrams received from any address.
    pub datagrams: u64,
    /// Hello packets seen (before authentication).
    pub handshake_packets: u64,
    /// Handshakes that authenticated and were answered.
    pub handshakes_accepted: u64,
    /// Hello packets that were malformed or failed authentication.
    pub handshake_failures: u64,
    /// Hello packets dropped by the handshake rate limiter.
    pub handshake_rate_limited: u64,
    /// Hello packets whose nonce was already accepted from another address.
    pub handshake_replays: u64,
    /// Hello retransmissions answered with the cached accept packet.
    pub handshake_retransmits: u64,
    /// Authentic hello packets ignored because another device is streaming.
    pub handshake_busy: u64,
    /// Authenticated audio packets accepted from the active peer.
    pub audio_packets: u64,
    /// Audio frames contained in the accepted packets.
    pub audio_frames: u64,
    /// Encrypted audio payload bytes accepted.
    pub audio_bytes: u64,
    /// Packets from a session peer whose tag did not verify.
    pub auth_failures: u64,
    /// Authentic audio packets rejected as duplicates or too old.
    pub replay_dropped: u64,
    /// Datagrams with malformed headers, unknown types or bad payloads.
    pub invalid_packets: u64,
    /// Sealed packets from an address without a session.
    pub unauthorized_peer_packets: u64,
    /// Audio packets missing in the sequence; late arrivals are subtracted.
    pub lost_packets: u64,
    /// Control messages executed.
    pub control_actions: u64,
    /// Outgoing datagrams the operating system refused.
    pub send_failures: u64,
    /// Highest audio sequence of the active session.
    pub last_sequence: u64,
    /// Count of established sessions, including rekeyed ones.
    pub session_epoch: u64,
    /// Count of unrelated audio streams; unchanged by seamless rekeying.
    pub stream_epoch: u64,
    /// Diagnostic identifier of the active session, if any.
    pub session_id: Option<SessionId>,
    /// Address of the connected peer, if it is still sending.
    pub peer: Option<SocketAddr>,
}

/// Loss accounting for one continuous audio stream.
#[derive(Debug, Clone, Copy, Default)]
struct SequenceTracker {
    highest: u64,
    received: u64,
}

impl SequenceTracker {
    /// Records a sequence and returns the change of the loss counter.
    fn record(&mut self, sequence: u64) -> i64 {
        if sequence > self.highest {
            let distance = sequence - self.highest;
            self.received = if distance >= 64 {
                0
            } else {
                self.received << distance
            };
            self.received |= 1;
            let first = self.highest == 0;
            self.highest = sequence;
            return if first { 0 } else { distance as i64 - 1 };
        }
        let distance = self.highest - sequence;
        if distance < 64 && self.received & (1 << distance) == 0 {
            self.received |= 1 << distance;
            return -1;
        }
        0
    }
}

struct Session {
    peer: SocketAddr,
    channel: SecureChannel,
    id: SessionId,
    last_heard: Instant,
    server_sequence: u64,
    next_status: Instant,
    next_pads: Instant,
}

/// UDP server that authenticates one client at a time and yields its audio.
///
/// A handshake alone never disturbs a running session: the new keys only take
/// effect once an authentic packet sealed with them arrives. Replayed hello
/// packets are therefore harmless, and clients can rekey without a gap.
pub struct StreamReceiver {
    socket: UdpSocket,
    handshake: ServerHandshake,
    guard: HandshakeGuard,
    active: Option<Session>,
    pending: Vec<Session>,
    tracker: SequenceTracker,
    stats: ReceiverStats,
    reported: (u64, u64),
    pads: Vec<PadInfo>,
    control_handler: Option<Box<dyn Fn(ControlMessage) + Send>>,
}

impl StreamReceiver {
    /// Binds the UDP socket with the default [`HandshakeLimits`].
    ///
    /// # Errors
    /// Returns [`StreamError::Bind`] when the socket cannot be bound.
    pub fn bind(addr: SocketAddr, token: SessionToken) -> Result<Self, StreamError> {
        Self::bind_with_limits(addr, token, HandshakeLimits::default())
    }

    /// Binds the UDP socket with explicit handshake anti-abuse limits.
    ///
    /// # Errors
    /// Returns [`StreamError::InvalidConfig`] when a limit is zero,
    /// [`StreamError::Bind`] when the socket cannot be bound and
    /// [`StreamError::Protocol`] when the token key cannot be derived.
    pub fn bind_with_limits(
        addr: SocketAddr,
        token: SessionToken,
        limits: HandshakeLimits,
    ) -> Result<Self, StreamError> {
        limits
            .validate()
            .map_err(|reason| StreamError::InvalidConfig { reason })?;
        let handshake =
            ServerHandshake::new(token).map_err(|source| StreamError::Protocol { source })?;
        let socket = UdpSocket::bind(addr).map_err(|source| StreamError::Bind { addr, source })?;
        Ok(Self {
            socket,
            handshake,
            guard: HandshakeGuard::new(limits, Instant::now()),
            active: None,
            pending: Vec::new(),
            tracker: SequenceTracker::default(),
            stats: ReceiverStats::default(),
            reported: (0, 0),
            pads: Vec::new(),
            control_handler: None,
        })
    }

    /// Returns the bound local address.
    ///
    /// # Errors
    /// Returns [`StreamError::Socket`] when the address cannot be queried.
    pub fn local_addr(&self) -> Result<SocketAddr, StreamError> {
        self.socket
            .local_addr()
            .map_err(|source| StreamError::Socket { source })
    }

    /// Returns a copy of the receiver counters.
    pub fn stats(&self) -> ReceiverStats {
        let peer = self
            .active
            .as_ref()
            .filter(|session| session.last_heard.elapsed() < PEER_TIMEOUT)
            .map(|session| session.peer);
        ReceiverStats { peer, ..self.stats }
    }

    /// Registers a callback for authentic control messages. Retransmitted
    /// messages are acknowledged again but delivered only once.
    pub fn set_control_handler<F>(&mut self, handler: F)
    where
        F: Fn(ControlMessage) + Send + 'static,
    {
        self.control_handler = Some(Box::new(handler));
    }

    /// Replaces the pad list advertised to the client.
    pub fn set_pads(&mut self, pads: Vec<PadInfo>) {
        self.pads = pads;
        if let Some(session) = &mut self.active {
            session.next_pads = Instant::now();
        }
    }

    /// Waits up to `timeout` for one datagram and processes it.
    ///
    /// Returns an audio packet when one was accepted. Invalid datagrams are
    /// counted and dropped, and failures to answer a peer are counted without
    /// ending the session, because networks may come back.
    ///
    /// # Errors
    /// Returns [`StreamError::Receive`] or [`StreamError::Socket`] for
    /// persistent socket failures.
    pub fn poll(&mut self, timeout: Duration) -> Result<Option<AudioPacket>, StreamError> {
        self.send_periodic(Instant::now());
        self.socket
            .set_read_timeout(Some(timeout.max(Duration::from_millis(1))))
            .map_err(|source| StreamError::Socket { source })?;
        let mut buffer = [0_u8; MAX_PACKET_LEN + 1];
        match self.socket.recv_from(&mut buffer) {
            Ok((len, peer)) => Ok(self.handle_packet(peer, &buffer[..len])),
            Err(error) if is_transient(&error) => Ok(None),
            Err(source) => Err(StreamError::Receive { source }),
        }
    }

    fn handle_packet(&mut self, peer: SocketAddr, packet: &[u8]) -> Option<AudioPacket> {
        self.stats.datagrams += 1;
        let now = Instant::now();
        match packet_type(packet) {
            Ok(PACKET_HELLO) => {
                self.handle_hello(peer, packet, now);
                None
            }
            Ok(PACKET_AUDIO | PACKET_CONTROL) => self.handle_sealed(peer, packet, now),
            _ => {
                self.stats.invalid_packets += 1;
                None
            }
        }
    }

    fn handle_hello(&mut self, peer: SocketAddr, packet: &[u8], now: Instant) {
        self.stats.handshake_packets += 1;
        if !self.guard.allow_peer(peer, now) {
            self.stats.handshake_rate_limited += 1;
            return;
        }
        let Ok(client_nonce) = self.handshake.verify_hello(packet) else {
            self.stats.handshake_failures += 1;
            return;
        };
        match self.guard.cached(&client_nonce, peer) {
            Some(CachedHello::Retransmit { accept_packet }) => {
                self.stats.handshake_retransmits += 1;
                self.send(peer, &accept_packet);
                return;
            }
            Some(CachedHello::Replay) => {
                self.stats.handshake_replays += 1;
                return;
            }
            None => {}
        }
        if self.active.as_ref().is_some_and(|session| {
            session.peer.ip() != peer.ip() && now.duration_since(session.last_heard) < TAKEOVER_IDLE
        }) {
            self.stats.handshake_busy += 1;
            return;
        }
        if !self.guard.allow_global(now) {
            self.stats.handshake_rate_limited += 1;
            return;
        }
        let Ok(acceptance) = self.handshake.accept_hello(packet) else {
            self.stats.handshake_failures += 1;
            return;
        };
        self.guard
            .record(client_nonce, peer, acceptance.accept_packet);
        if self.pending.len() == MAX_PENDING {
            self.pending.remove(0);
        }
        self.pending.push(Session {
            peer,
            channel: acceptance.channel,
            id: acceptance.session_id,
            last_heard: now,
            server_sequence: 0,
            next_status: now,
            next_pads: now,
        });
        self.stats.handshakes_accepted += 1;
        self.send(peer, &acceptance.accept_packet);
    }

    fn handle_sealed(
        &mut self,
        peer: SocketAddr,
        packet: &[u8],
        now: Instant,
    ) -> Option<AudioPacket> {
        let mut known_peer = false;
        let mut result = None;
        if let Some(session) = self.active.as_mut().filter(|session| session.peer == peer) {
            known_peer = true;
            result = Some(session.channel.open(packet));
        }
        if !matches!(
            result,
            Some(Ok(_) | Err(ProtocolError::ReplayedPacket { .. }))
        ) {
            // Newest first: only the latest handshake is normally in use.
            for index in (0..self.pending.len()).rev() {
                if self.pending[index].peer != peer {
                    continue;
                }
                known_peer = true;
                let opened = self.pending[index].channel.open(packet);
                if let Ok(opened) = opened {
                    self.promote(index, &opened);
                    result = Some(Ok(opened));
                    break;
                }
                result.get_or_insert(opened);
            }
        }
        if !known_peer {
            self.stats.unauthorized_peer_packets += 1;
            return None;
        }
        if let (Some(Ok(_)), Some(session)) = (&result, &mut self.active) {
            session.last_heard = now;
        }
        match result? {
            Ok(opened) if opened.packet_type == PACKET_AUDIO => {
                self.stats.audio_packets += 1;
                self.stats.audio_frames += FRAMES_PER_BLOCK as u64;
                self.stats.audio_bytes += opened.payload.len() as u64;
                let change = self.tracker.record(opened.sequence);
                self.stats.lost_packets = self.stats.lost_packets.saturating_add_signed(change);
                self.stats.last_sequence = self.tracker.highest;
                Some(AudioPacket {
                    sequence: opened.sequence,
                    codec: opened.kind,
                    payload: opened.payload,
                })
            }
            Ok(opened) => {
                match ControlMessage::decode(opened.kind, &opened.payload) {
                    Ok(message) => {
                        self.stats.control_actions += 1;
                        if let Some(handler) = &self.control_handler {
                            handler(message);
                        }
                    }
                    Err(_) => self.stats.invalid_packets += 1,
                }
                // Malformed messages are acknowledged too: retrying is useless.
                self.send_server_message(&ServerMessage::ControlAck {
                    sequence: opened.sequence,
                });
                None
            }
            Err(ProtocolError::ReplayedPacket { sequence }) => {
                if packet[5] == PACKET_CONTROL {
                    self.send_server_message(&ServerMessage::ControlAck { sequence });
                } else {
                    self.stats.replay_dropped += 1;
                }
                None
            }
            Err(ProtocolError::AuthenticationFailed) => {
                self.stats.auth_failures += 1;
                None
            }
            Err(_) => {
                self.stats.invalid_packets += 1;
                None
            }
        }
    }

    /// Makes a confirmed handshake the active session.
    fn promote(&mut self, index: usize, first: &Opened) {
        let session = self.pending.remove(index);
        let same_peer = self
            .active
            .as_ref()
            .is_some_and(|active| active.peer == session.peer);
        let continues = first.packet_type == PACKET_CONTROL
            || (first.sequence > self.tracker.highest
                && first.sequence - self.tracker.highest <= MAX_REKEY_GAP);
        if !(same_peer && continues) {
            self.tracker = SequenceTracker::default();
            self.stats.stream_epoch += 1;
        }
        self.stats.session_epoch += 1;
        self.stats.session_id = Some(session.id);
        self.active = Some(session);
    }

    fn send_periodic(&mut self, now: Instant) {
        let Some(session) = &mut self.active else {
            return;
        };
        if now.duration_since(session.last_heard) >= PEER_TIMEOUT {
            return;
        }
        let status_due = now >= session.next_status;
        let pads_due = now >= session.next_pads;
        if status_due {
            session.next_status = now + STATUS_INTERVAL;
        }
        if pads_due {
            session.next_pads = now + PADS_INTERVAL;
        }
        if status_due {
            let totals = (self.stats.audio_packets, self.stats.lost_packets);
            let received = totals.0 - self.reported.0;
            let lost = totals.1.saturating_sub(self.reported.1);
            self.reported = totals;
            let loss = (lost * 1_000).checked_div(received + lost).unwrap_or(0);
            self.send_server_message(&ServerMessage::Status {
                highest_sequence: self.tracker.highest,
                loss_permille: loss as u16,
            });
        }
        if pads_due {
            let message = ServerMessage::Pads(self.pads.clone());
            self.send_server_message(&message);
        }
    }

    fn send_server_message(&mut self, message: &ServerMessage) {
        let Some(session) = &mut self.active else {
            return;
        };
        session.server_sequence += 1;
        let (kind, payload) = message.encode();
        let peer = session.peer;
        match session
            .channel
            .seal(PACKET_SERVER, kind, session.server_sequence, &payload)
        {
            Ok(packet) => self.send(peer, &packet),
            Err(_) => self.stats.send_failures += 1,
        }
    }

    fn send(&mut self, peer: SocketAddr, packet: &[u8]) {
        if self.socket.send_to(packet, peer).is_err() {
            self.stats.send_failures += 1;
        }
    }
}
