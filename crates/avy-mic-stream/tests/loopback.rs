//! Loopback tests for the handshake, audio, control and return channels.

use std::net::UdpSocket;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use avy_mic_protocol::{
    ACCEPT_PACKET_LEN, CODEC_OPUS, CODEC_PCM16, ClientHandshake, ControlAction, ControlMessage,
    PACKET_AUDIO, PadInfo, SecureChannel, ServerMessage, SessionToken,
};
use avy_mic_stream::{
    AudioPacket, HandshakeLimits, ReceiverStats, StreamError, StreamReceiver, StreamSender,
};

const POLL: Duration = Duration::from_millis(500);

fn token() -> SessionToken {
    SessionToken::from_bytes([7; 32])
}

fn receiver() -> StreamReceiver {
    StreamReceiver::bind("127.0.0.1:0".parse().unwrap(), token()).unwrap()
}

fn connect(receiver: &mut StreamReceiver) -> StreamSender {
    let addr = receiver.local_addr().unwrap();
    std::thread::scope(|scope| {
        let client = scope.spawn(move || {
            StreamSender::connect(addr, token(), POLL, Duration::from_millis(50)).unwrap()
        });
        while !client.is_finished() {
            receiver.poll(Duration::from_millis(5)).unwrap();
        }
        client.join().unwrap()
    })
}

fn next_audio(receiver: &mut StreamReceiver) -> AudioPacket {
    receiver.poll(POLL).unwrap().expect("audio packet arrives")
}

/// Raw client that controls individual datagrams.
struct RawClient {
    socket: UdpSocket,
    handshake: ClientHandshake,
}

impl RawClient {
    fn new() -> Self {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket
            .set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        Self {
            socket,
            handshake: ClientHandshake::new(token()).unwrap(),
        }
    }

    fn hello(&self, receiver: &mut StreamReceiver) -> Option<Vec<u8>> {
        let addr = receiver.local_addr().unwrap();
        self.socket
            .send_to(self.handshake.hello_packet(), addr)
            .unwrap();
        receiver.poll(POLL).unwrap();
        let mut buffer = [0; 2048];
        let len = self.socket.recv(&mut buffer).ok()?;
        assert_eq!(len, ACCEPT_PACKET_LEN);
        Some(buffer[..len].to_vec())
    }

    fn open(&self, receiver: &mut StreamReceiver) -> SecureChannel {
        let accept = self.hello(receiver).expect("server accepts");
        self.handshake.accept(&accept).unwrap()
    }

    fn audio(&self, receiver: &StreamReceiver, channel: &SecureChannel, sequence: u64) {
        let packet = channel
            .seal(PACKET_AUDIO, CODEC_PCM16, sequence, &[1, 2])
            .unwrap();
        self.socket
            .send_to(&packet, receiver.local_addr().unwrap())
            .unwrap();
    }
}

#[test]
fn audio_flows_and_counters_match() {
    let mut receiver = receiver();
    let mut sender = connect(&mut receiver);
    assert_eq!(sender.send_audio(CODEC_OPUS, b"one").unwrap(), 1);
    assert_eq!(sender.send_audio(CODEC_PCM16, b"two").unwrap(), 2);
    let first = next_audio(&mut receiver);
    assert_eq!((first.sequence, first.codec), (1, CODEC_OPUS));
    assert_eq!(first.payload, b"one");
    assert_eq!(next_audio(&mut receiver).payload, b"two");
    let stats = receiver.stats();
    assert_eq!(stats.handshakes_accepted, 1);
    assert_eq!(stats.audio_packets, 2);
    assert_eq!(stats.audio_bytes, 6);
    assert_eq!(stats.lost_packets, 0);
    assert_eq!((stats.session_epoch, stats.stream_epoch), (1, 1));
    assert_eq!(
        stats.peer.unwrap().port(),
        sender.local_addr().unwrap().port()
    );
}

#[test]
fn wrong_token_never_gets_an_answer() {
    let mut receiver = receiver();
    let addr = receiver.local_addr().unwrap();
    let client = std::thread::spawn(move || {
        StreamSender::connect(
            addr,
            SessionToken::from_bytes([8; 32]),
            Duration::from_millis(150),
            Duration::from_millis(50),
        )
        .err()
    });
    while !client.is_finished() {
        receiver.poll(Duration::from_millis(5)).unwrap();
    }
    assert!(matches!(
        client.join().unwrap(),
        Some(StreamError::HandshakeTimeout { .. })
    ));
    assert!(receiver.stats().handshake_failures >= 1);
    assert_eq!(receiver.stats().handshakes_accepted, 0);
}

