//! Reusable host receive session.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use avy_mic_audio::SampleRate;
use avy_mic_audio_io::{
    DeviceSelection, MonitorSnapshot, PlaybackConfig, PlaybackInfo, PlaybackSession,
};
use avy_mic_codec::{AudioDecoder, Block};
use avy_mic_mixer::{Mixer, PeakMeter};
use avy_mic_protocol::{FRAMES_PER_BLOCK, SessionToken};
use avy_mic_stream::{JitterBuffer, JitterStats, Playout, ReceiverStats, StreamReceiver};
use avy_mic_voice::{VoiceProcessor, VoiceSettings};

use crate::error::HostError;
use crate::playout::{Output, RateControl};
use crate::routing::Routing;
use crate::soundboard::SoundboardHandle;
use crate::virtual_mic::VirtualMic;

const VOICE_CHANNEL: usize = 0;
/// Playback queue capacity; the used depth is controlled separately.
const RING_BLOCKS: u32 = 32;
/// Queue depth beyond one callback, in blocks, below which a missing block
/// must be bridged immediately.
const STARVING_MARGIN: f64 = 0.3;
/// Excess latency, in blocks, that is removed by dropping silent blocks.
const TRIM_EXCESS: f64 = 2.0;
/// RMS level under which dropping a block is inaudible (-50 dBFS).
const QUIET_RMS: f32 = 0.003;

/// Largest accepted playout depth (one second).
pub const MAX_DEPTH_BLOCKS: u32 = 100;

/// Parameters for starting a receive session.
#[derive(Clone)]
pub struct ReceiveConfig {
    /// UDP address to bind.
    pub listen: SocketAddr,
    /// Session token authenticating peers.
    pub token: SessionToken,
    /// Audio host name, for example `pipewire` or `alsa`.
    pub host: Option<String>,
    /// Explicit local output device identifier; `None` selects the default.
    pub output: Option<String>,
    /// Which outputs to open and feed.
    pub routing: Routing,
    /// Maximum playout depth in 10 ms blocks.
    pub max_depth_blocks: u32,
    /// Minimum playout depth in 10 ms blocks.
    pub min_depth_blocks: u32,
    /// Pads offered to the client and mixed into the outputs.
    pub soundboard: SoundboardHandle,
    /// Initial values of the settings that can change while running.
    pub live: LiveSettings,
}

/// Settings that can be changed while a session is running.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LiveSettings {
    /// Voice processing parameters.
    pub voice: VoiceSettings,
    /// Whether the microphone signal is silenced; the soundboard stays active.
    pub muted: bool,
}

/// Handle that changes [`LiveSettings`] of a running session.
#[derive(Clone)]
pub struct LiveHandle(Arc<Mutex<LiveSettings>>);

impl LiveHandle {
    /// Applies new settings from the next audio block on.
    pub fn set(&self, settings: LiveSettings) {
        if let Ok(mut current) = self.0.lock() {
            *current = settings;
        }
    }

    fn get(&self) -> Option<LiveSettings> {
        self.0.lock().ok().map(|settings| *settings)
    }
}

impl ReceiveConfig {
    fn validate(&self) -> Result<(), HostError> {
        if self.min_depth_blocks == 0
            || self.min_depth_blocks > self.max_depth_blocks
            || self.max_depth_blocks > MAX_DEPTH_BLOCKS
        {
            return Err(HostError::InvalidConfig(format!(
                "buffer depth must satisfy 1 <= min <= max <= {MAX_DEPTH_BLOCKS} blocks (got min={}, max={})",
                self.min_depth_blocks, self.max_depth_blocks
            )));
        }
        Ok(())
    }
}

/// Backend details of a running receive session.
#[derive(Debug, Clone, PartialEq)]
pub struct ReceiveInfo {
    /// Bound UDP listen address.
    pub listen: SocketAddr,
    /// Active routing.
    pub routing: Routing,
    /// Local monitoring playback session, when enabled.
    pub local_playback: Option<PlaybackInfo>,
    /// Virtual microphone playback session, when enabled.
    pub virtual_mic_playback: Option<PlaybackInfo>,
}

