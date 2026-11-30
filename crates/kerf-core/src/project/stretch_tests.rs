//! A clip's stretch (its width and height scaled apart) at the project level: one revision, refused
//! whole on a number that is not a stretch, staged for an agent, keyed per axis through the channel
//! ops, and kept on the footage it was keyed on through a split.

use super::linked_tests::{asset, stream};
use super::*;
use crate::model::{Easing, EditSource, Property, MAX_STRETCH};

fn shot() -> (Project, Clip) {
    let project = Project::open_in_memory().unwrap();
    let a = asset("/v.mp4", 60.0, vec![stream(StreamKind::Video)]);
    project.insert_asset(&a).unwrap();
    let clip = project.add_clip_to_timeline(a.id, None, 0.0, 10.0, Some(0.0)).unwrap();
    (project, clip)
}

fn stretch(x: Option<f64>, y: Option<f64>) -> TransformPatch {
    TransformPatch {
        scale_x: x,
        scale_y: y,
        ..TransformPatch::default()
    }
}

fn pk(time: f64, value: f64) -> PropertyKey {
    PropertyKey::new(time, value)
}

#[test]
fn a_stretch_is_one_revision_and_a_number_that_is_not_one_is_refused_before_anything_is_written() {
    let (project, clip) = shot();
    let before = project.history().unwrap().len();
    let set = project.set_transform_patch(clip.id, stretch(Some(1.5), None)).unwrap();
    assert_eq!((set.transform.scale_x, set.transform.scale_y), (1.5, 1.0));
    assert_eq!(project.history().unwrap().len(), before + 1);
    assert_eq!(project.history().unwrap().last().unwrap().label, "Set transform");
    // `None` leaves an axis alone; the ends of the range are taken.
    let set = project
        .set_transform_patch(clip.id, stretch(None, Some(MAX_STRETCH)))
        .unwrap();
    assert_eq!((set.transform.scale_x, set.transform.scale_y), (1.5, MAX_STRETCH));
    project.set_transform_patch(clip.id, stretch(Some(1e-6), None)).unwrap();
    let revisions = project.history().unwrap().len();
    for bad in [
        0.0,
        -1.0,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        MAX_STRETCH + 1e-9,
        1e300,
    ] {
        for patch in [stretch(Some(bad), None), stretch(None, Some(bad))] {
            let err = project.set_transform_patch(clip.id, patch).unwrap_err().to_string();
            assert!(
                err.contains("scale_x and scale_y must be finite values > 0 and <= 10"),
                "{bad}: {err}"
            );
            assert!(project.set_transform_at(clip.id, 1.0, patch).is_err(), "{bad}");
        }
    }
    assert_eq!(project.history().unwrap().len(), revisions, "nothing was written");
    // The positional setter leaves the stretch where it is.
    let set = project
        .set_transform(clip.id, Some(2.0), None, None, None, None, None, None, None, None)
        .unwrap();
    assert_eq!((set.transform.scale, set.transform.scale_x), (2.0, 1e-6));
}

#[test]
fn an_agents_stretch_is_staged_reads_in_the_diff_and_lands_whole() {
    let (mut project, clip) = shot();
    project.set_actor(EditSource::Agent);
    project.set_agent_review(true);
    let revisions = project.history().unwrap().len();
    project.set_transform_patch(clip.id, stretch(Some(1.5), Some(0.75))).unwrap();
    // The user's cut has not moved; the agent's own reads see the proposal.
    let live = &project.timeline().unwrap().tracks[0].clips[0];
    assert!(!live.transform.is_stretched());
    let working = project.working_timeline().unwrap();
    assert_eq!(working.tracks[0].clips[0].transform.stretch(), (1.5, 0.75));
    let staged = project.staged().unwrap().expect("a proposal");
    let text = staged
        .diff
        .entries
        .iter()
        .map(|e| format!("{} {}", e.summary, e.detail.as_deref().unwrap_or("")))
        .collect::<String>();
    assert!(
        text.contains("scale x 1.00 → 1.50") && text.contains("scale y 1.00 → 0.75"),
        "{text}"
    );
    // A per-axis key on top of the staged stretch reads the proposal too.
    project
        .set_property_keyframes(clip.id, Property::ScaleY, vec![pk(0.0, 0.75), pk(4.0, 1.25)])
        .unwrap();
    // The user takes the proposal.
    project.set_actor(EditSource::User);
    let applied = project.apply_staged(false).unwrap();
    let landed = &applied.tracks[0].clips[0];
    assert_eq!(landed.transform.scale_x, 1.5);
    assert!((landed.transform_at(2.0).scale_y - 1.0).abs() < 1e-12);
    assert!(landed.stretch_moves());
    let history = project.history().unwrap();
    assert_eq!(history.len(), revisions + 1);
    assert_eq!(history.last().unwrap().source, EditSource::Agent);
}

