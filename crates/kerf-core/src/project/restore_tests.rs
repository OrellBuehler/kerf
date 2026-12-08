//! `Project::restore_source_range`: the inverse of the transcript's cut, as one revision, staged, refused without a
//! trace — and, under fire, exact or said: whatever random linked timeline a cut is made in, a restore that goes
//! through gives back the timeline from before it, or says what it could not know (a partner trimmed at a clip's
//! edge, a clip the cut swallowed).

use super::linked_tests::{asset, stream, Rng};
use super::*;
use crate::model::EditSource;

const A1: usize = 1;

fn project_with(assets: &[&Asset]) -> Project {
    let project = Project::open_in_memory().unwrap();
    for a in assets {
        project.insert_asset(a).unwrap();
    }
    project
}

fn av(path: &str, duration: f64) -> Asset {
    asset(path, duration, vec![stream(StreamKind::Video), stream(StreamKind::Audio)])
}

fn timeline(p: &Project) -> Timeline {
    p.timeline().unwrap()
}

/// The track the cuts of these tests are named on: the picture's.
fn v1(p: &Project) -> Option<Uuid> {
    Some(timeline(p).tracks[0].id)
}

fn revisions(p: &Project) -> usize {
    p.history().unwrap().len()
}

/// The lanes as text: ids, footage, places, fades and the links as the order they first appear in.
fn shape(t: &Timeline) -> String {
    let mut groups: HashMap<Uuid, usize> = HashMap::new();
    let mut out = String::new();
    for track in &t.tracks {
        out += &format!("{}:", track.name);
        for c in &track.clips {
            let n = groups.len();
            let group = c.link_id.map(|l| *groups.entry(l).or_insert(n));
            out += &format!(
                " [{} {:.6}..{:.6} @{:.6} in{:.3} out{:.3} link {group:?}]",
                c.id.simple(),
                c.source_in + 0.0,
                c.source_out + 0.0,
                c.timeline_start + 0.0,
                c.fade_in,
                c.fade_out
            );
        }
        out += "\n";
    }
    out
}

/// Two shots of `x` on V1 with their sound detached onto A1 (linked), a b-roll of `y` with its own sound,
/// and an unlinked sound far along A1.
struct Cut {
    project: Project,
    x: Asset,
    c: [Uuid; 2],
    z: Uuid,
}

fn cut_project() -> Cut {
    let (x, y, w) = (av("/x.mp4", 60.0), av("/y.mp4", 60.0), av("/w.mp4", 60.0));
    let project = project_with(&[&x, &y, &w]);
    let c1 = project.add_clip_to_timeline(x.id, None, 0.0, 10.0, Some(0.0)).unwrap();
    let c2 = project.add_clip_to_timeline(y.id, None, 20.0, 26.0, Some(10.0)).unwrap();
    project.detach_audio(c1.id).unwrap();
    project.detach_audio(c2.id).unwrap();
    let a1 = timeline(&project).tracks[A1].id;
    let z = project.add_clip_to_timeline(w.id, Some(a1), 0.0, 5.0, Some(30.0)).unwrap();
    Cut {
        project,
        x,
        c: [c1.id, c2.id],
        z: z.id,
    }
}

#[test]
fn a_cut_and_its_restore_give_back_the_timeline_with_ripple_on_or_off() {
    for ripple in [false, true] {
        let cut = cut_project();
        let p = &cut.project;
        p.set_ripple_mode(ripple).unwrap();
        let original = timeline(p);
        p.cut_clip_range(cut.c[0], 3.0, 5.0).unwrap();
        let after_cut = timeline(p);
        let restored = p.restore_source_range(cut.x.id, 3.0, 5.0, v1(p)).unwrap();
        assert_eq!(shape(&timeline(p)), shape(&original), "ripple {ripple}");
        assert!(restored.closed);
        assert_eq!(restored.clips.len(), 2);
        assert!((restored.seconds - 2.0).abs() < 1e-9);
        // The unlinked sound stood still through both.
        assert!((after_cut.clip(cut.z).unwrap().timeline_start - 30.0).abs() < 1e-9);
        assert!((timeline(p).clip(cut.z).unwrap().timeline_start - 30.0).abs() < 1e-9);
    }
}

