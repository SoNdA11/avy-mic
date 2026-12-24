//! Local audio device I/O for avy-mic.
//!
//! This crate wraps CPAL to enumerate audio hosts and devices, capture from an
//! input device, move mono `f32` frames through a bounded lock-free FIFO queue,
//! and play the result on an output device. Callbacks use one producer and one
//! consumer and are allocation-free and lock-free.

#![warn(missing_docs)]

pub mod counters;
pub mod device;
pub mod error;
pub mod monitor;
mod pipeline;
pub mod playback;

pub use counters::{InputDiagnostics, MonitorSnapshot, OutputDiagnostics};
pub use device::{
    DeviceInfo, DeviceListing, HostInfo, StreamFormatInfo, available_hosts, default_host_name,
    list_devices,
};
pub use error::AudioIoError;
pub use monitor::{DeviceSelection, MonitorConfig, MonitorInfo, MonitorSession};
pub use playback::{PlaybackConfig, PlaybackInfo, PlaybackProducer, PlaybackSession};
