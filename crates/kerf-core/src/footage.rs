//! The footage index: what the pictures show, written once by whoever looked and searched later.
//!
//! A [`ShotNote`] is a description (and tags) of one stretch of an asset's source time. Notes are keyed by
//! asset and range, never by a scene index, so analysing the footage again cannot orphan them, and the notes
//! of an asset never overlap: writing one takes over its range ([`paint`]). [`shots`] lays the detected scene
//! ranges and the notes side by side and says which stretches nobody has described yet. This is the pure
//! half; [`crate::Project`] stores the notes and [`search`] finds them.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{Error, Result};

pub mod search;
pub use search::{search_footage, FootageHit, FootageQuery, FootageSearch, FootageSearchInputs, IndexAsset, MissingNotes};

/// The shortest stretch a note may describe (seconds). A piece of a note cut back to less than this is
/// dropped, and an undescribed stretch of less than this is not reported: both are a rounding of a time.
pub const MIN_SHOT: f64 = 0.25;
/// Characters of a description.
pub const MAX_DESCRIPTION_CHARS: usize = 500;
/// Tags on a note, and characters of one.
pub const MAX_TAGS: usize = 16;
pub const MAX_TAG_CHARS: usize = 40;
/// Notes one write may carry, and one asset may hold.
pub const MAX_NOTES_PER_CALL: usize = 200;
pub const MAX_NOTES_PER_ASSET: usize = 2000;
/// How far past the asset's end a note's end may be and still be taken for the end (a duration read off a
/// listing and rounded).
const END_SLACK: f64 = 0.05;
/// A tolerance for comparing two times that were written down.
const EPS: f64 = 1e-9;

/// A description of one stretch of an asset.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ShotNote {
    pub asset_id: Uuid,
    /// Source seconds.
    pub start: f64,
    pub end: f64,
    pub description: String,
    /// Lower case, at most [`MAX_TAGS`].
    pub tags: Vec<String>,
    pub written_at: DateTime<Utc>,
}

impl ShotNote {
    fn overlaps(&self, start: f64, end: f64) -> bool {
        self.end > start + EPS && self.start < end - EPS
    }
}

/// A note as a writer gives it.
#[derive(Debug, Clone, PartialEq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShotNoteInput {
    /// Where the stretch begins, in SOURCE seconds of the asset.
    pub start: f64,
    /// Where it ends, in SOURCE seconds; at least 0.25 s after `start` and not past the asset's end.
    pub end: f64,
    /// What the pictures show, in one or two sentences: the subject, what happens, the framing and the light.
    /// At most 500 characters; whitespace is tidied.
    pub description: String,
    /// Short words to find it by (`drone`, `sunset`, `close-up`): at most 16, 40 characters each, lower-cased.
    #[serde(default, deserialize_with = "null_is_empty")]
    pub tags: Vec<String>,
}

fn null_is_empty<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Vec<String>, D::Error> {
    Ok(Option::<Vec<String>>::deserialize(d)?.unwrap_or_default())
}

/// One entry of an asset's shot list: a described stretch, or a stretch of a detected scene nobody has described.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Shot {
    pub start: f64,
    pub end: f64,
    /// A time in the stretch worth looking at (its middle): pass it to `get_frame`.
    pub frame_time: f64,
    pub described: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub written_at: Option<DateTime<Utc>>,
}

/// An asset's shots, described or not, in source time.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ShotList {
    pub asset_id: Uuid,
    pub asset_name: String,
    pub duration: f64,
    /// Scene detection has run, so the undescribed stretches are the detected shots; otherwise the whole
    /// asset is one stretch until notes cut it up.
    pub scenes_analyzed: bool,
    pub described: usize,
    pub undescribed: usize,
    pub shots: Vec<Shot>,
}

/// What a write did to an asset's notes.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ShotNotesWritten {
    pub asset_id: Uuid,
    /// Notes written.
    pub written: usize,
    /// Notes already there that the new ones overlapped and that were cut back to what is outside them.
    pub trimmed: usize,
    /// Notes already there that the new ones covered whole.
    pub removed: usize,
    /// Notes the asset holds now.
    pub total: usize,
    /// Stretches of the asset still undescribed.
    pub undescribed: usize,
}

fn invalid(message: String) -> Error {
    Error::InvalidArgument(message)
}