#[test]
fn a_restore_is_one_revision_that_undoes_as_one() {
    let cut = cut_project();
    let p = &cut.project;
    p.cut_clip_range(cut.c[0], 3.0, 5.0).unwrap();
    let after_cut = shape(&timeline(p));
    let before = revisions(p);
    p.restore_source_range(cut.x.id, 3.0, 5.0, v1(p)).unwrap();
    assert_eq!(revisions(p), before + 1);
    assert_eq!(p.history().unwrap().last().unwrap().label, "Restore range");
    p.undo().unwrap();
    assert_eq!(shape(&timeline(p)), after_cut);
}

#[test]
fn a_refused_restore_records_nothing_and_changes_nothing() {
    let cut = cut_project();
    let p = &cut.project;
    p.cut_clip_range(cut.c[0], 3.0, 5.0).unwrap();
    let (before, rev) = (shape(&timeline(p)), revisions(p));
    for (from, to, says) in [
        (3.5, 4.5, "no clip ends"),
        (2.0, 3.0, "still shows"),
        (f64::NAN, 4.0, "finite"),
    ] {
        let err = p.restore_source_range(cut.x.id, from, to, v1(p)).unwrap_err().to_string();
        assert!(err.contains(says), "{from}..{to}: {err}");
    }
    let err = p
        .restore_source_range(Uuid::new_v4(), 3.0, 5.0, None)
        .unwrap_err()
        .to_string();
    assert!(err.contains("not found") || err.contains("asset"), "{err}");
    let lock = timeline(p).tracks[A1].id;
    p.set_track_locked(lock, true).unwrap();
    let rev = rev + 1;
    let err = p.restore_source_range(cut.x.id, 3.0, 5.0, v1(p)).unwrap_err().to_string();
    assert!(err.contains("locked"), "{err}");
    assert_eq!(revisions(p), rev);
    p.set_track_locked(lock, false).unwrap();
    assert_eq!(shape(&timeline(p)), before);
}

#[test]
fn an_agents_restore_stages_and_the_live_cut_stays_cut() {
    let mut cut = cut_project();
    let original = timeline(&cut.project);
    cut.project.cut_clip_range(cut.c[0], 3.0, 5.0).unwrap();
    let cut_shape = shape(&timeline(&cut.project));
    cut.project.set_actor(EditSource::Agent);
    cut.project.set_agent_review(false);
    let p = &cut.project;
    p.begin_staging(None, Some("put it back"), None).unwrap();
    p.restore_source_range(cut.x.id, 3.0, 5.0, v1(p)).unwrap();
    assert_eq!(shape(&timeline(p)), cut_shape, "the live cut did not change");
    assert_eq!(shape(&p.staged_timeline().unwrap().unwrap()), shape(&original));
    let before = revisions(p);
    p.apply_staged(false).unwrap();
    assert_eq!(revisions(p), before + 1);
    assert_eq!(shape(&timeline(p)), shape(&original));
}

#[test]
fn links_off_puts_back_the_named_track_alone() {
    let cut = cut_project();
    let p = &cut.project;
    p.cut_clip_range(cut.c[0], 3.0, 5.0).unwrap();
    let v1 = timeline(p).tracks[0].id;
    let restored = p
        .with_links(Some(false), |p| p.restore_source_range(cut.x.id, 3.0, 5.0, Some(v1)))
        .unwrap();
    assert_eq!(restored.clips.len(), 1);
    let t = timeline(p);
    assert_eq!(t.tracks[0].clips.len(), 2);
    assert_eq!(t.tracks[A1].clips.len(), 4, "the sound is still cut in two");
}

