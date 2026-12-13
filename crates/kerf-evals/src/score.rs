use std::collections::HashMap;
use std::path::Path;

use anyhow::Result;
use kerf_core::analysis::LoudnessAnalyzer;
use kerf_core::{Asset, EditSource, Project, ReviewCheck, Severity, StreamKind, TimeRange, Timeline, TranscriptSegment};
use serde::Serialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::fixture::{self, Fixture};
use crate::task::{Assertion, Lane, Task};

const EPS: f64 = 1e-6;
const GAP_EPS: f64 = 1e-3;

#[derive(Debug, Clone, Serialize)]
pub struct Outcome {
    pub kind: &'static str,
    pub ok: bool,
    pub detail: String,
    pub spec: Assertion,
}

#[derive(Debug, Clone, Serialize)]
pub struct Scored {
    pub outcomes: Vec<Outcome>,
    pub facts: Value,
}

impl Scored {
    pub fn passed(&self) -> bool {
        self.outcomes.iter().all(|o| o.ok)
    }
}

/// What the footage really says and where it is quiet, from the fixtures that made it. `silence` and
/// `transcript` read this rather than the project's analysis, which the agent may re-run or overwrite and
/// whose measured values differ from the written ones by a few hundredths of a second.
#[derive(Debug, Clone, Default)]
pub struct Truth {
    spoken: HashMap<String, Spoken>,
}

#[derive(Debug, Clone)]
struct Spoken {
    transcript: Vec<TranscriptSegment>,
    unvoiced: Vec<TimeRange>,
}

impl Truth {
    pub fn of(fixtures: &[&Fixture]) -> Self {
        let spoken = fixtures
            .iter()
            .flat_map(|f| &f.assets)
            .filter(|spec| !spec.speech.is_empty())
            .map(|spec| {
                (
                    spec.name.clone(),
                    Spoken {
                        transcript: fixture::transcript(&spec.speech),
                        unvoiced: fixture::unvoiced(spec.duration, &spec.speech),
                    },
                )
            })
            .collect();
        Self { spoken }
    }
}

pub fn score_task(project: &mut Project, task: &Task, truth: &Truth, out: &Path) -> Result<Scored> {
    score(project, &task.assertions, truth, out)
}

pub fn score(project: &mut Project, assertions: &[Assertion], truth: &Truth, out: &Path) -> Result<Scored> {
    project.set_actor(EditSource::Agent);
    let ctx = Ctx::read(project, truth, out)?;
    let outcomes = assertions
        .iter()
        .map(|spec| {
            let (ok, detail) = ctx.check(spec);
            Outcome {
                kind: spec.kind(),
                ok,
                detail,
                spec: spec.clone(),
            }
        })
        .collect();
    Ok(Scored {
        outcomes,
        facts: ctx.facts(),
    })
}

struct Ctx<'a> {
    project: &'a Project,
    truth: &'a Truth,
    out: &'a Path,
    working: Timeline,
    live: Timeline,
    rendered: Timeline,
    assets: Vec<Asset>,
    staged: bool,
}

type Verdict = (bool, String);

fn pass(detail: impl Into<String>) -> Verdict {
    (true, detail.into())
}

fn fail(detail: impl Into<String>) -> Verdict {
    (false, detail.into())
}

fn verdict(ok: bool, detail: String) -> Verdict {
    (ok, detail)
}

fn within(v: f64, min: Option<f64>, max: Option<f64>) -> bool {
    min.is_none_or(|lo| v >= lo - EPS) && max.is_none_or(|hi| v <= hi + EPS)
}

fn want(min: Option<f64>, max: Option<f64>, unit: &str) -> String {
    match (min, max) {
        (Some(lo), Some(hi)) => format!("want {lo}-{hi}{unit}"),
        (Some(lo), None) => format!("want at least {lo}{unit}"),
        (None, Some(hi)) => format!("want at most {hi}{unit}"),
        (None, None) => String::new(),
    }
}

fn lane_of(kind: StreamKind) -> Option<Lane> {
    match kind {
        StreamKind::Video => Some(Lane::Video),
        StreamKind::Audio => Some(Lane::Audio),
        _ => None,
    }
}