fn unsafe_char(c: char) -> bool {
    c.is_control() || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// `text` with every run of whitespace one space, trimmed; refused when it holds a control or bidirectional
/// override character.
fn tidy(text: &str, what: &str) -> Result<String> {
    let tidy = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if tidy.chars().any(unsafe_char) {
        return Err(invalid(format!("{what} holds a control character")));
    }
    Ok(tidy)
}

fn tidy_tag(tag: &str, at: usize) -> Result<String> {
    let tag = tidy(tag, &format!("note {at}: a tag"))?.to_lowercase();
    if tag.is_empty() {
        return Err(invalid(format!("note {at}: a tag is empty")));
    }
    if tag.chars().count() > MAX_TAG_CHARS {
        return Err(invalid(format!(
            "note {at}: the tag {tag:?} is over {MAX_TAG_CHARS} characters"
        )));
    }
    Ok(tag)
}

/// `inputs` checked against an asset of `duration` seconds and made into notes (`at`, `now`): finite, ordered
/// and inside the asset, a description and tags of a sane size, and none overlapping another — in start
/// order. Nothing is stored; an error names the note by its place in `inputs` (from 0) and changes nothing.
pub fn check_notes(asset_id: Uuid, duration: f64, inputs: &[ShotNoteInput], now: DateTime<Utc>) -> Result<Vec<ShotNote>> {
    if !duration.is_finite() || duration <= 0.0 {
        return Err(invalid("the asset has no length to describe".to_string()));
    }
    if inputs.is_empty() {
        return Err(invalid("no notes to write".to_string()));
    }
    if inputs.len() > MAX_NOTES_PER_CALL {
        return Err(invalid(format!(
            "{} notes in one call; at most {MAX_NOTES_PER_CALL}",
            inputs.len()
        )));
    }
    let mut notes = Vec::with_capacity(inputs.len());
    for (at, input) in inputs.iter().enumerate() {
        if !input.start.is_finite() || !input.end.is_finite() {
            return Err(invalid(format!("note {at}: the start and end must be numbers")));
        }
        if input.start < 0.0 || input.start >= duration {
            return Err(invalid(format!(
                "note {at}: it starts at {} s, outside the asset (0 to {duration} s)",
                input.start
            )));
        }
        if input.end > duration + END_SLACK {
            return Err(invalid(format!(
                "note {at}: it ends at {} s, past the end of the asset ({duration} s)",
                input.end
            )));
        }
        let end = input.end.min(duration);
        if end - input.start < MIN_SHOT - EPS {
            return Err(invalid(format!(
                "note {at}: {} to {} s is shorter than {MIN_SHOT} s, or ends before it starts",
                input.start, input.end
            )));
        }
        let description = tidy(&input.description, &format!("note {at}: the description"))?;
        if description.is_empty() {
            return Err(invalid(format!("note {at}: the description is empty")));
        }
        if description.chars().count() > MAX_DESCRIPTION_CHARS {
            return Err(invalid(format!(
                "note {at}: the description is {} characters; at most {MAX_DESCRIPTION_CHARS}",
                description.chars().count()
            )));
        }
        if input.tags.len() > MAX_TAGS {
            return Err(invalid(format!("note {at}: {} tags; at most {MAX_TAGS}", input.tags.len())));
        }
        let mut tags: Vec<String> = Vec::with_capacity(input.tags.len());
        for tag in &input.tags {
            let tag = tidy_tag(tag, at)?;
            if !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        notes.push((
            at,
            ShotNote {
                asset_id,
                start: input.start,
                end,
                description,
                tags,
                written_at: now,
            },
        ));
    }
    notes.sort_by(|a, b| a.1.start.total_cmp(&b.1.start).then(a.0.cmp(&b.0)));
    for pair in notes.windows(2) {
        if pair[1].1.start < pair[0].1.end - EPS {
            return Err(invalid(format!(
                "notes {} and {} overlap ({} to {} s and {} to {} s); one call describes each stretch once",
                pair[0].0.min(pair[1].0),
                pair[0].0.max(pair[1].0),
                pair[0].1.start,
                pair[0].1.end,
                pair[1].1.start,
                pair[1].1.end
            )));
        }
    }
    Ok(notes.into_iter().map(|(_, n)| n).collect())
}

/// An asset's notes after a write.
#[derive(Debug, Clone, PartialEq)]
pub struct Painted {
    pub notes: Vec<ShotNote>,
    pub trimmed: usize,
    pub removed: usize,
}

/// The notes of an asset (`existing`, sorted, none overlapping) after `new` (the same) is written over them:
/// a new note takes its range, and an old one it overlaps keeps what is outside it — cut back, or in two
/// pieces round a note inside it — dropping a piece shorter than [`MIN_SHOT`]. Refused when the asset would
/// hold more than [`MAX_NOTES_PER_ASSET`].
pub fn paint(existing: &[ShotNote], new: Vec<ShotNote>) -> Result<Painted> {
    let (mut trimmed, mut removed) = (0, 0);
    let mut notes: Vec<ShotNote> = Vec::with_capacity(existing.len() + new.len());
    for old in existing {
        let mut pieces = vec![(old.start, old.end)];
        let mut touched = false;
        for n in &new {
            if !old.overlaps(n.start, n.end) {
                continue;
            }
            touched = true;
            pieces = pieces
                .into_iter()
                .flat_map(|(a, b)| {
                    let before = (n.start - a >= MIN_SHOT - EPS).then_some((a, n.start.min(b)));
                    let after = (b - n.end >= MIN_SHOT - EPS).then_some((n.end.max(a), b));
                    [before, after]
                })
                .flatten()
                .collect();
        }
        if !touched {
            notes.push(old.clone());
            continue;
        }
        if pieces.is_empty() {
            removed += 1;
        } else {
            trimmed += 1;
        }
        notes.extend(pieces.into_iter().map(|(start, end)| ShotNote {
            start,
            end,
            ..old.clone()
        }));
    }
    notes.extend(new);
    if notes.len() > MAX_NOTES_PER_ASSET {
        return Err(invalid(format!(
            "that would leave {} notes on the asset; at most {MAX_NOTES_PER_ASSET}",
            notes.len()
        )));
    }
    notes.sort_by(|a, b| a.start.total_cmp(&b.start));
    Ok(Painted { notes, trimmed, removed })
}

fn middle(start: f64, end: f64) -> f64 {
    ((start + end) / 2.0 * 1000.0).round() / 1000.0
}

/// The scene ranges of an asset of `duration` seconds from its scene changes (`None`: scene detection has not
/// run, so the whole asset is one range).
fn scene_ranges(duration: f64, scenes: Option<&[f64]>) -> Vec<(f64, f64)> {
    let mut cuts: Vec<f64> = scenes
        .unwrap_or_default()
        .iter()
        .copied()
        .filter(|c| c.is_finite() && *c > 0.0 && *c < duration)
        .collect();
    cuts.sort_by(f64::total_cmp);
    cuts.dedup();
    let mut edges = Vec::with_capacity(cuts.len() + 2);
    edges.push(0.0);
    edges.extend(cuts);
    edges.push(duration);
    edges.windows(2).map(|w| (w[0], w[1])).collect()
}

/// The shots of an asset of `duration` seconds, in source time: every note, and the parts of the detected
/// scenes (`scenes`, the scene changes; `None` when detection has not run) that no note covers and that are at
/// least [`MIN_SHOT`] long. `notes` is sorted and does not overlap.
pub fn shots(duration: f64, scenes: Option<&[f64]>, notes: &[ShotNote]) -> Vec<Shot> {
    let mut out: Vec<Shot> = notes
        .iter()
        .map(|n| Shot {
            start: n.start,
            end: n.end,
            frame_time: middle(n.start, n.end),
            described: true,
            description: Some(n.description.clone()),
            tags: n.tags.clone(),
            written_at: Some(n.written_at),
        })
        .collect();
    if duration.is_finite() && duration > 0.0 {
        for (a, b) in scene_ranges(duration, scenes) {
            let mut cursor = a;
            let mut gap = |from: f64, to: f64| {
                if to - from >= MIN_SHOT - EPS {
                    out.push(Shot {
                        start: from,
                        end: to,
                        frame_time: middle(from, to),
                        described: false,
                        description: None,
                        tags: Vec::new(),
                        written_at: None,
                    });
                }
            };
            for n in notes.iter().filter(|n| n.end > a && n.start < b) {
                if n.start > cursor {
                    gap(cursor, n.start.min(b));
                }
                cursor = cursor.max(n.end);
            }
            if cursor < b {
                gap(cursor, b);
            }
        }
    }
    out.sort_by(|x, y| x.start.total_cmp(&y.start));
    out
}

impl ShotList {
    pub fn new(asset_id: Uuid, asset_name: String, duration: f64, scenes: Option<&[f64]>, notes: &[ShotNote]) -> Self {
        let shots = shots(duration, scenes, notes);
        let described = shots.iter().filter(|s| s.described).count();
        Self {
            asset_id,
            asset_name,
            duration,
            scenes_analyzed: scenes.is_some(),
            described,
            undescribed: shots.len() - described,
            shots,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-01T10:00:00Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    fn input(start: f64, end: f64, description: &str, tags: &[&str]) -> ShotNoteInput {
        ShotNoteInput {
            start,
            end,
            description: description.into(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
        }
    }

    fn note(start: f64, end: f64, description: &str) -> ShotNote {
        ShotNote {
            asset_id: Uuid::nil(),
            start,
            end,
            description: description.into(),
            tags: Vec::new(),
            written_at: now(),
        }
    }

    fn check(duration: f64, inputs: &[ShotNoteInput]) -> Result<Vec<ShotNote>> {
        check_notes(Uuid::nil(), duration, inputs, now())
    }

    fn refused(duration: f64, inputs: &[ShotNoteInput]) -> String {
        check(duration, inputs).unwrap_err().to_string()
    }

    fn spans(notes: &[ShotNote]) -> Vec<(f64, f64, &str)> {
        notes.iter().map(|n| (n.start, n.end, n.description.as_str())).collect()
    }

    #[test]
    fn a_note_is_tidied_and_kept_in_start_order() {
        let notes = check(
            60.0,
            &[
                input(
                    10.0,
                    20.0,
                    "  A  surfer\n\tpaddles   out. ",
                    &["Surf", " Wide  Shot ", "surf"],
                ),
                input(0.0, 10.0, "The beach", &[]),
            ],
        )
        .unwrap();
        assert_eq!(
            spans(&notes),
            [(0.0, 10.0, "The beach"), (10.0, 20.0, "A surfer paddles out.")]
        );
        assert_eq!(notes[1].tags, ["surf", "wide shot"]);
        assert_eq!(notes[1].written_at, now());
    }

    #[test]
    fn times_must_be_numbers_ordered_and_inside_the_asset() {
        for (start, end) in [
            (f64::NAN, 5.0),
            (0.0, f64::NAN),
            (f64::INFINITY, 5.0),
            (0.0, f64::INFINITY),
            (f64::NEG_INFINITY, 5.0),
        ] {
            assert!(
                refused(30.0, &[input(start, end, "x", &[])]).contains("must be numbers"),
                "{start} {end}"
            );
        }
        for (start, end) in [(-1.0, 5.0), (-0.001, 5.0), (30.0, 40.0), (31.0, 32.0), (1e300, 1e301)] {
            assert!(
                refused(30.0, &[input(start, end, "x", &[])]).contains("outside the asset"),
                "{start}"
            );
        }
        for end in [30.06, 31.0, 1e300] {
            assert!(refused(30.0, &[input(10.0, end, "x", &[])]).contains("past the end"), "{end}");
        }
        for (start, end) in [(5.0, 5.0), (5.0, 4.0), (5.0, 5.2), (5.0, f64::MIN)] {
            assert!(
                refused(30.0, &[input(start, end, "x", &[])]).contains("shorter than"),
                "{start} {end}"
            );
        }
    }

    #[test]
    fn an_end_a_hair_past_the_asset_is_the_end_and_a_quarter_second_is_enough() {
        let notes = check(30.0, &[input(29.0, 30.04, "tail", &[]), input(0.0, 0.25, "blink", &[])]).unwrap();
        assert_eq!(spans(&notes), [(0.0, 0.25, "blink"), (29.0, 30.0, "tail")]);
    }

    #[test]
    fn an_asset_with_no_length_takes_no_notes() {
        for duration in [0.0, -3.0, f64::NAN, f64::INFINITY] {
            assert!(
                refused(duration, &[input(0.0, 1.0, "x", &[])]).contains("no length"),
                "{duration}"
            );
        }
    }

    #[test]
    fn the_description_has_to_be_there_clean_and_short() {
        assert!(refused(30.0, &[input(0.0, 5.0, "  \n\t ", &[])]).contains("description is empty"));
        for bad in [
            "a\0b",
            "esc \u{1b}[31m",
            "bell\u{7}",
            "rtl \u{202E}txet",
            "iso \u{2066}x\u{2069}",
        ] {
            assert!(
                refused(30.0, &[input(0.0, 5.0, bad, &[])]).contains("control character"),
                "{bad:?}"
            );
        }
        let long = "é".repeat(MAX_DESCRIPTION_CHARS);
        assert!(
            check(30.0, &[input(0.0, 5.0, &long, &[])]).is_ok(),
            "counted in characters, not bytes"
        );
        assert!(refused(30.0, &[input(0.0, 5.0, &format!("{long}x"), &[])]).contains("at most 500"));
        let spaced = format!("{}x", " ".repeat(10_000));
        assert_eq!(check(30.0, &[input(0.0, 5.0, &spaced, &[])]).unwrap()[0].description, "x");
        assert_eq!(
            check(30.0, &[input(0.0, 5.0, "ünïcödé 東京 🏄", &[])]).unwrap()[0].description,
            "ünïcödé 東京 🏄"
        );
    }

    #[test]
    fn tags_are_few_short_and_clean() {
        let many: Vec<String> = (0..=MAX_TAGS).map(|i| format!("t{i}")).collect();
        let tags: Vec<&str> = many.iter().map(String::as_str).collect();
        assert!(refused(30.0, &[input(0.0, 5.0, "x", &tags)]).contains("at most 16"));
        assert!(check(30.0, &[input(0.0, 5.0, "x", &tags[..MAX_TAGS])]).is_ok());
        assert!(refused(30.0, &[input(0.0, 5.0, "x", &["ok", " "])]).contains("a tag is empty"));
        assert!(refused(30.0, &[input(0.0, 5.0, "x", &["a\nb\0"])]).contains("control character"));
        let long = "x".repeat(MAX_TAG_CHARS + 1);
        assert!(refused(30.0, &[input(0.0, 5.0, "x", &[&long])]).contains("over 40"));
        let dupes: Vec<&str> = std::iter::repeat_n("Same", MAX_TAGS).collect();
        assert_eq!(check(30.0, &[input(0.0, 5.0, "x", &dupes)]).unwrap()[0].tags, ["same"]);
        assert_eq!(
            check(30.0, &[input(0.0, 5.0, "x'); DROP TABLE shot_notes; --", &["a'b"])]).unwrap()[0].tags,
            ["a'b"]
        );
    }

    #[test]
    fn a_call_is_bounded_and_its_notes_do_not_overlap() {
        assert!(refused(30.0, &[]).contains("no notes"));
        let many: Vec<ShotNoteInput> = (0..=MAX_NOTES_PER_CALL)
            .map(|i| input(i as f64 * 0.3, i as f64 * 0.3 + 0.25, "x", &[]))
            .collect();
        assert!(refused(1000.0, &many).contains("at most 200"));
        assert!(check(1000.0, &many[..MAX_NOTES_PER_CALL]).is_ok());
        let message = refused(
            30.0,
            &[
                input(10.0, 20.0, "a", &[]),
                input(0.0, 5.0, "b", &[]),
                input(19.0, 25.0, "c", &[]),
            ],
        );
        assert!(message.contains("notes 0 and 2 overlap"), "{message}");
        assert!(
            check(30.0, &[input(0.0, 5.0, "a", &[]), input(5.0, 9.0, "b", &[])]).is_ok(),
            "touching is fine"
        );
        assert!(refused(30.0, &[input(0.0, 5.0, "a", &[]), input(0.0, 5.0, "b", &[])]).contains("overlap"));
        assert!(refused(30.0, &[input(0.0, 5.0, "a", &[]), input(4.99, 9.0, "b", &[])]).contains("overlap"));
    }

    #[test]
    fn a_new_note_takes_its_range_and_cuts_back_what_it_overlaps() {
        let existing = vec![note(0.0, 10.0, "a"), note(10.0, 20.0, "b"), note(30.0, 40.0, "c")];
        let painted = paint(&existing, vec![note(5.0, 15.0, "new")]).unwrap();
        assert_eq!(
            spans(&painted.notes),
            [(0.0, 5.0, "a"), (5.0, 15.0, "new"), (15.0, 20.0, "b"), (30.0, 40.0, "c")]
        );
        assert_eq!((painted.trimmed, painted.removed), (2, 0));
    }

    #[test]
    fn a_note_inside_another_splits_it_and_one_that_covers_it_replaces_it() {
        let painted = paint(&[note(0.0, 60.0, "long")], vec![note(20.0, 30.0, "inner")]).unwrap();
        assert_eq!(
            spans(&painted.notes),
            [(0.0, 20.0, "long"), (20.0, 30.0, "inner"), (30.0, 60.0, "long")]
        );
        assert_eq!((painted.trimmed, painted.removed), (1, 0));
        let painted = paint(&[note(10.0, 20.0, "old")], vec![note(8.0, 25.0, "new")]).unwrap();
        assert_eq!(spans(&painted.notes), [(8.0, 25.0, "new")]);
        assert_eq!((painted.trimmed, painted.removed), (0, 1));
        let painted = paint(&[note(10.0, 20.0, "old")], vec![note(10.0, 20.0, "same")]).unwrap();
        assert_eq!(spans(&painted.notes), [(10.0, 20.0, "same")]);
        assert_eq!((painted.trimmed, painted.removed), (0, 1));
    }

    #[test]
    fn a_piece_left_shorter_than_a_shot_is_dropped_and_touching_notes_are_left_alone() {
        let painted = paint(&[note(0.0, 10.0, "old")], vec![note(0.1, 9.9, "new")]).unwrap();
        assert_eq!(spans(&painted.notes), [(0.1, 9.9, "new")]);
        assert_eq!((painted.trimmed, painted.removed), (0, 1));
        let painted = paint(&[note(0.0, 10.0, "old")], vec![note(0.1, 5.0, "new")]).unwrap();
        assert_eq!(spans(&painted.notes), [(0.1, 5.0, "new"), (5.0, 10.0, "old")]);
        assert_eq!((painted.trimmed, painted.removed), (1, 0));
        let painted = paint(&[note(0.0, 10.0, "old")], vec![note(10.0, 12.0, "next")]).unwrap();
        assert_eq!(spans(&painted.notes), [(0.0, 10.0, "old"), (10.0, 12.0, "next")]);
        assert_eq!((painted.trimmed, painted.removed), (0, 0));
    }

    #[test]
    fn a_piece_keeps_the_text_and_the_time_of_the_note_it_came_from() {
        let mut old = note(0.0, 60.0, "long");
        old.tags = vec!["wide".into()];
        old.written_at = now() - chrono::Duration::days(3);
        let mut fresh = note(20.0, 30.0, "inner");
        fresh.written_at = now();
        let painted = paint(&[old.clone()], vec![fresh]).unwrap();
        for piece in [&painted.notes[0], &painted.notes[2]] {
            assert_eq!(
                (piece.description.as_str(), &piece.tags, piece.written_at),
                ("long", &old.tags, old.written_at)
            );
        }
    }

    #[test]
    fn an_asset_holds_a_bounded_number_of_notes() {
        let existing: Vec<ShotNote> = (0..MAX_NOTES_PER_ASSET)
            .map(|i| note(i as f64, i as f64 + 0.5, "x"))
            .collect();
        assert!(paint(&existing, vec![note(0.1, 0.4, "inside")]).is_ok(), "a replacement fits");
        let err = paint(&existing, vec![note(5000.0, 5001.0, "one more")]).unwrap_err();
        assert!(err.to_string().contains("at most 2000"), "{err}");
    }

    /// Whatever is written, an asset's notes stay sorted and apart.
    #[test]
    fn notes_stay_sorted_and_apart_whatever_is_written_over_them() {
        let mut rng = crate::hostile::XorShift::new(crate::hostile::SEED);
        let mut notes: Vec<ShotNote> = Vec::new();
        for round in 0..400 {
            let mut inputs = Vec::new();
            let mut at = rng.below(20) as f64;
            for _ in 0..1 + rng.below(4) {
                let len = 0.25 + rng.below(400) as f64 / 20.0;
                inputs.push(input(at, at + len, &format!("r{round}"), &[]));
                at += len + rng.below(30) as f64 / 10.0;
            }
            let fresh = check(10_000.0, &inputs).unwrap();
            notes = paint(&notes, fresh).unwrap().notes;
            for pair in notes.windows(2) {
                assert!(pair[0].end <= pair[1].start + EPS, "round {round}: {pair:?}");
            }
            assert!(notes.iter().all(|n| n.end - n.start >= MIN_SHOT - EPS && n.start >= 0.0));
        }
    }

    fn undescribed(list: &[Shot]) -> Vec<(f64, f64)> {
        list.iter().filter(|s| !s.described).map(|s| (s.start, s.end)).collect()
    }

    #[test]
    fn without_scene_detection_the_whole_asset_is_one_undescribed_stretch() {
        let list = shots(60.0, None, &[]);
        assert_eq!(undescribed(&list), [(0.0, 60.0)]);
        assert_eq!(list[0].frame_time, 30.0);
        let list = shots(60.0, None, &[note(10.0, 20.0, "a")]);
        assert_eq!(undescribed(&list), [(0.0, 10.0), (20.0, 60.0)]);
        assert_eq!(
            list.iter().map(|s| s.described).collect::<Vec<_>>(),
            [false, true, false],
            "in time order"
        );
    }

    #[test]
    fn scene_ranges_split_the_asset_and_notes_fill_them() {
        let scenes = [5.0, 12.0, 30.0];
        let list = shots(40.0, Some(&scenes), &[note(5.0, 12.0, "second"), note(30.0, 40.0, "last")]);
        assert_eq!(undescribed(&list), [(0.0, 5.0), (12.0, 30.0)]);
        assert_eq!(list.iter().filter(|s| s.described).count(), 2);
        let all = shots(40.0, Some(&scenes), &[]);
        assert_eq!(undescribed(&all), [(0.0, 5.0), (5.0, 12.0), (12.0, 30.0), (30.0, 40.0)]);
    }

    #[test]
    fn a_note_across_scenes_or_inside_one_leaves_the_rest_undescribed() {
        let scenes = [10.0, 20.0];
        let across = shots(30.0, Some(&scenes), &[note(5.0, 25.0, "two and a half scenes")]);
        assert_eq!(undescribed(&across), [(0.0, 5.0), (25.0, 30.0)]);
        let inside = shots(30.0, Some(&scenes), &[note(12.0, 15.0, "part of the middle")]);
        assert_eq!(undescribed(&inside), [(0.0, 10.0), (10.0, 12.0), (15.0, 20.0), (20.0, 30.0)]);
    }

    #[test]
    fn a_rounded_time_does_not_leave_a_sliver_undescribed() {
        let scenes = [5.0];
        let list = shots(10.0, Some(&scenes), &[note(0.02, 4.9, "a"), note(5.1, 10.0, "b")]);
        assert!(undescribed(&list).is_empty(), "{list:?}");
    }

    #[test]
    fn notes_that_no_scene_matches_are_still_listed() {
        let list = shots(30.0, Some(&[10.0]), &[note(2.0, 4.0, "from an older analysis")]);
        assert_eq!(list.iter().filter(|s| s.described).count(), 1);
        let nothing = shots(f64::NAN, None, &[note(2.0, 4.0, "x")]);
        assert_eq!(nothing.len(), 1);
    }

    #[test]
    fn hostile_scene_changes_are_ignored() {
        let scenes = [f64::NAN, f64::INFINITY, -4.0, 0.0, 100.0, 7.0, 7.0, f64::NEG_INFINITY];
        let list = shots(20.0, Some(&scenes), &[]);
        assert_eq!(undescribed(&list), [(0.0, 7.0), (7.0, 20.0)]);
    }

    #[test]
    fn the_shot_list_counts_what_is_described() {
        let list = ShotList::new(Uuid::nil(), "a.mp4".into(), 30.0, Some(&[10.0]), &[note(0.0, 10.0, "x")]);
        assert_eq!((list.described, list.undescribed, list.scenes_analyzed), (1, 1, true));
        assert_eq!(list.shots.len(), 2);
        let json = serde_json::to_value(&list.shots[1]).unwrap();
        assert_eq!(json["described"], false);
        assert!(json.get("description").is_none() && json.get("tags").is_none());
    }

    #[test]
    fn tags_may_be_missing_or_null_but_not_anything_else() {
        let tags = |json: &str| serde_json::from_str::<ShotNoteInput>(json);
        let base = r#""start":0,"end":2,"description":"x""#;
        assert!(tags(&format!("{{{base}}}")).unwrap().tags.is_empty());
        assert!(tags(&format!("{{{base},\"tags\":null}}")).unwrap().tags.is_empty());
        assert_eq!(tags(&format!("{{{base},\"tags\":[\"a\"]}}")).unwrap().tags, ["a"]);
        assert!(tags(&format!("{{{base},\"tags\":\"a\"}}")).is_err());
        assert!(tags(&format!("{{{base},\"extra\":1}}")).is_err());
    }
}
