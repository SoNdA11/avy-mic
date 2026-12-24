//! Loopback tests for UDP handshake, audio delivery and rejection counters.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use avy_mic_protocol::{FRAMES_PER_BLOCK, SessionToken};
use avy_mic_stream::{ReceiverStats, StreamError, StreamReceiver, StreamSender};

fn token(byte: u8) -> SessionToken {
    SessionToken::from_bytes([byte; 32])
}

fn approx(actual: f32, expected: f32) -> bool {
    (actual - expected).abs() < 2e-4
}

#[test]
fn handshake_and_audio_blocks_flow_over_loopback() {
    let token = token(7);
    let receiver = StreamReceiver::bind("127.0.0.1:0".parse().unwrap(), token.clone()).unwrap();
    let addr = receiver.local_addr().unwrap();

    let server = thread::spawn(move || {
        let mut receiver = receiver;
        let mut blocks = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(2);
        while blocks.len() < 2 && Instant::now() < deadline {
            if let Some(block) = receiver.poll(Duration::from_millis(5)).unwrap() {
                blocks.push(block);
            }
        }
        (blocks, receiver.stats())
    });

    let mut sender = StreamSender::connect(
        addr,
        token,
        Duration::from_millis(500),
        Duration::from_millis(20),
    )
    .unwrap();
    assert_eq!(sender.peer(), addr);
    let mut first = [0.0_f32; FRAMES_PER_BLOCK];
    for (index, sample) in first.iter_mut().enumerate() {
        *sample = if index % 2 == 0 { 0.25 } else { -0.5 };
    }
    let second = [0.125_f32; FRAMES_PER_BLOCK];
    assert_eq!(sender.send_block(&first).unwrap(), 1);
    assert_eq!(sender.send_block(&second).unwrap(), 2);

    let (blocks, stats) = server.join().unwrap();
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks[0].sequence, 1);
    assert_eq!(blocks[1].sequence, 2);
    assert!(approx(blocks[0].samples[0], 0.25));
    assert!(approx(blocks[0].samples[1], -0.5));
    assert!(approx(blocks[1].samples[479], 0.125));
    assert_eq!(
        stats,
        ReceiverStats {
            datagrams: 3,
            handshake_packets: 1,
            handshakes_accepted: 1,
            handshake_failures: 0,
            audio_packets: 2,
            audio_frames: 960,
            auth_failures: 0,
            replay_dropped: 0,
            invalid_packets: 0,
            unauthorized_peer_packets: 0,
            lost_packets: 0,
            last_sequence: 2,
            control_packets: 0,
            control_actions: 0,
        }
    );
}

#[test]
fn receiver_rejects_wrong_token_and_client_times_out() {
    let receiver = StreamReceiver::bind("127.0.0.1:0".parse().unwrap(), token(1)).unwrap();
    let addr = receiver.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let server_stop = Arc::clone(&stop);

    let server = thread::spawn(move || {
        let mut receiver = receiver;
        let deadline = Instant::now() + Duration::from_secs(2);
        while !server_stop.load(Ordering::Relaxed) && Instant::now() < deadline {
            let _ = receiver.poll(Duration::from_millis(5)).unwrap();
        }
        receiver.stats()
    });

    let result = StreamSender::connect(
        addr,
        token(2),
        Duration::from_millis(120),
        Duration::from_millis(20),
    );
    let error = result.err().expect("wrong token must not connect");
    assert!(matches!(
        error,
        StreamError::HandshakeTimeout { peer, .. } if peer == addr
    ));
    stop.store(true, Ordering::Relaxed);
    let stats = server.join().unwrap();
    assert!(stats.handshake_failures >= 1);
    assert_eq!(stats.handshakes_accepted, 0);
    assert_eq!(stats.audio_packets, 0);
}

#[test]
fn poll_returns_none_on_idle_socket() {
    let mut receiver = StreamReceiver::bind("127.0.0.1:0".parse().unwrap(), token(3)).unwrap();
    let started = Instant::now();
    assert_eq!(receiver.poll(Duration::from_millis(20)).unwrap(), None);
    assert!(started.elapsed() >= Duration::from_millis(10));
    assert_eq!(receiver.stats(), ReceiverStats::default());
    assert_eq!(receiver.active_peer(), None);
    assert!(matches!(
        StreamSender::connect(
            receiver.local_addr().unwrap(),
            token(3),
            Duration::ZERO,
            Duration::from_millis(1),
        ),
        Err(StreamError::InvalidConfig { .. })
    ));
}
