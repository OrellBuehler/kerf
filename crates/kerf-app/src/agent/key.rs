//! The Anthropic API key the in-app agent calls the model with.
//!
//! It is kept in a file of its own beside `settings.json` (`anthropic-api-key`), readable by the user
//! alone, written the way the settings are (a temp file, fsync, rename). It is not a setting: no
//! patch, view, event or MCP tool can carry it, and the page is told only whether one is set. An OS
//! keychain would be better on paper, but none is a dependency here, `keyring` brings D-Bus and the
//! Secret Service on Linux (absent on WSL and most minimal desktops, so a file fallback would be
//! needed anyway), and the MCP bearer token already lives in the settings file on the same terms.

use std::path::PathBuf;

use crate::shell::Host;

const FILE: &str = "anthropic-api-key";
const MIN_LEN: usize = 20;
const MAX_LEN: usize = 512;

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ApiKey(String);

impl ApiKey {
    pub(crate) fn parse(raw: &str) -> Result<Self, String> {
        let key = raw.trim().trim_matches(|c| c == '"' || c == '\'').trim();
        if key.is_empty() {
            return Err("paste your Anthropic API key".to_string());
        }
        if key.len() < MIN_LEN || key.len() > MAX_LEN || !key.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(
                "that does not look like an Anthropic API key (one line, no spaces; they start with sk-ant-)".to_string(),
            );
        }
        Ok(Self(key.to_string()))
    }

    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ApiKey(<redacted>)")
    }
}

fn path(app: &impl Host) -> Option<PathBuf> {
    app.config_dir().map(|dir| dir.join(FILE))
}

pub(crate) fn load(app: &impl Host) -> Option<ApiKey> {
    let text = std::fs::read_to_string(path(app)?).ok()?;
    ApiKey::parse(&text).ok()
}

pub(crate) fn is_set(app: &impl Host) -> bool {
    load(app).is_some()
}

pub(crate) fn save(app: &impl Host, raw: &str) -> Result<(), String> {
    let key = ApiKey::parse(raw)?;
    let file = path(app).ok_or("no config directory available for the API key")?;
    crate::settings::write_atomic(&file, key.expose().as_bytes()).map_err(|e| format!("could not save the API key: {e}"))
}

pub(crate) fn clear(app: &impl Host) -> Result<(), String> {
    let Some(file) = path(app) else { return Ok(()) };
    match std::fs::remove_file(&file) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("could not remove the API key: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::{Headless, Shell};
    use std::sync::{Arc, Mutex};

    const SAMPLE: &str = "sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789";

    fn shell_in(dir: &std::path::Path) -> Shell {
        let project = Arc::new(Mutex::new(kerf_core::Project::open_in_memory().unwrap()));
        let state = crate::AppState::new(
            project,
            Arc::new(std::sync::atomic::AtomicBool::new(true)),
            crate::LaunchSlot::default(),
            Arc::new(kerf_core::ScrubFrames::new(kerf_core::ScrubConfig::default())),
        );
        Shell::Headless(Arc::new(Headless::new(state, Some(dir.to_path_buf()), None)))
    }

    fn scratch() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("kerf-agent-key-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_key_is_trimmed_and_judged_by_its_shape() {
        assert_eq!(ApiKey::parse(&format!("  \"{SAMPLE}\"\n")).unwrap().expose(), SAMPLE);
        for bad in [
            "",
            "   ",
            "short",
            "sk-ant with a space inside it, long enough",
            "sk-ant-\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}",
        ] {
            assert!(ApiKey::parse(bad).is_err(), "{bad:?}");
        }
        assert!(ApiKey::parse(&"k".repeat(MAX_LEN + 1)).is_err());
    }

    #[test]
    fn the_key_never_shows_in_debug_output() {
        let key = ApiKey::parse(SAMPLE).unwrap();
        assert!(!format!("{key:?}").contains("sk-ant"), "{key:?}");
    }

    #[test]
    fn a_saved_key_is_found_again_kept_private_and_removed_on_clear() {
        let dir = scratch();
        let shell = shell_in(&dir);
        assert!(!is_set(&shell));
        save(&shell, &format!(" {SAMPLE} ")).unwrap();
        assert_eq!(load(&shell).unwrap().expose(), SAMPLE);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join(FILE)).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "it is a secret");
        }
        assert!(save(&shell, "nope").is_err());
        assert_eq!(load(&shell).unwrap().expose(), SAMPLE, "a refused key leaves the old one");
        clear(&shell).unwrap();
        clear(&shell).unwrap();
        assert!(!is_set(&shell));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_key_is_in_no_file_the_settings_write() {
        let dir = scratch();
        let shell = shell_in(&dir);
        save(&shell, SAMPLE).unwrap();
        crate::settings::update(&shell, &serde_json::json!({ "cpu_percent": 50 })).unwrap();
        let settings = std::fs::read_to_string(dir.join("settings.json")).unwrap();
        assert!(!settings.contains("sk-ant"), "{settings}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
