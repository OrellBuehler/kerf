//! The footage index at the `Project` level: storing notes, the shot list beside scene detection, what a new
//! analysis, a relink, a removal or a save does to them, and that none of it is an edit. (The rules of a note
//! and of the search are tested in `footage.rs` and `footage/search.rs`.)

use super::linked_tests::{asset, stream};
use super::*;
use crate::footage::{search_footage, FootageQuery, ShotNoteInput, MAX_NOTES_PER_ASSET};

fn input(start: f64, end: f64, description: &str, tags: &[&str]) -> ShotNoteInput {
    ShotNoteInput {
        start,
        end,
        description: description.into(),
        tags: tags.iter().map(|t| t.to_string()).collect(),
    }
}

/// A project with one 60 s picture-and-sound asset.
fn project() -> (Project, Asset) {
    let project = Project::open_in_memory().unwrap();
    let a = asset("/av.mp4", 60.0, vec![stream(StreamKind::Video), stream(StreamKind::Audio)]);
    project.insert_asset(&a).unwrap();
    (project, a)
}

fn scenes(project: &Project, asset: Uuid, changes: &[f64]) {
    project
        .merge_analysis(&AssetAnalysis {
            asset_id: asset,
            scene_changes: changes.to_vec(),
            ran: vec![AnalysisKind::Scenes],
            ..AssetAnalysis::default()
        })
        .unwrap();
}

fn spans(project: &Project, asset: Uuid) -> Vec<(f64, f64, String)> {
    project
        .shot_notes(asset)
        .unwrap()
        .into_iter()
        .map(|n| (n.start, n.end, n.description))
        .collect()
}

