//! The footage index: what the pictures show, written down by the agent that looked and found again by search.

use super::*;
use kerf_core::footage::{FootageQuery, ShotNoteInput};

pub(crate) const SHOT_NOTES_CHANGED: &str = "shot-notes-changed";

const DEFAULT_SHOTS: usize = 100;
const MAX_SHOTS: usize = 500;

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub(super) struct ListShotsParams {
    #[schemars(description = "UUID of the asset")]
    pub(super) asset_id: String,
    #[schemars(
        description = "true: only the stretches nobody has described yet, the work still to do. Default false: every shot, described or not, in time order"
    )]
    pub(super) undescribed_only: Option<bool>,
    #[schemars(description = "Skip this many shots (default 0), to page on; `next_offset` in the answer is the next page")]
    pub(super) offset: Option<usize>,
    #[schemars(description = "Most shots to return (default 100, at most 500)")]
    pub(super) limit: Option<usize>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub(super) struct SetShotNotesParams {
    #[schemars(description = "UUID of the asset the notes describe (one asset per call; it must have a picture)")]
    pub(super) asset_id: String,
    #[schemars(
        description = "The notes, at most 200 and none overlapping another: each {start, end, description, tags} over a stretch of the asset in SOURCE seconds. A note takes over its range, cutting back an older note it overlaps"
    )]
    pub(super) notes: Vec<ShotNoteInput>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub(super) struct SearchFootageParams {
    #[schemars(
        description = "What the footage shows: words of a description or a tag. Case, punctuation, accents and a plural s are ignored, and so are small words like `the`. Omit when `tags` names what to list"
    )]
    pub(super) query: Option<String>,
    #[schemars(description = "Only these assets (UUIDs); omit to search the whole library")]
    pub(super) asset_ids: Option<Vec<String>>,
    #[schemars(description = "Only notes carrying every one of these tags (spelled as written; case is ignored)")]
    pub(super) tags: Option<Vec<String>>,
    #[schemars(
        description = "true: only notes that hold every word of the query. Default false: notes with some of them come too, after the ones with all"
    )]
    pub(super) all_words: Option<bool>,
    #[schemars(description = "Skip this many hits (default 0), to page on; `next_offset` in the answer is the next page")]
    pub(super) offset: Option<usize>,
    #[schemars(description = "Most hits to return (default 50, at most 500)")]
    pub(super) limit: Option<usize>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub(super) struct ClearShotNotesParams {
    #[schemars(description = "UUID of the asset")]
    pub(super) asset_id: String,
    #[schemars(
        description = "Only the notes overlapping this span, {start, end} in SOURCE seconds. Omit to take every note off the asset"
    )]
    pub(super) range: Option<TimeRange>,
}