#[test]
fn a_linked_clip_wholly_after_the_cut_goes_back_with_the_sync_lock_on() {
    let (x, w) = (av("/x.mp4", 60.0), asset("/w.wav", 60.0, vec![stream(StreamKind::Audio)]));
    let p = project_with(&[&x, &w]);
    let c = p.add_clip_to_timeline(x.id, None, 0.0, 10.0, Some(0.0)).unwrap();
    p.detach_audio(c.id).unwrap();
    p.add_track(StreamKind::Audio, None).unwrap();
    let a2 = timeline(&p).tracks[2].id;
    let late = p.add_clip_to_timeline(w.id, Some(a2), 0.0, 3.0, Some(8.0)).unwrap();
    let sound = timeline(&p).tracks[A1].clips[0].id;
    p.link_clips(&[c.id, sound, late.id]).unwrap();
    let original = timeline(&p);
    p.cut_clip_range(c.id, 2.0, 4.0).unwrap();
    assert!((timeline(&p).clip(late.id).unwrap().timeline_start - 6.0).abs() < 1e-9);
    p.restore_source_range(x.id, 2.0, 4.0, v1(&p)).unwrap();
    assert_eq!(shape(&timeline(&p)), shape(&original));
}

// ---- under fire ----------------------------------------------------------------------------------------------------

/// A random cut of linked shots: V1 holds the pictures (some of footage `x`, some of `y`), A1 their sound — copies
/// of the picture's window, or, with `jl`, leading or trailing it — plus the clips nobody links: titles between the
/// shots on V1, a music bed and a stinger on A1 far along.
fn random_cut(rng: &mut Rng, jl: bool) -> (Project, Asset) {
    let (x, y, music) = (
        av("/x.mp4", 90.0),
        av("/y.mp4", 90.0),
        asset("/m.wav", 90.0, vec![stream(StreamKind::Audio)]),
    );
    let p = project_with(&[&x, &y, &music]);
    let title = asset("/title.mp4", 30.0, vec![stream(StreamKind::Video)]);
    p.insert_asset(&title).unwrap();
    let mut t = timeline(&p);
    let mut at = rng.unit() * 2.0;
    // Where the last sound ends, and where in the footage the next shot is taken from: shots never share footage and
    // sounds never overlap, so nothing in the cut is old news the sync lock would trim.
    let (mut sound_end, mut source) = (0.0, 2.0);
    for i in 0..3 + rng.below(3) {
        if rng.below(3) == 0 {
            let len = 0.5 + rng.unit() * 2.0;
            t.tracks[0].clips.push(Clip::new(title.id, 0.0, len, at));
            at += len;
        }
        let len = 2.0 + rng.unit() * 6.0;
        let source_in = source;
        source += len + 2.0;
        let from = if i == 0 || rng.below(2) == 0 { &x } else { &y };
        let (lead, trail) = if jl {
            (rng.unit() * 0.8, rng.unit() * 0.8)
        } else {
            (0.0, 0.0)
        };
        at = at.max(sound_end + 0.05 + lead);
        let mut picture = Clip::new(from.id, source_in, source_in + len, at);
        let mut sound = Clip::new(from.id, source_in - lead, source_in + len + trail, at - lead);
        let group = Uuid::new_v4();
        picture.link_id = Some(group);
        sound.link_id = Some(group);
        t.tracks[0].clips.push(picture);
        t.tracks[A1].clips.push(sound);
        sound_end = at + len + trail;
        at += len + if rng.below(3) == 0 { rng.unit() * 2.0 } else { 0.0 };
    }
    if rng.below(2) == 0 {
        t.tracks[A1].clips.push(Clip::new(music.id, 0.0, 4.0, sound_end + 1.0));
    }
    p.save_timeline(&t).unwrap();
    (p, x)
}

/// [`shape`] without the clips' names, for a timeline built by a cut in two orders (a cut makes clips with new ones).
fn shape_unnamed(t: &Timeline) -> String {
    let mut out = shape(t);
    for track in &t.tracks {
        for c in &track.clips {
            out = out.replace(&c.id.simple().to_string(), "-");
        }
    }
    out
}