#[test]
fn control_is_delivered_once_acknowledged_and_requires_the_session() {
    let mut receiver = receiver();
    let (events, received) = mpsc::channel();
    receiver.set_control_handler(move |message| events.send(message).unwrap());
    receiver.set_pads(vec![PadInfo {
        id: "a".into(),
        label: "Aplauso".into(),
    }]);
    let mut sender = connect(&mut receiver);
    let play = ControlMessage {
        action: ControlAction::Play,
        pad_id: "a".into(),
    };
    sender.send_control(&play).unwrap();
    // Force a retransmission before the server answers the first copy.
    std::thread::sleep(Duration::from_millis(80));
    sender.poll(Duration::from_millis(1)).unwrap();
    receiver.poll(POLL).unwrap();
    receiver.poll(POLL).unwrap();
    assert_eq!(received.try_iter().collect::<Vec<_>>(), [play]);
    assert_eq!(receiver.stats().control_actions, 1);

    let mut pads = None;
    let deadline = Instant::now() + POLL;
    while (pads.is_none() || sender.outstanding_controls() > 0) && Instant::now() < deadline {
        receiver.poll(Duration::from_millis(1)).unwrap();
        if let Some(ServerMessage::Pads(list)) = sender.poll(Duration::from_millis(5)).unwrap() {
            pads = Some(list);
        }
    }
    assert_eq!(sender.outstanding_controls(), 0);
    assert_eq!(pads.unwrap()[0].label, "Aplauso");

    // Forged and foreign control packets never reach the handler.
    let foreign = UdpSocket::bind("127.0.0.1:0").unwrap();
    let mut forged = b"AVYM\x02\x04\x03\x00".to_vec();
    forged.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 9]);
    forged.extend_from_slice(&[0; 16]);
    foreign
        .send_to(&forged, receiver.local_addr().unwrap())
        .unwrap();
    receiver.poll(POLL).unwrap();
    assert_eq!(receiver.stats().unauthorized_peer_packets, 1);
    assert!(received.try_recv().is_err());
}

#[test]
fn reordering_is_not_counted_as_loss_and_duplicates_are_dropped() {
    let mut receiver = receiver();
    let client = RawClient::new();
    let channel = client.open(&mut receiver);
    for sequence in [1, 3, 2, 5, 6] {
        client.audio(&receiver, &channel, sequence);
        assert_eq!(next_audio(&mut receiver).sequence, sequence);
    }
    assert_eq!(receiver.stats().lost_packets, 1);
    client.audio(&receiver, &channel, 2);
    assert_eq!(receiver.poll(POLL).unwrap(), None);
    assert_eq!(receiver.stats().replay_dropped, 1);
}

#[test]
fn repeated_hello_is_idempotent_and_replays_are_harmless() {
    let mut receiver = receiver();
    let client = RawClient::new();
    let first = client.hello(&mut receiver).unwrap();
    assert_eq!(client.hello(&mut receiver).unwrap(), first);
    let channel = client.handshake.accept(&first).unwrap();
    client.audio(&receiver, &channel, 1);
    next_audio(&mut receiver);

    // An attacker replays the captured hello from another port, and from the
    // same address after the cache would have forgotten it.
    let attacker = UdpSocket::bind("127.0.0.1:0").unwrap();
    attacker
        .send_to(
            client.handshake.hello_packet(),
            receiver.local_addr().unwrap(),
        )
        .unwrap();
    receiver.poll(POLL).unwrap();
    let stats = receiver.stats();
    assert_eq!(stats.handshake_retransmits, 1);
    assert_eq!(stats.handshake_replays, 1);
    assert_eq!(stats.session_epoch, 1);
    client.audio(&receiver, &channel, 2);
    assert_eq!(next_audio(&mut receiver).sequence, 2);
}

