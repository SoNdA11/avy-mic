//! PipeWire-Pulse virtual microphone modules managed through `pactl`.

use std::io;
use std::process::{Command, ExitStatus, Stdio};

use thiserror::Error;

/// PipeWire-Pulse sink that receives the virtual-microphone mix.
pub const SINK_NAME: &str = "avy_mic_sink";
/// PipeWire-Pulse source exposed to applications as the virtual microphone.
pub const SOURCE_NAME: &str = "avy_mic";
/// CPAL host/device identifier of the created null sink.
pub const SINK_DEVICE_ID: &str = "pipewire:avy_mic_sink";

const SINK_DESCRIPTION: &str = "avy-mic-sink";
const SOURCE_DESCRIPTION: &str = "avy-mic";
/// Property that records which process loaded a module.
const OWNER_PROPERTY: &str = "avymic.pid";

/// Errors from creating or validating the virtual microphone modules.
#[derive(Debug, Error)]
pub enum VirtualMicError {
    /// `pactl` could not be executed.
    #[error("failed to run `pactl {operation}`: {source}")]
    Spawn {
        /// Operation attempted.
        operation: &'static str,
        /// Underlying process spawn error.
        #[source]
        source: io::Error,
    },
    /// `pactl` returned a non-zero exit status.
    #[error("`pactl {operation}` failed with {status}: {stderr}")]
    Failed {
        /// Operation attempted.
        operation: &'static str,
        /// Process exit status.
        status: ExitStatus,
        /// Captured standard error, trimmed.
        stderr: String,
    },
    /// `pactl load-module` did not print a valid module id.
    #[error("`pactl {operation}` returned an invalid module id `{output}`")]
    InvalidModuleId {
        /// Operation attempted.
        operation: &'static str,
        /// Trimmed standard output.
        output: String,
    },
    /// Another avy-mic process already provides the virtual microphone.
    #[error("the virtual microphone is already provided by avy-mic process {pid}")]
    AlreadyRunning {
        /// Process that owns the modules.
        pid: u32,
    },
}

/// Loads the null sink and remap source, unloading both on drop.
pub struct VirtualMic {
    module_ids: Vec<u32>,
}

impl VirtualMic {
    /// Loads `module-null-sink` and `module-remap-source` through `pactl`.
    ///
    /// Modules left behind by a crashed avy-mic process are removed first.
    ///
    /// # Errors
    /// Returns [`VirtualMicError::AlreadyRunning`] when a live avy-mic process
    /// owns the virtual microphone,
    /// [`VirtualMicError::Spawn`] when `pactl` cannot be executed,
    /// [`VirtualMicError::Failed`] when a module load exits non-zero and
    /// [`VirtualMicError::InvalidModuleId`] when its output is not a module id.
    pub fn start() -> Result<Self, VirtualMicError> {
        remove_stale_modules()?;
        let pid = std::process::id();
        let sink_name = format!("sink_name={SINK_NAME}");
        let sink_description =
            format!("sink_properties=device.description={SINK_DESCRIPTION} {OWNER_PROPERTY}={pid}");
        let sink_operation = "load-module module-null-sink";
        let sink_id = load_module(
            "module-null-sink",
            &[
                sink_name.as_str(),
                sink_description.as_str(),
                "rate=48000",
                "channels=2",
            ],
            sink_operation,
        )?;
        let mut virtual_mic = Self {
            module_ids: vec![sink_id],
        };

        let source_name = format!("source_name={SOURCE_NAME}");
        let source_master = format!("master={SINK_NAME}.monitor");
        let source_description = format!(
            "source_properties=device.description={SOURCE_DESCRIPTION} {OWNER_PROPERTY}={pid}"
        );
        let source_operation = "load-module module-remap-source";
        let source_id = load_module(
            "module-remap-source",
            &[
                source_master.as_str(),
                source_name.as_str(),
                source_description.as_str(),
                "rate=48000",
                "channels=2",
            ],
            source_operation,
        )?;
        virtual_mic.module_ids.push(source_id);
        Ok(virtual_mic)
    }

    /// CPAL device identifier used to play the virtual-microphone mix.
    pub const fn sink_device_id() -> &'static str {
        SINK_DEVICE_ID
    }
}

