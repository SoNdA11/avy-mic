//! Token management and authenticated UDP streaming CLI commands.

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use avy_mic_audio::SampleRate;
use avy_mic_audio_io::{
    DeviceSelection, MonitorSnapshot, PlaybackConfig, PlaybackInfo, PlaybackSession,
};
use avy_mic_core::{LogLevel, LoggingConfig, init_logging};
use avy_mic_mixer::{Destination, Mixer, PeakMeter};
use avy_mic_protocol::{FRAMES_PER_BLOCK, SAMPLE_RATE_HZ, SessionToken};
use avy_mic_soundboard::{Sound, SoundDestination, Soundboard, TriggerMode};
use avy_mic_stream::{JitterBuffer, ReceiverStats, StreamReceiver, StreamSender};
use clap::Args;

use crate::LogLevelArg;

/// Generate a random session token for authenticated streaming.
#[derive(Args)]
pub struct TokenArgs {
    /// Write the token to a new file with mode 0600 (the file must not exist)
    #[arg(long)]
    out: Option<PathBuf>,
}

/// Receive an authenticated protocol v1 stream and play it locally.
#[derive(Args)]
pub struct ReceiveArgs {
    /// UDP address to bind; defaults to loopback. Use a LAN address explicitly to accept remote peers
    #[arg(long, default_value = "127.0.0.1:47800")]
    listen: SocketAddr,
    /// Path to a file containing a 64-character hex session token
    #[arg(long)]
    token_file: PathBuf,
    /// Host to use, for example `pipewire` or `alsa`
    #[arg(long)]
    host: Option<String>,
    /// Output device identifier (`<host>:<device>`); defaults to the host default output
    #[arg(long)]
    output: Option<String>,
    /// Ring buffer capacity in blocks
    #[arg(long, default_value_t = 8)]
    ring_blocks: u32,
    /// Silence blocks preloaded before playback starts
    #[arg(long, default_value_t = 2)]
    prefill_blocks: u32,
    /// Stop after this many milliseconds instead of running until Ctrl-C
    #[arg(long)]
    duration_ms: Option<u64>,
    /// Interval between diagnostic lines in milliseconds; 0 prints only the final summary
    #[arg(long, default_value_t = 1_000)]
    stats_interval_ms: u64,
    /// Maximum log level for engine diagnostics
    #[arg(long, value_enum, default_value_t = LogLevelArg::Warn)]
    log_level: LogLevelArg,
}

/// Send a generated sine tone as an authenticated protocol v1 stream.
#[derive(Args)]
pub struct SendTestArgs {
    /// Server UDP address
    #[arg(long, default_value = "127.0.0.1:47800")]
    peer: SocketAddr,
    /// Path to a file containing a 64-character hex session token
    #[arg(long)]
    token_file: PathBuf,
    /// Tone frequency in hertz (below Nyquist)
    #[arg(long, default_value_t = 1000.0)]
    tone_hz: f32,
    /// Peak level in dBFS (must be zero or negative)
    #[arg(long, default_value_t = -12.0, allow_negative_numbers = true)]
    level_dbfs: f32,
    /// Stop after this many milliseconds instead of running until Ctrl-C
    #[arg(long)]
    duration_ms: Option<u64>,
    /// Interval between diagnostic lines in milliseconds; 0 prints only the final summary
    #[arg(long, default_value_t = 1_000)]
    stats_interval_ms: u64,
    /// Handshake timeout in milliseconds
    #[arg(long, default_value_t = 3_000)]
    handshake_timeout_ms: u64,
}

/// Play a generated tone through the soundboard engine to a playback device.
#[derive(Args)]
pub struct SoundboardPlayArgs {
    /// Tone frequency in hertz (below Nyquist)
    #[arg(long, default_value_t = 1000.0)]
    tone_hz: f32,
    /// Peak level in dBFS (must be zero or negative)
    #[arg(long, default_value_t = -12.0, allow_negative_numbers = true)]
    level_dbfs: f32,
    /// Frames per block
    #[arg(long, default_value_t = 480)]
    frames_per_block: u32,
    /// Loop the sound
    #[arg(long)]
    loop_mode: bool,
    /// Stop after this many milliseconds instead of running until Ctrl-C
    #[arg(long)]
    duration_ms: Option<u64>,
    /// Host to use, for example `pipewire` or `alsa`
    #[arg(long)]
    host: Option<String>,
    /// Output device identifier (`<host>:<device>`)
    #[arg(long)]
    output: Option<String>,
    /// Interval between diagnostic lines in milliseconds; 0 prints only the final summary
    #[arg(long, default_value_t = 1_000)]
    stats_interval_ms: u64,
}

