//! Token management and authenticated UDP streaming CLI commands.

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use avy_mic_audio::SampleRate;
use avy_mic_audio_io::{
    DeviceSelection, MonitorSnapshot, PlaybackConfig, PlaybackInfo, PlaybackSession,
};
use avy_mic_codec::{AudioEncoder, Codec, DEFAULT_OPUS_BITRATE};
use avy_mic_core::{LogLevel, LoggingConfig, init_logging};
use avy_mic_host::{
    LiveSettings, PadConfig, Pairing, ReceiveConfig, ReceiveSession, Routing, SINK_NAME,
    SOURCE_NAME, SessionSnapshot, SoundboardHandle,
};
use avy_mic_protocol::ServerMessage;
use avy_mic_protocol::{FRAMES_PER_BLOCK, SAMPLE_RATE_HZ, SessionToken};
use avy_mic_soundboard::{Sound, SoundDestination, Soundboard, TriggerMode};
use avy_mic_stream::StreamSender;
use avy_mic_voice::{VoiceProfile, VoiceSettings};
use clap::{Args, ValueEnum};

use crate::LogLevelArg;

/// Silence after which the receiver is considered gone.
const SERVER_TIMEOUT: Duration = Duration::from_secs(3);

/// Returns a flag that turns false on Ctrl-C or SIGTERM, so sessions end
/// normally and release the virtual microphone.
pub fn stop_on_signal() -> Result<Arc<AtomicBool>, ctrlc::Error> {
    let running = Arc::new(AtomicBool::new(true));
    let flag = Arc::clone(&running);
    ctrlc::set_handler(move || flag.store(false, Ordering::Relaxed))?;
    Ok(running)
}

fn parse_sound(value: &str) -> Result<(String, PathBuf), String> {
    match value.split_once('=') {
        Some((label, path)) if !label.is_empty() && !path.is_empty() => {
            Ok((label.to_owned(), PathBuf::from(path)))
        }
        _ => Err("expected `label=path`".to_owned()),
    }
}

/// Generate a random session token for authenticated streaming.
#[derive(Args)]
pub struct TokenArgs {
    /// Write the token to a new file with mode 0600 (the file must not exist)
    #[arg(long)]
    out: Option<PathBuf>,
}

