//! App preferences — the settings that belong to this machine rather than to a
//! project.
//!
//! A `.kerf` file describes a cut; how much of *your* computer Kerf may take
//! while it renders one is not part of that, and must not travel with the
//! project to another machine. So these live in the platform config directory as
//! plain JSON, are read once at launch and written on every change.
//!
//! Everything here is best-effort: an unreadable, undecodable or malformed file
//! falls back to the defaults rather than refusing to start, because a preference
//! is never worth failing a launch over — but the file is kept (moved aside), not
//! overwritten. A file that is valid JSON but holds a bad value reads field by
//! field: the bad one is its default and the rest are kept. Writes are atomic and
//! serialized, arrive as patches, and reach the disk before they reach the engine.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use serde::de::Error as _;
use serde::{Deserialize, Serialize};

use crate::gpu_preview::block::{GpuBlock, APP_VERSION};
use crate::shell::Host;

/// Set deliberately in the environment, this wins over the stored preference at
/// launch (see [`apply`]).
const CPU_ENV: &str = "KERF_CPU_PERCENT";

/// **Whether the GPU preview is on for someone who never chose.** The one line that flips it. It is `false`
/// until the preview has been seen to work on real hardware on each platform it would turn on for (the test
/// script is in `.claude/plans/gpu-preview-default-on.md`): nothing about its native surface has run on a
/// real GPU yet, and the self-test that guards it checks what the compositor draws, not that the page shows it.
/// Whoever has chosen (`Settings::gpu_preview` is `Some` and `gpu_preview_chosen`) keeps the choice either way,
/// and a platform with no surface technique ([`gpu_preview_default`]) is never turned on by it.
pub const GPU_PREVIEW_DEFAULT_ON: bool = false;

/// **The owner's call, at the flip: does a stored `gpu_preview: false` that no user write of a build that knows
/// "never chose" vouches for follow the default?** Version 0.31.0 wrote `false` for everyone who ever saved a
/// setting, so such a value (`gpu_preview: false`, `gpu_preview_chosen` false) is a default written down for most
/// and a choice for a few, and nothing in the file says which. It is kept distinguishable from a choice made since
/// ([`Settings::gpu_preview_chosen`]) so this can be decided later without having lost the facts. Returns `false`:
/// the value says what it says, so flipping [`GPU_PREVIEW_DEFAULT_ON`] reaches fresh installs and files with no
/// value, and not an existing install that merely saved a setting. Answering `true` re-enables the few who turned
/// it off on purpose (and says so in the release notes); it never touches a `true`, or an off the user wrote
/// since this build.
pub fn legacy_unchosen_false_follows_default() -> bool {
    false
}

/// What the GPU preview is for a user who never chose, on `os` (`std::env::consts::OS`) with the surface
/// technique `choice` (`KERF_GPU_SURFACE`) asks for: `default_on` where the platform has a surface at all, off
/// where it has none (nothing to turn on).
pub fn gpu_preview_default_for(default_on: bool, os: &str, choice: Option<&str>) -> bool {
    // (A value the platform default does not understand is not passed on: `resolve_technique` warns about it, and
    // this is asked for every view of the settings.)
    let choice = choice.map(str::trim).filter(|c| matches!(*c, "off" | "window" | "child"));
    default_on && crate::gpu_preview::resolve_technique(os, choice).technique.is_some()
}

/// Whether the windows of a Linux session are X11's, which is what GTK (so Tauri) will use: `GDK_BACKEND` names the
/// backend it prefers first (`x11`, or `wayland,x11`), else a Wayland session (`WAYLAND_DISPLAY`) is Wayland's and one
/// with only `DISPLAY` is X11's. The surface the preview draws on is a child X11 window, which a Wayland window has no
/// way to have (`Child::create`): the default does not switch on a preview that can only say why it cannot start.
pub fn linux_windows_are_x11(gdk_backend: Option<&str>, wayland_display: Option<&str>, display: Option<&str>) -> bool {
    let set = |v: Option<&str>| v.is_some_and(|v| !v.trim().is_empty());
    match gdk_backend.map(str::trim).filter(|b| !b.is_empty()) {
        Some(backends) => backends.split(',').next().is_some_and(|first| first.trim() == "x11"),
        None => !set(wayland_display) && set(display),
    }
}

/// [`gpu_preview_default_for`] for this process.
pub fn gpu_preview_default() -> bool {
    let os = std::env::consts::OS;
    gpu_preview_default_for(GPU_PREVIEW_DEFAULT_ON, os, std::env::var("KERF_GPU_SURFACE").ok().as_deref())
        && (os != "linux"
            || linux_windows_are_x11(
                std::env::var("GDK_BACKEND").ok().as_deref(),
                std::env::var("WAYLAND_DISPLAY").ok().as_deref(),
                std::env::var("DISPLAY").ok().as_deref(),
            ))
}

/// How the interface writes a time: frame-accurate timecode, or plain seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeDisplay {
    #[default]
    Timecode,
    Seconds,
}

/// The longest the recent-projects list grows.
pub const RECENT_MAX: usize = 10;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Share of the machine one heavy job (analysis, transcription, proxy,
    /// stitch, export) may take, in percent. See `kerf_core::engine::cpu`.
    pub cpu_percent: u8,
    /// Which analyses run by themselves when media is imported: a master switch and
    /// one per kind (silence, scenes, loudness, rhythm, transcript). Replaces the old
    /// `transcribe` flag, which a file written by an older build still carries: see
    /// [`migrate`].
    pub auto_analysis: kerf_core::AutoAnalysis,
    /// The pre-`auto_analysis` transcription flag. Read once to carry an older file
    /// forward and never written back.
    #[serde(skip_serializing)]
    pub transcribe: Option<bool>,
    /// How wide preview proxies are — 720, 1080 or 1280 pixels across, or 0 for none.
    /// The default is what Kerf always made, so its cache stays good.
    pub proxy_size: kerf_core::ProxySize,
    /// Which file the preview decodes: the proxy once it is ready (`auto`), always the
    /// original, or only the proxy (waiting for it). Export always reads the originals.
    pub preview_source: kerf_core::PreviewSource,
    /// Which encoder builds the preview proxies: `software` (x264 on the cores, what Kerf has always
    /// done, the default) or `fast_gpu` (decode, scale and encode on the graphics hardware where this
    /// machine's check passed it, for the sources it can vouch for; anything else, and any failure, is
    /// x264). Opt-in. A value this build does not know reads as `software`. See `kerf_core::proxy::fast_gpu_status`.
    pub proxy_encoder: kerf_core::ProxyEncoder,
    /// Whether the preview shades the delivery safe areas — where a phone's own
    /// UI covers a vertical cut. Off by default: it is a check you turn on,
    /// not a view you cut behind.
    pub safe_areas: bool,
    /// Whether the Preview panel is drawn by the GPU compositor in a native surface where
    /// the plan allows it, instead of FFmpeg's JPEG for every frame. `None`: never chosen, and
    /// [`GPU_PREVIEW_DEFAULT_ON`] decides; `Some` is the user's own word and outranks the default
    /// whichever way it flips. `null` in the file until chosen, so the default can move for those who
    /// never did. (A file an older build wrote holds `false` for everyone who ever saved a setting: it
    /// cannot be told from a choice and is kept as one.)
    pub gpu_preview: Option<bool>,
    /// Whether `gpu_preview` was written by the user in a build that knows "never chose" (a patch of it, since
    /// this field existed), which is what makes a stored `false` a choice and not the default an older build wrote
    /// for everyone ([`legacy_unchosen_false_follows_default`]). App-maintained: a patch cannot write it, and an
    /// older build that rewrites the file keeps it as it found it.
    pub gpu_preview_chosen: bool,
    /// The GPU preview turned itself off on this machine (a crash, a self-test mismatch) and why: see
    /// `gpu_preview::block`. A machine's fact, not a preference: a reset keeps it, any write of
    /// `gpu_preview` drops it, and so does a new version of the app.
    pub gpu_preview_block: Option<GpuBlock>,
    /// How times are written: `timecode` (frame-accurate, the default) or `seconds`.
    pub time_display: TimeDisplay,
    /// Open the project that was open last when Kerf starts without one named on its
    /// command line. Off by default: a launch starts empty.
    pub reopen_last_project: bool,
    /// Whether importing media opens a prompt to tag the new assets (`location: Cumbuco`, `jump`). Off by
    /// default: a first import lands on the clip, and tags are offered where they are shown (the asset
    /// Inspector, the bin's menu). A file that stored a choice keeps it — every save writes every field, so
    /// a stored `true` is a choice as far as this can tell. Only the interface reads it.
    pub ask_tags_on_import: bool,
    /// The `.kerf` files opened or saved most recently, newest first, at most
    /// [`RECENT_MAX`]. Maintained by the app (`record_recent`, `recent`,
    /// `clear_recent`); a settings patch cannot write it.
    pub recent_projects: Vec<String>,
    /// The project that was open when Kerf last had one: set when a project is opened, created
    /// or saved to a file, cleared when a fresh unsaved one takes its place. What
    /// `reopen_last_project` opens. App-maintained like `recent_projects`; a patch cannot write it.
    pub last_open_project: Option<String>,
    /// The workspace arrangement (dockview's serialized layout). Opaque here:
    /// the frontend validates it and falls back to its default layout.
    pub layout: Option<serde_json::Value>,
    /// The color theme. Opaque for the same reason — the frontend owns the
    /// token list, presets and the JSON file format.
    pub theme: Option<serde_json::Value>,
    /// The workspaces: which one is active, the saved arrangement of each, and
    /// the state of the library rail. Opaque like `layout` and `theme` — the
    /// frontend owns the shape, validates it on the way back in and falls back
    /// to its presets. `layout` is kept as the pre-workspaces arrangement the
    /// frontend migrates into the Edit workspace when this is absent.
    pub workspaces: Option<serde_json::Value>,
    /// The keyboard shortcuts the user changed: `{ version, bindings: { <action
    /// id>: [<chord>, …] } }`, only the actions they touched — an untouched one
    /// follows the defaults of the running build. Opaque like the rest: the
    /// frontend owns the action registry, the chord syntax and the migration
    /// between versions, so a new action or a renamed one needs no change here.
    pub keybindings: Option<serde_json::Value>,
    /// The editing defaults — snapping on at launch, the length of a still image and of a title
    /// when one is placed: `{ snap, still_seconds, title_seconds }`. Opaque like the rest: the
    /// frontend owns the shape and clamps what it reads.
    pub editing: Option<serde_json::Value>,
    /// The looks the user saved (a clip's colour, grade and video effects, kept under a name to put on other clips):
    /// `{ version, looks: [{ id, name, color, grade, effects }] }`. Opaque like the rest: the frontend owns the shape and
    /// reads it field by field.
    pub looks: Option<serde_json::Value>,
    // ---- agent / MCP server (owned by `mcp.rs`; keep together) ----
    /// Whether an agent's edits are held back for the user to review before they reach the cut
    /// (the default). The agent-facing `set_settings` tool cannot change it.
    pub agent_review: bool,
    /// Whether the embedded MCP server listens at all.
    pub mcp_enabled: bool,
    /// Where it listens (`host:port`); `None` is `127.0.0.1:7777`. `KERF_MCP_ADDR` in the
    /// environment still overrides it.
    pub mcp_addr: Option<String>,
    /// Whether a request must carry `Authorization: Bearer <mcp_token>`.
    pub mcp_require_token: bool,
    /// The bearer token. Generated on the first start and kept here.
    pub mcp_token: Option<String>,
    /// The model the in-app agent (the chat in the Agent panel) calls on Anthropic. The API key it calls with is
    /// not a setting: it has a file of its own (`agent/key.rs`) that no patch, view or event carries.
    pub agent_model: String,
    /// Which provider the in-app agent calls. This and the four below decide where the user's key, messages
    /// and footage go, so no MCP tool can read the address or change any of them.
    pub agent_provider: crate::agent::AgentProvider,
    /// The model it calls on OpenAI.
    pub agent_openai_model: String,
    /// The address of a server of the user's own (`agent/provider.rs` has its rules), its format and its model.
    pub agent_custom_url: String,
    pub agent_custom_format: crate::agent::AgentFormat,
    pub agent_custom_model: String,
    // ---- end agent / MCP server ----
    /// What the file held that this build could not read into a field: a known setting whose value
    /// is one a newer build wrote (an enum name it does not have, a number out of range), and keys
    /// it does not know at all. Written back as they were until the user changes that setting, so
    /// opening the file in an older build and saving something unrelated costs nothing.
    #[serde(skip)]
    pub(crate) kept: serde_json::Map<String, serde_json::Value>,
}

impl Settings {
    /// Whether the GPU preview is wanted: the user's own word, else the default ([`gpu_preview_default`]).
    pub fn gpu_preview_wanted(&self) -> bool {
        self.gpu_preview_wanted_given(gpu_preview_default())
    }

    /// [`Settings::gpu_preview_wanted`] with the default given: what a user who chose keeps whichever way
    /// the default is set, and what the one who did not gets.
    pub fn gpu_preview_wanted_given(&self, default: bool) -> bool {
        self.gpu_preview_wanted_with(default, legacy_unchosen_false_follows_default())
    }

    /// [`Settings::gpu_preview_wanted_given`] with the legacy question answered as well: `true` stands for the user
    /// (or an older build's default, saved with the settings), `false` for what is unchosen and so follows
    /// `default`. A `true` is a choice in every file (it was never anybody's default); a `false` is one only
    /// when `gpu_preview_chosen` says a user wrote it.
    pub fn gpu_preview_wanted_with(&self, default: bool, legacy_false_follows_default: bool) -> bool {
        match self.gpu_preview {
            None => default,
            Some(true) => true,
            Some(false) if self.gpu_preview_is_legacy_false() && legacy_false_follows_default => default,
            Some(false) => false,
        }
    }

