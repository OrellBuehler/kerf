//! Putting a cut source range back: the inverse of [`Timeline::cut_clip_range_linked`].
//!
//! A cut takes a stretch of footage out of a clip, closes the named track over it and puts the
//! linked partners back in step. Undoing it with a trim is not the cut undone: the ripple of that
//! trim moves clips the cut left standing, and the sync lock shortens sounds on other tracks. So
//! the restore is an op of its own, built from what the cut left behind — two pieces of one clip
//! side by side, whose footage stops at one point and starts again at a later one.
//!
//! **`restore_plan` reads, `apply_restore` writes.** The plan is where every refusal is decided, on
//! the timeline as it stands; applying it is arithmetic on a copy, and a copy that went through
//! replaces the timeline, so an error leaves it as it was.
//!
//! # What comes back
//!
//! The range `[from, to]` of one asset's footage. It must be **missing**: no clip of the asset shows
//! more than float noise of it. It comes back **next to the footage that is still there** — the clip
//! whose footage ends where the range starts (the piece *before*) grows to `to`, the clip whose
//! footage starts where the range ends (the piece *after*) grows back to `from`, and when both are
//! there and side by side the two are one clip again (the whole gap). A range that touches neither
//! edge is in the middle of a cut and is refused: there is no clip to put it in.
//!
//! The track the pieces are on is the **named** one, and everything after the seam on it moves later
//! by the length the range plays for. The caller names it (`track`). Without a name, when more than
//! one track carries the pieces, each is tried in turn on a copy:
//!
//! - every one can be done and they leave the timeline the same: it goes through, and the answer lists
//!   the clips *any* of them would have flagged at an edge (which clip the cut was made on is not known);
//! - two or more can be done and leave it differently: it asks which track the cut was made on, because an
//!   unlinked clip after the cut stays where it was on every track but the named one — the only case that
//!   says so;
//! - none can: the reason is theirs (the same sentence if they agree, else the first track's, with the
//!   track named);
//! - some can and some cannot: it is refused with the reason of one that cannot, the track named and the
//!   ones that can said. Nothing a track refuses on proves the cut was not made on it (it can be locked,
//!   a half edited or a partner linked elsewhere after the cut), and what it would have left is not
//!   known, so what the others do is not taken for it.
//!
//! On every other track only what the cut moved goes back: the **linked** pieces of the same cut (the partner's two
//! halves are put together) and, through the sync lock, the linked clips after them. An unlinked clip
//! on a partner's track stays where it was, as it did in the cut. Never rippled, whatever the ripple
//! mode: it opens its own space, as the cut closed it.
//!
//! # What it is exact about
//!
//! A cut in the **middle** of a clip leaves two halves that say exactly what was removed, on the
//! named track and on every partner's: putting them together is the cut undone. A cut at a clip's
//! **edge** leaves one piece, and a partner that was shorter than the picture at that end, or was
//! trimmed inside the stretch, looks afterwards just like one that was not. So at an edge the
//! contract is the one the call states: the source range `[from, to]` comes back on the clip *and on
//! the linked clips of the same footage, in step with it* — which is the cut undone for any partner
//! that ran as far as the picture did, and over-extends one that did not. Such partners are reported
//! (`edge_partners`), and a partner of other footage, or out of step with the clip, is refused.
//!
//! A sound that leads or trails its picture (a J- or L-cut) is cut *in two* at the picture's edge, the
//! cut being inside the sound: its halves are put together again when the gap between them is the range,
//! they look the same and the other half is linked to nothing else — exact, and not an edge partner.
//! A keyed clip comes back with its keys when the cut's own re-timing explains the tail piece
//! (`tail_of` replays it); a cut at the start of a clip dropped the keys before it, and is refused.
//!
//! # What it refuses
//!
//! Anything the cut would not have left, because putting it back would be a guess: a clip that is
//! reversed, at another speed, ramped or generated; animation the cut re-timed and cannot give back
//! (the start of a clip at its head, or a tail that is not what the cut would have made of the head);
//! two pieces that differ in more than the marks a cut leaves (a fade out before it, a fade in or
//! transition after it); a partner that is not cut the same way (one half missing, another stretch
//! removed, running through the cut, not linked to it); another track that also ends or begins at the
//! range without being part of the cut; a clip that would run into one it is not linked to; footage
//! that does not reach; a locked track.
//!
//! What it cannot tell is only what the cut did not leave. A linked clip that happened to start or end
//! exactly at the cut is treated as cut. A partner the cut swallowed whole is gone for good, and a clip
//! the cut left alone in its link group — the group lost the swallowed member and was dissolved: a lone
//! survivor, or a third linked clip — is no longer linked to the named clip, so it is not grown with it
//! and not linked to it again. A partner that was truncated inside the cut, or was shorter than the
//! picture at a clip's edge, is grown to what the range makes of it (the edge case is reported).

use super::links::{locked_partner, LinkIndex};
use super::*;

/// How close a clip's edge is to the range's for the range to be next to it, and a seam's two sides to
/// be side by side: the engine's own tolerance for clips that touch.
const SEAM: f64 = ADJACENT_EPS;

/// How much of the range a clip may show before it counts as still on the timeline — a cut leaves float
/// slivers, and a sliver is not footage (the transcript panel's own rule for a struck word).
const SHOWN: f64 = 1e-6;

/// What a cut leaves of the clip it was made in, and nothing else: these differ between its two pieces.
const MARKS: [&str; 8] = [
    "id",
    "link_id",
    "source_in",
    "source_out",
    "timeline_start",
    "fade_in",
    "fade_out",
    "transition_in",
];

/// Which clips of a seam the range is next to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    /// The clip before ends where the range starts: it grows to the range's end.
    Before,
    /// The clip after starts where the range ends: it grows back to the range's start.
    After,
    /// Both, side by side: the whole gap, and the two are one clip again.
    Both,
}

/// The pieces of one track a restore works on: the clip before the cut and the clip after it.
#[derive(Debug, Clone, Copy, Default)]
struct Seam {
    before: Option<Uuid>,
    after: Option<Uuid>,
}

/// A track with a clip next to the range: its index, the clips that end where the range starts and those that begin
/// where it ends.
type Site = (usize, Vec<Uuid>, Vec<Uuid>);

/// What a restore will do, decided on a timeline by [`Timeline::restore_plan`].
#[derive(Debug, Clone)]
pub struct RestorePlan {
    from: f64,
    to: f64,
    side: Side,
    /// How long the range plays for, in timeline seconds: how far everything after the seam moves.
    seconds: f64,
    /// Where the seam is on the timeline.
    at: f64,
    /// The track the restore is named on, and its pieces.
    named: Seam,
    /// The partners' pieces, one per track.
    partners: Vec<Seam>,
    /// The clips of the cut's later half that stay clips of their own and join the clip it comes back
    /// into (a linked clip wholly after the range).
    survivors: Vec<Uuid>,
    links: bool,
    /// Set when the restore was not named on a track and every track it could have been named on leaves the timeline the
    /// same: the clips grown at an edge that *any* of them would report. Which clip the cut was made on is not known, so
    /// each of them may have grown by more than it had, and the answer says so for all of them, in timeline order.
    agreed: Option<Vec<Uuid>>,
}

impl RestorePlan {
    /// The clip that grows on the named track: what the sync lock takes as the one the edit named.
    pub fn named_clip(&self) -> Uuid {
        match self.side {
            Side::After => self.named.after,
            _ => self.named.before,
        }
        .expect("a plan names a piece")
    }

    /// The clips an edit that runs this plan names to the sync lock: the clip that grows, and — when the
    /// two halves of a cut become one clip again — the linked clips after it that join it, which moved by
    /// the length of the range where the clips before it did not.
    pub fn anchors(&self) -> Vec<Uuid> {
        let mut anchors = vec![self.named_clip()];
        anchors.extend(&self.survivors);
        anchors
    }

    /// The pieces the restore puts together out of two, and the one the sync lock judges each by: a partner cut in two
    /// at the edge of the named clip comes back as its first half, which keeps its own id and never took part in the
    /// cut's link — while the second half did, and moved with the named clip. Judged against the second half, the
    /// joined clip is in step with it, as it is.
    pub fn origins(&self) -> HashMap<Uuid, Uuid> {
        match self.side {
            Side::After => self.partners.iter().filter_map(|s| s.before.zip(s.after)).collect(),
            _ => HashMap::new(),
        }
    }

    /// How long the range plays for.
    pub fn seconds(&self) -> f64 {
        self.seconds
    }
}

/// What a restore did.
#[derive(Debug, Clone, Serialize)]
pub struct Restored {
    pub asset_id: Uuid,
    /// The range of the asset's footage that came back, as asked.
    pub from: f64,
    pub to: f64,
    /// How long it plays for, in timeline seconds: how far the clips after it moved.
    pub seconds: f64,
    /// The cut is closed: its two pieces are one clip again.
    pub closed: bool,
    /// The clips it came back in, as they are now: the named track's first, then each partner's. A restore that was not
    /// named on a track (every track it could have been named on gave the same timeline) lists them in timeline order.
    pub clips: Vec<Clip>,
    /// The partners that were grown at a clip's edge by the range, in step with the named clip: what a cut at an
    /// edge took from one that was shorter than the picture there, or had been trimmed, is not known, so these
    /// may now run further than before the cut. Empty for a cut in the middle of a clip, which is exact.
    pub edge_partners: Vec<Uuid>,
}

fn window(c: &Clip) -> (f64, f64) {
    (c.source_in.min(c.source_out), c.source_in.max(c.source_out))
}

/// Whether a clip carries any animation: a cut re-times it onto the piece after the cut.
fn animated(c: &Clip) -> bool {
    !c.keyframes.is_empty()
        || !c.channels.is_empty()
        || !c.behaviors.is_empty()
        || c.reframe.as_ref().is_some_and(|r| r.is_animated())
}

/// A clip as it looks and sounds, its cut marks aside.
fn look(c: &Clip) -> serde_json::Value {
    let mut v = serde_json::to_value(c).unwrap_or_default();
    if let Some(m) = v.as_object_mut() {
        for k in MARKS {
            m.remove(k);
        }
    }
    v
}

/// `a` and `b` are the same value, numbers to within the rounding of re-timing a key twice (the cut adds a head's
/// length to a stretch's, which is not always the same float as the difference of the two ends).
fn same(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    use serde_json::Value::{Array, Number, Object};
    match (a, b) {
        (Number(x), Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(x), Some(y)) => (x - y).abs() <= 1e-9 * x.abs().max(y.abs()).max(1.0),
            _ => x == y,
        },
        (Array(x), Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q)),
        (Object(x), Object(y)) => x.len() == y.len() && x.iter().all(|(k, p)| y.get(k).is_some_and(|q| same(p, q))),
        _ => a == b,
    }
}