/// What one seed does: a transcript-style cut of a random stretch of the first shot, put back whole or in two or
/// three pieces from either end. Returns whether the restore went through; a restore that did must have given back
/// the timeline from before the cut.
fn cut_then_restore(seed: u64, jl: bool) -> bool {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let (p, x) = random_cut(&mut rng, jl);
    p.set_ripple_mode(rng.below(2) == 0).unwrap();
    let original = timeline(&p);
    let c = original.tracks[0]
        .clips
        .iter()
        .find(|c| c.asset_id == x.id)
        .expect("a shot of x")
        .clone();
    let span = c.source_out - c.source_in;
    // Some cuts reach a clip's own edge.
    let a = match rng.below(4) {
        0 => c.source_in,
        _ => c.source_in + span * (0.05 + rng.unit() * 0.5),
    };
    let b = match rng.below(4) {
        0 => c.source_out,
        _ => (a + 0.1 + rng.unit() * span * 0.4).min(c.source_out - 0.05),
    };
    // A cut of the whole clip leaves no piece next to it: what is left of its partners comes back alone.
    if b - a < 0.1 || (a <= c.source_in && b >= c.source_out) {
        return true;
    }
    p.cut_clip_range(c.id, a, b).unwrap();
    let cut = shape(&timeline(&p));
    // The pieces, in the order they are put back.
    let mut cuts = vec![a, b];
    for _ in 0..rng.below(3) {
        cuts.push(a + (b - a) * (0.2 + 0.6 * rng.unit()));
    }
    cuts.sort_by(f64::total_cmp);
    cuts.dedup_by(|p, q| (*p - *q).abs() < 0.02);
    // Put back from either end of what is left of the cut, the way words are restored.
    let mut left: std::collections::VecDeque<(f64, f64)> = cuts.windows(2).map(|w| (w[0], w[1])).collect();
    let mut pieces: Vec<(f64, f64)> = Vec::new();
    let (from_front, from_back) = (a > c.source_in, b < c.source_out);
    while !left.is_empty() {
        let front = from_front && (!from_back || rng.below(2) == 0);
        pieces.extend(if front { left.pop_front() } else { left.pop_back() });
    }
    let rev = revisions(&p);
    let v1 = timeline(&p).tracks[0].id;
    for (n, (from, to)) in pieces.iter().enumerate() {
        match p.restore_source_range(x.id, *from, *to, Some(v1)) {
            Ok(_) => {}
            Err(e) => {
                assert!(
                    jl,
                    "seed {seed}: piece {n} of {pieces:?} (cut {a}..{b}) was refused on a mirrored cut: {e}\noriginal:\n{}cut:\n{cut}",
                    shape(&original)
                );
                assert_eq!(revisions(&p), rev + n, "seed {seed}: a refusal left a revision");
                return false;
            }
        }
    }
    assert_eq!(
        shape(&timeline(&p)),
        shape(&original),
        "seed {seed} (jl {jl}): the restore did not give back the timeline\ncut:\n{cut}"
    );
    true
}

#[test]
fn a_restore_of_a_cut_made_in_mirrored_linked_shots_gives_back_the_timeline_every_time() {
    let mut refused = Vec::new();
    for seed in 0..1500 {
        if !cut_then_restore(seed, false) {
            refused.push(seed);
        }
    }
    assert!(refused.is_empty(), "refused on an intact cut: {refused:?}");
}

#[test]
fn a_restore_in_j_and_l_cut_shots_is_exact_or_refused() {
    let mut refused = 0;
    let total = 1500;
    for seed in 0..total {
        if !cut_then_restore(seed, true) {
            refused += 1;
        }
    }
    assert!(
        refused * 2 < total,
        "refused {refused} of {total}: the rule has become a refusal"
    );
}

