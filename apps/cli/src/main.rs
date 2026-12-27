//! Command-line front end for avy-mic audio diagnostics and local streaming.

mod process;
mod stream;

use std::process::ExitCode;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use avy_mic_audio::SampleRate;
use avy_mic_audio_io::{
    DeviceInfo, DeviceListing, DeviceSelection, MonitorConfig, MonitorInfo, MonitorSession,
    MonitorSnapshot, StreamFormatInfo, available_hosts, default_host_name, list_devices,
};
use avy_mic_core::{LogLevel, LoggingConfig, init_logging};
use clap::{Args, Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "avy-mic",
    version,
    about = "Audio device diagnostics, local monitor and authenticated network streaming"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List audio hosts and devices with their default formats
    Devices(DevicesArgs),
    /// Capture from a microphone and play it back locally with latency diagnostics
    Monitor(MonitorArgs),
    /// Generate a session token for authenticated streaming
    Token(stream::TokenArgs),
    /// Receive an authenticated audio stream and play it on an output device
    Receive(stream::ReceiveArgs),
    /// Send a test tone as an authenticated audio stream
    SendTest(stream::SendTestArgs),
    /// Run an audio file through the voice chain and write the result as WAV
    Process(process::ProcessArgs),
    /// Play a generated tone through the soundboard engine to a device
    SoundboardPlay(stream::SoundboardPlayArgs),
}

#[derive(Args)]
struct DevicesArgs {
    /// Host to enumerate, for example `pipewire` or `alsa` (defaults to the system default)
    #[arg(long)]
    host: Option<String>,
}

#[derive(Args)]
struct MonitorArgs {
    /// Host to use, for example `pipewire` or `alsa`
    #[arg(long)]
    host: Option<String>,
    /// Input device identifier (`<host>:<device>`); defaults to the host default input
    #[arg(long)]
    input: Option<String>,
    /// Output device identifier (`<host>:<device>`); defaults to the host default output
    #[arg(long)]
    output: Option<String>,
    /// Engine sample rate in hertz; both devices must support it
    #[arg(long, default_value = "48000", value_parser = parse_sample_rate)]
    sample_rate: SampleRate,
    /// Processing block and fixed device buffer size in frames
    #[arg(long, default_value_t = 480)]
    frames_per_block: u32,
    /// Linear output gain in decibels (0 dB passes the signal unchanged)
    #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
    gain_db: f32,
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

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    match cli.command {
        Command::Devices(args) => {
            print_devices(list_devices(args.host.as_deref())?);
            Ok(())
        }
        Command::Monitor(args) => run_monitor(args),
        Command::Token(args) => stream::run_token(args),
        Command::Receive(args) => stream::run_receive(args),
        Command::SendTest(args) => stream::run_send_test(args),
        Command::Process(args) => process::run(args),
        Command::SoundboardPlay(args) => stream::run_soundboard_play(args),
    }
}

fn run_monitor(args: MonitorArgs) -> Result<(), Box<dyn std::error::Error>> {
    init_logging(&LoggingConfig {
        level: LogLevel::from(args.log_level),
    })?;

    let gain = 10.0_f32.powf(args.gain_db / 20.0);
    let config = MonitorConfig {
        host: args.host,
        input: args
            .input
            .map_or(DeviceSelection::Default, DeviceSelection::id),
        output: args
            .output
            .map_or(DeviceSelection::Default, DeviceSelection::id),
        sample_rate: args.sample_rate,
        frames_per_block: args.frames_per_block,
        ring_blocks: args.ring_blocks,
        prefill_blocks: args.prefill_blocks,
        gain,
    };

    let session = MonitorSession::start(config)?;
    print_info(session.info());

    let started = Instant::now();
    let interval = Duration::from_millis(args.stats_interval_ms);
    let mut next_report = interval;
    let deadline = args.duration_ms.map(Duration::from_millis);

    let running = stream::stop_on_signal()?;
    while running.load(Ordering::Relaxed) {
        let elapsed = started.elapsed();
        let mut sleep_for = Duration::from_millis(50);
        if let Some(deadline) = deadline {
            if elapsed >= deadline {
                break;
            }
            sleep_for = sleep_for.min(deadline - elapsed);
        }
        if !interval.is_zero() {
            sleep_for = sleep_for.min(next_report.saturating_sub(elapsed));
        }
        std::thread::sleep(sleep_for);

        let elapsed = started.elapsed();
        if !interval.is_zero() && elapsed >= next_report {
            print_snapshot("stats", elapsed, &session.snapshot());
            next_report = next_report.saturating_add(interval);
        }
    }

    print_snapshot("final", started.elapsed(), &session.snapshot());
    Ok(())
}