/// Starts a soundboard playback and streams the mixed output to a device.
pub fn run_soundboard_play(args: SoundboardPlayArgs) -> Result<(), Box<dyn std::error::Error>> {
    init_logging(&LoggingConfig {
        level: LogLevel::Warn,
    })?;

    if !args.tone_hz.is_finite()
        || args.tone_hz <= 0.0
        || args.tone_hz >= SAMPLE_RATE_HZ as f32 / 2.0
    {
        return Err(invalid_input(
            "tone frequency must be finite and between 0 and 24 kHz",
        ));
    }
    if !args.level_dbfs.is_finite() || args.level_dbfs > 0.0 {
        return Err(invalid_input(
            "level must be finite and zero or negative dBFS",
        ));
    }
    if args.frames_per_block == 0 {
        return Err(invalid_input("frames_per_block must be non-zero"));
    }

    let tone = 10.0_f32.powf(args.level_dbfs / 20.0);
    let phase_step = args.tone_hz / SAMPLE_RATE_HZ as f32;
    let samples: Vec<f32> = (0..args.frames_per_block as usize)
        .map(|i| (std::f32::consts::TAU * phase_step * i as f32).sin() * tone)
        .collect();

    let mut soundboard = Soundboard::new();
    soundboard
        .register_sound(Sound {
            id: "beep".into(),
            label: "Tone".into(),
            category: "test".into(),
            samples,
            sample_rate: SAMPLE_RATE_HZ,
            volume: 1.0,
        })
        .unwrap();
    soundboard.add_pad("pad1", "beep").unwrap();
    if args.loop_mode {
        soundboard.set_mode("pad1", TriggerMode::Looping)?;
    }
    soundboard.set_destination("pad1", SoundDestination::Local)?;

    let config = PlaybackConfig {
        host: args.host,
        output: args
            .output
            .map_or(DeviceSelection::Default, DeviceSelection::id),
        sample_rate: SampleRate::HZ_48K,
        frames_per_block: args.frames_per_block,
        ring_blocks: 8,
        prefill_blocks: 2,
    };
    let session = PlaybackSession::start(config)?;
    print_playback_info(session.info());

    let producer = session.producer();
    let block_frames = args.frames_per_block as usize;
    let started = Instant::now();
    let interval = Duration::from_millis(args.stats_interval_ms);
    let deadline = args.duration_ms.map(Duration::from_millis);
    let mut next_report = interval;
    let block_duration =
        Duration::from_nanos(block_frames as u64 * 1_000_000_000 / u64::from(SAMPLE_RATE_HZ));
    let mut next_send = Duration::ZERO;

    soundboard.play("pad1")?;

    loop {
        let elapsed = started.elapsed();
        if let Some(deadline) = deadline {
            if elapsed >= deadline {
                break;
            }
            if next_send >= deadline {
                std::thread::sleep(deadline - elapsed);
                break;
            }
        }
        if elapsed < next_send {
            std::thread::sleep(next_send - elapsed);
        }

        let mix = soundboard.mix_block(block_frames);
        let _ = producer.push_block(&mix.local);
        if args.loop_mode {
            soundboard.play("pad1")?;
        } else if !soundboard.is_any_playing() {
            break;
        }
        next_send = next_send.saturating_add(block_duration);

        let elapsed = started.elapsed();
        if !interval.is_zero() && elapsed >= next_report {
            println!(
                "soundboard t={:.2}s playing={} frames={}",
                elapsed.as_secs_f64(),
                soundboard.is_any_playing(),
                block_frames as u64
            );
            next_report = next_report.saturating_add(interval);
        }
    }

    Ok(())
}