/// Two cuts, then the first put back: the timeline of the second cut alone. The second cut is in another shot or in
/// the same shot, on either side of the first.
fn two_cuts_restore_the_first(seed: u64, jl: bool) -> bool {
    let mut rng = Rng(seed.wrapping_mul(0xD6E8_FEB8_6659_FD93) | 1);
    let (p, x) = random_cut(&mut rng, jl);
    let original = timeline(&p);
    let shots: Vec<Clip> = original.tracks[0]
        .clips
        .iter()
        .filter(|c| c.link_id.is_some())
        .cloned()
        .collect();
    let first = shots.iter().find(|c| c.asset_id == x.id).expect("a shot of x").clone();
    let (a1, b1) = (
        first.source_in + (first.source_out - first.source_in) * (0.3 + rng.unit() * 0.2),
        first.source_in + (first.source_out - first.source_in) * (0.6 + rng.unit() * 0.2),
    );
    // The second cut: a stretch of a shot that does not touch the first range.
    let shot = &shots[rng.below(shots.len())];
    let (lo, hi) = if shot.id == first.id {
        if rng.below(2) == 0 {
            (first.source_in, a1 - 0.05)
        } else {
            (b1 + 0.05, first.source_out)
        }
    } else {
        (shot.source_in, shot.source_out)
    };
    if hi - lo < 0.6 {
        return true;
    }
    let a2 = lo + (hi - lo) * (0.1 + rng.unit() * 0.3);
    let b2 = a2 + 0.1 + (hi - a2 - 0.1) * rng.unit() * 0.8;
    let named = |p: &Project, on: &Clip, a: f64, b: f64| {
        let t = timeline(p);
        t.tracks[0]
            .clips
            .iter()
            .find(|c| c.asset_id == on.asset_id && c.source_in <= a + 1e-9 && c.source_out >= b - 1e-9)
            .expect("a picture holds the range")
            .id
    };
    let id1 = named(&p, &first, a1, b1);
    p.cut_clip_range(id1, a1, b1).unwrap();
    let id2 = named(&p, shot, a2, b2);
    p.cut_clip_range(id2, a2, b2).unwrap();
    let rev = revisions(&p);
    let v1 = timeline(&p).tracks[0].id;
    let restored = p.restore_source_range(x.id, a1, b1, Some(v1));
    let both = shape_unnamed(&timeline(&p));
    if restored.is_err() {
        assert_eq!(revisions(&p), rev, "seed {seed}: a refusal left a revision");
        return false;
    }
    // The same two cuts, the other way round, leave the second alone.
    p.save_timeline(&original).unwrap();
    let id2 = named(&p, shot, a2, b2);
    p.cut_clip_range(id2, a2, b2).unwrap();
    assert_eq!(
        both,
        shape_unnamed(&timeline(&p)),
        "seed {seed} (jl {jl}): the first cut was not the only thing put back"
    );
    true
}

#[test]
fn putting_back_one_of_two_cuts_leaves_the_other_as_if_it_alone_had_been_made() {
    let mut refused = 0;
    for seed in 0..800 {
        if !two_cuts_restore_the_first(seed, false) {
            refused += 1;
        }
    }
    assert_eq!(refused, 0, "refused on intact cuts");
    let (mut ok, mut refused) = (0, 0);
    for seed in 0..800 {
        if two_cuts_restore_the_first(seed, true) {
            ok += 1;
        } else {
            refused += 1;
        }
    }
    assert!(ok > 0, "no J/L case went through ({refused} refused)");
    assert!(refused * 2 < ok + refused, "refused {refused} of {}", ok + refused);
}

