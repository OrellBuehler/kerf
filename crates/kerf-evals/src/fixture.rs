use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use kerf_core::{AnalysisKind, Asset, AssetAnalysis, Project, StreamInfo, StreamKind, TimeRange, TranscriptSegment};
use serde::Deserialize;
use uuid::Uuid;

use crate::proc;

pub const SAMPLE_RATE: u32 = 48_000;
const MIN_SILENCE: f64 = 0.5;
const GENERATE_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fixture {
    pub id: String,
    #[serde(default)]
    pub description: String,
    pub assets: Vec<AssetSpec>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetSpec {
    pub name: String,
    pub duration: f64,
    pub video: Option<VideoSpec>,
    pub audio: Option<AudioSpec>,
    #[serde(default)]
    pub speech: Vec<Line>,
    #[serde(default)]
    pub scenes: Vec<f64>,
    #[serde(default)]
    pub analyze: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VideoSpec {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum AudioSpec {
    Speech,
    Music { bpm: f64 },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlacedClip {
    pub asset: String,
    pub start: f64,
    pub end: f64,
    pub at: Option<f64>,
}

impl AssetSpec {
    fn extension(&self) -> &str {
        Path::new(&self.name).extension().and_then(|e| e.to_str()).unwrap_or_default()
    }
}

impl Fixture {
    pub fn validate(&self) -> Result<()> {
        if self.assets.is_empty() {
            bail!("a fixture needs at least one asset");
        }
        let mut names = BTreeSet::new();
        for spec in &self.assets {
            if !names.insert(spec.name.as_str()) {
                bail!("asset `{}` is listed twice", spec.name);
            }
            spec.validate().with_context(|| format!("asset `{}`", spec.name))?;
        }
        Ok(())
    }
}

impl PlacedClip {
    pub fn validate(&self, spec: &AssetSpec) -> Result<()> {
        let ok = self.start.is_finite() && self.end.is_finite() && 0.0 <= self.start && self.start < self.end;
        if !ok || self.end > spec.duration {
            bail!(
                "timeline clip {}..{} of `{}` is not inside its {} s",
                self.start,
                self.end,
                self.asset,
                spec.duration
            );
        }
        if self.at.is_some_and(|at| !at.is_finite() || at < 0.0) {
            bail!("timeline clip of `{}` has a bad `at`", self.asset);
        }
        Ok(())
    }
}

impl AssetSpec {
    fn validate(&self) -> Result<()> {
        let plain = Path::new(&self.name);
        if plain.file_name().and_then(|n| n.to_str()) != Some(self.name.as_str()) || self.name.contains(['\\', '/', '\0']) {
            bail!("the file name must be a plain name, not a path");
        }
        if !self.duration.is_finite() || self.duration <= 0.0 {
            bail!("`duration` must be above 0");
        }
        if !matches!(self.extension(), "mp4" | "m4a" | "wav") {
            bail!("the file name must end in .mp4, .m4a or .wav");
        }
        if self.video.is_none() && self.audio.is_none() {
            bail!("needs `video`, `audio` or both");
        }
        if self.extension() != "mp4" && self.video.is_some() {
            bail!("only .mp4 carries a picture");
        }
        if let Some(v) = &self.video {
            if v.width == 0 || v.height == 0 || v.width % 2 != 0 || v.height % 2 != 0 {
                bail!("the picture needs an even width and height");
            }
            if !v.fps.is_finite() || v.fps < 1.0 {
                bail!("`fps` must be at least 1");
            }
        }
        match &self.audio {
            Some(AudioSpec::Music { bpm }) if !bpm.is_finite() || !(40.0..=240.0).contains(bpm) => {
                bail!("`bpm` must be 40 to 240")
            }
            Some(AudioSpec::Speech) if self.speech.is_empty() => bail!("speech audio needs `speech` lines"),
            None if !self.speech.is_empty() => bail!("`speech` needs audio"),
            Some(AudioSpec::Music { .. }) if !self.speech.is_empty() => bail!("`speech` needs speech audio"),
            _ => {}
        }
        let mut cursor = 0.0;
        for line in &self.speech {
            if !(line.start.is_finite() && line.end.is_finite()) || line.start < cursor || line.end <= line.start {
                bail!("speech line `{}` is out of order or empty", line.text);
            }
            if line.end > self.duration {
                bail!("speech line `{}` ends after the file", line.text);
            }
            if line.text.split_whitespace().next().is_none() {
                bail!("a speech line has no words");
            }
            cursor = line.end;
        }
        if !self.scenes.is_empty() {
            if self.video.is_none() {
                bail!("`scenes` needs a picture");
            }
            if self.scenes.windows(2).any(|w| w[0] >= w[1]) || self.scenes.iter().any(|s| *s <= 0.0 || *s >= self.duration) {
                bail!("`scenes` must be increasing times inside the file");
            }
        }
        for name in &self.analyze {
            match parse_kind(name)? {
                AnalysisKind::Transcript => bail!("`analyze` cannot transcribe: write the transcript as `speech`"),
                AnalysisKind::Scenes if self.video.is_none() => bail!("`analyze` scenes needs a picture"),
                kind if kind.needs_audio() && self.audio.is_none() => bail!("`analyze` {name} needs audio"),
                _ => {}
            }
        }
        Ok(())
    }
}

fn parse_kind(name: &str) -> Result<AnalysisKind> {
    serde_json::from_value(serde_json::Value::String(name.to_string()))
        .map_err(|_| anyhow::anyhow!("`{name}` is not an analysis (silence, scenes, loudness, rhythm)"))
}

const VOICE: &str = "(0.20*sin(2*PI*150*t)+0.10*sin(2*PI*310*t)+0.05*sin(2*PI*620*t))*(0.65+0.35*sin(2*PI*3.1*t))";

fn num(v: f64) -> String {
    format!("{v}")
}

fn balanced_sum(terms: &[String]) -> String {
    match terms {
        [] => "0".to_string(),
        [only] => only.clone(),
        _ => {
            let (a, b) = terms.split_at(terms.len() / 2);
            format!("({}+{})", balanced_sum(a), balanced_sum(b))
        }
    }
}

fn gate(lines: &[Line]) -> String {
    let terms: Vec<String> = lines
        .iter()
        .map(|l| format!("gte(t,{})*lt(t,{})", num(l.start), num(l.end)))
        .collect();
    balanced_sum(&terms)
}

fn music_expression(bpm: f64) -> String {
    let beat = num(60.0 / bpm);
    let bar = num(240.0 / bpm);
    format!(
        "0.45*sin(2*PI*55*mod(t,{beat}))*exp(-9*mod(t,{beat}))\
         +0.07*(sin(2*PI*220*t)+sin(2*PI*277.18*t)+sin(2*PI*329.63*t))*(0.8+0.2*sin(2*PI*t/{bar}))"
    )
}

pub fn audio_source(audio: &AudioSpec, duration: f64, lines: &[Line]) -> String {
    let expr = match audio {
        AudioSpec::Speech => format!("({VOICE})*{}", gate(lines)),
        AudioSpec::Music { bpm } => music_expression(*bpm),
    };
    format!("aevalsrc=exprs='{expr}':s={SAMPLE_RATE}:d={}", num(duration))
}

pub fn video_source(video: &VideoSpec, duration: f64, scenes: &[f64]) -> String {
    let mut source = format!(
        "testsrc2=size={}x{}:rate={}:duration={}",
        video.width,
        video.height,
        num(video.fps),
        num(duration)
    );
    if !scenes.is_empty() {
        let steps: Vec<String> = scenes.iter().map(|s| format!("gte(t,{})", num(*s))).collect();
        source.push_str(&format!(",hue=h='70*{}'", balanced_sum(&steps)));
    }
    source
}

pub fn ffmpeg_args(spec: &AssetSpec, out: &Path) -> Vec<String> {
    let mut args: Vec<String> = ["-y", "-hide_banner", "-loglevel", "error", "-nostdin"]
        .into_iter()
        .map(String::from)
        .collect();
    let mut push = |items: &[&str]| args.extend(items.iter().map(|s| s.to_string()));
    if let Some(video) = &spec.video {
        push(&["-f", "lavfi", "-i", &video_source(video, spec.duration, &spec.scenes)]);
    }
    if let Some(audio) = &spec.audio {
        push(&["-f", "lavfi", "-i", &audio_source(audio, spec.duration, &spec.speech)]);
    }
    if spec.video.is_some() {
        push(&[
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-crf",
            "30",
            "-pix_fmt",
            "yuv420p",
            "-g",
            "30",
        ]);
    }
    if spec.audio.is_some() {
        match spec.extension() {
            "wav" => push(&["-c:a", "pcm_s16le"]),
            _ => push(&["-c:a", "aac", "-b:a", "128k"]),
        }
    }
    push(&["-t", &num(spec.duration)]);
    args.push(out.display().to_string());
    args
}

pub fn unvoiced(duration: f64, lines: &[Line]) -> Vec<TimeRange> {
    let mut found = Vec::new();
    let mut cursor = 0.0;
    for line in lines {
        if line.start > cursor {
            found.push(TimeRange {
                start: cursor,
                end: line.start,
            });
        }
        cursor = line.end;
    }
    if duration > cursor {
        found.push(TimeRange {
            start: cursor,
            end: duration,
        });
    }
    found
}

pub fn silences(duration: f64, lines: &[Line]) -> Vec<TimeRange> {
    unvoiced(duration, lines)
        .into_iter()
        .filter(|r| r.end - r.start >= MIN_SILENCE)
        .collect()
}

pub fn transcript(lines: &[Line]) -> Vec<TranscriptSegment> {
    let mut segments: Vec<TranscriptSegment> = lines
        .iter()
        .map(|l| TranscriptSegment {
            start: l.start,
            end: l.end,
            text: l.text.trim().to_string(),
            ..TranscriptSegment::default()
        })
        .collect();
    kerf_core::transcript::ensure_words(&mut segments);
    segments
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Media {
    Generate,
    Declared,
}

fn declared_asset(spec: &AssetSpec, path: &Path) -> Asset {
    let stream = |index, kind| StreamInfo {
        index,
        kind,
        codec: String::new(),
        width: None,
        height: None,
        fps: None,
        sample_rate: None,
        channels: None,
        image: false,
        projection: None,
        rotation: 0,
        color_transfer: None,
        color_primaries: None,
        pix_fmt: None,
        color_space: None,
        color_range: None,
        lead: 0.0,
        time_base: None,
    };
    let mut streams = Vec::new();
    if let Some(v) = &spec.video {
        streams.push(StreamInfo {
            codec: "h264".to_string(),
            width: Some(v.width),
            height: Some(v.height),
            fps: Some(v.fps),
            pix_fmt: Some("yuv420p".to_string()),
            ..stream(streams.len() as u32, StreamKind::Video)
        });
    }
    if spec.audio.is_some() {
        streams.push(StreamInfo {
            codec: "aac".to_string(),
            sample_rate: Some(SAMPLE_RATE),
            channels: Some(1),
            ..stream(streams.len() as u32, StreamKind::Audio)
        });
    }
    Asset {
        id: Uuid::new_v4(),
        path: path.display().to_string(),
        name: spec.name.clone(),
        duration: spec.duration,
        streams,
        imported_at: chrono::Utc::now(),
        source_paths: Vec::new(),
        voiceover: None,
        music_score: None,
        sound_effect: None,
        tags: Vec::new(),
    }
}

fn generate(spec: &AssetSpec, path: &Path) -> Result<()> {
    let mut command = kerf_core::ffmpeg_command();
    command.args(ffmpeg_args(spec, path));
    let done = proc::run_bounded(&mut command, GENERATE_TIMEOUT)
        .with_context(|| format!("ffmpeg could not make {} (set KERF_FFMPEG to the binary)", spec.name))?;
    if !done.status.success() {
        bail!("ffmpeg could not make {}: {}", spec.name, done.stderr.trim());
    }
    Ok(())
}

fn seed(project: &Project, asset: &Asset, spec: &AssetSpec) -> Result<()> {
    let mut analysis = AssetAnalysis {
        asset_id: asset.id,
        ..AssetAnalysis::default()
    };
    if !spec.speech.is_empty() {
        analysis.silence_segments = silences(spec.duration, &spec.speech);
        analysis.transcript = transcript(&spec.speech);
        analysis.ran.extend([AnalysisKind::Silence, AnalysisKind::Transcript]);
    }
    if !spec.scenes.is_empty() {
        analysis.scene_changes = spec.scenes.clone();
        analysis.ran.push(AnalysisKind::Scenes);
    }
    if analysis.ran.is_empty() {
        return Ok(());
    }
    project.set_analysis(&analysis)?;
    Ok(())
}

fn measure(project: &Project, asset: &Asset, spec: &AssetSpec) -> Result<()> {
    if spec.analyze.is_empty() {
        return Ok(());
    }
    let kinds = spec.analyze.iter().map(|n| parse_kind(n)).collect::<Result<Vec<_>>>()?;
    let run = kerf_core::analyze_asset_steps(asset, Some(&kinds), &mut |_| {}, &mut |_| {}, &proc::interrupted)?;
    if let Some(why) = run.failure_summary() {
        bail!("analysing {}: {why}", spec.name);
    }
    project.merge_analysis(&run.patch)?;
    Ok(())
}

pub fn build(fixtures: &[&Fixture], timeline: &[PlacedClip], dir: &Path, media: Media) -> Result<(Project, PathBuf)> {
    let media_dir = dir.join("media");
    std::fs::create_dir_all(&media_dir)?;
    let path = dir.join("project.kerf");
    if path.exists() {
        std::fs::remove_file(&path)?;
    }
    let project = Project::create(&path)?;
    let mut by_name: Vec<(&AssetSpec, Asset)> = Vec::new();
    for spec in fixtures.iter().flat_map(|f| &f.assets) {
        if by_name.iter().any(|(s, _)| s.name == spec.name) {
            bail!("two fixtures both make `{}`", spec.name);
        }
        let file = media_dir.join(&spec.name);
        let asset = match media {
            Media::Generate => {
                generate(spec, &file)?;
                project.import_asset(&file)?
            }
            Media::Declared => {
                let asset = declared_asset(spec, &file);
                project.insert_asset(&asset)?;
                asset
            }
        };
        seed(&project, &asset, spec)?;
        if media == Media::Generate {
            measure(&project, &asset, spec)?;
        }
        by_name.push((spec, asset));
    }
    for clip in timeline {
        let asset = by_name
            .iter()
            .find(|(s, _)| s.name == clip.asset)
            .map(|(_, a)| a.id)
            .with_context(|| format!("timeline names `{}`", clip.asset))?;
        project.add_clip_to_timeline(asset, None, clip.start, clip.end, clip.at)?;
    }
    Ok((project, path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(start: f64, end: f64, text: &str) -> Line {
        Line {
            start,
            end,
            text: text.to_string(),
        }
    }

    fn depth(expr: &str) -> usize {
        let (mut now, mut deepest) = (0usize, 0usize);
        for c in expr.chars() {
            match c {
                '(' => {
                    now += 1;
                    deepest = deepest.max(now);
                }
                ')' => now -= 1,
                _ => {}
            }
        }
        deepest
    }

    #[test]
    fn a_sum_of_many_terms_is_a_balanced_tree_not_a_chain() {
        let terms: Vec<String> = (0..200).map(|i| format!("gte(t,{i})")).collect();
        let sum = balanced_sum(&terms);
        assert!(depth(&sum) < 16, "depth {}", depth(&sum));
        assert_eq!(sum.matches("gte(").count(), 200);
        assert_eq!(balanced_sum(&[]), "0");
        assert_eq!(balanced_sum(&["x".to_string()]), "x");
    }

    #[test]
    fn the_voice_is_gated_by_the_lines() {
        let lines = [line(1.0, 2.5, "a b"), line(4.0, 5.0, "c")];
        let source = audio_source(&AudioSpec::Speech, 6.0, &lines);
        assert!(source.starts_with("aevalsrc=exprs='"), "{source}");
        assert!(
            source.contains("gte(t,1)*lt(t,2.5)") && source.contains("gte(t,4)*lt(t,5)"),
            "{source}"
        );
        assert!(source.ends_with(":s=48000:d=6"), "{source}");
        assert!(depth(&source) < 24);
    }

    #[test]
    fn music_keeps_time_at_its_tempo() {
        let source = audio_source(&AudioSpec::Music { bpm: 120.0 }, 90.0, &[]);
        assert!(source.contains("mod(t,0.5)"), "a beat of 120 bpm is half a second: {source}");
        assert!(source.contains("t/2"), "a bar of four is two seconds: {source}");
        assert!(source.ends_with(":s=48000:d=90"));
    }

    #[test]
    fn scene_steps_shift_the_hue_after_each_time() {
        let video = VideoSpec {
            width: 640,
            height: 360,
            fps: 25.0,
        };
        let plain = video_source(&video, 10.0, &[]);
        assert_eq!(plain, "testsrc2=size=640x360:rate=25:duration=10");
        let stepped = video_source(&video, 10.0, &[3.0, 6.5]);
        assert!(
            stepped.starts_with(&plain) && stepped.contains("hue=h='70*(gte(t,3)+gte(t,6.5))'"),
            "{stepped}"
        );
    }

    #[test]
    fn the_encoder_follows_the_file_name() {
        let spec = |name: &str, video: bool| AssetSpec {
            name: name.to_string(),
            duration: 5.0,
            video: video.then_some(VideoSpec {
                width: 64,
                height: 36,
                fps: 25.0,
            }),
            audio: Some(AudioSpec::Music { bpm: 100.0 }),
            speech: Vec::new(),
            scenes: Vec::new(),
            analyze: Vec::new(),
        };
        let args = |name: &str, video: bool| ffmpeg_args(&spec(name, video), Path::new("/out/file")).join(" ");
        assert!(args("a.wav", false).contains("pcm_s16le") && !args("a.wav", false).contains("libx264"));
        assert!(args("a.m4a", false).contains("-c:a aac") && !args("a.m4a", false).contains("libx264"));
        let mp4 = args("a.mp4", true);
        assert!(
            mp4.contains("libx264") && mp4.contains("yuv420p") && mp4.contains("-g 30"),
            "{mp4}"
        );
        assert!(mp4.ends_with("-t 5 /out/file"), "{mp4}");
        assert_eq!(mp4.matches("-f lavfi").count(), 2);
    }

    #[test]
    fn silences_are_the_stretches_between_lines_of_at_least_half_a_second() {
        let lines = [line(1.0, 3.0, "a"), line(3.3, 5.0, "b"), line(5.5, 8.0, "c")];
        let found = silences(10.0, &lines);
        let spans: Vec<(f64, f64)> = found.iter().map(|r| (r.start, r.end)).collect();
        assert_eq!(spans, vec![(0.0, 1.0), (5.0, 5.5), (8.0, 10.0)]);
        assert!(silences(2.0, &[line(0.0, 2.0, "x")]).is_empty());
        assert_eq!(silences(3.0, &[]).len(), 1);
    }

    #[test]
    fn unvoiced_is_every_stretch_the_lines_leave_quiet_however_short() {
        let lines = [line(1.0, 3.0, "a"), line(3.0, 3.2, "b"), line(3.3, 5.0, "c")];
        let spans: Vec<(f64, f64)> = unvoiced(5.5, &lines).iter().map(|r| (r.start, r.end)).collect();
        assert_eq!(spans, vec![(0.0, 1.0), (3.2, 3.3), (5.0, 5.5)]);
        assert!(unvoiced(2.0, &[line(0.0, 2.0, "x")]).is_empty());
        assert_eq!(unvoiced(3.0, &[]).len(), 1);
    }

    #[test]
    fn the_transcript_has_a_segment_and_estimated_words_per_line() {
        let segments = transcript(&[line(1.0, 3.0, "  Hello there, friend. "), line(4.0, 5.0, "Um,")]);
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].text, "Hello there, friend.");
        assert_eq!(segments[0].words.len(), 3);
        assert!(segments[0].words.iter().all(|w| w.start >= 1.0 && w.end <= 3.0));
        assert_eq!(segments[1].words.len(), 1);
        assert_eq!((segments[1].words[0].start, segments[1].words[0].end), (4.0, 5.0));
    }

    fn scratch() -> PathBuf {
        std::env::temp_dir().join(format!("kerf-evals-fixture-{}", Uuid::new_v4()))
    }

    fn parse(json: &str) -> Fixture {
        let fixture: Fixture = serde_json::from_str(json).unwrap();
        fixture.validate().unwrap();
        fixture
    }

    const TALK: &str = r#"{ "id": "talk", "assets": [ {
        "name": "talk.mp4", "duration": 30,
        "video": { "width": 320, "height": 180, "fps": 25 }, "audio": { "kind": "speech" }, "scenes": [10],
        "speech": [ { "start": 1, "end": 4, "text": "one two three" }, { "start": 8, "end": 12, "text": "four five" } ] } ] }"#;

    #[test]
    fn a_declared_build_seeds_the_analysis_and_places_the_clips_without_ffmpeg() {
        let dir = scratch();
        let fixture = parse(TALK);
        let timeline = [
            PlacedClip {
                asset: "talk.mp4".to_string(),
                start: 0.0,
                end: 5.0,
                at: Some(2.0),
            },
            PlacedClip {
                asset: "talk.mp4".to_string(),
                start: 8.0,
                end: 12.0,
                at: None,
            },
        ];
        let (project, path) = build(&[&fixture], &timeline, &dir, Media::Declared).unwrap();
        assert_eq!(path, dir.join("project.kerf"));
        let assets = project.list_assets().unwrap();
        assert_eq!(assets.len(), 1);
        let asset = &assets[0];
        assert_eq!((asset.name.as_str(), asset.duration), ("talk.mp4", 30.0));
        assert!(asset.has_audio() && asset.streams.iter().any(|s| s.kind == StreamKind::Video));
        let analysis = project.get_analysis(asset.id).unwrap().unwrap();
        assert!(
            analysis.done(AnalysisKind::Silence)
                && analysis.done(AnalysisKind::Transcript)
                && analysis.done(AnalysisKind::Scenes)
        );
        assert_eq!(analysis.scene_changes, vec![10.0]);
        assert_eq!(analysis.transcript.len(), 2);
        let spans: Vec<(f64, f64)> = analysis.silence_segments.iter().map(|r| (r.start, r.end)).collect();
        assert_eq!(spans, vec![(0.0, 1.0), (4.0, 8.0), (12.0, 30.0)]);
        let clips = &project.timeline().unwrap().tracks[0].clips;
        assert_eq!(clips.len(), 2);
        assert_eq!((clips[0].timeline_start, clips[0].duration()), (2.0, 5.0));
        assert_eq!(clips[1].timeline_start, 7.0, "no `at` appends after the last clip");
        project.close();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn building_again_starts_from_a_clean_project() {
        let dir = scratch();
        let fixture = parse(TALK);
        let (first, _) = build(&[&fixture], &[], &dir, Media::Declared).unwrap();
        first.close();
        let (second, _) = build(&[&fixture], &[], &dir, Media::Declared).unwrap();
        assert_eq!(second.list_assets().unwrap().len(), 1);
        second.close();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn two_fixtures_cannot_both_make_one_file() {
        let dir = scratch();
        let fixture = parse(TALK);
        let message = build(&[&fixture, &fixture], &[], &dir, Media::Declared)
            .err()
            .unwrap()
            .to_string();
        assert!(message.contains("both make `talk.mp4`"), "{message}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
