mod common;

use std::collections::BTreeMap;

use common::{shipped, Scratch};
use kerf_evals::fixture::Fixture;
use kerf_evals::task::{Assertion, Suite, Task};

const MINI: &str = r#"{
  "id": "mini",
  "assets": [
    {
      "name": "talk.mp4",
      "duration": 40,
      "video": { "width": 640, "height": 360, "fps": 25 },
      "audio": { "kind": "speech" },
      "speech": [ { "start": 1.0, "end": 5.0, "text": "alpha bravo charlie delta" } ]
    },
    { "name": "bed.m4a", "duration": 60, "audio": { "kind": "music", "bpm": 100 } }
  ]
}"#;

fn fixtures() -> BTreeMap<String, Fixture> {
    let fixture: Fixture = serde_json::from_str(MINI).unwrap();
    BTreeMap::from([(fixture.id.clone(), fixture)])
}

fn task_with(assertion: &str) -> String {
    format!(
        r#"{{ "id": "t", "title": "T", "fixture": "mini", "prompt": "Do the thing in the library.", "assertions": [{assertion}] }}"#
    )
}

fn parse(json: &str) -> Result<Task, String> {
    serde_json::from_str::<Task>(json).map_err(|e| e.to_string())
}

fn invalid(json: &str) -> String {
    let task = parse(json).unwrap_or_else(|e| panic!("does not parse: {e}\n{json}"));
    format!("{:#}", task.validate(&fixtures()).expect_err("should be invalid"))
}

fn valid(assertion: &str) {
    let task = parse(&task_with(assertion)).unwrap_or_else(|e| panic!("does not parse: {e}\n{assertion}"));
    task.validate(&fixtures())
        .unwrap_or_else(|e| panic!("should be valid: {e:#}\n{assertion}"));
}

#[test]
fn the_shipped_evals_load_and_every_task_is_valid() {
    let suite = shipped();
    assert!(
        suite.tasks.len() >= 5 && suite.tasks.len() <= 8,
        "{} tasks",
        suite.tasks.len()
    );
    let mut ids: Vec<&str> = suite.tasks.iter().map(|t| t.id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), suite.tasks.len(), "ids are unique");
    for fixture in suite.fixtures.values() {
        let used = suite.tasks.iter().any(|t| t.fixture.ids().contains(&fixture.id.as_str()));
        assert!(used, "fixture {} is used by no task", fixture.id);
    }
}

#[test]
fn the_shipped_tasks_cover_the_main_workflows() {
    let suite = shipped();
    fn collect<'a>(assertion: &'a Assertion, into: &mut std::collections::BTreeSet<&'a str>) {
        into.insert(assertion.kind());
        if let Assertion::AnyOf { of } = assertion {
            of.iter().for_each(|inner| collect(inner, into));
        }
    }
    let mut kinds = std::collections::BTreeSet::new();
    suite
        .tasks
        .iter()
        .flat_map(|t| &t.assertions)
        .for_each(|a| collect(a, &mut kinds));
    for wanted in [
        "duration",
        "transcript",
        "silence",
        "captions",
        "delivery",
        "platform",
        "review",
        "export",
        "staged",
        "ducked",
    ] {
        assert!(kinds.contains(wanted), "no shipped task is scored on `{wanted}`");
    }
}