impl Drop for VirtualMic {
    fn drop(&mut self) {
        for &module_id in self.module_ids.iter().rev() {
            let module_id = module_id.to_string();
            match Command::new("pactl")
                .args(["unload-module", &module_id])
                .stdin(Stdio::null())
                .output()
            {
                Ok(output) if output.status.success() => {}
                Ok(output) => eprintln!(
                    "warning: `pactl unload-module {module_id}` failed with {}: {}",
                    output.status,
                    String::from_utf8_lossy(&output.stderr).trim()
                ),
                Err(error) => {
                    eprintln!("warning: failed to run `pactl unload-module {module_id}`: {error}");
                }
            }
        }
    }
}

/// Module of this application found in `pactl list short modules`.
#[derive(Debug, PartialEq, Eq)]
struct ExistingModule {
    id: u32,
    owner: Option<u32>,
}

fn parse_existing_modules(listing: &str) -> Vec<ExistingModule> {
    let names = [
        format!("sink_name={SINK_NAME} "),
        format!("source_name={SOURCE_NAME} "),
    ];
    listing
        .lines()
        .filter(|line| names.iter().any(|name| line.contains(name.as_str())))
        .filter_map(|line| {
            let id = line.split_whitespace().next()?.parse().ok()?;
            let owner = line
                .split_once(&format!("{OWNER_PROPERTY}="))
                .and_then(|(_, rest)| {
                    let digits = rest.split(|c: char| !c.is_ascii_digit()).next()?;
                    digits.parse().ok()
                });
            Some(ExistingModule { id, owner })
        })
        .collect()
}

fn is_running_avy_mic(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/comm"))
        .is_ok_and(|name| name.starts_with("avy-mic"))
}

fn remove_stale_modules() -> Result<(), VirtualMicError> {
    let operation = "list short modules";
    let output = Command::new("pactl")
        .args(["list", "short", "modules"])
        .stdin(Stdio::null())
        .output()
        .map_err(|source| VirtualMicError::Spawn { operation, source })?;
    let modules = parse_existing_modules(&String::from_utf8_lossy(&output.stdout));
    if let Some(pid) = modules
        .iter()
        .filter_map(|module| module.owner)
        .find(|&pid| is_running_avy_mic(pid))
    {
        return Err(VirtualMicError::AlreadyRunning { pid });
    }
    // Dropping the guard unloads the modules in reverse order.
    drop(VirtualMic {
        module_ids: modules.iter().map(|module| module.id).collect(),
    });
    Ok(())
}

fn load_module(
    module: &str,
    parameters: &[&str],
    operation: &'static str,
) -> Result<u32, VirtualMicError> {
    let mut args = vec!["load-module", module];
    args.extend_from_slice(parameters);
    let output = Command::new("pactl")
        .args(&args)
        .stdin(Stdio::null())
        .output()
        .map_err(|source| VirtualMicError::Spawn { operation, source })?;
    if !output.status.success() {
        return Err(VirtualMicError::Failed {
            operation,
            status: output.status,
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_module_id(&stdout, operation)
}

fn parse_module_id(output: &str, operation: &'static str) -> Result<u32, VirtualMicError> {
    let trimmed = output.trim();
    trimmed
        .parse::<u32>()
        .map_err(|_| VirtualMicError::InvalidModuleId {
            operation,
            output: trimmed.to_owned(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPERATION: &str = "load-module test";

    #[test]
    fn parses_module_ids_with_whitespace() {
        assert_eq!(
            parse_module_id("536870916\n", OPERATION).unwrap(),
            536_870_916
        );
        assert_eq!(parse_module_id(" 42 ", OPERATION).unwrap(), 42);
    }

    #[test]
    fn rejects_invalid_module_ids() {
        for output in ["", "abc", "12\n34", "-1", "4294967296"] {
            assert!(matches!(
                parse_module_id(output, OPERATION),
                Err(VirtualMicError::InvalidModuleId { .. })
            ));
        }
    }

    #[test]
    fn recognizes_only_own_modules_and_their_owner() {
        let listing = "\
7\tmodule-null-sink\tsink_name=other sink_properties=x\t
8\tmodule-null-sink\tsink_name=avy_mic_sink sink_properties=device.description=a avymic.pid=42 rate=48000\t
9\tmodule-remap-source\tmaster=avy_mic_sink.monitor source_name=avy_mic rate=48000\t
";
        assert_eq!(
            parse_existing_modules(listing),
            [
                ExistingModule {
                    id: 8,
                    owner: Some(42)
                },
                ExistingModule { id: 9, owner: None },
            ]
        );
        assert!(!is_running_avy_mic(u32::MAX));
    }

    #[test]
    fn sink_device_id_matches_created_sink() {
        assert_eq!(
            VirtualMic::sink_device_id(),
            format!("pipewire:{SINK_NAME}")
        );
    }
}
