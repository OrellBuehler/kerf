#![allow(dead_code)]

use std::path::{Path, PathBuf};

use anyhow::Result;
use kerf_core::{
    Asset, AudioEffect, CaptionOptions, Delivery, EditSource, Fit, Project, StreamKind, SvgDoc, TimeRange, TitleClipPlacement,
};
use kerf_evals::fixture::{self, Media};
use kerf_evals::score::Truth;
use kerf_evals::task::{Assertion, Suite, Task};
use uuid::Uuid;

pub const TITLE_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 160 90"><text x="8" y="80" font-size="8" fill="#ffffff">Maria Santos, Baker</text></svg>"##;

pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("kerf-evals-test-{tag}-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn evals_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../evals")
}

pub fn shipped() -> Suite {
    Suite::load(&evals_dir()).expect("the shipped evals load")
}

pub fn assertions(json: &str) -> Vec<Assertion> {
    serde_json::from_str(json).expect("assertions parse")
}

pub fn start(suite: &Suite, task: &Task, scratch: &Scratch, media: Media) -> Result<Project> {
    let (project, _) = fixture::build(&suite.fixtures_of(task), &task.timeline, scratch.path(), media)?;
    Ok(project)
}

pub fn truth(suite: &Suite, task: &Task) -> Truth {
    Truth::of(&suite.fixtures_of(task))
}

pub fn asset(project: &Project, name: &str) -> Asset {
    project
        .list_assets()
        .unwrap()
        .into_iter()
        .find(|a| a.name == name)
        .unwrap_or_else(|| panic!("no asset {name}"))
}

/// The edits that satisfy a shipped task, made the way an agent could with the project's own operations.
pub fn solve(project: &mut Project, task: &Task) -> Result<()> {
    project.set_actor(EditSource::Agent);
    project.set_agent_review(task.review);
    match task.id.as_str() {
        "interview-to-45s" => {
            project.cut_clip(asset(project, "interview.mp4").id, 14.0, 60.0)?;
        }
        "remove-dead-air" => {
            project.remove_silence(asset(project, "tutorial.mp4").id)?;
        }
        "podcast-cleanup" => {
            let podcast = asset(project, "podcast.wav");
            let mut cuts: Vec<TimeRange> = project.get_analysis(podcast.id)?.unwrap().silence_segments;
            cuts.extend(project.filler_words(podcast.id, &[])?.iter().map(|f| TimeRange {
                start: f.start,
                end: f.end,
            }));
            cuts.sort_by(|a, b| a.start.total_cmp(&b.start));
            let mut keep = Vec::new();
            let mut cursor = 0.0;
            for cut in &cuts {
                if cut.start > cursor {
                    keep.push((cursor, cut.start));
                }
                cursor = cursor.max(cut.end);
            }
            if cursor < podcast.duration {
                keep.push((cursor, podcast.duration));
            }
            for (from, to) in keep {
                let clip = project.add_clip_to_timeline(podcast.id, None, from, to, None)?;
                project.set_fade(clip.id, Some(0.03), Some(0.03))?;
                project.set_audio_effects(
                    clip.id,
                    vec![
                        AudioEffect::Highpass { hz: 80.0 },
                        AudioEffect::Compressor {
                            threshold_db: -18.0,
                            ratio: 3.0,
                            attack_ms: 10.0,
                            release_ms: 120.0,
                            makeup_db: 2.0,
                        },
                    ],
                )?;
            }
        }
        "reel-from-interview" => {
            project.cut_clip(asset(project, "interview.mp4").id, 14.0, 50.0)?;
            project.set_delivery_format(Some(Delivery {
                width: 1080,
                height: 1920,
                fit: Fit::default(),
                fps: None,
            }))?;
            project.generate_captions(CaptionOptions::default())?;
        }
        "music-bed" => {
            let bed = asset(project, "bed.m4a");
            let clip = project.add_clip_to_timeline(bed.id, None, 0.0, 60.0, Some(0.0))?;
            let track = project
                .working_timeline()?
                .tracks
                .iter()
                .find(|t| t.clips.iter().any(|c| c.id == clip.id))
                .map(|t| t.id)
                .unwrap();
            project.set_track_duck(track, true)?;
            project.set_fade(clip.id, None, Some(2.0))?;
        }
        "deliver-youtube" => {
            let flash = project
                .working_timeline()?
                .tracks
                .iter()
                .filter(|t| t.kind == StreamKind::Video)
                .flat_map(|t| t.clips.iter())
                .find(|c| c.duration() < 0.1)
                .map(|c| c.id)
                .unwrap();
            project.ripple_delete(flash)?;
            let late = project
                .working_timeline()?
                .tracks
                .iter()
                .flat_map(|t| t.clips.iter())
                .find(|c| c.timeline_start > 12.5)
                .map(|c| c.id)
                .unwrap();
            project.move_clip(late, 12.0, None)?;
            project.set_delivery_format(Some(Delivery {
                width: 1920,
                height: 1080,
                fit: Fit::default(),
                fps: None,
            }))?;
        }
        "lower-third-title" => {
            let placement = TitleClipPlacement {
                track_id: None,
                name: Some("Maria Santos, Baker".to_string()),
            };
            project.add_title_clip_parsed(SvgDoc::parse(TITLE_SVG)?, 1.0, Some(6.0), placement)?;
        }
        "review-trim" => {
            let clip = project.working_timeline()?.tracks[0].clips[0].id;
            project.trim(clip, Some(14.0), None, None)?;
        }
        other => panic!("no oracle solution for task {other}: write one in tests/shipped.rs"),
    }
    Ok(())
}
