//! Audio host and device enumeration built on CPAL.

use std::fmt;

use cpal::traits::{DeviceTrait, HostTrait};
use cpal::{Host, HostId};

use crate::error::AudioIoError;

/// Direction of an audio stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StreamDirection {
    /// Capture (microphone) stream.
    Input,
    /// Playback stream.
    Output,
}

impl fmt::Display for StreamDirection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Input => "input",
            Self::Output => "output",
        })
    }
}

/// Describes an audio host API compiled into and available on this system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostInfo {
    /// Stable host name, for example `pipewire` or `alsa`.
    pub name: String,
    /// Whether this host is selected when no host is requested explicitly.
    pub is_default: bool,
}

/// Default stream format reported by a device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamFormatInfo {
    /// Sample rate in hertz.
    pub sample_rate: u32,
    /// Number of channels.
    pub channels: u16,
    /// Host sample format label, for example `f32` or `i16`.
    pub sample_format: String,
}

/// Audio device exposed by one host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    /// Stable identifier accepted by [`crate::DeviceSelection::Id`], in `<host>:<device>` form.
    pub id: String,
    /// Human-readable device name.
    pub name: String,
    /// Whether the device can capture audio.
    pub supports_input: bool,
    /// Whether the device can play audio.
    pub supports_output: bool,
    /// Whether the host reports this device as its default input.
    pub is_default_input: bool,
    /// Whether the host reports this device as its default output.
    pub is_default_output: bool,
    /// Default input format when capture is supported and reported.
    pub default_input: Option<StreamFormatInfo>,
    /// Default output format when playback is supported and reported.
    pub default_output: Option<StreamFormatInfo>,
}

/// Devices and metadata reported by one host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceListing {
    /// Host that produced the listing.
    pub host: HostInfo,
    /// Devices in host order.
    pub devices: Vec<DeviceInfo>,
}

/// Converts a CPAL host identifier to its stable lowercase name.
pub(crate) fn host_name(id: HostId) -> String {
    id.to_string()
}

/// Returns the host used when none is requested explicitly.
pub fn default_host_name() -> String {
    host_name(cpal::default_host().id())
}

/// Returns the audio hosts currently available on this system.
pub fn available_hosts() -> Vec<HostInfo> {
    let default = default_host_name();
    cpal::available_hosts()
        .into_iter()
        .map(|id| {
            let name = host_name(id);
            HostInfo {
                is_default: name == default,
                name,
            }
        })
        .collect()
}

/// Parses a host name such as `pipewire` or `alsa` into a CPAL host identifier.
pub(crate) fn parse_host_id(name: &str) -> Result<HostId, AudioIoError> {
    name.parse::<HostId>()
        .map_err(|source| AudioIoError::HostUnavailable {
            host: name.to_owned(),
            source,
        })
}

/// Parses a `<host>:<device>` identifier accepted by [`crate::DeviceSelection::Id`].
pub(crate) fn parse_device_id(value: &str) -> Result<cpal::DeviceId, AudioIoError> {
    value
        .parse::<cpal::DeviceId>()
        .map_err(|source| AudioIoError::InvalidDeviceId {
            device_id: value.to_owned(),
            source,
        })
}

/// Opens a host by identifier.
pub(crate) fn open_host(id: HostId) -> Result<Host, AudioIoError> {
    cpal::host_from_id(id).map_err(|source| AudioIoError::HostUnavailable {
        host: host_name(id),
        source,
    })
}

/// Returns the platform default host.
pub(crate) fn open_default_host() -> Host {
    cpal::default_host()
}

/// Lists the devices of the default host or of the host named in `host`.
///
/// # Errors
/// Returns [`AudioIoError::HostUnavailable`] when an explicit host cannot be opened,
/// or [`AudioIoError::DeviceQuery`] when the host rejects enumeration or a device
/// query.
pub fn list_devices(host: Option<&str>) -> Result<DeviceListing, AudioIoError> {
    let (host, host_name) = match host {
        Some(name) => {
            let id = parse_host_id(name)?;
            (open_host(id)?, host_name(id))
        }
        None => {
            let host = open_default_host();
            let name = host_name(host.id());
            (host, name)
        }
    };

    let default_input_id = host
        .default_input_device()
        .and_then(|device| device.id().ok())
        .map(|id| id.to_string());
    let default_output_id = host
        .default_output_device()
        .and_then(|device| device.id().ok())
        .map(|id| id.to_string());

    let devices = host
        .devices()
        .map_err(|source| AudioIoError::DeviceQuery {
            device: host_name.clone(),
            source,
        })?
        .map(|device| {
            device_info(
                &device,
                default_input_id.as_deref(),
                default_output_id.as_deref(),
            )
        })
        .collect::<Result<Vec<_>, _>>()?;

    let is_default = host_name == default_host_name();
    Ok(DeviceListing {
        host: HostInfo {
            name: host_name,
            is_default,
        },
        devices,
    })
}

fn device_info(
    device: &cpal::Device,
    default_input_id: Option<&str>,
    default_output_id: Option<&str>,
) -> Result<DeviceInfo, AudioIoError> {
    let id = device
        .id()
        .map_err(|source| AudioIoError::DeviceQuery {
            device: "<unknown>".to_owned(),
            source,
        })?
        .to_string();
    let name = device
        .description()
        .map(|description| description.name().to_owned())
        .unwrap_or_else(|_| id.clone());

    Ok(DeviceInfo {
        supports_input: device.supports_input(),
        supports_output: device.supports_output(),
        is_default_input: default_input_id == Some(id.as_str()),
        is_default_output: default_output_id == Some(id.as_str()),
        default_input: device.default_input_config().ok().map(format_info),
        default_output: device.default_output_config().ok().map(format_info),
        id,
        name,
    })
}

fn format_info(config: cpal::SupportedStreamConfig) -> StreamFormatInfo {
    StreamFormatInfo {
        sample_rate: config.sample_rate(),
        channels: config.channels(),
        sample_format: config.sample_format().to_string(),
    }
}