    /// A stored `false` nobody vouches for: written by 0.31.0 as the default, or by a user of it (the file cannot say).
    pub fn gpu_preview_is_legacy_false(&self) -> bool {
        self.gpu_preview == Some(false) && !self.gpu_preview_chosen
    }

    /// The block that applies to this version of the app (a block an earlier version wrote has lapsed).
    pub fn gpu_preview_block_now(&self) -> Option<&GpuBlock> {
        self.gpu_preview_block.as_ref().filter(|b| b.holds_in(APP_VERSION))
    }

    /// Whether the GPU preview is in force: wanted, and not turned off on this machine by a crash. (A
    /// self-test mismatch leaves it on and closes that adapter's gate, which the check keeps.)
    pub fn gpu_preview_in_force(&self) -> bool {
        self.gpu_preview_wanted() && !self.gpu_preview_block_now().is_some_and(|b| b.disables_in(APP_VERSION))
    }
}

/// The token is a secret: a `{:?}` of the settings shows everything else.
impl std::fmt::Debug for Settings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut shown = serde_json::to_value(self).unwrap_or_default();
        if let Some(token) = shown.get_mut("mcp_token").filter(|t| !t.is_null()) {
            *token = serde_json::Value::String("<redacted>".to_string());
        }
        write!(f, "Settings({shown})")
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            cpu_percent: kerf_core::DEFAULT_CPU_PERCENT,
            auto_analysis: kerf_core::AutoAnalysis::default(),
            transcribe: None,
            proxy_size: kerf_core::ProxySize::default(),
            preview_source: kerf_core::PreviewSource::default(),
            proxy_encoder: kerf_core::ProxyEncoder::default(),
            safe_areas: false,
            gpu_preview: None,
            gpu_preview_chosen: false,
            gpu_preview_block: None,
            time_display: TimeDisplay::default(),
            reopen_last_project: false,
            ask_tags_on_import: false,
            recent_projects: Vec::new(),
            last_open_project: None,
            layout: None,
            theme: None,
            workspaces: None,
            keybindings: None,
            editing: None,
            looks: None,
            agent_review: true,
            mcp_enabled: true,
            mcp_addr: None,
            mcp_require_token: true,
            mcp_token: None,
            agent_model: crate::agent::DEFAULT_MODEL.to_string(),
            agent_provider: crate::agent::AgentProvider::default(),
            agent_openai_model: crate::agent::DEFAULT_OPENAI_MODEL.to_string(),
            agent_custom_url: String::new(),
            agent_custom_format: crate::agent::AgentFormat::default(),
            agent_custom_model: String::new(),
            kept: serde_json::Map::new(),
        }
    }
}

/// The safe-area preference in force. Nothing in the engine cares about it, so
/// unlike the CPU budget and the transcription flag it is held here.
static SAFE_AREAS: AtomicBool = AtomicBool::new(false);

pub fn safe_areas() -> bool {
    SAFE_AREAS.load(Ordering::Relaxed)
}

pub fn set_safe_areas(on: bool) {
    SAFE_AREAS.store(on, Ordering::Relaxed);
}

/// Whether an agent's edits wait for review. Every agent entry point reads it (and sets it on the
/// project it locks), so a change applies to the very next agent call. On until a setting says
/// otherwise: that is also what a call that races the startup sees.
static AGENT_REVIEW: AtomicBool = AtomicBool::new(true);

pub fn agent_review() -> bool {
    AGENT_REVIEW.load(Ordering::Relaxed)
}

pub fn set_agent_review(on: bool) {
    AGENT_REVIEW.store(on, Ordering::Relaxed);
}

/// What a settings patch must not do to the agent's door: a bad address or token, or a network
/// address with no token to guard it.
fn check_agent_fields(settings: &Settings) -> Result<(), String> {
    if let Some(addr) = settings.mcp_addr.as_deref() {
        crate::mcp::check_addr(addr)?;
    }
    if let Some(token) = settings.mcp_token.as_deref() {
        crate::mcp::check_token(token)?;
    }
    let addr = settings.mcp_addr.as_deref().unwrap_or(crate::mcp::DEFAULT_ADDR);
    match crate::mcp::bind_problem(addr, settings.mcp_require_token) {
        Some(why) => Err(why),
        None => Ok(()),
    }
}

/// What the settings surface actually shows: the stored preference resolved
/// against the engine, plus the machine it is a share *of*. The UI cannot work
/// out "9 of 12 cores" on its own — a webview's `hardwareConcurrency` is not
/// what ffmpeg sees.
#[derive(Debug, Clone, Serialize)]
pub struct SettingsView {
    pub cpu_percent: u8,
    pub auto_analysis: kerf_core::AutoAnalysis,
    pub proxy_size: kerf_core::ProxySize,
    pub preview_source: kerf_core::PreviewSource,
    pub proxy_encoder: kerf_core::ProxyEncoder,
    pub safe_areas: bool,
    /// The GPU preview as it is in force: what the user chose (or, if they never did, the default), unless
    /// it turned itself off on this machine ([`Settings::gpu_preview_in_force`]).
    pub gpu_preview: bool,
    /// Why it turned itself off, when it did (the page says so once).
    pub gpu_preview_block: Option<GpuBlock>,
    pub time_display: TimeDisplay,
    pub reopen_last_project: bool,
    pub ask_tags_on_import: bool,
    pub recent_projects: Vec<String>,
    pub cpu_cores: usize,
    pub cpu_threads: usize,
    pub cpu_min_percent: u8,
    pub layout: Option<serde_json::Value>,
    pub theme: Option<serde_json::Value>,
    pub workspaces: Option<serde_json::Value>,
    pub keybindings: Option<serde_json::Value>,
    pub editing: Option<serde_json::Value>,
    pub looks: Option<serde_json::Value>,
    pub agent_review: bool,
    pub mcp_enabled: bool,
    pub mcp_addr: Option<String>,
    pub mcp_require_token: bool,
    pub agent_model: String,
    pub agent_provider: crate::agent::AgentProvider,
    pub agent_openai_model: String,
    pub agent_custom_url: String,
    pub agent_custom_format: crate::agent::AgentFormat,
    pub agent_custom_model: String,
}

impl SettingsView {
    /// The engine-held preferences read straight from the engine rather than
    /// from the stored file, so what the dialog shows is what is actually in
    /// force — including an environment override the user set outside the
    /// app. The layout, theme, workspaces and keybindings only exist in the
    /// file, so those come from `stored`.
    pub fn current(stored: &Settings) -> Self {
        // (The cores and the threads that are a share of them: one read of the machine, not two that an affinity change could part.)
        let budget = kerf_core::cpu_budget();
        Self {
            cpu_percent: kerf_core::cpu_percent(),
            auto_analysis: kerf_core::auto_analysis(),
            proxy_size: kerf_core::proxy::proxy_size(),
            preview_source: kerf_core::proxy::preview_source_setting(),
            proxy_encoder: kerf_core::proxy::proxy_encoder(),
            safe_areas: safe_areas(),
            gpu_preview: stored.gpu_preview_in_force(),
            gpu_preview_block: stored.gpu_preview_block_now().cloned(),
            time_display: stored.time_display,
            reopen_last_project: stored.reopen_last_project,
            ask_tags_on_import: stored.ask_tags_on_import,
            recent_projects: stored.recent_projects.clone(),
            cpu_cores: budget.cores(),
            cpu_threads: budget.threads(),
            cpu_min_percent: kerf_core::MIN_CPU_PERCENT,
            layout: stored.layout.clone(),
            theme: stored.theme.clone(),
            workspaces: stored.workspaces.clone(),
            keybindings: stored.keybindings.clone(),
            editing: stored.editing.clone(),
            looks: stored.looks.clone(),
            agent_review: stored.agent_review,
            mcp_enabled: stored.mcp_enabled,
            mcp_addr: stored.mcp_addr.clone(),
            mcp_require_token: stored.mcp_require_token,
            agent_model: stored.agent_model.clone(),
            agent_provider: stored.agent_provider,
            agent_openai_model: stored.agent_openai_model.clone(),
            agent_custom_url: stored.agent_custom_url.clone(),
            agent_custom_format: stored.agent_custom_format,
            agent_custom_model: stored.agent_custom_model.clone(),
        }
    }
}

/// Serializes every read-modify-write of the settings file. The webview writes
/// layout, theme and the toggles from independent call sites, so two patches can
/// be in flight at once; without this the second would load the file before the
/// first had saved and drop its change.
static FILE_LOCK: Mutex<()> = Mutex::new(());

/// The keys a patch may carry — every field of [`Settings`] but `recent_projects`,
/// which the app keeps itself.
const KEYS: [&str; 28] = [
    "cpu_percent",
    "auto_analysis",
    "proxy_size",
    "preview_source",
    "proxy_encoder",
    "safe_areas",
    "gpu_preview",
    "gpu_preview_block",
    "time_display",
    "reopen_last_project",
    "ask_tags_on_import",
    "layout",
    "theme",
    "workspaces",
    "keybindings",
    "editing",
    "looks",
    "agent_review",
    "mcp_enabled",
    "mcp_addr",
    "mcp_require_token",
    "mcp_token",
    "agent_model",
    "agent_provider",
    "agent_openai_model",
    "agent_custom_url",
    "agent_custom_format",
    "agent_custom_model",
];

/// Every key of the settings file this build understands: the patchable ones, the two the app
/// keeps itself, and the retired `transcribe`. Any other key is kept as found ([`Settings::kept`]).
const STORED_KEYS: [&str; 32] = [
    "cpu_percent",
    "auto_analysis",
    "proxy_size",
    "preview_source",
    "proxy_encoder",
    "safe_areas",
    "gpu_preview",
    "gpu_preview_chosen",
    "gpu_preview_block",
    "time_display",
    "reopen_last_project",
    "ask_tags_on_import",
    "layout",
    "theme",
    "workspaces",
    "keybindings",
    "editing",
    "looks",
    "agent_review",
    "mcp_enabled",
    "mcp_addr",
    "mcp_require_token",
    "mcp_token",
    "agent_model",
    "agent_provider",
    "agent_openai_model",
    "agent_custom_url",
    "agent_custom_format",
    "agent_custom_model",
    "recent_projects",
    "last_open_project",
    "transcribe",
];

fn path(app: &impl Host) -> Option<PathBuf> {
    app.config_dir().map(|dir| dir.join("settings.json"))
}

fn sibling(path: &Path, name: &str) -> PathBuf {
    path.with_file_name(name)
}

/// Replace `path` with `bytes` so a crash leaves the old file or the new one,
/// never a truncated one: write a temp file beside it, fsync, rename over.
/// `std::fs::rename` replaces an existing file on every platform (Windows uses
/// `MoveFileExW` with `MOVEFILE_REPLACE_EXISTING`).
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = sibling(path, &format!("settings.tmp-{}", uuid::Uuid::new_v4().simple()));
    let result = (|| {
        let mut file = std::fs::File::create(&tmp)?;
        // The file holds the agent token: readable by the user alone (a no-op on Windows, where the
        // profile directory already is).
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Read the stored preferences, falling back to the defaults for anything
/// missing. A file that cannot be read, is not UTF-8, is not JSON or is not an
/// object is moved aside to `settings.corrupt-<unix-ms>.json` first (the next save
/// would otherwise overwrite someone's imported theme and layout with defaults); a
/// file that parses but holds a bad value for one field keeps the rest ([`parse`]).
fn load_from(file: &Path) -> Settings {
    let bytes = match std::fs::read(file) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Settings::default(),
        Err(e) => {
            move_aside(file, &format!("could not read it: {e}"));
            return Settings::default();
        }
    };
    let parsed = String::from_utf8(bytes)
        .map_err(|e| format!("not valid UTF-8: {e}"))
        .and_then(|raw| parse(&raw).map_err(|e| e.to_string()));
    match parsed {
        Ok(settings) => settings,
        Err(why) => {
            move_aside(file, &why);
            Settings::default()
        }
    }
}

const CORRUPT_PREFIX: &str = "settings.corrupt-";
const RESET_PREFIX: &str = "settings.reset-";

/// How many `settings.corrupt-*` and `settings.reset-*` copies are kept (each kind): enough to find
/// the theme someone lost, few enough that a file that breaks on every launch cannot fill a disk.
const BACKUPS_KEPT: usize = 5;

/// Delete all but the newest [`BACKUPS_KEPT`] backups of one kind (`<prefix><unix-ms>.json`) beside
/// `file`. Best effort: a backup that cannot be removed stays.
fn prune_backups(file: &Path, prefix: &str) {
    let Some(dir) = file.parent() else { return };
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut found: Vec<(u128, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let ms = name.strip_prefix(prefix)?.strip_suffix(".json")?.parse::<u128>().ok()?;
            Some((ms, entry.path()))
        })
        .collect();
    found.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    for (_, path) in found.into_iter().skip(BACKUPS_KEPT) {
        if let Err(e) = std::fs::remove_file(&path) {
            tracing::warn!(error = %e, path = %path.display(), "could not remove an old settings backup");
        }
    }
}

/// Keep an unusable settings file as `settings.corrupt-<unix-ms>.json` beside itself.
fn move_aside(file: &Path, why: &str) {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let aside = sibling(file, &format!("settings.corrupt-{ms}.json"));
    match std::fs::rename(file, &aside) {
        Ok(()) => {
            tracing::warn!(
                error = %why,
                path = %file.display(),
                kept_as = %aside.display(),
                "unusable settings moved aside; using defaults"
            );
            prune_backups(file, CORRUPT_PREFIX);
        }
        Err(re) => tracing::warn!(
            error = %why,
            rename_error = %re,
            path = %file.display(),
            "unusable settings could not be moved aside; using defaults"
        ),
    }
}