#[test]
fn which_track_a_cut_was_named_on_is_asked_when_it_changes_the_result() {
    let cut = cut_project();
    let p = &cut.project;
    let original = timeline(p);
    let (v1, a1) = (timeline(p).tracks[0].id, timeline(p).tracks[A1].id);
    // Named on the sound: the unlinked sound `z` after the cut moved up with A1, and stood still when named on V1.
    p.cut_clip_range(timeline(p).tracks[A1].clips[0].id, 3.0, 5.0).unwrap();
    let after_cut = shape(&timeline(p));
    let (rev, err) = (
        revisions(p),
        p.restore_source_range(cut.x.id, 3.0, 5.0, None).unwrap_err().to_string(),
    );
    assert!(err.contains("V1 or A1") && err.contains("say which track"), "{err}");
    assert_eq!(
        (revisions(p), shape(&timeline(p))),
        (rev, after_cut.clone()),
        "asking changes nothing"
    );
    // Named on the picture it would be a different timeline, and named on the sound it is the cut undone.
    let restored = p.restore_source_range(cut.x.id, 3.0, 5.0, Some(a1)).unwrap();
    assert!(restored.closed);
    assert_eq!(shape(&timeline(p)), shape(&original));
    p.undo().unwrap();
    assert_eq!(shape(&timeline(p)), after_cut);
    p.restore_source_range(cut.x.id, 3.0, 5.0, Some(v1)).unwrap();
    assert_ne!(shape(&timeline(p)), shape(&original), "the other track is another restore");
}

// ---- under fire, where the sound is not the picture's copy ----------------------------------------------------------

/// What one seed of [`mixed_case`] came to.
#[derive(Debug, PartialEq)]
enum Outcome {
    /// The timeline from before the cut, exactly.
    Exact,
    /// Exactly, but for a clip the cut swallowed whole, which no trace was left of.
    Swallowed,
    /// The result says a partner was grown at an edge, and the named track is exactly as it was.
    Flagged,
    /// The cut itself trimmed a sound to make room (the sync lock, noted in its revision), which no trace is left of:
    /// the named track is exactly as it was.
    Trimmed,
    /// A partner the cut touched was swallowed or left a sliver with no link to the cut (nothing says it was ever
    /// there), so what comes back for it is less: the named track is exactly as it was, and every clip the cut did
    /// not touch is where it was.
    Lost,
    /// Refused, with nothing changed.
    Refused,
    /// The cut or the stretch left nothing to restore.
    Skipped,
}

/// A random cut of linked shots whose sound is not the picture's copy: it starts and ends up to 0.7 s either side of
/// it, and 60% of the shots have a third linked clip on A2 (a stinger that may lie in the stretch a cut takes, or run
/// across its edge). Titles sit between the shots on V1, a music bed on A1.
fn random_mixed(rng: &mut Rng) -> (Project, Asset) {
    let (x, y, sfx) = (
        av("/x.mp4", 90.0),
        av("/y.mp4", 90.0),
        asset("/s.wav", 90.0, vec![stream(StreamKind::Audio)]),
    );
    let title = asset("/title.mp4", 30.0, vec![stream(StreamKind::Video)]);
    let p = project_with(&[&x, &y, &sfx, &title]);
    let mut t = timeline(&p);
    t.tracks.push(Track::new(StreamKind::Audio, "A2"));
    let mut at = 1.0 + rng.unit();
    let (mut sound_end, mut sfx_end, mut source) = (0.0, 0.0, 2.0);
    for i in 0..3 + rng.below(3) {
        if rng.below(3) == 0 {
            let len = 0.5 + rng.unit() * 2.0;
            t.tracks[0].clips.push(Clip::new(title.id, 0.0, len, at));
            at += len;
        }
        let len = 2.0 + rng.unit() * 6.0;
        let source_in = source;
        source += len + 2.0;
        let from = if i == 0 || rng.below(2) == 0 { &x } else { &y };
        let (lead, trail) = (rng.unit() * 1.5 - 0.7, rng.unit() * 1.5 - 0.7);
        at = at.max(sound_end + 0.05 + lead.max(0.0));
        let mut picture = Clip::new(from.id, source_in, source_in + len, at);
        let mut sound = Clip::new(from.id, source_in - lead, source_in + len + trail, at - lead);
        let group = Uuid::new_v4();
        picture.link_id = Some(group);
        sound.link_id = Some(group);
        t.tracks[0].clips.push(picture);
        t.tracks[A1].clips.push(sound);
        sound_end = at + len + trail;
        if rng.below(10) < 6 {
            let start = (at + rng.unit() * (len + 0.6) - 0.3).max(sfx_end + 0.05);
            let sfx_len = 0.3 + rng.unit() * 1.5;
            let mut stinger = Clip::new(sfx.id, i as f64 * 10.0, i as f64 * 10.0 + sfx_len, start);
            stinger.link_id = Some(group);
            sfx_end = start + sfx_len;
            t.tracks[2].clips.push(stinger);
        }
        at += len + if rng.below(3) == 0 { rng.unit() * 2.0 } else { 0.0 };
    }
    if rng.below(2) == 0 {
        t.tracks[A1].clips.push(Clip::new(sfx.id, 0.0, 4.0, sound_end + 1.0));
    }
    p.save_timeline(&t).unwrap();
    (p, x)
}