/// Point-in-time diagnostics of a running receive session.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SessionSnapshot {
    /// Stream receiver counters.
    pub receiver: ReceiverStats,
    /// Adaptive jitter buffer counters and current target.
    pub jitter: JitterStats,
    /// Local playback diagnostics, when enabled.
    pub local: Option<MonitorSnapshot>,
    /// Virtual microphone playback diagnostics, when enabled.
    pub virtual_mic: Option<MonitorSnapshot>,
    /// Audio currently buffered between network and device, in milliseconds.
    pub buffered_ms: f64,
    /// Peak meter of the processed voice.
    pub voice_meter: PeakMeter,
    /// Peak meter of the virtual microphone mix.
    pub virtual_mic_meter: PeakMeter,
    /// Peak meter of the local mix.
    pub local_meter: PeakMeter,
}

/// Running authenticated receive session with playback and soundboard.
pub struct ReceiveSession {
    // Outputs are declared before the virtual microphone guard so their
    // streams close before the PipeWire-Pulse modules are unloaded.
    /// Output whose device clock paces the session.
    main: Output,
    /// Local monitor when the virtual microphone is the main output.
    monitor: Option<Output>,
    control: RateControl,
    receiver: StreamReceiver,
    jitter: JitterBuffer,
    decoder: AudioDecoder,
    voice: VoiceProcessor,
    mixer: Mixer,
    live: LiveHandle,
    applied: LiveSettings,
    soundboard: SoundboardHandle,
    advertised: Option<u64>,
    stream_epoch: u64,
    min_depth: usize,
    voice_meter: PeakMeter,
    virtual_mic_meter: PeakMeter,
    local_meter: PeakMeter,
    started: Instant,
    info: ReceiveInfo,
    _virtual_mic: Option<VirtualMic>,
}

impl ReceiveSession {
    /// Binds the UDP receiver and starts the configured outputs.
    ///
    /// # Errors
    /// Returns [`HostError::InvalidConfig`] for inconsistent buffering,
    /// [`HostError::Stream`] when the UDP socket cannot be bound,
    /// [`HostError::VirtualMic`] when the virtual microphone cannot be created,
    /// [`HostError::Playback`] when a playback device cannot be opened and
    /// [`HostError::Codec`] or [`HostError::Mixer`] for engine setup errors.
    pub fn start(config: ReceiveConfig) -> Result<Self, HostError> {
        config.validate()?;
        // Bound first: a busy port must not briefly create audio devices.
        let mut receiver = StreamReceiver::bind(config.listen, config.token)?;
        let listen = receiver.local_addr()?;

        let virtual_mic = config
            .routing
            .virtual_mic_enabled()
            .then(VirtualMic::start)
            .transpose()?;
        let open = |host: Option<String>, output: DeviceSelection| {
            PlaybackSession::start(PlaybackConfig {
                host,
                output,
                sample_rate: SampleRate::HZ_48K,
                frames_per_block: FRAMES_PER_BLOCK as u32,
                ring_blocks: RING_BLOCKS,
                prefill_blocks: 1,
            })
            .map(Output::new)
        };
        let virtual_output = virtual_mic
            .as_ref()
            .map(|_| open(None, DeviceSelection::id(VirtualMic::sink_device_id())))
            .transpose()?;
        let open_local = || {
            open(
                config.host.clone(),
                config
                    .output
                    .clone()
                    .map_or(DeviceSelection::Default, DeviceSelection::id),
            )
        };
        let local_output = config
            .routing
            .local_enabled()
            .then(open_local)
            .transpose()?;

        let playback_info =
            |output: &Option<Output>| output.as_ref().map(|output| output.session.info().clone());
        let info = ReceiveInfo {
            listen,
            routing: config.routing,
            local_playback: playback_info(&local_output),
            virtual_mic_playback: playback_info(&virtual_output),
        };
        let (main, monitor) = match (virtual_output, local_output) {
            (Some(main), monitor) => (main, monitor),
            (None, Some(main)) => (main, None),
            (None, None) => {
                return Err(HostError::InvalidConfig("no output selected".to_owned()));
            }
        };

        let control_soundboard = config.soundboard.clone();
        receiver.set_control_handler(move |message| control_soundboard.execute(&message));

        let mut mixer = Mixer::new(1);
        mixer.channel_mut(VOICE_CHANNEL)?.destination = config.routing.mixer_destination();
        mixer.channel_mut(VOICE_CHANNEL)?.muted = config.live.muted;

        Ok(Self {
            main,
            monitor,
            control: RateControl::default(),
            receiver,
            jitter: JitterBuffer::new(config.min_depth_blocks, config.max_depth_blocks),
            decoder: AudioDecoder::new()?,
            voice: VoiceProcessor::new(config.live.voice),
            mixer,
            live: LiveHandle(Arc::new(Mutex::new(config.live))),
            applied: config.live,
            soundboard: config.soundboard,
            advertised: None,
            stream_epoch: 0,
            min_depth: config.min_depth_blocks as usize,
            voice_meter: PeakMeter::default(),
            virtual_mic_meter: PeakMeter::default(),
            local_meter: PeakMeter::default(),
            started: Instant::now(),
            info,
            _virtual_mic: virtual_mic,
        })
    }