/// Read a settings file, carrying an older one forward ([`migrate`]).
///
/// The text must be a JSON object. Past that it is read **field by field**: a value
/// that does not fit its field (an unknown enum name, a number out of the type's range,
/// the wrong JSON type) is logged and leaves that one field at its default, so a
/// hand-edited or newer-build file keeps everything else: theme, layout, shortcuts.
fn parse(raw: &str) -> Result<Settings, serde_json::Error> {
    let serde_json::Value::Object(file) = serde_json::from_str(raw)? else {
        return Err(serde_json::Error::custom("the settings file must hold a JSON object"));
    };
    let mut understood = serde_json::Map::new();
    let mut kept = serde_json::Map::new();
    for (key, value) in file {
        if !STORED_KEYS.contains(&key.as_str()) {
            // A setting this build has never heard of: not a field of ours, but the file's.
            kept.insert(key, value);
            continue;
        }
        let probe = serde_json::Map::from_iter([(key.clone(), value.clone())]);
        match serde_json::from_value::<Settings>(serde_json::Value::Object(probe)) {
            Ok(_) => {
                understood.insert(key, value);
            }
            Err(e) => {
                tracing::warn!(setting = %key, error = %e, "ignoring an invalid setting; its default is used and the stored value is kept");
                kept.insert(key, value);
            }
        }
    }
    let has_auto_analysis = understood.contains_key("auto_analysis");
    let mut settings: Settings = serde_json::from_value(serde_json::Value::Object(understood))?;
    settings.kept = kept;
    migrate(&mut settings, has_auto_analysis);
    keep_agent_door_sound(&mut settings);
    Ok(settings)
}

/// A hand-edited file can hold a token too short to protect anything, or an address the server
/// cannot listen on: the token is made again at the next start, and the address falls back to the
/// default (the same two checks a patch goes through on its way in).
fn keep_agent_door_sound(settings: &mut Settings) {
    if settings
        .mcp_token
        .as_deref()
        .is_some_and(|t| crate::mcp::check_token(t).is_err())
    {
        tracing::warn!("the stored MCP token is too weak to use; a new one is made at the next start");
        settings.mcp_token = None;
    }
    if settings
        .mcp_addr
        .as_deref()
        .is_some_and(|a| crate::mcp::check_addr(a).is_err())
    {
        tracing::warn!("the stored MCP address is not one the server can listen on; the default is used");
        settings.mcp_addr = None;
    }
    if crate::agent::check_model(&settings.agent_model).is_err() {
        tracing::warn!("the stored agent model is not a model id; the default is used");
        settings.agent_model = crate::agent::DEFAULT_MODEL.to_string();
    }
    if crate::agent::check_custom_model(&settings.agent_openai_model).is_err() {
        tracing::warn!("the stored OpenAI model is not a model id; the default is used");
        settings.agent_openai_model = crate::agent::DEFAULT_OPENAI_MODEL.to_string();
    }
    if !settings.agent_custom_model.is_empty() && crate::agent::check_custom_model(&settings.agent_custom_model).is_err() {
        tracing::warn!("the stored custom model is not a model id; none is set");
        settings.agent_custom_model.clear();
    }
    // The address as it would be used, or nothing: a hand-edited one is held to the same rules as a typed one.
    if !settings.agent_custom_url.is_empty() {
        settings.agent_custom_url = match crate::agent::parse_address(&settings.agent_custom_url) {
            Ok(address) => address.base,
            Err(e) => {
                tracing::warn!(error = %e, "the stored server address is not one the assistant sends to; none is set");
                String::new()
            }
        };
    }
}

/// The `transcribe` flag of a file written before `auto_analysis` existed becomes
/// that set's `transcript` switch (everything else stays on, as it always was). A
/// file that has both keeps `auto_analysis`: the newer one is the one the user last
/// touched. Either way the old flag is dropped, so the next save no longer has it.
fn migrate(settings: &mut Settings, has_auto_analysis: bool) {
    if let Some(transcribe) = settings.transcribe.take() {
        if !has_auto_analysis {
            settings.auto_analysis.transcript = transcribe;
        }
    }
}

fn save_to(file: &Path, settings: &Settings) -> Result<(), String> {
    let mut stored = serde_json::to_value(settings).map_err(|e| e.to_string())?;
    if let Some(object) = stored.as_object_mut() {
        // What this build could not read goes back as it was found, over the default it stood in as.
        for (key, value) in &settings.kept {
            object.insert(key.clone(), value.clone());
        }
    }
    let raw = serde_json::to_string_pretty(&stored).map_err(|e| e.to_string())?;
    write_atomic(file, raw.as_bytes()).map_err(|e| format!("could not write settings: {e}"))
}

/// Merge a patch — a JSON object holding only the fields that changed — into
/// `settings`. A field present with `null` clears it (the layout, theme,
/// workspaces and keybindings are nullable); a field left out is untouched.
fn merge(settings: &Settings, patch: &serde_json::Value) -> Result<Settings, String> {
    let serde_json::Value::Object(patch) = patch else {
        return Err("a settings patch must be an object".to_string());
    };
    if let Some(unknown) = patch.keys().find(|k| !KEYS.contains(&k.as_str())) {
        return Err(format!("unknown setting `{unknown}`"));
    }
    let serde_json::Value::Object(mut merged) = serde_json::to_value(settings).map_err(|e| e.to_string())? else {
        return Err("settings did not serialize to an object".to_string());
    };
    for (key, value) in patch {
        merged.insert(key.clone(), value.clone());
    }
    let mut merged: Settings =
        serde_json::from_value(serde_json::Value::Object(merged)).map_err(|e| format!("invalid settings: {e}"))?;
    // A user's word on the preview, on or off, makes the stored value a choice; a null takes it back to nobody
    // having chosen (the default's again).
    if let Some(word) = patch.get("gpu_preview") {
        merged.gpu_preview_chosen = !word.is_null();
    }
    // A setting the patch writes replaces whatever unreadable value the file held for it.
    merged.kept = settings.kept.clone();
    for key in patch.keys() {
        merged.kept.remove(key);
    }
    // ...and so does the word that comes with `gpu_preview` (a hand-edited `gpu_preview_chosen` that was not a boolean
    // was kept as found; the app's own value is what is written now).
    if patch.contains_key("gpu_preview") {
        merged.kept.remove("gpu_preview_chosen");
    }
    if patch.contains_key("agent_model") {
        merged.agent_model = match merged.agent_model.trim() {
            "" => crate::agent::DEFAULT_MODEL.to_string(),
            model => crate::agent::check_model(model)?,
        };
    }
    if patch.contains_key("agent_openai_model") {
        merged.agent_openai_model = match merged.agent_openai_model.trim() {
            "" => crate::agent::DEFAULT_OPENAI_MODEL.to_string(),
            model => crate::agent::check_custom_model(model)?,
        };
    }
    if patch.contains_key("agent_custom_model") {
        merged.agent_custom_model = match merged.agent_custom_model.trim() {
            "" => String::new(),
            model => crate::agent::check_custom_model(model)?,
        };
    }
    if patch.contains_key("agent_custom_url") {
        merged.agent_custom_url = match merged.agent_custom_url.trim() {
            "" => String::new(),
            url => crate::agent::parse_address(url)?.base,
        };
    }
    // Only a patch that touches the agent's door is held to its rules: a stored file with an odd
    // address in it must not stop the theme from being saved.
    if patch.keys().any(|k| k.starts_with("mcp_")) {
        check_agent_fields(&merged)?;
    }
    Ok(merged)
}

/// The stored preferences (see [`load_from`]).
pub fn load(app: &impl Host) -> Settings {
    let Some(file) = path(app) else {
        return Settings::default();
    };
    let _guard = FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    load_from(&file)
}

/// The CPU share as the engine will hold it: the engine clamps to this range, and the
/// clamped number is what is stored, so an out-of-range one is not re-clamped on every launch.
fn clamp_cpu(percent: u8) -> u8 {
    percent.clamp(kerf_core::MIN_CPU_PERCENT, 100)
}

/// Merge `patch` into the stored preferences under the file lock, persist the result
/// and **then** put what changed into force: a write that fails (a full disk, a
/// read-only config directory) is an error and changes nothing, instead of leaving the
/// running app on settings the next launch will not have. Only the fields the patch
/// carries reach the engine: re-applying the stored CPU budget because the layout moved
/// would undo a `KERF_CPU_PERCENT` override.
pub fn update(app: &impl Host, patch: &serde_json::Value) -> Result<Settings, String> {
    let file = path(app).ok_or("no config directory available for settings")?;
    let _guard = FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    update_file(&file, patch)
}

fn update_file(file: &Path, patch: &serde_json::Value) -> Result<Settings, String> {
    let mut merged = merge(&load_from(file), patch)?;
    if patch.get("cpu_percent").is_some() {
        merged.cpu_percent = clamp_cpu(merged.cpu_percent);
    }
    // The user's own word on the preview, either way, outranks what the app decided for itself: the block
    // lapses, and the next frame is a retry. (A patch that carries a block as well is the app writing it.)
    if patch.get("gpu_preview").is_some() && patch.get("gpu_preview_block").is_none() {
        merged.gpu_preview_block = None;
    }
    save_to(file, &merged)?;
    if patch.get("auto_analysis").is_some() {
        kerf_core::set_auto_analysis(merged.auto_analysis);
    }
    if patch.get("proxy_size").is_some() {
        kerf_core::proxy::set_proxy_size(merged.proxy_size);
    }
    if patch.get("preview_source").is_some() {
        kerf_core::proxy::set_preview_source_setting(merged.preview_source);
    }
    if patch.get("proxy_encoder").is_some() {
        kerf_core::proxy::set_proxy_encoder(merged.proxy_encoder);
    }
    if patch.get("safe_areas").is_some() {
        set_safe_areas(merged.safe_areas);
    }
    if patch.get("cpu_percent").is_some() {
        kerf_core::set_cpu_percent(merged.cpu_percent);
    }
    if patch.get("agent_review").is_some() {
        set_agent_review(merged.agent_review);
    }
    // The MCP server follows its own fields (a new address restarts it, a new token applies at once).
    crate::mcp::settings_changed(&merged, patch);
    Ok(merged)
}

/// The preferences a reset starts from: the defaults, with what is not a preference kept
/// (the recent-projects list). The one place to add anything else a reset must not lose.
fn reset_keep(current: &Settings) -> Settings {
    Settings {
        recent_projects: current.recent_projects.clone(),
        last_open_project: current.last_open_project.clone(),
        // The agent's door is not a preference to put back: a reset must not change where the
        // server listens or lock out the clients that hold its token. (The review switch is a
        // preference, and goes back on.)
        mcp_enabled: current.mcp_enabled,
        mcp_addr: current.mcp_addr.clone(),
        mcp_require_token: current.mcp_require_token,
        mcp_token: current.mcp_token.clone(),
        // What the app found out about this machine is not a preference either: a reset must not have the
        // preview that crashed it start again.
        gpu_preview_block: current.gpu_preview_block.clone(),
        ..Settings::default()
    }
}

/// Put every preference back to its default and into force, keeping the old file as
/// `settings.reset-<unix-ms>.json` beside it so a reset is never the end of a theme or a
/// layout. `KERF_CPU_PERCENT` does not hold back an explicit reset.
pub fn reset(app: &impl Host) -> Result<Settings, String> {
    let file = path(app).ok_or("no config directory available for settings")?;
    let _guard = FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    reset_file(&file)
}

fn reset_file(file: &Path) -> Result<Settings, String> {
    let fresh = reset_keep(&load_from(file));
    if file.exists() {
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        match std::fs::copy(file, sibling(file, &format!("{RESET_PREFIX}{ms}.json"))) {
            Ok(_) => prune_backups(file, RESET_PREFIX),
            Err(e) => tracing::warn!(error = %e, "could not keep a copy of the settings being reset"),
        }
    }
    save_to(file, &fresh)?;
    kerf_core::set_auto_analysis(fresh.auto_analysis);
    kerf_core::proxy::set_proxy_size(fresh.proxy_size);
    kerf_core::proxy::set_preview_source_setting(fresh.preview_source);
    kerf_core::proxy::set_proxy_encoder(fresh.proxy_encoder);
    set_safe_areas(fresh.safe_areas);
    set_agent_review(fresh.agent_review);
    kerf_core::set_cpu_percent(fresh.cpu_percent);
    Ok(fresh)
}

/// Where the settings file lives (it may not exist yet).
pub fn file_path(app: &impl Host) -> Option<PathBuf> {
    path(app)
}

// ---- recent projects -------------------------------------------------------

/// Put `path` at the front of `list`: a project opened again moves up rather than
/// appearing twice, and the list never grows past [`RECENT_MAX`].
pub fn push_recent(list: &mut Vec<String>, path: &str) {
    list.retain(|p| p != path);
    list.insert(0, path.to_string());
    list.truncate(RECENT_MAX);
}

/// Drop the entries `exists` says are gone; whether the list changed.
pub fn prune_recent(list: &mut Vec<String>, exists: impl Fn(&Path) -> bool) -> bool {
    let before = list.len();
    list.retain(|p| exists(Path::new(p)));
    list.len() != before
}

/// What a launch with nothing named on its command line should open: the project that was open
/// last ([`Settings::last_open_project`]), when the setting is on and the file is still there. A
/// session that ended on a project nobody had saved reopens nothing. `exists` stats the file: call
/// this off the main thread.
pub fn reopen_target(settings: &Settings, exists: impl Fn(&Path) -> bool) -> Option<String> {
    if !settings.reopen_last_project {
        return None;
    }
    settings.last_open_project.as_ref().filter(|p| exists(Path::new(p))).cloned()
}