/// Generates a token, optionally writes it to a new file and prints it.
pub fn run_token(args: TokenArgs) -> Result<(), Box<dyn std::error::Error>> {
    let token = SessionToken::generate()?;
    if let Some(path) = &args.out {
        write_token_file(path, &token)?;
        println!("wrote token (mode 0600) to {}", path.display());
    }
    println!("token: {}", token.to_hex());
    Ok(())
}

/// Starts playback and serves one authenticated UDP stream until done.
pub fn run_receive(args: ReceiveArgs) -> Result<(), Box<dyn std::error::Error>> {
    init_logging(&LoggingConfig {
        level: LogLevel::from(args.log_level),
    })?;

    let token = read_token_file(&args.token_file)?;
    let config = PlaybackConfig {
        host: args.host,
        output: args
            .output
            .map_or(DeviceSelection::Default, DeviceSelection::id),
        sample_rate: SampleRate::HZ_48K,
        frames_per_block: FRAMES_PER_BLOCK as u32,
        ring_blocks: args.ring_blocks,
        prefill_blocks: args.prefill_blocks,
    };
    let session = PlaybackSession::start(config)?;
    print_playback_info(session.info());

    let mut receiver = StreamReceiver::bind(args.listen, token)?;
    println!(
        "stream: listening on {} (udp protocol v1, {} Hz mono PCM16, {} frames = {:.1} ms per block)",
        receiver.local_addr()?,
        SAMPLE_RATE_HZ,
        FRAMES_PER_BLOCK,
        block_ms(),
    );

    let producer = session.producer();
    let jitter = JitterBuffer::new(args.ring_blocks as usize * FRAMES_PER_BLOCK);
    let mut mixer = Mixer::new(1);
    mixer.channel_mut(0).expect("channel 0 exists").destination = Destination::Local;
    let mut soundboard = Soundboard::new();
    soundboard
        .register_sound(Sound {
            id: "beep".into(),
            label: "Beep".into(),
            category: "test".into(),
            samples: vec![0.5f32; FRAMES_PER_BLOCK],
            sample_rate: SAMPLE_RATE_HZ,
            volume: 1.0,
        })
        .unwrap();
    soundboard.add_pad("pad1", "beep").unwrap();
    soundboard
        .set_destination("pad1", SoundDestination::Local)
        .unwrap();
    let soundboard = Arc::new(Mutex::new(soundboard));
    let soundboard_cb = soundboard.clone();
    receiver.set_control_handler(move |message| {
        let mut sb = soundboard_cb.lock().unwrap();
        match message.action {
            avy_mic_protocol::CONTROL_PLAY => {
                let _ = sb.play(&message.pad_id);
            }
            avy_mic_protocol::CONTROL_STOP => {
                let _ = sb.stop(&message.pad_id);
            }
            avy_mic_protocol::CONTROL_STOP_ALL => {
                sb.stop_all();
            }
            _ => {}
        }
    });
    let started = Instant::now();
    let interval = Duration::from_millis(args.stats_interval_ms);
    let mut next_report = interval;
    let deadline = args.duration_ms.map(Duration::from_millis);

    loop {
        let elapsed = started.elapsed();
        if let Some(deadline) = deadline {
            if elapsed >= deadline {
                break;
            }
        }

        let mut poll_timeout = Duration::from_millis(5);
        if let Some(deadline) = deadline {
            let remaining = deadline.saturating_sub(elapsed);
            if remaining.is_zero() {
                break;
            }
            poll_timeout = poll_timeout.min(remaining);
        }

        if let Some(block) = receiver.poll(poll_timeout)? {
            for &s in &block.samples {
                let _ = jitter.push(s);
            }
            while jitter.len() >= FRAMES_PER_BLOCK {
                let mut net_buf = [0.0f32; FRAMES_PER_BLOCK];
                for slot in &mut net_buf {
                    *slot = jitter.pop().unwrap_or(0.0);
                }
                let sound_mix = {
                    let mut sb = soundboard.lock().unwrap();
                    sb.mix_block(FRAMES_PER_BLOCK)
                };
                // Sum network audio + soundboard local output into the playback buffer.
                let mut local_out = [0.0f32; FRAMES_PER_BLOCK];
                let mut _vm_out = [0.0f32; FRAMES_PER_BLOCK];
                mixer.mix(&[&net_buf], &mut _vm_out, &mut local_out);
                for (out, &snd) in local_out.iter_mut().zip(sound_mix.local.iter()) {
                    *out = (*out + snd).clamp(-1.0, 1.0);
                }
                let _ = producer.push_block(&local_out);
            }
        }

        let elapsed = started.elapsed();
        if !interval.is_zero() && elapsed >= next_report {
            print_stream_stats(
                "stats",
                elapsed,
                &session.snapshot(),
                &receiver.stats(),
                mixer.virtual_mic_meter(),
                mixer.local_meter(),
            );
            next_report = next_report.saturating_add(interval);
        }
    }

    print_stream_stats(
        "final",
        started.elapsed(),
        &session.snapshot(),
        &receiver.stats(),
        mixer.virtual_mic_meter(),
        mixer.local_meter(),
    );
    Ok(())
}