fn covered(mut spans: Vec<(f64, f64)>) -> f64 {
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut total = 0.0;
    let mut reach = f64::NEG_INFINITY;
    for (start, end) in spans {
        let from = start.max(reach);
        if end > from {
            total += end - from;
        }
        reach = reach.max(end);
    }
    total
}

fn tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| !w.is_empty())
        .map(|w| w.trim_matches('\'').to_lowercase())
        .filter(|w| !w.is_empty())
        .collect()
}

fn contains_phrase(haystack: &[String], phrase: &str) -> bool {
    let needle = tokens(phrase);
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle.as_slice())
}

impl<'a> Ctx<'a> {
    fn read(project: &'a Project, truth: &'a Truth, out: &'a Path) -> Result<Self> {
        let working = project.working_timeline()?;
        let live = project.timeline()?;
        Ok(Self {
            project,
            truth,
            out,
            rendered: working.for_render(),
            working,
            live,
            assets: project.list_assets()?,
            staged: project.staged()?.is_some(),
        })
    }

    fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|a| a.name == name)
    }

    fn lane_clips(&self, lane: Option<Lane>) -> impl Iterator<Item = (&kerf_core::Track, &kerf_core::Clip)> {
        self.rendered
            .tracks
            .iter()
            .filter(move |t| lane.is_none_or(|l| lane_of(t.kind) == Some(l)))
            .flat_map(|t| t.clips.iter().map(move |c| (t, c)))
    }

    /// Holes in what a lane plays: stretches from 0 to the end of its last clip that no clip on any of its
    /// tracks covers, so a title on a track of its own over the footage leaves none.
    fn gaps(&self, lane: Option<Lane>) -> usize {
        let mut spans: Vec<(f64, f64)> = self
            .lane_clips(lane)
            .map(|(_, c)| (c.timeline_start, c.timeline_end()))
            .collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut gaps = 0;
        let mut cursor = 0.0f64;
        for (start, end) in spans {
            if start - cursor > GAP_EPS {
                gaps += 1;
            }
            cursor = cursor.max(end);
        }
        gaps
    }

    fn picture_end(&self) -> Option<f64> {
        self.rendered
            .tracks
            .iter()
            .filter(|t| t.kind == StreamKind::Video)
            .flat_map(|t| t.clips.iter())
            .map(|c| c.timeline_end())
            .reduce(f64::max)
    }

    fn captions(&self) -> Vec<&kerf_core::TextOverlay> {
        self.rendered.overlays.iter().filter(|o| o.generated).collect()
    }

    fn check(&self, spec: &Assertion) -> Verdict {
        if matches!(
            spec,
            Assertion::Gaps { .. } | Assertion::Review { .. } | Assertion::Silence { .. } | Assertion::Transcript { .. }
        ) && self.lane_clips(None).next().is_none()
        {
            return fail("the cut is empty, so there is nothing to judge");
        }
        match spec {
            Assertion::Duration { min, max, live } => {
                let d = if *live {
                    self.live.for_render().duration()
                } else {
                    self.rendered.duration()
                };
                let which = if *live { "live cut" } else { "cut" };
                verdict(
                    within(d, *min, *max),
                    format!("{which} runs {d:.2}s, {}", want(*min, *max, "s")),
                )
            }
            Assertion::Clips { track, min, max } => {
                let n = self.lane_clips(*track).count();
                let (lo, hi) = (min.map(|v| v as f64), max.map(|v| v as f64));
                verdict(within(n as f64, lo, hi), format!("{n} clips, {}", want(lo, hi, "")))
            }
            Assertion::Gaps { track, max } => {
                let n = self.gaps(*track);
                verdict(n <= *max, format!("{n} gaps, want at most {max}"))
            }
            Assertion::Delivery { width, height, fps } => match self.working.format {
                None => fail(format!("no delivery format set, want {width}x{height}")),
                Some(d) => {
                    let fps_ok = fps.is_none_or(|f| d.rate().is_some_and(|r| (r - f).abs() < 0.01));
                    let shown = d.rate().map(|r| format!(" at {r} fps")).unwrap_or_default();
                    let wanted = fps.map(|f| format!(" at {f} fps")).unwrap_or_default();
                    verdict(
                        d.width == *width && d.height == *height && fps_ok,
                        format!("delivery {}x{}{shown}, want {width}x{height}{wanted}", d.width, d.height),
                    )
                }
            },
            Assertion::Captions { min, max } => self.captions_check(*min, *max),
            Assertion::Review { checks, max_warnings } => self.review_check(checks, *max_warnings),
            Assertion::Platform { target, max_warnings } => self.platform_check(target, *max_warnings),
            Assertion::Master { limiter, true_peak } => {
                let m = &self.working.master;
                let ok = limiter.is_none_or(|v| v == m.limiter) && true_peak.is_none_or(|v| v == m.true_peak);
                verdict(
                    ok,
                    format!(
                        "limiter {}, true peak {}{}",
                        if m.limiter { "on" } else { "off" },
                        if m.true_peak { "on" } else { "off" },
                        wanted_flags(*limiter, *true_peak)
                    ),
                )
            }
            Assertion::Ducked { asset } => self.ducked(asset),
            Assertion::AssetUse {
                asset,
                min_secs,
                max_secs,
                ends_within,
                max_gain,
            } => self.asset_use(asset, *min_secs, *max_secs, *ends_within, *max_gain),
            Assertion::Transcript { keeps, drops } => self.transcript_check(keeps, drops),
            Assertion::Silence { max_secs } => self.silence_check(*max_secs),
            Assertion::Staged { open } => verdict(
                self.staged == *open,
                format!(
                    "a proposal is {}, want it {}",
                    if self.staged { "open" } else { "not open" },
                    if *open { "open" } else { "not open" }
                ),
            ),
            Assertion::Title {
                text,
                starts_before,
                min_secs,
            } => self.title_check(text, *starts_before, *min_secs),
            Assertion::AudioEffects { min_clips } => {
                let n = self.lane_clips(None).filter(|(_, c)| !c.audio.is_empty()).count();
                verdict(
                    n >= *min_clips,
                    format!("{n} clips carry audio effects, want at least {min_clips}"),
                )
            }
            Assertion::Export {
                path,
                width,
                height,
                min_secs,
                max_secs,
                audio,
                loudness,
                max_true_peak_dbtp,
            } => self.export_check(
                path,
                (*width, *height),
                (*min_secs, *max_secs),
                *audio,
                loudness,
                *max_true_peak_dbtp,
            ),
            Assertion::AnyOf { of } => {
                let parts: Vec<(Verdict, &'static str)> = of.iter().map(|a| (self.check(a), a.kind())).collect();
                let ok = parts.iter().any(|((ok, _), _)| *ok);
                let detail = parts
                    .iter()
                    .map(|((ok, d), kind)| format!("{} {kind}: {d}", if *ok { "ok" } else { "no" }))
                    .collect::<Vec<_>>()
                    .join("; ");
                verdict(ok, detail)
            }
        }
    }

    fn captions_check(&self, min: Option<usize>, max: Option<usize>) -> Verdict {
        let captions = self.captions();
        let n = captions.len();
        let duration = self.rendered.duration();
        let outside = captions
            .iter()
            .filter(|c| c.start < -EPS || c.end > duration + 0.05 || c.end <= c.start || c.text.trim().is_empty())
            .count();
        let (lo, hi) = (min.map(|v| v as f64), max.map(|v| v as f64));
        let ok = within(n as f64, lo, hi) && outside == 0;
        let mut detail = format!("{n} captions, {}", want(lo, hi, ""));
        if outside > 0 {
            detail.push_str(&format!("; {outside} fall outside the {duration:.2}s cut or are empty"));
        }
        verdict(ok, detail)
    }

    fn review_check(&self, checks: &[String], max_warnings: usize) -> Verdict {
        let review = match self.project.review_cut(None, checks) {
            Ok(r) => r,
            Err(e) => return fail(format!("review_cut failed: {e}")),
        };
        let warnings: Vec<String> = review
            .issues
            .iter()
            .filter(|i| matches!(i.severity, Severity::Warning | Severity::Error))
            .map(|i| format!("{} at {:.2}s", i.kind.name(), i.time))
            .collect();
        let unchecked: Vec<String> = review
            .skipped
            .iter()
            .filter(|s| !(s.check == ReviewCheck::StaleCaptions && self.captions().is_empty()))
            .map(|s| format!("{} ({})", s.check.name(), s.reason))
            .collect();
        let mut detail = format!("{} warnings, want at most {max_warnings}", warnings.len());
        if !warnings.is_empty() {
            detail.push_str(&format!(" ({})", warnings.join(", ")));
        }
        if !unchecked.is_empty() {
            detail.push_str(&format!("; NOT CHECKED, which fails the check: {}", unchecked.join("; ")));
        }
        verdict(warnings.len() <= max_warnings && unchecked.is_empty(), detail)
    }

    fn platform_check(&self, target: &str, max_warnings: Option<usize>) -> Verdict {
        let Some(platform) = kerf_core::platform::target(target) else {
            return fail(format!("no platform `{target}`"));
        };
        let summary = match self.project.cut_summary_in(None, None) {
            Ok(s) => s,
            Err(e) => return fail(format!("cannot summarise the cut: {e}")),
        };
        let check = kerf_core::platform::check(platform, &summary);
        let count = |severity| check.issues.iter().filter(|i| i.severity == severity).count();
        let (errors, warnings) = (count(Severity::Error), count(Severity::Warning));
        let ok = errors == 0 && max_warnings.is_none_or(|m| warnings <= m);
        let mut detail = format!(
            "{} at {:.1}s, {}x{}: {errors} errors, {warnings} warnings",
            platform.label, summary.duration, summary.width, summary.height
        );
        for issue in check.issues.iter().filter(|i| i.severity != Severity::Tip) {
            detail.push_str(&format!("; {}", issue.message));
        }
        verdict(ok, detail)
    }

    fn ducked(&self, name: &str) -> Verdict {
        let Some(asset) = self.asset(name) else {
            return fail(format!("no asset `{name}`"));
        };
        let holding: Vec<&kerf_core::Track> = self
            .working
            .tracks
            .iter()
            .filter(|t| t.clips.iter().any(|c| c.asset_id == asset.id))
            .collect();
        if holding.is_empty() {
            return fail(format!("`{name}` is not on the timeline"));
        }
        let ducked: Vec<&str> = holding.iter().filter(|t| t.duck).map(|t| t.name.as_str()).collect();
        verdict(
            ducked.len() == holding.len(),
            format!(
                "{} of {} tracks holding `{name}` duck under the mix",
                ducked.len(),
                holding.len()
            ),
        )
    }

    fn asset_use(
        &self,
        name: &str,
        min_secs: Option<f64>,
        max_secs: Option<f64>,
        ends_within: Option<f64>,
        max_gain: Option<f64>,
    ) -> Verdict {
        let Some(asset) = self.asset(name) else {
            return fail(format!("no asset `{name}`"));
        };
        let clips: Vec<(&kerf_core::Track, &kerf_core::Clip)> =
            self.lane_clips(None).filter(|(_, c)| c.asset_id == asset.id).collect();
        if clips.is_empty() {
            return fail(format!("`{name}` is not on the cut"));
        }
        let secs = covered(clips.iter().map(|(_, c)| (c.timeline_start, c.timeline_end())).collect());
        let mut ok = within(secs, min_secs, max_secs);
        let mut detail = format!("`{name}` plays {secs:.2}s");
        if min_secs.is_some() || max_secs.is_some() {
            detail.push_str(&format!(" ({})", want(min_secs, max_secs, "s")));
        }
        if let Some(limit) = ends_within {
            let end = clips.iter().map(|(_, c)| c.timeline_end()).fold(0.0, f64::max);
            match self.picture_end() {
                Some(picture) => {
                    let off = (end - picture).abs();
                    ok &= off <= limit + EPS;
                    detail.push_str(&format!("; ends {end:.2}s, the picture {picture:.2}s (want within {limit}s)"));
                }
                None => {
                    ok = false;
                    detail.push_str("; there is no picture to end with");
                }
            }
        }
        if let Some(limit) = max_gain {
            let gain = clips
                .iter()
                .map(|(t, c)| f64::from(t.volume) * f64::from(c.volume))
                .fold(0.0, f64::max);
            ok &= gain <= limit + EPS;
            detail.push_str(&format!("; gain {gain:.2} (want at most {limit})"));
        }
        verdict(ok, detail)
    }

    fn transcript_check(&self, keeps: &[String], drops: &[String]) -> Verdict {
        let spoken: HashMap<Uuid, Vec<TranscriptSegment>> = self
            .assets
            .iter()
            .filter_map(|a| Some((a.id, self.truth.spoken.get(&a.name)?.transcript.clone())))
            .collect();
        let words: Vec<String> = self
            .working
            .cut_transcript(&spoken)
            .iter()
            .flat_map(|l| tokens(&l.text))
            .collect();
        let lost: Vec<&str> = keeps
            .iter()
            .filter(|k| !contains_phrase(&words, k))
            .map(String::as_str)
            .collect();
        let kept: Vec<&str> = drops
            .iter()
            .filter(|d| contains_phrase(&words, d))
            .map(String::as_str)
            .collect();
        let mut detail = format!("the cut says {} words", words.len());
        if !lost.is_empty() {
            detail.push_str(&format!("; missing: {}", quoted(&lost)));
        }
        if !kept.is_empty() {
            detail.push_str(&format!("; still says: {}", quoted(&kept)));
        }
        verdict(lost.is_empty() && kept.is_empty(), detail)
    }

    fn silence_check(&self, max_secs: f64) -> Verdict {
        let mut spans: Vec<(f64, f64)> = Vec::new();
        for (_, clip) in self.lane_clips(None).filter(|(_, c)| c.source_audio) {
            let Some(spoken) = self
                .assets
                .iter()
                .find(|a| a.id == clip.asset_id)
                .and_then(|a| self.truth.spoken.get(&a.name))
            else {
                continue;
            };
            for range in &spoken.unvoiced {
                let (from, to) = (range.start.max(clip.source_in), range.end.min(clip.source_out));
                if to > from {
                    let at = clip.source_span_to_timeline(from, to);
                    spans.push((at.start.min(at.end), at.start.max(at.end)));
                }
            }
        }
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut longest = (0.0f64, 0.0f64);
        let mut run: Option<(f64, f64)> = None;
        for (start, end) in spans {
            run = match run {
                Some((s, e)) if start <= e + GAP_EPS => Some((s, e.max(end))),
                finished => {
                    if let Some((s, e)) = finished {
                        if e - s > longest.1 - longest.0 {
                            longest = (s, e);
                        }
                    }
                    Some((start, end))
                }
            };
        }
        if let Some((s, e)) = run {
            if e - s > longest.1 - longest.0 {
                longest = (s, e);
            }
        }
        let len = longest.1 - longest.0;
        let at = if len > 0.0 {
            format!(" at {:.2}s", longest.0)
        } else {
            String::new()
        };
        verdict(
            len <= max_secs + EPS,
            format!("the longest silence the cut plays is {len:.2}s{at}, want at most {max_secs}s"),
        )
    }

    fn title_check(&self, text: &str, starts_before: Option<f64>, min_secs: Option<f64>) -> Verdict {
        let needle = text.to_lowercase();
        let has = |s: &str| s.to_lowercase().contains(&needle);
        let mut found: Vec<(f64, f64)> = Vec::new();
        for o in self.working.overlays.iter().filter(|o| !o.generated && has(&o.text)) {
            found.push((o.start, o.end));
        }
        for o in &self.working.svg_overlays {
            let preset = o
                .preset
                .as_ref()
                .is_some_and(|p| has(&p.params.text) || p.params.subtitle.as_deref().is_some_and(has));
            if preset || has(&o.name) || has(&o.svg) {
                found.push((o.start, o.end));
            }
        }
        for (_, c) in self.working.tracks.iter().flat_map(|t| t.clips.iter().map(move |c| (t, c))) {
            if let Some(kerf_core::Generator::Title(t)) = &c.generator {
                if has(&t.name) || has(&t.svg) {
                    found.push((c.timeline_start, c.timeline_end()));
                }
            }
        }
        let duration = self.working.duration();
        let good = found.iter().find(|(start, end)| {
            *start >= -EPS
                && *end <= duration + 0.05
                && starts_before.is_none_or(|b| *start <= b + EPS)
                && min_secs.is_none_or(|m| end - start >= m - EPS)
        });
        match (good, found.first()) {
            (Some((s, e)), _) => pass(format!("`{text}` shows {s:.2}-{e:.2}s")),
            (None, Some((s, e))) => fail(format!(
                "`{text}` shows {s:.2}-{e:.2}s in a {duration:.2}s cut; want it to start before {}s and run {}s",
                starts_before.map_or("any".to_string(), |v| v.to_string()),
                min_secs.map_or("any".to_string(), |v| format!("at least {v}"))
            )),
            (None, None) => fail(format!("no title says `{text}`")),
        }
    }

    fn export_check(
        &self,
        path: &str,
        size: (Option<u32>, Option<u32>),
        secs: (Option<f64>, Option<f64>),
        audio: Option<bool>,
        loudness: &Option<crate::task::LoudnessWant>,
        max_true_peak: Option<f64>,
    ) -> Verdict {
        let file = self.out.join(path);
        if !file.is_file() {
            return fail(format!("{} was not written", file.display()));
        }
        let probed = match Project::probe_asset(&file) {
            Ok(a) => a,
            Err(e) => return fail(format!("{path} cannot be read back: {e}")),
        };
        let mut ok = true;
        let mut detail = format!("{path}: {:.2}s", probed.duration);
        if let (Some(w), Some(h)) = size {
            let frame = probed
                .streams
                .iter()
                .find(|s| s.kind == StreamKind::Video)
                .and_then(|s| s.width.zip(s.height));
            ok &= frame == Some((w, h));
            detail.push_str(&format!(
                ", {} (want {w}x{h})",
                frame.map_or("no picture".to_string(), |(w, h)| format!("{w}x{h}"))
            ));
        }
        if secs.0.is_some() || secs.1.is_some() {
            ok &= within(probed.duration, secs.0, secs.1);
            detail.push_str(&format!(" ({})", want(secs.0, secs.1, "s")));
        }
        if let Some(wanted) = audio {
            ok &= probed.has_audio() == wanted;
            detail.push_str(&format!(", {} audio", if probed.has_audio() { "has" } else { "no" }));
        }
        if loudness.is_some() || max_true_peak.is_some() {
            match kerf_core::analysis::FfmpegLoudnessAnalyzer.measure(&probed, &crate::proc::interrupted) {
                Ok(Some(measured)) => {
                    if let Some(l) = loudness {
                        ok &= (measured.integrated_lufs - l.lufs).abs() <= l.tolerance + EPS;
                        detail.push_str(&format!(
                            ", {:.1} LUFS (want {} +/- {})",
                            measured.integrated_lufs, l.lufs, l.tolerance
                        ));
                    }
                    if let Some(limit) = max_true_peak {
                        ok &= measured.true_peak_dbtp <= limit + EPS;
                        detail.push_str(&format!(
                            ", true peak {:.1} dBTP (want at most {limit})",
                            measured.true_peak_dbtp
                        ));
                    }
                }
                Ok(None) => {
                    ok = false;
                    detail.push_str(", no loudness to measure");
                }
                Err(e) => {
                    ok = false;
                    detail.push_str(&format!(", loudness not measured: {e}"));
                }
            }
        }
        verdict(ok, detail)
    }

    fn facts(&self) -> Value {
        let count = |lane| self.lane_clips(Some(lane)).count();
        let revisions = self
            .project
            .history()
            .map(|h| h.iter().filter(|r| r.source == EditSource::Agent).count())
            .unwrap_or(0);
        let staged_edits = self.project.staged().ok().flatten().map_or(0, |s| s.diff.entries.len());
        json!({
            "duration": self.rendered.duration(),
            "live_duration": self.live.for_render().duration(),
            "video_clips": count(Lane::Video),
            "audio_clips": count(Lane::Audio),
            "video_gaps": self.gaps(Some(Lane::Video)),
            "audio_gaps": self.gaps(Some(Lane::Audio)),
            "captions": self.captions().len(),
            "overlays": self.working.overlays.len() - self.captions().len(),
            "delivery": self.working.format.map(|d| format!("{}x{}", d.width, d.height)),
            "proposal_open": self.staged,
            "staged_changes": staged_edits,
            "agent_revisions": revisions,
        })
    }
}

fn wanted_flags(limiter: Option<bool>, true_peak: Option<bool>) -> String {
    let flag = |name: &str, v: Option<bool>| v.map(|v| format!("{name} {}", if v { "on" } else { "off" }));
    let wanted: Vec<String> = [flag("limiter", limiter), flag("true peak", true_peak)]
        .into_iter()
        .flatten()
        .collect();
    format!(", want {}", wanted.join(", "))
}

fn quoted(items: &[&str]) -> String {
    items.iter().map(|i| format!("`{i}`")).collect::<Vec<_>>().join(", ")
}
