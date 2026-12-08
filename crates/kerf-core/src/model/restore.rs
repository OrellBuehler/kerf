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
//! The track the pieces are on is the **named** one — the first track, in track order, that has
//! them, which is the track the transcript's cut names — and everything after the seam on it moves
//! later by the length the range plays for. On every other track only what the cut moved goes back:
//! the **linked** pieces of the same cut (the partner's two halves are put together, or grown the
//! same way, by the length of the stretch, in their own source time) and, through the sync lock, the
//! linked clips after them. An unlinked clip on a partner's track stays where it was, as it did in
//! the cut. Never rippled, whatever the ripple mode: it opens its own space, as the cut closed it.
//!
//! # What it refuses
//!
//! Anything the cut would not have left, because putting it back would be a guess: a clip that is
//! reversed, at another speed, ramped or animated (the cut re-times animation, which cannot be
//! undone), a generated clip; two pieces that differ in more than the marks a cut leaves (a fade out
//! before it, a fade in or transition after it); a partner that is not cut the same way (one half
//! missing, another stretch removed, running through the cut, not linked to it); another track that
//! also ends or begins at the range without being part of the cut; a clip that would run into one it
//! is not linked to; footage that does not reach; a locked track.
//!
//! What it cannot tell is only what the cut did not leave: a linked clip that happened to start or
//! end exactly at the cut is treated as cut, and a partner a cut swallowed whole is gone for good.

use super::links::locked_partner;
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
    /// The clips it came back in, as they are now: the named track's first, then each partner's.
    pub clips: Vec<Clip>,
}

fn window(c: &Clip) -> (f64, f64) {
    (c.source_in.min(c.source_out), c.source_in.max(c.source_out))
}