/// Edit the stored settings under the file lock and write them back if `edit` says it changed them.
fn edit_stored(app: &impl Host, edit: impl FnOnce(&mut Settings) -> bool) -> Result<Settings, String> {
    let file = path(app).ok_or("no config directory available for settings")?;
    let _guard = FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    edit_stored_file(&file, edit)
}

fn edit_stored_file(file: &Path, edit: impl FnOnce(&mut Settings) -> bool) -> Result<Settings, String> {
    let mut stored = load_from(file);
    if edit(&mut stored) {
        save_to(file, &stored)?;
    }
    Ok(stored)
}

/// Edit the stored list under the file lock and write it back if `edit` says it changed.
fn edit_recent(app: &impl Host, edit: impl FnOnce(&mut Vec<String>) -> bool) -> Result<Vec<String>, String> {
    edit_stored(app, |s| edit(&mut s.recent_projects)).map(|s| s.recent_projects)
}

#[cfg(test)]
fn edit_recent_file(file: &Path, edit: impl FnOnce(&mut Vec<String>) -> bool) -> Result<Vec<String>, String> {
    edit_stored_file(file, |s| edit(&mut s.recent_projects)).map(|s| s.recent_projects)
}

/// Note which project is open now: `Some(path)` is a project that was just opened, created on a
/// file or saved to one (it goes to the front of the recent list and becomes the one a launch
/// reopens); `None` is a fresh project with no file, which a launch has nothing to reopen. Touches
/// the disk: call it off the main thread.
pub fn record_open(app: &impl Host, path: Option<&str>) -> Result<(), String> {
    edit_stored(app, |s| apply_open(s, path)).map(|_| ())
}

/// [`record_open`] on settings in hand; whether anything changed.
fn apply_open(settings: &mut Settings, path: Option<&str>) -> bool {
    let before = (settings.last_open_project.clone(), settings.recent_projects.clone());
    settings.last_open_project = path.map(str::to_string);
    if let Some(path) = path {
        push_recent(&mut settings.recent_projects, path);
    }
    before != (settings.last_open_project.clone(), settings.recent_projects.clone())
}

/// The recent projects, the ones whose file is gone dropped (and forgotten). Stats the files —
/// with the settings lock **released**, since a share that went away can take long to say so and
/// every other settings write would wait behind it — then takes the lock and forgets the ones
/// that were gone. Call it off the main thread.
pub fn recent(app: &impl Host) -> Result<Vec<String>, String> {
    let file = path(app).ok_or("no config directory available for settings")?;
    recent_in(&file, Path::is_file)
}

fn recent_in(file: &Path, exists: impl Fn(&Path) -> bool) -> Result<Vec<String>, String> {
    let listed = {
        let _guard = FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        load_from(file).recent_projects
    };
    let gone = missing_of(&listed, exists);
    let _guard = FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    edit_stored_file(file, |s| {
        prune_recent(&mut s.recent_projects, |p| !gone.iter().any(|g| Path::new(g) == p))
    })
    .map(|s| s.recent_projects)
}

/// The entries of `list` that `exists` denies.
fn missing_of(list: &[String], exists: impl Fn(&Path) -> bool) -> Vec<String> {
    list.iter().filter(|p| !exists(Path::new(p))).cloned().collect()
}

/// Forget every recent project.
pub fn clear_recent(app: &impl Host) -> Result<Vec<String>, String> {
    edit_recent(app, |list| {
        let had = !list.is_empty();
        list.clear();
        had
    })
}

