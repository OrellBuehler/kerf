//! The tests that drive the real `ffmpeg` / `ffprobe` binaries: run them with `-- --ignored`.

mod common;

use common::{shipped, solve, start, Scratch};
use kerf_core::{AnalysisKind, Container, ExportOptions, LoudnessPreset, StreamKind};
use kerf_evals::fixture::{self, Media};
use kerf_evals::score::score_task;
use kerf_evals::task::Assertion;

#[test]
#[ignore = "needs ffmpeg"]
fn every_shipped_fixture_renders_probes_and_is_seeded() {
    let suite = shipped();
    for fixture in suite.fixtures.values() {
        let scratch = Scratch::new(&fixture.id);
        let (project, _) = fixture::build(&[fixture], &[], scratch.path(), Media::Generate)
            .unwrap_or_else(|e| panic!("fixture {}: {e:#}", fixture.id));
        for spec in &fixture.assets {
            let asset = common::asset(&project, &spec.name);
            assert!(
                (asset.duration - spec.duration).abs() < 0.3,
                "{} is {} s, want {}",
                spec.name,
                asset.duration,
                spec.duration
            );
            assert_eq!(
                asset.streams.iter().any(|s| s.kind == StreamKind::Video),
                spec.video.is_some()
            );
            assert_eq!(asset.has_audio(), spec.audio.is_some());
            if let Some(v) = &spec.video {
                let frame = asset.streams.iter().find(|s| s.kind == StreamKind::Video).unwrap();
                assert_eq!((frame.width, frame.height), (Some(v.width), Some(v.height)));
            }
            let analysis = project.get_analysis(asset.id).unwrap();
            if !spec.speech.is_empty() {
                let analysis = analysis.as_ref().expect("a speech asset is seeded");
                assert!(analysis.done(AnalysisKind::Transcript) && analysis.done(AnalysisKind::Silence));
                assert_eq!(analysis.transcript.len(), spec.speech.len());
            }
            for name in &spec.analyze {
                let kind: AnalysisKind = serde_json::from_value(serde_json::json!(name)).unwrap();
                assert!(
                    analysis.as_ref().is_some_and(|a| a.done(kind)),
                    "{} was not analysed for {name}",
                    spec.name
                );
            }
        }
    }
}

#[test]
#[ignore = "needs ffmpeg"]
fn the_speech_the_fixture_makes_is_where_its_lines_say() {
    let suite = shipped();
    let scratch = Scratch::new("speech");
    let fixture = &suite.fixtures["tutorial"];
    let (project, _) = fixture::build(&[fixture], &[], scratch.path(), Media::Generate).unwrap();
    let asset = common::asset(&project, "tutorial.mp4");
    let measured =
        kerf_core::analyze_asset_steps(&asset, Some(&[AnalysisKind::Silence]), &mut |_| {}, &mut |_| {}, &|| false).unwrap();
    let silences = &measured.patch.silence_segments;
    let seeded = project.get_analysis(asset.id).unwrap().unwrap().silence_segments;
    for want in &seeded {
        assert!(
            silences
                .iter()
                .any(|s| (s.start - want.start).abs() < 0.3 && (s.end - want.end).abs() < 0.3),
            "ffmpeg's silencedetect does not find the seeded silence {want:?} in {silences:?}"
        );
    }
}

fn export_for(task: &str) -> ExportOptions {
    match task {
        "podcast-cleanup" => ExportOptions {
            container: Container::M4a,
            loudness: Some(LoudnessPreset::Apple),
            ..ExportOptions::default()
        },
        _ => ExportOptions::default(),
    }
}

#[test]
#[ignore = "needs ffmpeg"]
fn every_shipped_task_passes_on_real_media_with_its_solution_and_an_export() {
    let suite = shipped();
    for task in &suite.tasks {
        let scratch = Scratch::new(&task.id);
        let mut project = start(&suite, task, &scratch, Media::Generate).unwrap();
        solve(&mut project, task).unwrap();
        let out = scratch.path().join("out");
        std::fs::create_dir_all(&out).unwrap();
        for spec in &task.assertions {
            if let Assertion::Export { path, .. } = spec {
                let timeline = project.working_timeline().unwrap();
                let assets = project.list_assets().unwrap();
                let (status, _) = kerf_core::render_measured(
                    &timeline,
                    &assets,
                    &out.join(path),
                    &export_for(&task.id),
                    &mut |_| {},
                    &|| false,
                )
                .unwrap_or_else(|e| panic!("{}: the export failed: {e}", task.id));
                assert_eq!(status, kerf_core::RenderStatus::Completed);
            }
        }
        let scored = score_task(&mut project, task, &common::truth(&suite, task), &out).unwrap();
        let wrong: Vec<String> = scored
            .outcomes
            .iter()
            .filter(|o| !o.ok)
            .map(|o| format!("{}: {}", o.kind, o.detail))
            .collect();
        assert!(wrong.is_empty(), "{}: {wrong:#?}", task.id);
    }
}