fn print_devices(listing: DeviceListing) {
    let hosts = available_hosts();
    let host_names = hosts
        .iter()
        .map(|host| {
            if host.is_default {
                format!("{} (default)", host.name)
            } else {
                host.name.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    println!("available hosts: {host_names}");

    let default_marker = if listing.host.name == default_host_name() {
        " (default)"
    } else {
        ""
    };
    println!("host: {}{}", listing.host.name, default_marker);
    if listing.devices.is_empty() {
        println!("  (no devices)");
        return;
    }
    for device in &listing.devices {
        print_device(device);
    }
}

fn print_device(device: &DeviceInfo) {
    println!("  id: {}", device.id);
    println!("    name: {}", device.name);
    print_direction(
        "input",
        device.supports_input,
        device.is_default_input,
        device.default_input.as_ref(),
    );
    print_direction(
        "output",
        device.supports_output,
        device.is_default_output,
        device.default_output.as_ref(),
    );
}

fn print_direction(
    label: &str,
    supported: bool,
    is_default: bool,
    format: Option<&StreamFormatInfo>,
) {
    if !supported {
        println!("    {label}: no");
        return;
    }
    let default = if is_default { " (default)" } else { "" };
    match format {
        Some(format) => println!(
            "    {label}: yes{default}, {} ch, {} Hz, {}",
            format.channels, format.sample_rate, format.sample_format
        ),
        None => println!("    {label}: yes{default}, format unknown"),
    }
}

fn print_info(info: &MonitorInfo) {
    let rate = info.sample_rate.get();
    println!(
        "session: host={} input={} \"{}\" ({} ch {}) output={} \"{}\" ({} ch {})",
        info.host,
        info.input_device,
        info.input_device_name,
        info.input_channels,
        info.input_sample_format,
        info.output_device,
        info.output_device_name,
        info.output_channels,
        info.output_sample_format,
    );
    println!(
        "         rate={} Hz block={} frames ring={} frames ({:.1} ms) prefill={} frames ({:.1} ms) gain_db={:.2}",
        rate,
        info.frames_per_block,
        info.ring_capacity_frames,
        ms(info.ring_capacity_frames, rate),
        info.prefill_frames,
        ms(info.prefill_frames, rate),
        linear_to_db(info.gain),
    );
}

fn print_snapshot(label: &str, elapsed: Duration, snapshot: &MonitorSnapshot) {
    let input = &snapshot.input;
    let output = &snapshot.output;
    println!(
        "{label} t={:.2}s in[cb={} frames={} blocks={} blk={}..{} dropped={} invalid={} peak={:.2}dBFS rms={:.2}dBFS cb_avg={:.3}ms cb_max={:.3}ms] out[cb={} frames={} played={} underrun={} clipped={} blk={}..{} peak={:.2}dBFS rms={:.2}dBFS cb_avg={:.3}ms cb_max={:.3}ms] buffered={} frames ({:.2} ms) stream_errors={}",
        elapsed.as_secs_f64(),
        input.callbacks,
        input.captured_frames,
        input.processed_blocks,
        input.block_frames_min,
        input.block_frames_max,
        input.dropped_frames,
        input.invalid_frames,
        input.peak_dbfs,
        input.rms_dbfs,
        input.average_callback_time.as_secs_f64() * 1_000.0,
        input.max_callback_time.as_secs_f64() * 1_000.0,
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
        snapshot.buffered_frames,
        snapshot.buffered_latency.as_secs_f64() * 1_000.0,
        snapshot.stream_errors,
    );
}

fn parse_sample_rate(value: &str) -> Result<SampleRate, String> {
    let hertz = value
        .parse::<u32>()
        .map_err(|error| format!("invalid sample rate `{value}`: {error}"))?;
    SampleRate::new(hertz).map_err(|error| error.to_string())
}

fn ms(frames: u64, rate: u32) -> f64 {
    frames as f64 * 1_000.0 / f64::from(rate)
}

fn linear_to_db(value: f32) -> f32 {
    if value > 0.0 {
        20.0 * value.log10()
    } else {
        f32::NEG_INFINITY
    }
}

/// Clap value wrapper so the CLI can reuse the core log level enum.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
#[value(rename_all = "lower")]
pub enum LogLevelArg {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

impl From<LogLevelArg> for LogLevel {
    fn from(value: LogLevelArg) -> Self {
        match value {
            LogLevelArg::Error => Self::Error,
            LogLevelArg::Warn => Self::Warn,
            LogLevelArg::Info => Self::Info,
            LogLevelArg::Debug => Self::Debug,
            LogLevelArg::Trace => Self::Trace,
        }
    }
}