#[tool_router(router = tool_router_shots, vis = "pub(super)")]
impl KerfMcp {
    #[tool(
        description = "List an asset's shots with what has been written about each, in SOURCE seconds. A shot is a \
                       described stretch (`described: true`, with `description`, `tags`, `written_at`) or a stretch of a \
                       detected scene nobody has described yet (`described: false`) — the work still to do — each with a \
                       `frame_time` to pass to get_frame. Scene detection (analyze_asset `scenes`) draws the \
                       boundaries; without it the whole asset is one stretch (`scenes_analyzed: false`). Look at the \
                       undescribed ones (skim_asset, get_frame), then write what you saw with set_shot_notes; \
                       search_footage finds it again. `described` and `undescribed` count the whole asset; the list is \
                       paged with `total` and `next_offset`."
    )]
    pub(super) fn list_shots(&self, Parameters(p): Parameters<ListShotsParams>) -> Result<String, McpError> {
        let id = parse_arg("asset_id", &p.asset_id)?;
        let (offset, limit) = reads::page_of(p.offset, p.limit, DEFAULT_SHOTS, MAX_SHOTS);
        let list = self.lock().shot_list(id).map_err(core_err)?;
        let shown: Vec<_> = list
            .shots
            .iter()
            .filter(|s| !p.undescribed_only.unwrap_or(false) || !s.described)
            .cloned()
            .collect();
        let mut answer = serde_json::to_value(reads::paged(&shown, offset, limit))
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;
        if let Some(map) = answer.as_object_mut() {
            map.insert("asset_id".into(), serde_json::json!(list.asset_id));
            map.insert("asset_name".into(), serde_json::json!(list.asset_name));
            map.insert("duration".into(), serde_json::json!(list.duration));
            map.insert("scenes_analyzed".into(), serde_json::json!(list.scenes_analyzed));
            map.insert("described".into(), serde_json::json!(list.described));
            map.insert("undescribed".into(), serde_json::json!(list.undescribed));
            map.insert("shots".into(), map.get("items").cloned().unwrap_or_default());
            map.remove("items");
            if !list.scenes_analyzed {
                map.insert(
                    "note".into(),
                    serde_json::json!(
                        "scene detection has not run for this asset, so it is one stretch; analyze_asset with steps [\"scenes\"] finds its shots, or describe ranges of your own"
                    ),
                );
            }
        }
        json(&answer)
    }

    #[tool(
        description = "Write down what footage shows so it can be found by search_footage without looking again: up to \
                       200 notes for ONE asset per call, each {start, end, description, tags} over a stretch in SOURCE \
                       seconds (use list_shots' ranges, or your own; at least 0.25 s, inside the asset). A note takes over \
                       its range and cuts back an older note it overlaps; notes of one call may not overlap each other. \
                       All or nothing: a bad time, an empty or over-long text or too many tags refuses the whole call and \
                       changes nothing. Describe what you saw (subject, action, framing, light), not what you guess. \
                       Notes are the library's memory, not an edit of the cut: they land at once, make no revision and are \
                       not part of your staged proposal. An asset with no picture takes none. Returns `written`, \
                       `trimmed`, `removed`, `total` and how many stretches are still `undescribed`."
    )]
    pub(super) fn set_shot_notes(&self, Parameters(p): Parameters<SetShotNotesParams>) -> Result<String, McpError> {
        let id = parse_arg("asset_id", &p.asset_id)?;
        let written = self.lock().set_shot_notes(id, &p.notes).map_err(core_err)?;
        self.notify(SHOT_NOTES_CHANGED);
        json(&written)
    }

    #[tool(
        description = "Find footage by what it SHOWS across the whole library at once — the descriptions and tags \
                       written with set_shot_notes — instead of skimming again. Each hit: `asset_id`, `asset_name`, \
                       SOURCE-seconds `start`/`end`, `description`, `tags`, `score`, `complete` (the note holds every word \
                       of the query) and `in_cut`: the clips of the cut (your proposal while one is open) that already \
                       use that stretch, with their timeline start/end; empty means unused. Notes with every word come \
                       first, then by score (a word in a tag counts double), then library order and time. To use a hit, \
                       cut_clip / add_clip_to_timeline its asset with source_in/out around start/end. Paged with `total` \
                       and `next_offset`. `indexed_assets` and `assets_without_notes` (count, first ids) say what was \
                       covered: footage nobody has described is invisible here until list_shots / set_shot_notes. What is \
                       SAID is search_transcripts."
    )]
    pub(super) async fn search_footage(&self, Parameters(p): Parameters<SearchFootageParams>) -> Result<String, McpError> {
        let asset_ids = p
            .asset_ids
            .map(|ids| ids.iter().map(|id| parse_arg("asset_ids", id)).collect::<Result<Vec<_>, _>>())
            .transpose()?;
        let query = FootageQuery {
            query: p.query.unwrap_or_default(),
            asset_ids,
            tags: p.tags.unwrap_or_default(),
            all_words: p.all_words.unwrap_or(false),
            offset: p.offset,
            limit: p.limit,
        };
        let (project, owner) = (self.project.clone(), self.owner());
        let found = blocking(move || {
            let inputs = lock_agent_as(&project, owner.as_deref())
                .footage_search_inputs(query.asset_ids.as_deref())
                .map_err(core_err)?;
            kerf_core::footage::search_footage(inputs, &query).map_err(core_err)
        })
        .await?;
        json(&found)
    }

    #[tool(
        description = "Take descriptions off an asset: every note, or with `range` {start, end} (SOURCE seconds) the notes \
                       overlapping it. Returns `removed`. It cannot be undone and is not part of your proposal; to correct \
                       a description, write the stretch again with set_shot_notes instead. Footage relinked to another \
                       file loses its notes by itself."
    )]
    pub(super) fn clear_shot_notes(&self, Parameters(p): Parameters<ClearShotNotesParams>) -> Result<String, McpError> {
        let id = parse_arg("asset_id", &p.asset_id)?;
        let range = p.range.map(|r| (r.start, r.end));
        let removed = self.lock().clear_shot_notes(id, range).map_err(core_err)?;
        if removed > 0 {
            self.notify(SHOT_NOTES_CHANGED);
        }
        json(&serde_json::json!({ "asset_id": id, "removed": removed }))
    }
}
