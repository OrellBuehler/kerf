//! Library-wide footage search: where does the footage show this, and is it in the cut.
//!
//! The words of a query and of a note are folded as a transcript search folds them
//! ([`crate::transcript::search::terms`]: case, diacritics, apostrophes and punctuation do not matter), and a
//! trailing plural `s` and a final `e` are dropped from both, so `jumps` finds `jump` and `beaches` finds `beach`. A note matches when it holds any word of
//! the query, and ranks by what it holds: a note with every word comes before one with some, and a word in a
//! tag counts for more than a word in the description. Small words (`the`, `of`, `a`) are not looked for unless
//! the query is nothing else. [`Project::footage_search_inputs`] reads the notes under the project lock;
//! [`search_footage`] ranks them with it released.
//!
//! [`Project::footage_search_inputs`]: crate::Project::footage_search_inputs

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::ShotNote;
use crate::error::{Error, Result};
use crate::model::Timeline;
use crate::transcript::search::{cut_uses, terms, CutUse, MAX_TERMS};

/// Hits per page when the caller does not say, and the most it may ask for.
pub const DEFAULT_LIMIT: usize = 50;
pub const MAX_LIMIT: usize = 500;
/// Characters of a query.
pub const MAX_QUERY_CHARS: usize = 2000;
/// Tags a query may filter by.
pub const MAX_FILTER_TAGS: usize = 16;
/// What a word found in a tag adds to a hit's score; a word in the description adds one.
const TAG_WEIGHT: f64 = 2.0;
/// Ids of the assets without notes an answer names.
const MISSING_IDS: usize = 10;

const SMALL_WORDS: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "by", "for", "from", "in", "is", "it", "of", "on", "or", "the", "to", "was",
    "with",
];

