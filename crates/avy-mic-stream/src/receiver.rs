//! Server-side UDP receiver for authenticated audio blocks.

use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::time::Duration;

use avy_mic_protocol::{
    ControlMessage, FRAMES_PER_BLOCK, MAX_PACKET_LEN, MediaReceiver, PACKET_AUDIO, PACKET_CONTROL,
    PACKET_HELLO, ProtocolError, ReceivedBlock, ServerHandshake, SessionToken, packet_type,
};

use crate::error::StreamError;

/// Runtime counters collected by a [`StreamReceiver`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReceiverStats {
    /// Datagrams received from any address.
    pub datagrams: u64,
    /// Valid hello packets seen (before authentication).
    pub handshake_packets: u64,
    /// Handshakes that authenticated and created a session.
    pub handshakes_accepted: u64,
    /// Hello packets that were malformed or failed authentication.
    pub handshake_failures: u64,
    /// Authenticated audio packets accepted from the active peer.
    pub audio_packets: u64,
    /// Audio frames accepted from authenticated packets.
    pub audio_frames: u64,
    /// Audio packets whose AES-GCM tag did not verify.
    pub auth_failures: u64,
    /// Authenticated packets rejected as duplicates or too old.
    pub replay_dropped: u64,
    /// Datagrams with malformed headers, unknown types or bad lengths.
    pub invalid_packets: u64,
    /// Audio packets received from an address without an active session.
    pub unauthorized_peer_packets: u64,
    /// Authenticated sequence gaps counted as lost blocks.
    pub lost_packets: u64,
    /// Control packets received from the active peer.
    pub control_packets: u64,
    /// Control actions executed (play/stop/stop_all).
    pub control_actions: u64,
    /// Highest sequence number accepted in the active session.
    pub last_sequence: u64,
}

struct ActiveSession {
    peer: SocketAddr,
    receiver: MediaReceiver,
    last_sequence: u64,
}

/// Lock-free-from-audio-callback UDP server that validates a handshake and
/// yields decrypted fixed audio blocks.
pub struct StreamReceiver {
    socket: UdpSocket,
    handshake: ServerHandshake,
    session: Option<ActiveSession>,
    stats: ReceiverStats,
    control_handler: Option<Box<dyn Fn(ControlMessage) + Send + Sync>>,
}

impl StreamReceiver {
    /// Binds the UDP socket and prepares a token-authenticated receiver.
    ///
    /// # Errors
    /// Returns [`StreamError::Bind`] when the socket cannot be bound.
    pub fn bind(addr: SocketAddr, token: SessionToken) -> Result<Self, StreamError> {
        let socket = UdpSocket::bind(addr).map_err(|source| StreamError::Bind { addr, source })?;
        Ok(Self {
            socket,
            handshake: ServerHandshake::new(token),
            session: None,
            stats: ReceiverStats::default(),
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
        self.stats
    }

    /// Returns the address of the currently authenticated peer, if any.
    pub fn active_peer(&self) -> Option<SocketAddr> {
        self.session.as_ref().map(|session| session.peer)
    }

    /// Registers a callback invoked for each valid control message from the
    /// active peer (for example soundboard play/stop triggers).
    pub fn set_control_handler<F>(&mut self, handler: F)
    where
        F: Fn(ControlMessage) + Send + Sync + 'static,
    {
        self.control_handler = Some(Box::new(handler));
    }

    /// Waits up to `timeout` for one datagram and processes it.
    ///
    /// Valid handshake packets only send the accept response and return
    /// `Ok(None)`. An authenticated audio packet returns `Ok(Some(block))`.
    /// Invalid datagrams are counted and dropped without returning an error.
    ///
    /// # Errors
    /// Returns [`StreamError::Receive`] for socket receive failures,
    /// [`StreamError::Socket`] when setting the read timeout fails, and
    /// [`StreamError::Send`] when an accept response cannot be sent.
    pub fn poll(&mut self, timeout: Duration) -> Result<Option<ReceivedBlock>, StreamError> {
        self.socket
            .set_read_timeout(Some(timeout))
            .map_err(|source| StreamError::Socket { source })?;
        let mut buffer = [0_u8; MAX_PACKET_LEN + 1];
        match self.socket.recv_from(&mut buffer) {
            Ok((len, peer)) => self.handle_packet(peer, &buffer[..len]),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) =>
            {
                Ok(None)
            }
            Err(source) => Err(StreamError::Receive { source }),
        }
    }

    fn handle_packet(
        &mut self,
        peer: SocketAddr,
        packet: &[u8],
    ) -> Result<Option<ReceivedBlock>, StreamError> {
        self.stats.datagrams += 1;
        let kind = match packet_type(packet) {
            Ok(kind) => kind,
            Err(_) => {
                self.stats.invalid_packets += 1;
                return Ok(None);
            }
        };

        match kind {
            PACKET_HELLO => {
                self.stats.handshake_packets += 1;
                match self.handshake.accept_hello(packet) {
                    Ok(acceptance) => {
                        let (accept_packet, receiver) = acceptance.into_parts();
                        self.socket
                            .send_to(&accept_packet, peer)
                            .map_err(|source| StreamError::Send { peer, source })?;
                        self.session = Some(ActiveSession {
                            peer,
                            receiver,
                            last_sequence: 0,
                        });
                        self.stats.handshakes_accepted += 1;
                        Ok(None)
                    }
                    Err(_) => {
                        self.stats.handshake_failures += 1;
                        Ok(None)
                    }
                }
            }
            PACKET_AUDIO => {
                let Some(session) = self.session.as_mut() else {
                    self.stats.unauthorized_peer_packets += 1;
                    return Ok(None);
                };
                if session.peer != peer {
                    self.stats.unauthorized_peer_packets += 1;
                    return Ok(None);
                }

                match session.receiver.open_pcm_block(packet) {
                    Ok(block) => {
                        self.stats.audio_packets += 1;
                        self.stats.audio_frames += FRAMES_PER_BLOCK as u64;
                        if block.sequence > session.last_sequence {
                            let expected_next = session.last_sequence.saturating_add(1);
                            self.stats.lost_packets += block.sequence.saturating_sub(expected_next);
                            session.last_sequence = block.sequence;
                        }
                        self.stats.last_sequence = session.last_sequence;
                        Ok(Some(block))
                    }
                    Err(ProtocolError::AuthenticationFailed) => {
                        self.stats.auth_failures += 1;
                        Ok(None)
                    }
                    Err(ProtocolError::ReplayedPacket) => {
                        self.stats.replay_dropped += 1;
                        Ok(None)
                    }
                    Err(_) => {
                        self.stats.invalid_packets += 1;
                        Ok(None)
                    }
                }
            }
            PACKET_CONTROL => {
                let Some(session) = self.session.as_ref() else {
                    self.stats.unauthorized_peer_packets += 1;
                    return Ok(None);
                };
                if session.peer != peer {
                    self.stats.unauthorized_peer_packets += 1;
                    return Ok(None);
                }
                self.stats.control_packets += 1;
                if let Some(message) = ControlMessage::decode(packet) {
                    self.stats.control_actions += 1;
                    if let Some(handler) = &self.control_handler {
                        handler(message);
                    }
                }
                Ok(None)
            }
            _ => {
                self.stats.invalid_packets += 1;
                Ok(None)
            }
        }
    }
}