/// Receive an authenticated protocol v2 stream and play it locally.
#[derive(Args)]
pub struct ReceiveArgs {
    /// UDP address to bind; defaults to loopback. Use a LAN address explicitly to accept remote peers
    #[arg(long, default_value = "127.0.0.1:47800")]
    listen: SocketAddr,
    /// Path to a file containing a 64-character hex session token; without it
    /// a new token is generated and shown as a pairing code
    #[arg(long)]
    token_file: Option<PathBuf>,
    /// Show the pairing code (it contains the token) even when a token file is used
    #[arg(long)]
    pair: bool,
    /// Host to use, for example `pipewire` or `alsa`
    #[arg(long)]
    host: Option<String>,
    /// Local output device identifier (`<host>:<device>`); defaults to the host default output,
    /// or disables local monitoring when `--virtual-mic` is set
    #[arg(long)]
    output: Option<String>,
    /// Create a PipeWire virtual microphone (`avy_mic`) and route the processed mix to it
    #[arg(long)]
    virtual_mic: bool,
    /// Maximum adaptive buffer depth in 10 ms blocks
    #[arg(long, default_value_t = 20)]
    max_depth_blocks: u32,
    /// Minimum buffer depth in 10 ms blocks
    #[arg(long, default_value_t = 2)]
    min_depth_blocks: u32,
    #[command(flatten)]
    voice: VoiceArgs,
    /// Add a soundboard pad from an audio file (`label=path`); repeatable
    #[arg(long = "sound", value_parser = parse_sound)]
    sounds: Vec<(String, PathBuf)>,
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

/// Voice chain options shared by `receive` and `process`.
#[derive(Args)]
pub struct VoiceArgs {
    /// Bypass filtering, noise suppression and dynamics
    #[arg(long)]
    no_voice_processing: bool,
    /// Voice character
    #[arg(long, value_enum, default_value_t = ProfileArg::Natural)]
    voice_profile: ProfileArg,
    /// Keep background noise
    #[arg(long)]
    no_noise_suppression: bool,
    /// Keep the original loudness of speech
    #[arg(long)]
    no_auto_gain: bool,
    /// Manual voice gain in decibels (-24 to 24)
    #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
    voice_gain_db: f32,
}

impl VoiceArgs {
    pub fn settings(&self) -> VoiceSettings {
        VoiceSettings {
            enabled: !self.no_voice_processing,
            profile: match self.voice_profile {
                ProfileArg::Natural => VoiceProfile::Natural,
                ProfileArg::Podcast => VoiceProfile::Podcast,
                ProfileArg::Gaming => VoiceProfile::Gaming,
            },
            noise_suppression: !self.no_noise_suppression,
            auto_gain: !self.no_auto_gain,
            gain_db: self.voice_gain_db,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum ProfileArg {
    Natural,
    Podcast,
    Gaming,
}

#[derive(Clone, Copy, ValueEnum)]
enum CodecArg {
    Opus,
    Pcm,
}

/// Send a generated sine tone as an authenticated protocol v2 stream.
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
    /// Audio codec
    #[arg(long, value_enum, default_value_t = CodecArg::Opus)]
    codec: CodecArg,
    /// Simulate the loss of every n-th packet
    #[arg(long)]
    drop_every: Option<u64>,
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
    soundboard.register_sound(Sound {
        id: "beep".into(),
        label: "Tone".into(),
        category: "test".into(),
        samples,
        sample_rate: SAMPLE_RATE_HZ,
        volume: 1.0,
    })?;
    soundboard.add_pad("pad1", "beep")?;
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
    print_playback_info("playback", session.info());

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

    let token = match &args.token_file {
        Some(path) => read_token_file(path)?,
        None => SessionToken::generate()?,
    };
    let soundboard = SoundboardHandle::with_beep()?;
    for (index, (label, path)) in args.sounds.iter().enumerate() {
        let pad = PadConfig {
            id: format!("sound{}", index + 1),
            label: label.clone(),
            gain: 1.0,
            looping: false,
        };
        soundboard.add_file(pad, path)?;
    }
    let show_pairing = args.pair || args.token_file.is_none();
    let running = stop_on_signal()?;
    let mut session = ReceiveSession::start(ReceiveConfig {
        listen: args.listen,
        token: token.clone(),
        host: args.host,
        routing: Routing::select(args.virtual_mic, args.output.is_some()),
        output: args.output,
        max_depth_blocks: args.max_depth_blocks,
        min_depth_blocks: args.min_depth_blocks,
        soundboard,
        live: LiveSettings {
            voice: args.voice.settings(),
            muted: false,
        },
    })?;

    let info = session.info();
    if let Some(playback) = &info.local_playback {
        print_playback_info("playback", playback);
    }
    if let Some(playback) = &info.virtual_mic_playback {
        println!("virtual microphone: sink={SINK_NAME} source={SOURCE_NAME}");
        print_playback_info("virtual-mic", playback);
    }
    println!("stream: listening on {} (udp protocol v2)", info.listen);
    if show_pairing {
        match Pairing::new(info.listen, &token) {
            Some(pairing) => {
                if let Some(code) = pairing.qr_text() {
                    println!("{code}");
                }
                println!("pairing link (contains the token): {}", pairing.uri);
            }
            None => println!(
                "token: {} (listening on loopback only; use --listen 0.0.0.0:{} for a phone)",
                token.to_hex(),
                info.listen.port()
            ),
        }
    }

    let started = Instant::now();
    let interval = Duration::from_millis(args.stats_interval_ms);
    let mut next_report = interval;
    let deadline = args.duration_ms.map(Duration::from_millis);

    while running.load(Ordering::Relaxed) {
        let elapsed = started.elapsed();
        if let Some(deadline) = deadline
            && elapsed >= deadline
        {
            break;
        }

        let mut poll_timeout = Duration::from_millis(5);
        if let Some(deadline) = deadline {
            let remaining = deadline.saturating_sub(elapsed);
            if remaining.is_zero() {
                break;
            }
            poll_timeout = poll_timeout.min(remaining);
        }

        session.step(poll_timeout)?;

        let elapsed = started.elapsed();
        if !interval.is_zero() && elapsed >= next_report {
            print_stream_stats("stats", elapsed, &session.snapshot());
            next_report = next_report.saturating_add(interval);
        }
    }

    print_stream_stats("final", started.elapsed(), &session.snapshot());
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
        "sender: connected to {} from {} (udp protocol v2)",
        sender.peer(),
        sender.local_addr()?,
    );
    println!(
        "sender: tone={:.2} Hz level={:.2} dBFS",
        args.tone_hz, args.level_dbfs
    );

    let codec = match args.codec {
        CodecArg::Opus => Codec::Opus,
        CodecArg::Pcm => Codec::Pcm16,
    };
    let mut encoder = AudioEncoder::new(codec, DEFAULT_OPUS_BITRATE)?;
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
    let running = stop_on_signal()?;

    while running.load(Ordering::Relaxed) {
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
        let payload = encoder.encode(&samples)?;
        blocks_sent += 1;
        if args
            .drop_every
            .is_some_and(|every| blocks_sent.is_multiple_of(every))
        {
            sender.skip_audio();
        } else {
            last_sequence = sender.send_audio(encoder.codec_id(), &payload)?;
        }
        if let Some(ServerMessage::Status { loss_permille, .. }) =
            sender.poll(Duration::from_millis(1))?
        {
            encoder.set_expected_loss(u8::try_from(loss_permille / 10).unwrap_or(100))?;
        }
        if sender.silence() > SERVER_TIMEOUT {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "the receiver stopped").into());
        }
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

fn print_playback_info(label: &str, info: &PlaybackInfo) {
    let rate = info.sample_rate.get();
    println!(
        "{label}: host={} output={} \"{}\" ({} ch {}) rate={} Hz block={} frames ring={} frames ({:.1} ms) prefill={} frames ({:.1} ms)",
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

fn format_output_stats(label: &str, snapshot: &MonitorSnapshot, field_prefix: &str) -> String {
    let output = &snapshot.output;
    format!(
        " {label}[cb={} frames={} played={} underrun={} clipped={} blk={}..{} peak={:.2}dBFS rms={:.2}dBFS cb_avg={:.3}ms cb_max={:.3}ms] {field_prefix}pushed={} {field_prefix}dropped={} {field_prefix}buffered={} frames ({:.2} ms) {field_prefix}stream_errors={}",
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
    )
}

fn print_stream_stats(label: &str, elapsed: Duration, snapshot: &SessionSnapshot) {
    let stats = &snapshot.receiver;
    let jitter = &snapshot.jitter;
    let outputs = match (&snapshot.virtual_mic, &snapshot.local) {
        (Some(virtual_mic), Some(local)) => format!(
            "{}{}",
            format_output_stats("vm_out", virtual_mic, "vm_"),
            format_output_stats("local_out", local, "local_")
        ),
        (Some(virtual_mic), None) => format_output_stats("out", virtual_mic, ""),
        (None, Some(local)) => format_output_stats("out", local, ""),
        (None, None) => String::new(),
    };
    println!(
        "{label} t={:.2}s rx[peer={} datagrams={} hello={} accepted={} handshake_fail={} rate_limited={} replays={} retransmits={} busy={} audio_pkts={} audio_bytes={} auth_fail={} replay={} invalid={} unauthorized={} lost={} seq={} epoch={} stream={} sid={} ctrl_actions={} send_fail={}] jb[buf={} target={} spread={:.1}ms reordered={} dropped={} concealed={} recoverable={} skipped={} trimmed={} underruns={}] latency={:.1}ms{} voice={:.1}dBFS",
        elapsed.as_secs_f64(),
        stats
            .peer
            .map_or_else(|| "none".to_owned(), |peer| peer.to_string()),
        stats.datagrams,
        stats.handshake_packets,
        stats.handshakes_accepted,
        stats.handshake_failures,
        stats.handshake_rate_limited,
        stats.handshake_replays,
        stats.handshake_retransmits,
        stats.handshake_busy,
        stats.audio_packets,
        stats.audio_bytes,
        stats.auth_failures,
        stats.replay_dropped,
        stats.invalid_packets,
        stats.unauthorized_peer_packets,
        stats.lost_packets,
        stats.last_sequence,
        stats.session_epoch,
        stats.stream_epoch,
        stats
            .session_id
            .map_or_else(|| "none".to_owned(), |id| id.to_string()),
        stats.control_actions,
        stats.send_failures,
        jitter.buffered_blocks,
        jitter.target_blocks,
        jitter.arrival_jitter_us as f64 / 1_000.0,
        jitter.reordered_blocks,
        jitter.dropped_blocks,
        jitter.concealed_blocks,
        jitter.recoverable_blocks,
        jitter.skipped_blocks,
        jitter.trimmed_blocks,
        jitter.underruns,
        snapshot.buffered_ms,
        outputs,
        snapshot.voice_meter.peak_dbfs,
    );
}

fn ms(frames: u64, rate: u32) -> f64 {
    frames as f64 * 1_000.0 / f64::from(rate)
}