    /// Returns the session backend details.
    pub fn info(&self) -> &ReceiveInfo {
        &self.info
    }

    /// Returns a handle that changes voice and mute settings while running.
    pub fn live(&self) -> LiveHandle {
        self.live.clone()
    }

    /// Waits up to `timeout` for network input and keeps the outputs filled.
    ///
    /// Must be called continuously, with a timeout of a few milliseconds.
    ///
    /// # Errors
    /// Returns [`HostError::Stream`] when the socket fails permanently and
    /// [`HostError::Codec`] when the decoder cannot be reset.
    pub fn step(&mut self, timeout: Duration) -> Result<(), HostError> {
        self.apply_changes()?;
        let packet = self.receiver.poll(timeout)?;
        let epoch = self.receiver.stats().stream_epoch;
        if epoch != self.stream_epoch {
            self.stream_epoch = epoch;
            self.jitter.reset();
            self.decoder.reset()?;
            self.control.restart();
        }
        if let Some(packet) = packet {
            self.jitter.push(packet, self.started.elapsed());
        }
        self.fill_outputs();
        Ok(())
    }

    fn apply_changes(&mut self) -> Result<(), HostError> {
        if let Some(live) = self.live.get().filter(|live| *live != self.applied) {
            self.applied = live;
            self.voice.configure(live.voice);
            self.mixer.channel_mut(VOICE_CHANNEL)?.muted = live.muted;
        }
        if let Some((revision, pads)) = self.soundboard.changes_since(self.advertised) {
            self.advertised = Some(revision);
            self.receiver.set_pads(pads);
        }
        Ok(())
    }

    fn fill_outputs(&mut self) {
        let required = self.main.required_depth();
        self.jitter
            .set_min_target((required.ceil() as usize).max(self.min_depth));
        let starving_depth = self.main.callback_depth() + STARVING_MARGIN;
        // Audio beyond the device's needs waits in the jitter buffer, where
        // late packets can still be sorted in.
        while self.main.depth() + 1.0 <= required {
            let depth = self.jitter.len() as f64 + self.main.depth();
            let starving = self.main.depth() < starving_depth;
            let step = self
                .jitter
                .pop()
                .or_else(|| starving.then(|| self.jitter.stretch()).flatten());
            let Some(step) = step else {
                self.control.restart();
                if !(starving && self.soundboard.is_playing()) {
                    self.voice_meter = PeakMeter::default();
                    break;
                }
                // Pads are audible even while no client is connected.
                self.mix_and_push([0.0; FRAMES_PER_BLOCK], 1.0);
                continue;
            };
            let desired = self.jitter.target_blocks() as f64;
            let excess = self.control.observe(depth, desired);
            let mut block = self.decode(step);
            self.voice.process(&mut block);
            // Pauses in speech are the inaudible place to shed latency.
            if excess >= TRIM_EXCESS && rms(&block) < QUIET_RMS && !self.soundboard.is_playing() {
                self.control.discarded(1.0);
                continue;
            }
            self.voice_meter.update(&block);
            self.mix_and_push(block, RateControl::step(excess));
        }
    }

