//! The **differential corpus** for the browser harness's linked-clip edits.
//!
//! The harness (`frontend/src/lib/link-ops.ts` over `links.ts` / `ripple.ts` /
//! `link-groups.ts`) is a hand port of this crate's link-aware ops, and the sync lock in
//! particular is too much arithmetic to trust a port of by reading. So this crate **writes
//! the answers down**: a few dozen edits — each a timeline, the call it is made under
//! (ripple, links), one op, and what `Project` did (the timeline it left, canonicalized, and
//! the revision label — or the exact refusal) — into
//! `frontend/src/lib/fixtures/links-corpus.json`, and `links-corpus.test.ts` replays every
//! case through the TS port and demands the same answer. A rule changed here without the
//! port following fails *that* test, naming the case; a corpus that no longer says what the
//! engine does fails the freshness test below.
//!
//! Ids are fixed in the cases that are written (so the file is stable) and never compared in
//! the answers: a clip an edit creates has a random id, so a timeline is canonicalized — clips
//! in order, assets by index, link groups by first appearance — before it is written.
//!
//! Regenerate after an intended change:
//! `KERF_BLESS_CORPUS=1 cargo test -p kerf-core --no-default-features -- links_corpus`

use serde_json::{json, Value};

use super::linked_tests::{asset, stream, Rng};
use super::*;

const CORPUS_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../frontend/src/lib/fixtures/links-corpus.json"
);

/// How many random cases are written beside the hand-made ones.
const RANDOM_CASES: usize = 48;

