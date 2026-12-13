use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::fixture::{AssetSpec, Fixture, PlacedClip};

pub const DEFAULT_TIMEOUT_SECS: u64 = 1200;

fn default_timeout() -> u64 {
    DEFAULT_TIMEOUT_SECS
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub fixture: Fixtures,
    #[serde(default)]
    pub timeline: Vec<PlacedClip>,
    pub prompt: String,
    #[serde(default)]
    pub review: bool,
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
    pub assertions: Vec<Assertion>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum Fixtures {
    One(String),
    Many(Vec<String>),
}

impl Fixtures {
    pub fn ids(&self) -> Vec<&str> {
        match self {
            Fixtures::One(id) => vec![id.as_str()],
            Fixtures::Many(ids) => ids.iter().map(String::as_str).collect(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Lane {
    Video,
    Audio,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LoudnessWant {
    pub lufs: f64,
    pub tolerance: f64,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Assertion {
    Duration {
        min: Option<f64>,
        max: Option<f64>,
        #[serde(default)]
        live: bool,
    },
    Clips {
        track: Option<Lane>,
        min: Option<usize>,
        max: Option<usize>,
    },
    Gaps {
        track: Option<Lane>,
        max: usize,
    },
    Delivery {
        width: u32,
        height: u32,
        fps: Option<f64>,
    },
    Captions {
        min: Option<usize>,
        max: Option<usize>,
    },
    Review {
        #[serde(default)]
        checks: Vec<String>,
        #[serde(default)]
        max_warnings: usize,
    },
    Platform {
        target: String,
        max_warnings: Option<usize>,
    },
    Master {
        limiter: Option<bool>,
        true_peak: Option<bool>,
    },
    Ducked {
        asset: String,
    },
    AssetUse {
        asset: String,
        min_secs: Option<f64>,
        max_secs: Option<f64>,
        ends_within: Option<f64>,
        max_gain: Option<f64>,
    },
    Transcript {
        #[serde(default)]
        keeps: Vec<String>,
        #[serde(default)]
        drops: Vec<String>,
    },
    Silence {
        max_secs: f64,
    },
    Staged {
        open: bool,
    },
    Title {
        text: String,
        starts_before: Option<f64>,
        min_secs: Option<f64>,
    },
    AudioEffects {
        min_clips: usize,
    },
    Export {
        path: String,
        width: Option<u32>,
        height: Option<u32>,
        min_secs: Option<f64>,
        max_secs: Option<f64>,
        audio: Option<bool>,
        loudness: Option<LoudnessWant>,
        max_true_peak_dbtp: Option<f64>,
    },
    AnyOf {
        of: Vec<Assertion>,
    },
}

impl Assertion {
    pub fn kind(&self) -> &'static str {
        match self {
            Assertion::Duration { .. } => "duration",
            Assertion::Clips { .. } => "clips",
            Assertion::Gaps { .. } => "gaps",
            Assertion::Delivery { .. } => "delivery",
            Assertion::Captions { .. } => "captions",
            Assertion::Review { .. } => "review",
            Assertion::Platform { .. } => "platform",
            Assertion::Master { .. } => "master",
            Assertion::Ducked { .. } => "ducked",
            Assertion::AssetUse { .. } => "asset_use",
            Assertion::Transcript { .. } => "transcript",
            Assertion::Silence { .. } => "silence",
            Assertion::Staged { .. } => "staged",
            Assertion::Title { .. } => "title",
            Assertion::AudioEffects { .. } => "audio_effects",
            Assertion::Export { .. } => "export",
            Assertion::AnyOf { .. } => "any_of",
        }
    }

    fn validate(&self, assets: &BTreeSet<&str>) -> Result<()> {
        let asset = |name: &str| {
            if assets.contains(name) {
                Ok(())
            } else {
                bail!("names asset `{name}`, which no fixture of the task has")
            }
        };
        let range = |what: &str, min: Option<f64>, max: Option<f64>| -> Result<()> {
            if min.is_none() && max.is_none() {
                bail!("needs `min` or `max` {what}");
            }
            for v in [min, max].into_iter().flatten() {
                if !v.is_finite() || v < 0.0 {
                    bail!("{what} must be a number of 0 or more, not {v}");
                }
            }
            if let (Some(lo), Some(hi)) = (min, max) {
                if lo > hi {
                    bail!("`min` {lo} is over `max` {hi}");
                }
            }
            Ok(())
        };
        match self {
            Assertion::Duration { min, max, .. } => range("seconds", *min, *max),
            Assertion::Clips { min, max, .. } => {
                if min.is_none() && max.is_none() {
                    bail!("needs `min` or `max`");
                }
                match (min, max) {
                    (Some(lo), Some(hi)) if lo > hi => bail!("`min` {lo} is over `max` {hi}"),
                    _ => Ok(()),
                }
            }
            Assertion::Gaps { .. } => Ok(()),
            Assertion::Delivery { width, height, fps } => {
                if *width == 0 || *height == 0 {
                    bail!("the frame must have a size");
                }
                if fps.is_some_and(|f| !f.is_finite() || f <= 0.0) {
                    bail!("`fps` must be above 0");
                }
                Ok(())
            }
            Assertion::Captions { min, max } => {
                if min.is_none() && max.is_none() {
                    bail!("needs `min` or `max`");
                }
                match (min, max) {
                    (Some(lo), Some(hi)) if lo > hi => bail!("`min` {lo} is over `max` {hi}"),
                    _ => Ok(()),
                }
            }
            Assertion::Review { checks, .. } => {
                kerf_core::ReviewCheck::parse_list(checks).map_err(|e| anyhow::anyhow!("{e}"))?;
                Ok(())
            }
            Assertion::Platform { target, .. } => {
                if kerf_core::platform::target(target).is_none() {
                    let known: Vec<&str> = kerf_core::PLATFORM_TARGETS.iter().map(|t| t.id).collect();
                    bail!("no platform `{target}`; the platforms are {}", known.join(", "));
                }
                Ok(())
            }
            Assertion::Master { limiter, true_peak } => {
                if limiter.is_none() && true_peak.is_none() {
                    bail!("needs `limiter` or `true_peak`");
                }
                Ok(())
            }
            Assertion::Ducked { asset: name } => asset(name),
            Assertion::AssetUse {
                asset: name,
                min_secs,
                max_secs,
                ends_within,
                max_gain,
            } => {
                asset(name)?;
                if min_secs.is_none() && max_secs.is_none() && ends_within.is_none() && max_gain.is_none() {
                    bail!("needs one of `min_secs`, `max_secs`, `ends_within`, `max_gain`");
                }
                if let (Some(lo), Some(hi)) = (min_secs, max_secs) {
                    if lo > hi {
                        bail!("`min_secs` {lo} is over `max_secs` {hi}");
                    }
                }
                for v in [min_secs, max_secs, ends_within, max_gain].into_iter().flatten() {
                    if !v.is_finite() || *v < 0.0 {
                        bail!("{v} is not a number of 0 or more");
                    }
                }
                Ok(())
            }
            Assertion::Transcript { keeps, drops } => {
                if keeps.is_empty() && drops.is_empty() {
                    bail!("needs `keeps` or `drops`");
                }
                if keeps.iter().chain(drops).any(|t| t.trim().is_empty()) {
                    bail!("a phrase is blank");
                }
                Ok(())
            }
            Assertion::Silence { max_secs } => {
                if !max_secs.is_finite() || *max_secs < 0.0 {
                    bail!("`max_secs` must be a number of 0 or more");
                }
                Ok(())
            }
            Assertion::Staged { .. } => Ok(()),
            Assertion::Title {
                text,
                starts_before,
                min_secs,
            } => {
                if text.trim().is_empty() {
                    bail!("`text` is blank");
                }
                for v in [starts_before, min_secs].into_iter().flatten() {
                    if !v.is_finite() || *v < 0.0 {
                        bail!("{v} is not a number of 0 or more");
                    }
                }
                Ok(())
            }
            Assertion::AudioEffects { min_clips } => {
                if *min_clips == 0 {
                    bail!("`min_clips` must be at least 1");
                }
                Ok(())
            }
            Assertion::Export {
                path,
                width,
                height,
                min_secs,
                max_secs,
                loudness,
                ..
            } => {
                let p = Path::new(path);
                if path.is_empty() || p.is_absolute() || p.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
                    bail!("`path` must be a plain relative path inside the task's output directory, not `{path}`");
                }
                if width.is_some() != height.is_some() {
                    bail!("give `width` and `height` together");
                }
                if let (Some(lo), Some(hi)) = (min_secs, max_secs) {
                    if lo > hi {
                        bail!("`min_secs` {lo} is over `max_secs` {hi}");
                    }
                }
                if let Some(l) = loudness {
                    if !l.lufs.is_finite() || !l.tolerance.is_finite() || l.tolerance < 0.0 {
                        bail!("`loudness` needs a finite `lufs` and a `tolerance` of 0 or more");
                    }
                }
                Ok(())
            }
            Assertion::AnyOf { of } => {
                if of.len() < 2 {
                    bail!("needs at least two assertions in `of`");
                }
                for inner in of {
                    inner.validate(assets).with_context(|| format!("in `{}`", inner.kind()))?;
                }
                Ok(())
            }
        }
    }
}

impl Task {
    pub fn validate(&self, fixtures: &BTreeMap<String, Fixture>) -> Result<()> {
        check_id(&self.id)?;
        if self.title.trim().is_empty() {
            bail!("`title` is blank");
        }
        if self.prompt.trim().is_empty() {
            bail!("`prompt` is blank");
        }
        if self.timeout_secs == 0 {
            bail!("`timeout_secs` must be above 0");
        }
        if self.assertions.is_empty() {
            bail!("a task with no assertions scores nothing");
        }
        let mut specs: BTreeMap<&str, &AssetSpec> = BTreeMap::new();
        for id in self.fixture.ids() {
            let fixture = fixtures
                .get(id)
                .with_context(|| format!("names fixture `{id}`, which does not exist"))?;
            for spec in &fixture.assets {
                if specs.insert(spec.name.as_str(), spec).is_some() {
                    bail!("two fixtures both make `{}`", spec.name);
                }
            }
        }
        for clip in &self.timeline {
            let spec = specs
                .get(clip.asset.as_str())
                .with_context(|| format!("`timeline` names asset `{}`, which no fixture of the task has", clip.asset))?;
            clip.validate(spec)?;
        }
        let assets: BTreeSet<&str> = specs.keys().copied().collect();
        for (i, assertion) in self.assertions.iter().enumerate() {
            assertion
                .validate(&assets)
                .with_context(|| format!("assertion {} (`{}`)", i + 1, assertion.kind()))?;
        }
        Ok(())
    }

    pub fn prompt_for(&self, out: &Path) -> String {
        self.prompt.replace("{out}", &out.display().to_string())
    }
}

fn check_id(id: &str) -> Result<()> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
        bail!("id `{id}` must be lowercase letters, digits and hyphens");
    }
    Ok(())
}

#[derive(Debug)]
pub struct Suite {
    pub tasks: Vec<Task>,
    pub fixtures: BTreeMap<String, Fixture>,
}

impl Suite {
    pub fn load(dir: &Path) -> Result<Self> {
        let mut fixtures = BTreeMap::new();
        for (stem, text, path) in json_files(&dir.join("fixtures"))? {
            let fixture: Fixture = serde_json::from_str(&text).with_context(|| format!("{} is not a fixture", path.display()))?;
            if fixture.id != stem {
                bail!(
                    "{}: the id `{}` must match the file name `{stem}`",
                    path.display(),
                    fixture.id
                );
            }
            check_id(&fixture.id).with_context(|| path.display().to_string())?;
            fixture.validate().with_context(|| path.display().to_string())?;
            fixtures.insert(fixture.id.clone(), fixture);
        }
        let mut tasks = Vec::new();
        for (stem, text, path) in json_files(&dir.join("tasks"))? {
            let task: Task = serde_json::from_str(&text).with_context(|| format!("{} is not a task", path.display()))?;
            if task.id != stem {
                bail!("{}: the id `{}` must match the file name `{stem}`", path.display(), task.id);
            }
            task.validate(&fixtures).with_context(|| path.display().to_string())?;
            tasks.push(task);
        }
        Ok(Self { tasks, fixtures })
    }

    pub fn select(&self, ids: &[String]) -> Result<Vec<&Task>> {
        if ids.is_empty() {
            return Ok(self.tasks.iter().collect());
        }
        ids.iter()
            .map(|id| {
                self.tasks.iter().find(|t| &t.id == id).ok_or_else(|| {
                    let known: Vec<&str> = self.tasks.iter().map(|t| t.id.as_str()).collect();
                    anyhow::anyhow!("no task `{id}`; the tasks are {}", known.join(", "))
                })
            })
            .collect()
    }

    pub fn fixtures_of(&self, task: &Task) -> Vec<&Fixture> {
        task.fixture
            .ids()
            .into_iter()
            .filter_map(|id| self.fixtures.get(id))
            .collect()
    }
}

fn json_files(dir: &Path) -> Result<Vec<(String, String, std::path::PathBuf)>> {
    let mut files = Vec::new();
    let entries = std::fs::read_dir(dir).with_context(|| format!("cannot read {}", dir.display()))?;
    for entry in entries {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string();
        let text = std::fs::read_to_string(&path).with_context(|| format!("cannot read {}", path.display()))?;
        files.push((stem, text, path));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}