#[test]
fn each_axis_is_keyed_eased_copied_and_cleared_through_the_channel_ops() {
    let (project, clip) = shot();
    let other = project
        .add_clip_to_timeline(clip.asset_id, None, 20.0, 30.0, Some(12.0))
        .unwrap();
    // Refused before anything is written: a factor that is not one, past the range, or none.
    for bad in [0.0, -0.5, f64::NAN, MAX_STRETCH * 2.0] {
        assert!(project
            .set_property_keyframes(clip.id, Property::ScaleX, vec![pk(0.0, 1.0), pk(1.0, bad)])
            .is_err());
    }
    let keyed = project
        .set_property_keyframes(clip.id, Property::ScaleX, vec![pk(0.0, 1.0), pk(4.0, 3.0)])
        .unwrap();
    assert!(keyed.stretch_moves() && keyed.channel(Property::ScaleX).is_some());
    assert!(keyed.keyframes.is_empty(), "nothing in the bundle");
    // A pose keys the keyed axis and sets the other's static value.
    let posed = project.set_transform_at(clip.id, 2.0, stretch(Some(0.5), Some(0.8))).unwrap();
    assert_eq!(posed.property_at(Property::ScaleX, 2.0), 0.5);
    assert_eq!((posed.transform.scale_x, posed.transform.scale_y), (1.0, 0.8));
    // The easing of the transform key at a moment shapes the stretch's key there too.
    let eased = project.set_keyframe_easing(clip.id, 2.0, Easing::Hold).unwrap();
    assert_eq!(eased.property_keys(Property::ScaleX)[1].easing, Easing::Hold);
    assert_eq!(eased.property_at(Property::ScaleX, 3.0), 0.5);
    // Copied to another clip, every keyed number when none is named.
    let copied = project.copy_keyframes(clip.id, other.id, &[], 0.0).unwrap();
    assert_eq!(copied.property_keys(Property::ScaleX), eased.property_keys(Property::ScaleX));
    // Clearing the transform's keys takes the stretch's.
    let cleared = project.clear_keyframes(clip.id).unwrap();
    assert!(!cleared.is_keyed(Property::ScaleX) && cleared.channels.is_empty());
    assert_eq!(cleared.transform_at(2.0).stretch(), (1.0, 0.8));
}

#[test]
fn a_split_keeps_the_stretch_on_the_footage_it_was_keyed_on() {
    let (project, clip) = shot();
    let keyed = project
        .set_property_keyframes(clip.id, Property::ScaleY, vec![pk(0.0, 0.5), pk(8.0, 2.5)])
        .unwrap();
    let (left, right) = project.split_at(clip.id, 4.0).unwrap();
    for i in 0..=40 {
        let t = f64::from(i) * 0.1;
        let want = keyed.property_at(Property::ScaleY, 4.0 + t);
        assert!((right.property_at(Property::ScaleY, t) - want).abs() < 1e-9, "{t}");
        let want = keyed.property_at(Property::ScaleY, t);
        assert!((left.property_at(Property::ScaleY, t) - want).abs() < 1e-9, "{t}");
    }
    assert_eq!(
        right.property_keys(Property::ScaleY)[0].value,
        1.5,
        "the pose it opens on is pinned"
    );
}
