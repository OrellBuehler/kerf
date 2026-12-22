//! The API keys the in-app agent calls models with, one file per provider.
//!
//! Each is kept in a file of its own beside `settings.json` (`anthropic-api-key`, `openai-api-key`,
//! `custom-api-key`), readable by the user alone, written the way the settings are (a temp file, fsync,
//! rename). It is not a setting: no patch, view, event or MCP tool can carry it, and the page is told only
//! whether one is set. An OS keychain would be better on paper, but none is a dependency here, `keyring`
//! brings D-Bus and the Secret Service on Linux (absent on WSL and most minimal desktops, so a file fallback
//! would be needed anyway), and the MCP bearer token already lives in the settings file on the same terms.
//!
//! The key of a server of the user's own is kept with the origin it was saved for, and read only for that
//! origin: changing the address never sends it to another server.

use std::path::PathBuf;

use super::provider::AgentProvider;
use crate::shell::Host;

const MIN_LEN: usize = 20;
const MAX_LEN: usize = 512;
/// A local server's key is whatever it was started with.
const MAX_OWN_LEN: usize = 4096;

fn file_name(provider: AgentProvider) -> &'static str {
    match provider {
        AgentProvider::Anthropic => "anthropic-api-key",
        AgentProvider::Openai => "openai-api-key",
        AgentProvider::Custom => "custom-api-key",
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ApiKey(String);

impl ApiKey {
    /// `raw` as a key of `provider`: trimmed, unquoted, and shaped like one.
    pub(crate) fn parse(provider: AgentProvider, raw: &str) -> Result<Self, String> {
        let key = raw.trim().trim_matches(|c| c == '"' || c == '\'').trim();
        let (name, hint) = match provider {
            AgentProvider::Anthropic => ("Anthropic", "; they start with sk-ant-"),
            AgentProvider::Openai => ("OpenAI", "; they start with sk-"),
            AgentProvider::Custom => ("server", ""),
        };
        if key.is_empty() {
            return Err(format!("paste your {name} API key"));
        }
        let (min, max) = match provider {
            AgentProvider::Custom => (1, MAX_OWN_LEN),
            _ => (MIN_LEN, MAX_LEN),
        };
        if key.len() < min || key.len() > max || !key.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(match provider {
                AgentProvider::Custom => "that does not look like an API key (one line, no spaces)".to_string(),
                _ => format!("that does not look like an {name} API key (one line, no spaces{hint})"),
            });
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

fn path(app: &impl Host, provider: AgentProvider) -> Option<PathBuf> {
    app.config_dir().map(|dir| dir.join(file_name(provider)))
}

/// The key to send to `origin` as `provider`, if one is stored for it.
pub(crate) fn load(app: &impl Host, provider: AgentProvider, origin: &str) -> Option<ApiKey> {
    let text = std::fs::read_to_string(path(app, provider)?).ok()?;
    let key = match provider {
        AgentProvider::Custom => {
            let (saved_for, key) = text.split_once('\n')?;
            (saved_for == origin).then_some(key)?
        }
        _ => &text,
    };
    ApiKey::parse(provider, key).ok()
}

/// Keep `raw` as the key of `provider`. A server of the user's own needs the origin it is for.
pub(crate) fn save(app: &impl Host, provider: AgentProvider, origin: Option<&str>, raw: &str) -> Result<(), String> {
    let key = ApiKey::parse(provider, raw)?;
    let text = match provider {
        AgentProvider::Custom => {
            let origin = origin.ok_or("set the server URL first: its key is saved for that server alone")?;
            format!("{origin}\n{}", key.expose())
        }
        _ => key.expose().to_string(),
    };
    let file = path(app, provider).ok_or("no config directory available for the API key")?;
    crate::settings::write_atomic(&file, text.as_bytes()).map_err(|e| format!("could not save the API key: {e}"))
}

pub(crate) fn clear(app: &impl Host, provider: AgentProvider) -> Result<(), String> {
    let Some(file) = path(app, provider) else { return Ok(()) };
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
    const ANTHROPIC: AgentProvider = AgentProvider::Anthropic;
    const ANTHROPIC_ORIGIN: &str = "https://api.anthropic.com:443";
    const HOME: &str = "http://localhost:11434";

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

    fn anthropic(shell: &Shell) -> Option<ApiKey> {
        load(shell, ANTHROPIC, ANTHROPIC_ORIGIN)
    }

    #[test]
    fn a_key_is_trimmed_and_judged_by_its_shape() {
        assert_eq!(
            ApiKey::parse(ANTHROPIC, &format!("  \"{SAMPLE}\"\n")).unwrap().expose(),
            SAMPLE
        );
        for bad in [
            "",
            "   ",
            "short",
            "sk-ant with a space inside it, long enough",
            "sk-ant-\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}",
        ] {
            assert!(ApiKey::parse(ANTHROPIC, bad).is_err(), "{bad:?}");
            assert!(ApiKey::parse(AgentProvider::Openai, bad).is_err(), "{bad:?}");
        }
        assert!(ApiKey::parse(ANTHROPIC, &"k".repeat(MAX_LEN + 1)).is_err());
        assert_eq!(ApiKey::parse(AgentProvider::Custom, " ollama ").unwrap().expose(), "ollama");
        for bad in ["", "two words", "line\nbreak"] {
            assert!(ApiKey::parse(AgentProvider::Custom, bad).is_err(), "{bad:?}");
        }
        let said = ApiKey::parse(AgentProvider::Openai, "nope").unwrap_err();
        assert!(said.contains("OpenAI") && !said.contains("nope"), "{said}");
    }

    #[test]
    fn the_key_never_shows_in_debug_output() {
        let key = ApiKey::parse(ANTHROPIC, SAMPLE).unwrap();
        assert!(!format!("{key:?}").contains("sk-ant"), "{key:?}");
    }

    #[test]
    fn a_saved_key_is_found_again_kept_private_and_removed_on_clear() {
        let dir = scratch();
        let shell = shell_in(&dir);
        assert!(anthropic(&shell).is_none());
        save(&shell, ANTHROPIC, None, &format!(" {SAMPLE} ")).unwrap();
        assert_eq!(anthropic(&shell).unwrap().expose(), SAMPLE);
        assert_eq!(
            std::fs::read_to_string(dir.join("anthropic-api-key")).unwrap(),
            SAMPLE,
            "written as it always was"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            save(&shell, AgentProvider::Custom, Some(HOME), "local-key").unwrap();
            for file in ["anthropic-api-key", "custom-api-key"] {
                let mode = std::fs::metadata(dir.join(file)).unwrap().permissions().mode() & 0o777;
                assert_eq!(mode, 0o600, "{file} is a secret");
            }
        }
        assert!(save(&shell, ANTHROPIC, None, "nope").is_err());
        assert_eq!(
            anthropic(&shell).unwrap().expose(),
            SAMPLE,
            "a refused key leaves the old one"
        );
        clear(&shell, ANTHROPIC).unwrap();
        clear(&shell, ANTHROPIC).unwrap();
        assert!(anthropic(&shell).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_custom_key_is_read_only_for_the_origin_it_was_saved_for() {
        let dir = scratch();
        let shell = shell_in(&dir);
        let custom = AgentProvider::Custom;
        assert!(save(&shell, custom, None, "local-key").is_err(), "it needs a server");
        save(&shell, custom, Some(HOME), "local-key").unwrap();
        assert_eq!(load(&shell, custom, HOME).unwrap().expose(), "local-key");
        for other in [
            "http://localhost:11435",
            "https://localhost:11434",
            "http://127.0.0.1:11434",
            "http://evil.example:11434",
            "",
        ] {
            assert!(load(&shell, custom, other).is_none(), "{other}");
        }
        assert!(
            load(&shell, AgentProvider::Openai, HOME).is_none(),
            "another provider's file is its own"
        );
        assert_eq!(
            load(&shell, custom, HOME).unwrap().expose(),
            "local-key",
            "changing back works again"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_key_is_in_no_file_the_settings_write() {
        let dir = scratch();
        let shell = shell_in(&dir);
        save(&shell, ANTHROPIC, None, SAMPLE).unwrap();
        crate::settings::update(&shell, &serde_json::json!({ "cpu_percent": 50 })).unwrap();
        let settings = std::fs::read_to_string(dir.join("settings.json")).unwrap();
        assert!(!settings.contains("sk-ant"), "{settings}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