/// Whether `tail` is what a cut leaves of the clip `head` is the start of: the same clip but for the marks, and
/// its animation re-timed by the footage before it, as the cut does (`rebase_animation`). The head keeps the whole
/// of the animation, which is why putting two halves together is exact and a tail alone cannot be put back.
fn tail_of(head: &Clip, tail: &Clip) -> bool {
    let mut expected = head.clone();
    expected.rebase_animation(tail.source_in - head.source_in);
    same(&look(&expected), &look(tail))
}

/// What stands between `c` and being put back exactly, or `Ok`.
fn plain(c: &Clip, track: &Track) -> Result<()> {
    let why = if c.is_generated() {
        "is a generated clip"
    } else if c.is_reversed() {
        "plays in reverse"
    } else if c.is_ramped() {
        "has a speed ramp"
    } else if (c.speed - 1.0).abs() > 1e-9 {
        "plays at another speed"
    } else {
        return Ok(());
    };
    Err(Error::InvalidArgument(format!(
        "the clip on {} {why}, and a cut in a clip that does not play plainly forward at normal speed cannot be put back exactly",
        track.name
    )))
}

/// The refusal for animation on the clip after the range, with nothing before it: the cut re-timed its keys onto what was
/// left and dropped the ones before the cut, which only the clip before the cut — the head — still holds. At the front
/// end of a larger cut that clip is next to the range, and restoring from there first works; a cut at the clip's own
/// start has none, and only undoing it does.
fn animation_lost(track: &Track) -> Error {
    Error::InvalidArgument(format!(
        "the clip on {} is animated, and the cut re-timed its keys onto what was left and took the ones before the cut with it, so putting the range back in front of it cannot restore them exactly: if more of the cut is missing before this range, restore that first (the clip before the cut keeps its animation), otherwise undo the cut instead",
        track.name
    ))
}

/// Whether a partner's piece `p` sits where a mirrored cut leaves it next to the named clip's piece `n`: footage of
/// the same asset on the same footage-to-timeline mapping, so the range that came back on one belongs to the other.
fn in_step(n: &Clip, p: &Clip) -> bool {
    n.asset_id == p.asset_id && ((n.source_in - n.timeline_start) - (p.source_in - p.timeline_start)).abs() <= SEAM
}

impl Timeline {
    /// The clips of `asset` on track `ti` whose footage ends where `from` is, and whose footage starts where
    /// `to` is.
    fn next_to(&self, ti: usize, asset: Uuid, from: f64, to: f64) -> (Vec<Uuid>, Vec<Uuid>) {
        let mut before = Vec::new();
        let mut after = Vec::new();
        for c in self.tracks[ti].clips.iter().filter(|c| c.asset_id == asset) {
            let (lo, hi) = window(c);
            if (hi - from).abs() <= SEAM {
                before.push(c.id);
            }
            if (lo - to).abs() <= SEAM {
                after.push(c.id);
            }
        }
        (before, after)
    }

    /// Decide a restore of `[from, to]` of `asset`'s footage on this timeline, or say why it cannot be done
    /// exactly. With `links` off only the named track's pieces are put back and nothing else is looked at.
    /// `footage` is how far each asset's footage reaches. `track` names the track the cut was made on; without it,
    /// when more than one track carries the pieces, each is tried and the restore goes through only if every one can
    /// be done and they leave the timeline the same (the module docs say what the refusals are). Changes nothing.
    pub fn restore_plan(
        &self,
        asset: Uuid,
        from: f64,
        to: f64,
        links: bool,
        footage: &SourceLimits,
        track: Option<Uuid>,
    ) -> Result<RestorePlan> {
        if !from.is_finite() || !to.is_finite() {
            return Err(Error::InvalidArgument(
                "the range to restore must have finite ends".to_string(),
            ));
        }
        if to < from - DIFF_EPS {
            return Err(Error::InvalidArgument(format!(
                "the range to restore ends ({}) before it starts ({})",
                fmt_time(to),
                fmt_time(from)
            )));
        }
        if to - from <= DIFF_EPS {
            return Err(Error::InvalidArgument("the range to restore is empty".to_string()));
        }
        let mut any = false;
        for track in &self.tracks {
            for c in track.clips.iter().filter(|c| c.asset_id == asset) {
                any = true;
                let (lo, hi) = window(c);
                if to.min(hi) - from.max(lo) > SHOWN {
                    return Err(Error::InvalidArgument(format!(
                        "{} still shows part of that range at {}: only footage that is missing from the timeline can be put back",
                        track.name,
                        fmt_time(c.timeline_start)
                    )));
                }
            }
        }
        if !any {
            return Err(Error::InvalidArgument(
                "no clip of that footage is on the timeline, so there is nothing to put the range back next to".to_string(),
            ));
        }

        let sites: Vec<Site> = (0..self.tracks.len())
            .map(|ti| {
                let (b, a) = self.next_to(ti, asset, from, to);
                (ti, b, a)
            })
            .filter(|(_, b, a)| !b.is_empty() || !a.is_empty())
            .collect();
        if sites.is_empty() {
            return Err(Error::InvalidArgument(
                "no clip ends where that range starts or begins where it ends: a range comes back next to footage that is still on the timeline, from one end of the cut"
                    .to_string(),
            ));
        }
        let plan_on = |site: &Site| self.plan_on(site, from, to, links, footage, &sites);
        if let Some(id) = track {
            let ti = self.tracks.iter().position(|t| t.id == id).ok_or(Error::TrackNotFound(id))?;
            let Some(site) = sites.iter().find(|s| s.0 == ti) else {
                return Err(Error::InvalidArgument(format!(
                    "{} has no clip next to that range, so the cut cannot have been made on it",
                    self.tracks[ti].name
                )));
            };
            return plan_on(site);
        }
        if let [site] = sites.as_slice() {
            return plan_on(site);
        }
        // Several tracks carry the pieces. The one the cut was named on is where everything after it moved by the range,
        // linked or not; on the others only the linked clips did. So each is tried, on a copy.
        let mut done: Vec<(usize, RestorePlan, serde_json::Value, Restored)> = Vec::new();
        let mut failed: Vec<(usize, Error)> = Vec::new();
        for (k, site) in sites.iter().enumerate() {
            let outcome = plan_on(site).and_then(|plan| {
                let mut next = self.clone();
                let restored = next.apply_restore(&plan, &mut Vec::new())?;
                Ok((plan, serde_json::to_value(&next).unwrap_or_default(), restored))
            });
            match outcome {
                Ok((plan, timeline, restored)) => done.push((k, plan, timeline, restored)),
                Err(e) => failed.push((k, e)),
            }
        }
        let name = |k: usize| self.tracks[sites[k].0].name.as_str();
        // Nothing can be done on any of them: the reason is theirs — the same one if they agree, else the first
        // track's, with the track named (what the others say is about other tracks).
        let Some(first) = done.first() else {
            let (k, e) = failed.remove(0);
            let agree = failed.iter().all(|(_, other)| other.to_string() == e.to_string());
            return Err(if agree { e } else { as_cut_on(name(k), e, None) });
        };
        // Two or more can, and they leave the timeline differently: only the caller knows which. (The text is true of
        // exactly this case, so it is given for no other.)
        if !done.iter().all(|d| same(&d.2, &first.2)) {
            let names: Vec<&str> = done.iter().map(|d| name(d.0)).collect();
            return Err(Error::InvalidArgument(format!(
                "the cut could have been made on {}, and the clips after it that are not linked to it end up in different places depending on which: say which track it was made on, or undo the cut instead",
                names.join(" or ")
            )));
        }
        // Some can and some cannot. The ones that cannot may be where the cut was made — a track can be locked, a half
        // edited or a partner linked elsewhere after the cut, and none of that says the cut was not made there — and
        // then what they would have left is not known, so what the others do is not taken for it: the refusal is the
        // reason they give. (Only a restore that every track agrees on goes through unnamed.)
        if !failed.is_empty() {
            let (k, e) = failed.remove(0);
            let ok: Vec<&str> = done.iter().map(|d| name(d.0)).collect();
            return Err(as_cut_on(name(k), e, Some(&ok)));
        }
        // Every track agrees on the timeline, but not on which clips are the named one: the partners they report at an
        // edge are the others', so the answer reports them all.
        let mut flagged: Vec<Uuid> = Vec::new();
        for (.., restored) in &done {
            for id in &restored.edge_partners {
                if !flagged.contains(id) {
                    flagged.push(*id);
                }
            }
        }
        let (_, mut plan, ..) = done.swap_remove(0);
        plan.agreed = Some(flagged);
        Ok(plan)
    }

    /// A restore named on the track of `site`: its pieces, and what the cut did to the tracks they are linked to.
    fn plan_on(
        &self,
        site: &Site,
        from: f64,
        to: f64,
        links: bool,
        footage: &SourceLimits,
        sites: &[Site],
    ) -> Result<RestorePlan> {
        let (ti, before, after) = site;
        let ti = *ti;
        let track = &self.tracks[ti];
        for (what, ids) in [("end", before), ("begin", after)] {
            if ids.len() > 1 {
                return Err(Error::InvalidArgument(format!(
                    "{} clips on {} {what} at that range, so it is not clear which one it belongs to",
                    ids.len(),
                    track.name
                )));
            }
        }
        if track.locked {
            return Err(Error::InvalidArgument(format!("track {} is locked", track.name)));
        }
        let (b, a) = (
            before.first().map(|id| self.clip(*id).expect("on the timeline")),
            after.first().map(|id| self.clip(*id).expect("on the timeline")),
        );
        for c in [b, a].into_iter().flatten() {
            plain(c, track)?;
        }

        let limit = |c: &Clip| footage.get(&c.asset_id).copied().unwrap_or(f64::INFINITY);
        let (side, seconds, at) = match (b, a) {
            (Some(b), Some(a)) => {
                if (a.timeline_start - b.timeline_end()).abs() > SEAM {
                    return Err(Error::InvalidArgument(format!(
                        "the clip before the cut and the clip after it are not side by side on {}, so it is not clear which cut this is",
                        track.name
                    )));
                }
                if !tail_of(b, a) {
                    return Err(Error::InvalidArgument(format!(
                        "the clips either side of the cut on {} differ (volume, effects, colour, animation or the like), and putting it back would have to pick one",
                        track.name
                    )));
                }
                if b.fade_out.abs() > DIFF_EPS || a.fade_in.abs() > DIFF_EPS || a.transition_in.is_some() {
                    return Err(Error::InvalidArgument(format!(
                        "the clips either side of the cut on {} carry a fade or a transition at it — take that off first",
                        track.name
                    )));
                }
                (Side::Both, a.source_in - b.source_out, b.timeline_end())
            }
            (Some(b), None) => {
                if to > limit(b) + SEAM {
                    return Err(Error::InvalidArgument(format!(
                        "the footage ends at {}: the range reaches past it",
                        fmt_time(limit(b))
                    )));
                }
                (Side::Before, to - b.source_out, b.timeline_end())
            }
            (None, Some(a)) => {
                if from < -SEAM {
                    return Err(Error::InvalidArgument("the range starts before the footage does".to_string()));
                }
                if animated(a) {
                    return Err(animation_lost(track));
                }
                (Side::After, a.source_in - from, a.timeline_start)
            }
            (None, None) => unreachable!("a site has a clip"),
        };
        if seconds <= DIFF_EPS {
            return Err(Error::InvalidArgument(
                "there is nothing between the clips to put back".to_string(),
            ));
        }
        let mut plan = RestorePlan {
            from,
            to,
            side,
            seconds,
            at,
            named: Seam {
                before: b.map(|c| c.id),
                after: a.map(|c| c.id),
            },
            partners: Vec::new(),
            survivors: Vec::new(),
            links,
            agreed: None,
        };
        if links {
            self.plan_partners(&mut plan, ti, sites)?;
        }
        Ok(plan)
    }