/// Push the preferences into the engine.
///
/// `KERF_CPU_PERCENT` deliberately wins at launch: someone who set it in the
/// environment meant it for this run. Moving the slider afterwards still takes
/// effect — a runtime choice is the newer instruction of the two.
pub fn apply(settings: &Settings) {
    kerf_core::set_auto_analysis(settings.auto_analysis);
    kerf_core::proxy::set_proxy_size(settings.proxy_size);
    kerf_core::proxy::set_preview_source_setting(settings.preview_source);
    kerf_core::proxy::set_proxy_encoder(settings.proxy_encoder);
    set_safe_areas(settings.safe_areas);
    set_agent_review(settings.agent_review);
    if std::env::var_os(CPU_ENV).is_some() {
        tracing::info!(percent = kerf_core::cpu_percent(), "CPU budget set from {CPU_ENV}");
        return;
    }
    let applied = kerf_core::set_cpu_percent(settings.cpu_percent);
    tracing::info!(percent = applied, cores = kerf_core::cpu_cores(), "CPU budget applied");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_file_reads_as_defaults_for_what_it_lacks() {
        let s: Settings = serde_json::from_str(r#"{"cpu_percent": 50}"#).unwrap();
        assert_eq!(s.cpu_percent, 50);
        assert_eq!(s.auto_analysis, kerf_core::AutoAnalysis::default());
        assert_eq!(s.proxy_size, kerf_core::ProxySize::W1280);
        assert_eq!(s.preview_source, kerf_core::PreviewSource::Auto);
        assert_eq!(
            s.proxy_encoder,
            kerf_core::ProxyEncoder::Software,
            "Fast (GPU) proxies are opt-in"
        );
        assert_eq!(s.gpu_preview, None, "nobody has chosen: the default decides");
        assert_eq!(s.gpu_preview_wanted(), gpu_preview_default());
        assert!(s.gpu_preview_block.is_none());
        assert_eq!(s.time_display, TimeDisplay::Timecode);
        assert!(!s.reopen_last_project, "a launch starts empty unless asked otherwise");
        assert!(!s.ask_tags_on_import, "an import opens no tag prompt unless asked to");
        assert!(s.recent_projects.is_empty());
        assert!(s.layout.is_none());
        assert!(s.theme.is_none());
        assert!(s.workspaces.is_none());
        assert!(s.keybindings.is_none());
        assert!(s.editing.is_none());
        assert!(s.looks.is_none());
    }

    #[test]
    fn layout_and_theme_round_trip_untouched() {
        let layout = serde_json::json!({"grid": {"root": {"type": "leaf"}}, "panels": {}});
        let theme = serde_json::json!({"name": "Mine", "version": 1, "colors": {"kerf-500": "#ffffff"}});
        let s = Settings {
            layout: Some(layout.clone()),
            theme: Some(theme.clone()),
            ..Settings::default()
        };
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.layout, Some(layout));
        assert_eq!(back.theme, Some(theme));
    }

    #[test]
    fn workspaces_round_trip_untouched_beside_the_legacy_layout() {
        let layout = serde_json::json!({"grid": {"root": {"type": "leaf"}}, "panels": {}});
        let workspaces = serde_json::json!({
            "active": "color",
            "layouts": {"edit": {"grid": {}, "panels": {}}},
            "library": {"tab": "effects", "collapsed": true}
        });
        let s = Settings {
            layout: Some(layout.clone()),
            workspaces: Some(workspaces.clone()),
            ..Settings::default()
        };
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.workspaces, Some(workspaces.clone()));
        assert_eq!(back.layout, Some(layout));
        // And it is what the webview is handed back.
        assert_eq!(SettingsView::current(&back).workspaces, Some(workspaces));
    }

    #[test]
    fn a_workspaces_patch_changes_only_that_field() {
        let base = Settings {
            cpu_percent: 40,
            layout: Some(serde_json::json!({"grid": 1})),
            theme: Some(serde_json::json!({"name": "Mine"})),
            workspaces: Some(serde_json::json!({"active": "edit"})),
            ..Settings::default()
        };
        let next = serde_json::json!({"active": "audio", "library": {"tab": "audio", "collapsed": false}});
        let merged = merge(&base, &serde_json::json!({ "workspaces": next })).unwrap();
        assert_eq!(merged.workspaces, Some(next));
        assert_eq!(merged.cpu_percent, 40);
        assert_eq!(merged.layout, base.layout);
        assert_eq!(merged.theme, base.theme);
        // A null clears it, back to "never customized".
        let cleared = merge(&merged, &serde_json::json!({"workspaces": null})).unwrap();
        assert!(cleared.workspaces.is_none());
    }

    #[test]
    fn keybindings_round_trip_untouched_and_reach_the_view() {
        let keybindings = serde_json::json!({
            "version": 1,
            "bindings": {"playback.toggle": ["P"], "edit.undo": [], "edit.redo": ["Mod+Shift+Z", "Mod+Y"]}
        });
        let s = Settings {
            keybindings: Some(keybindings.clone()),
            ..Settings::default()
        };
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.keybindings, Some(keybindings.clone()));
        // An empty list is a choice (unbound) and survives as one.
        assert_eq!(SettingsView::current(&back).keybindings, Some(keybindings));
    }

    #[test]
    fn a_keybindings_patch_changes_only_that_field() {
        let base = Settings {
            cpu_percent: 40,
            theme: Some(serde_json::json!({"name": "Mine"})),
            workspaces: Some(serde_json::json!({"active": "edit"})),
            keybindings: Some(serde_json::json!({"version": 1, "bindings": {"tool.razor": ["B"]}})),
            ..Settings::default()
        };
        let next = serde_json::json!({"version": 1, "bindings": {"playback.toggle": ["P"]}});
        let merged = merge(&base, &serde_json::json!({ "keybindings": next })).unwrap();
        assert_eq!(merged.keybindings, Some(next));
        assert_eq!(merged.cpu_percent, 40);
        assert_eq!(merged.theme, base.theme);
        assert_eq!(merged.workspaces, base.workspaces);
        // A patch for something else leaves the shortcuts alone…
        let other = merge(&base, &serde_json::json!({"safe_areas": true})).unwrap();
        assert_eq!(other.keybindings, base.keybindings);
        // …and a null is "back to the defaults".
        let cleared = merge(&merged, &serde_json::json!({"keybindings": null})).unwrap();
        assert!(cleared.keybindings.is_none());
    }

    #[test]
    fn editing_defaults_round_trip_untouched_patch_alone_and_reset() {
        let editing = serde_json::json!({"snap": false, "still_seconds": 8, "title_seconds": 4});
        let s = Settings {
            editing: Some(editing.clone()),
            ..Settings::default()
        };
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.editing, Some(editing.clone()));
        assert_eq!(SettingsView::current(&back).editing, Some(editing.clone()));

        let merged = merge(&Settings::default(), &serde_json::json!({ "editing": editing })).unwrap();
        assert_eq!(merged.editing, Some(editing));
        let other = merge(&merged, &serde_json::json!({"safe_areas": true})).unwrap();
        assert_eq!(other.editing, merged.editing, "another patch leaves the defaults alone");
        let cleared = merge(&merged, &serde_json::json!({"editing": null})).unwrap();
        assert!(cleared.editing.is_none());
        assert!(reset_keep(&merged).editing.is_none(), "a reset puts them back");
    }

    #[test]
    fn saved_looks_round_trip_untouched_patch_alone_and_reset() {
        let looks =
            serde_json::json!({"version": 1, "looks": [{"id": "l-00000000", "name": "Teal", "color": {"contrast": 1.1}}]});
        let s = Settings {
            looks: Some(looks.clone()),
            ..Settings::default()
        };
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.looks, Some(looks.clone()));
        assert_eq!(SettingsView::current(&back).looks, Some(looks.clone()));

        let merged = merge(&Settings::default(), &serde_json::json!({ "looks": looks })).unwrap();
        assert_eq!(merged.looks, Some(looks));
        let other = merge(&merged, &serde_json::json!({"editing": {"snap": false}})).unwrap();
        assert_eq!(other.looks, merged.looks, "another patch leaves the looks alone");
        let cleared = merge(&merged, &serde_json::json!({"looks": null})).unwrap();
        assert!(cleared.looks.is_none());
        assert!(
            reset_keep(&merged).looks.is_none(),
            "a reset clears them, as it does the theme library"
        );
    }

    /// `update_file` and `reset_file` put preferences into force in process-wide statics (the safe areas, the agent-review
    /// switch), so the tests that call them or read those back take turns.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    fn scratch() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kerf-settings-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_patch_changes_only_the_fields_it_carries() {
        let base = Settings {
            cpu_percent: 40,
            layout: Some(serde_json::json!({"grid": 1})),
            theme: Some(serde_json::json!({"name": "Mine"})),
            ..Settings::default()
        };
        let merged = merge(&base, &serde_json::json!({"auto_analysis": {"transcript": false}})).unwrap();
        assert!(!merged.auto_analysis.transcript);
        assert!(merged.auto_analysis.silence, "the rest of the set is its default");
        assert_eq!(merged.cpu_percent, 40);
        assert_eq!(merged.layout, base.layout);
        assert_eq!(merged.theme, base.theme);
    }

    #[test]
    fn the_gpu_preview_is_a_patchable_field_and_reaches_the_view() {
        let base = Settings::default();
        let on = merge(&base, &serde_json::json!({"gpu_preview": true})).unwrap();
        assert_eq!(on.gpu_preview, Some(true));
        assert_eq!(on.cpu_percent, base.cpu_percent, "nothing else moved");
        assert!(SettingsView::current(&on).gpu_preview);
        let off = merge(&on, &serde_json::json!({"gpu_preview": false})).unwrap();
        assert_eq!(off.gpu_preview, Some(false));
        assert!(!SettingsView::current(&off).gpu_preview);
        assert_eq!(SettingsView::current(&base).gpu_preview, gpu_preview_default());
        assert!(merge(&base, &serde_json::json!({"gpu_preview": "yes"})).is_err());
        let back = merge(&on, &serde_json::json!({"gpu_preview": null})).unwrap();
        assert_eq!(back.gpu_preview, None, "a null puts it back to the default");
    }

    #[test]
    fn a_choice_outranks_the_default_whichever_way_it_is_set() {
        for default in [false, true] {
            let never = Settings::default();
            assert_eq!(never.gpu_preview_wanted_given(default), default, "never chose: the default");
            for chose in [false, true] {
                let chosen = Settings {
                    gpu_preview: Some(chose),
                    ..Settings::default()
                };
                assert_eq!(
                    chosen.gpu_preview_wanted_given(default),
                    chose,
                    "default {default}: an explicit {chose} is kept"
                );
            }
        }
    }

    #[test]
    fn the_default_is_for_platforms_that_have_a_surface() {
        for os in ["windows", "linux"] {
            assert!(gpu_preview_default_for(true, os, None), "{os} has a surface technique");
            assert!(!gpu_preview_default_for(false, os, None));
            assert!(
                !gpu_preview_default_for(true, os, Some("off")),
                "KERF_GPU_SURFACE=off leaves nothing to turn on"
            );
        }
        assert!(
            !gpu_preview_default_for(true, "macos", None),
            "nothing is drawn on macOS yet, so the switch does not show on"
        );
        assert!(
            gpu_preview_default_for(true, "macos", Some("window")),
            "unless a developer asks for it"
        );
        assert!(!gpu_preview_default_for(true, "freebsd", None));
    }

    #[test]
    fn a_wayland_session_is_not_turned_on_for_because_its_window_cannot_have_the_surface() {
        // X11: DISPLAY only, or GDK_BACKEND says so first.
        assert!(linux_windows_are_x11(None, None, Some(":0")));
        assert!(linux_windows_are_x11(Some("x11"), Some("wayland-0"), Some(":0")));
        assert!(linux_windows_are_x11(Some("x11,wayland"), Some("wayland-0"), None));
        // Wayland: a Wayland display and nothing saying otherwise, or GDK_BACKEND preferring it.
        assert!(
            !linux_windows_are_x11(None, Some("wayland-0"), Some(":0")),
            "Xwayland is there, GTK uses Wayland"
        );
        assert!(!linux_windows_are_x11(Some("wayland,x11"), None, Some(":0")));
        assert!(!linux_windows_are_x11(Some("wayland"), Some("wayland-0"), Some(":0")));
        // Neither: no window system to speak of.
        assert!(!linux_windows_are_x11(None, None, None));
        assert!(!linux_windows_are_x11(Some(""), Some(""), Some("")));
    }

    #[test]
    fn someone_who_never_chose_has_null_in_the_file_so_the_default_can_move_for_them() {
        let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let dir = scratch();
        let file = dir.join("settings.json");
        save_to(&file, &Settings::default()).unwrap();
        let raw: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert!(raw["gpu_preview"].is_null(), "{raw}");
        assert!(raw["gpu_preview_block"].is_null());
        // A choice is written, and kept by an unrelated patch.
        update_file(&file, &serde_json::json!({"gpu_preview": false})).unwrap();
        update_file(&file, &serde_json::json!({"safe_areas": true})).unwrap();
        let raw: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(raw["gpu_preview"], false, "an explicit off is a choice");
        assert_eq!(load_from(&file).gpu_preview, Some(false));
        // ...and a null takes it back to nobody having chosen.
        update_file(&file, &serde_json::json!({"gpu_preview": null})).unwrap();
        let raw: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert!(raw["gpu_preview"].is_null());
        assert_eq!(load_from(&file).gpu_preview, None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_an_older_build_wrote_keeps_what_it_says_and_stays_distinguishable_from_a_choice() {
        // 0.31.0 wrote `false` for everyone who ever saved a setting: a stored `false` nobody vouches for.
        let legacy_off = parse(r#"{"cpu_percent": 50, "gpu_preview": false}"#).unwrap();
        assert_eq!(legacy_off.gpu_preview, Some(false));
        assert!(!legacy_off.gpu_preview_chosen);
        assert!(legacy_off.gpu_preview_is_legacy_false());
        assert!(
            !legacy_off.gpu_preview_wanted_given(true),
            "it says off, so it is off whatever the default is: the named question answers `keep it off`"
        );
        assert!(
            !legacy_unchosen_false_follows_default(),
            "the owner's call at flip time, not made"
        );
        // The lever exists and is the only thing that moves it.
        assert!(
            legacy_off.gpu_preview_wanted_with(true, true),
            "if the owner says so, it follows the default"
        );
        assert!(!legacy_off.gpu_preview_wanted_with(false, true));
        // `true` was never anybody's default: a choice in every file, whatever the lever says.
        let legacy_on = parse(r#"{"gpu_preview": true}"#).unwrap();
        assert_eq!(legacy_on.gpu_preview, Some(true));
        assert!(!legacy_on.gpu_preview_is_legacy_false());
        for default in [false, true] {
            for lever in [false, true] {
                assert!(legacy_on.gpu_preview_wanted_with(default, lever), "{default} {lever}");
            }
        }
        // Nothing stored: the default.
        let bare = parse(r#"{"cpu_percent": 50}"#).unwrap();
        assert_eq!(bare.gpu_preview, None);
        assert!(!bare.gpu_preview_is_legacy_false());
        assert!(bare.gpu_preview_wanted_given(true));
        assert!(!bare.gpu_preview_wanted_given(false));
    }

    #[test]
    fn a_choice_written_since_is_a_choice_whatever_the_legacy_lever_says() {
        let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let dir = scratch();
        let file = dir.join("settings.json");
        for word in [false, true] {
            let chose = update_file(&file, &serde_json::json!({"gpu_preview": word})).unwrap();
            assert_eq!(chose.gpu_preview, Some(word));
            assert!(chose.gpu_preview_chosen, "a user's write is the provenance");
            assert!(!chose.gpu_preview_is_legacy_false());
            for default in [false, true] {
                for lever in [false, true] {
                    assert_eq!(
                        chose.gpu_preview_wanted_with(default, lever),
                        word,
                        "{word} {default} {lever}"
                    );
                }
            }
            // It is read back from the file as written, and an unrelated save leaves it so.
            update_file(&file, &serde_json::json!({"safe_areas": true})).unwrap();
            let back = load_from(&file);
            assert_eq!((back.gpu_preview, back.gpu_preview_chosen), (Some(word), true));
        }
        // Never choosing: a null is nobody having chosen, and so is a reset.
        let cleared = update_file(&file, &serde_json::json!({"gpu_preview": null})).unwrap();
        assert_eq!((cleared.gpu_preview, cleared.gpu_preview_chosen), (None, false));
        update_file(&file, &serde_json::json!({"gpu_preview": true})).unwrap();
        let fresh = reset_file(&file).unwrap();
        assert_eq!((fresh.gpu_preview, fresh.gpu_preview_chosen), (None, false));
        // The page and an agent cannot write the provenance: it is the app's.
        assert!(merge(&Settings::default(), &serde_json::json!({"gpu_preview_chosen": true})).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_hand_edited_provenance_that_is_not_a_boolean_is_kept_until_the_user_writes_the_setting() {
        let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let dir = scratch();
        let file = dir.join("settings.json");
        std::fs::write(&file, r#"{"gpu_preview": false, "gpu_preview_chosen": "yes"}"#).unwrap();
        let read = load_from(&file);
        assert!(
            !read.gpu_preview_chosen && read.gpu_preview_is_legacy_false(),
            "read as no provenance"
        );
        assert!(read.kept.contains_key("gpu_preview_chosen"));
        // An unrelated save writes it back as found.
        update_file(&file, &serde_json::json!({"safe_areas": true})).unwrap();
        let raw: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(raw["gpu_preview_chosen"], "yes");
        // The user's word on the setting writes the app's own: a boolean, not what was kept.
        update_file(&file, &serde_json::json!({"gpu_preview": false})).unwrap();
        let raw: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(raw["gpu_preview_chosen"], true);
        assert!(load_from(&file).kept.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn this_build_rewriting_a_legacy_file_leaves_the_false_distinguishable() {
        let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let dir = scratch();
        let file = dir.join("settings.json");
        std::fs::write(&file, r#"{"cpu_percent": 50, "gpu_preview": false}"#).unwrap();
        // Any save (a theme, a layout) rewrites every field: the `false` is written again, and is still no choice.
        update_file(&file, &serde_json::json!({"safe_areas": true})).unwrap();
        let raw: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(raw["gpu_preview"], false);
        assert_eq!(raw["gpu_preview_chosen"], false);
        assert!(load_from(&file).gpu_preview_is_legacy_false());
        // The user's word in this build is what changes that.
        update_file(&file, &serde_json::json!({"gpu_preview": false})).unwrap();
        let after = load_from(&file);
        assert!(after.gpu_preview_chosen && !after.gpu_preview_is_legacy_false());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// An older build (0.31.0) reading and writing the file back, as far as the setting goes: `gpu_preview` is a
    /// `bool` there, so what is not one (`null`) and every key it does not know (`gpu_preview_chosen`,
    /// `gpu_preview_block`) are kept as found; `word` is what a user of it writes with the switch.
    fn older_build_rewrites(file: &Path, word: Option<bool>) {
        let mut stored: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        if let Some(word) = word {
            stored.insert("gpu_preview".into(), word.into());
        }
        std::fs::write(file, serde_json::to_string_pretty(&stored).unwrap()).unwrap();
    }

    #[test]
    fn an_older_build_that_rewrites_the_file_keeps_what_says_who_chose() {
        let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let dir = scratch();
        let file = dir.join("settings.json");
        // Never chose (null), a choice off, a choice on: an older build that saves something else leaves each be.
        for (stored, chosen) in [(None, false), (Some(false), true), (Some(true), true)] {
            let patch = serde_json::json!({ "gpu_preview": stored });
            let _ = std::fs::remove_file(&file);
            update_file(&file, &patch).unwrap();
            older_build_rewrites(&file, None);
            let back = load_from(&file);
            assert_eq!((back.gpu_preview, back.gpu_preview_chosen), (stored, chosen), "{stored:?}");
        }
        // The same build's user switches it on and off: its `bool` is the value, the provenance is as it was.
        let _ = std::fs::remove_file(&file);
        update_file(&file, &serde_json::json!({"gpu_preview": false})).unwrap();
        older_build_rewrites(&file, Some(true));
        let on = load_from(&file);
        assert_eq!((on.gpu_preview, on.gpu_preview_chosen), (Some(true), true));
        // A file that was never written by this build has no provenance, and an older build's `false` stays legacy.
        std::fs::write(&file, r#"{"cpu_percent": 50}"#).unwrap();
        older_build_rewrites(&file, Some(false));
        assert!(load_from(&file).gpu_preview_is_legacy_false());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn crash_block(version: &str) -> GpuBlock {
        GpuBlock {
            app_version: version.to_string(),
            ..GpuBlock::crash("it crashed")
        }
    }

    #[test]
    fn a_crash_block_turns_the_preview_off_for_this_version_and_a_mismatch_does_not() {
        let wants = Settings {
            gpu_preview: Some(true),
            gpu_preview_block: Some(crash_block(APP_VERSION)),
            ..Settings::default()
        };
        assert!(wants.gpu_preview_wanted(), "the user's word is still on");
        assert!(!wants.gpu_preview_in_force(), "but it turned itself off here");
        let view = SettingsView::current(&wants);
        assert!(!view.gpu_preview, "the switch shows off");
        assert_eq!(view.gpu_preview_block.as_ref().map(|b| b.reason.as_str()), Some("it crashed"));

        let mismatch = Settings {
            gpu_preview: Some(true),
            gpu_preview_block: Some(GpuBlock::mismatch("a | b | c | d", "draws differently")),
            ..Settings::default()
        };
        assert!(
            mismatch.gpu_preview_in_force(),
            "a mismatch closes one adapter's gate, the check keeps it"
        );
        assert!(SettingsView::current(&mismatch).gpu_preview_block.is_some());

        let lapsed = Settings {
            gpu_preview: Some(true),
            gpu_preview_block: Some(crash_block("0.0.1")),
            ..Settings::default()
        };
        assert!(lapsed.gpu_preview_in_force(), "a new version tries again");
        assert!(
            SettingsView::current(&lapsed).gpu_preview_block.is_none(),
            "and says nothing of the old one"
        );
    }

    #[test]
    fn the_users_word_on_the_setting_lifts_a_block_and_a_write_of_the_block_does_not() {
        let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let dir = scratch();
        let file = dir.join("settings.json");
        let block = serde_json::to_value(crash_block(APP_VERSION)).unwrap();
        update_file(&file, &serde_json::json!({"gpu_preview_block": block})).unwrap();
        assert!(load_from(&file).gpu_preview_block.is_some());
        // The page marks it told: the block stays.
        let mut told = block.clone();
        told["told"] = true.into();
        let after = update_file(&file, &serde_json::json!({"gpu_preview_block": told})).unwrap();
        assert!(after.gpu_preview_block.as_ref().is_some_and(|b| b.told));
        // The user switches the preview on, or off: either way the block lapses.
        for word in [true, false] {
            update_file(&file, &serde_json::json!({"gpu_preview_block": block})).unwrap();
            let after = update_file(&file, &serde_json::json!({"gpu_preview": word})).unwrap();
            assert!(after.gpu_preview_block.is_none(), "{word}");
            assert_eq!(after.gpu_preview, Some(word));
            assert!(load_from(&file).gpu_preview_block.is_none(), "{word}: and the file says so");
        }
        // An unrelated patch leaves it.
        update_file(&file, &serde_json::json!({"gpu_preview_block": block})).unwrap();
        update_file(&file, &serde_json::json!({"safe_areas": true})).unwrap();
        assert!(load_from(&file).gpu_preview_block.is_some());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_reset_keeps_what_the_app_found_out_about_the_machine() {
        let current = Settings {
            gpu_preview: Some(true),
            gpu_preview_block: Some(crash_block(APP_VERSION)),
            ..Settings::default()
        };
        let fresh = reset_keep(&current);
        assert_eq!(
            fresh.gpu_preview, None,
            "the choice is a preference: back to nobody having made it"
        );
        assert!(fresh.gpu_preview_block.is_some(), "the crash is not");
    }

    #[test]
    fn a_block_this_build_cannot_read_is_kept_and_the_rest_is_read() {
        let s =
            parse(r#"{"cpu_percent": 50, "gpu_preview_block": {"kind": "from_the_future", "reason": "r", "app_version": "9"}}"#)
                .unwrap();
        assert_eq!(s.cpu_percent, 50);
        assert!(s.gpu_preview_block.is_none());
        assert!(s.kept.contains_key("gpu_preview_block"), "written back as found");
    }

    #[test]
    fn a_null_in_a_patch_clears_a_field() {
        let base = Settings {
            theme: Some(serde_json::json!({"name": "Mine"})),
            ..Settings::default()
        };
        let merged = merge(&base, &serde_json::json!({"theme": null})).unwrap();
        assert!(merged.theme.is_none());
    }

    #[test]
    fn a_bad_patch_is_refused() {
        let base = Settings::default();
        assert!(merge(&base, &serde_json::json!({"cpu_percnt": 5})).is_err());
        assert!(merge(&base, &serde_json::json!({"cpu_percent": "lots"})).is_err());
        assert!(merge(&base, &serde_json::json!([1])).is_err());
    }

    #[test]
    fn an_atomic_write_replaces_the_file_and_leaves_no_temp() {
        let dir = scratch();
        let file = dir.join("settings.json");
        write_atomic(&file, b"one").unwrap();
        write_atomic(&file, b"two").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "two");
        let names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, vec![std::ffi::OsString::from("settings.json")]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_settings_file_is_readable_by_its_owner_alone() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch();
        let file = dir.join("settings.json");
        save_to(&file, &Settings::default()).unwrap();
        let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "it holds the MCP token");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn save_then_load_round_trips() {
        let dir = scratch();
        let file = dir.join("nested").join("settings.json");
        let keybindings = serde_json::json!({"version": 1, "bindings": {"tool.razor": ["B"]}});
        let s = Settings {
            cpu_percent: 33,
            safe_areas: true,
            gpu_preview: Some(true),
            keybindings: Some(keybindings.clone()),
            ..Settings::default()
        };
        save_to(&file, &s).unwrap();
        let back = load_from(&file);
        assert_eq!(back.cpu_percent, 33);
        assert!(back.safe_areas);
        assert_eq!(back.gpu_preview, Some(true));
        assert_eq!(back.keybindings, Some(keybindings));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn every_stored_field_is_a_known_key() {
        let stored = serde_json::to_value(Settings::default()).unwrap();
        for key in stored.as_object().unwrap().keys() {
            assert!(STORED_KEYS.contains(&key.as_str()), "{key} would be filed under `kept`");
        }
        for key in KEYS {
            assert!(STORED_KEYS.contains(&key), "{key} is patchable but not stored");
        }
    }

    #[test]
    fn every_field_survives_a_save_and_a_load() {
        let dir = scratch();
        let file = dir.join("settings.json");
        let s = Settings {
            cpu_percent: 33,
            auto_analysis: kerf_core::AutoAnalysis {
                scenes: false,
                transcript: false,
                ..kerf_core::AutoAnalysis::default()
            },
            proxy_size: kerf_core::ProxySize::W720,
            preview_source: kerf_core::PreviewSource::ProxyOnly,
            proxy_encoder: kerf_core::ProxyEncoder::FastGpu,
            safe_areas: true,
            gpu_preview: Some(false),
            gpu_preview_chosen: true,
            gpu_preview_block: Some(GpuBlock::mismatch("a | b | c | d", "r")),
            time_display: TimeDisplay::Seconds,
            reopen_last_project: true,
            ask_tags_on_import: true,
            recent_projects: vec!["/a.kerf".to_string(), "/b.kerf".to_string()],
            last_open_project: Some("/a.kerf".to_string()),
            layout: Some(serde_json::json!({"grid": 1})),
            theme: Some(serde_json::json!({"name": "Mine"})),
            workspaces: Some(serde_json::json!({"active": "color"})),
            keybindings: Some(serde_json::json!({"version": 1, "bindings": {"tool.razor": ["B"]}})),
            editing: Some(serde_json::json!({"snap": false, "still_seconds": 8, "title_seconds": 4})),
            looks: Some(serde_json::json!({"version": 1, "looks": [{"id": "l-00000000", "name": "Teal"}]})),
            agent_review: false,
            mcp_enabled: false,
            mcp_addr: Some("127.0.0.1:7788".to_string()),
            mcp_require_token: false,
            mcp_token: Some("a-token-that-is-long-enough-to-keep".to_string()),
            agent_model: "claude-opus-5-5".to_string(),
            agent_provider: crate::agent::AgentProvider::Custom,
            agent_openai_model: "gpt-6-luna".to_string(),
            agent_custom_url: "http://localhost:11434/v1".to_string(),
            agent_custom_format: crate::agent::AgentFormat::Messages,
            agent_custom_model: "qwen3:4b".to_string(),
            ..Settings::default()
        };
        let before = serde_json::to_value(&s).unwrap();
        for (key, value) in before.as_object().unwrap() {
            assert_ne!(
                value,
                &serde_json::to_value(Settings::default()).unwrap()[key],
                "{key} is still its default here, so the round trip would not notice losing it"
            );
        }
        save_to(&file, &s).unwrap();
        let back = load_from(&file);
        assert_eq!(serde_json::to_value(&back).unwrap(), before);
        assert!(
            back.kept.is_empty(),
            "nothing the build owns is filed as unknown: {:?}",
            back.kept
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_assistants_server_settings_are_checked_and_kept_in_one_spelling() {
        use crate::agent::{AgentFormat, AgentProvider};
        let set = |patch: serde_json::Value| merge(&Settings::default(), &patch);
        let s = set(serde_json::json!({
            "agent_provider": "custom",
            "agent_custom_url": " HTTP://LocalHost:11434/v1/ ",
            "agent_custom_format": "messages",
            "agent_custom_model": " hf.co/x/y:Q4_K_M ",
        }))
        .unwrap();
        assert_eq!(s.agent_provider, AgentProvider::Custom);
        assert_eq!(s.agent_custom_url, "http://localhost:11434/v1");
        assert_eq!(s.agent_custom_format, AgentFormat::Messages);
        assert_eq!(s.agent_custom_model, "hf.co/x/y:Q4_K_M");
        assert_eq!(
            set(serde_json::json!({ "agent_custom_url": "  " })).unwrap().agent_custom_url,
            ""
        );
        assert_eq!(
            set(serde_json::json!({ "agent_openai_model": "" }))
                .unwrap()
                .agent_openai_model,
            crate::agent::DEFAULT_OPENAI_MODEL
        );
        for bad in [
            serde_json::json!({ "agent_provider": "gemini" }),
            serde_json::json!({ "agent_custom_format": "grpc" }),
            serde_json::json!({ "agent_custom_url": "http://example.com/v1" }),
            serde_json::json!({ "agent_custom_url": "http://a@localhost" }),
            serde_json::json!({ "agent_custom_model": "two words" }),
            serde_json::json!({ "agent_openai_model": "a b" }),
            serde_json::json!({ "agent_model": "meta-llama/llama-4" }),
            serde_json::json!({ "agent_custom_key": "x" }),
        ] {
            assert!(set(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_hand_edited_server_setting_that_would_be_refused_is_not_used() {
        let read = parse(
            &serde_json::json!({
                "agent_provider": "custom",
                "agent_custom_url": "http://example.com/v1",
                "agent_custom_model": "two words",
                "agent_openai_model": "",
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!((read.agent_custom_url.as_str(), read.agent_custom_model.as_str()), ("", ""));
        assert_eq!(read.agent_openai_model, crate::agent::DEFAULT_OPENAI_MODEL);
        let spelled = parse(r#"{"agent_custom_url":"HTTP://NAS:8080/v1/"}"#).unwrap();
        assert_eq!(spelled.agent_custom_url, "http://nas:8080/v1");
        let newer = parse(r#"{"agent_provider":"gemini"}"#).unwrap();
        assert_eq!(newer.agent_provider, crate::agent::AgentProvider::Anthropic);
        assert_eq!(newer.kept["agent_provider"], "gemini", "a later build's choice is not lost");
    }

    #[test]
    fn a_stored_tag_prompt_choice_wins_over_the_default() {
        assert!(
            !parse("{}").unwrap().ask_tags_on_import,
            "no stored value: the default does not ask"
        );
        assert!(
            parse(r#"{"ask_tags_on_import": true}"#).unwrap().ask_tags_on_import,
            "a file that stored the prompt on keeps it"
        );
        assert!(!parse(r#"{"ask_tags_on_import": false}"#).unwrap().ask_tags_on_import);
    }

    #[test]
    fn a_stored_editing_default_is_read_not_kept() {
        let editing = serde_json::json!({"snap": false, "still_seconds": 8, "title_seconds": 4});
        let s = parse(&serde_json::json!({ "editing": editing }).to_string()).unwrap();
        assert_eq!(s.editing, Some(editing));
        assert!(s.kept.is_empty());
    }

    #[test]
    fn a_corrupt_file_is_moved_aside_not_overwritten() {
        let dir = scratch();
        let file = dir.join("settings.json");
        std::fs::write(&file, "{ \"theme\": {oops").unwrap();
        let loaded = load_from(&file);
        assert_eq!(loaded.cpu_percent, Settings::default().cpu_percent);
        assert!(!file.exists());
        let aside: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("settings.corrupt-") && n.ends_with(".json"))
            .collect();
        assert_eq!(aside.len(), 1);
        assert_eq!(std::fs::read_to_string(dir.join(&aside[0])).unwrap(), "{ \"theme\": {oops");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_missing_file_is_just_the_defaults() {
        let dir = scratch();
        let loaded = load_from(&dir.join("settings.json"));
        assert!(loaded.theme.is_none());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_old_transcribe_flag_becomes_the_transcript_switch_and_is_not_written_back() {
        let off = parse(r#"{"cpu_percent": 40, "transcribe": false}"#).unwrap();
        assert!(!off.auto_analysis.transcript);
        assert!(
            off.auto_analysis.enabled && off.auto_analysis.silence && off.auto_analysis.scenes,
            "everything else stays on, as it always was"
        );
        assert_eq!(off.cpu_percent, 40);
        assert!(off.transcribe.is_none(), "the flag is consumed");
        let saved = serde_json::to_value(&off).unwrap();
        assert!(saved.get("transcribe").is_none(), "the next save drops it: {saved}");
        assert_eq!(saved["auto_analysis"]["transcript"], false);

        let on = parse(r#"{"transcribe": true}"#).unwrap();
        assert!(on.auto_analysis.transcript);

        // A file with neither is the defaults.
        assert_eq!(parse("{}").unwrap().auto_analysis, kerf_core::AutoAnalysis::default());
    }

    #[test]
    fn a_file_that_has_both_keeps_the_newer_auto_analysis() {
        let both = parse(
            r#"{"transcribe": false, "auto_analysis": {"enabled": true, "silence": true, "scenes": true, "loudness": true, "rhythm": true, "transcript": true}}"#,
        )
        .unwrap();
        assert!(
            both.auto_analysis.transcript,
            "the set the user chose last wins over the old flag"
        );
        assert!(both.transcribe.is_none());
    }

    #[test]
    fn analysis_proxy_and_preview_settings_patch_round_trip_and_reach_the_view() {
        let base = Settings::default();
        let merged = merge(
            &base,
            &serde_json::json!({
                "auto_analysis": {"enabled": false, "silence": true, "scenes": false, "loudness": true, "rhythm": true, "transcript": false},
                "proxy_size": 720,
                "preview_source": "proxy_only"
            }),
        )
        .unwrap();
        assert!(!merged.auto_analysis.enabled && !merged.auto_analysis.scenes);
        assert_eq!(merged.proxy_size, kerf_core::ProxySize::W720);
        assert_eq!(merged.preview_source, kerf_core::PreviewSource::ProxyOnly);
        assert_eq!(merged.cpu_percent, base.cpu_percent, "nothing else moved");
        let back: Settings = serde_json::from_str(&serde_json::to_string(&merged).unwrap()).unwrap();
        assert_eq!(back.proxy_size, kerf_core::ProxySize::W720);
        assert_eq!(back.auto_analysis, merged.auto_analysis);
        let view = serde_json::to_value(SettingsView::current(&merged)).unwrap();
        assert!(view.get("transcribe").is_none(), "the old key is gone from the view");
        assert!(view.get("auto_analysis").is_some() && view.get("proxy_size").is_some() && view.get("preview_source").is_some());
        // A size this build does not offer rounds to one it does, and a value that is no
        // number is refused as a bad patch.
        let odd = merge(&base, &serde_json::json!({"proxy_size": 900})).unwrap();
        assert_eq!(odd.proxy_size, kerf_core::ProxySize::W1080);
        assert!(merge(&base, &serde_json::json!({"proxy_size": "big"})).is_err());
        assert!(
            merge(&base, &serde_json::json!({"transcribe": false})).is_err(),
            "the old key is no longer a setting"
        );
        // A stored source this build has not heard of is Auto, not a corrupt file.
        let unknown = parse(r#"{"preview_source": "somewhere_else"}"#).unwrap();
        assert_eq!(unknown.preview_source, kerf_core::PreviewSource::Auto);
    }

    #[test]
    fn the_proxy_encoder_is_an_opt_in_setting_that_patches_stores_and_reads_back() {
        let base = Settings::default();
        assert_eq!(base.proxy_encoder, kerf_core::ProxyEncoder::Software, "off by default");
        // A file written before the setting existed has it off.
        let older: Settings = serde_json::from_str(r#"{"cpu_percent": 50, "proxy_size": 720}"#).unwrap();
        assert_eq!(older.proxy_encoder, kerf_core::ProxyEncoder::Software);
        // A patch turns it on and moves nothing else; it is stored as its name.
        let on = merge(&base, &serde_json::json!({"proxy_encoder": "fast_gpu"})).unwrap();
        assert_eq!(on.proxy_encoder, kerf_core::ProxyEncoder::FastGpu);
        assert_eq!(
            (on.proxy_size, on.preview_source, on.cpu_percent),
            (base.proxy_size, base.preview_source, base.cpu_percent)
        );
        assert_eq!(serde_json::to_value(&on).unwrap()["proxy_encoder"], "fast_gpu");
        let off = merge(&on, &serde_json::json!({"proxy_encoder": "software"})).unwrap();
        assert_eq!(off.proxy_encoder, kerf_core::ProxyEncoder::Software);
        // A name this build does not offer, or a value that is no name, is a bad patch.
        for bad in [
            serde_json::json!("hardware_everything"),
            serde_json::json!(1),
            serde_json::json!(null),
        ] {
            assert!(merge(&base, &serde_json::json!({ "proxy_encoder": bad })).is_err(), "{bad}");
        }
        // The dialog sees it, resolved against the engine (off here).
        let view = serde_json::to_value(SettingsView::current(&on)).unwrap();
        assert_eq!(
            view["proxy_encoder"], "software",
            "the view is what the engine has, not the stored text"
        );
        // It round-trips through the file as every setting does.
        let dir = scratch();
        let file = dir.join("settings.json");
        save_to(&file, &on).unwrap();
        assert_eq!(load_from(&file).proxy_encoder, kerf_core::ProxyEncoder::FastGpu);
        assert!(std::fs::read_to_string(&file)
            .unwrap()
            .contains("\"proxy_encoder\": \"fast_gpu\""));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_proxy_encoder_this_build_does_not_know_reads_as_software_and_is_kept_until_the_user_changes_it() {
        let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let dir = scratch();
        let file = dir.join("settings.json");
        std::fs::write(
            &file,
            r#"{"cpu_percent": 33, "proxy_encoder": "fast_gpu_but_newer", "theme": {"name": "Mine"}}"#,
        )
        .unwrap();
        let s = load_from(&file);
        assert_eq!(
            s.proxy_encoder,
            kerf_core::ProxyEncoder::Software,
            "the default, not a refusal to start"
        );
        assert_eq!(s.cpu_percent, 33, "a good neighbour is kept");
        assert!(file.exists(), "the file is not moved aside for one bad value");
        // An unrelated save carries the newer build's value along untouched...
        update_file(&file, &serde_json::json!({"time_display": "seconds"})).unwrap();
        let on_disk: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(on_disk["proxy_encoder"], "fast_gpu_but_newer");
        assert_eq!(on_disk["time_display"], "seconds");
        // ...until the user chooses (here: software, the value that changes nothing in the engine).
        update_file(&file, &serde_json::json!({"proxy_encoder": "software"})).unwrap();
        let on_disk: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(on_disk["proxy_encoder"], "software");
        assert_eq!(kerf_core::proxy::proxy_encoder(), kerf_core::ProxyEncoder::Software);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_agent_door_is_closed_by_default() {
        let s = Settings::default();
        assert!(s.agent_review, "an agent's edits wait for review");
        assert!(s.mcp_enabled);
        assert!(s.mcp_require_token, "a token is required");
        assert_eq!(s.mcp_addr, None, "the default address is loopback");
        assert_eq!(s.mcp_token, None, "the token is made on the first start");
        let old: Settings = serde_json::from_str(r#"{"cpu_percent": 50}"#).unwrap();
        assert!(
            old.agent_review && old.mcp_require_token,
            "an older file gets the safe values"
        );
    }

    #[test]
    fn every_stored_field_can_be_patched_and_nothing_else() {
        let stored = serde_json::to_value(Settings::default()).unwrap();
        for key in stored.as_object().unwrap().keys() {
            // The recent-projects list and the last open project are the app's own, kept as
            // projects open and save.
            // (And what says whether a stored `gpu_preview` was the user's: the app writes it as the setting is.)
            if key == "recent_projects" || key == "last_open_project" || key == "gpu_preview_chosen" {
                continue;
            }
            assert!(KEYS.contains(&key.as_str()), "`{key}` is a setting but cannot be patched");
        }
        for key in KEYS {
            assert!(stored.get(key).is_some(), "`{key}` can be patched but is not stored");
        }
    }

    #[test]
    fn the_view_shows_the_switches_but_never_the_token() {
        let s = Settings {
            mcp_token: Some("s".repeat(64)),
            agent_review: false,
            ..Settings::default()
        };
        let view = serde_json::to_value(SettingsView::current(&s)).unwrap();
        assert_eq!(view["agent_review"], false);
        assert_eq!(view["mcp_require_token"], true);
        assert!(view.get("mcp_token").is_none(), "{view}");
        assert!(!view.to_string().contains(&"s".repeat(64)));
    }

    #[test]
    fn an_agent_patch_changes_only_its_own_fields() {
        let base = Settings {
            cpu_percent: 40,
            theme: Some(serde_json::json!({"name": "Mine"})),
            ..Settings::default()
        };
        let merged = merge(
            &base,
            &serde_json::json!({"agent_review": false, "mcp_addr": "127.0.0.1:9000"}),
        )
        .unwrap();
        assert!(!merged.agent_review);
        assert_eq!(merged.mcp_addr.as_deref(), Some("127.0.0.1:9000"));
        assert_eq!(merged.cpu_percent, 40);
        assert_eq!(merged.theme, base.theme);
        assert!(merged.mcp_require_token);
        let cleared = merge(&merged, &serde_json::json!({"mcp_addr": null})).unwrap();
        assert_eq!(cleared.mcp_addr, None, "null goes back to the default");
    }

    #[test]
    fn a_bad_address_or_token_is_refused() {
        let base = Settings::default();
        for bad in ["7777", "example.com:80", "", "127.0.0.1"] {
            assert!(merge(&base, &serde_json::json!({ "mcp_addr": bad })).is_err(), "{bad:?}");
        }
        assert!(merge(&base, &serde_json::json!({"mcp_token": "short"})).is_err());
        assert!(merge(&base, &serde_json::json!({"mcp_token": "a".repeat(40)})).is_ok());
        assert!(merge(&base, &serde_json::json!({"mcp_enabled": "yes"})).is_err());
    }

    #[test]
    fn the_server_cannot_be_opened_to_the_network_without_a_token() {
        let base = Settings::default();
        let err = merge(
            &base,
            &serde_json::json!({"mcp_addr": "0.0.0.0:7777", "mcp_require_token": false}),
        )
        .unwrap_err();
        assert!(err.contains("0.0.0.0:7777") && err.contains("token"), "{err}");
        assert!(
            merge(&base, &serde_json::json!({"mcp_addr": "0.0.0.0:7777"})).is_ok(),
            "with the token it may"
        );
        assert!(
            merge(&base, &serde_json::json!({"mcp_require_token": false})).is_ok(),
            "loopback needs none"
        );
        let open = Settings {
            mcp_addr: Some("0.0.0.0:7777".to_string()),
            ..Settings::default()
        };
        let err = merge(&open, &serde_json::json!({"mcp_require_token": false})).unwrap_err();
        assert!(err.contains("token"), "{err}");
    }

    #[test]
    fn a_stored_oddity_does_not_block_an_unrelated_patch() {
        let odd = Settings {
            mcp_addr: Some("not an address".to_string()),
            ..Settings::default()
        };
        let merged = merge(&odd, &serde_json::json!({"safe_areas": true})).unwrap();
        assert!(
            merged.safe_areas,
            "only a patch that touches the agent's door is held to its rules"
        );
    }

    #[test]
    fn the_agent_review_switch_is_one_the_agent_tools_read() {
        let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let before = agent_review();
        set_agent_review(false);
        assert!(!agent_review());
        set_agent_review(true);
        assert!(agent_review());
        set_agent_review(before);
    }

    #[test]
    fn a_bad_value_costs_only_its_own_field() {
        let raw = r#"{
            "cpu_percent": 500,
            "proxy_size": "banana",
            "time_display": "frames",
            "safe_areas": true,
            "reopen_last_project": "yes",
            "ask_tags_on_import": "never",
            "auto_analysis": {"silence": 7},
            "recent_projects": ["/a.kerf", 3],
            "theme": {"name": "Mine"},
            "keybindings": {"version": 1, "bindings": {}},
            "from_a_newer_build": [1, 2]
        }"#;
        let s = parse(raw).unwrap();
        let d = Settings::default();
        assert_eq!(s.cpu_percent, d.cpu_percent, "500 does not fit a percentage");
        assert_eq!(s.proxy_size, d.proxy_size);
        assert_eq!(s.time_display, TimeDisplay::Timecode, "an unknown enum name is the default");
        assert!(!s.reopen_last_project);
        assert!(!s.ask_tags_on_import, "a bad value is the default, which does not ask");
        assert_eq!(s.auto_analysis, d.auto_analysis, "a bad member costs the whole set, no more");
        assert!(s.recent_projects.is_empty());
        assert!(s.safe_areas, "a good neighbour is kept");
        assert_eq!(s.theme, Some(serde_json::json!({"name": "Mine"})));
        assert!(s.keybindings.is_some());
    }

    #[test]
    fn a_lenient_read_keeps_the_good_fields_and_the_file_in_place() {
        let dir = scratch();
        let file = dir.join("settings.json");
        std::fs::write(&file, r#"{"cpu_percent": 33, "time_display": "seconds", "proxy_size": {}}"#).unwrap();
        let s = load_from(&file);
        assert_eq!(s.cpu_percent, 33);
        assert_eq!(s.time_display, TimeDisplay::Seconds);
        assert!(file.exists(), "a file that parses is not moved aside");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn asides(dir: &Path) -> Vec<String> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("settings.corrupt-"))
            .collect()
    }

    #[test]
    fn a_file_that_is_not_text_is_moved_aside_too() {
        let dir = scratch();
        let file = dir.join("settings.json");
        std::fs::write(&file, [0xFF, 0xFE, 0x00, 0x7B, 0x80]).unwrap();
        assert_eq!(load_from(&file).cpu_percent, Settings::default().cpu_percent);
        assert!(!file.exists());
        assert_eq!(asides(&dir).len(), 1, "kept, not deleted");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn json_that_is_not_an_object_is_moved_aside() {
        for raw in ["[1, 2]", "null", "\"settings\"", "", "   "] {
            let dir = scratch();
            let file = dir.join("settings.json");
            std::fs::write(&file, raw).unwrap();
            let _ = load_from(&file);
            assert!(!file.exists(), "{raw:?} should have been moved aside");
            assert_eq!(asides(&dir).len(), 1, "{raw:?}");
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[test]
    fn a_file_that_cannot_be_read_is_moved_aside() {
        let dir = scratch();
        let file = dir.join("settings.json");
        std::fs::create_dir(&file).unwrap();
        let _ = load_from(&file);
        assert!(!file.exists());
        assert_eq!(asides(&dir).len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Everything that puts a patch into force, in one test, taking its turn with the others that touch the
    /// engine's process-wide preferences.
    #[test]
    fn a_patch_is_saved_before_it_is_put_into_force_and_a_reset_goes_back_to_the_defaults() {
        let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let dir = scratch();
        let before = safe_areas();

        // A config "directory" that is a file: the write cannot happen, so nothing changes.
        let blocker = dir.join("blocker");
        std::fs::write(&blocker, "not a directory").unwrap();
        let unwritable = blocker.join("settings.json");
        let err = update_file(&unwritable, &serde_json::json!({"safe_areas": !before})).unwrap_err();
        assert!(err.contains("could not write settings"), "{err}");
        assert_eq!(safe_areas(), before, "a patch that did not reach the disk is not in force");

        let file = dir.join("settings.json");
        let saved = update_file(&file, &serde_json::json!({"safe_areas": !before, "cpu_percent": 3})).unwrap();
        assert_eq!(safe_areas(), !before);
        assert_eq!(
            saved.cpu_percent,
            kerf_core::MIN_CPU_PERCENT,
            "the clamped share is what is stored"
        );
        assert_eq!(load_from(&file).cpu_percent, kerf_core::MIN_CPU_PERCENT);

        edit_recent_file(&file, |l| {
            push_recent(l, "/p/a.kerf");
            true
        })
        .unwrap();
        let fresh = reset_file(&file).unwrap();
        assert_eq!(fresh.cpu_percent, Settings::default().cpu_percent);
        assert!(!safe_areas(), "a reset is in force");
        assert_eq!(
            fresh.recent_projects,
            vec!["/p/a.kerf".to_string()],
            "the recent list is not a preference"
        );
        let on_disk = load_from(&file);
        assert_eq!(on_disk.cpu_percent, Settings::default().cpu_percent);
        let kept: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("settings.reset-"))
            .collect();
        assert_eq!(kept.len(), 1, "the file that was reset is kept: {kept:?}");
        set_safe_areas(before);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_recent_list_moves_a_reopened_project_up_and_stops_at_ten() {
        let mut list: Vec<String> = Vec::new();
        for i in 0..12 {
            push_recent(&mut list, &format!("/p/{i}.kerf"));
        }
        assert_eq!(list.len(), RECENT_MAX);
        assert_eq!(list[0], "/p/11.kerf");
        assert_eq!(list[RECENT_MAX - 1], "/p/2.kerf", "the oldest two fell off");
        push_recent(&mut list, "/p/5.kerf");
        assert_eq!(list[0], "/p/5.kerf");
        assert_eq!(list.iter().filter(|p| *p == "/p/5.kerf").count(), 1, "never twice");
        assert_eq!(list.len(), RECENT_MAX);
    }

    #[test]
    fn missing_projects_are_pruned_and_a_patch_cannot_write_the_list() {
        let mut list = vec!["/p/a.kerf".to_string(), "/p/gone.kerf".to_string(), "/p/b.kerf".to_string()];
        let changed = prune_recent(&mut list, |p| !p.ends_with("gone.kerf"));
        assert!(changed);
        assert_eq!(list, ["/p/a.kerf", "/p/b.kerf"]);
        assert!(!prune_recent(&mut list, |_| true), "nothing to prune is no change");

        assert!(merge(&Settings::default(), &serde_json::json!({"recent_projects": []})).is_err());
        assert!(merge(&Settings::default(), &serde_json::json!({"last_open_project": "/p/a.kerf"})).is_err());
    }

    #[test]
    fn the_recent_list_persists_beside_the_other_settings() {
        let dir = scratch();
        let file = dir.join("settings.json");
        save_to(
            &file,
            &Settings {
                cpu_percent: 44,
                theme: Some(serde_json::json!({"name": "Mine"})),
                ..Settings::default()
            },
        )
        .unwrap();
        let after = edit_recent_file(&file, |l| {
            push_recent(l, "/p/a.kerf");
            push_recent(l, "/p/b.kerf");
            true
        })
        .unwrap();
        assert_eq!(after, ["/p/b.kerf", "/p/a.kerf"]);
        let back = load_from(&file);
        assert_eq!(back.recent_projects, after);
        assert_eq!(back.cpu_percent, 44, "the rest of the file is what it was");
        assert!(back.theme.is_some());
        let cleared = edit_recent_file(&file, |l| {
            l.clear();
            true
        })
        .unwrap();
        assert!(cleared.is_empty());
        assert!(load_from(&file).recent_projects.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reopening_the_last_project_needs_the_setting_and_a_file_that_is_still_there() {
        let mut s = Settings {
            recent_projects: vec!["/p/newer.kerf".to_string(), "/p/b.kerf".to_string()],
            last_open_project: Some("/p/b.kerf".to_string()),
            ..Settings::default()
        };
        let exists = |p: &Path| p.ends_with("b.kerf") || p.ends_with("newer.kerf");
        assert_eq!(reopen_target(&s, exists), None, "off by default");
        s.reopen_last_project = true;
        assert_eq!(
            reopen_target(&s, exists).as_deref(),
            Some("/p/b.kerf"),
            "the one that was open at the end, not the newest of the list"
        );
        assert_eq!(reopen_target(&s, |_| false), None);
        s.last_open_project = None;
        assert_eq!(
            reopen_target(&s, exists),
            None,
            "a session that ended on an unsaved project reopens nothing"
        );
    }

    #[test]
    fn the_last_open_project_follows_open_new_and_save_as() {
        let mut s = Settings::default();
        assert!(apply_open(&mut s, Some("/p/a.kerf")));
        assert_eq!(s.last_open_project.as_deref(), Some("/p/a.kerf"));
        assert!(apply_open(&mut s, Some("/p/b.kerf")));
        assert_eq!(s.recent_projects, ["/p/b.kerf", "/p/a.kerf"]);
        assert!(!apply_open(&mut s, Some("/p/b.kerf")), "the same project again is no change");
        // A fresh unsaved project is open now: there is nothing to reopen, the list stays.
        assert!(apply_open(&mut s, None));
        assert_eq!(s.last_open_project, None);
        assert_eq!(s.recent_projects, ["/p/b.kerf", "/p/a.kerf"]);
        assert!(!apply_open(&mut s, None));
    }

    #[test]
    fn the_last_open_project_is_written_beside_the_rest_and_read_back() {
        let dir = scratch();
        let file = dir.join("settings.json");
        let stored = edit_stored_file(&file, |s| apply_open(s, Some("/p/a.kerf"))).unwrap();
        assert_eq!(stored.last_open_project.as_deref(), Some("/p/a.kerf"));
        assert_eq!(load_from(&file).last_open_project.as_deref(), Some("/p/a.kerf"));
        edit_stored_file(&file, |s| apply_open(s, None)).unwrap();
        assert_eq!(load_from(&file).last_open_project, None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_recent_list_is_checked_against_the_disk_with_the_settings_lock_free() {
        let dir = scratch();
        let file = dir.join("settings.json");
        let (here, gone) = (dir.join("here.kerf"), dir.join("gone.kerf"));
        std::fs::write(&here, "x").unwrap();
        edit_recent_file(&file, |l| {
            push_recent(l, &gone.to_string_lossy());
            push_recent(l, &here.to_string_lossy());
            true
        })
        .unwrap();
        let kept = recent_in(&file, |p| {
            // A stat that is slow (a share that went away) must not hold up other settings writes.
            let free = FILE_LOCK.try_lock().is_ok();
            assert!(free, "the settings lock was held while a file was stat-ed");
            p.is_file()
        })
        .unwrap();
        assert_eq!(kept, [here.to_string_lossy().to_string()]);
        assert_eq!(
            load_from(&file).recent_projects,
            kept,
            "the vanished one is forgotten on disk too"
        );

        // A project opened while the stats were running is not lost to the rewrite.
        edit_recent_file(&file, |l| {
            push_recent(l, &gone.to_string_lossy());
            true
        })
        .unwrap();
        let racing = dir.join("racing.kerf");
        let after = recent_in(&file, |p| {
            if p.ends_with("gone.kerf") {
                edit_stored_file(&file, |s| {
                    push_recent(&mut s.recent_projects, &racing.to_string_lossy());
                    true
                })
                .unwrap();
            }
            p.is_file()
        })
        .unwrap();
        assert!(after.contains(&racing.to_string_lossy().to_string()), "{after:?}");
        assert!(!after.contains(&gone.to_string_lossy().to_string()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_setting_a_newer_build_wrote_survives_a_save_of_something_else() {
        let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let dir = scratch();
        let file = dir.join("settings.json");
        std::fs::write(
            &file,
            r#"{"time_display": "frames", "proxy_size": "huge", "from_a_newer_build": {"a": [1, 2]}, "theme": {"name": "Mine"}}"#,
        )
        .unwrap();
        let loaded = load_from(&file);
        assert_eq!(loaded.time_display, TimeDisplay::Timecode, "the default is what runs");
        assert_eq!(loaded.theme, Some(serde_json::json!({"name": "Mine"})));

        // Something unrelated is saved: the unreadable values are still in the file as they were.
        update_file(&file, &serde_json::json!({"safe_areas": true})).unwrap();
        let on_disk: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(on_disk["time_display"], "frames");
        assert_eq!(on_disk["proxy_size"], "huge");
        assert_eq!(on_disk["from_a_newer_build"], serde_json::json!({"a": [1, 2]}));
        assert_eq!(on_disk["safe_areas"], true);
        assert_eq!(on_disk["theme"]["name"], "Mine");

        // The recent list is edited the same way, through the same save.
        edit_recent_file(&file, |l| {
            push_recent(l, "/p/a.kerf");
            true
        })
        .unwrap();
        let on_disk: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(on_disk["time_display"], "frames");

        // Changing the setting itself replaces the value the file held.
        update_file(&file, &serde_json::json!({"time_display": "seconds"})).unwrap();
        let on_disk: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(on_disk["time_display"], "seconds");
        assert_eq!(on_disk["proxy_size"], "huge", "the other one is untouched");
        assert_eq!(load_from(&file).time_display, TimeDisplay::Seconds);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_the_newest_backups_of_each_kind_are_kept() {
        let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let dir = scratch();
        let file = dir.join("settings.json");
        for ms in 100..112u32 {
            std::fs::write(dir.join(format!("settings.corrupt-{ms}.json")), "x").unwrap();
            std::fs::write(dir.join(format!("settings.reset-{ms}.json")), "x").unwrap();
        }
        std::fs::write(dir.join("settings.corrupt-notanumber.json"), "x").unwrap();
        std::fs::write(&file, "{ not json").unwrap();
        let _ = load_from(&file);

        let names = |prefix: &str| -> Vec<String> {
            let mut found: Vec<String> = std::fs::read_dir(&dir)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|n| n.starts_with(prefix))
                .collect();
            found.sort();
            found
        };
        // The new one (named after now) plus the newest four of the old ones.
        let corrupt = names("settings.corrupt-");
        assert_eq!(
            corrupt.iter().filter(|n| n.ends_with("notanumber.json")).count(),
            1,
            "a file that is not one of ours is left alone: {corrupt:?}"
        );
        assert_eq!(corrupt.len(), BACKUPS_KEPT + 1, "{corrupt:?}");
        assert!(corrupt.iter().all(|n| n.ends_with("notanumber.json") || !n.contains("-100.")));
        assert_eq!(
            names("settings.reset-").len(),
            12,
            "a corrupt file does not touch the reset copies"
        );

        std::fs::write(&file, "{}").unwrap();
        reset_file(&file).unwrap();
        assert_eq!(names("settings.reset-").len(), BACKUPS_KEPT, "{:?}", names("settings.reset-"));
        assert!(
            names("settings.reset-")
                .iter()
                .all(|n| !n.contains("-100.") && !n.contains("-106.")),
            "the oldest went"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_token_does_not_appear_in_a_debug_print() {
        let token = "s3cr3t".repeat(8);
        let s = Settings {
            mcp_token: Some(token.clone()),
            ..Settings::default()
        };
        let shown = format!("{s:?}");
        assert!(!shown.contains(&token), "{shown}");
        assert!(shown.contains("<redacted>") && shown.contains("cpu_percent"), "{shown}");
        assert!(
            !format!("{:?}", Settings::default()).contains("<redacted>"),
            "no token, nothing to hide"
        );
    }

    #[test]
    fn the_new_preferences_are_patchable_and_reach_the_view() {
        let base = Settings::default();
        let merged = merge(
            &base,
            &serde_json::json!({"time_display": "seconds", "reopen_last_project": true, "ask_tags_on_import": true}),
        )
        .unwrap();
        assert_eq!(merged.time_display, TimeDisplay::Seconds);
        assert!(merged.reopen_last_project);
        assert!(merged.ask_tags_on_import);
        let view = serde_json::to_value(SettingsView::current(&merged)).unwrap();
        assert_eq!(view["time_display"], "seconds");
        assert_eq!(view["reopen_last_project"], true);
        assert_eq!(view["ask_tags_on_import"], true);
        assert_eq!(
            serde_json::to_value(SettingsView::current(&base)).unwrap()["ask_tags_on_import"],
            false
        );
        assert_eq!(view["recent_projects"], serde_json::json!([]));
        assert!(merge(&base, &serde_json::json!({"time_display": "ticks"})).is_err());
    }

    #[test]
    fn a_weak_stored_token_or_a_bad_stored_address_is_not_used() {
        let loaded = parse(r#"{"mcp_token": "short", "mcp_addr": "not an address", "cpu_percent": 40}"#).unwrap();
        assert_eq!(loaded.mcp_token, None, "a new token is made at the next start");
        assert_eq!(loaded.mcp_addr, None, "the default address is used");
        assert_eq!(loaded.cpu_percent, 40, "nothing else is lost");
        let good = parse(&format!(
            r#"{{"mcp_token": "{}", "mcp_addr": "127.0.0.1:9000"}}"#,
            "a".repeat(40)
        ))
        .unwrap();
        assert_eq!(good.mcp_token.as_deref(), Some("a".repeat(40).as_str()));
        assert_eq!(good.mcp_addr.as_deref(), Some("127.0.0.1:9000"));
    }

    #[test]
    fn a_reset_keeps_the_agents_door_and_turns_review_back_on() {
        let current = Settings {
            agent_review: false,
            mcp_enabled: false,
            mcp_addr: Some("127.0.0.1:9000".to_string()),
            mcp_require_token: false,
            mcp_token: Some("t".repeat(40)),
            cpu_percent: 30,
            ..Settings::default()
        };
        let fresh = reset_keep(&current);
        assert!(!fresh.mcp_enabled && !fresh.mcp_require_token);
        assert_eq!(fresh.mcp_addr.as_deref(), Some("127.0.0.1:9000"));
        assert_eq!(fresh.mcp_token, current.mcp_token, "clients hold this token");
        assert!(fresh.agent_review, "review is a preference, and goes back on");
        assert_eq!(fresh.cpu_percent, Settings::default().cpu_percent);
    }

    /// The settings file and a webview's patch, mutated: an unreadable one is an error (the file is
    /// moved aside and the defaults used), never a panic.
    #[test]
    fn hostile_settings_never_panic() {
        let stored = r##"{"cpu_percent":75,"auto_analysis":{"enabled":true,"silence":true,"scenes":false,"loudness":true,"rhythm":true,"transcript":false},"transcribe":true,"proxy_size":1080,"preview_source":"proxy","safe_areas":true,"gpu_preview":false,"layout":{"grid":{"root":{"type":"branch","data":[]}},"panels":{}},"theme":{"name":"Mine","version":1,"colors":{"kerf-500":"#ff8800"}},"workspaces":{"active":"color","library":{"tab":"effects","collapsed":true}},"keybindings":{"version":1,"bindings":{"edit.undo":["Mod+Z"],"tool.razor":[]}}}"##;
        kerf_core::hostile::assert_no_panic("settings.json", &[stored.as_bytes()], 1500, |bytes| {
            let text = String::from_utf8_lossy(bytes);
            let read = parse(&text);
            if let Ok(patch) = serde_json::from_str::<serde_json::Value>(&text) {
                let _ = merge(read.as_ref().unwrap_or(&Settings::default()), &patch);
            }
        });
    }
}