/// One seed: a transcript-style cut of a random stretch of the first shot of `x`, made on the picture or — when the
/// sound covers it — on the sound, put back whole or in two pieces from either end, with the track named or not.
fn mixed_case(seed: u64) -> Outcome {
    let mut rng = Rng(seed.wrapping_mul(0xA24B_AED4_963E_E407) | 1);
    let (p, x) = random_mixed(&mut rng);
    p.set_ripple_mode(rng.below(2) == 0).unwrap();
    let original = timeline(&p);
    let picture = original.tracks[0]
        .clips
        .iter()
        .find(|c| c.asset_id == x.id)
        .expect("a shot of x")
        .clone();
    let span = picture.source_out - picture.source_in;
    let a = match rng.below(4) {
        0 => picture.source_in,
        _ => picture.source_in + span * (0.05 + rng.unit() * 0.5),
    };
    let b = match rng.below(4) {
        0 => picture.source_out,
        _ => (a + 0.1 + rng.unit() * span * 0.4).min(picture.source_out - 0.05),
    };
    if b - a < 0.1 || (a <= picture.source_in && b >= picture.source_out) {
        return Outcome::Skipped;
    }
    // On the sound, when it holds the whole stretch (its stretch of timeline is then the picture's).
    let sound = original.tracks[A1]
        .clips
        .iter()
        .find(|c| c.link_id == picture.link_id)
        .cloned();
    let on_sound = sound
        .as_ref()
        .is_some_and(|s| s.source_in <= a && b <= s.source_out && rng.below(2) == 0);
    let (lane, holder) = if on_sound {
        (A1, sound.expect("a sound").id)
    } else {
        (0, picture.id)
    };
    if p.cut_clip_range(holder, a, b).is_err() {
        // The cut itself was refused (a sound that would run into a title).
        return Outcome::Skipped;
    }
    let trimmed = p.history().unwrap().last().is_some_and(|r| r.label.contains("trimmed"));
    let cut = timeline(&p);
    let swallowed: Vec<Uuid> = original
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter().map(|c| c.id))
        .filter(|id| cut.clip(*id).is_none())
        .collect();
    let mut expected = original.clone();
    for track in &mut expected.tracks {
        track.clips.retain(|c| !swallowed.contains(&c.id));
    }
    expected.dissolve_all_orphans();
    let mut cuts = vec![a, b];
    if rng.below(2) == 0 {
        cuts.push(a + (b - a) * (0.2 + 0.6 * rng.unit()));
    }
    cuts.sort_by(f64::total_cmp);
    cuts.dedup_by(|p, q| (*p - *q).abs() < 0.02);
    let mut left: std::collections::VecDeque<(f64, f64)> = cuts.windows(2).map(|w| (w[0], w[1])).collect();
    let mut pieces: Vec<(f64, f64)> = Vec::new();
    let (from_front, from_back) = (a > picture.source_in, b < picture.source_out);
    while !left.is_empty() {
        let front = from_front && (!from_back || rng.below(2) == 0);
        pieces.extend(if front { left.pop_front() } else { left.pop_back() });
    }
    let named = if rng.below(4) == 0 {
        None
    } else {
        Some(timeline(&p).tracks[lane].id)
    };
    let rev = revisions(&p);
    let mut flagged = false;
    for (n, (from, to)) in pieces.iter().enumerate() {
        match p.restore_source_range(x.id, *from, *to, named) {
            Ok(done) => flagged |= !done.edge_partners.is_empty(),
            Err(_) => {
                assert_eq!(revisions(&p), rev + n, "seed {seed}: a refusal left a revision");
                return Outcome::Refused;
            }
        }
    }
    let now = timeline(&p);
    if shape(&now) == shape(&expected) {
        return if swallowed.is_empty() {
            Outcome::Exact
        } else {
            Outcome::Swallowed
        };
    }
    let (got, want) = (shape(&now), shape(&expected));
    let lane_of = |s: &str| s.lines().nth(lane).unwrap_or_default().to_string();
    if trimmed && lane_of(&got) == lane_of(&want) {
        return Outcome::Trimmed;
    }
    // The shot's other clips the cut left no link to its pieces: swallowed, or a sliver, or wholly after the stretch and
    // alone in the group the cut gave what came after it. A restore cannot find them.
    let holder_in = original.clip(holder).expect("the holder").clone();
    let pieces: Vec<Option<Uuid>> = cut.tracks[lane]
        .clips
        .iter()
        .filter(|c| {
            c.asset_id == holder_in.asset_id
                && c.source_in >= holder_in.source_in - 1e-9
                && c.source_out <= holder_in.source_out + 1e-9
        })
        .map(|c| c.link_id)
        .collect();
    let touched: Vec<Uuid> = original
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .filter(|c| c.link_id == holder_in.link_id && c.id != holder)
        .filter(|c| {
            cut.clip(c.id)
                .is_none_or(|k| k.link_id.is_none() || !pieces.contains(&k.link_id))
        })
        .map(|c| c.id)
        .collect();
    let place = |t: &Timeline, id: Uuid| {
        t.locate(id).map(|(lane, at)| {
            let c = &t.tracks[lane].clips[at];
            (lane, c.source_in, c.source_out, c.timeline_start)
        })
    };
    let others_alike = expected
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .filter(|c| !touched.contains(&c.id))
        .all(|c| match (place(&expected, c.id), place(&now, c.id)) {
            (Some(p), Some(q)) => p.0 == q.0 && (p.1 - q.1).abs() < 1e-6 && (p.2 - q.2).abs() < 1e-6 && (p.3 - q.3).abs() < 1e-6,
            _ => false,
        });
    // (A partner that is gone leaves the clip it was linked to with one link less, or none.)
    let unlinked = |s: String| {
        s.split('[')
            .map(|clip| clip.split(" link ").next().unwrap_or_default().to_string())
            .collect::<Vec<_>>()
            .join("[")
    };
    if !touched.is_empty() && unlinked(lane_of(&got)) == unlinked(lane_of(&want)) && others_alike {
        return Outcome::Lost;
    }
    assert!(
        flagged && lane_of(&got) == lane_of(&want),
        "seed {seed}: a restore that went through was neither exact nor flagged (named {named:?}, on_sound {on_sound}, pieces {pieces:?}, cut {a}..{b})\noriginal:\n{}cut:\n{}restored:\n{got}",
        shape(&expected),
        shape(&cut)
    );
    Outcome::Flagged
}

#[test]
fn a_restore_where_the_sound_is_not_the_pictures_copy_is_exact_or_says_what_it_could_not_know() {
    let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for seed in 0..3000 {
        *counts.entry(format!("{:?}", mixed_case(seed))).or_default() += 1;
    }
    for (class, least) in [
        ("Exact", 200),
        ("Swallowed", 20),
        ("Flagged", 100),
        ("Trimmed", 20),
        ("Lost", 1),
        ("Refused", 100),
    ] {
        assert!(
            counts.get(class).copied().unwrap_or(0) >= least,
            "too few {class} cases: {counts:?}"
        );
    }
    let (exact, refused) = (counts["Exact"], counts["Refused"]);
    assert!(refused < exact * 2, "the rule has become a refusal: {counts:?}");
}
