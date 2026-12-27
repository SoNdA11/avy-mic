//! Client-side UDP session used by development tools and tests.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use avy_mic_protocol::{
    ClientHandshake, ControlMessage, MAX_PACKET_LEN, PACKET_ACCEPT, PACKET_AUDIO, PACKET_CONTROL,
    SecureChannel, ServerMessage, SessionToken, packet_type,
};

use crate::error::StreamError;
use crate::is_transient;

const CONTROL_RETRY: Duration = Duration::from_millis(60);
const CONTROL_ATTEMPTS: u32 = 15;

struct Outstanding {
    sequence: u64,
    packet: Vec<u8>,
    next_send: Instant,
    attempts: u32,
}

/// Authenticated UDP client that streams encoded audio blocks.
pub struct StreamSender {
    socket: UdpSocket,
    peer: SocketAddr,
    token: SessionToken,
    channel: SecureChannel,
    rekey: Option<ClientHandshake>,
    next_audio: u64,
    next_control: u64,
    outstanding: Vec<Outstanding>,
    last_heard: Instant,
}

impl StreamSender {
    /// Connects to `peer`, retrying the hello packet every `retry_interval`
    /// until the server accepts or `timeout` expires.
    ///
    /// # Errors
    /// Returns [`StreamError::InvalidConfig`] for zero durations,
    /// [`StreamError::HandshakeTimeout`] when no response arrives,
    /// [`StreamError::Handshake`] when only invalid responses arrive and the
    /// remaining variants for socket or key generation failures.
    pub fn connect(
        peer: SocketAddr,
        token: SessionToken,
        timeout: Duration,
        retry_interval: Duration,
    ) -> Result<Self, StreamError> {
        if timeout.is_zero() || retry_interval.is_zero() {
            return Err(StreamError::InvalidConfig {
                reason: "handshake timeout and retry interval must be non-zero",
            });
        }
        let addr = match peer {
            SocketAddr::V4(_) => SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0),
            SocketAddr::V6(_) => SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0),
        };
        let socket = UdpSocket::bind(addr).map_err(|source| StreamError::Bind { addr, source })?;
        let handshake = ClientHandshake::new(token.clone())
            .map_err(|source| StreamError::Protocol { source })?;

        let deadline = Instant::now() + timeout;
        let mut last_error = None;
        while Instant::now() < deadline {
            send(&socket, peer, handshake.hello_packet())?;
            let attempt_end = (Instant::now() + retry_interval).min(deadline);
            while let Some(remaining) = attempt_end
                .checked_duration_since(Instant::now())
                .filter(|remaining| !remaining.is_zero())
            {
                let Some(packet) = receive(&socket, peer, remaining)? else {
                    continue;
                };
                match handshake.accept(&packet) {
                    Ok(channel) => {
                        return Ok(Self {
                            socket,
                            peer,
                            token,
                            channel,
                            rekey: None,
                            next_audio: 1,
                            next_control: 1,
                            outstanding: Vec::new(),
                            last_heard: Instant::now(),
                        });
                    }
                    Err(error) => last_error = Some(error),
                }
            }
        }
        Err(match last_error {
            Some(source) => StreamError::Handshake { peer, source },
            None => StreamError::HandshakeTimeout { peer, timeout },
        })
    }

    /// Seals and sends one encoded block, returning its sequence number.
    ///
    /// # Errors
    /// Returns [`StreamError::Protocol`] when the block cannot be sealed and
    /// [`StreamError::Send`] when the datagram cannot be sent.
    pub fn send_audio(&mut self, codec: u8, payload: &[u8]) -> Result<u64, StreamError> {
        let sequence = self.next_audio;
        let packet = self
            .channel
            .seal(PACKET_AUDIO, codec, sequence, payload)
            .map_err(|source| StreamError::Protocol { source })?;
        self.next_audio += 1;
        send(&self.socket, self.peer, &packet)?;
        Ok(sequence)
    }

    /// Consumes a sequence number without sending it, simulating packet loss.
    pub fn skip_audio(&mut self) {
        self.next_audio += 1;
    }

    /// Sends a control message and keeps retransmitting it from [`Self::poll`]
    /// until it is acknowledged. Returns its control sequence.
    ///
    /// # Errors
    /// Returns [`StreamError::Protocol`] for an invalid message and
    /// [`StreamError::Send`] when the datagram cannot be sent.
    pub fn send_control(&mut self, message: &ControlMessage) -> Result<u64, StreamError> {
        let sequence = self.next_control;
        let packet = message
            .encode()
            .and_then(|(kind, payload)| self.channel.seal(PACKET_CONTROL, kind, sequence, &payload))
            .map_err(|source| StreamError::Protocol { source })?;
        self.next_control += 1;
        send(&self.socket, self.peer, &packet)?;
        self.outstanding.push(Outstanding {
            sequence,
            packet,
            next_send: Instant::now() + CONTROL_RETRY,
            attempts: 1,
        });
        Ok(sequence)
    }

    /// Starts replacing the session keys. The old keys stay in use until the
    /// server's answer is processed by [`Self::poll`].
    ///
    /// # Errors
    /// Returns [`StreamError::Protocol`] when no key can be generated and
    /// [`StreamError::Send`] when the datagram cannot be sent.
    pub fn begin_rekey(&mut self) -> Result<(), StreamError> {
        let handshake = ClientHandshake::new(self.token.clone())
            .map_err(|source| StreamError::Protocol { source })?;
        send(&self.socket, self.peer, handshake.hello_packet())?;
        self.rekey = Some(handshake);
        Ok(())
    }

    /// Whether a rekey is still waiting for the server.
    pub fn is_rekeying(&self) -> bool {
        self.rekey.is_some()
    }

    /// Waits up to `timeout` for one server message and retransmits overdue
    /// control packets.
    ///
    /// # Errors
    /// Returns [`StreamError::Receive`], [`StreamError::Send`] or
    /// [`StreamError::Socket`] for socket failures.
    pub fn poll(&mut self, timeout: Duration) -> Result<Option<ServerMessage>, StreamError> {
        let now = Instant::now();
        for control in &mut self.outstanding {
            if now >= control.next_send {
                send(&self.socket, self.peer, &control.packet)?;
                control.next_send = now + CONTROL_RETRY;
                control.attempts += 1;
            }
        }
        self.outstanding
            .retain(|control| control.attempts < CONTROL_ATTEMPTS);

        let Some(packet) = receive(&self.socket, self.peer, timeout)? else {
            return Ok(None);
        };
        if packet_type(&packet) == Ok(PACKET_ACCEPT) {
            if let Some(channel) = self
                .rekey
                .as_ref()
                .and_then(|handshake| handshake.accept(&packet).ok())
            {
                self.channel = channel;
                self.rekey = None;
                // Old packets cannot be opened with the new keys.
                self.outstanding.clear();
            }
            return Ok(None);
        }
        let Ok(opened) = self.channel.open(&packet) else {
            return Ok(None);
        };
        self.last_heard = now;
        let message = ServerMessage::decode(opened.kind, &opened.payload).ok();
        if let Some(ServerMessage::ControlAck { sequence }) = message {
            self.outstanding
                .retain(|control| control.sequence != sequence);
        }
        Ok(message)
    }

    /// Number of control messages not yet acknowledged.
    pub fn outstanding_controls(&self) -> usize {
        self.outstanding.len()
    }

    /// Time since the server last proved to be alive.
    pub fn silence(&self) -> Duration {
        self.last_heard.elapsed()
    }

    /// Returns the server address.
    pub fn peer(&self) -> SocketAddr {
        self.peer
    }

    /// Returns the local socket address.
    ///
    /// # Errors
    /// Returns [`StreamError::Socket`] when the address cannot be queried.
    pub fn local_addr(&self) -> Result<SocketAddr, StreamError> {
        self.socket
            .local_addr()
            .map_err(|source| StreamError::Socket { source })
    }
}

fn send(socket: &UdpSocket, peer: SocketAddr, packet: &[u8]) -> Result<(), StreamError> {
    socket
        .send_to(packet, peer)
        .map(|_| ())
        .map_err(|source| StreamError::Send { peer, source })
}

fn receive(
    socket: &UdpSocket,
    peer: SocketAddr,
    timeout: Duration,
) -> Result<Option<Vec<u8>>, StreamError> {
    socket
        .set_read_timeout(Some(timeout.max(Duration::from_millis(1))))
        .map_err(|source| StreamError::Socket { source })?;
    let mut buffer = [0_u8; MAX_PACKET_LEN + 1];
    match socket.recv_from(&mut buffer) {
        Ok((len, from)) if from == peer => Ok(Some(buffer[..len].to_vec())),
        Ok(_) => Ok(None),
        Err(error) if is_transient(&error) => Ok(None),
        Err(source) => Err(StreamError::Receive { source }),
    }
}