    fn decode(&mut self, step: Playout) -> Block {
        match step {
            // An authentic client only sends undecodable data by mistake;
            // treating it as loss keeps the stream running.
            Playout::Packet(packet) => self
                .decoder
                .decode(packet.codec, &packet.payload)
                .unwrap_or_else(|_| self.decoder.conceal(None)),
            Playout::Lost { next } => self
                .decoder
                .conceal(next.as_ref().map(|next| (next.codec, &next.payload[..]))),
            Playout::Stretch => self.decoder.conceal(None),
        }
    }

    fn mix_and_push(&mut self, voice: Block, step: f64) {
        let sounds = self.soundboard.mix_block();
        let mut virtual_mic = [0.0; FRAMES_PER_BLOCK];
        let mut local = [0.0; FRAMES_PER_BLOCK];
        self.mixer.mix(&[&voice], &mut virtual_mic, &mut local);
        for (out, sound) in virtual_mic.iter_mut().zip(&sounds.virtual_mic) {
            *out = (*out + sound).clamp(-1.0, 1.0);
        }
        for (out, sound) in local.iter_mut().zip(&sounds.local) {
            *out = (*out + sound).clamp(-1.0, 1.0);
        }
        let routing = self.info.routing;
        if routing.virtual_mic_enabled() {
            self.virtual_mic_meter.update(&virtual_mic);
            self.main.push(&virtual_mic, step);
            if let Some(monitor) = &mut self.monitor {
                self.local_meter.update(&local);
                monitor.push_following(&local);
            }
        } else {
            self.local_meter.update(&local);
            self.main.push(&local, step);
        }
    }

    /// Builds a point-in-time diagnostics snapshot.
    pub fn snapshot(&self) -> SessionSnapshot {
        let main = Some(self.main.session.snapshot());
        let (virtual_mic, local) = if self.info.routing.virtual_mic_enabled() {
            let monitor = self.monitor.as_ref();
            (main, monitor.map(|output| output.session.snapshot()))
        } else {
            (None, main)
        };
        let blocks = self.jitter.len() as f64 + self.main.depth();
        SessionSnapshot {
            receiver: self.receiver.stats(),
            jitter: self.jitter.stats(),
            local,
            virtual_mic,
            buffered_ms: blocks * 10.0,
            voice_meter: self.voice_meter,
            virtual_mic_meter: self.virtual_mic_meter,
            local_meter: self.local_meter,
        }
    }
}

fn rms(block: &Block) -> f32 {
    (block.iter().map(|sample| sample * sample).sum::<f32>() / block.len() as f32).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_buffering_fails_before_opening_devices() {
        for (min_depth_blocks, max_depth_blocks) in [(0, 8), (9, 8), (2, MAX_DEPTH_BLOCKS + 1)] {
            let config = ReceiveConfig {
                listen: "127.0.0.1:0".parse().unwrap(),
                token: SessionToken::generate().unwrap(),
                host: None,
                output: None,
                routing: Routing::LocalOnly,
                max_depth_blocks,
                min_depth_blocks,
                soundboard: SoundboardHandle::new(),
                live: LiveSettings::default(),
            };
            assert!(matches!(
                ReceiveSession::start(config),
                Err(HostError::InvalidConfig(_))
            ));
        }
    }
}