/// Connects to a receiver and sends a generated sine tone in fixed blocks.
pub fn run_send_test(args: SendTestArgs) -> Result<(), Box<dyn std::error::Error>> {
    if !args.tone_hz.is_finite()
        || args.tone_hz <= 0.0
        || args.tone_hz >= SAMPLE_RATE_HZ as f32 / 2.0
    {
        return Err(invalid_input(
            "tone frequency must be finite and between 0 and 24 kHz",
        ));
    }
    if !args.level_dbfs.is_finite() || args.level_dbfs > 0.0 {
        return Err(invalid_input(
            "level must be finite and zero or negative dBFS",
        ));
    }
    if args.handshake_timeout_ms == 0 {
        return Err(invalid_input("handshake timeout must be non-zero"));
    }

    let token = read_token_file(&args.token_file)?;
    let timeout = Duration::from_millis(args.handshake_timeout_ms);
    let mut sender = StreamSender::connect(args.peer, token, timeout, Duration::from_millis(200))?;
    println!(
        "sender: connected to {} from {} (udp protocol v1, {} Hz mono PCM16, {} frames = {:.1} ms per block)",
        sender.peer(),
        sender.local_addr()?,
        SAMPLE_RATE_HZ,
        FRAMES_PER_BLOCK,
        block_ms(),
    );
    println!(
        "sender: tone={:.2} Hz level={:.2} dBFS",
        args.tone_hz, args.level_dbfs
    );

    let level = 10.0_f32.powf(args.level_dbfs / 20.0);
    let phase_step = args.tone_hz / SAMPLE_RATE_HZ as f32;
    let block_duration =
        Duration::from_nanos(FRAMES_PER_BLOCK as u64 * 1_000_000_000 / u64::from(SAMPLE_RATE_HZ));
    let interval = Duration::from_millis(args.stats_interval_ms);
    let deadline = args.duration_ms.map(Duration::from_millis);
    let started = Instant::now();
    let mut next_send_elapsed = Duration::ZERO;
    let mut next_report = interval;
    let mut phase = 0.0_f32;
    let mut blocks_sent = 0_u64;
    let mut last_sequence = 0_u64;

    loop {
        let elapsed = started.elapsed();
        if let Some(deadline) = deadline {
            if elapsed >= deadline {
                break;
            }
            if next_send_elapsed >= deadline {
                std::thread::sleep(deadline - elapsed);
                break;
            }
        }
        if elapsed < next_send_elapsed {
            std::thread::sleep(next_send_elapsed - elapsed);
        }

        let mut samples = [0.0_f32; FRAMES_PER_BLOCK];
        for sample in &mut samples {
            *sample = (std::f32::consts::TAU * phase).sin() * level;
            phase += phase_step;
            if phase >= 1.0 {
                phase -= 1.0;
            }
        }
        last_sequence = sender.send_block(&samples)?;
        blocks_sent += 1;
        next_send_elapsed = next_send_elapsed.saturating_add(block_duration);

        let elapsed = started.elapsed();
        if !interval.is_zero() && elapsed >= next_report {
            println!(
                "sent t={:.2}s blocks={} frames={} last_seq={}",
                elapsed.as_secs_f64(),
                blocks_sent,
                blocks_sent * FRAMES_PER_BLOCK as u64,
                last_sequence,
            );
            next_report = next_report.saturating_add(interval);
        }
    }

    println!(
        "sent final t={:.2}s blocks={} frames={} last_seq={}",
        started.elapsed().as_secs_f64(),
        blocks_sent,
        blocks_sent * FRAMES_PER_BLOCK as u64,
        last_sequence,
    );
    Ok(())
}