    /// The other half of a partner's clip, when the cut at the named clip's edge cut the partner in two: the piece of
    /// `lane` that touches the seam from the far side of `c`, which the cut left alone, so nothing links it to the
    /// named clip. It is put back together with `c` only when that is the cut undone and nothing else is attached to
    /// it: the same footage, a stretch of exactly the range between the two, the two pieces what a cut makes of one
    /// clip, and no link of its own that putting them together would break.
    fn other_half(&self, lane: usize, c: &Clip, c_is_head: bool, seam_at: f64, amount: f64, index: &LinkIndex) -> Option<Uuid> {
        let touching = |h: &&Clip| {
            h.id != c.id
                && h.asset_id == c.asset_id
                && if c_is_head {
                    (h.timeline_start - seam_at).abs() <= SEAM
                } else {
                    (h.timeline_end() - seam_at).abs() <= SEAM
                }
        };
        let mut found = self.tracks[lane].clips.iter().filter(touching);
        let (h, more) = (found.next()?, found.next());
        let (head, tail) = if c_is_head { (c, h) } else { (h, c) };
        let whole = more.is_none()
            && plain(h, &self.tracks[lane]).is_ok()
            && ((tail.source_in - head.source_out) - amount).abs() <= SEAM
            && tail_of(head, tail)
            && head.fade_out.abs() <= DIFF_EPS
            && tail.fade_in.abs() <= DIFF_EPS
            && tail.transition_in.is_none()
            && index.partners(h.id).next().is_none();
        whole.then_some(h.id)
    }

    /// The partners of the pieces a restore is named on: what the cut took out of their tracks too.
    fn plan_partners(&self, plan: &mut RestorePlan, named: usize, sites: &[Site]) -> Result<()> {
        let index = self.link_index();
        let (s, amount, side) = (plan.at, plan.seconds, plan.side);
        let on_track = |id: Uuid| self.locate(id).expect("on the timeline").0;
        // The cut's two halves: what stayed before it kept the group, what came after got a new one.
        let lefts: HashMap<usize, Uuid> = plan
            .named
            .before
            .into_iter()
            .flat_map(|b| index.partners(b))
            .map(|id| (on_track(id), id))
            .collect();
        let rights: HashMap<usize, Uuid> = plan
            .named
            .after
            .into_iter()
            .flat_map(|a| index.partners(a))
            .map(|id| (on_track(id), id))
            .collect();
        let mut lanes: Vec<usize> = lefts.keys().chain(rights.keys()).copied().filter(|t| *t != named).collect();
        lanes.sort_unstable();
        lanes.dedup();
        let mut claimed: HashSet<Uuid> = plan.named.before.into_iter().chain(plan.named.after).collect();
        // The piece of the named clip a partner's is held against: the one it grows with.
        let anchor = self
            .clip(
                match side {
                    Side::After => plan.named.after,
                    _ => plan.named.before,
                }
                .expect("a piece"),
            )
            .expect("on the timeline");
        for ti in lanes {
            let track = &self.tracks[ti];
            let l = lefts.get(&ti).map(|id| self.clip(*id).expect("on the timeline"));
            let r = rights.get(&ti).map(|id| self.clip(*id).expect("on the timeline"));
            // Where the partner's pieces stand against the seam: touching it, or wholly to one side.
            let touches_l = l.is_some_and(|c| (c.timeline_end() - s).abs() <= SEAM);
            let touches_r = r.is_some_and(|c| (c.timeline_start - s).abs() <= SEAM);
            if let Some(c) = l.filter(|c| !touches_l && c.timeline_end() > s) {
                return Err(through(track, c));
            }
            if let Some(c) = r.filter(|c| !touches_r && c.timeline_start < s) {
                return Err(through(track, c));
            }
            let (needs_l, needs_r) = (side != Side::After, side != Side::Before);
            let found = (touches_l || !needs_l) && (touches_r || !needs_r) && (touches_l || touches_r);
            let mut seam = Seam::default();
            if found {
                for c in [l.filter(|_| needs_l), r.filter(|_| needs_r)].into_iter().flatten() {
                    plain(c, track)?;
                }
                if track.locked {
                    return Err(locked_partner(track));
                }
                match side {
                    Side::Before | Side::After => {
                        let head = side == Side::Before;
                        let c = if head { l } else { r }.expect("touches");
                        if let Some(h) = self.other_half(ti, c, head, s, amount, &index) {
                            // The cut left this partner in two, one half unlinked from the named clip: together again.
                            seam = if head {
                                Seam {
                                    before: Some(c.id),
                                    after: Some(h),
                                }
                            } else {
                                Seam {
                                    before: Some(h),
                                    after: Some(c.id),
                                }
                            };
                        } else {
                            if !in_step(anchor, c) {
                                return Err(out_of_step(track));
                            }
                            if !head && animated(c) {
                                return Err(animation_lost(track));
                            }
                            if head {
                                seam.before = Some(c.id);
                            } else {
                                seam.after = Some(c.id);
                            }
                        }
                    }
                    Side::Both => {
                        let (c, d) = (l.expect("touches"), r.expect("touches"));
                        if c.asset_id != d.asset_id || ((d.source_in - c.source_out) - amount).abs() > SEAM {
                            return Err(Error::InvalidArgument(format!(
                                "the linked clip on {} was cut at another stretch than this one, so it cannot be put back with it",
                                track.name
                            )));
                        }
                        if !tail_of(c, d) {
                            return Err(Error::InvalidArgument(format!(
                                "the two halves of the linked clip on {} differ (volume, effects, animation or the like), and putting it back would have to pick one",
                                track.name
                            )));
                        }
                        if c.fade_out.abs() > DIFF_EPS || d.fade_in.abs() > DIFF_EPS || d.transition_in.is_some() {
                            return Err(Error::InvalidArgument(format!(
                                "the linked clip on {} carries a fade or a transition at the cut — take that off first",
                                track.name
                            )));
                        }
                        seam = Seam {
                            before: Some(c.id),
                            after: Some(d.id),
                        };
                    }
                }
                claimed.extend(seam.before.into_iter().chain(seam.after));
                plan.partners.push(seam);
            } else if (touches_l && needs_l) || (touches_r && needs_r) {
                return Err(Error::InvalidArgument(format!(
                    "the linked clip on {} was not cut the way the one on {} was (it ends or begins inside the cut, so how far it went is not known), so it cannot be put back with it",
                    track.name, self.tracks[named].name
                )));
            } else if side == Side::Both {
                // Wholly before the cut, or wholly after it: the clips after join the one the cut closes.
                plan.survivors.extend(r.map(|c| c.id));
            }
        }
        // Another track next to the range, not part of this cut: it is not clear it should come back too.
        for (ti, before, after) in sites {
            if *ti == named {
                continue;
            }
            let (mine, others): (Vec<&Uuid>, Vec<&Uuid>) = before.iter().chain(after).partition(|id| claimed.contains(*id));
            if !others.is_empty() {
                return Err(Error::InvalidArgument(if mine.is_empty() {
                    format!(
                        "{} also has a clip next to that range which is not linked to this cut, so it is not clear whether it should come back too",
                        self.tracks[*ti].name
                    )
                } else {
                    format!(
                        "{} was cut in two at that range, and its other piece is not something restore can put back with it (it is linked to other clips, or is not the same clip any more): undo the cut instead",
                        self.tracks[*ti].name
                    )
                }));
            }
        }
        Ok(())
    }