fn uid(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

/// The assets every case may name: `AV` (video + audio, 60 s), `VID` (video only, 30 s) and
/// `MUS` (audio only, 90 s). Fixed ids, so the corpus does not move between runs.
const AV: u128 = 0xA1;
const VID: u128 = 0xA2;
const MUS: u128 = 0xA3;

fn assets() -> Vec<Asset> {
    let mut out = vec![
        asset("/av.mp4", 60.0, vec![stream(StreamKind::Video), stream(StreamKind::Audio)]),
        asset("/vid.mp4", 30.0, vec![stream(StreamKind::Video)]),
        asset("/mus.wav", 90.0, vec![stream(StreamKind::Audio)]),
    ];
    for (a, n) in out.iter_mut().zip([AV, VID, MUS]) {
        a.id = uid(n);
    }
    out
}

/// Hands out the fixed ids of one case's clips and link groups.
struct Ids {
    next: u128,
}

impl Ids {
    fn new() -> Self {
        Ids { next: 0x1000 }
    }

    fn id(&mut self) -> Uuid {
        self.next += 1;
        uid(self.next)
    }

    /// A clip with a fixed id, its numbers rounded to the millisecond so the file stays short.
    fn clip(&mut self, asset: u128, source_in: f64, source_out: f64, at: f64) -> Clip {
        let mut c = Clip::new(uid(asset), round3(source_in), round3(source_out), round3(at));
        c.id = self.id();
        c
    }
}

fn lane(kind: StreamKind, name: &str, n: u128, clips: Vec<Clip>) -> Track {
    let mut t = Track::new(kind, name);
    t.id = uid(0x10 + n);
    t.clips = clips;
    t
}

fn timeline(tracks: Vec<Track>) -> Timeline {
    Timeline {
        tracks,
        overlays: Vec::new(),
        svg_overlays: Vec::new(),
        markers: Vec::new(),
        format: None,
        master: Default::default(),
        thumbnails: Vec::new(),
    }
}

fn link(t: &mut Timeline, ids: &mut Ids, members: &[Uuid]) {
    let group = ids.id();
    for track in &mut t.tracks {
        for c in &mut track.clips {
            if members.contains(&c.id) {
                c.link_id = Some(group);
            }
        }
    }
}

// ---- the cuts the random cases start from ------------------------------------------

/// Three shots on V1, each picture linked to a sound copy on A1 — mirrored lanes — with, when
/// `titles`, an unlinked silent clip between two of them on V1 only.
fn mirrored(rng: &mut Rng, ids: &mut Ids, titles: bool) -> Timeline {
    let (mut v, mut a) = (Vec::new(), Vec::new());
    let mut at = round3(1.0 + rng.unit() * 2.0);
    let mut pairs = Vec::new();
    for i in 0..3 {
        if titles && i == 1 {
            let len = 0.5 + rng.unit() * 2.0;
            v.push(ids.clip(VID, 0.0, len, at));
            at = round3(at + round3(len));
        }
        let len = round3(2.0 + rng.unit() * 5.0);
        let source_in = round3(rng.unit() * 40.0);
        let pic = ids.clip(AV, source_in, source_in + len, at);
        let mut snd = pic.clone();
        snd.id = ids.id();
        pairs.push((pic.id, snd.id));
        v.push(pic);
        a.push(snd);
        at = round3(at + len + if rng.below(3) == 0 { round3(rng.unit() * 2.0) } else { 0.0 });
    }
    let mut t = timeline(vec![lane(StreamKind::Video, "V1", 0, v), lane(StreamKind::Audio, "A1", 1, a)]);
    for (p, s) in pairs {
        link(&mut t, ids, &[p, s]);
    }
    t
}

/// Three shots whose sound leads or trails its picture at each cut (a J/L-cut): every pair in
/// step, covering different stretches.
fn jl(rng: &mut Rng, ids: &mut Ids) -> Timeline {
    let n = 3;
    let mut cuts = vec![round3(2.0 + rng.unit())];
    for _ in 0..n {
        let last = *cuts.last().expect("a cut");
        cuts.push(round3(last + 2.0 + rng.unit() * 5.0));
    }
    let mut shifts: Vec<f64> = (0..=n).map(|_| round3(-1.0 + rng.unit() * 2.5)).collect();
    for i in 0..n {
        shifts[i + 1] = round3(shifts[i + 1].max(1.0 + cuts[i] + shifts[i] - cuts[i + 1]));
    }
    let (mut v, mut a, mut pairs) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..n {
        let source_in = round3(5.0 + rng.unit() * 30.0);
        let len = round3(cuts[i + 1] - cuts[i]);
        let pic = ids.clip(AV, source_in, source_in + len, cuts[i]);
        let snd = ids.clip(
            AV,
            source_in + shifts[i],
            source_in + len + shifts[i + 1],
            cuts[i] + shifts[i],
        );
        pairs.push((pic.id, snd.id));
        v.push(pic);
        a.push(snd);
    }
    let mut t = timeline(vec![lane(StreamKind::Video, "V1", 0, v), lane(StreamKind::Audio, "A1", 1, a)]);
    for (p, s) in pairs {
        link(&mut t, ids, &[p, s]);
    }
    t
}

fn all_clips(t: &Timeline) -> Vec<Clip> {
    t.tracks.iter().flat_map(|tr| tr.clips.clone()).collect()
}

fn pick(rng: &mut Rng, t: &Timeline) -> Clip {
    let all = all_clips(t);
    all[rng.below(all.len())].clone()
}

/// One op on `t`, chosen by `which` (cycling through the menu), with arguments from `rng`.
fn random_op(rng: &mut Rng, t: &Timeline, which: usize) -> Value {
    let c = pick(rng, t);
    let frac = round3(0.15 + rng.unit() * 0.7);
    let at = round3(c.timeline_start + frac * c.duration());
    let src = |f: f64| round3(c.source_in + f * (c.source_out - c.source_in));
    let speed = [0.5, 2.0, -1.0, 1.0][rng.below(4)];
    let side = if rng.below(2) == 0 { "left" } else { "right" };
    match which % 12 {
        0 => json!({"kind": "split_at", "clip_id": c.id, "at": at}),
        1 => json!({"kind": "trim", "clip_id": c.id, "source_out": src(frac)}),
        2 => json!({"kind": "trim", "clip_id": c.id, "source_in": src(frac), "timeline_start": at}),
        3 => json!({"kind": "cut_clip_range", "clip_id": c.id, "from": src(frac * 0.5), "to": src(frac)}),
        4 => json!({"kind": "ripple_delete", "clip_id": c.id}),
        5 => json!({"kind": "remove", "clip_id": c.id}),
        6 => json!({"kind": "set_speed", "clip_id": c.id, "speed": speed}),
        7 => json!({"kind": "split_remove", "clip_id": c.id, "at": at, "side": side}),
        8 => {
            let d = pick(rng, t);
            if d.id == c.id {
                json!({"kind": "remove", "clip_id": c.id})
            } else {
                json!({"kind": "remove_clips", "clip_ids": [c.id, d.id]})
            }
        }
        9 => json!({"kind": "move_clips", "moves": [{"clip_id": c.id, "timeline_start": round3(rng.unit() * 30.0)}]}),
        10 => {
            // What the UI's trim to the playhead does: a click selects the partners too, so both are named.
            let partner = t
                .link_partners(c.id)
                .into_iter()
                .filter_map(|id| t.clip(id))
                .find(|p| p.timeline_start + 1e-3 < at && at < p.timeline_end() - 1e-3)
                .map(|p| p.id);
            match partner {
                Some(p) => {
                    json!({"kind": "split_remove_clips", "cuts": [{"clip_id": c.id, "at": at}, {"clip_id": p, "at": at}], "side": side})
                }
                None => json!({"kind": "split_remove", "clip_id": c.id, "at": at, "side": side}),
            }
        }
        _ => {
            let track = t
                .tracks
                .iter()
                .find(|tr| tr.clips.iter().any(|x| x.id == c.id))
                .expect("on a track");
            json!({"kind": "reorder", "track_id": track.id, "clip_id": c.id, "new_index": rng.below(3)})
        }
    }
}

// ---- hand-made cases ---------------------------------------------------------------

struct Case {
    name: String,
    ripple: bool,
    links: bool,
    before: Timeline,
    op: Value,
}

fn case(name: &str, before: Timeline, op: Value) -> Case {
    Case {
        name: name.to_string(),
        ripple: false,
        links: true,
        before,
        op,
    }
}

fn special_cases() -> Vec<Case> {
    let mut out = Vec::new();

    // V1 holds a clip of AV with its sound still on it; A1 empty.
    let plain = |faders: (f32, f32), volume: f32| {
        let mut ids = Ids::new();
        let mut c = ids.clip(AV, 5.0, 15.0, 2.0);
        c.volume = volume;
        let mut t = timeline(vec![
            lane(StreamKind::Video, "V1", 0, vec![c.clone()]),
            lane(StreamKind::Audio, "A1", 1, vec![]),
        ]);
        t.tracks[0].volume = faders.0;
        t.tracks[1].volume = faders.1;
        (t, c.id)
    };
    for (name, faders, volume) in [
        ("detach folds the picture track's fader into the new clip", (0.5, 1.0), 0.8),
        ("detach divides the audio track's fader back out", (0.5, 2.0), 0.8),
        ("detach onto a silent audio track makes a new one", (1.0, 0.0), 1.0),
    ] {
        let (t, c) = plain(faders, volume);
        out.push(case(name, t, json!({"kind": "detach_audio", "clip_id": c})));
    }

    // Extract: two uses of AV, one on a locked V2.
    {
        let mut ids = Ids::new();
        let (a, b) = (ids.clip(AV, 0.0, 10.0, 0.0), ids.clip(AV, 20.0, 26.0, 10.0));
        let c = ids.clip(AV, 30.0, 36.0, 0.0);
        let mut t = timeline(vec![
            lane(StreamKind::Video, "V1", 0, vec![a, b]),
            lane(StreamKind::Video, "V2", 2, vec![c]),
            lane(StreamKind::Audio, "A1", 1, vec![]),
        ]);
        t.tracks[1].locked = true;
        out.push(case(
            "extract skips a clip on a locked track and reports it",
            t.clone(),
            json!({"kind": "extract_audio", "asset": uid(AV)}),
        ));
        let ids_all: Vec<Uuid> = all_clips(&t).iter().map(|c| c.id).collect();
        out.push(case(
            "detach several skips what cannot be detached",
            t,
            json!({"kind": "detach_audio_clips", "clip_ids": ids_all}),
        ));
    }
    {
        let mut ids = Ids::new();
        let s = ids.clip(VID, 0.0, 5.0, 0.0);
        let a = ids.clip(AV, 0.0, 5.0, 5.0);
        let t = timeline(vec![
            lane(StreamKind::Video, "V1", 0, vec![s.clone(), a.clone()]),
            lane(StreamKind::Audio, "A1", 1, vec![]),
        ]);
        out.push(case(
            "detach several skips an asset with no sound",
            t.clone(),
            json!({"kind": "detach_audio_clips", "clip_ids": [s.id, a.id]}),
        ));
        out.push(case(
            "extract with nothing of the asset on a video track is an error",
            t.clone(),
            json!({"kind": "extract_audio", "asset": uid(MUS)}),
        ));
        out.push(case(
            "add asset audio appends the whole audio",
            t.clone(),
            json!({"kind": "add_asset_audio", "asset": uid(MUS)}),
        ));
        out.push(case(
            "detach with no sound is refused",
            t,
            json!({"kind": "detach_audio", "clip_id": s.id}),
        ));
    }

    // Reattach: a muted picture and (a) its linked sound, (b) an unlinked in-step clip, (c) nothing.
    {
        let build = |kind: &str| {
            let mut ids = Ids::new();
            let mut pic = ids.clip(AV, 0.0, 10.0, 0.0);
            pic.source_audio = false;
            let snd = ids.clip(AV, 0.0, 10.0, 0.0);
            let mut t = timeline(vec![
                lane(StreamKind::Video, "V1", 0, vec![pic.clone()]),
                lane(
                    StreamKind::Audio,
                    "A1",
                    1,
                    if kind == "none" { vec![] } else { vec![snd.clone()] },
                ),
            ]);
            if kind == "linked" {
                link(&mut t, &mut ids, &[pic.id, snd.id]);
            }
            (t, pic.id, snd.id)
        };
        for (name, kind) in [
            ("reattach deletes the linked sound and unmutes the picture", "linked"),
            (
                "reattach is refused while an unlinked clip plays the same footage in step",
                "unlinked",
            ),
            ("reattach unmutes a picture whose sound is gone", "none"),
        ] {
            let (t, pic, _) = build(kind);
            out.push(case(name, t, json!({"kind": "reattach_audio", "clip_id": pic})));
        }
    }

    // Reattach several: one revision for the lot, all or nothing, a pair named by both its clips counted once.
    {
        let mut ids = Ids::new();
        let (mut p1, mut p2) = (ids.clip(AV, 0.0, 10.0, 0.0), ids.clip(AV, 20.0, 26.0, 10.0));
        p1.source_audio = false;
        p2.source_audio = false;
        let (mut s1, mut s2) = (p1.clone(), p2.clone());
        (s1.id, s2.id) = (ids.id(), ids.id());
        let mut t = timeline(vec![
            lane(StreamKind::Video, "V1", 0, vec![p1.clone(), p2.clone()]),
            lane(StreamKind::Audio, "A1", 1, vec![s1.clone(), s2.clone()]),
        ]);
        link(&mut t, &mut ids, &[p1.id, s1.id]);
        link(&mut t, &mut ids, &[p2.id, s2.id]);
        out.push(case(
            "reattach several is one revision and counts a pair named twice once",
            t.clone(),
            json!({"kind": "reattach_audio_clips", "clip_ids": [s2.id, p2.id, p1.id]}),
        ));
        let mut unlinked = t.clone();
        for c in unlinked.tracks.iter_mut().flat_map(|tr| tr.clips.iter_mut()) {
            if c.id == p2.id || c.id == s2.id {
                c.link_id = None;
            }
        }
        out.push(case(
            "reattach several is all or nothing: one pair that would double refuses the lot",
            unlinked,
            json!({"kind": "reattach_audio_clips", "clip_ids": [p1.id, p2.id]}),
        ));
        out.push(case(
            "reattach several on an empty list is an error",
            t.clone(),
            json!({"kind": "reattach_audio_clips", "clip_ids": []}),
        ));
        let mut locked = t;
        locked.tracks[1].locked = true;
        out.push(case(
            "reattach several refuses a locked sound track",
            locked,
            json!({"kind": "reattach_audio_clips", "clip_ids": [p1.id]}),
        ));
    }

    // A trim carries its edge to the sound; the sound may not land on a clip outside its group, once
    // the ripple (which can push that clip away) has run.
    {
        let mut ids = Ids::new();
        let mut pic = ids.clip(AV, 0.0, 5.0, 0.0);
        pic.source_audio = false;
        let mut snd = pic.clone();
        snd.id = ids.id();
        let vo = ids.clip(MUS, 0.0, 3.0, 6.0);
        let mut t = timeline(vec![
            lane(StreamKind::Video, "V1", 0, vec![pic.clone()]),
            lane(StreamKind::Audio, "A1", 1, vec![snd.clone(), vo]),
        ]);
        link(&mut t, &mut ids, &[pic.id, snd.id]);
        for (name, ripple, op) in [
            (
                "a trim that extends the sound over an unlinked clip is refused",
                false,
                json!({"kind": "trim", "clip_id": pic.id, "source_out": 6.5}),
            ),
            (
                "a move by trim that lands the sound on an unlinked clip is refused",
                false,
                json!({"kind": "trim", "clip_id": pic.id, "timeline_start": 1.5}),
            ),
            (
                "a ripple pushes the unlinked clip ahead of the extended sound",
                true,
                json!({"kind": "trim", "clip_id": pic.id, "source_out": 6.5}),
            ),
            (
                "a move by trim is refused under ripple too, nothing rippling",
                true,
                json!({"kind": "trim", "clip_id": pic.id, "timeline_start": 1.5}),
            ),
            (
                "a trim that stops short of the unlinked clip is carried",
                false,
                json!({"kind": "trim", "clip_id": pic.id, "source_out": 5.9}),
            ),
        ] {
            let mut c = case(name, t.clone(), op);
            c.ripple = ripple;
            out.push(c);
        }
    }

    // Paste: a lone muted picture gets its sound back; a muted picture pasted with its sound stays muted.
    {
        let mut ids = Ids::new();
        let mut pic = ids.clip(AV, 0.0, 10.0, 0.0);
        pic.source_audio = false;
        let snd = ids.clip(AV, 0.0, 10.0, 0.0);
        let mut t = timeline(vec![
            lane(StreamKind::Video, "V1", 0, vec![pic.clone()]),
            lane(StreamKind::Audio, "A1", 1, vec![snd.clone()]),
        ]);
        link(&mut t, &mut ids, &[pic.id, snd.id]);
        out.push(case(
            "duplicating a lone muted picture gives the copy its own sound",
            t.clone(),
            json!({"kind": "duplicate_clips", "clip_ids": [pic.id], "at": 20.0}),
        ));
        out.push(case(
            "duplicating a muted picture with its sound keeps the copy muted and linked",
            t.clone(),
            json!({"kind": "duplicate_clips", "clip_ids": [pic.id, snd.id], "at": 20.0}),
        ));
        out.push(case(
            "duplicating a sound alone leaves it a plain clip",
            t.clone(),
            json!({"kind": "duplicate_clips", "clip_ids": [snd.id], "at": 20.0}),
        ));
        out.push(case(
            "unlinking either half of a pair unlinks the pair",
            t.clone(),
            json!({"kind": "unlink_clips", "clip_ids": [snd.id]}),
        ));
        out.push(case(
            "already linked is not an edit",
            t,
            json!({"kind": "link_clips", "clip_ids": [pic.id, snd.id]}),
        ));
    }

    // Splits and cuts that have to hand a partner to a side.
    {
        let mut ids = Ids::new();
        let pic = ids.clip(AV, 0.0, 10.0, 0.0);
        let snd = ids.clip(AV, 5.0, 10.0, 5.0);
        let mut t = timeline(vec![
            lane(StreamKind::Video, "V1", 0, vec![pic.clone()]),
            lane(StreamKind::Audio, "A1", 1, vec![snd.clone()]),
        ]);
        link(&mut t, &mut ids, &[pic.id, snd.id]);
        out.push(case(
            "a split before the sound hands the sound to the right half",
            t.clone(),
            json!({"kind": "split_at", "clip_id": pic.id, "at": 3.0}),
        ));
        out.push(case(
            "a split inside both cuts both",
            t.clone(),
            json!({"kind": "split_at", "clip_id": pic.id, "at": 7.0}),
        ));
        out.push(case(
            "a cut whose stretch swallows the sound's head resumes it at the cut",
            t.clone(),
            json!({"kind": "cut_clip_range", "clip_id": pic.id, "from": 3.0, "to": 8.0}),
        ));
        out.push(case(
            "a cut after the sound begins cuts both",
            t,
            json!({"kind": "cut_clip_range", "clip_id": pic.id, "from": 6.0, "to": 8.0}),
        ));
    }

    // A ripple trim out to the very end of the footage (a trim past it is refused): the lane of the
    // clip that was named speaks for the group, whichever of the two it was.
    {
        let mut ids = Ids::new();
        let (x, x2) = (ids.clip(AV, 45.0, 55.0, 5.0), ids.clip(AV, 0.0, 10.0, 15.0));
        let (y, y2) = (ids.clip(AV, 45.0, 55.0, 5.0), ids.clip(AV, 0.0, 10.0, 15.0));
        let mut t = timeline(vec![
            lane(StreamKind::Video, "V1", 0, vec![x.clone(), x2.clone()]),
            lane(StreamKind::Audio, "A1", 1, vec![y.clone(), y2.clone()]),
        ]);
        link(&mut t, &mut ids, &[x.id, y.id]);
        link(&mut t, &mut ids, &[x2.id, y2.id]);
        for (name, named) in [
            ("a ripple trim named by the picture: its track speaks for the group", x.id),
            ("a ripple trim named by the sound: its track speaks for the group", y.id),
        ] {
            let mut c = case(name, t.clone(), json!({"kind": "trim", "clip_id": named, "source_out": 60.0}));
            c.ripple = true;
            out.push(c);
        }
    }

    // The second review: named partners, leftovers of a cut, victims, faders.
    {
        let build = || {
            let mut ids = Ids::new();
            let (x1, x2) = (ids.clip(AV, 5.0, 15.0, 5.0), ids.clip(AV, 15.0, 25.0, 15.0));
            let (y1, y2) = (ids.clip(AV, 0.0, 13.0, 0.0), ids.clip(AV, 13.0, 25.0, 13.0));
            let mut t = timeline(vec![
                lane(StreamKind::Video, "V1", 0, vec![x1.clone(), x2.clone()]),
                lane(StreamKind::Audio, "A1", 1, vec![y1.clone(), y2.clone()]),
            ]);
            link(&mut t, &mut ids, &[x1.id, y1.id]);
            link(&mut t, &mut ids, &[x2.id, y2.id]);
            (t, [x1.id, x2.id, y1.id, y2.id])
        };
        let (t, [x1, _, y1, _]) = build();
        for side in ["left", "right"] {
            let mut c = case(
                &format!("trim to the playhead naming both partners of a J-cut ripples them in step ({side})"),
                t.clone(),
                json!({"kind": "split_remove_clips", "cuts": [{"clip_id": x1, "at": 8.0}, {"clip_id": y1, "at": 8.0}], "side": side}),
            );
            c.ripple = true;
            out.push(c);
        }
        let mut c = case(
            "a ripple trim named by the sound pulls its picture onto the one before: refused, never cut",
            t.clone(),
            json!({"kind": "trim", "clip_id": y1, "source_out": 10.0}),
        );
        c.ripple = true;
        out.push(c);
        // A cut of a whole clip: the partner keeps its head, which a later pair then comes up to.
        let mut t2 = t;
        t2.tracks[1].clips[1].source_in = 23.0;
        t2.tracks[1].clips[1].source_out = 35.0;
        t2.tracks[0].clips[1].source_in = 25.0;
        t2.tracks[0].clips[1].source_out = 35.0;
        out.push(case(
            "cutting a whole clip leaves its partner's head to give way to the pair after it",
            t2,
            json!({"kind": "cut_clip_range", "clip_id": x1, "from": 5.0, "to": 15.0}),
        ));
    }
    {
        let mut ids = Ids::new();
        let x = ids.clip(AV, 0.0, 10.0, 0.0);
        let s = ids.clip(AV, 9.0, 15.0, 9.0);
        let mut t = timeline(vec![
            lane(StreamKind::Video, "V1", 0, vec![x.clone()]),
            lane(StreamKind::Audio, "A1", 1, vec![s.clone()]),
        ]);
        link(&mut t, &mut ids, &[x.id, s.id]);
        {
            // A1 holds an unlinked clip, then the sound of the picture on V1 (which starts later than
            // the sound's picture would let it): deleting the unlinked clip pulls the sound up by 3 s,
            // and the picture follows it — before 0, where a picture is never trimmed.
            let mut ids = Ids::new();
            let x = ids.clip(AV, 0.0, 10.0, 0.0);
            let gap = ids.clip(MUS, 0.0, 3.0, 0.0);
            let y = ids.clip(AV, 3.0, 10.0, 3.0);
            let mut t = timeline(vec![
                lane(StreamKind::Video, "V1", 0, vec![x.clone()]),
                lane(StreamKind::Audio, "A1", 1, vec![gap.clone(), y.clone()]),
            ]);
            link(&mut t, &mut ids, &[x.id, y.id]);
            out.push(case(
                "a picture pulled before 0 by its sound is refused, never trimmed",
                t,
                json!({"kind": "ripple_delete", "clip_id": gap.id}),
            ));
        }
        out.push(case(
            "a lone leftover of a partner still resumes at the cut",
            t,
            json!({"kind": "cut_clip_range", "clip_id": x.id, "from": 8.0, "to": 10.0}),
        ));
        let mut ids = Ids::new();
        let x = ids.clip(AV, 0.0, 10.0, 0.0);
        let s = ids.clip(AV, 12.0, 20.0, 12.0);
        let mut t = timeline(vec![
            lane(StreamKind::Video, "V1", 0, vec![x.clone()]),
            lane(StreamKind::Audio, "A1", 1, vec![s.clone()]),
        ]);
        link(&mut t, &mut ids, &[x.id, s.id]);
        out.push(case(
            "a partner after the cut comes up by it even when the named clip keeps nothing after",
            t,
            json!({"kind": "cut_clip_range", "clip_id": x.id, "from": 8.0, "to": 10.0}),
        ));
    }
    {
        // A sound pulled before 0 is trimmed and the label says so; a floor under 0.05 s refuses.
        let mut ids = Ids::new();
        let (x1, x2) = (ids.clip(AV, 0.0, 10.0, 0.0), ids.clip(AV, 10.0, 20.0, 10.0));
        let (y1, y2) = (ids.clip(AV, 0.0, 10.0, 0.0), ids.clip(AV, 8.0, 20.0, 8.0));
        let mut t = timeline(vec![
            lane(StreamKind::Video, "V1", 0, vec![x1.clone(), x2.clone()]),
            lane(StreamKind::Audio, "A1", 1, vec![y1.clone(), y2.clone()]),
        ]);
        link(&mut t, &mut ids, &[x1.id, y1.id]);
        link(&mut t, &mut ids, &[x2.id, y2.id]);
        out.push(case(
            "a J-cut's lead pulled before 0 is trimmed and the label says so",
            t,
            json!({"kind": "ripple_delete", "clip_id": x1.id}),
        ));

        let mut ids = Ids::new();
        let (x1, x2) = (ids.clip(AV, 0.0, 10.0, 0.0), ids.clip(AV, 10.0, 20.0, 10.0));
        let (y1, y2) = (ids.clip(AV, 9.0, 12.0, 9.0), ids.clip(AV, 12.0, 20.0, 12.0));
        let mut t = timeline(vec![
            lane(StreamKind::Video, "V1", 0, vec![x1.clone(), x2.clone()]),
            lane(StreamKind::Audio, "A1", 1, vec![y1.clone(), y2.clone()]),
        ]);
        link(&mut t, &mut ids, &[x1.id, y1.id]);
        link(&mut t, &mut ids, &[x2.id, y2.id]);
        let mut c = case(
            "a clip that would be left under 0.05 s is refused, not stubbed",
            t.clone(),
            json!({"kind": "trim", "clip_id": x1.id, "source_out": 1.97}),
        );
        c.ripple = true;
        out.push(c);
        let mut c = case(
            "a sound trimmed to make room is said in the label",
            t,
            json!({"kind": "trim", "clip_id": x1.id, "source_out": 9.0}),
        );
        c.ripple = true;
        out.push(c);
    }
    {
        // Faders and dynamics.
        let build = |lanes: &[f32], effect: Option<AudioEffect>| {
            let mut ids = Ids::new();
            let mut c = ids.clip(AV, 5.0, 15.0, 2.0);
            c.volume = 0.8;
            if let Some(e) = effect {
                c.audio = vec![e];
            }
            let mut tracks = vec![lane(StreamKind::Video, "V1", 0, vec![c.clone()])];
            for (i, f) in lanes.iter().enumerate() {
                tracks.push(lane(StreamKind::Audio, &format!("A{}", i + 1), 1 + i as u128, vec![]));
                tracks.last_mut().expect("a lane").volume = *f;
            }
            let mut t = timeline(tracks);
            t.tracks[0].volume = 0.5;
            (t, c.id)
        };
        let compressor = AudioEffect::Compressor {
            threshold_db: -18.0,
            ratio: 4.0,
            attack_ms: 10.0,
            release_ms: 100.0,
            makeup_db: 0.0,
        };
        let (t, c) = build(&[2.0], Some(compressor));
        out.push(case(
            "a compressor on the clip: detach makes a lane at the picture track's fader",
            t,
            json!({"kind": "detach_audio", "clip_id": c}),
        ));
        let (t, c) = build(&[2.0, 0.5], Some(AudioEffect::Gate { threshold_db: -40.0 }));
        out.push(case(
            "a gate on the clip: detach takes the lane that is already at the picture track's fader",
            t,
            json!({"kind": "detach_audio", "clip_id": c}),
        ));
        let (t, c) = build(&[2.0], Some(AudioEffect::Highpass { hz: 80.0 }));
        out.push(case(
            "a linear chain still folds the fader",
            t,
            json!({"kind": "detach_audio", "clip_id": c}),
        ));
        let denoise = AudioEffect::Denoise {
            reduction_db: 12.0,
            floor_db: -50.0,
            track_noise: false,
        };
        let (t, c) = build(&[2.0], Some(denoise));
        out.push(case(
            "a denoise on the clip: its floor is a level, so detach makes a lane at the picture track's fader",
            t,
            json!({"kind": "detach_audio", "clip_id": c}),
        ));
    }

    // A J/L-cut under the sync lock.
    {
        let build = || {
            let mut ids = Ids::new();
            let (x1, x2) = (
                ids.clip(AV, 105.0 - 100.0, 115.0 - 100.0, 5.0),
                ids.clip(AV, 15.0, 25.0, 15.0),
            );
            let (y1, y2) = (ids.clip(AV, 0.0, 13.0, 0.0), ids.clip(AV, 13.0, 25.0, 13.0));
            let mut t = timeline(vec![
                lane(StreamKind::Video, "V1", 0, vec![x1.clone(), x2.clone()]),
                lane(StreamKind::Audio, "A1", 1, vec![y1.clone(), y2.clone()]),
            ]);
            link(&mut t, &mut ids, &[x1.id, y1.id]);
            link(&mut t, &mut ids, &[x2.id, y2.id]);
            (t, ids, [x1.id, x2.id, y1.id, y2.id])
        };
        let (t, _, [x1, x2, y1, _]) = build();
        out.push(case(
            "ripple delete of a J-cut closes by the picture removed",
            t.clone(),
            json!({"kind": "ripple_delete", "clip_id": x1}),
        ));
        out.push(case(
            "ripple delete named by the sound closes by the sound",
            t.clone(),
            json!({"kind": "ripple_delete", "clip_id": y1}),
        ));
        let mut c = case(
            "a ripple trim of a J-cut trims the earlier sound back",
            t.clone(),
            json!({"kind": "trim", "clip_id": x1, "source_out": 12.0}),
        );
        c.ripple = true;
        out.push(c);
        let mut c = case(
            "a speed change re-places the sound about the picture",
            t.clone(),
            json!({"kind": "set_speed", "clip_id": x1, "speed": 2.0}),
        );
        c.ripple = true;
        out.push(c);
        out.push(case(
            "a cut range through a J-cut cuts the sound in two",
            t.clone(),
            json!({"kind": "cut_clip_range", "clip_id": x1, "from": 8.0, "to": 11.0}),
        ));
        out.push(case("two partners named and moved apart are refused as out of step", t.clone(), json!({"kind": "move_clips", "moves": [{"clip_id": x2, "timeline_start": 21.0}, {"clip_id": t.tracks[1].clips[1].id, "timeline_start": 17.0}]})));
        out.push(case(
            "a reorder carries the sound",
            t.clone(),
            json!({"kind": "reorder", "track_id": t.tracks[0].id, "clip_id": x2, "new_index": 0}),
        ));
        let mut blocked = t.clone();
        let mut ids = Ids::new();
        ids.next = 0x2000;
        blocked.tracks[1].clips.push(ids.clip(AV, 0.0, 2.0, 2.0));
        out.push(case(
            "an unlinked clip in the follower's way refuses, naming the lane",
            blocked,
            json!({"kind": "ripple_delete", "clip_id": x1}),
        ));
        let mut locked = t;
        locked.tracks[1].locked = true;
        out.push(case(
            "a locked partner refuses",
            locked,
            json!({"kind": "ripple_delete", "clip_id": x1}),
        ));
    }

    // Speed ramps on a mirrored pair (picture and sound the same window at the same place, linked), a plain
    // pair after it. The ramp: 1x easing to half speed over two seconds, half speed until 5 s, held there to
    // 6 s, then back to 1x — 8.5 s for the 6 s window.
    {
        let keys = || {
            vec![
                SpeedKey::new(0.0, 1.0),
                SpeedKey::new(2.0, 0.5),
                SpeedKey {
                    time: 5.0,
                    speed: 0.5,
                    easing: crate::model::RampEasing::Hold,
                },
                SpeedKey::new(6.0, 1.0),
            ]
        };
        let build = |ramped: bool| {
            let mut ids = Ids::new();
            let (mut p1, mut s1) = (ids.clip(AV, 10.0, 16.0, 1.0), ids.clip(AV, 10.0, 16.0, 1.0));
            if ramped {
                (p1.speed_ramp, s1.speed_ramp) = (keys(), keys());
            }
            let next = round3(p1.timeline_end());
            let (p2, s2) = (ids.clip(AV, 30.0, 34.0, next), ids.clip(AV, 30.0, 34.0, next));
            let mut t = timeline(vec![
                lane(StreamKind::Video, "V1", 0, vec![p1.clone(), p2.clone()]),
                lane(StreamKind::Audio, "A1", 1, vec![s1.clone(), s2.clone()]),
            ]);
            link(&mut t, &mut ids, &[p1.id, s1.id]);
            link(&mut t, &mut ids, &[p2.id, s2.id]);
            (t, p1)
        };
        let ramp_json = || serde_json::to_value(keys()).expect("serializes");
        let (plain, p1) = build(false);
        out.push(case(
            "a speed ramp is carried to the sound",
            plain.clone(),
            json!({"kind": "set_speed_ramp", "clip_id": p1.id, "keys": ramp_json()}),
        ));
        let mut c = case(
            "a speed ramp is a length change: ripple closes both lanes by it",
            plain.clone(),
            json!({"kind": "set_speed_ramp", "clip_id": p1.id, "keys": ramp_json()}),
        );
        c.ripple = true;
        out.push(c);
        let mut c = case(
            "a speed ramp with the links off ramps the named clip alone",
            plain,
            json!({"kind": "set_speed_ramp", "clip_id": p1.id, "keys": ramp_json()}),
        );
        c.links = false;
        out.push(c);
        let (ramped, p1) = build(true);
        let mut c = case(
            "clearing a speed ramp clears the pair and ripple follows",
            ramped.clone(),
            json!({"kind": "set_speed_ramp", "clip_id": p1.id, "keys": []}),
        );
        c.ripple = true;
        out.push(c);
        out.push(case(
            "a constant speed replaces the ramp on the pair",
            ramped.clone(),
            json!({"kind": "set_speed", "clip_id": p1.id, "speed": 2.0}),
        ));
        // The GUI's left-edge trim: a new in-point (2.0 source seconds in) and the start moved by what that plays for.
        let head = round3(p1.local_at_along(2.0));
        out.push(case(
            "a left-edge trim of a ramped pair takes the ramp along with the footage",
            ramped.clone(),
            json!({"kind": "trim", "clip_id": p1.id, "source_in": 12.0, "timeline_start": round3(p1.timeline_start + head)}),
        ));
        out.push(case(
            "a right-edge trim of a ramped pair leaves the ramp where it is",
            ramped.clone(),
            json!({"kind": "trim", "clip_id": p1.id, "source_out": 14.5}),
        ));
        out.push(case(
            "a split of a ramped pair rebases the right halves",
            ramped.clone(),
            json!({"kind": "split_at", "clip_id": p1.id, "at": round3(p1.timeline_start + 3.0)}),
        ));
        out.push(case(
            "a split inside the held stretch keeps holding in the right halves",
            ramped.clone(),
            json!({"kind": "split_at", "clip_id": p1.id, "at": round3(p1.timeline_start + 5.5)}),
        ));
        out.push(case(
            "a cut range through a ramped pair takes the span the ramp plays it for",
            ramped.clone(),
            json!({"kind": "cut_clip_range", "clip_id": p1.id, "from": 11.0, "to": 12.5}),
        ));
        out.push(case(
            "split and remove the left of a ramped pair",
            ramped.clone(),
            json!({"kind": "split_remove", "clip_id": p1.id, "at": round3(p1.timeline_start + 2.5), "side": "left"}),
        ));
        let mut c = case(
            "a ripple trim of a ramped pair's tail closes both lanes",
            ramped,
            json!({"kind": "trim", "clip_id": p1.id, "source_out": 13.0}),
        );
        c.ripple = true;
        out.push(c);
    }
    out
}

// ---- range edits: cut every track, lift, extract, delete a gap --------------------------

/// How many random range-edit cases are written after the hand-made ones. The range edits (the hand-made
/// ones and these) come after the 115 cases of the linked-clip ops, which are exactly what they were
/// before range edits existed.
const RANGE_RANDOM_CASES: usize = 90;

/// Two pairs side by side — V1's `c1` (source 0..10 at 0) and `c2` (source 20..26 at 12), each with its
/// sound on A1, linked — with 2 s of nothing between them on both lanes.
fn range_pairs() -> (Timeline, Ids, [Uuid; 4]) {
    let mut ids = Ids::new();
    let (c1, c2) = (ids.clip(AV, 0.0, 10.0, 0.0), ids.clip(AV, 20.0, 26.0, 12.0));
    let (a1, a2) = (ids.clip(AV, 0.0, 10.0, 0.0), ids.clip(AV, 20.0, 26.0, 12.0));
    let mut t = timeline(vec![
        lane(StreamKind::Video, "V1", 0, vec![c1.clone(), c2.clone()]),
        lane(StreamKind::Audio, "A1", 1, vec![a1.clone(), a2.clone()]),
    ]);
    link(&mut t, &mut ids, &[c1.id, a1.id]);
    link(&mut t, &mut ids, &[c2.id, a2.id]);
    (t, ids, [c1.id, c2.id, a1.id, a2.id])
}

fn with_flags(mut c: Case, ripple: bool, links: bool) -> Case {
    c.ripple = ripple;
    c.links = links;
    c
}

fn range_cases() -> Vec<Case> {
    let mut out = Vec::new();
    let (t, _, _) = range_pairs();
    let (v1, a1) = (t.tracks[0].id, t.tracks[1].id);

    // Cut every track.
    out.push(case(
        "cut every track at a time inside both pairs' first shot",
        t.clone(),
        json!({"kind": "split_all_tracks", "at": 4.0}),
    ));
    out.push(with_flags(
        case(
            "cut every track shifts nothing under ripple",
            t.clone(),
            json!({"kind": "split_all_tracks", "at": 4.0}),
        ),
        true,
        true,
    ));
    out.push(case(
        "cut every track naming only the picture's track cuts the linked sound too",
        t.clone(),
        json!({"kind": "split_all_tracks", "at": 4.0, "tracks": [v1]}),
    ));
    out.push(with_flags(
        case(
            "cut every track naming only the sound's track with the links off cuts that track alone",
            t.clone(),
            json!({"kind": "split_all_tracks", "at": 4.0, "tracks": [a1]}),
        ),
        false,
        false,
    ));
    out.push(case(
        "cut every track on a cut that is already there is refused",
        t.clone(),
        json!({"kind": "split_all_tracks", "at": 10.0}),
    ));
    out.push(case(
        "cut every track where no clip is is refused",
        t.clone(),
        json!({"kind": "split_all_tracks", "at": 11.0}),
    ));
    out.push(case(
        "cut every track naming a track that is not there is refused",
        t.clone(),
        json!({"kind": "split_all_tracks", "at": 4.0, "tracks": [uid(0xDEAD)]}),
    ));
    out.push(case(
        "cut every track with an empty list of tracks is refused",
        t.clone(),
        json!({"kind": "split_all_tracks", "at": 4.0, "tracks": []}),
    ));
    {
        let mut locked = t.clone();
        locked.tracks[1].locked = true;
        out.push(case(
            "cut every track refuses a clip whose linked sound is on a locked track",
            locked.clone(),
            json!({"kind": "split_all_tracks", "at": 4.0}),
        ));
        out.push(with_flags(
            case(
                "cut every track with the links off cuts the picture and leaves the locked sound",
                locked.clone(),
                json!({"kind": "split_all_tracks", "at": 4.0}),
            ),
            false,
            false,
        ));
        out.push(case(
            "cut every track naming a locked track is refused",
            locked,
            json!({"kind": "split_all_tracks", "at": 4.0, "tracks": [a1]}),
        ));
    }
    {
        // A locked track of unlinked footage under the time is left alone and reported.
        let mut ids = Ids::new();
        ids.next = 0x3000;
        let mut locked = t.clone();
        locked
            .tracks
            .push(lane(StreamKind::Video, "V2", 2, vec![ids.clip(VID, 0.0, 12.0, 0.0)]));
        locked.tracks[2].locked = true;
        out.push(case(
            "cut every track reports the locked track it left alone",
            locked,
            json!({"kind": "split_all_tracks", "at": 4.0}),
        ));
    }

    // Lift and extract.
    for ripple in [false, true] {
        let on = if ripple { "on" } else { "off" };
        out.push(with_flags(
            case(
                &format!("lift leaves the gap whatever ripple says (ripple {on})"),
                t.clone(),
                json!({"kind": "lift_range", "from": 3.0, "to": 7.0}),
            ),
            ripple,
            true,
        ));
        out.push(with_flags(
            case(
                &format!("extract closes the gap once whatever ripple says (ripple {on})"),
                t.clone(),
                json!({"kind": "extract_range", "from": 3.0, "to": 7.0}),
            ),
            ripple,
            true,
        ));
    }
    out.push(case(
        "extract naming only the picture's track cuts and moves the linked sound",
        t.clone(),
        json!({"kind": "extract_range", "from": 3.0, "to": 7.0, "tracks": [v1]}),
    ));
    out.push(with_flags(
        case(
            "extract naming one track with the links off leaves the other track alone",
            t.clone(),
            json!({"kind": "extract_range", "from": 3.0, "to": 7.0, "tracks": [v1]}),
        ),
        false,
        false,
    ));
    out.push(case(
        "lift across a cut removes the clip inside and trims the ones it reaches",
        t.clone(),
        json!({"kind": "lift_range", "from": 8.0, "to": 14.0}),
    ));
    out.push(case(
        "extract a range that swallows a whole pair removes both and closes up",
        t.clone(),
        json!({"kind": "extract_range", "from": -2.0, "to": 11.0}),
    ));
    out.push(case(
        "lift where nothing is is refused",
        t.clone(),
        json!({"kind": "lift_range", "from": 10.5, "to": 11.5}),
    ));
    out.push(case(
        "extract of an empty stretch with something after it closes it up",
        t.clone(),
        json!({"kind": "extract_range", "from": 10.0, "to": 12.0}),
    ));
    out.push(case(
        "extract of an empty stretch with nothing after it is refused",
        t.clone(),
        json!({"kind": "extract_range", "from": 30.0, "to": 40.0}),
    ));
    out.push(case(
        "an empty range is refused",
        t.clone(),
        json!({"kind": "lift_range", "from": 5.0, "to": 5.0}),
    ));
    out.push(case(
        "a reversed range is refused",
        t.clone(),
        json!({"kind": "extract_range", "from": 7.0, "to": 3.0}),
    ));
    out.push(case(
        "a range before the start of the timeline is refused",
        t.clone(),
        json!({"kind": "lift_range", "from": -5.0, "to": -1.0}),
    ));
    {
        let mut locked = t.clone();
        locked.tracks[1].locked = true;
        for (name, kind) in [
            ("lift refuses a range that reaches a locked linked sound", "lift_range"),
            ("extract refuses a range that reaches a locked linked sound", "extract_range"),
        ] {
            out.push(case(name, locked.clone(), json!({"kind": kind, "from": 3.0, "to": 7.0})));
        }
        out.push(with_flags(
            case(
                "lift with the links off cuts the picture and leaves the locked sound",
                locked.clone(),
                json!({"kind": "lift_range", "from": 3.0, "to": 7.0}),
            ),
            false,
            false,
        ));
        out.push(case(
            "lift of a range that misses the locked sound's clips only is not refused",
            locked,
            json!({"kind": "lift_range", "from": 10.5, "to": 11.5}),
        ));
    }
    {
        // V2 holds an unlinked, silent clip across the range: every unlocked track is cut, V2 included.
        let mut ids = Ids::new();
        ids.next = 0x3000;
        let mut three = t.clone();
        three
            .tracks
            .push(lane(StreamKind::Video, "V2", 2, vec![ids.clip(VID, 0.0, 9.0, 2.0)]));
        out.push(case(
            "extract takes an unlinked clip on a third track along with the rest",
            three.clone(),
            json!({"kind": "extract_range", "from": 3.0, "to": 7.0}),
        ));
        let v2 = three.tracks[2].id;
        out.push(case(
            "extract naming only V2 leaves the linked pairs where they are",
            three,
            json!({"kind": "extract_range", "from": 3.0, "to": 7.0, "tracks": [v2]}),
        ));
    }
    {
        // The sound leads its picture by two seconds (a J-cut): cut and moved in step.
        let mut ids = Ids::new();
        let (x, s) = (ids.clip(AV, 2.0, 12.0, 2.0), ids.clip(AV, 0.0, 12.0, 0.0));
        let (x2, s2) = (ids.clip(AV, 20.0, 24.0, 12.0), ids.clip(AV, 20.0, 26.0, 12.0));
        let mut j = timeline(vec![
            lane(StreamKind::Video, "V1", 0, vec![x.clone(), x2.clone()]),
            lane(StreamKind::Audio, "A1", 1, vec![s.clone(), s2.clone()]),
        ]);
        link(&mut j, &mut ids, &[x.id, s.id]);
        link(&mut j, &mut ids, &[x2.id, s2.id]);
        out.push(case(
            "extract through a J-cut pair keeps picture and sound in step",
            j.clone(),
            json!({"kind": "extract_range", "from": 5.0, "to": 7.0}),
        ));
        out.push(case(
            "lift through a J-cut pair keeps picture and sound in step",
            j.clone(),
            json!({"kind": "lift_range", "from": 5.0, "to": 7.0}),
        ));
        out.push(case(
            "cut every track through a J-cut pair cuts both at the same time",
            j,
            json!({"kind": "split_all_tracks", "at": 6.0}),
        ));
    }
    {
        // Music sits on A1 where the second sound would come to rest.
        let (mut blocked, mut ids, _) = range_pairs();
        ids.next = 0x2000;
        blocked.tracks[1].clips.insert(1, ids.clip(MUS, 0.0, 1.0, 10.5));
        out.push(case(
            "extract that would land a sound on an unlinked clip is refused naming the lane",
            blocked.clone(),
            json!({"kind": "extract_range", "from": 3.0, "to": 7.0, "tracks": [blocked.tracks[0].id]}),
        ));
        out.push(case(
            "lift leaves everything where it is, so nothing lands on anything",
            blocked,
            json!({"kind": "lift_range", "from": 3.0, "to": 7.0, "tracks": [v1]}),
        ));
    }
    {
        // A pair that plays backwards and a ramped pair: the new edges keep their footage.
        let keys = || {
            vec![
                SpeedKey::new(0.0, 1.0),
                SpeedKey::new(2.0, 0.5),
                SpeedKey {
                    time: 5.0,
                    speed: 0.5,
                    easing: crate::model::RampEasing::Hold,
                },
                SpeedKey::new(6.0, 1.0),
            ]
        };
        let mut ids = Ids::new();
        let (mut p1, mut s1) = (ids.clip(AV, 10.0, 16.0, 1.0), ids.clip(AV, 10.0, 16.0, 1.0));
        (p1.speed_ramp, s1.speed_ramp) = (keys(), keys());
        let next = round3(p1.timeline_end());
        let (mut p2, mut s2) = (ids.clip(AV, 30.0, 34.0, next), ids.clip(AV, 30.0, 34.0, next));
        (p2.speed, s2.speed) = (-1.0, -1.0);
        let mut t = timeline(vec![
            lane(StreamKind::Video, "V1", 0, vec![p1.clone(), p2.clone()]),
            lane(StreamKind::Audio, "A1", 1, vec![s1.clone(), s2.clone()]),
        ]);
        link(&mut t, &mut ids, &[p1.id, s1.id]);
        link(&mut t, &mut ids, &[p2.id, s2.id]);
        let (from, to) = (round3(p1.timeline_start + 2.5), round3(next + 1.0));
        out.push(case(
            "lift through a ramped pair and a reversed pair keeps every frame on its footage",
            t.clone(),
            json!({"kind": "lift_range", "from": from, "to": to}),
        ));
        out.push(case(
            "extract through a ramped pair and a reversed pair keeps every frame on its footage",
            t.clone(),
            json!({"kind": "extract_range", "from": from, "to": to}),
        ));
        out.push(case(
            "cut every track inside a ramped pair rebases the right halves",
            t,
            json!({"kind": "split_all_tracks", "at": round3(p1.timeline_start + 3.0)}),
        ));
    }

    // Delete a gap.
    out.push(case(
        "delete a gap carries the linked sound through the sync lock",
        t.clone(),
        json!({"kind": "ripple_delete_gap", "track_id": v1, "at": 11.0}),
    ));
    out.push(with_flags(
        case(
            "delete a gap ignores ripple mode",
            t.clone(),
            json!({"kind": "ripple_delete_gap", "track_id": v1, "at": 10.0}),
        ),
        true,
        true,
    ));
    out.push(with_flags(
        case(
            "delete a gap with the links off moves the named track alone",
            t.clone(),
            json!({"kind": "ripple_delete_gap", "track_id": v1, "at": 11.0}),
        ),
        false,
        false,
    ));
    out.push(case(
        "delete a gap on the sound's track carries the picture",
        t.clone(),
        json!({"kind": "ripple_delete_gap", "track_id": a1, "at": 12.0}),
    ));
    out.push(case(
        "delete a gap at a time inside a clip is refused",
        t.clone(),
        json!({"kind": "ripple_delete_gap", "track_id": v1, "at": 5.0}),
    ));
    out.push(case(
        "delete a gap with nothing after it is refused",
        t.clone(),
        json!({"kind": "ripple_delete_gap", "track_id": v1, "at": 40.0}),
    ));
    out.push(case(
        "delete a gap on a track that is not there is refused",
        t.clone(),
        json!({"kind": "ripple_delete_gap", "track_id": uid(0xDEAD), "at": 11.0}),
    ));
    {
        let mut locked = t.clone();
        locked.tracks[0].locked = true;
        out.push(case(
            "delete a gap on a locked track is refused",
            locked,
            json!({"kind": "ripple_delete_gap", "track_id": v1, "at": 11.0}),
        ));
        let mut locked = t.clone();
        locked.tracks[1].locked = true;
        out.push(case(
            "delete a gap whose linked sound is on a locked track is refused",
            locked,
            json!({"kind": "ripple_delete_gap", "track_id": v1, "at": 11.0}),
        ));
    }
    {
        let mut ids = Ids::new();
        ids.next = 0x2000;
        let mut touching = t.clone();
        touching.tracks[0].clips[1].timeline_start = 10.0;
        touching.tracks[1].clips[1].timeline_start = 10.0;
        out.push(case(
            "delete a gap between clips that touch is refused",
            touching,
            json!({"kind": "ripple_delete_gap", "track_id": v1, "at": 10.0}),
        ));
        let mut blocked = t.clone();
        blocked.tracks[1].clips.push(ids.clip(MUS, 0.0, 1.0, 10.2));
        blocked.tracks[1]
            .clips
            .sort_by(|a, b| a.timeline_start.total_cmp(&b.timeline_start));
        out.push(case(
            "delete a gap that would push a sound onto an unlinked clip is refused",
            blocked,
            json!({"kind": "ripple_delete_gap", "track_id": v1, "at": 11.0}),
        ));
        let mut head = t.clone();
        for track in &mut head.tracks {
            for clip in &mut track.clips {
                clip.timeline_start += 3.0;
            }
        }
        out.push(case(
            "delete a gap at the head of the tracks closes to zero",
            head,
            json!({"kind": "ripple_delete_gap", "track_id": v1, "at": 1.0}),
        ));
    }

    // No slivers: a range that would leave a remainder shorter than a frame (33.3 ms at the corpus's
    // 30 fps) is refused, with the range that works.
    out.push(case(
        "lift that would leave a 20 ms head is refused and says where to start",
        t.clone(),
        json!({"kind": "lift_range", "from": 0.02, "to": 5.0}),
    ));
    out.push(case(
        "lift from where it said to start goes through",
        t.clone(),
        json!({"kind": "lift_range", "from": 0.0, "to": 5.0}),
    ));
    out.push(case(
        "extract that would leave a 20 ms tail is refused and says where to end",
        t.clone(),
        json!({"kind": "extract_range", "from": 5.0, "to": 9.98}),
    ));
    out.push(case(
        "lift that would leave a sliver at both ends says where to start and end",
        t.clone(),
        json!({"kind": "lift_range", "from": 0.02, "to": 9.99}),
    ));
    out.push(case(
        "lift keeps a head of a frame and more, so a frame-accurate range goes through",
        t.clone(),
        json!({"kind": "lift_range", "from": 0.034, "to": 5.0}),
    ));
    out.push(case(
        "cut every track at a time that leaves a sliver half is refused",
        t.clone(),
        json!({"kind": "split_all_tracks", "at": 0.02}),
    ));
    {
        // The picture is cut at 5; its sound ends 10 ms after that and is left whole.
        let mut ids = Ids::new();
        ids.next = 0x3000;
        let mut short = t.clone();
        short.tracks[1].clips[0].source_out = 5.01;
        out.push(case(
            "cut every track leaves a partner whole when a half of it would be a sliver",
            short,
            json!({"kind": "split_all_tracks", "at": 5.0}),
        ));
        let mut two = t.clone();
        two.tracks
            .push(lane(StreamKind::Video, "V2", 2, vec![ids.clip(VID, 0.0, 5.01, 0.0)]));
        out.push(case(
            "cut every track reports the unlinked clip it left whole",
            two,
            json!({"kind": "split_all_tracks", "at": 5.0}),
        ));
    }
    {
        // The sound leads its picture by two seconds; the range starts 10 ms into the picture and so leaves a
        // sliver of it, and of the other lane.
        let mut ids = Ids::new();
        let (x, s) = (ids.clip(AV, 5.0, 15.0, 5.0), ids.clip(AV, 3.0, 15.0, 3.0));
        let v2 = ids.clip(VID, 0.0, 20.0, 0.0);
        let mut j = timeline(vec![
            lane(StreamKind::Video, "V1", 0, vec![x.clone()]),
            lane(StreamKind::Audio, "A1", 1, vec![s.clone()]),
            lane(StreamKind::Video, "V2", 2, vec![v2]),
        ]);
        link(&mut j, &mut ids, &[x.id, s.id]);
        let (v1, v2) = (j.tracks[0].id, j.tracks[2].id);
        out.push(case(
            "extract that leaves a sliver of a picture is refused whatever its sound does",
            j.clone(),
            json!({"kind": "extract_range", "from": 5.01, "to": 9.0, "tracks": [v1]}),
        ));
        out.push(case(
            "lift that leaves a sliver on one lane is refused until that lane is left out",
            j.clone(),
            json!({"kind": "lift_range", "from": 5.01, "to": 9.0}),
        ));
        out.push(case(
            "lift of a lane that has no sliver goes through",
            j,
            json!({"kind": "lift_range", "from": 5.01, "to": 9.0, "tracks": [v2]}),
        ));
    }
    {
        // A cascade: V1 starts 10 ms before the range, V2 a little over a frame before it. The range to ask
        // for is the one that starts where V2 does.
        let mut ids = Ids::new();
        let (a, b) = (ids.clip(AV, 0.0, 10.0, 4.99), ids.clip(VID, 0.0, 10.0, 4.96));
        let c = timeline(vec![
            lane(StreamKind::Video, "V1", 0, vec![a]),
            lane(StreamKind::Video, "V2", 1, vec![b]),
        ]);
        out.push(case(
            "lift names the first sliver and the range that clears them all",
            c.clone(),
            json!({"kind": "lift_range", "from": 5.0, "to": 8.0}),
        ));
        out.push(case(
            "lift from the range that clears them all goes through",
            c,
            json!({"kind": "lift_range", "from": 4.96, "to": 8.0}),
        ));
    }
    {
        // Two shots, each linked to its sound; the first sound runs 10 ms past its picture.
        let mut ids = Ids::new();
        let (p1, p2) = (ids.clip(AV, 0.0, 10.0, 0.0), ids.clip(AV, 10.0, 30.0, 10.0));
        let (s1, s2) = (ids.clip(AV, 0.0, 10.01, 0.0), ids.clip(AV, 10.01, 30.0, 10.01));
        let mut o = timeline(vec![
            lane(StreamKind::Video, "V1", 0, vec![p1.clone(), p2.clone()]),
            lane(StreamKind::Audio, "A1", 1, vec![s1.clone(), s2.clone()]),
        ]);
        link(&mut o, &mut ids, &[p1.id, s1.id]);
        link(&mut o, &mut ids, &[p2.id, s2.id]);
        let named = o.tracks[0].id;
        out.push(case(
            "extract 20 ms into a shot whose sound starts 10 ms later is a sliver of both and says to start at the cut",
            o.clone(),
            json!({"kind": "extract_range", "from": 10.02, "to": 15.0, "tracks": [named]}),
        ));
        out.push(case(
            "extract at the cut lets a sound 10 ms past its picture overlap the linked sound it lands on",
            o.clone(),
            json!({"kind": "extract_range", "from": 10.0, "to": 15.0, "tracks": [named]}),
        ));
        let mut unlinked = o;
        unlinked.tracks[1].clips[0].link_id = None;
        unlinked.tracks[0].clips[0].link_id = None;
        out.push(case(
            "extract at the cut refuses the same overlap with a clip that is linked to nothing",
            unlinked,
            json!({"kind": "extract_range", "from": 10.0, "to": 15.0, "tracks": [named]}),
        ));
    }

    // A partner may not run further into a clip it is not linked to, even where it already overlapped.
    {
        let mut ids = Ids::new();
        let (p1, p2) = (ids.clip(AV, 0.21, 3.645, 0.21), ids.clip(AV, 4.096, 7.993, 4.096));
        let (s1, s2) = (ids.clip(AV, 0.0, 4.001, 0.0), ids.clip(AV, 3.912, 8.163, 3.912));
        let mut o = timeline(vec![
            lane(StreamKind::Video, "V1", 0, vec![p1.clone(), p2.clone()]),
            lane(StreamKind::Audio, "A1", 1, vec![s1.clone(), s2.clone()]),
        ]);
        link(&mut o, &mut ids, &[p1.id, s1.id]);
        link(&mut o, &mut ids, &[p2.id, s2.id]);
        let named = o.tracks[0].id;
        out.push(case(
            "extract that would grow an overlap its sound already had is refused",
            o.clone(),
            json!({"kind": "extract_range", "from": 3.761, "to": 6.725, "tracks": [named]}),
        ));
        out.push(case(
            "lift of the same range only shrinks that overlap",
            o.clone(),
            json!({"kind": "lift_range", "from": 3.761, "to": 6.725, "tracks": [named]}),
        ));
        out.push(case(
            "extract elsewhere leaves the overlap as it was",
            o,
            json!({"kind": "extract_range", "from": 7.0, "to": 7.5, "tracks": [named]}),
        ));
    }

    // A sound that leads its picture is carried with it, never trimmed itself, whichever op closes the stretch:
    // an unlinked clip in its way refuses, the linked sound of the shot before is trimmed back by the sync lock.
    {
        let build = |first: &str| {
            let mut ids = Ids::new();
            let (c1, c2) = (ids.clip(AV, 0.0, 7.0, 0.0), ids.clip(AV, 10.0, 15.0, 10.0));
            let (a1, a2) = (ids.clip(AV, 0.0, 7.0, 0.0), ids.clip(AV, 8.0, 15.0, 8.0));
            let sounds = if first == "gone" {
                vec![a2.clone()]
            } else {
                vec![a1.clone(), a2.clone()]
            };
            let mut t = timeline(vec![
                lane(StreamKind::Video, "V1", 0, vec![c1.clone(), c2.clone()]),
                lane(StreamKind::Audio, "A1", 1, sounds),
            ]);
            link(&mut t, &mut ids, &[c2.id, a2.id]);
            if first == "linked" {
                link(&mut t, &mut ids, &[c1.id, a1.id]);
            }
            t
        };
        let (blocked, linked, free) = (build("unlinked"), build("linked"), build("gone"));
        let named = blocked.tracks[0].id;
        out.push(case(
            "extract of an empty stretch leaves a leading sound whole and is refused where the gap delete is",
            blocked.clone(),
            json!({"kind": "extract_range", "from": 7.0, "to": 10.0, "tracks": [named]}),
        ));
        out.push(case(
            "delete a gap refuses the same case in the same words",
            blocked,
            json!({"kind": "ripple_delete_gap", "track_id": named, "at": 8.5}),
        ));
        out.push(case(
            "extract of an empty stretch trims the linked sound of the shot before back and reports it",
            linked.clone(),
            json!({"kind": "extract_range", "from": 7.0, "to": 10.0, "tracks": [named]}),
        ));
        out.push(case(
            "delete a gap trims the linked sound of the shot before back and reports it",
            linked,
            json!({"kind": "ripple_delete_gap", "track_id": named, "at": 8.5}),
        ));
        out.push(case(
            "extract of an empty stretch carries a leading sound up with its picture",
            free.clone(),
            json!({"kind": "extract_range", "from": 7.0, "to": 10.0, "tracks": [named]}),
        ));
        out.push(case(
            "delete a gap carries a leading sound the same way",
            free,
            json!({"kind": "ripple_delete_gap", "track_id": named, "at": 8.5}),
        ));
    }

    // A refusal names the same lane every time, whatever order the tracks and the groups are in.
    for (names, what) in [(["A1", "A2"], "in order"), (["A2", "A1"], "against the order of the groups")] {
        // Two shots, each linked to a sound on a lane of its own; both sounds' lanes are locked: the first
        // group's lane (A1) is named whichever track comes first.
        let mut ids = Ids::new();
        let (c1, c2) = (ids.clip(AV, 0.0, 10.0, 0.0), ids.clip(AV, 10.0, 20.0, 10.0));
        let sound = |name: &str, ids: &mut Ids| {
            let start = if name == "A1" { 0.0 } else { 10.0 };
            ids.clip(AV, start, start + 10.0, start)
        };
        let sounds: Vec<(&str, Clip)> = names.iter().map(|n| (*n, sound(n, &mut ids))).collect();
        let mut lanes = vec![lane(StreamKind::Video, "V1", 0, vec![c1.clone(), c2.clone()])];
        for (i, (name, snd)) in sounds.iter().enumerate() {
            lanes.push(lane(StreamKind::Audio, name, 1 + i as u128, vec![snd.clone()]));
        }
        let mut t = timeline(lanes);
        let of = |name: &str| sounds.iter().find(|(n, _)| *n == name).map(|(_, s)| s.id).expect("a sound");
        link(&mut t, &mut ids, &[c1.id, of("A1")]);
        link(&mut t, &mut ids, &[c2.id, of("A2")]);
        let named = t.tracks[0].id;
        for track in t.tracks.iter_mut().skip(1) {
            track.locked = true;
        }
        out.push(case(
            &format!("two locked sounds on two lanes: the first group's lane is named ({what})"),
            t,
            json!({"kind": "extract_range", "from": 5.0, "to": 15.0, "tracks": [named]}),
        ));

        // One shot after a gap, its sound on each of two lanes, music where the sounds would land once the gap
        // is closed: both lanes refuse, and the first in track order is named.
        let mut ids = Ids::new();
        let (c1, c2) = (ids.clip(AV, 0.0, 5.0, 0.0), ids.clip(AV, 10.0, 20.0, 10.0));
        let mut lanes = vec![lane(StreamKind::Video, "V1", 0, vec![c1, c2.clone()])];
        let mut group = vec![c2.id];
        for (i, name) in names.iter().enumerate() {
            let (music, snd) = (ids.clip(MUS, 0.0, 1.0, 6.0), ids.clip(AV, 10.0, 20.0, 10.0));
            group.push(snd.id);
            lanes.push(lane(StreamKind::Audio, name, 1 + i as u128, vec![music, snd]));
        }
        let mut t = timeline(lanes);
        link(&mut t, &mut ids, &group);
        let named = t.tracks[0].id;
        out.push(case(
            &format!("two sounds that would each land on music: the first lane in track order is named ({what})"),
            t,
            json!({"kind": "extract_range", "from": 5.0, "to": 10.0, "tracks": [named]}),
        ));
    }

    // Delete a gap at a time before the start of the timeline.
    out.push(case(
        "delete a gap at a time before the start of the timeline is refused",
        t,
        json!({"kind": "ripple_delete_gap", "track_id": v1, "at": -1.0}),
    ));
    out
}

/// A range edit chosen and aimed from `t`, the way the random cases are (`which` picks the kind).
fn random_range_op(rng: &mut Rng, t: &Timeline, which: usize) -> Value {
    let c = pick(rng, t);
    let named = t.tracks[rng.below(t.tracks.len())].id;
    let tracks = if rng.below(3) == 0 { json!([named]) } else { Value::Null };
    let from = round3(c.timeline_start + (rng.unit() - 0.2) * c.duration());
    let to = round3(from + 0.1 + rng.unit() * 6.0);
    // Half the time one end is aimed at the edge of a clip, a few milliseconds off: where a range leaves a sliver.
    let (from, to) = if rng.below(2) == 0 {
        let edge = if rng.below(2) == 0 {
            c.timeline_start
        } else {
            c.timeline_end()
        };
        let near = round3(edge + (rng.unit() - 0.5) * 0.08);
        let length = 0.1 + rng.unit() * 6.0;
        if rng.below(2) == 0 {
            (near, round3(near + length))
        } else {
            (round3(near - length).max(0.0), near)
        }
    } else {
        (from, to)
    };
    match which % 4 {
        0 => json!({"kind": "split_all_tracks", "at": from, "tracks": tracks}),
        1 => json!({"kind": "lift_range", "from": from, "to": to, "tracks": tracks}),
        2 => json!({"kind": "extract_range", "from": from, "to": to, "tracks": tracks}),
        _ => {
            // The first gap of a lane: the head, which every random cut has (a shot never starts at 0).
            let track = &t.tracks[rng.below(t.tracks.len())];
            let first = track.clips.iter().map(|c| c.timeline_start).fold(f64::INFINITY, f64::min);
            json!({"kind": "ripple_delete_gap", "track_id": track.id, "at": round3(first * rng.unit())})
        }
    }
}

fn range_random_cases() -> Vec<Case> {
    let mut out = Vec::new();
    let mut seed = 1000u64;
    while out.len() < RANGE_RANDOM_CASES {
        seed += 1;
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut ids = Ids::new();
        let (kind, before) = match seed % 3 {
            0 => ("mirrored", mirrored(&mut rng, &mut ids, false)),
            1 => ("a titled cut", mirrored(&mut rng, &mut ids, true)),
            _ => ("a J/L-cut", jl(&mut rng, &mut ids)),
        };
        let op = random_range_op(&mut rng, &before, seed as usize);
        let ripple = rng.below(2) == 0;
        let links = !seed.is_multiple_of(7);
        out.push(Case {
            name: format!("{} on {kind} (seed {seed})", op["kind"].as_str().expect("a kind")),
            ripple,
            links,
            before,
            op,
        });
    }
    out
}

// ---- putting a cut range back ------------------------------------------------------

/// `before` with `cuts` made in it the way the transcript makes them (`cut_clip_range`, linked clips with it), the
/// pieces the cuts made given fixed ids so the file does not move between runs. A cut after the first names a clip
/// that is still there: the piece before an earlier cut keeps its clip's id.
fn cut_by(before: &Timeline, cuts: &[(Uuid, f64, f64)]) -> Timeline {
    let project = Project::open_in_memory().expect("a project");
    for a in assets() {
        project.insert_asset(&a).expect("an asset");
    }
    project.save_timeline(before).expect("a timeline");
    for (clip, from, to) in cuts {
        // The clip the span is in now: an earlier cut may have left it in the piece after it.
        let now = project.timeline().expect("a timeline");
        let (lane, asset) = before
            .tracks
            .iter()
            .enumerate()
            .find_map(|(i, tr)| tr.clips.iter().find(|c| c.id == *clip).map(|c| (i, c.asset_id)))
            .expect("a clip of the timeline");
        let holder = now.tracks[lane]
            .clips
            .iter()
            .find(|c| c.asset_id == asset && c.source_in <= *from && *to <= c.source_out)
            .map_or(*clip, |c| c.id);
        project.cut_clip_range(holder, *from, *to).expect("a cut");
    }
    let mut t = project.timeline().expect("a timeline");
    let known: HashSet<Uuid> = before.tracks.iter().flat_map(|tr| tr.clips.iter().map(|c| c.id)).collect();
    let known_groups: HashSet<Uuid> = before
        .tracks
        .iter()
        .flat_map(|tr| tr.clips.iter().filter_map(|c| c.link_id))
        .collect();
    let (mut clips, mut groups) = (0x7000u128, HashMap::new());
    for track in &mut t.tracks {
        for c in &mut track.clips {
            if !known.contains(&c.id) {
                clips += 1;
                c.id = uid(clips);
            }
            if let Some(g) = c.link_id.filter(|g| !known_groups.contains(g)) {
                let n = groups.len() as u128;
                c.link_id = Some(*groups.entry(g).or_insert_with(|| uid(0x8001 + n)));
            }
        }
    }
    t
}

fn restore_op(asset: u128, from: f64, to: f64) -> Value {
    json!({"kind": "restore_source_range", "asset_id": uid(asset), "from": from, "to": to})
}

/// [`restore_op`] naming the track the cut was made on: lane `lane` of the case's timeline (0 is V1, 1 is A1).
fn restore_op_on(asset: u128, from: f64, to: f64, lane: u128) -> Value {
    let mut op = restore_op(asset, from, to);
    op["track_id"] = json!(uid(0x10 + lane));
    op
}

/// Two shots of the `AV` asset on V1, each with its sound on A1 (linked), and a music bed on A2 that is linked to
/// nothing: `[c1 source 5..15 at 1, c2 source 30..38 at 12]`.
fn restore_base() -> (Timeline, Ids, [Uuid; 4]) {
    let mut ids = Ids::new();
    let (c1, c2) = (ids.clip(AV, 5.0, 15.0, 1.0), ids.clip(AV, 30.0, 38.0, 12.0));
    let (a1, a2) = (ids.clip(AV, 5.0, 15.0, 1.0), ids.clip(AV, 30.0, 38.0, 12.0));
    let bed = ids.clip(MUS, 0.0, 30.0, 0.0);
    let mut t = timeline(vec![
        lane(StreamKind::Video, "V1", 0, vec![c1.clone(), c2.clone()]),
        lane(StreamKind::Audio, "A1", 1, vec![a1.clone(), a2.clone()]),
        lane(StreamKind::Audio, "A2", 2, vec![bed]),
    ]);
    link(&mut t, &mut ids, &[c1.id, a1.id]);
    link(&mut t, &mut ids, &[c2.id, a2.id]);
    (t, ids, [c1.id, c2.id, a1.id, a2.id])
}

fn restore_cases() -> Vec<Case> {
    let mut out = Vec::new();
    let (base, mut ids, [c1, ..]) = restore_base();
    let cut = |spans: &[(f64, f64)]| cut_by(&base, &spans.iter().map(|(f, t)| (c1, *f, *t)).collect::<Vec<_>>());

    let whole = cut(&[(8.0, 11.0)]);
    out.push(case(
        "restore the whole range of a cut in the middle of a linked shot",
        whole.clone(),
        restore_op(AV, 8.0, 11.0),
    ));
    out.push(with_flags(
        case(
            "restore under ripple mode never ripples",
            whole.clone(),
            restore_op(AV, 8.0, 11.0),
        ),
        true,
        true,
    ));
    out.push(with_flags(
        case(
            "restore with the links off puts back the named track alone",
            whole.clone(),
            restore_op_on(AV, 8.0, 11.0, 0),
        ),
        false,
        false,
    ));
    let larger = cut(&[(8.0, 12.0)]);
    out.push(case(
        "restore the front of a larger cut grows the clip before it",
        larger.clone(),
        restore_op(AV, 8.0, 10.0),
    ));
    out.push(case(
        "restore the back of a larger cut grows the clip after it back",
        larger.clone(),
        restore_op(AV, 10.0, 12.0),
    ));
    out.push(case(
        "restore the middle of a larger cut is refused",
        larger,
        restore_op(AV, 9.0, 11.0),
    ));
    out.push(case(
        "restore the head of a clip that a cut took",
        cut(&[(5.0, 8.0)]),
        restore_op(AV, 5.0, 8.0),
    ));
    out.push(case(
        "restore the tail of a clip that a cut took",
        cut(&[(12.0, 15.0)]),
        restore_op(AV, 12.0, 15.0),
    ));
    out.push(case(
        "restore a range of the second of two cuts in one clip",
        cut(&[(6.0, 8.0), (11.0, 13.0)]),
        restore_op(AV, 6.0, 8.0),
    ));
    out.push(case(
        "restore a range a clip still shows is refused",
        cut(&[(6.0, 8.0), (11.0, 13.0)]),
        restore_op(AV, 8.0, 11.0),
    ));
    out.push(case(
        "restore footage nothing was cut from is refused",
        base.clone(),
        restore_op(AV, 8.0, 11.0),
    ));
    out.push(case(
        "restore footage no clip of is on the timeline is refused",
        whole.clone(),
        restore_op(VID, 8.0, 11.0),
    ));
    out.push(case(
        "restore a range that touches no clip is refused",
        whole.clone(),
        restore_op(AV, 20.0, 22.0),
    ));
    out.push(case(
        "restore an empty range is refused",
        whole.clone(),
        restore_op(AV, 9.0, 9.0),
    ));
    out.push(case(
        "restore a range that ends before it starts is refused",
        whole.clone(),
        restore_op(AV, 11.0, 8.0),
    ));
    {
        let mut t = whole.clone();
        t.tracks[0].locked = true;
        out.push(case("restore on a locked track is refused", t, restore_op(AV, 8.0, 11.0)));
        let mut t = whole.clone();
        t.tracks[1].locked = true;
        out.push(case(
            "restore refuses a linked sound on a locked track",
            t,
            restore_op(AV, 8.0, 11.0),
        ));
    }
    {
        // A third linked track whose clips play in reverse once the cut is made: whichever track the cut is taken to have been
        // made on, that one is what stops it, so the refusal is the same sentence and is given as it is.
        let mut b = base.clone();
        let w = ids.clip(AV, 5.0, 15.0, 1.0);
        let w2 = ids.clip(AV, 30.0, 38.0, 12.0);
        let (first, sound) = (b.tracks[0].clips[0].id, b.tracks[1].clips[0].id);
        let w_id = w.id;
        b.tracks.push(lane(StreamKind::Audio, "A3", 3, vec![w, w2]));
        link(&mut b, &mut ids, &[w_id, first, sound]);
        let mut t = cut_by(&b, &[(first, 8.0, 11.0)]);
        for c in &mut t.tracks[3].clips {
            c.speed = -1.0;
        }
        out.push(case(
            "restore with a linked third track that plays in reverse gives that track's reason whichever track it is taken from",
            t,
            restore_op(AV, 8.0, 11.0),
        ));
    }
    for (what, set) in [
        ("in reverse", (|c: &mut Clip| c.speed = -1.0) as fn(&mut Clip)),
        ("at another speed", |c: &mut Clip| c.speed = 2.0),
    ] {
        let mut b = base.clone();
        for track in &mut b.tracks[..2] {
            set(&mut track.clips[0]);
        }
        let t = cut_by(&b, &[(c1, 8.0, 11.0)]);
        out.push(case(
            &format!("restore a cut in a clip that plays {what} is refused"),
            t,
            restore_op(AV, 8.0, 11.0),
        ));
    }
    {
        let mut b = base.clone();
        for track in &mut b.tracks[..2] {
            let c = track.clips.iter_mut().find(|c| c.timeline_start == 1.0).expect("a clip");
            c.fade_in = 0.5;
            c.fade_out = 0.5;
        }
        out.push(case(
            "restore brings back the fades the cut took off the clip's ends",
            cut_by(&b, &[(c1, 8.0, 11.0)]),
            restore_op(AV, 8.0, 11.0),
        ));
    }
    {
        let mut t = whole.clone();
        let after = t.tracks[0]
            .clips
            .iter_mut()
            .find(|c| c.source_in > 10.0 && c.source_in < 12.0)
            .expect("a piece");
        after.volume = 0.5;
        out.push(case(
            "restore between two pieces that differ is refused",
            t,
            restore_op(AV, 8.0, 11.0),
        ));
    }
    {
        let mut t = whole.clone();
        let after = t.tracks[0]
            .clips
            .iter_mut()
            .find(|c| c.source_in > 10.0 && c.source_in < 12.0)
            .expect("a piece");
        after.fade_in = 0.3;
        out.push(case(
            "restore across a fade at the cut is refused",
            t,
            restore_op(AV, 8.0, 11.0),
        ));
    }
    {
        let mut t = whole.clone();
        let on_a1 = t.tracks[1]
            .clips
            .iter_mut()
            .find(|c| c.source_in > 10.0 && c.source_in < 12.0)
            .expect("a sound piece");
        on_a1.link_id = None;
        out.push(case(
            "restore with a linked sound whose second half lost its link is refused",
            t,
            restore_op(AV, 8.0, 11.0),
        ));
    }
    {
        let mut t = whole.clone();
        let mut x = ids.clip(MUS, 0.0, 1.5, 4.5);
        x.id = ids.id();
        t.tracks[1].clips.push(x);
        out.push(case(
            "restore onto an unlinked clip on a partner's track is refused",
            t,
            restore_op(AV, 8.0, 11.0),
        ));
    }
    {
        let mut b = base.clone();
        b.tracks[0].clips[0].source_out = 60.0;
        b.tracks[1].clips[0].source_out = 60.0;
        b.tracks[0].clips[0].source_in = 50.0;
        b.tracks[1].clips[0].source_in = 50.0;
        b.tracks[0].clips[1].timeline_start = 30.0;
        b.tracks[1].clips[1].timeline_start = 30.0;
        let t = cut_by(&b, &[(c1, 57.0, 60.0)]);
        out.push(case(
            "restore past the end of the footage is refused",
            t.clone(),
            restore_op(AV, 57.0, 61.0),
        ));
        out.push(case("restore up to the end of the footage", t, restore_op(AV, 57.0, 60.0)));
    }
    {
        // The sound was cut at another stretch than the picture: not what this cut was.
        let mut t = whole.clone();
        t.tracks[1]
            .clips
            .iter_mut()
            .find(|c| c.source_in > 10.0 && c.source_in < 12.0)
            .expect("a sound piece")
            .source_in += 0.5;
        out.push(case(
            "restore with a sound cut at another stretch is refused",
            t,
            restore_op(AV, 8.0, 11.0),
        ));
    }
    {
        // The picture's second shot and the sound after it move with the cut, a clip of another asset does not.
        let mut b = base.clone();
        let x = ids.clip(MUS, 2.0, 4.0, 20.0);
        b.tracks[2].clips.push(x);
        let t = cut_by(&b, &[(c1, 8.0, 11.0)]);
        out.push(case(
            "restore moves the linked shots after the cut and leaves the unlinked bed where it was",
            t,
            restore_op(AV, 8.0, 11.0),
        ));
    }
    // ---- the track the cut was named on ----
    {
        // An unlinked clip follows the cut on V1. Named on the sound the cut left it where it was; named on the
        // picture it moved up with everything else: the restore cannot tell, and says so unless it is told.
        let mut b = base.clone();
        let w = ids.clip(VID, 0.0, 2.0, 30.0);
        b.tracks[0].clips.push(w);
        let sound = b.tracks[1].clips[0].id;
        let t = cut_by(&b, &[(sound, 8.0, 11.0)]);
        out.push(case(
            "restore a cut made on the sound asks which track when an unlinked clip follows it on V1",
            t.clone(),
            restore_op(AV, 8.0, 11.0),
        ));
        out.push(case(
            "restore a cut made on the sound, named on the sound, is the cut undone",
            t.clone(),
            restore_op_on(AV, 8.0, 11.0, 1),
        ));
        out.push(case(
            "restore a cut made on the sound, named on the picture, moves the unlinked clip too",
            t,
            restore_op_on(AV, 8.0, 11.0, 0),
        ));
        let t = cut_by(&b, &[(c1, 8.0, 11.0)]);
        out.push(case(
            "restore a cut made on the picture, named on the picture, is the cut undone",
            t,
            restore_op_on(AV, 8.0, 11.0, 0),
        ));
    }
    out.push(case("restore on a track that is not there is refused", whole.clone(), {
        let mut op = restore_op(AV, 8.0, 11.0);
        op["track_id"] = json!(uid(0x99));
        op
    }));
    out.push(case(
        "restore on a track with no clip at the range is refused",
        whole,
        restore_op_on(AV, 8.0, 11.0, 2),
    ));

    // ---- a cut at a clip's edge: the range comes back on the partners of the same footage, and they are reported ----
    {
        // The sound starts a second after the picture and ends with it.
        let mut b = base.clone();
        b.tracks[1].clips[0].source_in = 6.0;
        b.tracks[1].clips[0].timeline_start = 2.0;
        out.push(case(
            "restore the tail cut of a picture whose sound starts later grows the sound at the cut and reports it",
            cut_by(&b, &[(c1, 13.0, 15.0)]),
            restore_op(AV, 13.0, 15.0),
        ));
        out.push(case(
            "restore the head cut of a picture whose sound starts later reports the sound",
            cut_by(&b, &[(c1, 5.0, 7.0)]),
            restore_op(AV, 5.0, 7.0),
        ));
        out.push(case(
            "restore a cut in the middle of a picture whose sound starts later is exact",
            cut_by(&b, &[(c1, 9.0, 11.0)]),
            restore_op(AV, 9.0, 11.0),
        ));
        // The sound ends before the picture.
        let mut b = base.clone();
        b.tracks[1].clips[0].source_out = 13.0;
        out.push(case(
            "restore the tail cut of a picture whose sound ends earlier reports the sound",
            cut_by(&b, &[(c1, 12.0, 15.0)]),
            restore_op(AV, 12.0, 15.0),
        ));
    }
    {
        // A sound that is not in step with the picture, or is of other footage, is refused at an edge and exact inside.
        let mut b = base.clone();
        b.tracks[1].clips[0].source_in = 25.0;
        b.tracks[1].clips[0].source_out = 34.5;
        out.push(case(
            "restore the head cut of a picture whose sound is out of step is refused",
            cut_by(&b, &[(c1, 5.0, 7.0)]),
            restore_op(AV, 5.0, 7.0),
        ));
        out.push(case(
            "restore a cut in the middle of a picture whose sound is out of step is exact",
            cut_by(&b, &[(c1, 9.0, 11.0)]),
            restore_op(AV, 9.0, 11.0),
        ));
        let mut b = base.clone();
        b.tracks[1].clips[0].asset_id = uid(MUS);
        out.push(case(
            "restore the tail cut of a picture whose sound is other footage is refused",
            cut_by(&b, &[(c1, 13.0, 15.0)]),
            restore_op(AV, 13.0, 15.0),
        ));
    }
    {
        // A J-cut: the sound leads the picture by half a second and trails it by as much. A cut at the picture's
        // edge cuts the sound in two, and restore puts the sound's own halves together.
        let mut b = base.clone();
        b.tracks[1].clips[0].source_in = 4.5;
        b.tracks[1].clips[0].source_out = 15.5;
        b.tracks[1].clips[0].timeline_start = 0.5;
        out.push(case(
            "restore the head cut of a picture its sound leads puts the sound together too",
            cut_by(&b, &[(c1, 5.0, 7.0)]),
            restore_op_on(AV, 5.0, 7.0, 0),
        ));
        out.push(case(
            "restore the tail cut of a picture its sound trails puts the sound together too",
            cut_by(&b, &[(c1, 13.0, 15.0)]),
            restore_op_on(AV, 13.0, 15.0, 0),
        ));
        // Unnamed, it works put back as a cut made on the picture and not as one made on the sound: that is neither
        // "the same whichever" nor "different places", and the refusal says what fails, for which track.
        out.push(case(
            "restore the head cut of a picture its sound leads, not naming the track, is refused with the reason of the track that fails",
            cut_by(&b, &[(c1, 5.0, 7.0)]),
            restore_op(AV, 5.0, 7.0),
        ));
        out.push(case(
            "restore the tail cut of a picture its sound trails, not naming the track, is refused with the reason of the track that fails",
            cut_by(&b, &[(c1, 13.0, 15.0)]),
            restore_op(AV, 13.0, 15.0),
        ));
        out.push(case(
            "restore the head cut of a picture its sound leads, named on the sound, is refused with the sound's own reason",
            cut_by(&b, &[(c1, 5.0, 7.0)]),
            restore_op_on(AV, 5.0, 7.0, 1),
        ));
        let sound = b.tracks[1].clips[0].id;
        let mut t = cut_by(&b, &[(c1, 5.0, 7.0)]);
        let head = t.tracks[1]
            .clips
            .iter()
            .find(|c| c.id == sound)
            .expect("the sound's first half")
            .id;
        let q = ids.clip(MUS, 0.0, 1.0, 20.0);
        let q_id = q.id;
        t.tracks[2].clips.push(q);
        link(&mut t, &mut ids, &[head, q_id]);
        out.push(case(
            "restore the head cut of a picture its sound leads is refused when the sound's other half is linked elsewhere",
            t,
            restore_op_on(AV, 5.0, 7.0, 0),
        ));
    }

    // ---- animation: keys before, inside and after the range ----
    {
        let mut b = base.clone();
        b.tracks[0].clips[0].keyframes = [1.0, 5.0, 9.0]
            .iter()
            .map(|t| {
                Keyframe::from_transform(
                    *t,
                    &crate::Transform {
                        scale: 1.0 + t / 10.0,
                        pos_x: *t / 20.0,
                        ..crate::Transform::default()
                    },
                )
            })
            .collect();
        b.tracks[1].clips[0].channels = vec![PropertyTrack {
            prop: Property::Volume,
            keys: vec![PropertyKey::new(2.0, 0.5), PropertyKey::new(7.0, 1.0)],
        }];
        for (what, from, to) in [
            ("a keyed clip cut after its first key", 7.0, 9.0),
            ("a keyed clip cut over its middle key", 9.0, 11.0),
            ("a keyed clip cut before its last key", 6.0, 7.5),
        ] {
            out.push(case(
                &format!("restore {what} gives back every key"),
                cut_by(&b, &[(c1, from, to)]),
                restore_op(AV, from, to),
            ));
        }
        out.push(case(
            "restore the tail cut of a keyed clip gives back its keys",
            cut_by(&b, &[(c1, 13.0, 15.0)]),
            restore_op(AV, 13.0, 15.0),
        ));
        out.push(case(
            "restore the head cut of a keyed clip is refused: the cut took the keys before it",
            cut_by(&b, &[(c1, 5.0, 7.0)]),
            restore_op(AV, 5.0, 7.0),
        ));
        out.push(case(
            "restore the back of a larger cut of a keyed clip is refused and says to restore the front first",
            cut_by(&b, &[(c1, 8.0, 12.0)]),
            restore_op_on(AV, 10.0, 12.0, 0),
        ));
        out.push(case(
            "restore the front of a larger cut of a keyed clip, which keeps its animation, comes back",
            cut_by(&b, &[(c1, 8.0, 12.0)]),
            restore_op_on(AV, 8.0, 10.0, 0),
        ));
        let mut t = cut_by(&b, &[(c1, 9.0, 11.0)]);
        let tail = t.tracks[0]
            .clips
            .iter_mut()
            .find(|c| c.source_in > 10.0 && c.source_in < 12.0)
            .expect("a piece");
        tail.keyframes[0].pos_x += 5.0;
        out.push(case(
            "restore between pieces whose animation is not what the cut made of it is refused",
            t,
            restore_op(AV, 9.0, 11.0),
        ));
    }
    out
}

/// A restore of what a random cut took out of a random picture of one of the shapes the random cases use: the whole
/// range, the part of it next to the clip before the cut, the part next to the clip after it, or a range that still
/// shows footage.
fn restore_random_cases() -> Vec<Case> {
    let mut out = Vec::new();
    let mut seed = 5000u64;
    while out.len() < RESTORE_RANDOM_CASES {
        seed += 1;
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut ids = Ids::new();
        let (kind, t0) = match seed % 3 {
            0 => ("mirrored", mirrored(&mut rng, &mut ids, false)),
            1 => ("a titled cut", mirrored(&mut rng, &mut ids, true)),
            _ => ("a J/L-cut", jl(&mut rng, &mut ids)),
        };
        let pictures: Vec<Clip> = t0.tracks[0].clips.iter().filter(|c| c.asset_id == uid(AV)).cloned().collect();
        let c = pictures[rng.below(pictures.len())].clone();
        let len = c.source_out - c.source_in;
        let (from, to) = match (seed / 3) % 4 {
            1 => (c.source_in, round3(c.source_in + (0.2 + rng.unit() * 0.4) * len)),
            2 => (round3(c.source_out - (0.2 + rng.unit() * 0.4) * len), c.source_out),
            _ => {
                let a = round3(c.source_in + (0.1 + rng.unit() * 0.3) * len);
                (a, round3(a + (0.15 + rng.unit() * 0.3) * len))
            }
        };
        let before = cut_by(&t0, &[(c.id, from, to)]);
        let part = round3(from + (to - from) * (0.3 + rng.unit() * 0.4));
        let (name, mut op) = match (seed / 12) % 4 {
            0 => ("the whole range", restore_op(AV, from, to)),
            1 => ("the front of it", restore_op(AV, from, part)),
            2 => ("the back of it", restore_op(AV, part, to)),
            _ => ("a range that is still shown", restore_op(AV, round3(from - 0.5), part)),
        };
        // The cut was named on the picture: a third of the cases say so, the rest leave the restore to ask.
        if (seed / 48).is_multiple_of(3) {
            op["track_id"] = json!(uid(0x10));
        }
        out.push(Case {
            name: format!("restore {name} of a cut on {kind} (seed {seed})"),
            ripple: rng.below(2) == 0,
            links: !seed.is_multiple_of(7),
            before,
            op,
        });
    }
    out
}

const RESTORE_RANDOM_CASES: usize = 60;

// ---- running a case, and writing down the answer -----------------------------------

fn uuid_of(v: &Value) -> Uuid {
    v.as_str().and_then(|s| s.parse().ok()).expect("an id")
}

fn ids_of(v: &Value) -> Vec<Uuid> {
    v.as_array().expect("ids").iter().map(uuid_of).collect()
}

/// The tracks a range edit names, `None` for every unlocked one.
fn tracks_of(v: &Value) -> Option<Vec<Uuid>> {
    v.is_array().then(|| ids_of(v))
}

/// A track's name from its id, as the project has it after the edit (names do not change).
fn track_names(p: &Project) -> impl Fn(Uuid) -> String {
    let timeline = p.timeline().expect("a timeline");
    move |id| timeline.track(id).map(|t| t.name.clone()).expect("a track of the cut")
}

/// What the sync lock trimmed, as the corpus records it: the track's name, the clip's fixed id and how much.
fn lock_trimmed(trims: &[crate::model::LockTrim]) -> Vec<Value> {
    trims
        .iter()
        .map(|t| json!({"track": t.track, "clip": t.clip_id, "seconds": t.seconds}))
        .collect()
}

/// What the op returned beyond the timeline, where the harness is held to it too.
fn apply(p: &Project, op: &Value) -> Result<Value> {
    let f = |k: &str| op[k].as_f64().expect("a number");
    let opt = |k: &str| op[k].as_f64();
    let report = |d: crate::model::DetachedMany| json!({"detached": d.detached.len(), "skipped": d.skipped.iter().map(|s| s.reason.clone()).collect::<Vec<_>>()});
    match op["kind"].as_str().expect("a kind") {
        "split_at" => p.split_at(uuid_of(&op["clip_id"]), f("at")).map(|_| Value::Null),
        "trim" => p
            .trim(
                uuid_of(&op["clip_id"]),
                opt("source_in"),
                opt("source_out"),
                opt("timeline_start"),
            )
            .map(|_| Value::Null),
        "cut_clip_range" => p
            .cut_clip_range(uuid_of(&op["clip_id"]), f("from"), f("to"))
            .map(|_| Value::Null),
        "ripple_delete" => p.ripple_delete(uuid_of(&op["clip_id"])).map(|_| Value::Null),
        "remove" => p.remove(uuid_of(&op["clip_id"])).map(|_| Value::Null),
        "remove_clips" => p.remove_clips(&ids_of(&op["clip_ids"])).map(|n| json!({"removed": n})),
        "set_speed" => p.set_speed(uuid_of(&op["clip_id"]), f("speed")).map(|_| Value::Null),
        "set_speed_ramp" => {
            let keys: Vec<SpeedKey> = serde_json::from_value(op["keys"].clone()).expect("keys");
            p.set_speed_ramp(uuid_of(&op["clip_id"]), keys).map(|_| Value::Null)
        }
        "split_remove" => {
            let side = if op["side"] == "left" {
                SplitSide::Left
            } else {
                SplitSide::Right
            };
            p.split_remove(uuid_of(&op["clip_id"]), f("at"), side).map(|_| Value::Null)
        }
        "split_remove_clips" => {
            let side = if op["side"] == "left" {
                SplitSide::Left
            } else {
                SplitSide::Right
            };
            let cuts: Vec<ClipCut> = op["cuts"]
                .as_array()
                .expect("cuts")
                .iter()
                .map(|c| ClipCut {
                    clip_id: uuid_of(&c["clip_id"]),
                    at: c["at"].as_f64().expect("a time"),
                })
                .collect();
            p.split_remove_clips(&cuts, side).map(|_| Value::Null)
        }
        "move_clips" => {
            let moves: Vec<ClipMove> = op["moves"]
                .as_array()
                .expect("moves")
                .iter()
                .map(|m| ClipMove {
                    clip_id: uuid_of(&m["clip_id"]),
                    timeline_start: m["timeline_start"].as_f64().expect("a start"),
                    track_id: None,
                })
                .collect();
            p.move_clips(&moves).map(|_| Value::Null)
        }
        "reorder" => p
            .reorder(
                uuid_of(&op["track_id"]),
                uuid_of(&op["clip_id"]),
                op["new_index"].as_u64().expect("an index") as usize,
            )
            .map(|_| Value::Null),
        "detach_audio" => p.detach_audio(uuid_of(&op["clip_id"])).map(|_| Value::Null),
        "detach_audio_clips" => p.detach_audio_clips(&ids_of(&op["clip_ids"])).map(report),
        "reattach_audio" => p.reattach_audio(uuid_of(&op["clip_id"])).map(|_| Value::Null),
        "reattach_audio_clips" => p
            .reattach_audio_clips(&ids_of(&op["clip_ids"]))
            .map(|done| json!({"reattached": done.len()})),
        "extract_audio" => p.extract_audio(uuid_of(&op["asset"])).map(report),
        "add_asset_audio" => p.add_asset_audio(uuid_of(&op["asset"])).map(|_| Value::Null),
        "link_clips" => p.link_clips(&ids_of(&op["clip_ids"])).map(|_| Value::Null),
        "unlink_clips" => p.unlink_clips(&ids_of(&op["clip_ids"])).map(|n| json!({"unlinked": n})),
        "duplicate_clips" => p.duplicate_clips(&ids_of(&op["clip_ids"]), f("at")).map(|_| Value::Null),
        "split_all_tracks" => {
            let tracks = tracks_of(&op["tracks"]);
            let cut = p.split_all_tracks(f("at"), tracks.as_deref())?;
            let names = track_names(p);
            Ok(json!({
                "cuts": cut.cuts.len(),
                "tracks": cut.cuts.iter().map(|c| names(c.track_id)).collect::<Vec<_>>(),
                "skipped": cut.skipped.iter().map(|t| t.name.clone()).collect::<Vec<_>>(),
                "not_cut": cut.not_cut.len(),
            }))
        }
        kind @ ("lift_range" | "extract_range") => {
            let tracks = tracks_of(&op["tracks"]);
            let done = if kind == "lift_range" {
                p.lift_range(f("from"), f("to"), tracks.as_deref())?
            } else {
                p.extract_range(f("from"), f("to"), tracks.as_deref())?
            };
            let names = track_names(p);
            Ok(json!({
                "from": done.from,
                "to": done.to,
                "removed": done.removed,
                "trimmed": done.trimmed,
                "split": done.split,
                "moved": done.moved,
                "closed": done.closed,
                "tracks": done.tracks.iter().map(|id| names(*id)).collect::<Vec<_>>(),
                "skipped": done.skipped.iter().map(|t| t.name.clone()).collect::<Vec<_>>(),
                "lock_trimmed": lock_trimmed(&done.lock_trimmed),
            }))
        }
        "restore_source_range" => {
            let track = op.get("track_id").map(uuid_of);
            let done = p.restore_source_range(uuid_of(&op["asset_id"]), f("from"), f("to"), track)?;
            Ok(json!({
                "seconds": done.seconds,
                "closed": done.closed,
                "clips": done.clips.len(),
                "edge_partners": done.edge_partners.len(),
            }))
        }
        "ripple_delete_gap" => {
            let done = p.ripple_delete_gap(uuid_of(&op["track_id"]), f("at"))?;
            Ok(json!({
                "track": track_names(p)(done.track_id),
                "from": done.from,
                "to": done.to,
                "moved": done.moved,
                "lock_trimmed": lock_trimmed(&done.lock_trimmed),
            }))
        }
        other => panic!("unknown op {other}"),
    }
}

/// A timeline as the corpus compares it: tracks in order, clips in start order, assets by
/// index, link groups by first appearance — no ids, so the clips an edit creates compare.
fn canonical(t: &Timeline, assets: &[Asset]) -> Value {
    let mut groups: HashMap<Uuid, usize> = HashMap::new();
    let tracks: Vec<Value> = t
        .tracks
        .iter()
        .map(|track| {
            let mut clips: Vec<&Clip> = track.clips.iter().collect();
            clips.sort_by(|a, b| {
                a.timeline_start
                    .total_cmp(&b.timeline_start)
                    .then(a.source_in.total_cmp(&b.source_in))
                    .then(a.source_out.total_cmp(&b.source_out))
            });
            let clips: Vec<Value> = clips
                .iter()
                .map(|c| {
                    let link = c.link_id.map(|l| {
                        let n = groups.len();
                        format!("g{}", *groups.entry(l).or_insert(n))
                    });
                    json!({
                        "asset": assets.iter().position(|a| a.id == c.asset_id),
                        "start": c.timeline_start,
                        "in": c.source_in,
                        "out": c.source_out,
                        "speed": c.speed,
                        "volume": c.volume,
                        "fade_in": c.fade_in,
                        "fade_out": c.fade_out,
                        "own_sound": c.source_audio,
                        "link": link,
                    })
                })
                .collect();
            json!({
                "name": track.name,
                "kind": track.kind,
                "volume": track.volume,
                "locked": track.locked,
                "clips": clips,
            })
        })
        .collect();
    json!({ "tracks": tracks })
}

fn run(c: &Case, assets: &[Asset]) -> Value {
    let project = Project::open_in_memory().expect("a project");
    for a in assets {
        project.insert_asset(a).expect("an asset");
    }
    project.save_timeline(&c.before).expect("a timeline");
    project.set_ripple_mode(c.ripple).expect("ripple");
    match project.with_links(Some(c.links), |p| apply(p, &c.op)) {
        Ok(report) => json!({
            "ok": true,
            "label": project.history().expect("history").last().expect("a revision").label,
            "report": report,
            "timeline": canonical(&project.timeline().expect("a timeline"), assets),
        }),
        Err(e) => json!({"ok": false, "error": e.to_string()}),
    }
}

/// A timeline as the corpus stores its starting point: what `Clip::new` fills in on its own
/// (the neutral colour grade and transform, no transition) left out, so the file stays short and
/// the TS side's loader is exercised on the same sparse JSON an old project file is.
fn slim(t: &Timeline) -> Value {
    let mut v = serde_json::to_value(t).expect("serializes");
    let plain = serde_json::to_value(Clip::new(uid(0), 0.0, 1.0, 0.0)).expect("serializes");
    for track in v["tracks"].as_array_mut().expect("tracks") {
        for clip in track["clips"].as_array_mut().expect("clips") {
            let clip = clip.as_object_mut().expect("a clip");
            for key in ["color", "transform", "transition_in"] {
                if clip.get(key) == plain.get(key) {
                    clip.remove(key);
                }
            }
        }
    }
    v
}

fn corpus() -> Value {
    let assets = assets();
    let mut cases: Vec<Case> = special_cases();
    let mut seed = 0u64;
    let mut random = 0;
    while random < RANDOM_CASES {
        seed += 1;
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut ids = Ids::new();
        let (kind, before) = match seed % 3 {
            0 => ("mirrored", mirrored(&mut rng, &mut ids, false)),
            1 => ("a titled cut", mirrored(&mut rng, &mut ids, true)),
            _ => ("a J/L-cut", jl(&mut rng, &mut ids)),
        };
        let which = seed as usize;
        let op = random_op(&mut rng, &before, which);
        let ripple = rng.below(2) == 0;
        // Mostly links on; a few with the escape hatch, which must agree too.
        let links = !seed.is_multiple_of(9);
        cases.push(Case {
            name: format!("{} on {kind} (seed {seed})", op["kind"].as_str().expect("a kind")),
            ripple,
            links,
            before,
            op,
        });
        random += 1;
    }
    // The range edits come last, so every case above them is written exactly as it was.
    cases.extend(range_cases());
    cases.extend(range_random_cases());
    cases.extend(restore_cases());
    cases.extend(restore_random_cases());
    let results: Vec<Value> = cases
        .iter()
        .map(|c| {
            json!({
                "name": c.name,
                "ripple": c.ripple,
                "links": c.links,
                "before": slim(&c.before),
                "op": c.op,
                "expect": run(c, &assets),
            })
        })
        .collect();
    json!({
        "about": "Written by kerf-core (project/linked_corpus.rs); replayed by links-corpus.test.ts. Regenerate: KERF_BLESS_CORPUS=1 cargo test -p kerf-core --no-default-features -- links_corpus",
        "assets": assets.iter().map(|a| json!({
            "id": a.id,
            "duration": a.duration,
            "name": a.name,
            "audio": a.has_audio(),
            "video": a.streams.iter().any(|s| s.kind == StreamKind::Video),
        })).collect::<Vec<_>>(),
        "cases": results,
    })
}

#[test]
fn links_corpus_is_what_this_engine_does() {
    let fresh = format!("{}\n", serde_json::to_string(&corpus()).expect("serializes"));
    if std::env::var_os("KERF_BLESS_CORPUS").is_some() {
        std::fs::create_dir_all(std::path::Path::new(CORPUS_PATH).parent().expect("a directory")).expect("fixtures dir");
        std::fs::write(CORPUS_PATH, &fresh).expect("writes the corpus");
        return;
    }
    // A Windows checkout may hand the file back with CRLF line endings (`.gitattributes` asks for
    // LF, but a stale clone predates it): the content is what is compared, not the newline.
    let on_disk = std::fs::read_to_string(CORPUS_PATH)
        .expect("frontend/src/lib/fixtures/links-corpus.json — generate it with KERF_BLESS_CORPUS=1")
        .replace("\r\n", "\n");
    assert!(
        on_disk == fresh,
        "the linked-clip corpus is stale: the engine now does something the checked-in answers do not say. \
         Regenerate with KERF_BLESS_CORPUS=1 cargo test -p kerf-core --no-default-features -- links_corpus, \
         then run `bun test` — the replay says what the port has to follow."
    );
}

/// The corpus says something about both outcomes: edits that went through and edits that
/// were refused, with the reason — and covers every op the harness mirrors.
#[test]
fn the_corpus_covers_the_ops_and_both_outcomes() {
    let c = corpus();
    let cases = c["cases"].as_array().expect("cases");
    let ok = cases.iter().filter(|x| x["expect"]["ok"] == true).count();
    assert!(
        ok > 40 && cases.len() - ok > 6,
        "{ok} edits applied, {} refused",
        cases.len() - ok
    );
    let kinds: HashSet<&str> = cases.iter().map(|x| x["op"]["kind"].as_str().expect("a kind")).collect();
    for kind in [
        "split_at",
        "trim",
        "cut_clip_range",
        "ripple_delete",
        "remove",
        "remove_clips",
        "set_speed",
        "set_speed_ramp",
        "split_remove",
        "split_remove_clips",
        "move_clips",
        "reorder",
        "detach_audio",
        "detach_audio_clips",
        "reattach_audio",
        "reattach_audio_clips",
        "extract_audio",
        "add_asset_audio",
        "link_clips",
        "unlink_clips",
        "duplicate_clips",
        "split_all_tracks",
        "lift_range",
        "extract_range",
        "ripple_delete_gap",
        "restore_source_range",
    ] {
        assert!(kinds.contains(kind), "no case for `{kind}`");
    }
}