fn write_token_file(path: &Path, token: &SessionToken) -> Result<(), Box<dyn std::error::Error>> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!(
                "failed to create token file `{}` (it must not already exist): {error}",
                path.display()
            ),
        )
    })?;
    writeln!(file, "{}", token.to_hex()).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("failed to write token file `{}`: {error}", path.display()),
        )
    })?;
    Ok(())
}

fn read_token_file(path: &Path) -> Result<SessionToken, Box<dyn std::error::Error>> {
    let text = std::fs::read_to_string(path).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("failed to read token file `{}`: {error}", path.display()),
        )
    })?;
    SessionToken::from_hex(&text).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid token file `{}`: {error}", path.display()),
        )
        .into()
    })
}

fn invalid_input(message: &'static str) -> Box<dyn std::error::Error> {
    Box::new(io::Error::new(io::ErrorKind::InvalidInput, message))
}

fn block_ms() -> f64 {
    FRAMES_PER_BLOCK as f64 * 1_000.0 / f64::from(SAMPLE_RATE_HZ)
}

fn print_playback_info(info: &PlaybackInfo) {
    let rate = info.sample_rate.get();
    println!(
        "playback: host={} output={} \"{}\" ({} ch {}) rate={} Hz block={} frames ring={} frames ({:.1} ms) prefill={} frames ({:.1} ms)",
        info.host,
        info.output_device,
        info.output_device_name,
        info.output_channels,
        info.output_sample_format,
        rate,
        info.frames_per_block,
        info.ring_capacity_frames,
        ms(info.ring_capacity_frames, rate),
        info.prefill_frames,
        ms(info.prefill_frames, rate),
    );
}

fn print_stream_stats(
    label: &str,
    elapsed: Duration,
    snapshot: &MonitorSnapshot,
    stats: &ReceiverStats,
    virtual_mic_peak: PeakMeter,
    local_peak: PeakMeter,
) {
    let output = &snapshot.output;
    println!(
        "{label} t={:.2}s rx[datagrams={} hello={} accepted={} handshake_fail={} audio_pkts={} frames={} auth_fail={} replay={} invalid={} unauthorized={} lost={} seq={} ctrl_pkts={} ctrl_actions={}] out[cb={} frames={} played={} underrun={} clipped={} blk={}..{} peak={:.2}dBFS rms={:.2}dBFS cb_avg={:.3}ms cb_max={:.3}ms] pushed={} dropped={} buffered={} frames ({:.2} ms) stream_errors={} mixer_vm={:.2}dBFS mixer_local={:.2}dBFS]",
        elapsed.as_secs_f64(),
        stats.datagrams,
        stats.handshake_packets,
        stats.handshakes_accepted,
        stats.handshake_failures,
        stats.audio_packets,
        stats.audio_frames,
        stats.auth_failures,
        stats.replay_dropped,
        stats.invalid_packets,
        stats.unauthorized_peer_packets,
        stats.lost_packets,
        stats.last_sequence,
        output.callbacks,
        output.output_frames,
        output.played_frames,
        output.underrun_frames,
        output.clipped_samples,
        output.block_frames_min,
        output.block_frames_max,
        output.peak_dbfs,
        output.rms_dbfs,
        output.average_callback_time.as_secs_f64() * 1_000.0,
        output.max_callback_time.as_secs_f64() * 1_000.0,
        snapshot.input.pushed_frames,
        snapshot.input.dropped_frames,
        snapshot.buffered_frames,
        snapshot.buffered_latency.as_secs_f64() * 1_000.0,
        snapshot.stream_errors,
        stats.control_packets,
        stats.control_actions,
        virtual_mic_peak.peak_dbfs,
        local_peak.peak_dbfs,
    );
}

fn ms(frames: u64, rate: u32) -> f64 {
    frames as f64 * 1_000.0 / f64::from(rate)
}
