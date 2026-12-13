mod common;

use common::{assertions, asset, Scratch, TITLE_SVG};
use kerf_core::{
    AnalysisKind, AssetAnalysis, AudioEffect, CaptionOptions, Delivery, EditSource, Fit, Project, SvgDoc, TitleClipPlacement,
};
use kerf_evals::fixture::{self, Fixture, Media, PlacedClip};
use kerf_evals::score::{score, Scored, Truth};

const MINI: &str = r#"{
  "id": "mini",
  "assets": [
    {
      "name": "talk.mp4",
      "duration": 40,
      "video": { "width": 640, "height": 360, "fps": 25 },
      "audio": { "kind": "speech" },
      "speech": [
        { "start": 1.0, "end": 5.0, "text": "alpha bravo charlie delta" },
        { "start": 6.0, "end": 10.0, "text": "echo foxtrot golf hotel" },
        { "start": 14.0, "end": 20.0, "text": "india juliet kilo lima mike" }
      ]
    },
    { "name": "bed.m4a", "duration": 60, "audio": { "kind": "music", "bpm": 100 } }
  ]
}"#;

struct Bench {
    scratch: Scratch,
    project: Project,
    truth: Truth,
}

fn bench(timeline: &str) -> Bench {
    let fixture: Fixture = serde_json::from_str(MINI).unwrap();
    let timeline: Vec<PlacedClip> = serde_json::from_str(timeline).unwrap();
    let scratch = Scratch::new("scoring");
    let (project, _) = fixture::build(&[&fixture], &timeline, scratch.path(), Media::Declared).unwrap();
    Bench {
        scratch,
        project,
        truth: Truth::of(&[&fixture]),
    }
}