/// Whether a clip carries any animation: a cut re-times it onto the piece after the cut, which cannot be
/// undone exactly.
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
    } else if animated(c) {
        "is animated"
    } else {
        return Ok(());
    };
    Err(Error::InvalidArgument(format!(
        "the clip on {} {why}, and a cut in a clip that does not play plainly forward at normal speed cannot be put back exactly",
        track.name
    )))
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
    /// `footage` is how far each asset's footage reaches. Changes nothing.
    pub fn restore_plan(&self, asset: Uuid, from: f64, to: f64, links: bool, footage: &SourceLimits) -> Result<RestorePlan> {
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

        let sites: Vec<(usize, Vec<Uuid>, Vec<Uuid>)> = (0..self.tracks.len())
            .map(|ti| {
                let (b, a) = self.next_to(ti, asset, from, to);
                (ti, b, a)
            })
            .filter(|(_, b, a)| !b.is_empty() || !a.is_empty())
            .collect();
        let Some((ti, before, after)) = sites.first().cloned() else {
            return Err(Error::InvalidArgument(
                "no clip ends where that range starts or begins where it ends: a range comes back next to footage that is still on the timeline, from one end of the cut"
                    .to_string(),
            ));
        };
        let track = &self.tracks[ti];
        for (what, ids) in [("end", &before), ("begin", &after)] {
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
                if look(b) != look(a) {
                    return Err(Error::InvalidArgument(format!(
                        "the clips either side of the cut on {} differ (volume, effects, colour or the like), and putting it back would have to pick one",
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
        };
        if links {
            self.plan_partners(&mut plan, ti, footage, &sites)?;
        }
        Ok(plan)
    }

    /// The partners of the pieces a restore is named on: what the cut took out of their tracks too.
    fn plan_partners(
        &self,
        plan: &mut RestorePlan,
        named: usize,
        footage: &SourceLimits,
        sites: &[(usize, Vec<Uuid>, Vec<Uuid>)],
    ) -> Result<()> {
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
                    Side::Before => {
                        let c = l.expect("touches");
                        if c.source_out + amount > footage.get(&c.asset_id).copied().unwrap_or(f64::INFINITY) + SEAM {
                            return Err(Error::InvalidArgument(format!(
                                "the footage of the linked clip on {} does not reach far enough to put the range back",
                                track.name
                            )));
                        }
                        seam.before = Some(c.id);
                    }
                    Side::After => {
                        let c = r.expect("touches");
                        if c.source_in - amount < -SEAM {
                            return Err(Error::InvalidArgument(format!(
                                "the footage of the linked clip on {} does not reach far enough back to put the range back",
                                track.name
                            )));
                        }
                        seam.after = Some(c.id);
                    }
                    Side::Both => {
                        let (c, d) = (l.expect("touches"), r.expect("touches"));
                        if c.asset_id != d.asset_id || ((d.source_in - c.source_out) - amount).abs() > SEAM {
                            return Err(Error::InvalidArgument(format!(
                                "the linked clip on {} was cut at another stretch than this one, so it cannot be put back with it",
                                track.name
                            )));
                        }
                        if look(c) != look(d) {
                            return Err(Error::InvalidArgument(format!(
                                "the two halves of the linked clip on {} differ, and putting it back would have to pick one",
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
                    "the linked clip on {} was not cut the way the one on {} was, so it cannot be put back with it",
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
            if before.iter().chain(after).any(|id| !claimed.contains(id)) {
                return Err(Error::InvalidArgument(format!(
                    "{} also has a clip next to that range which is not linked to this cut, so it is not clear whether it should come back too",
                    self.tracks[*ti].name
                )));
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
        for (n, seam) in seams.iter().enumerate() {
            // The named track's pieces grow to the range's own ends; a partner's by the same length.
            match side {
                Side::Before => {
                    let c = next.clip_mut(seam.before.expect("a piece")).expect("on the timeline");
                    c.source_out = if n == 0 { plan.to } else { c.source_out + amount };
                    grown.push(c.id);
                }
                Side::After => {
                    let c = next.clip_mut(seam.after.expect("a piece")).expect("on the timeline");
                    c.source_in = if n == 0 { plan.from } else { c.source_in - amount };
                    grown.push(c.id);
                }
                Side::Both => {
                    let (b, a) = (seam.before.expect("a piece"), seam.after.expect("a piece"));
                    let reaches = next.clip(a).expect("on the timeline").source_in;
                    let c = next.clip_mut(b).expect("on the timeline");
                    c.source_out = reaches;
                    grown.push(c.id);
                }
            }
        }
        // The linked clips after the seam follow the named track (the cut moved them with it).
        if plan.links && next.has_links() {
            next.conform_links_noted(&before, &HashSet::from([named]), &HashMap::new(), None, notes)?;
        }
        // Two halves become one clip again.
        let mut gone: HashSet<Uuid> = HashSet::new();
        if side == Side::Both {
            for seam in &seams {
                let (b, a) = (seam.before.expect("a piece"), seam.after.expect("a piece"));
                let tail = next.clip(a).expect("on the timeline").clone();
                let c = next.clip_mut(b).expect("on the timeline");
                c.source_out = tail.source_out;
                c.fade_out = tail.fade_out;
                gone.insert(a);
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
        let clips = grown.iter().filter_map(|id| next.clip(*id).cloned()).collect();
        *self = next;
        Ok(Restored {
            asset_id: asset,
            from: plan.from,
            to: plan.to,
            seconds: amount,
            closed: side == Side::Both,
            clips,
        })
    }

    /// Put `[from, to]` of `asset`'s footage back where a cut took it out: [`Timeline::restore_plan`] then
    /// [`Timeline::apply_restore`].
    pub fn restore_source_range_linked(
        &mut self,
        asset: Uuid,
        from: f64,
        to: f64,
        links: bool,
        footage: &SourceLimits,
        notes: &mut Vec<String>,
    ) -> Result<Restored> {
        let plan = self.restore_plan(asset, from, to, links, footage)?;
        self.apply_restore(&plan, notes)
    }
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

    fn restore(t: &mut Timeline, asset: Uuid, from: f64, to: f64) -> Result<Restored> {
        t.restore_source_range_linked(asset, from, to, true, &limits(&[asset]), &mut Vec::new())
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
    fn the_first_track_closes_whatever_track_the_cut_was_named_on() {
        let s = scene();
        let mut t = s.t;
        // Named on the sound, the cut closed A1 and moved on V1 only what is linked; the restore names the
        // first track, as the transcript's cut does, and so moves the unlinked clip on V1 too.
        let w = Uuid::new_v4();
        t.tracks[0].clips.push(clip(w, 0.0, 2.0, 16.0));
        t.tracks[0].sort_by_start();
        cut(&mut t, s.p, 4.0, 6.0);
        assert!((t.tracks[0].clips.last().unwrap().timeline_start - 16.0).abs() < 1e-9);
        restore(&mut t, s.x, 4.0, 6.0).unwrap();
        assert!((t.tracks[0].clips.last().unwrap().timeline_start - 18.0).abs() < 1e-9);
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
        let err = refusal(t.restore_source_range_linked(nothing, 1.0, 2.0, true, &SourceLimits::new(), &mut Vec::new()));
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
            ("keys", "animated"),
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
                _ => c.keyframes = vec![Keyframe::from_transform(0.0, &Transform::default())],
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
        assert_eq!(shape(&t), before);
        // With links off only the named track is put back.
        let r = t
            .restore_source_range_linked(x, 4.0, 6.0, false, &limits(&[x]), &mut Vec::new())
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
        let err = refusal(t.restore_source_range_linked(x, 10.0, 14.0, true, &lim, &mut Vec::new()));
        assert!(err.contains("footage ends at"), "{err}");
        let mut t = timeline(vec![v("V1", vec![clip(x, 5.0, 10.0, 0.0)])]);
        t.restore_source_range_linked(x, 2.0, 5.0, true, &lim, &mut Vec::new())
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
        let plan = t.restore_plan(x, 2.0, 4.0, true, &limits(&[x, w])).unwrap();
        assert_eq!(plan.named_clip(), ids[0]);
        assert_eq!(plan.anchors(), vec![ids[0], ids[2]]);
        assert!((plan.seconds() - 2.0).abs() < 1e-9);
    }
}