/// What [`search_footage`] looks for.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct FootageQuery {
    /// Words to look for; may be empty when `tags` names what to list.
    #[serde(default)]
    pub query: String,
    /// Only these assets; `None` searches the whole library.
    #[serde(default)]
    pub asset_ids: Option<Vec<Uuid>>,
    /// Only notes carrying every one of these tags.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Only notes that hold every word of the query.
    #[serde(default)]
    pub all_words: bool,
    #[serde(default)]
    pub offset: Option<usize>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FootageHit {
    pub asset_id: Uuid,
    pub asset_name: String,
    /// Source seconds.
    pub start: f64,
    pub end: f64,
    pub description: String,
    pub tags: Vec<String>,
    /// One for each query word in the description, [`TAG_WEIGHT`] for each in a tag; 0 when the query is empty.
    pub score: f64,
    /// The note holds every word of the query.
    pub complete: bool,
    /// Where the cut uses this stretch; empty when it is unused.
    pub in_cut: Vec<CutUse>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MissingNotes {
    pub count: usize,
    /// The first few of them.
    pub asset_ids: Vec<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FootageSearch {
    pub total: usize,
    pub offset: usize,
    pub returned: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_offset: Option<usize>,
    /// Assets with notes that were searched.
    pub indexed_assets: usize,
    /// Assets with a picture that nobody has described: what the search could not see.
    pub assets_without_notes: MissingNotes,
    pub hits: Vec<FootageHit>,
}

/// An asset as the search sees it.
#[derive(Debug, Clone)]
pub struct IndexAsset {
    pub id: Uuid,
    pub name: String,
    pub has_picture: bool,
}

/// What [`search_footage`] needs from the project: the assets in library order, their notes and the working
/// timeline.
#[derive(Debug, Clone)]
pub struct FootageSearchInputs {
    pub assets: Vec<IndexAsset>,
    pub notes: Vec<ShotNote>,
    pub timeline: Timeline,
}

/// A folded word as it is compared: from a word of more than three letters a plural `s` is dropped, then a final
/// `e`, so `jumps` finds `jump` and `beaches` finds `beach`.
fn stem(word: String) -> String {
    let mut stem = word.as_str();
    if stem.chars().count() > 3 && stem.ends_with('s') && !stem.ends_with("ss") {
        stem = &stem[..stem.len() - 1];
    }
    if stem.chars().count() > 3 && stem.ends_with('e') {
        stem = &stem[..stem.len() - 1];
    }
    stem.to_string()
}

fn words(text: &str) -> Vec<String> {
    terms(text).into_iter().map(stem).collect()
}

/// The distinct words of a query, small ones left out unless nothing else is left.
fn query_words(query: &str) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for word in words(query) {
        if !all.contains(&word) {
            all.push(word);
        }
    }
    let big: Vec<String> = all.iter().filter(|w| !SMALL_WORDS.contains(&w.as_str())).cloned().collect();
    if big.is_empty() {
        all
    } else {
        big
    }
}

/// A tag as a filter compares it: its folded words, one space apart.
fn tag_key(tag: &str) -> String {
    terms(tag).join(" ")
}

/// Rank the notes of `inputs` against `q` and describe the page asked for (`offset` / `limit`,
/// [`DEFAULT_LIMIT`] ≤ [`MAX_LIMIT`]): notes with every word before notes with some, then by score, then in
/// library order and time.
pub fn search_footage(inputs: FootageSearchInputs, q: &FootageQuery) -> Result<FootageSearch> {
    if q.query.chars().count() > MAX_QUERY_CHARS {
        return Err(Error::InvalidArgument(format!(
            "the query is over {MAX_QUERY_CHARS} characters"
        )));
    }
    let wanted = query_words(&q.query);
    if wanted.len() > MAX_TERMS {
        return Err(Error::InvalidArgument(format!(
            "the query has {} words; at most {MAX_TERMS}",
            wanted.len()
        )));
    }
    if q.tags.len() > MAX_FILTER_TAGS {
        return Err(Error::InvalidArgument(format!(
            "{} tags to filter by; at most {MAX_FILTER_TAGS}",
            q.tags.len()
        )));
    }
    let filter: Vec<String> = q.tags.iter().map(|t| tag_key(t)).collect();
    if filter.iter().any(String::is_empty) {
        return Err(Error::InvalidArgument("a tag to filter by has no words".to_string()));
    }
    if wanted.is_empty() && filter.is_empty() {
        return Err(Error::InvalidArgument("give words to look for, or tags to list".to_string()));
    }
    let offset = q.offset.unwrap_or(0);
    let limit = q.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);

    let FootageSearchInputs { assets, notes, timeline } = inputs;
    let mut ranked: Vec<(usize, &ShotNote, f64, bool)> = Vec::new();
    let mut indexed = HashSet::new();
    for (place, asset) in assets.iter().enumerate() {
        for note in notes.iter().filter(|n| n.asset_id == asset.id) {
            indexed.insert(asset.id);
            let tag_keys: Vec<String> = note.tags.iter().map(|t| tag_key(t)).collect();
            if !filter.iter().all(|f| tag_keys.contains(f)) {
                continue;
            }
            let in_description: HashSet<String> = words(&note.description).into_iter().collect();
            let in_tags: HashSet<String> = note.tags.iter().flat_map(|t| words(t)).collect();
            let (mut score, mut found) = (0.0, 0);
            for word in &wanted {
                if in_tags.contains(word) {
                    score += TAG_WEIGHT;
                    found += 1;
                } else if in_description.contains(word) {
                    score += 1.0;
                    found += 1;
                }
            }
            let complete = found == wanted.len();
            if (found == 0 && !wanted.is_empty()) || (q.all_words && !complete) {
                continue;
            }
            ranked.push((place, note, score, complete));
        }
    }
    ranked.sort_by(|a, b| {
        b.3.cmp(&a.3)
            .then(b.2.total_cmp(&a.2))
            .then(a.0.cmp(&b.0))
            .then(a.1.start.total_cmp(&b.1.start))
    });

    let mut missing = MissingNotes::default();
    for asset in assets.iter().filter(|a| a.has_picture && !indexed.contains(&a.id)) {
        missing.count += 1;
        if missing.asset_ids.len() < MISSING_IDS {
            missing.asset_ids.push(asset.id);
        }
    }

    let total = ranked.len();
    let hits: Vec<FootageHit> = ranked
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(|(place, note, score, complete)| FootageHit {
            asset_id: note.asset_id,
            asset_name: assets[place].name.clone(),
            start: note.start,
            end: note.end,
            description: note.description.clone(),
            tags: note.tags.clone(),
            score,
            complete,
            in_cut: cut_uses(&timeline, note.asset_id, note.start, note.end),
        })
        .collect();
    let end = offset.saturating_add(hits.len());
    Ok(FootageSearch {
        total,
        offset,
        returned: hits.len(),
        next_offset: (end < total).then_some(end),
        indexed_assets: indexed.len(),
        assets_without_notes: missing,
        hits,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn note(asset: Uuid, start: f64, description: &str, tags: &[&str]) -> ShotNote {
        ShotNote {
            asset_id: asset,
            start,
            end: start + 5.0,
            description: description.into(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            written_at: Utc::now(),
        }
    }

    fn asset(name: &str) -> IndexAsset {
        IndexAsset {
            id: Uuid::new_v4(),
            name: name.into(),
            has_picture: true,
        }
    }

    fn library(notes: impl Fn(&[Uuid]) -> Vec<ShotNote>) -> (FootageSearchInputs, Vec<Uuid>) {
        let assets = vec![asset("a.mp4"), asset("b.mp4"), asset("c.mp4")];
        let ids: Vec<Uuid> = assets.iter().map(|a| a.id).collect();
        let notes = notes(&ids);
        (
            FootageSearchInputs {
                assets,
                notes,
                timeline: Timeline::new(),
            },
            ids,
        )
    }

    fn query(text: &str) -> FootageQuery {
        FootageQuery {
            query: text.into(),
            ..FootageQuery::default()
        }
    }

    fn found(inputs: FootageSearchInputs, q: &FootageQuery) -> Vec<(String, f64, bool)> {
        search_footage(inputs, q)
            .unwrap()
            .hits
            .into_iter()
            .map(|h| (h.description, h.score, h.complete))
            .collect()
    }

    #[test]
    fn a_word_is_found_whatever_its_case_accents_or_plural() {
        let (inputs, _) = library(|a| {
            vec![
                note(a[0], 0.0, "A surfer JUMPS over the lip of the wave", &[]),
                note(a[1], 0.0, "Café terrace, no surf", &[]),
            ]
        });
        assert_eq!(found(inputs.clone(), &query("jump")).len(), 1);
        assert_eq!(found(inputs.clone(), &query("Jumps")).len(), 1);
        assert_eq!(found(inputs.clone(), &query("waves")).len(), 1);
        assert_eq!(found(inputs.clone(), &query("cafe")).len(), 1);
        assert_eq!(found(inputs.clone(), &query("CAFÉ")).len(), 1);
        assert!(found(inputs.clone(), &query("ju")).is_empty(), "whole words only");
        assert!(found(inputs, &query("dolphin")).is_empty());
    }

    #[test]
    fn a_note_with_every_word_comes_before_one_with_some() {
        let (inputs, _) = library(|a| {
            vec![
                note(a[0], 0.0, "A surfer paddles out", &[]),
                note(a[1], 0.0, "Sunset over the beach, a surfer walks", &[]),
                note(a[2], 0.0, "Empty beach at sunset", &[]),
            ]
        });
        let hits = found(inputs, &query("surfer sunset beach"));
        let order: Vec<(&str, bool)> = hits.iter().map(|h| (h.0.as_str(), h.2)).collect();
        assert_eq!(
            order,
            [
                ("Sunset over the beach, a surfer walks", true),
                ("Empty beach at sunset", false),
                ("A surfer paddles out", false),
            ]
        );
    }

    #[test]
    fn a_word_in_a_tag_counts_for_more_than_one_in_the_description() {
        let (inputs, _) = library(|a| {
            vec![
                note(a[0], 0.0, "Waves break on the reef", &[]),
                note(a[1], 0.0, "Rider on the water", &["wave"]),
            ]
        });
        let hits = found(inputs, &query("wave"));
        assert_eq!(hits[0], ("Rider on the water".to_string(), 2.0, true));
        assert_eq!(hits[1], ("Waves break on the reef".to_string(), 1.0, true));
    }

    #[test]
    fn ties_keep_library_order_then_time() {
        let (inputs, a) = library(|a| {
            vec![
                note(a[1], 9.0, "red kite", &[]),
                note(a[0], 30.0, "red kite", &[]),
                note(a[0], 2.0, "red kite", &[]),
            ]
        });
        let hits = search_footage(inputs, &query("kite")).unwrap().hits;
        let order: Vec<(Uuid, f64)> = hits.iter().map(|h| (h.asset_id, h.start)).collect();
        assert_eq!(order, [(a[0], 2.0), (a[0], 30.0), (a[1], 9.0)]);
    }

    #[test]
    fn small_words_are_not_looked_for_unless_the_query_is_nothing_else() {
        let (inputs, _) = library(|a| {
            vec![
                note(a[0], 0.0, "Wide shot of a surfer", &[]),
                note(a[1], 0.0, "The beach at dusk", &[]),
            ]
        });
        let hits = found(inputs.clone(), &query("a surfer at the"));
        assert_eq!(hits, [("Wide shot of a surfer".to_string(), 1.0, true)]);
        assert_eq!(found(inputs, &query("the")).len(), 1, "a query of small words still looks");
    }

    #[test]
    fn all_words_keeps_only_complete_matches() {
        let (inputs, _) = library(|a| vec![note(a[0], 0.0, "red kite over dunes", &[]), note(a[1], 0.0, "red car", &[])]);
        let q = FootageQuery {
            all_words: true,
            ..query("red kite")
        };
        assert_eq!(found(inputs.clone(), &q), [("red kite over dunes".to_string(), 2.0, true)]);
        assert_eq!(found(inputs, &query("red kite")).len(), 2);
    }

    #[test]
    fn tags_filter_and_a_query_may_be_only_tags() {
        let (inputs, a) = library(|a| {
            vec![
                note(a[0], 0.0, "Cliffs from above", &["drone", "Golden Hour"]),
                note(a[1], 0.0, "Cliffs from the beach", &["handheld"]),
                note(a[2], 0.0, "Surf", &["drone"]),
            ]
        });
        let by_tag = FootageQuery {
            tags: vec!["Drone".into()],
            ..FootageQuery::default()
        };
        let hits = search_footage(inputs.clone(), &by_tag).unwrap().hits;
        assert_eq!(hits.iter().map(|h| h.asset_id).collect::<Vec<_>>(), [a[0], a[2]]);
        assert!(hits.iter().all(|h| h.score == 0.0 && h.complete));
        let both = FootageQuery {
            tags: vec!["drone".into(), "golden-hour".into()],
            ..query("cliffs")
        };
        let hits = search_footage(inputs.clone(), &both).unwrap().hits;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].asset_id, a[0]);
        let with_query = FootageQuery {
            tags: vec!["handheld".into()],
            ..query("cliffs")
        };
        assert_eq!(search_footage(inputs, &with_query).unwrap().hits[0].asset_id, a[1]);
    }

    #[test]
    fn the_search_can_be_held_to_some_assets() {
        let (mut inputs, a) = library(|a| {
            vec![
                note(a[0], 0.0, "red kite", &[]),
                note(a[1], 0.0, "red kite", &[]),
                note(a[2], 0.0, "red kite", &[]),
            ]
        });
        inputs.notes.retain(|n| n.asset_id != a[2]);
        let found = search_footage(inputs, &query("kite")).unwrap();
        assert_eq!(found.indexed_assets, 2);
        assert_eq!(found.assets_without_notes.asset_ids, [a[2]]);
    }

    #[test]
    fn what_is_not_indexed_is_counted_but_not_what_has_no_picture() {
        let (mut inputs, a) = library(|a| vec![note(a[0], 0.0, "kite", &[])]);
        inputs.assets[2].has_picture = false;
        let found = search_footage(inputs, &query("kite")).unwrap();
        assert_eq!(found.indexed_assets, 1);
        assert_eq!(found.assets_without_notes.count, 1);
        assert_eq!(found.assets_without_notes.asset_ids, [a[1]]);
    }

    #[test]
    fn a_search_pages_in_rank_order() {
        let (inputs, _) = library(|a| (0..7).map(|i| note(a[0], i as f64 * 6.0, "kite", &[])).collect());
        let q = FootageQuery {
            limit: Some(3),
            ..query("kite")
        };
        let first = search_footage(inputs.clone(), &q).unwrap();
        assert_eq!((first.total, first.returned, first.next_offset), (7, 3, Some(3)));
        let last = search_footage(
            inputs.clone(),
            &FootageQuery {
                offset: Some(6),
                ..q.clone()
            },
        )
        .unwrap();
        assert_eq!((last.returned, last.next_offset, last.hits[0].start), (1, None, 36.0));
        let past = search_footage(
            inputs.clone(),
            &FootageQuery {
                offset: Some(usize::MAX),
                ..q.clone()
            },
        )
        .unwrap();
        assert_eq!((past.total, past.returned, past.next_offset), (7, 0, None));
        let huge = search_footage(
            inputs,
            &FootageQuery {
                limit: Some(usize::MAX),
                ..q
            },
        )
        .unwrap();
        assert_eq!(huge.returned, 7);
    }

    #[test]
    fn a_hit_says_where_the_cut_uses_it() {
        use crate::model::{Clip, StreamKind, Track};
        let (mut inputs, a) = library(|a| vec![note(a[0], 10.0, "red kite", &[])]);
        let mut track = Track::new(StreamKind::Video, "V1");
        track.clips.push(Clip::new(a[0], 8.0, 20.0, 100.0));
        inputs.timeline.tracks.push(track);
        let hits = search_footage(inputs, &query("kite")).unwrap().hits;
        assert_eq!(hits[0].in_cut.len(), 1);
        assert_eq!((hits[0].in_cut[0].start, hits[0].in_cut[0].end), (102.0, 107.0));
    }

    #[test]
    fn a_query_that_looks_for_nothing_is_refused() {
        let (inputs, _) = library(|a| vec![note(a[0], 0.0, "kite", &[])]);
        for blank in ["", "   ", " — ... ", "?!"] {
            let err = search_footage(inputs.clone(), &query(blank)).unwrap_err().to_string();
            assert!(err.contains("give words"), "{blank:?}: {err}");
        }
        let tag_with_no_words = FootageQuery {
            tags: vec!["?!".into()],
            ..query("kite")
        };
        assert!(search_footage(inputs.clone(), &tag_with_no_words).is_err());
        let too_many_tags = FootageQuery {
            tags: (0..=MAX_FILTER_TAGS).map(|i| format!("t{i}")).collect(),
            ..FootageQuery::default()
        };
        assert!(search_footage(inputs.clone(), &too_many_tags)
            .unwrap_err()
            .to_string()
            .contains("at most 16"));
        let many: String = (0..=MAX_TERMS).map(|i| format!("w{i} ")).collect();
        assert!(search_footage(inputs.clone(), &query(&many))
            .unwrap_err()
            .to_string()
            .contains("at most 64"));
        let huge = "x".repeat(MAX_QUERY_CHARS + 1);
        assert!(search_footage(inputs, &query(&huge))
            .unwrap_err()
            .to_string()
            .contains("over 2000"));
    }

    #[test]
    fn hostile_text_neither_panics_nor_matches_by_accident() {
        let weird = [
            "\0\u{1b}[31m",
            "\u{202E}txet",
            "%s %n {0} {{}} ${x} $(rm -rf /)",
            "'; DROP TABLE shot_notes; --",
            "東京タワー",
            "👩‍👩‍👧‍👦 🏄‍♂️",
            "ÅÅ\u{30a}\u{30a}\u{30a}",
            "ssss",
            "s",
        ];
        let (inputs, _) = library(|a| {
            weird
                .iter()
                .enumerate()
                .map(|(i, t)| note(a[i % 3], i as f64 * 6.0, t, &[*t]))
                .collect()
        });
        for text in weird {
            let _ = search_footage(inputs.clone(), &query(text));
            let _ = search_footage(
                inputs.clone(),
                &FootageQuery {
                    tags: vec![text.into()],
                    ..FootageQuery::default()
                },
            );
        }
        let hits = found(inputs, &query("東京"));
        assert_eq!(hits.len(), 1);
    }

    #[test]
    fn stemming_drops_a_plural_s_and_a_final_e_of_a_longer_word_only() {
        for (from, to) in [
            ("jumps", "jump"),
            ("waves", "wav"),
            ("wave", "wav"),
            ("beaches", "beach"),
            ("beach", "beach"),
            ("glass", "glass"),
            ("glasses", "glass"),
            ("bus", "bus"),
            ("use", "use"),
            ("is", "is"),
            ("sss", "sss"),
            ("eees", "eee"),
        ] {
            assert_eq!(stem(from.to_string()), to, "{from}");
        }
    }
}
