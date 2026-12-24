//! Client-side UDP sender for authenticated audio blocks.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use avy_mic_protocol::{
    ACCEPT_PACKET_LEN, ClientHandshake, FRAMES_PER_BLOCK, MediaSender, SessionToken,
};

use crate::error::StreamError;

/// Authenticated UDP client that performs the hello/accept handshake once and
/// sends fixed audio blocks with increasing sequence numbers.
pub struct StreamSender {
    socket: UdpSocket,
    peer: SocketAddr,
    sender: MediaSender,
    next_sequence: u64,
}

impl StreamSender {
    /// Connects to `peer`, retrying the hello packet every `retry_interval`
    /// until the server accepts or `timeout` expires.
    ///
    /// # Errors
    /// Returns [`StreamError::InvalidConfig`] for zero timeouts or retry
    /// intervals, [`StreamError::Bind`] / [`StreamError::Send`] /
    /// [`StreamError::Receive`] / [`StreamError::Socket`] for socket failures,
    /// [`StreamError::HandshakeTimeout`] when no response arrives,
    /// [`StreamError::Handshake`] when a response fails verification, and
    /// [`StreamError::Protocol`] when the hello cannot be created.
    pub fn connect(
        peer: SocketAddr,
        token: SessionToken,
        timeout: Duration,
        retry_interval: Duration,
    ) -> Result<Self, StreamError> {
        if timeout.is_zero() {
            return Err(StreamError::InvalidConfig {
                reason: "handshake timeout must be non-zero",
            });
        }
        if retry_interval.is_zero() {
            return Err(StreamError::InvalidConfig {
                reason: "handshake retry interval must be non-zero",
            });
        }

        let local_addr = match peer {
            SocketAddr::V4(_) => SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0),
            SocketAddr::V6(_) => SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0),
        };
        let socket = UdpSocket::bind(local_addr).map_err(|source| StreamError::Bind {
            addr: local_addr,
            source,
        })?;

        let handshake =
            ClientHandshake::new(token).map_err(|source| StreamError::Protocol { source })?;
        let hello = handshake
            .hello_packet()
            .map_err(|source| StreamError::Protocol { source })?;

        let deadline = Instant::now() + timeout;
        let mut last_error = None;
        let mut buffer = [0_u8; ACCEPT_PACKET_LEN + 1];

        while Instant::now() < deadline {
            socket
                .send_to(&hello, peer)
                .map_err(|source| StreamError::Send { peer, source })?;
            let attempt_deadline = (Instant::now() + retry_interval).min(deadline);

            loop {
                let now = Instant::now();
                if now >= attempt_deadline {
                    break;
                }
                socket
                    .set_read_timeout(Some(attempt_deadline - now))
                    .map_err(|source| StreamError::Socket { source })?;
                match socket.recv_from(&mut buffer) {
                    Ok((len, source_addr)) => {
                        if source_addr != peer {
                            continue;
                        }
                        match handshake.accept(&buffer[..len]) {
                            Ok(sender) => {
                                return Ok(Self {
                                    socket,
                                    peer,
                                    sender,
                                    next_sequence: 1,
                                });
                            }
                            Err(error) => last_error = Some(error),
                        }
                    }
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::WouldBlock
                                | io::ErrorKind::TimedOut
                                | io::ErrorKind::Interrupted
                        ) =>
                    {
                        break;
                    }
                    Err(source) => return Err(StreamError::Receive { source }),
                }
            }
        }

        Err(match last_error {
            Some(source) => StreamError::Handshake { peer, source },
            None => StreamError::HandshakeTimeout { peer, timeout },
        })
    }

    /// Seals and sends one fixed block, returning the sequence number used.
    ///
    /// # Errors
    /// Returns [`StreamError::Protocol`] when the block cannot be sealed,
    /// [`StreamError::InvalidConfig`] when sequence numbers are exhausted, and
    /// [`StreamError::Send`] when the datagram cannot be sent in full.
    pub fn send_block(&mut self, samples: &[f32; FRAMES_PER_BLOCK]) -> Result<u64, StreamError> {
        let sequence = self.next_sequence;
        let packet = self
            .sender
            .seal_pcm_block(sequence, samples)
            .map_err(|source| StreamError::Protocol { source })?;
        let sent = self
            .socket
            .send_to(&packet, self.peer)
            .map_err(|source| StreamError::Send {
                peer: self.peer,
                source,
            })?;
        if sent != packet.len() {
            return Err(StreamError::Send {
                peer: self.peer,
                source: io::Error::new(io::ErrorKind::WriteZero, "short UDP datagram write"),
            });
        }
        self.next_sequence = sequence.checked_add(1).ok_or(StreamError::InvalidConfig {
            reason: "audio sequence numbers exhausted",
        })?;
        Ok(sequence)
    }

    /// Returns the remote server address.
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