    /// Carry out a plan on this timeline, or leave it exactly as it was and say why not. `notes` collects the
    /// tracks whose sound the sync lock trimmed to make room.
    pub fn apply_restore(&mut self, plan: &RestorePlan, notes: &mut Vec<String>) -> Result<Restored> {
        let before = self.clone();
        let mut next = self.clone();
        let (amount, side) = (plan.seconds, plan.side);
        let named = plan.named_clip();
        let asset = next.clip(named).expect("a plan names a piece on the timeline").asset_id;
        let (ti, _) = next.locate(named).expect("on the timeline");
        let old_end = next.clip(named).expect("on the timeline").timeline_end();

        // Everything after the seam on the named track makes room.
        for c in &mut next.tracks[ti].clips {
            if c.id != named && c.timeline_start >= old_end - SEAM {
                c.timeline_start += amount;
            }
        }
        let seams: Vec<Seam> = std::iter::once(plan.named).chain(plan.partners.iter().copied()).collect();
        let mut grown: Vec<Uuid> = Vec::new();
        for seam in &seams {
            // The pieces grow to the range's own ends: the named clip's, and the partners' of the same footage in step.
            match (seam.before, seam.after) {
                (Some(b), Some(a)) => {
                    // Two halves of one clip become one again. With the named clip's own halves (a cut in the middle
                    // of it) the head meets the tail now and the sync lock below moves what follows; a partner cut in
                    // two at the edge of the named clip has its other half left where the cut put it, and is joined
                    // after.
                    if side == Side::Both {
                        let reaches = next.clip(a).expect("on the timeline").source_in;
                        next.clip_mut(b).expect("on the timeline").source_out = reaches;
                    }
                    grown.push(b);
                }
                (Some(b), None) => {
                    next.clip_mut(b).expect("on the timeline").source_out = plan.to;
                    grown.push(b);
                }
                (None, Some(a)) => {
                    next.clip_mut(a).expect("on the timeline").source_in = plan.from;
                    grown.push(a);
                }
                (None, None) => unreachable!("a seam has a piece"),
            }
        }
        // A partner the cut left in two at the named clip's edge is one clip again before the sync lock looks at it:
        // its other half was never linked to the named clip, and the lock must not take the joined clip for a member
        // that is out of step. (The named clip's own halves are joined after, once the lock has moved what follows.)
        let join = |next: &mut Timeline, b: Uuid, a: Uuid| {
            let tail = next.clip(a).expect("on the timeline").clone();
            let c = next.clip_mut(b).expect("on the timeline");
            c.source_out = tail.source_out;
            c.fade_out = tail.fade_out;
        };
        let mut gone: HashSet<Uuid> = HashSet::new();
        let joined: Vec<(Uuid, Uuid)> = seams.iter().filter_map(|s| s.before.zip(s.after)).collect();
        if side != Side::Both {
            for (b, a) in &joined {
                join(&mut next, *b, *a);
                gone.insert(*a);
            }
            for track in &mut next.tracks {
                track.clips.retain(|c| !gone.contains(&c.id));
            }
        }
        // The linked clips after the seam follow the named track (the cut moved them with it).
        if plan.links && next.has_links() {
            next.conform_links_noted(&before, &HashSet::from([named]), &HashMap::new(), None, notes)?;
        }
        if side == Side::Both {
            // Two halves become one clip again.
            for (b, a) in &joined {
                join(&mut next, *b, *a);
                gone.insert(*a);
            }
            for track in &mut next.tracks {
                track.clips.retain(|c| !gone.contains(&c.id));
            }
            // What was linked to the second half is linked to the clip now: the group the first half
            // kept, or — when it had none left — the one the second half's partners were given.
            let group = next
                .clip(plan.named.before.expect("a piece"))
                .and_then(|c| c.link_id)
                .or_else(|| plan.survivors.iter().find_map(|id| next.clip(*id).and_then(|c| c.link_id)));
            for id in plan.survivors.iter().chain(plan.named.before.iter()) {
                if let Some(c) = next.clip_mut(*id) {
                    c.link_id = group;
                }
            }
        } else if side == Side::After {
            // A partner joined at the edge is the group's again: the one the named clip's side of the cut was given.
            let group = next.clip(named).and_then(|c| c.link_id);
            for (b, _) in &joined {
                if let Some(c) = next.clip_mut(*b) {
                    c.link_id = group;
                }
            }
        }
        for track in &mut next.tracks {
            track.sort_by_start();
        }
        // The clips that grew must not sit on anything they did not already overlap.
        for id in &grown {
            let (lane, x) = {
                let (lane, at) = next.locate(*id).expect("on the timeline");
                (lane, next.tracks[lane].clips[at].clone())
            };
            for y in next.tracks[lane].clips.iter().filter(|y| y.id != x.id) {
                let over = |p: &Clip, q: &Clip| p.timeline_end().min(q.timeline_end()) - p.timeline_start.max(q.timeline_start);
                let was = before
                    .clip(x.id)
                    .zip(before.clip(y.id))
                    .map_or(0.0, |(p, q)| over(p, q).max(0.0));
                if over(&x, y) > SEAM && over(&x, y) > was + SEAM {
                    return Err(Error::InvalidArgument(format!(
                        "putting it back would lay footage on another clip on {} at {} — move that clip first",
                        next.tracks[lane].name,
                        fmt_time(y.timeline_start.max(x.timeline_start))
                    )));
                }
            }
        }
        // The partners that grew at an edge, as one piece: what the cut took of them there is not known.
        let mut edge_partners: Vec<Uuid> = plan
            .partners
            .iter()
            .filter(|s| s.before.is_none() != s.after.is_none())
            .filter_map(|s| s.before.or(s.after))
            .collect();
        if let Some(also) = &plan.agreed {
            // Not named on a track: the named clip is whichever the cut was made on, so it is the same answer whichever
            // track the plan happened to be built on — every clip any of them reports, in timeline order.
            for id in also {
                if !edge_partners.contains(id) {
                    edge_partners.push(*id);
                }
            }
            let place = |id: &Uuid| next.locate(*id);
            edge_partners.sort_by_key(place);
            grown.sort_by_key(place);
        }
        let clips = grown.iter().filter_map(|id| next.clip(*id).cloned()).collect();
        *self = next;
        Ok(Restored {
            asset_id: asset,
            from: plan.from,
            to: plan.to,
            seconds: amount,
            closed: side == Side::Both,
            clips,
            edge_partners,
        })
    }

    /// Put `[from, to]` of `asset`'s footage back where a cut took it out: [`Timeline::restore_plan`] then
    /// [`Timeline::apply_restore`].
    #[allow(clippy::too_many_arguments)]
    pub fn restore_source_range_linked(
        &mut self,
        asset: Uuid,
        from: f64,
        to: f64,
        links: bool,
        footage: &SourceLimits,
        track: Option<Uuid>,
        notes: &mut Vec<String>,
    ) -> Result<Restored> {
        let plan = self.restore_plan(asset, from, to, links, footage, track)?;
        self.apply_restore(&plan, notes)
    }
}

/// A refusal said of the restore as a cut made on `track`, when it is one of several the cut could have been made on:
/// the reason, with the track it is for named — unless the sentence names it already; `ok` are the tracks it would be
/// put back on, when there are some.
fn as_cut_on(track: &str, e: Error, ok: Option<&[&str]>) -> Error {
    match e {
        Error::InvalidArgument(why) => Error::InvalidArgument(match ok {
            None if names(&why, track) => why,
            None => format!("if the cut was made on {track}: {why}"),
            Some(ok) => format!(
                "if the cut was made on {track}: {why} (made on {} it would be put back: name the track it was made on, or undo the cut instead)",
                ok.join(" or ")
            ),
        }),
        other => other,
    }
}

/// Whether `text` names the track `name`: as a whole word (`V1` is not in `V10`).
fn names(text: &str, name: &str) -> bool {
    let word = |c: char| c.is_alphanumeric();
    text.match_indices(name).any(|(at, hit)| {
        !text[..at].chars().next_back().is_some_and(word) && !text[at + hit.len()..].chars().next().is_some_and(word)
    })
}

/// The refusal for a partner at a clip's edge that is of other footage than the clip, or out of step with it.
fn out_of_step(track: &Track) -> Error {
    Error::InvalidArgument(format!(
        "the linked clip on {} is of other footage than the clip the range comes back in, or is not in step with it, so how much of it the cut took cannot be told from what is left: undo the cut instead",
        track.name
    ))
}