fn scratch() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kerf-footage-{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn notes_are_stored_by_range_and_read_back_in_time_order() {
    let (p, a) = project();
    assert!(p.shot_notes(a.id).unwrap().is_empty());
    let done = p
        .set_shot_notes(
            a.id,
            &[
                input(20.0, 30.0, "  Rider\n carves left ", &["Surf", "wide"]),
                input(0.0, 20.0, "Beach at dawn", &[]),
            ],
        )
        .unwrap();
    assert_eq!((done.written, done.trimmed, done.removed, done.total), (2, 0, 0, 2));
    let notes = p.shot_notes(a.id).unwrap();
    assert_eq!(
        notes
            .iter()
            .map(|n| (n.start, n.end, n.description.as_str()))
            .collect::<Vec<_>>(),
        [(0.0, 20.0, "Beach at dawn"), (20.0, 30.0, "Rider carves left")]
    );
    assert_eq!(notes[1].tags, ["surf", "wide"]);
    assert!(notes.iter().all(|n| n.asset_id == a.id));
}

#[test]
fn a_write_is_no_edit_and_an_agents_goes_in_no_proposal() {
    let (mut p, a) = project();
    p.set_actor(EditSource::Agent);
    p.set_agent_review(true);
    let before = (p.history().unwrap().len(), p.timeline_json().unwrap());
    p.set_shot_notes(a.id, &[input(0.0, 10.0, "x", &[])]).unwrap();
    assert!(p.staged().unwrap().is_none(), "nothing staged");
    assert_eq!(
        (p.history().unwrap().len(), p.timeline_json().unwrap()),
        before,
        "no revision, no change to the cut"
    );
    p.set_actor(EditSource::User);
    assert_eq!(spans(&p, a.id).len(), 1, "it is on the live project, for the user to see");
    p.clear_shot_notes(a.id, None).unwrap();
    assert_eq!(p.history().unwrap().len(), before.0);
}

#[test]
fn a_write_moves_no_plan() {
    let (p, a) = project();
    let before = crate::plan_epoch::bumps_here();
    p.set_shot_notes(a.id, &[input(0.0, 10.0, "x", &[])]).unwrap();
    p.set_shot_notes(a.id, &[input(5.0, 12.0, "y", &[])]).unwrap();
    p.clear_shot_notes(a.id, None).unwrap();
    assert_eq!(
        crate::plan_epoch::bumps_here(),
        before,
        "a preview is not rebuilt for a description"
    );
}

#[test]
fn a_new_note_cuts_back_the_ones_it_overlaps() {
    let (p, a) = project();
    p.set_shot_notes(a.id, &[input(0.0, 30.0, "long", &["wide"]), input(40.0, 50.0, "tail", &[])])
        .unwrap();
    let done = p.set_shot_notes(a.id, &[input(10.0, 20.0, "inner", &[])]).unwrap();
    assert_eq!((done.written, done.trimmed, done.removed, done.total), (1, 1, 0, 4));
    assert_eq!(
        spans(&p, a.id),
        [
            (0.0, 10.0, "long".into()),
            (10.0, 20.0, "inner".into()),
            (20.0, 30.0, "long".into()),
            (40.0, 50.0, "tail".into())
        ]
    );
    assert_eq!(p.shot_notes(a.id).unwrap()[2].tags, ["wide"], "the piece keeps the tags");
    let done = p.set_shot_notes(a.id, &[input(35.0, 55.0, "over the tail", &[])]).unwrap();
    assert_eq!((done.trimmed, done.removed), (0, 1));
}

#[test]
fn a_refused_write_changes_nothing() {
    let (p, a) = project();
    p.set_shot_notes(a.id, &[input(0.0, 10.0, "kept", &[])]).unwrap();
    let before = spans(&p, a.id);
    for bad in [
        vec![input(0.0, 5.0, "fine", &[]), input(f64::NAN, 9.0, "bad", &[])],
        vec![input(0.0, 5.0, "fine", &[]), input(70.0, 80.0, "outside", &[])],
        vec![input(0.0, 5.0, "fine", &[]), input(3.0, 8.0, "overlaps the other", &[])],
        vec![input(0.0, 5.0, "fine", &[]), input(6.0, 9.0, "   ", &[])],
        vec![],
    ] {
        assert!(p.set_shot_notes(a.id, &bad).is_err());
        assert_eq!(spans(&p, a.id), before);
    }
    assert!(matches!(
        p.set_shot_notes(Uuid::new_v4(), &[input(0.0, 5.0, "x", &[])]),
        Err(Error::AssetNotFound(_))
    ));
}

#[test]
fn an_asset_holds_a_bounded_number_of_notes() {
    let (p, _) = project();
    let long = asset("/long.mp4", 10_000.0, vec![stream(StreamKind::Video)]);
    p.insert_asset(&long).unwrap();
    for chunk in 0..MAX_NOTES_PER_ASSET / 200 {
        let notes: Vec<ShotNoteInput> = (0..200)
            .map(|i| {
                let at = (chunk * 200 + i) as f64 * 2.0;
                input(at, at + 1.0, "x", &[])
            })
            .collect();
        p.set_shot_notes(long.id, &notes).unwrap();
    }
    assert_eq!(p.shot_notes(long.id).unwrap().len(), MAX_NOTES_PER_ASSET);
    let err = p
        .set_shot_notes(long.id, &[input(9000.0, 9001.0, "one more", &[])])
        .unwrap_err();
    assert!(err.to_string().contains("at most 2000"), "{err}");
    assert_eq!(p.shot_notes(long.id).unwrap().len(), MAX_NOTES_PER_ASSET);
}

#[test]
fn only_footage_with_a_picture_has_shots() {
    let p = Project::open_in_memory().unwrap();
    let song = asset("/song.wav", 60.0, vec![stream(StreamKind::Audio)]);
    let mut still = asset("/still.jpg", 5.0, vec![stream(StreamKind::Video)]);
    still.streams[0].image = true;
    p.insert_asset(&song).unwrap();
    p.insert_asset(&still).unwrap();
    let err = p.set_shot_notes(song.id, &[input(0.0, 10.0, "x", &[])]).unwrap_err();
    assert!(err.to_string().contains("no picture"), "{err}");
    let err = p.shot_list(song.id).unwrap_err();
    assert!(err.to_string().contains("no picture"), "{err}");
    p.set_shot_notes(still.id, &[input(0.0, 5.0, "A lighthouse", &[])]).unwrap();
    assert!(p.shot_list(still.id).unwrap().undescribed == 0);
}

#[test]
fn a_still_is_as_long_as_it_is_placed_for_whatever_the_probe_reported() {
    let p = Project::open_in_memory().unwrap();
    for (i, probed) in [0.0, 0.04, 5.0].into_iter().enumerate() {
        let mut still = asset(&format!("/still{i}.jpg"), probed, vec![stream(StreamKind::Video)]);
        still.streams[0].image = true;
        p.insert_asset(&still).unwrap();
        let list = p.shot_list(still.id).unwrap();
        assert_eq!(
            (list.duration, list.shots.len(), list.undescribed),
            (5.0, 1, 1),
            "probed {probed}"
        );
        assert_eq!(list.shots[0].frame_time, 2.5);
        let written = p
            .set_shot_notes(still.id, &[input(0.0, 5.0, "A lighthouse", &["coast"])])
            .unwrap();
        assert_eq!((written.total, written.undescribed), (1, 0), "probed {probed}");
        let err = p.set_shot_notes(still.id, &[input(0.0, 5.5, "past it", &[])]).unwrap_err();
        assert!(err.to_string().contains("past the end"), "{err}");
    }
}

#[test]
fn the_shot_list_lays_the_scenes_beside_the_notes_and_survives_a_new_analysis() {
    let (p, a) = project();
    let list = p.shot_list(a.id).unwrap();
    assert!(!list.scenes_analyzed);
    assert_eq!(
        (list.described, list.undescribed, list.shots.len()),
        (0, 1, 1),
        "the whole asset, as one stretch"
    );

    scenes(&p, a.id, &[10.0, 25.0, 40.0]);
    let list = p.shot_list(a.id).unwrap();
    assert!(list.scenes_analyzed);
    assert_eq!((list.described, list.undescribed), (0, 4));
    p.set_shot_notes(
        a.id,
        &[input(10.0, 25.0, "second", &[]), input(40.0, 60.0, "last", &["sunset"])],
    )
    .unwrap();
    let list = p.shot_list(a.id).unwrap();
    assert_eq!((list.described, list.undescribed), (2, 2));
    let undescribed: Vec<(f64, f64)> = list.shots.iter().filter(|s| !s.described).map(|s| (s.start, s.end)).collect();
    assert_eq!(undescribed, [(0.0, 10.0), (25.0, 40.0)]);

    // Detecting scenes again, differently, orphans nothing: the notes are keyed by range.
    scenes(&p, a.id, &[12.0, 45.0]);
    assert_eq!(spans(&p, a.id).len(), 2);
    let list = p.shot_list(a.id).unwrap();
    assert_eq!(list.described, 2);
    assert_eq!(
        list.shots
            .iter()
            .filter(|s| !s.described)
            .map(|s| (s.start, s.end))
            .collect::<Vec<_>>(),
        [(0.0, 10.0), (25.0, 40.0)],
        "the notes keep their ranges and the new scenes leave the same gaps"
    );
    let written = p.set_shot_notes(a.id, &[input(0.0, 10.0, "first", &[])]).unwrap();
    assert_eq!(written.undescribed, 1);
}

#[test]
fn clearing_takes_all_of_an_assets_notes_or_the_ones_over_a_range() {
    let (p, a) = project();
    p.set_shot_notes(
        a.id,
        &[
            input(0.0, 10.0, "a", &[]),
            input(10.0, 20.0, "b", &[]),
            input(20.0, 30.0, "c", &[]),
        ],
    )
    .unwrap();
    assert_eq!(
        p.clear_shot_notes(a.id, Some((10.0, 20.0))).unwrap(),
        1,
        "touching notes stay"
    );
    assert_eq!(p.clear_shot_notes(a.id, Some((5.0, 25.0))).unwrap(), 2);
    assert!(spans(&p, a.id).is_empty());
    p.set_shot_notes(a.id, &[input(0.0, 10.0, "a", &[])]).unwrap();
    assert_eq!(p.clear_shot_notes(a.id, None).unwrap(), 1);
    assert_eq!(p.clear_shot_notes(a.id, None).unwrap(), 0, "nothing left to clear");
    for range in [(5.0, 5.0), (9.0, 1.0), (f64::NAN, 3.0), (0.0, f64::INFINITY)] {
        assert!(p.clear_shot_notes(a.id, Some(range)).is_err(), "{range:?}");
    }
    assert!(matches!(
        p.clear_shot_notes(Uuid::new_v4(), None),
        Err(Error::AssetNotFound(_))
    ));
}

#[test]
fn a_relink_would_lose_the_analysis_or_the_notes_of_an_asset() {
    let (p, a) = project();
    assert!(!p.has_derived_data(a.id).unwrap());
    p.set_shot_notes(a.id, &[input(0.0, 5.0, "x", &[])]).unwrap();
    assert!(p.has_derived_data(a.id).unwrap() && !p.has_analysis(a.id).unwrap());
    p.clear_shot_notes(a.id, None).unwrap();
    assert!(!p.has_derived_data(a.id).unwrap());
    scenes(&p, a.id, &[10.0]);
    assert!(p.has_derived_data(a.id).unwrap());
}

#[test]
fn removing_an_asset_takes_its_notes_and_nobody_elses() {
    let (p, a) = project();
    let other = asset("/other.mp4", 30.0, vec![stream(StreamKind::Video)]);
    p.insert_asset(&other).unwrap();
    p.set_shot_notes(a.id, &[input(0.0, 10.0, "mine", &[])]).unwrap();
    p.set_shot_notes(other.id, &[input(0.0, 10.0, "theirs", &[])]).unwrap();
    p.remove_asset(a.id, false).unwrap();
    assert_eq!(spans(&p, other.id).len(), 1);
    let left: i64 = p.conn.query_row("SELECT COUNT(*) FROM shot_notes", [], |r| r.get(0)).unwrap();
    assert_eq!(left, 1);
}

#[test]
fn a_relink_to_the_same_media_keeps_the_notes_and_to_another_take_drops_them() {
    let (p, a) = project();
    p.set_shot_notes(a.id, &[input(0.0, 10.0, "kept", &[])]).unwrap();
    p.apply_relink(a.id, &asset("/moved/av.mp4", 60.0, a.streams.clone()))
        .unwrap();
    assert_eq!(spans(&p, a.id).len(), 1);
    p.apply_relink(a.id, &asset("/other-take.mp4", 60.3, a.streams.clone()))
        .unwrap();
    assert!(
        spans(&p, a.id).is_empty(),
        "what the old footage showed is not what this shows"
    );
}

#[test]
fn notes_survive_a_save_and_a_reopen_and_marking_footage_360_does_not_lose_them() {
    let dir = scratch();
    let path = dir.join("cut.kerf");
    let (p, a) = project();
    p.set_shot_notes(a.id, &[input(0.0, 10.0, "kept", &["tag"])]).unwrap();
    p.set_asset_projection(a.id, Some(Projection::Equirect)).unwrap();
    assert_eq!(
        spans(&p, a.id).len(),
        1,
        "an asset rewritten in place keeps what hangs off it"
    );
    p.save_as(&path).unwrap();
    drop(p);
    let reopened = Project::open(&path).unwrap();
    assert_eq!(spans(&reopened, a.id), [(0.0, 10.0, "kept".to_string())]);
    assert_eq!(reopened.shot_notes(a.id).unwrap()[0].tags, ["tag"]);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_row_the_file_holds_that_cannot_be_read_is_skipped_not_an_error() {
    let (p, a) = project();
    p.set_shot_notes(a.id, &[input(0.0, 10.0, "good", &["x"])]).unwrap();
    let id = a.id.to_string();
    let put = |start: f64, end: f64, tags: &str, written: &str| {
        p.conn
            .execute(
                "INSERT INTO shot_notes (asset_id, start_secs, end_secs, description, tags, written_at)
                 VALUES (?1, ?2, ?3, 'odd', ?4, ?5)",
                params![id, start, end, tags, written],
            )
            .unwrap();
    };
    put(20.0, 20.0, "[]", "2026-01-01T00:00:00Z");
    put(30.0, 25.0, "[]", "2026-01-01T00:00:00Z");
    put(-5.0, 4.0, "[]", "2026-01-01T00:00:00Z");
    put(40.0, 50.0, "not json", "not a time");
    let notes = p.shot_notes(a.id).unwrap();
    assert_eq!(
        notes.iter().map(|n| n.description.as_str()).collect::<Vec<_>>(),
        ["good", "odd"]
    );
    assert!(notes[1].tags.is_empty(), "tags that are not a list read as none");
    assert!(p.shot_list(a.id).is_ok());
}

#[test]
fn the_search_reads_every_asset_and_finds_a_note_by_what_it_says() {
    let (p, a) = project();
    let b = asset("/b.mp4", 30.0, vec![stream(StreamKind::Video)]);
    let c = asset("/c.mp4", 30.0, vec![stream(StreamKind::Video)]);
    p.insert_asset(&b).unwrap();
    p.insert_asset(&c).unwrap();
    p.set_shot_notes(a.id, &[input(0.0, 10.0, "A kite surfer jumps", &["kite"])])
        .unwrap();
    p.set_shot_notes(b.id, &[input(5.0, 9.0, "Empty beach", &[])]).unwrap();
    let inputs = p.footage_search_inputs(None).unwrap();
    assert_eq!(inputs.assets.len(), 3);
    let found = search_footage(
        inputs,
        &FootageQuery {
            query: "kite jump".into(),
            ..FootageQuery::default()
        },
    )
    .unwrap();
    assert_eq!((found.total, found.indexed_assets), (1, 2));
    assert_eq!(found.hits[0].asset_id, a.id);
    assert_eq!(found.assets_without_notes.asset_ids, [c.id]);
    let named = p.footage_search_inputs(Some(&[b.id])).unwrap();
    assert_eq!((named.assets.len(), named.notes.len()), (1, 1));
    assert!(matches!(
        p.footage_search_inputs(Some(&[Uuid::new_v4()])),
        Err(Error::AssetNotFound(_))
    ));
}
