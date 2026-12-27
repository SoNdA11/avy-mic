//! Persisted JSON documents.

use std::fs;
use std::path::Path;

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::DesktopError;

/// Loads a document. A missing file yields the default; an unreadable one is
/// kept as `*.invalid` so that saving does not destroy it.
pub(crate) fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    let Ok(text) = fs::read_to_string(path) else {
        return T::default();
    };
    serde_json::from_str(&text).unwrap_or_else(|_| {
        let _ = fs::rename(path, path.with_extension("json.invalid"));
        T::default()
    })
}

/// Replaces a document atomically.
pub(crate) fn save<T: Serialize>(path: &Path, value: &T) -> Result<(), DesktopError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, serde_json::to_vec_pretty(value)?)?;
    fs::rename(temporary, path)?;
    Ok(())
}