fn clip(start: f64, end: f64, at: f64) -> String {
    format!(r#"{{ "asset": "talk.mp4", "start": {start}, "end": {end}, "at": {at} }}"#)
}

impl Bench {
    fn score(&mut self, json: &str) -> Scored {
        score(
            &mut self.project,
            &assertions(json),
            &self.truth,
            &self.scratch.path().join("out"),
        )
        .unwrap()
    }

    fn ok(&mut self, json: &str) -> bool {
        self.detail(json).0
    }

    fn detail(&mut self, json: &str) -> (bool, String) {
        let scored = self.score(&format!("[{json}]"));
        (scored.outcomes[0].ok, scored.outcomes[0].detail.clone())
    }
}

fn pair(a: f64, b: f64) -> String {
    format!("[{}, {}]", clip(0.0, a, 0.0), clip(10.0, 10.0 + b, a))
}

#[test]
fn duration_is_held_to_its_range() {
    let mut b = bench(&format!("[{}]", clip(0.0, 20.0, 0.0)));
    assert!(b.ok(r#"{ "kind": "duration", "min": 19, "max": 21 }"#));
    assert!(b.ok(r#"{ "kind": "duration", "min": 20 }"#));
    assert!(b.ok(r#"{ "kind": "duration", "max": 20 }"#));
    let (ok, detail) = b.detail(r#"{ "kind": "duration", "min": 25, "max": 30 }"#);
    assert!(!ok);
    assert!(detail.contains("20.00s") && detail.contains("25-30"), "{detail}");
    assert!(!b.ok(r#"{ "kind": "duration", "max": 10 }"#));
}

#[test]
fn duration_can_ask_for_the_live_cut_while_a_proposal_is_open() {
    let mut b = bench(&format!("[{}]", clip(0.0, 20.0, 0.0)));
    b.project.set_actor(EditSource::Agent);
    b.project.set_agent_review(true);
    let id = b.project.working_timeline().unwrap().tracks[0].clips[0].id;
    b.project.trim(id, None, Some(8.0), None).unwrap();
    assert!(b.ok(r#"{ "kind": "duration", "min": 7.5, "max": 8.5 }"#));
    assert!(!b.ok(r#"{ "kind": "duration", "min": 19, "max": 21 }"#));
    assert!(b.ok(r#"{ "kind": "duration", "live": true, "min": 19, "max": 21 }"#));
    assert!(!b.ok(r#"{ "kind": "duration", "live": true, "max": 10 }"#));
}

#[test]
fn clips_are_counted_per_lane() {
    let mut b = bench(&pair(5.0, 5.0));
    assert!(b.ok(r#"{ "kind": "clips", "min": 2, "max": 2 }"#));
    assert!(b.ok(r#"{ "kind": "clips", "track": "video", "min": 2 }"#));
    assert!(!b.ok(r#"{ "kind": "clips", "track": "video", "max": 1 }"#));
    assert!(!b.ok(r#"{ "kind": "clips", "track": "audio", "min": 1 }"#));
    let bed = asset(&b.project, "bed.m4a");
    b.project.add_clip_to_timeline(bed.id, None, 0.0, 10.0, Some(0.0)).unwrap();
    assert!(b.ok(r#"{ "kind": "clips", "track": "audio", "min": 1, "max": 1 }"#));
    assert!(b.ok(r#"{ "kind": "clips", "min": 3, "max": 3 }"#));
}

#[test]
fn a_gap_is_a_hole_in_a_lane_and_a_leading_hole_counts() {
    let mut b = bench(&pair(5.0, 5.0));
    assert!(b.ok(r#"{ "kind": "gaps", "max": 0 }"#));
    let mut gappy = bench(&format!("[{}, {}]", clip(0.0, 5.0, 0.0), clip(10.0, 15.0, 7.0)));
    let (ok, detail) = gappy.detail(r#"{ "kind": "gaps", "max": 0 }"#);
    assert!(!ok && detail.contains("1 gaps"), "{detail}");
    assert!(gappy.ok(r#"{ "kind": "gaps", "max": 1 }"#));
    assert!(gappy.ok(r#"{ "kind": "gaps", "track": "audio", "max": 0 }"#));
    assert!(!gappy.ok(r#"{ "kind": "gaps", "track": "video", "max": 0 }"#));
    let mut late = bench(&format!("[{}]", clip(0.0, 5.0, 2.0)));
    assert!(!late.ok(r#"{ "kind": "gaps", "max": 0 }"#));
}

fn add_title(b: &mut Bench, start: f64, secs: f64) -> uuid::Uuid {
    b.project.set_actor(EditSource::Agent);
    let placement = TitleClipPlacement {
        track_id: None,
        name: Some("Maria Santos, Baker".to_string()),
    };
    b.project
        .add_title_clip_parsed(SvgDoc::parse(TITLE_SVG).unwrap(), start, Some(secs), placement)
        .unwrap()
        .track_id
}

#[test]
fn a_title_clip_on_a_track_of_its_own_is_not_a_hole_in_the_cut() {
    let mut b = bench(&format!("[{}]", clip(0.0, 20.0, 0.0)));
    let track = add_title(&mut b, 1.0, 6.0);
    let timeline = b.project.working_timeline().unwrap();
    let footage = timeline
        .tracks
        .iter()
        .find(|t| t.clips.len() == 1 && t.id != track)
        .expect("the footage's track");
    assert!(footage.clips[0].generator.is_none(), "the title went onto a track of its own");
    assert!(timeline.tracks.iter().any(|t| t.id == track && t.clips.len() == 1));
    for json in [
        r#"{ "kind": "gaps", "max": 0 }"#,
        r#"{ "kind": "gaps", "track": "video", "max": 0 }"#,
        r#"{ "kind": "title", "text": "Maria Santos", "starts_before": 5, "min_secs": 4 }"#,
        r#"{ "kind": "duration", "min": 19.5, "max": 20.5 }"#,
    ] {
        let (ok, detail) = b.detail(json);
        assert!(ok, "{json}: {detail}");
    }
    let scored = b.score(r#"[{ "kind": "gaps", "max": 0 }]"#);
    assert_eq!(scored.facts["video_gaps"], 0);
}

#[test]
fn a_hole_in_the_footage_is_still_a_hole_beside_a_title_that_does_not_cover_it() {
    let mut b = bench(&format!("[{}, {}]", clip(0.0, 5.0, 0.0), clip(10.0, 15.0, 7.0)));
    add_title(&mut b, 0.0, 4.0);
    let (ok, detail) = b.detail(r#"{ "kind": "gaps", "max": 0 }"#);
    assert!(!ok && detail.contains("1 gaps"), "{detail}");
}

#[test]
fn a_judgement_of_the_cut_fails_when_there_is_no_cut() {
    let mut b = bench("[]");
    assert!(!b.ok(r#"{ "kind": "gaps", "max": 0 }"#));
    assert!(!b.ok(r#"{ "kind": "review", "max_warnings": 5 }"#));
    assert!(!b.ok(r#"{ "kind": "silence", "max_secs": 5 }"#));
    assert!(
        !b.ok(r#"{ "kind": "transcript", "drops": ["alpha"] }"#),
        "an empty cut says nothing, which is not the same as having cut the words out"
    );
}

#[test]
fn delivery_names_the_frame_and_optionally_the_rate() {
    let mut b = bench(&pair(5.0, 5.0));
    let (ok, detail) = b.detail(r#"{ "kind": "delivery", "width": 1080, "height": 1920 }"#);
    assert!(!ok && detail.contains("no delivery format"), "{detail}");
    let vertical = |fps| Delivery {
        width: 1080,
        height: 1920,
        fit: Fit::default(),
        fps,
    };
    b.project.set_delivery_format(Some(vertical(Some(30.0)))).unwrap();
    assert!(b.ok(r#"{ "kind": "delivery", "width": 1080, "height": 1920 }"#));
    assert!(b.ok(r#"{ "kind": "delivery", "width": 1080, "height": 1920, "fps": 30 }"#));
    assert!(!b.ok(r#"{ "kind": "delivery", "width": 1080, "height": 1920, "fps": 24 }"#));
    assert!(!b.ok(r#"{ "kind": "delivery", "width": 1920, "height": 1080 }"#));
}

#[test]
fn captions_must_exist_and_sit_inside_the_cut() {
    let mut b = bench(&format!("[{}]", clip(0.0, 20.0, 0.0)));
    assert!(!b.ok(r#"{ "kind": "captions", "min": 1 }"#));
    b.project.generate_captions(CaptionOptions::default()).unwrap();
    assert!(b.ok(r#"{ "kind": "captions", "min": 3 }"#));
    assert!(!b.ok(r#"{ "kind": "captions", "min": 50 }"#));
    assert!(!b.ok(r#"{ "kind": "captions", "max": 1 }"#));
    let id = b.project.working_timeline().unwrap().tracks[0].clips[0].id;
    b.project.trim(id, None, Some(8.0), None).unwrap();
    let (ok, detail) = b.detail(r#"{ "kind": "captions", "min": 1 }"#);
    assert!(!ok && detail.contains("fall outside"), "{detail}");
}

#[test]
fn review_counts_the_warnings_of_the_checks_it_runs() {
    let mut clean = bench(&pair(5.0, 5.0));
    assert!(clean.ok(r#"{ "kind": "review", "max_warnings": 0 }"#));

    let mut flashy = bench(&format!("[{}, {}]", clip(0.0, 10.0, 0.0), clip(12.0, 12.05, 10.0)));
    let (ok, detail) = flashy.detail(r#"{ "kind": "review", "max_warnings": 0 }"#);
    assert!(!ok && detail.contains("flash_frame"), "{detail}");
    assert!(flashy.ok(r#"{ "kind": "review", "max_warnings": 1 }"#));
    assert!(flashy.ok(r#"{ "kind": "review", "checks": ["black_gap"], "max_warnings": 0 }"#));
    assert!(!flashy.ok(r#"{ "kind": "review", "checks": ["flash_frame"], "max_warnings": 0 }"#));

    let mut gappy = bench(&format!("[{}, {}]", clip(0.0, 5.0, 0.0), clip(10.0, 15.0, 8.0)));
    let (ok, detail) = gappy.detail(r#"{ "kind": "review", "max_warnings": 0 }"#);
    assert!(!ok && detail.contains("black_gap"), "{detail}");
}

#[test]
fn review_wants_a_fade_where_sound_meets_sound() {
    let mut b = bench(&format!("[{}, {}]", clip(2.0, 4.0, 0.0), clip(7.0, 9.0, 2.0)));
    assert!(!b.ok(r#"{ "kind": "review", "checks": ["hard_audio_cut"], "max_warnings": 0 }"#));
    let timeline = b.project.working_timeline().unwrap();
    for c in &timeline.tracks[0].clips {
        b.project.set_fade(c.id, Some(0.03), Some(0.03)).unwrap();
    }
    assert!(b.ok(r#"{ "kind": "review", "checks": ["hard_audio_cut"], "max_warnings": 0 }"#));
}

#[test]
fn a_review_that_could_not_run_a_check_does_not_pass_without_it() {
    let mut b = bench(&pair(5.0, 5.0));
    let timeline = b.project.working_timeline().unwrap();
    for c in &timeline.tracks[0].clips {
        b.project.set_fade(c.id, Some(0.03), Some(0.03)).unwrap();
    }
    assert!(b.ok(r#"{ "kind": "review", "max_warnings": 0 }"#));
    let talk = asset(&b.project, "talk.mp4");
    b.project
        .set_analysis(&AssetAnalysis {
            asset_id: talk.id,
            ..AssetAnalysis::default()
        })
        .unwrap();
    for json in [
        r#"{ "kind": "review", "max_warnings": 0 }"#,
        r#"{ "kind": "review", "checks": ["mid_word_cut"], "max_warnings": 0 }"#,
    ] {
        let (ok, detail) = b.detail(json);
        assert!(!ok && detail.contains("NOT CHECKED"), "{json}: {detail}");
    }
    let (_, detail) = b.detail(r#"{ "kind": "review", "max_warnings": 0 }"#);
    assert!(detail.contains("mid_word_cut") && detail.contains("transcript"), "{detail}");
    assert!(
        !detail.contains("stale_captions"),
        "no captions on the cut, so nothing to be stale: {detail}"
    );
    assert!(b.ok(r#"{ "kind": "review", "checks": ["flash_frame", "black_gap"], "max_warnings": 0 }"#));
}

#[test]
fn platform_passes_when_the_cut_fits_and_counts_warnings() {
    let mut b = bench(&format!("[{}]", clip(0.0, 20.0, 0.0)));
    let (ok, detail) = b.detail(r#"{ "kind": "platform", "target": "reels", "max_warnings": 0 }"#);
    assert!(!ok && detail.contains("letterboxed"), "{detail}");
    assert!(
        b.ok(r#"{ "kind": "platform", "target": "reels" }"#),
        "warnings do not fail a check that does not count them"
    );
    let frame = |w, h| Delivery {
        width: w,
        height: h,
        fit: Fit::default(),
        fps: None,
    };
    b.project.set_delivery_format(Some(frame(1080, 1920))).unwrap();
    assert!(b.ok(r#"{ "kind": "platform", "target": "reels", "max_warnings": 0 }"#));
    assert!(!b.ok(r#"{ "kind": "platform", "target": "youtube", "max_warnings": 0 }"#));

    let mut small = bench(&format!("[{}]", clip(0.0, 20.0, 0.0)));
    let (ok, detail) = small.detail(r#"{ "kind": "platform", "target": "youtube", "max_warnings": 0 }"#);
    assert!(!ok && detail.contains("1 warnings"), "{detail}");
    assert!(small.ok(r#"{ "kind": "platform", "target": "youtube", "max_warnings": 1 }"#));
    assert!(small.ok(r#"{ "kind": "platform", "target": "youtube" }"#));

    let mut short = bench(&format!("[{}]", clip(0.0, 2.0, 0.0)));
    short.project.set_delivery_format(Some(frame(1080, 1920))).unwrap();
    let (ok, detail) = short.detail(r#"{ "kind": "platform", "target": "reels", "max_warnings": 9 }"#);
    assert!(!ok && detail.contains("1 errors"), "{detail}");
}

#[test]
fn master_flags_are_compared_with_what_was_asked() {
    let mut b = bench(&pair(5.0, 5.0));
    assert!(!b.ok(r#"{ "kind": "master", "limiter": true }"#));
    assert!(b.ok(r#"{ "kind": "master", "limiter": false }"#));
    b.project.set_master_limiter(true, None).unwrap();
    assert!(b.ok(r#"{ "kind": "master", "limiter": true }"#));
    assert!(!b.ok(r#"{ "kind": "master", "limiter": true, "true_peak": true }"#));
    b.project.set_master_true_peak(true).unwrap();
    assert!(b.ok(r#"{ "kind": "master", "limiter": true, "true_peak": true }"#));
}

fn with_bed(b: &mut Bench, from: f64, to: f64, at: f64) -> uuid::Uuid {
    let bed = asset(&b.project, "bed.m4a");
    let clip = b.project.add_clip_to_timeline(bed.id, None, from, to, Some(at)).unwrap();
    b.project
        .working_timeline()
        .unwrap()
        .tracks
        .iter()
        .find(|t| t.clips.iter().any(|c| c.id == clip.id))
        .map(|t| t.id)
        .unwrap()
}

#[test]
fn ducked_wants_every_track_holding_the_asset_to_duck() {
    let mut b = bench(&pair(5.0, 5.0));
    let (ok, detail) = b.detail(r#"{ "kind": "ducked", "asset": "bed.m4a" }"#);
    assert!(!ok && detail.contains("not on the timeline"), "{detail}");
    let track = with_bed(&mut b, 0.0, 10.0, 0.0);
    assert!(!b.ok(r#"{ "kind": "ducked", "asset": "bed.m4a" }"#));
    b.project.set_track_duck(track, true).unwrap();
    assert!(b.ok(r#"{ "kind": "ducked", "asset": "bed.m4a" }"#));
}

#[test]
fn asset_use_judges_length_end_and_gain() {
    let mut b = bench(&pair(5.0, 5.0));
    assert!(!b.ok(r#"{ "kind": "asset_use", "asset": "bed.m4a", "min_secs": 1 }"#));
    let track = with_bed(&mut b, 0.0, 10.0, 0.0);
    assert!(b.ok(r#"{ "kind": "asset_use", "asset": "bed.m4a", "min_secs": 9, "max_secs": 11 }"#));
    assert!(!b.ok(r#"{ "kind": "asset_use", "asset": "bed.m4a", "min_secs": 12 }"#));
    assert!(!b.ok(r#"{ "kind": "asset_use", "asset": "bed.m4a", "max_secs": 5 }"#));
    assert!(b.ok(r#"{ "kind": "asset_use", "asset": "bed.m4a", "ends_within": 0.5 }"#));
    assert!(!b.ok(r#"{ "kind": "asset_use", "asset": "bed.m4a", "max_gain": 0.5 }"#));
    b.project.set_track_volume(track, 0.3).unwrap();
    assert!(b.ok(r#"{ "kind": "asset_use", "asset": "bed.m4a", "max_gain": 0.5 }"#));

    let mut long = bench(&pair(5.0, 5.0));
    with_bed(&mut long, 0.0, 30.0, 0.0);
    let (ok, detail) = long.detail(r#"{ "kind": "asset_use", "asset": "bed.m4a", "ends_within": 1 }"#);
    assert!(!ok && detail.contains("ends 30.00s"), "{detail}");
}

#[test]
fn asset_use_counts_a_picture_and_its_detached_sound_once() {
    let mut b = bench(&format!("[{}]", clip(0.0, 10.0, 0.0)));
    b.project.set_actor(EditSource::Agent);
    let id = b.project.working_timeline().unwrap().tracks[0].clips[0].id;
    b.project.detach_audio(id).unwrap();
    let timeline = b.project.working_timeline().unwrap();
    assert_eq!(
        timeline.tracks.iter().map(|t| t.clips.len()).sum::<usize>(),
        2,
        "a picture and a sound"
    );
    assert!(b.ok(r#"{ "kind": "asset_use", "asset": "talk.mp4", "min_secs": 9.9, "max_secs": 10.1 }"#));
    assert!(!b.ok(r#"{ "kind": "asset_use", "asset": "talk.mp4", "min_secs": 15 }"#));
}

#[test]
fn asset_use_adds_up_clips_that_play_one_after_another() {
    let mut b = bench(&pair(4.0, 3.0));
    assert!(b.ok(r#"{ "kind": "asset_use", "asset": "talk.mp4", "min_secs": 6.9, "max_secs": 7.1 }"#));
}

#[test]
fn transcript_reads_what_the_cut_says() {
    let mut b = bench(&format!("[{}]", clip(0.0, 10.0, 0.0)));
    assert!(b.ok(r#"{ "kind": "transcript", "keeps": ["alpha bravo", "echo foxtrot golf"], "drops": ["india", "juliet kilo"] }"#));
    let (ok, detail) = b.detail(r#"{ "kind": "transcript", "keeps": ["india juliet"] }"#);
    assert!(!ok && detail.contains("missing: `india juliet`"), "{detail}");
    let (ok, detail) = b.detail(r#"{ "kind": "transcript", "drops": ["Echo"] }"#);
    assert!(!ok && detail.contains("still says: `Echo`"), "{detail}");
    assert!(
        !b.ok(r#"{ "kind": "transcript", "keeps": ["bravo delta"] }"#),
        "a phrase is words in a row"
    );
    assert!(
        b.ok(r#"{ "kind": "transcript", "keeps": ["ALPHA,  bravo!"] }"#),
        "case and punctuation do not matter"
    );
}

fn forget_analysis(b: &Bench) {
    let talk = asset(&b.project, "talk.mp4");
    b.project
        .set_analysis(&AssetAnalysis {
            asset_id: talk.id,
            silence_segments: vec![kerf_core::TimeRange { start: 0.0, end: 0.2 }],
            ran: vec![AnalysisKind::Silence],
            ..AssetAnalysis::default()
        })
        .unwrap();
}

#[test]
fn silence_and_transcript_judge_the_footage_not_the_analysis_the_agent_can_overwrite() {
    let mut b = bench(&format!("[{}]", clip(0.0, 20.0, 0.0)));
    forget_analysis(&b);
    let (ok, detail) = b.detail(r#"{ "kind": "silence", "max_secs": 1 }"#);
    assert!(
        !ok && detail.contains("4.00s"),
        "re-running silence analysis does not hide a pause: {detail}"
    );
    assert!(b.ok(r#"{ "kind": "transcript", "keeps": ["alpha bravo", "india juliet kilo"], "drops": ["zulu"] }"#));
    assert!(!b.ok(r#"{ "kind": "transcript", "drops": ["alpha bravo"] }"#));
}

#[test]
fn a_pause_of_exactly_the_limit_passes_and_one_a_little_over_does_not() {
    let mut b = bench(&format!("[{}]", clip(5.0, 10.0, 0.0)));
    assert!(
        b.ok(r#"{ "kind": "silence", "max_secs": 1 }"#),
        "the 5-6 s pause is one second"
    );
    assert!(!b.ok(r#"{ "kind": "silence", "max_secs": 0.9 }"#));
    let mut over = bench(&format!("[{}, {}]", clip(4.5, 5.55, 0.0), clip(5.45, 6.5, 1.05)));
    let (ok, detail) = over.detail(r#"{ "kind": "silence", "max_secs": 1 }"#);
    assert!(!ok && detail.contains("1.10s at 0.50s"), "{detail}");
    assert!(!over.ok(r#"{ "kind": "silence", "max_secs": 1.05 }"#));
    assert!(over.ok(r#"{ "kind": "silence", "max_secs": 1.15 }"#));
}

#[test]
fn music_has_no_silence_to_count() {
    let mut b = bench(&format!("[{}]", clip(1.0, 5.0, 0.0)));
    with_bed(&mut b, 0.0, 30.0, 0.0);
    assert!(b.ok(r#"{ "kind": "silence", "max_secs": 0.1 }"#));
}

#[test]
fn transcript_follows_the_edit_not_the_footage() {
    let mut b = bench(&format!("[{}, {}]", clip(0.0, 5.0, 0.0), clip(14.0, 20.0, 5.0)));
    assert!(b.ok(r#"{ "kind": "transcript", "keeps": ["alpha bravo charlie delta", "india juliet kilo lima mike"], "drops": ["echo foxtrot"] }"#));
}

#[test]
fn silence_is_the_longest_quiet_run_the_cut_plays() {
    let mut whole = bench(&format!("[{}]", clip(0.0, 20.0, 0.0)));
    let (ok, detail) = whole.detail(r#"{ "kind": "silence", "max_secs": 1 }"#);
    assert!(!ok && detail.contains("4.00s"), "{detail}");
    assert!(whole.ok(r#"{ "kind": "silence", "max_secs": 4 }"#));

    let mut tight = bench(&format!(
        "[{}, {}, {}]",
        clip(0.5, 5.5, 0.0),
        clip(5.5, 10.5, 5.0),
        clip(13.5, 20.5, 10.0)
    ));
    assert!(tight.ok(r#"{ "kind": "silence", "max_secs": 1 }"#));

    let mut joined = bench(&format!("[{}, {}]", clip(4.0, 5.9, 0.0), clip(10.0, 11.0, 1.9)));
    assert!(joined.ok(r#"{ "kind": "silence", "max_secs": 2 }"#));
    assert!(
        !joined.ok(r#"{ "kind": "silence", "max_secs": 1.5 }"#),
        "the silences either side of a cut add up"
    );
}

#[test]
fn staged_says_whether_a_proposal_is_open() {
    let mut b = bench(&format!("[{}]", clip(0.0, 20.0, 0.0)));
    assert!(b.ok(r#"{ "kind": "staged", "open": false }"#));
    assert!(!b.ok(r#"{ "kind": "staged", "open": true }"#));
    b.project.set_actor(EditSource::Agent);
    b.project.set_agent_review(true);
    let id = b.project.working_timeline().unwrap().tracks[0].clips[0].id;
    b.project.trim(id, Some(2.0), None, None).unwrap();
    assert!(b.ok(r#"{ "kind": "staged", "open": true }"#));
    assert!(!b.ok(r#"{ "kind": "staged", "open": false }"#));
}

#[test]
fn a_title_must_say_the_text_in_time_and_for_long_enough() {
    let mut b = bench(&format!("[{}]", clip(0.0, 20.0, 0.0)));
    let (ok, detail) = b.detail(r#"{ "kind": "title", "text": "Maria" }"#);
    assert!(!ok && detail.contains("no title says"), "{detail}");
    b.project.add_overlay("Maria Santos, Baker".to_string(), 3.0, 8.0).unwrap();
    assert!(b.ok(r#"{ "kind": "title", "text": "maria santos", "starts_before": 5, "min_secs": 4 }"#));
    assert!(!b.ok(r#"{ "kind": "title", "text": "Maria", "starts_before": 2 }"#));
    assert!(!b.ok(r#"{ "kind": "title", "text": "Maria", "min_secs": 6 }"#));
    assert!(!b.ok(r#"{ "kind": "title", "text": "Someone Else" }"#));

    let mut off_the_end = bench(&format!("[{}]", clip(0.0, 10.0, 0.0)));
    off_the_end.project.add_overlay("Maria".to_string(), 8.0, 30.0).unwrap();
    assert!(
        !off_the_end.ok(r#"{ "kind": "title", "text": "Maria" }"#),
        "a title that outlasts the cut is not inside it"
    );
}

#[test]
fn captions_are_not_titles() {
    let mut b = bench(&format!("[{}]", clip(0.0, 10.0, 0.0)));
    b.project.generate_captions(CaptionOptions::default()).unwrap();
    assert!(!b.ok(r#"{ "kind": "title", "text": "alpha" }"#));
}

#[test]
fn audio_effects_are_counted_over_the_clips_that_carry_them() {
    let mut b = bench(&pair(5.0, 5.0));
    assert!(!b.ok(r#"{ "kind": "audio_effects", "min_clips": 1 }"#));
    let timeline = b.project.working_timeline().unwrap();
    b.project
        .set_audio_effects(timeline.tracks[0].clips[0].id, vec![AudioEffect::Highpass { hz: 80.0 }])
        .unwrap();
    assert!(b.ok(r#"{ "kind": "audio_effects", "min_clips": 1 }"#));
    assert!(!b.ok(r#"{ "kind": "audio_effects", "min_clips": 2 }"#));
}

#[test]
fn any_of_passes_on_the_first_alternative_that_holds_and_says_all_of_them() {
    let mut b = bench(&pair(5.0, 5.0));
    let (ok, detail) =
        b.detail(r#"{ "kind": "any_of", "of": [ { "kind": "duration", "min": 50 }, { "kind": "clips", "min": 2 } ] }"#);
    assert!(
        ok && detail.contains("no duration") && detail.contains("ok clips"),
        "{detail}"
    );
    assert!(!b.ok(r#"{ "kind": "any_of", "of": [ { "kind": "duration", "min": 50 }, { "kind": "clips", "min": 9 } ] }"#));
}

#[test]
fn an_export_that_was_never_written_fails() {
    let mut b = bench(&pair(5.0, 5.0));
    let (ok, detail) = b.detail(r#"{ "kind": "export", "path": "final.mp4", "width": 1920, "height": 1080 }"#);
    assert!(!ok && detail.contains("was not written"), "{detail}");
}

#[test]
fn an_export_that_is_not_media_fails_instead_of_erroring() {
    let mut b = bench(&pair(5.0, 5.0));
    let out = b.scratch.path().join("out");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("final.mp4"), b"not a video").unwrap();
    let (ok, detail) = b.detail(r#"{ "kind": "export", "path": "final.mp4", "audio": true }"#);
    assert!(!ok && detail.contains("cannot be read back"), "{detail}");
}

#[test]
#[ignore = "needs ffmpeg"]
fn an_export_is_read_back_for_its_frame_length_sound_and_loudness() {
    let mut b = bench(&pair(5.0, 5.0));
    let out = b.scratch.path().join("out");
    std::fs::create_dir_all(&out).unwrap();
    let run = |args: &[&str]| {
        let status = kerf_core::ffmpeg_command()
            .args(["-y", "-hide_banner", "-loglevel", "error"])
            .args(args)
            .status()
            .unwrap();
        assert!(status.success());
    };
    let video = out.join("final.mp4");
    run(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=320x180:rate=25:duration=4",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:sample_rate=48000:duration=4",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-shortest",
    ]
    .iter()
    .copied()
    .chain([video.to_str().unwrap()])
    .collect::<Vec<_>>());
    let silent = out.join("silent.mp4");
    run(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=320x180:rate=25:duration=4",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
    ]
    .iter()
    .copied()
    .chain([silent.to_str().unwrap()])
    .collect::<Vec<_>>());

    assert!(b.ok(r#"{ "kind": "export", "path": "final.mp4", "width": 320, "height": 180, "audio": true, "min_secs": 3.5, "max_secs": 4.5 }"#));
    assert!(!b.ok(r#"{ "kind": "export", "path": "final.mp4", "width": 1920, "height": 1080 }"#));
    assert!(!b.ok(r#"{ "kind": "export", "path": "final.mp4", "min_secs": 10 }"#));
    assert!(!b.ok(r#"{ "kind": "export", "path": "silent.mp4", "audio": true }"#));
    assert!(b.ok(r#"{ "kind": "export", "path": "silent.mp4", "audio": false }"#));
    let (_, detail) = b.detail(
        r#"{ "kind": "export", "path": "final.mp4", "loudness": { "lufs": -20, "tolerance": 30 }, "max_true_peak_dbtp": 0 }"#,
    );
    assert!(detail.contains("LUFS") && detail.contains("dBTP"), "{detail}");
    assert!(b.ok(
        r#"{ "kind": "export", "path": "final.mp4", "loudness": { "lufs": -20, "tolerance": 30 }, "max_true_peak_dbtp": 0 }"#
    ));
    assert!(!b.ok(r#"{ "kind": "export", "path": "final.mp4", "loudness": { "lufs": -5, "tolerance": 0.5 } }"#));
    assert!(!b.ok(r#"{ "kind": "export", "path": "silent.mp4", "loudness": { "lufs": -16, "tolerance": 3 } }"#));
}

#[test]
fn the_facts_describe_the_cut_for_the_report() {
    let mut b = bench(&pair(5.0, 5.0));
    b.project.set_actor(EditSource::Agent);
    let scored = b.score(r#"[{ "kind": "gaps", "max": 0 }]"#);
    assert_eq!(scored.facts["video_clips"], 2);
    assert_eq!(scored.facts["audio_clips"], 0);
    assert_eq!(scored.facts["proposal_open"], false);
    assert_eq!(scored.facts["captions"], 0);
    assert!((scored.facts["duration"].as_f64().unwrap() - 10.0).abs() < 1e-6);
}