#[test]
fn unconfirmed_handshake_does_not_disturb_the_active_session() {
    let mut receiver = receiver();
    let first = RawClient::new();
    let first_channel = first.open(&mut receiver);
    first.audio(&receiver, &first_channel, 1);
    next_audio(&mut receiver);

    let second = RawClient::new();
    let second_channel = second.open(&mut receiver);
    first.audio(&receiver, &first_channel, 2);
    assert_eq!(next_audio(&mut receiver).sequence, 2);
    assert_eq!(receiver.stats().session_epoch, 1);

    // The first authentic packet of the new session takes over.
    second.audio(&receiver, &second_channel, 1);
    assert_eq!(next_audio(&mut receiver).sequence, 1);
    let stats = receiver.stats();
    assert_eq!((stats.session_epoch, stats.stream_epoch), (2, 2));
    first.audio(&receiver, &first_channel, 3);
    assert_eq!(receiver.poll(POLL).unwrap(), None);
    assert_eq!(receiver.stats().unauthorized_peer_packets, 1);
}

#[test]
fn rekey_continues_the_same_stream() {
    let mut receiver = receiver();
    let mut sender = connect(&mut receiver);
    sender.send_audio(CODEC_PCM16, b"a").unwrap();
    next_audio(&mut receiver);
    let id = receiver.stats().session_id;

    sender.begin_rekey().unwrap();
    sender.send_audio(CODEC_PCM16, b"b").unwrap();
    assert_eq!(receiver.poll(POLL).unwrap(), None);
    assert_eq!(next_audio(&mut receiver).payload, b"b");
    let deadline = Instant::now() + POLL;
    while sender.is_rekeying() && Instant::now() < deadline {
        sender.poll(Duration::from_millis(20)).unwrap();
    }
    assert!(!sender.is_rekeying());
    sender.send_audio(CODEC_PCM16, b"c").unwrap();
    assert_eq!(next_audio(&mut receiver).sequence, 3);
    let stats = receiver.stats();
    assert_eq!((stats.session_epoch, stats.stream_epoch), (2, 1));
    assert_eq!(stats.lost_packets, 0);
    assert_eq!(stats.auth_failures, 0);
    assert_ne!(stats.session_id, id);
}

#[test]
fn server_reports_liveness_and_loss() {
    let mut receiver = receiver();
    let mut sender = connect(&mut receiver);
    sender.send_audio(CODEC_PCM16, b"a").unwrap();
    sender.skip_audio();
    sender.skip_audio();
    sender.send_audio(CODEC_PCM16, b"b").unwrap();
    next_audio(&mut receiver);
    next_audio(&mut receiver);
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut reported = None;
    while reported.is_none() && Instant::now() < deadline {
        sender.send_audio(CODEC_PCM16, b"c").unwrap();
        receiver.poll(Duration::from_millis(5)).unwrap();
        if let Some(ServerMessage::Status { loss_permille, .. }) =
            sender.poll(Duration::from_millis(5)).unwrap()
            && loss_permille > 0
        {
            reported = Some(loss_permille);
        }
    }
    assert!(reported.is_some());
    assert!(sender.silence() < Duration::from_millis(100));
}

#[test]
fn handshake_floods_are_limited() {
    let limits = HandshakeLimits {
        per_peer_burst: 2,
        per_peer_per_second: 1,
        ..HandshakeLimits::default()
    };
    let addr = "127.0.0.1:0".parse().unwrap();
    let mut receiver = StreamReceiver::bind_with_limits(addr, token(), limits).unwrap();
    for _ in 0..5 {
        RawClient::new().hello(&mut receiver);
    }
    let stats = receiver.stats();
    assert_eq!(stats.handshakes_accepted, 2);
    assert_eq!(stats.handshake_rate_limited, 3);
    let invalid = HandshakeLimits {
        global_burst: 0,
        ..limits
    };
    assert!(matches!(
        StreamReceiver::bind_with_limits(addr, token(), invalid),
        Err(StreamError::InvalidConfig { .. })
    ));
}

#[test]
fn idle_socket_and_garbage_are_tolerated() {
    let mut receiver = receiver();
    assert_eq!(receiver.poll(Duration::from_millis(5)).unwrap(), None);
    assert_eq!(receiver.stats(), ReceiverStats::default());
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    for packet in [&b""[..], b"AVYM", b"AVYM\x01\x03junk", b"AVYM\x02\x09junk"] {
        socket
            .send_to(packet, receiver.local_addr().unwrap())
            .unwrap();
        assert_eq!(receiver.poll(POLL).unwrap(), None);
    }
    assert_eq!(receiver.stats().invalid_packets, 4);
}
