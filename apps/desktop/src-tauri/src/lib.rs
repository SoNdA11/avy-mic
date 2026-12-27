//! Tauri backend for the avy-mic desktop application.

#![warn(missing_docs)]

mod error;
mod library;
mod session;
mod settings;
mod state;
mod storage;

use serde::Serialize;
use tauri::{AppHandle, Manager, RunEvent, State};
use tauri_plugin_dialog::DialogExt;

use error::DesktopError;
use settings::Settings;
use state::{AppState, Pad, PairingDetails, Status};

type CommandResult<T> = Result<T, DesktopError>;

const AUDIO_EXTENSIONS: [&str; 7] = ["wav", "mp3", "flac", "ogg", "oga", "m4a", "aac"];

#[derive(Serialize)]
struct OutputDevice {
    id: String,
    name: String,
}

#[tauri::command]
fn get_status(state: State<'_, AppState>) -> CommandResult<Status> {
    state.status()
}

#[tauri::command(async)]
fn start_session(state: State<'_, AppState>) -> CommandResult<()> {
    state.start()
}

#[tauri::command(async)]
fn stop_session(state: State<'_, AppState>) -> CommandResult<()> {
    state.stop()
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> CommandResult<Settings> {
    state.settings()
}

#[tauri::command]
fn update_settings(state: State<'_, AppState>, settings: Settings) -> CommandResult<()> {
    state.update_settings(settings)
}

#[tauri::command]
fn set_muted(state: State<'_, AppState>, muted: bool) -> CommandResult<()> {
    state.set_muted(muted)
}

#[tauri::command]
fn get_pairing(state: State<'_, AppState>) -> CommandResult<Option<PairingDetails>> {
    state.pairing()
}

#[tauri::command]
fn renew_token(state: State<'_, AppState>) -> CommandResult<()> {
    state.renew_token()
}

#[tauri::command(async)]
fn list_outputs() -> CommandResult<Vec<OutputDevice>> {
    let listing = avy_mic_audio_io::list_devices(None)?;
    Ok(listing
        .devices
        .into_iter()
        .filter(|device| device.supports_output)
        .map(|device| OutputDevice {
            id: device.id,
            name: device.name,
        })
        .collect())
}

#[tauri::command]
fn play_pad(state: State<'_, AppState>, id: String) -> CommandResult<()> {
    Ok(state.soundboard().play(&id)?)
}

#[tauri::command]
fn stop_all_pads(state: State<'_, AppState>) {
    state.soundboard().stop_all();
}

/// Lets the user pick files. The dialog runs in the backend so the webview
/// never handles file system paths.
#[tauri::command(async)]
fn import_sounds(app: AppHandle, state: State<'_, AppState>) -> CommandResult<()> {
    let files = app
        .dialog()
        .file()
        .set_title("Add sounds")
        .add_filter("Audio", &AUDIO_EXTENSIONS)
        .blocking_pick_files()
        .unwrap_or_default();
    for file in files {
        let path = file
            .into_path()
            .map_err(|_| DesktopError::Invalid("the selected file is not on this computer"))?;
        state.library()?.import(&path)?;
    }
    Ok(())
}

#[tauri::command(async)]
fn update_pad(state: State<'_, AppState>, pad: Pad) -> CommandResult<()> {
    state.library()?.update(pad.into())
}

#[tauri::command(async)]
fn remove_pad(state: State<'_, AppState>, id: String) -> CommandResult<()> {
    state.library()?.remove(&id)
}

/// Runs the Tauri desktop application event loop.
///
/// # Errors
/// Returns Tauri setup errors.
pub fn run() -> Result<(), tauri::Error> {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let directory = app.path().app_data_dir()?;
            app.manage(AppState::open(&directory)?);
            // Terminating without cleanup would leave the virtual microphone behind.
            let handle = app.handle().clone();
            ctrlc::set_handler(move || handle.exit(0))?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_status,
            start_session,
            stop_session,
            get_settings,
            update_settings,
            set_muted,
            get_pairing,
            renew_token,
            list_outputs,
            play_pad,
            stop_all_pads,
            import_sounds,
            update_pad,
            remove_pad
        ])
        .build(tauri::generate_context!())?
        .run(|app, event| {
            if let RunEvent::Exit = event {
                let _ = app.state::<AppState>().stop();
            }
        });
    Ok(())
}