/// The refusal for a linked clip that runs through the place the cut was.
fn through(track: &Track, c: &Clip) -> Error {
    Error::InvalidArgument(format!(
        "the linked clip on {} runs through the cut at {}, so the cut is not what it was",
        track.name,
        fmt_time(c.timeline_start)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const X: f64 = 100.0;

    fn clip(asset: Uuid, source_in: f64, source_out: f64, at: f64) -> Clip {
        Clip::new(asset, source_in, source_out, at)
    }

    fn lane(kind: StreamKind, name: &str, clips: Vec<Clip>) -> Track {
        Track {
            clips,
            ..Track::new(kind, name)
        }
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

    fn limits(assets: &[Uuid]) -> SourceLimits {
        assets.iter().map(|a| (*a, X)).collect()
    }

    fn id_of(t: &Timeline, track: usize, clip: usize) -> Uuid {
        t.tracks[track].clips[clip].id
    }

    fn get(t: &Timeline, id: Uuid) -> &Clip {
        t.clip(id).expect("the clip is on the timeline")
    }

    fn link(t: &mut Timeline, ids: &[Uuid]) {
        t.link_clips(ids).expect("linkable");
    }

    fn v(name: &str, clips: Vec<Clip>) -> Track {
        lane(StreamKind::Video, name, clips)
    }

    fn a(name: &str, clips: Vec<Clip>) -> Track {
        lane(StreamKind::Audio, name, clips)
    }

    /// The timeline as text: every clip's id, footage, place and fades, its link as the order the groups
    /// first appear in (the ids a cut makes are random).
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

    /// What plays where, whatever the clips are called and wherever they are joined: per track the
    /// stretches of one asset's footage that run on without a break, and where each starts.
    fn plays(t: &Timeline) -> String {
        let mut out = String::new();
        for track in &t.tracks {
            out += &format!("{}:", track.name);
            let mut run: Option<(Uuid, f64, f64, f64, f64)> = None;
            for c in &track.clips {
                run = match run {
                    Some((asset, start, end, s_in, s_out))
                        if asset == c.asset_id && (c.timeline_start - end).abs() < 1e-6 && (c.source_in - s_out).abs() < 1e-6 =>
                    {
                        Some((asset, start, c.timeline_end(), s_in, c.source_out))
                    }
                    Some((asset, start, end, s_in, s_out)) => {
                        out += &format!(
                            " [{} @{start:.6}..{end:.6} src {s_in:.6}..{s_out:.6}]",
                            &asset.simple().to_string()[..4]
                        );
                        Some((c.asset_id, c.timeline_start, c.timeline_end(), c.source_in, c.source_out))
                    }
                    None => Some((c.asset_id, c.timeline_start, c.timeline_end(), c.source_in, c.source_out)),
                };
            }
            if let Some((asset, start, end, s_in, s_out)) = run {
                out += &format!(
                    " [{} @{start:.6}..{end:.6} src {s_in:.6}..{s_out:.6}]",
                    &asset.simple().to_string()[..4]
                );
            }
            out += "\n";
        }
        out
    }

    fn cut(t: &mut Timeline, clip: Uuid, from: f64, to: f64) {
        t.cut_clip_range_linked(clip, from, to).expect("the cut goes through");
    }

    /// A restore of a cut named on the first track, the picture's.
    fn restore(t: &mut Timeline, asset: Uuid, from: f64, to: f64) -> Result<Restored> {
        let first = t.tracks[0].id;
        restore_on(t, asset, from, to, Some(first))
    }

    fn restore_on(t: &mut Timeline, asset: Uuid, from: f64, to: f64, track: Option<Uuid>) -> Result<Restored> {
        t.restore_source_range_linked(asset, from, to, true, &limits(&[asset]), track, &mut Vec::new())
    }

    fn refusal<T: std::fmt::Debug>(r: Result<T>) -> String {
        match r {
            Ok(v) => panic!("expected a refusal, got {v:?}"),
            Err(e) => e.to_string(),
        }
    }

    /// V1 `c` (X 0..10 at 0) and its sound `p` on A1 (the same), linked, then an interview-style neighbour on each
    /// track: a b-roll `k` on V1 with its own sound `ks`, linked, and an unlinked `z` far along A1.
    struct Scene {
        t: Timeline,
        x: Uuid,
        c: Uuid,
        p: Uuid,
        k: Uuid,
        ks: Uuid,
        z: Uuid,
    }

    fn scene() -> Scene {
        let (x, y, w) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let mut t = timeline(vec![
            v("V1", vec![clip(x, 0.0, 10.0, 0.0), clip(y, 20.0, 26.0, 10.0)]),
            a(
                "A1",
                vec![clip(x, 0.0, 10.0, 0.0), clip(y, 20.0, 26.0, 10.0), clip(w, 0.0, 5.0, 30.0)],
            ),
        ]);
        let (c, p, k, ks, z) = (
            id_of(&t, 0, 0),
            id_of(&t, 1, 0),
            id_of(&t, 0, 1),
            id_of(&t, 1, 1),
            id_of(&t, 1, 2),
        );
        link(&mut t, &[c, p]);
        link(&mut t, &[k, ks]);
        Scene { t, x, c, p, k, ks, z }
    }

    #[test]
    fn a_single_unlinked_clip_comes_back_as_it_was() {
        let (x, y) = (Uuid::new_v4(), Uuid::new_v4());
        let mut t = timeline(vec![v("V1", vec![clip(x, 0.0, 10.0, 0.0), clip(y, 40.0, 50.0, 10.0)])]);
        let original = t.clone();
        let c = id_of(&t, 0, 0);
        cut(&mut t, c, 4.0, 6.0);
        assert_eq!(t.tracks[0].clips.len(), 3);
        let r = restore(&mut t, x, 4.0, 6.0).unwrap();
        assert_eq!(shape(&t), shape(&original));
        assert!(r.closed);
        assert!((r.seconds - 2.0).abs() < 1e-9);
        assert_eq!(r.clips.len(), 1);
    }

    #[test]
    fn a_linked_pair_comes_back_in_step_with_everything_after_it() {
        let s = scene();
        let original = s.t.clone();
        let mut t = s.t;
        cut(&mut t, s.c, 4.0, 6.0);
        // The cut closed both tracks and took the b-roll and its sound up, the unlinked clip stayed.
        assert!((get(&t, s.k).timeline_start - 8.0).abs() < 1e-9);
        assert!((get(&t, s.ks).timeline_start - 8.0).abs() < 1e-9);
        assert!((get(&t, s.z).timeline_start - 30.0).abs() < 1e-9);
        let r = restore(&mut t, s.x, 4.0, 6.0).unwrap();
        assert_eq!(shape(&t), shape(&original));
        assert_eq!(r.clips.len(), 2);
        assert!(get(&t, s.p).link_id.is_some() && get(&t, s.p).link_id == get(&t, s.c).link_id);
    }

    #[test]
    fn a_cut_named_on_the_sound_is_not_put_back_as_if_it_were_named_on_the_picture() {
        let s = scene();
        let mut t = s.t;
        // An unlinked clip on V1 after the cut. Named on the sound, the cut closed A1 and moved on V1 only what is
        // linked, so the clip stood where it was; named on the picture, it moved up with everything else.
        let w = Uuid::new_v4();
        t.tracks[0].clips.push(clip(w, 0.0, 2.0, 16.0));
        t.tracks[0].sort_by_start();
        let original = t.clone();
        let (v1, a1) = (t.tracks[0].id, t.tracks[1].id);
        cut(&mut t, s.p, 4.0, 6.0);
        let cut_shape = shape(&t);
        assert!((t.tracks[0].clips.last().unwrap().timeline_start - 16.0).abs() < 1e-9);
        // Without a name the restore cannot tell, and says so, changing nothing.
        let err = refusal(restore_on(&mut t, s.x, 4.0, 6.0, None));
        assert!(err.contains("V1 or A1") && err.contains("say which track"), "{err}");
        assert_eq!(shape(&t), cut_shape);
        // Named on the picture it would be the cut of the picture undone: the clip would end up two seconds late.
        let mut wrong = t.clone();
        restore_on(&mut wrong, s.x, 4.0, 6.0, Some(v1)).unwrap();
        assert!((wrong.tracks[0].clips.last().unwrap().timeline_start - 18.0).abs() < 1e-9);
        // Named on the sound, as it was cut, it is the cut undone.
        restore_on(&mut t, s.x, 4.0, 6.0, Some(a1)).unwrap();
        assert_eq!(shape(&t), shape(&original));
    }

    #[test]
    fn which_track_the_cut_was_named_on_is_not_asked_when_it_makes_no_difference() {
        // Nothing unlinked comes after the cut on either track: the answer is the same, so it goes through.
        let s = scene();
        let mut base = s.t.clone();
        base.tracks[1].clips.retain(|c| c.id != s.z);
        let original = base.clone();
        for named in [s.c, s.p] {
            let mut t = base.clone();
            cut(&mut t, named, 4.0, 6.0);
            restore_on(&mut t, s.x, 4.0, 6.0, None).unwrap();
            assert_eq!(shape(&t), shape(&original));
        }
    }

    #[test]
    fn a_track_that_does_not_carry_the_pieces_cannot_be_the_one_it_was_cut_on() {
        let s = scene();
        let mut t = s.t;
        cut(&mut t, s.c, 4.0, 6.0);
        let err = refusal(restore_on(&mut t, s.x, 4.0, 6.0, Some(Uuid::new_v4())));
        assert!(err.contains("not found") || err.contains("track"), "{err}");
        t.tracks.push(v("V2", Vec::new()));
        let (v2, before) = (t.tracks[2].id, shape(&t));
        let err = refusal(restore_on(&mut t, s.x, 4.0, 6.0, Some(v2)));
        assert!(err.contains("V2 has no clip next to that range"), "{err}");
        assert_eq!(shape(&t), before);
    }

    /// A J-cut: the sound starts half a second before the picture, in step with it; the picture's first words are cut.
    fn j_cut_head() -> (Timeline, Uuid) {
        let x = Uuid::new_v4();
        let mut t = timeline(vec![
            v("V1", vec![clip(x, 2.0, 12.0, 0.5)]),
            a("A1", vec![clip(x, 1.5, 12.5, 0.0)]),
        ]);
        let (c, p) = (id_of(&t, 0, 0), id_of(&t, 1, 0));
        link(&mut t, &[c, p]);
        cut(&mut t, c, 2.0, 4.0);
        (t, x)
    }

    #[test]
    fn a_restore_that_works_on_one_track_only_is_refused_with_the_reason_of_the_others() {
        // The picture was cut at its head and its sound in two: put back as a cut made on the picture it is whole
        // again, put back as one made on the sound the picture's lone piece is not what that cut would have left.
        // The restore cannot tell, and that is not "the clips after it end up in different places": it says what
        // fails, for which track, and which would work.
        let (mut t, x) = j_cut_head();
        let (v1, a1) = (t.tracks[0].id, t.tracks[1].id);
        let before = shape(&t);
        let err = refusal(restore_on(&mut t, x, 2.0, 4.0, None));
        assert!(
            err.starts_with(
                "invalid argument: if the cut was made on A1: the linked clip on V1 was not cut the way the one on A1 was"
            ),
            "{err}"
        );
        assert!(
            err.contains("made on V1 it would be put back") && err.contains("undo the cut instead"),
            "{err}"
        );
        assert!(!err.contains("say which track") && !err.contains("different places"), "{err}");
        assert_eq!(shape(&t), before, "nothing changed");
        // Named, each is what it is: the one that works goes through, the other gives its own reason, unwrapped.
        let on_a1 = refusal(restore_on(&mut t.clone(), x, 2.0, 4.0, Some(a1)));
        assert!(
            on_a1.starts_with("invalid argument: the linked clip on V1 was not cut the way"),
            "{on_a1}"
        );
        restore_on(&mut t, x, 2.0, 4.0, Some(v1)).unwrap();
    }

    #[test]
    fn when_no_track_can_be_restored_the_reason_is_theirs_and_names_its_track_when_they_differ() {
        // Locked picture: named on V1 it is the track, named on A1 it is the partner — two sentences, the first track's.
        let s = scene();
        let mut t = s.t;
        cut(&mut t, s.c, 4.0, 6.0);
        t.tracks[0].locked = true;
        let before = shape(&t);
        let err = refusal(restore_on(&mut t, s.x, 4.0, 6.0, None));
        assert_eq!(err, "invalid argument: track V1 is locked", "it names its track already");
        assert_eq!(shape(&t), before);
        // A sentence that does not name the track it is for gets it named: the sound locked, the picture the first to try.
        let s = scene();
        let mut t = s.t;
        cut(&mut t, s.c, 4.0, 6.0);
        t.tracks[1].locked = true;
        let err = refusal(restore_on(&mut t, s.x, 4.0, 6.0, None));
        assert_eq!(
            err,
            "invalid argument: if the cut was made on V1: a linked clip is on locked track A1 — unlock it first"
        );
        // A linked reversed clip on a third track fails the same way whichever track it is named on: that sentence, as is.
        let s = scene();
        let mut t = s.t;
        let w = Uuid::new_v4();
        t.tracks.push(a("A2", vec![clip(w, 0.0, 10.0, 0.0)]));
        let q = t.tracks[2].clips[0].id;
        link(&mut t, &[s.c, s.p, q]);
        cut(&mut t, s.c, 4.0, 6.0);
        for c in &mut t.tracks[2].clips {
            c.speed = -1.0;
        }
        let err = refusal(restore_on(&mut t, s.x, 4.0, 6.0, None));
        assert!(err.contains("A2") && !err.contains("if the cut was made on"), "{err}");
    }

    #[test]
    fn a_restore_every_track_agrees_on_names_every_clip_any_of_them_would_flag() {
        // A sound that starts a second after its picture, the picture cut at its head: named on either track the
        // timeline comes out the same, and the clip that is not the named one is the one at risk — so both are listed.
        let x = Uuid::new_v4();
        let mut t = timeline(vec![
            v("V1", vec![clip(x, 0.0, 10.0, 0.0)]),
            a("A1", vec![clip(x, 1.0, 10.0, 1.0)]),
        ]);
        let (c, p) = (id_of(&t, 0, 0), id_of(&t, 1, 0));
        link(&mut t, &[c, p]);
        cut(&mut t, c, 0.0, 2.0);
        let (v1, a1) = (t.tracks[0].id, t.tracks[1].id);
        let (picture, sound) = (t.tracks[0].clips[0].id, t.tracks[1].clips[0].id);
        let (mut on_v1, mut on_a1, mut unnamed) = (t.clone(), t.clone(), t.clone());
        let r1 = restore_on(&mut on_v1, x, 0.0, 2.0, Some(v1)).unwrap();
        let r2 = restore_on(&mut on_a1, x, 0.0, 2.0, Some(a1)).unwrap();
        let r = restore_on(&mut unnamed, x, 0.0, 2.0, None).unwrap();
        assert_eq!(shape(&on_v1), shape(&on_a1));
        assert_eq!(shape(&unnamed), shape(&on_v1));
        assert_eq!(r1.edge_partners, vec![sound]);
        assert_eq!(r2.edge_partners, vec![picture]);
        assert_eq!(r.edge_partners, vec![picture, sound], "both, in timeline order");
        assert_eq!(r.clips.iter().map(|c| c.id).collect::<Vec<_>>(), vec![picture, sound]);
    }

    #[test]
    fn a_cut_at_the_head_of_a_clip_comes_back_at_the_head() {
        let s = scene();
        let original = s.t.clone();
        let mut t = s.t;
        cut(&mut t, s.c, 0.0, 2.0);
        assert!((get(&t, s.c).source_in - 2.0).abs() < 1e-9);
        let r = restore(&mut t, s.x, 0.0, 2.0).unwrap();
        assert!(!r.closed);
        assert_eq!(shape(&t), shape(&original));
    }

    #[test]
    fn a_cut_at_the_tail_of_a_clip_comes_back_at_the_tail() {
        let s = scene();
        let original = s.t.clone();
        let mut t = s.t;
        cut(&mut t, s.c, 8.0, 10.0);
        assert!((get(&t, s.k).timeline_start - 8.0).abs() < 1e-9);
        let r = restore(&mut t, s.x, 8.0, 10.0).unwrap();
        assert!(!r.closed);
        assert_eq!(shape(&t), shape(&original));
    }

    #[test]
    fn a_cut_over_the_whole_clip_but_its_edges_is_put_back_in_two_halves_too() {
        let s = scene();
        let original = s.t.clone();
        let mut t = s.t;
        cut(&mut t, s.c, 1.0, 9.0);
        restore(&mut t, s.x, 1.0, 4.0).unwrap();
        restore(&mut t, s.x, 4.0, 9.0).unwrap();
        assert_eq!(shape(&t), shape(&original));
    }

    #[test]
    fn a_partial_restore_comes_back_from_either_end_of_the_cut() {
        let s = scene();
        let original = s.t.clone();
        // From the front: the clip before grows, the rest of the cut stays out.
        let mut t = s.t.clone();
        cut(&mut t, s.c, 3.0, 8.0);
        let r = restore(&mut t, s.x, 3.0, 5.0).unwrap();
        assert!(!r.closed);
        assert_eq!(t.tracks[0].clips.len(), 3);
        assert!((get(&t, s.c).source_out - 5.0).abs() < 1e-9);
        assert!(
            (get(&t, s.k).timeline_start - 7.0).abs() < 1e-9,
            "the rest moves by what came back"
        );
        assert!((get(&t, s.ks).timeline_start - 7.0).abs() < 1e-9);
        restore(&mut t, s.x, 5.0, 8.0).unwrap();
        assert_eq!(shape(&t), shape(&original));
        // From the back.
        let mut t = s.t.clone();
        cut(&mut t, s.c, 3.0, 8.0);
        restore(&mut t, s.x, 6.0, 8.0).unwrap();
        assert_eq!(t.tracks[0].clips.len(), 3);
        assert!((t.tracks[0].clips[1].source_in - 6.0).abs() < 1e-9);
        assert!((get(&t, s.k).timeline_start - 7.0).abs() < 1e-9);
        assert!((get(&t, s.z).timeline_start - 30.0).abs() < 1e-9);
        restore(&mut t, s.x, 3.0, 6.0).unwrap();
        assert_eq!(shape(&t), shape(&original));
    }

    #[test]
    fn a_cut_across_two_clips_of_one_footage_comes_back_playing_the_same() {
        let x = Uuid::new_v4();
        let mut t = timeline(vec![
            v("V1", vec![clip(x, 0.0, 10.0, 0.0), clip(x, 10.0, 20.0, 10.0)]),
            a("A1", vec![clip(x, 0.0, 10.0, 0.0), clip(x, 10.0, 20.0, 10.0)]),
        ]);
        let ids: Vec<Uuid> = (0..2)
            .flat_map(|tr| (0..2).map(move |c| (tr, c)))
            .map(|(tr, c)| id_of(&t, tr, c))
            .collect();
        link(&mut t, &[ids[0], ids[2]]);
        link(&mut t, &[ids[1], ids[3]]);
        let original = t.clone();
        // The transcript's cut: one op per clip the span touches, the later clip first.
        cut(&mut t, ids[1], 10.0, 12.0);
        cut(&mut t, ids[0], 8.0, 10.0);
        restore(&mut t, x, 8.0, 12.0).unwrap();
        assert_eq!(plays(&t), plays(&original));
    }

    #[test]
    fn a_partner_of_another_asset_loses_and_regains_the_same_moment() {
        let (x, y) = (Uuid::new_v4(), Uuid::new_v4());
        // A sound recorded apart, leading the picture: the same moment sits at other places in the two files.
        let mut t = timeline(vec![
            v("V1", vec![clip(x, 0.0, 10.0, 2.0)]),
            a("A1", vec![clip(y, 3.0, 15.0, 0.0)]),
        ]);
        let (c, p) = (id_of(&t, 0, 0), id_of(&t, 1, 0));
        link(&mut t, &[c, p]);
        let original = t.clone();
        cut(&mut t, c, 4.0, 6.0);
        assert_eq!(t.tracks[1].clips.len(), 2);
        assert!((t.tracks[1].clips[0].source_out - 9.0).abs() < 1e-9 && (t.tracks[1].clips[1].source_in - 11.0).abs() < 1e-9);
        restore(&mut t, x, 4.0, 6.0).unwrap();
        assert_eq!(shape(&t), shape(&original));
    }

    #[test]
    fn a_linked_clip_wholly_after_the_cut_follows_and_joins_the_clip() {
        let x = Uuid::new_v4();
        let w = Uuid::new_v4();
        let mut t = timeline(vec![
            v("V1", vec![clip(x, 0.0, 10.0, 0.0)]),
            a("A1", vec![clip(x, 0.0, 10.0, 0.0)]),
            a("A2", vec![clip(w, 0.0, 3.0, 8.0)]),
        ]);
        let ids = [id_of(&t, 0, 0), id_of(&t, 1, 0), id_of(&t, 2, 0)];
        link(&mut t, &ids);
        let original = t.clone();
        cut(&mut t, ids[0], 2.0, 4.0);
        assert!((get(&t, ids[2]).timeline_start - 6.0).abs() < 1e-9);
        restore(&mut t, x, 2.0, 4.0).unwrap();
        assert_eq!(shape(&t), shape(&original));
    }

    #[test]
    fn a_linked_clip_wholly_before_the_cut_is_left_alone() {
        let x = Uuid::new_v4();
        let w = Uuid::new_v4();
        let mut t = timeline(vec![
            v("V1", vec![clip(x, 0.0, 10.0, 0.0)]),
            a("A1", vec![clip(x, 0.0, 10.0, 0.0)]),
            a("A2", vec![clip(w, 0.0, 1.0, 0.5)]),
        ]);
        let ids = [id_of(&t, 0, 0), id_of(&t, 1, 0), id_of(&t, 2, 0)];
        link(&mut t, &ids);
        let original = t.clone();
        cut(&mut t, ids[0], 4.0, 6.0);
        restore(&mut t, x, 4.0, 6.0).unwrap();
        assert_eq!(shape(&t), shape(&original));
    }

    #[test]
    fn a_restore_leaves_everything_as_it_was_when_it_is_refused() {
        let mut s = scene();
        cut(&mut s.t, s.c, 4.0, 6.0);
        let before = shape(&s.t);
        let err = refusal(restore(&mut s.t, s.x, 4.5, 5.5));
        assert!(err.contains("no clip ends where that range starts"), "{err}");
        assert_eq!(shape(&s.t), before);
    }

    // ---- refusals --------------------------------------------------------------

    #[test]
    fn a_range_that_is_still_on_the_timeline_is_not_missing() {
        let s = scene();
        let mut t = s.t;
        let err = refusal(restore(&mut t, s.x, 3.0, 5.0));
        assert!(err.contains("still shows part of that range"), "{err}");
        cut(&mut t, s.c, 4.0, 6.0);
        // One word of it back, the next one asked for beside it: shown now.
        restore(&mut t, s.x, 4.0, 5.0).unwrap();
        let err = refusal(restore(&mut t, s.x, 4.5, 6.0));
        assert!(err.contains("still shows"), "{err}");
    }

    #[test]
    fn a_range_with_no_clip_next_to_it_is_refused() {
        let s = scene();
        let mut t = s.t;
        cut(&mut t, s.c, 2.0, 8.0);
        let err = refusal(restore(&mut t, s.x, 4.0, 6.0));
        assert!(err.contains("no clip ends where that range starts"), "{err}");
        let nothing = Uuid::new_v4();
        let err = refusal(t.restore_source_range_linked(nothing, 1.0, 2.0, true, &SourceLimits::new(), None, &mut Vec::new()));
        assert!(err.contains("no clip of that footage"), "{err}");
    }

    #[test]
    fn an_empty_or_backwards_or_infinite_range_is_refused() {
        let s = scene();
        let mut t = s.t;
        for (from, to, says) in [
            (5.0, 5.0, "empty"),
            (6.0, 4.0, "before it starts"),
            (f64::NAN, 4.0, "finite"),
            (1.0, f64::INFINITY, "finite"),
        ] {
            let err = refusal(restore(&mut t, s.x, from, to));
            assert!(err.contains(says), "{from}..{to}: {err}");
        }
    }

    #[test]
    fn clips_that_do_not_play_plainly_are_refused() {
        for (what, says) in [
            ("reverse", "plays in reverse"),
            ("speed", "another speed"),
            ("ramp", "speed ramp"),
        ] {
            let s = scene();
            let mut t = s.t;
            cut(&mut t, s.c, 4.0, 6.0);
            let head = t.tracks[0].clips[0].id;
            let c = t.clip_mut(head).unwrap();
            match what {
                "reverse" => c.speed = -1.0,
                "speed" => c.speed = 2.0,
                "ramp" => {
                    c.speed_ramp = vec![
                        SpeedKey {
                            time: 0.0,
                            speed: 1.0,
                            easing: RampEasing::Linear,
                        },
                        SpeedKey {
                            time: 2.0,
                            speed: 2.0,
                            easing: RampEasing::Linear,
                        },
                    ];
                }
                _ => unreachable!("every case is handled above"),
            }
            let before = shape(&t);
            let err = refusal(restore(&mut t, s.x, 4.0, 6.0));
            assert!(err.contains(says), "{what}: {err}");
            assert_eq!(shape(&t), before);
        }
    }

    #[test]
    fn a_locked_track_refuses_for_the_named_clip_and_for_a_partner() {
        for track in [0, 1] {
            let s = scene();
            let mut t = s.t;
            cut(&mut t, s.c, 4.0, 6.0);
            t.tracks[track].locked = true;
            let err = refusal(restore(&mut t, s.x, 4.0, 6.0));
            assert!(err.contains("locked"), "{err}");
        }
    }

    #[test]
    fn two_halves_that_differ_or_carry_a_fade_are_not_one_cut() {
        let s = scene();
        let mut base = s.t;
        cut(&mut base, s.c, 4.0, 6.0);
        // The look of one half changed since.
        let mut t = base.clone();
        let tail = t.tracks[0].clips[1].id;
        t.clip_mut(tail).unwrap().volume = 0.4;
        let err = refusal(restore(&mut t, s.x, 4.0, 6.0));
        assert!(err.contains("differ"), "{err}");
        // A fade at the cut.
        let mut t = base.clone();
        t.clip_mut(s.c).unwrap().fade_out = 0.2;
        let err = refusal(restore(&mut t, s.x, 4.0, 6.0));
        assert!(err.contains("fade or a transition"), "{err}");
        // The partner's halves differ.
        let mut t = base.clone();
        let tail = t.tracks[1].clips[1].id;
        t.clip_mut(tail).unwrap().volume = 0.4;
        let err = refusal(restore(&mut t, s.x, 4.0, 6.0));
        assert!(err.contains("differ"), "{err}");
    }

    #[test]
    fn two_halves_that_are_not_side_by_side_are_not_one_cut() {
        let s = scene();
        let mut t = s.t;
        cut(&mut t, s.c, 4.0, 6.0);
        let tail = t.tracks[0].clips[1].id;
        t.clip_mut(tail).unwrap().timeline_start += 1.0;
        let err = refusal(restore(&mut t, s.x, 4.0, 6.0));
        assert!(err.contains("not side by side"), "{err}");
    }

    #[test]
    fn a_partner_not_cut_the_same_way_is_refused() {
        // The sound lost another stretch than the picture.
        let s = scene();
        let mut t = s.t.clone();
        cut(&mut t, s.c, 4.0, 6.0);
        let tail = t.tracks[1].clips[1].id;
        t.clip_mut(tail).unwrap().source_in += 0.5;
        let err = refusal(restore(&mut t, s.x, 4.0, 6.0));
        assert!(err.contains("another stretch"), "{err}");
        // Only one half of the sound is where the cut is.
        let mut t = s.t_with_cut(4.0, 6.0);
        let tail = t.tracks[1].clips[1].id;
        t.clip_mut(tail).unwrap().timeline_start += 1.0;
        let err = refusal(restore(&mut t, s.x, 4.0, 6.0));
        assert!(err.contains("not cut the way"), "{err}");
        // The sound runs through the place of the cut.
        let mut t = s.t_with_cut(4.0, 6.0);
        let head = t.tracks[1].clips[0].id;
        t.clip_mut(head).unwrap().timeline_start += 1.0;
        let err = refusal(restore(&mut t, s.x, 4.0, 6.0));
        assert!(err.contains("runs through the cut"), "{err}");
    }

    impl Scene {
        fn t_with_cut(&self, from: f64, to: f64) -> Timeline {
            let mut t = self.t.clone();
            cut(&mut t, self.c, from, to);
            t
        }
    }

    #[test]
    fn another_track_of_the_footage_at_the_range_that_is_not_linked_is_refused() {
        let x = Uuid::new_v4();
        let mut t = timeline(vec![
            v("V1", vec![clip(x, 0.0, 10.0, 0.0)]),
            a("A1", vec![clip(x, 0.0, 10.0, 0.0)]),
        ]);
        let (c, p) = (id_of(&t, 0, 0), id_of(&t, 1, 0));
        // Two unlinked clips of the same footage, each cut on its own.
        cut(&mut t, c, 4.0, 6.0);
        cut(&mut t, p, 4.0, 6.0);
        let before = shape(&t);
        let err = refusal(restore(&mut t, x, 4.0, 6.0));
        assert!(err.contains("not linked to this cut"), "{err}");
        let first = t.tracks[0].id;
        assert_eq!(shape(&t), before);
        // With links off only the named track is put back.
        let r = t
            .restore_source_range_linked(x, 4.0, 6.0, false, &limits(&[x]), Some(first), &mut Vec::new())
            .unwrap();
        assert_eq!(r.clips.len(), 1);
        assert_eq!(t.tracks[0].clips.len(), 1);
        assert_eq!(t.tracks[1].clips.len(), 2);
    }

    #[test]
    fn two_clips_ending_at_the_range_on_one_track_are_ambiguous() {
        let x = Uuid::new_v4();
        let mut t = timeline(vec![v("V1", vec![clip(x, 0.0, 4.0, 0.0), clip(x, 2.0, 4.0, 4.0)])]);
        let err = refusal(restore(&mut t, x, 4.0, 6.0));
        assert!(err.contains("2 clips on V1 end at that range"), "{err}");
    }

    #[test]
    fn footage_that_does_not_reach_is_refused() {
        let x = Uuid::new_v4();
        let mut t = timeline(vec![v("V1", vec![clip(x, 0.0, 10.0, 0.0)])]);
        let lim: SourceLimits = [(x, 12.0)].into();
        let err = refusal(t.restore_source_range_linked(x, 10.0, 14.0, true, &lim, None, &mut Vec::new()));
        assert!(err.contains("footage ends at"), "{err}");
        let mut t = timeline(vec![v("V1", vec![clip(x, 5.0, 10.0, 0.0)])]);
        t.restore_source_range_linked(x, 2.0, 5.0, true, &lim, None, &mut Vec::new())
            .unwrap();
        assert!((t.tracks[0].clips[0].source_in - 2.0).abs() < 1e-9);
    }

    #[test]
    fn a_sound_that_would_run_into_an_unlinked_clip_refuses_and_names_the_lane() {
        let x = Uuid::new_v4();
        let w = Uuid::new_v4();
        let mut t = timeline(vec![
            v("V1", vec![clip(x, 0.0, 10.0, 0.0)]),
            a("A1", vec![clip(x, 0.0, 10.0, 0.0)]),
        ]);
        let (c, p) = (id_of(&t, 0, 0), id_of(&t, 1, 0));
        link(&mut t, &[c, p]);
        // The cut of the picture's tail takes the sound's too; an unlinked clip then sits where the sound ended.
        cut(&mut t, c, 7.0, 10.0);
        t.tracks[1].clips.push(clip(w, 0.0, 2.0, 8.0));
        t.tracks[1].sort_by_start();
        let before = shape(&t);
        let err = refusal(restore(&mut t, x, 7.0, 10.0));
        assert!(err.contains("another clip on A1"), "{err}");
        assert_eq!(shape(&t), before);
    }

    #[test]
    fn a_locked_track_a_linked_clip_would_have_to_move_on_refuses() {
        let s = scene();
        let mut t = s.t;
        cut(&mut t, s.c, 4.0, 6.0);
        t.tracks[1].locked = true;
        let err = refusal(restore(&mut t, s.x, 4.0, 6.0));
        assert!(err.contains("locked"), "{err}");
    }

    // ---- a cut at a clip's edge: the range comes back, a partner's earlier trim is not known -------------

    /// V1 `c` (x 0..10 at 0) and its sound `p` (x 1..9 at 1: it starts later and ends earlier than the picture).
    fn short_sound() -> (Timeline, Uuid, Uuid, Uuid) {
        let x = Uuid::new_v4();
        let mut t = timeline(vec![
            v("V1", vec![clip(x, 0.0, 10.0, 0.0)]),
            a("A1", vec![clip(x, 1.0, 9.0, 1.0)]),
        ]);
        let (c, p) = (id_of(&t, 0, 0), id_of(&t, 1, 0));
        link(&mut t, &[c, p]);
        (t, x, c, p)
    }

    #[test]
    fn a_partner_shorter_than_the_picture_gets_the_range_at_an_edge_and_is_reported() {
        let (t, x, c, p) = short_sound();
        // Tail: the sound had 1..9, lost 8..9 with the picture's 8..10, and now has the whole range back.
        let mut tail = t.clone();
        cut(&mut tail, c, 8.0, 10.0);
        assert!((get(&tail, p).source_out - 8.0).abs() < 1e-9);
        let r = restore(&mut tail, x, 8.0, 10.0).unwrap();
        assert!((get(&tail, c).source_out - 10.0).abs() < 1e-9, "the picture is as it was");
        assert!(
            (get(&tail, p).source_out - 10.0).abs() < 1e-9,
            "the sound has the range it was asked for"
        );
        assert_eq!(r.edge_partners, vec![p], "and the caller is told it may be more than it had");
        // Head: the sound had 1..9 at 1, and now starts with the range.
        let mut head = t;
        cut(&mut head, c, 0.0, 2.0);
        let r = restore(&mut head, x, 0.0, 2.0).unwrap();
        assert!((get(&head, c).source_in).abs() < 1e-9);
        assert!((get(&head, p).source_in).abs() < 1e-9 && get(&head, p).timeline_start.abs() < 1e-9);
        assert_eq!(r.edge_partners, vec![p]);
    }

    #[test]
    fn a_partner_shorter_than_the_picture_is_exact_when_the_cut_is_in_the_middle() {
        let (t, x, c, _) = short_sound();
        let mut cut_t = t.clone();
        cut(&mut cut_t, c, 4.0, 6.0);
        let r = restore(&mut cut_t, x, 4.0, 6.0).unwrap();
        assert_eq!(shape(&cut_t), shape(&t));
        assert!(r.edge_partners.is_empty());
    }

    #[test]
    fn a_partner_of_other_footage_or_out_of_step_is_refused_at_an_edge_and_exact_in_the_middle() {
        let (x, y) = (Uuid::new_v4(), Uuid::new_v4());
        for (what, sound) in [
            ("other footage", clip(y, 3.0, 13.0, 0.0)),
            ("out of step", clip(x, 12.0, 19.5, 1.0)),
        ] {
            let mut t = timeline(vec![v("V1", vec![clip(x, 0.0, 10.0, 0.0)]), a("A1", vec![sound])]);
            let (c, p) = (id_of(&t, 0, 0), id_of(&t, 1, 0));
            link(&mut t, &[c, p]);
            let original = t.clone();
            let mut mid = t.clone();
            cut(&mut mid, c, 4.0, 6.0);
            restore(&mut mid, x, 4.0, 6.0).unwrap();
            assert_eq!(shape(&mid), shape(&original), "{what}: a cut in the middle is exact");
            for (from, to) in [(0.0, 2.0), (8.0, 10.0)] {
                let mut edge = t.clone();
                cut(&mut edge, c, from, to);
                let before = shape(&edge);
                let err = refusal(restore(&mut edge, x, from, to));
                assert!(err.contains("other footage") && err.contains("undo the cut"), "{what}: {err}");
                assert_eq!(shape(&edge), before);
            }
        }
    }

    #[test]
    fn a_partner_that_ended_inside_the_cut_or_was_swallowed_by_it_is_said_or_gone() {
        let x = Uuid::new_v4();
        // The sound ends inside the stretch: how far it went is not known, so the cut is not put back.
        let mut t = timeline(vec![
            v("V1", vec![clip(x, 0.0, 10.0, 0.0)]),
            a("A1", vec![clip(x, 0.0, 5.0, 0.0)]),
        ]);
        let (c, p) = (id_of(&t, 0, 0), id_of(&t, 1, 0));
        link(&mut t, &[c, p]);
        cut(&mut t, c, 4.0, 6.0);
        let before = shape(&t);
        let err = refusal(restore(&mut t, x, 4.0, 6.0));
        assert!(err.contains("ends or begins inside the cut"), "{err}");
        assert_eq!(shape(&t), before);
        // A sound inside the stretch is gone with it, and no trace says it was there: the picture comes back.
        let mut t = timeline(vec![
            v("V1", vec![clip(x, 0.0, 10.0, 0.0)]),
            a("A1", vec![clip(x, 4.2, 5.2, 4.2)]),
        ]);
        let (c, p) = (id_of(&t, 0, 0), id_of(&t, 1, 0));
        link(&mut t, &[c, p]);
        cut(&mut t, c, 4.0, 6.0);
        assert!(t.clip(p).is_none() && t.tracks[1].clips.is_empty());
        let r = restore(&mut t, x, 4.0, 6.0).unwrap();
        assert_eq!(r.clips.len(), 1);
        assert!(t.tracks[1].clips.is_empty());
        assert!((get(&t, c).source_out - 10.0).abs() < 1e-9);
    }

    #[test]
    fn a_sound_that_leads_the_picture_comes_back_whole_at_the_pictures_head() {
        // A J-cut: the sound starts half a second before the picture, in step with it. The cut of the picture's
        // first words cuts the sound in two; one half is the sound's own and no longer linked to the picture.
        let x = Uuid::new_v4();
        let mut t = timeline(vec![
            v("V1", vec![clip(x, 2.0, 12.0, 0.5)]),
            a("A1", vec![clip(x, 1.5, 12.5, 0.0)]),
        ]);
        let (c, p) = (id_of(&t, 0, 0), id_of(&t, 1, 0));
        link(&mut t, &[c, p]);
        let original = t.clone();
        cut(&mut t, c, 2.0, 4.0);
        assert_eq!(t.tracks[1].clips.len(), 2, "the sound is in two");
        let r = restore(&mut t, x, 2.0, 4.0).unwrap();
        assert_eq!(shape(&t), shape(&original));
        assert!(
            r.edge_partners.is_empty(),
            "exact: both halves of the sound said what was cut"
        );
        assert_eq!(r.clips.len(), 2);
    }

    #[test]
    fn a_sound_that_trails_the_picture_comes_back_whole_at_the_pictures_tail() {
        let x = Uuid::new_v4();
        let mut t = timeline(vec![
            v("V1", vec![clip(x, 2.0, 12.0, 0.5)]),
            a("A1", vec![clip(x, 1.5, 12.5, 0.0)]),
        ]);
        let (c, p) = (id_of(&t, 0, 0), id_of(&t, 1, 0));
        link(&mut t, &[c, p]);
        let original = t.clone();
        cut(&mut t, c, 10.0, 12.0);
        assert_eq!(t.tracks[1].clips.len(), 2);
        let r = restore(&mut t, x, 10.0, 12.0).unwrap();
        assert_eq!(shape(&t), shape(&original));
        assert!(r.edge_partners.is_empty());
    }

    #[test]
    fn the_other_half_of_a_sound_that_is_linked_elsewhere_is_not_joined_blindly() {
        let x = Uuid::new_v4();
        let w = Uuid::new_v4();
        let mut t = timeline(vec![
            v("V1", vec![clip(x, 2.0, 12.0, 0.5)]),
            a("A1", vec![clip(x, 1.5, 12.5, 0.0)]),
            a("A2", vec![clip(w, 0.0, 1.0, 0.0)]),
        ]);
        let (c, p, q) = (id_of(&t, 0, 0), id_of(&t, 1, 0), id_of(&t, 2, 0));
        link(&mut t, &[c, p]);
        cut(&mut t, c, 2.0, 4.0);
        // The sound's first half is linked to something of its own now.
        let head = t.tracks[1].clips[0].id;
        link(&mut t, &[head, q]);
        let before = shape(&t);
        let err = refusal(restore(&mut t, x, 2.0, 4.0));
        assert!(err.contains("A1 was cut in two") && err.contains("undo the cut"), "{err}");
        assert_eq!(shape(&t), before);
    }

    // ---- animation ------------------------------------------------------------------------------------

    /// A clip 0..10 with keys before, inside and after any cut: its transform keyed at 1, 5 and 9 seconds, its
    /// volume keyed at 2 and 7, and a sway.
    fn keyed(asset: Uuid, source_in: f64, source_out: f64, at: f64) -> Clip {
        let mut c = clip(asset, source_in, source_out, at);
        c.keyframes = [1.0, 5.0, 9.0]
            .iter()
            .map(|t| {
                Keyframe::from_transform(
                    *t,
                    &Transform {
                        scale: 1.0 + t / 10.0,
                        pos_x: *t,
                        ..Transform::default()
                    },
                )
            })
            .collect();
        c.channels = vec![PropertyTrack {
            prop: Property::Volume,
            keys: vec![PropertyKey::new(2.0, 0.5), PropertyKey::new(7.0, 1.0)],
        }];
        c.behaviors = vec![Behavior::Sway {
            amount: 3.0,
            speed: 0.5,
            phase: 0.25,
        }];
        c
    }

    /// Whether two timelines say the same, clips' names, links and animation included, to within rounding.
    fn identical(a: &Timeline, b: &Timeline) -> bool {
        same(&serde_json::to_value(a).unwrap(), &serde_json::to_value(b).unwrap())
    }

    fn keyed_pair() -> (Timeline, Uuid, Uuid, Uuid) {
        let x = Uuid::new_v4();
        let mut t = timeline(vec![
            v("V1", vec![keyed(x, 0.0, 10.0, 0.0)]),
            a("A1", vec![keyed(x, 0.0, 10.0, 0.0)]),
        ]);
        let (c, p) = (id_of(&t, 0, 0), id_of(&t, 1, 0));
        link(&mut t, &[c, p]);
        (t, x, c, p)
    }

    #[test]
    fn an_animated_clip_cut_in_the_middle_comes_back_with_every_key() {
        // Keys before, inside and after the range, and a range with all of them after it, and one with all before.
        for (from, to) in [
            (2.0, 3.0),
            (4.0, 6.0),
            (7.0, 9.5),
            (0.5, 1.5),
            (0.2, 0.8),
            (9.2, 9.8),
            (1.5, 8.5),
        ] {
            let (t, x, c, _) = keyed_pair();
            let original = t.clone();
            let mut cut_t = t;
            cut(&mut cut_t, c, from, to);
            assert!(!identical(&cut_t, &original));
            restore(&mut cut_t, x, from, to).unwrap_or_else(|e| panic!("{from}..{to}: {e}"));
            assert!(
                identical(&cut_t, &original),
                "{from}..{to} did not give back the clip and its keys"
            );
        }
    }

    #[test]
    fn the_back_of_a_larger_cut_in_an_animated_clip_says_to_restore_the_front_first_and_that_works() {
        let (t, x, c, _) = keyed_pair();
        let mut cut_t = t.clone();
        cut(&mut cut_t, c, 3.0, 7.0);
        let before = shape(&cut_t);
        // The back of the cut has the animated tail next to it and nothing before: the head holds the keys.
        let err = refusal(restore(&mut cut_t, x, 5.0, 7.0));
        assert!(
            err.contains("is animated") && err.contains("restore that first") && err.contains("otherwise undo the cut instead"),
            "{err}"
        );
        assert_eq!(shape(&cut_t), before);
        // The front comes back onto the head, which keeps its animation whole; then the rest joins the two.
        restore(&mut cut_t, x, 3.0, 5.0).unwrap();
        restore(&mut cut_t, x, 5.0, 7.0).unwrap();
        assert!(identical(&cut_t, &t));
    }

    #[test]
    fn an_animated_clip_cut_at_its_tail_comes_back_but_one_cut_at_its_head_does_not() {
        let (t, x, c, _) = keyed_pair();
        let mut tail = t.clone();
        cut(&mut tail, c, 8.0, 10.0);
        restore(&mut tail, x, 8.0, 10.0).unwrap();
        assert!(identical(&tail, &t));
        // The head: the cut shifted the keys onto what is left and dropped the ones before it.
        let mut head = t;
        cut(&mut head, c, 0.0, 2.0);
        let before = shape(&head);
        let err = refusal(restore(&mut head, x, 0.0, 2.0));
        assert!(err.contains("is animated") && err.contains("undo the cut"), "{err}");
        assert_eq!(shape(&head), before);
    }

    #[test]
    fn a_tail_that_is_not_what_the_cut_made_of_the_head_is_refused_and_says_so() {
        let (t, x, c, _) = keyed_pair();
        let mut cut_t = t;
        cut(&mut cut_t, c, 4.0, 6.0);
        // A key of the second half moved since.
        let tail = cut_t.tracks[0].clips[1].id;
        cut_t.clip_mut(tail).unwrap().keyframes[0].pos_x += 5.0;
        let err = refusal(restore(&mut cut_t, x, 4.0, 6.0));
        assert!(err.contains("differ") && err.contains("animation"), "{err}");
    }

    #[test]
    fn plain_clips_are_not_called_animated() {
        let s = scene();
        let mut t = s.t;
        cut(&mut t, s.c, 4.0, 6.0);
        // A key that only the head has: not a plain clip, and the message is about the animation.
        let head = t.tracks[0].clips[0].id;
        t.clip_mut(head).unwrap().keyframes = vec![Keyframe::from_transform(0.0, &Transform::default())];
        let err = refusal(restore(&mut t, s.x, 4.0, 6.0));
        assert!(err.contains("animation") && !err.contains("plainly"), "{err}");
    }

    #[test]
    fn the_plan_names_the_clip_that_grows_and_the_clips_that_join_it() {
        let x = Uuid::new_v4();
        let w = Uuid::new_v4();
        let mut t = timeline(vec![
            v("V1", vec![clip(x, 0.0, 10.0, 0.0)]),
            a("A1", vec![clip(x, 0.0, 10.0, 0.0)]),
            a("A2", vec![clip(w, 0.0, 3.0, 8.0)]),
        ]);
        let ids = [id_of(&t, 0, 0), id_of(&t, 1, 0), id_of(&t, 2, 0)];
        link(&mut t, &ids);
        cut(&mut t, ids[0], 2.0, 4.0);
        let plan = t.restore_plan(x, 2.0, 4.0, true, &limits(&[x, w]), None).unwrap();
        assert_eq!(plan.named_clip(), ids[0]);
        assert_eq!(plan.anchors(), vec![ids[0], ids[2]]);
        assert!((plan.seconds() - 2.0).abs() < 1e-9);
    }
}