#[test]
fn a_task_gets_its_defaults() {
    let task = parse(&task_with(r#"{ "kind": "gaps", "max": 0 }"#)).unwrap();
    assert!(!task.review);
    assert_eq!(task.timeout_secs, 1200);
    assert!(task.timeline.is_empty());
    assert_eq!(task.fixture.ids(), vec!["mini"]);
}

#[test]
fn a_task_can_name_several_fixtures_and_place_clips() {
    let json = r#"{
        "id": "t", "title": "T", "fixture": ["mini"], "prompt": "Do the thing in the library.",
        "timeline": [ { "asset": "talk.mp4", "start": 0, "end": 10, "at": 5 }, { "asset": "talk.mp4", "start": 10, "end": 12 } ],
        "review": true, "timeout_secs": 60,
        "assertions": [ { "kind": "gaps", "max": 0 } ]
    }"#;
    let task = parse(json).unwrap();
    task.validate(&fixtures()).unwrap();
    assert!(task.review);
    assert_eq!(task.timeline.len(), 2);
    assert_eq!(task.timeline[1].at, None);
}

#[test]
fn a_misspelt_field_is_an_error_not_a_default() {
    let task = r#"{ "id": "t", "title": "T", "fixture": "mini", "prompt": "p", "timeout": 5, "assertions": [] }"#;
    assert!(parse(task).unwrap_err().contains("unknown field `timeout`"));
    let assertion = task_with(r#"{ "kind": "duration", "min": 1, "mx": 2 }"#);
    assert!(parse(&assertion).unwrap_err().contains("unknown field `mx`"));
    let kind = task_with(r#"{ "kind": "duraton", "min": 1 }"#);
    assert!(parse(&kind).unwrap_err().contains("unknown variant `duraton`"));
    let fixture = r#"{ "id": "f", "assets": [], "extra": 1 }"#;
    assert!(serde_json::from_str::<Fixture>(fixture).is_err());
}

#[test]
fn every_assertion_kind_has_a_valid_form() {
    for assertion in [
        r#"{ "kind": "duration", "min": 10, "max": 20 }"#,
        r#"{ "kind": "duration", "live": true, "max": 20 }"#,
        r#"{ "kind": "clips", "track": "video", "min": 1 }"#,
        r#"{ "kind": "clips", "track": "audio", "max": 3 }"#,
        r#"{ "kind": "gaps", "max": 0 }"#,
        r#"{ "kind": "gaps", "track": "audio", "max": 2 }"#,
        r#"{ "kind": "delivery", "width": 1080, "height": 1920, "fps": 30 }"#,
        r#"{ "kind": "captions", "min": 3 }"#,
        r#"{ "kind": "review" }"#,
        r#"{ "kind": "review", "checks": ["flash_frame", "black_gap"], "max_warnings": 2 }"#,
        r#"{ "kind": "platform", "target": "reels" }"#,
        r#"{ "kind": "platform", "target": "youtube", "max_warnings": 0 }"#,
        r#"{ "kind": "master", "limiter": true }"#,
        r#"{ "kind": "master", "true_peak": false }"#,
        r#"{ "kind": "ducked", "asset": "bed.m4a" }"#,
        r#"{ "kind": "asset_use", "asset": "bed.m4a", "ends_within": 1 }"#,
        r#"{ "kind": "asset_use", "asset": "bed.m4a", "min_secs": 5, "max_secs": 9, "max_gain": 0.5 }"#,
        r#"{ "kind": "transcript", "keeps": ["alpha"] }"#,
        r#"{ "kind": "transcript", "drops": ["alpha"] }"#,
        r#"{ "kind": "silence", "max_secs": 1 }"#,
        r#"{ "kind": "staged", "open": true }"#,
        r#"{ "kind": "title", "text": "Maria", "starts_before": 5, "min_secs": 4 }"#,
        r#"{ "kind": "audio_effects", "min_clips": 1 }"#,
        r#"{ "kind": "export", "path": "final.mp4", "width": 1920, "height": 1080, "audio": true }"#,
        r#"{ "kind": "export", "path": "sub/final.m4a", "loudness": { "lufs": -16, "tolerance": 1 }, "max_true_peak_dbtp": -1 }"#,
        r#"{ "kind": "any_of", "of": [ { "kind": "gaps", "max": 0 }, { "kind": "ducked", "asset": "bed.m4a" } ] }"#,
    ] {
        valid(assertion);
    }
}

#[test]
fn a_bad_assertion_says_which_one_and_why() {
    for (assertion, why) in [
        (r#"{ "kind": "duration" }"#, "needs `min` or `max`"),
        (r#"{ "kind": "duration", "min": 30, "max": 10 }"#, "is over `max`"),
        (r#"{ "kind": "duration", "min": -1 }"#, "0 or more"),
        (r#"{ "kind": "clips" }"#, "needs `min` or `max`"),
        (r#"{ "kind": "clips", "min": 3, "max": 1 }"#, "is over `max`"),
        (r#"{ "kind": "delivery", "width": 0, "height": 1920 }"#, "must have a size"),
        (r#"{ "kind": "delivery", "width": 10, "height": 10, "fps": 0 }"#, "above 0"),
        (r#"{ "kind": "captions" }"#, "needs `min` or `max`"),
        (r#"{ "kind": "review", "checks": ["flash"] }"#, "unknown check `flash`"),
        (r#"{ "kind": "platform", "target": "myspace" }"#, "no platform `myspace`"),
        (r#"{ "kind": "master" }"#, "needs `limiter` or `true_peak`"),
        (r#"{ "kind": "ducked", "asset": "nope.m4a" }"#, "`nope.m4a`"),
        (r#"{ "kind": "asset_use", "asset": "bed.m4a" }"#, "needs one of"),
        (
            r#"{ "kind": "asset_use", "asset": "bed.m4a", "min_secs": 9, "max_secs": 3 }"#,
            "is over",
        ),
        (r#"{ "kind": "transcript" }"#, "needs `keeps` or `drops`"),
        (r#"{ "kind": "transcript", "keeps": ["  "] }"#, "blank"),
        (r#"{ "kind": "silence", "max_secs": -2 }"#, "0 or more"),
        (r#"{ "kind": "title", "text": " " }"#, "blank"),
        (r#"{ "kind": "audio_effects", "min_clips": 0 }"#, "at least 1"),
        (r#"{ "kind": "export", "path": "/tmp/final.mp4" }"#, "plain relative path"),
        (r#"{ "kind": "export", "path": "../final.mp4" }"#, "plain relative path"),
        (r#"{ "kind": "export", "path": "" }"#, "plain relative path"),
        (r#"{ "kind": "export", "path": "a.mp4", "width": 100 }"#, "together"),
        (
            r#"{ "kind": "export", "path": "a.mp4", "loudness": { "lufs": -16, "tolerance": -1 } }"#,
            "tolerance",
        ),
        (
            r#"{ "kind": "any_of", "of": [ { "kind": "gaps", "max": 0 } ] }"#,
            "at least two",
        ),
        (
            r#"{ "kind": "any_of", "of": [ { "kind": "gaps", "max": 0 }, { "kind": "ducked", "asset": "x.m4a" } ] }"#,
            "x.m4a",
        ),
    ] {
        let message = invalid(&task_with(assertion));
        assert!(message.contains(why), "{assertion}: {message}");
        assert!(message.contains("assertion 1"), "{assertion}: {message}");
    }
}

#[test]
fn a_bad_task_is_refused_as_a_whole() {
    let blank = |field: &str| {
        let json = task_with(r#"{ "kind": "gaps", "max": 0 }"#).replace(field, r#""   ""#);
        invalid(&json)
    };
    assert!(blank(r#""T""#).contains("`title` is blank"));
    assert!(blank(r#""Do the thing in the library.""#).contains("`prompt` is blank"));
    assert!(invalid(&task_with("")).contains("no assertions"));
    assert!(
        invalid(&task_with(r#"{ "kind": "gaps", "max": 0 }"#).replace(r#""mini""#, r#""missing""#)).contains("fixture `missing`")
    );
    assert!(
        invalid(&task_with(r#"{ "kind": "gaps", "max": 0 }"#).replace(r#""id": "t""#, r#""id": "Bad Id""#)).contains("lowercase")
    );
    let zero = task_with(r#"{ "kind": "gaps", "max": 0 }"#).replace(r#""prompt""#, r#""timeout_secs": 0, "prompt""#);
    assert!(invalid(&zero).contains("`timeout_secs`"));
}

#[test]
fn the_placed_clips_must_be_footage_the_task_has() {
    let with_timeline = |clips: &str| {
        task_with(r#"{ "kind": "gaps", "max": 0 }"#).replace(r#""prompt""#, &format!(r#""timeline": {clips}, "prompt""#))
    };
    assert!(invalid(&with_timeline(r#"[{ "asset": "other.mp4", "start": 0, "end": 5 }]"#)).contains("`other.mp4`"));
    assert!(invalid(&with_timeline(r#"[{ "asset": "talk.mp4", "start": 0, "end": 50 }]"#)).contains("not inside"));
    assert!(invalid(&with_timeline(r#"[{ "asset": "talk.mp4", "start": 5, "end": 5 }]"#)).contains("not inside"));
    assert!(invalid(&with_timeline(r#"[{ "asset": "talk.mp4", "start": 0, "end": 5, "at": -1 }]"#)).contains("bad `at`"));
}

#[test]
fn two_fixtures_may_not_make_the_same_file() {
    let mut fixtures = fixtures();
    let mut twin: Fixture = serde_json::from_str(MINI).unwrap();
    twin.id = "twin".to_string();
    fixtures.insert("twin".to_string(), twin);
    let task = parse(&task_with(r#"{ "kind": "gaps", "max": 0 }"#).replace(r#""mini""#, r#"["mini", "twin"]"#)).unwrap();
    let message = format!("{:#}", task.validate(&fixtures).unwrap_err());
    assert!(message.contains("both make `talk.mp4`"), "{message}");
}

fn fixture_error(json: &str) -> String {
    let fixture: Fixture = serde_json::from_str(json).unwrap_or_else(|e| panic!("does not parse: {e}\n{json}"));
    format!("{:#}", fixture.validate().expect_err("should be invalid"))
}

fn one_asset(asset: &str) -> String {
    format!(r#"{{ "id": "f", "assets": [{asset}] }}"#)
}

#[test]
fn an_asset_name_is_a_file_name_that_cannot_leave_the_media_directory() {
    let asset = |name: &str| {
        let video = serde_json::json!({ "width": 640, "height": 360, "fps": 25 });
        one_asset(&serde_json::json!({ "name": name, "duration": 5, "video": video }).to_string())
    };
    for name in [
        "../a.mp4",
        "/tmp/a.mp4",
        "sub/a.mp4",
        "..\\a.mp4",
        "C:\\a.mp4",
        "./a.mp4",
        "a/../b.mp4",
        "..",
    ] {
        let message = fixture_error(&asset(name));
        assert!(message.contains("plain name, not a path"), "{name}: {message}");
    }
    serde_json::from_str::<Fixture>(&asset("my talk-1.mp4"))
        .unwrap()
        .validate()
        .unwrap();
}

#[test]
fn a_bad_fixture_says_what_is_wrong_with_which_asset() {
    let video = r#""video": { "width": 640, "height": 360, "fps": 25 }"#;
    let speech = r#""audio": { "kind": "speech" }, "speech": [ { "start": 1, "end": 2, "text": "hello there" } ]"#;
    for (asset, why) in [
        (format!(r#"{{ "name": "a.mp4", "duration": 0, {video}, {speech} }}"#), "above 0"),
        (format!(r#"{{ "name": "a.avi", "duration": 5, {video} }}"#), "must end in .mp4"),
        (r#"{ "name": "a.mp4", "duration": 5 }"#.to_string(), "needs `video`, `audio` or both"),
        (r#"{ "name": "a.wav", "duration": 5, "video": { "width": 64, "height": 36, "fps": 25 } }"#.to_string(), "only .mp4 carries a picture"),
        (r#"{ "name": "a.mp4", "duration": 5, "video": { "width": 641, "height": 360, "fps": 25 } }"#.to_string(), "even width and height"),
        (r#"{ "name": "a.mp4", "duration": 5, "video": { "width": 640, "height": 360, "fps": 0.5 } }"#.to_string(), "`fps`"),
        (r#"{ "name": "a.m4a", "duration": 5, "audio": { "kind": "music", "bpm": 10 } }"#.to_string(), "`bpm`"),
        (r#"{ "name": "a.wav", "duration": 5, "audio": { "kind": "speech" } }"#.to_string(), "needs `speech` lines"),
        (format!(r#"{{ "name": "a.mp4", "duration": 5, {video}, "speech": [ {{ "start": 1, "end": 2, "text": "hi" }} ] }}"#), "needs audio"),
        (
            r#"{ "name": "a.m4a", "duration": 5, "audio": { "kind": "music", "bpm": 90 }, "speech": [ { "start": 1, "end": 2, "text": "hi" } ] }"#.to_string(),
            "needs speech audio",
        ),
        (
            r#"{ "name": "a.wav", "duration": 5, "audio": { "kind": "speech" }, "speech": [ { "start": 3, "end": 4, "text": "hi" }, { "start": 2, "end": 2.5, "text": "no" } ] }"#.to_string(),
            "out of order",
        ),
        (
            r#"{ "name": "a.wav", "duration": 5, "audio": { "kind": "speech" }, "speech": [ { "start": 3, "end": 3, "text": "hi" } ] }"#.to_string(),
            "out of order or empty",
        ),
        (
            r#"{ "name": "a.wav", "duration": 5, "audio": { "kind": "speech" }, "speech": [ { "start": 3, "end": 6, "text": "hi" } ] }"#.to_string(),
            "ends after the file",
        ),
        (
            r#"{ "name": "a.wav", "duration": 5, "audio": { "kind": "speech" }, "speech": [ { "start": 3, "end": 4, "text": "  " } ] }"#.to_string(),
            "no words",
        ),
        (format!(r#"{{ "name": "a.mp4", "duration": 5, {video}, "scenes": [3, 2] }}"#), "increasing"),
        (format!(r#"{{ "name": "a.mp4", "duration": 5, {video}, "scenes": [0, 2] }}"#), "increasing"),
        (r#"{ "name": "a.wav", "duration": 5, "audio": { "kind": "music", "bpm": 90 }, "scenes": [2] }"#.to_string(), "needs a picture"),
        (r#"{ "name": "a.m4a", "duration": 5, "audio": { "kind": "music", "bpm": 90 }, "analyze": ["transcript"] }"#.to_string(), "cannot transcribe"),
        (r#"{ "name": "a.m4a", "duration": 5, "audio": { "kind": "music", "bpm": 90 }, "analyze": ["scenes"] }"#.to_string(), "needs a picture"),
        (r#"{ "name": "a.m4a", "duration": 5, "audio": { "kind": "music", "bpm": 90 }, "analyze": ["tone"] }"#.to_string(), "not an analysis"),
        (format!(r#"{{ "name": "a.mp4", "duration": 5, {video}, "analyze": ["rhythm"] }}"#), "needs audio"),
    ] {
        let message = fixture_error(&one_asset(&asset));
        assert!(message.contains(why), "{asset}: {message}");
        assert!(message.contains("asset `a."), "{message}");
    }
    assert!(fixture_error(r#"{ "id": "f", "assets": [] }"#).contains("at least one asset"));
    let twice = format!(
        r#"{{ "id": "f", "assets": [ {a}, {a} ] }}"#,
        a = r#"{ "name": "a.m4a", "duration": 5, "audio": { "kind": "music", "bpm": 90 } }"#
    );
    assert!(fixture_error(&twice).contains("listed twice"));
}

fn suite_dir(fixtures: &[(&str, &str)], tasks: &[(&str, &str)]) -> Scratch {
    let scratch = Scratch::new("suite");
    for (dir, files) in [("fixtures", fixtures), ("tasks", tasks)] {
        std::fs::create_dir_all(scratch.path().join(dir)).unwrap();
        for (name, text) in files {
            std::fs::write(scratch.path().join(dir).join(name), text).unwrap();
        }
    }
    scratch
}

#[test]
fn a_suite_loads_fixtures_then_tasks_in_name_order() {
    let second = task_with(r#"{ "kind": "gaps", "max": 0 }"#).replace(r#""id": "t""#, r#""id": "b-task""#);
    let first = task_with(r#"{ "kind": "gaps", "max": 0 }"#).replace(r#""id": "t""#, r#""id": "a-task""#);
    let dir = suite_dir(
        &[("mini.json", MINI), ("notes.txt", "not json")],
        &[("b-task.json", &second), ("a-task.json", &first), ("README.md", "ignored")],
    );
    let suite = Suite::load(dir.path()).unwrap();
    let ids: Vec<&str> = suite.tasks.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, vec!["a-task", "b-task"]);
    assert_eq!(suite.fixtures_of(&suite.tasks[0]).len(), 1);
    assert_eq!(suite.select(&[]).unwrap().len(), 2);
    assert_eq!(suite.select(&["b-task".to_string()]).unwrap()[0].id, "b-task");
    let message = suite.select(&["c-task".to_string()]).unwrap_err().to_string();
    assert!(
        message.contains("no task `c-task`") && message.contains("a-task, b-task"),
        "{message}"
    );
}

#[test]
fn a_file_name_that_disagrees_with_its_id_is_refused() {
    let task = task_with(r#"{ "kind": "gaps", "max": 0 }"#);
    let dir = suite_dir(&[("mini.json", MINI)], &[("other.json", &task)]);
    let message = format!("{:#}", Suite::load(dir.path()).unwrap_err());
    assert!(message.contains("must match the file name `other`"), "{message}");
    let dir = suite_dir(&[("wrong.json", MINI)], &[]);
    let message = format!("{:#}", Suite::load(dir.path()).unwrap_err());
    assert!(message.contains("must match the file name `wrong`"), "{message}");
}

#[test]
fn a_task_that_does_not_validate_names_its_file() {
    let task = task_with(r#"{ "kind": "duration" }"#);
    let dir = suite_dir(&[("mini.json", MINI)], &[("t.json", &task)]);
    let message = format!("{:#}", Suite::load(dir.path()).unwrap_err());
    assert!(
        message.contains("t.json") && message.contains("needs `min` or `max`"),
        "{message}"
    );
    let dir = suite_dir(&[("mini.json", MINI)], &[("t.json", "{ not json")]);
    assert!(format!("{:#}", Suite::load(dir.path()).unwrap_err()).contains("t.json is not a task"));
    let missing = Scratch::new("empty");
    assert!(format!("{:#}", Suite::load(missing.path()).unwrap_err()).contains("cannot read"));
}

#[test]
fn the_prompt_says_where_to_put_files() {
    let task = parse(
        &task_with(r#"{ "kind": "gaps", "max": 0 }"#)
            .replace("Do the thing in the library.", "Export to {out}/final.mp4 and {out}/b.mp4."),
    )
    .unwrap();
    let text = task.prompt_for(std::path::Path::new("/work/out"));
    assert_eq!(text, "Export to /work/out/final.mp4 and /work/out/b.mp4.");
}
