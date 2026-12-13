//! The footage index on a project: the shot notes of each asset, kept in their own table (`shot_notes`), beside
//! the analysis cache and not part of any edit — writing one makes no revision and stages nothing.
//!
//! The pure half (checking what is written, writing over what is there, laying the notes beside the detected
//! scenes, searching) is `crate::footage`.

use super::*;
use crate::footage::{self, IndexAsset, ShotList, ShotNote, ShotNoteInput, ShotNotesWritten};

/// The part of a cached analysis a shot list reads: parsing the rest (the transcript, the beats) under the lock
/// would be wasted on a call the Inspector makes at every selection.
#[derive(serde::Deserialize)]
struct SceneView {
    #[serde(default)]
    scene_changes: Vec<f64>,
    #[serde(default)]
    ran: Vec<AnalysisKind>,
}

/// How long an asset is for describing: a still has no length of its own (the probe reports none or one
/// frame's worth), so it is as long as it is placed for.
fn shot_length(asset: &Asset) -> f64 {
    if asset.is_image() {
        asset.duration.max(crate::model::DEFAULT_IMAGE_DURATION)
    } else {
        asset.duration
    }
}

impl Project {
    /// The notes stored for an asset, in time order. A row that cannot be read (a range that is not one, tags
    /// that are not a list) is skipped, never an error: the file may have been edited by hand.
    fn read_shot_notes(&self, asset_id: Uuid) -> Result<Vec<ShotNote>> {
        if !store::has_table(&self.conn, "shot_notes") {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT start_secs, end_secs, description, tags, written_at FROM shot_notes
             WHERE asset_id = ?1 ORDER BY start_secs",
        )?;
        let rows = stmt.query_map(params![asset_id.to_string()], |r| {
            Ok((
                r.get::<_, f64>(0)?,
                r.get::<_, f64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?;
        let mut notes = Vec::new();
        for row in rows {
            let (start, end, description, tags, written_at) = row?;
            if !(start.is_finite() && end.is_finite() && start >= 0.0 && end > start) {
                continue;
            }
            notes.push(ShotNote {
                asset_id,
                start,
                end,
                description,
                tags: serde_json::from_str(&tags).unwrap_or_default(),
                written_at: parse_dt(&written_at).unwrap_or_else(|_| Utc::now()),
            });
        }
        Ok(notes)
    }

    fn replace_shot_notes(&self, asset_id: Uuid, notes: &[ShotNote]) -> Result<()> {
        self.conn
            .execute("DELETE FROM shot_notes WHERE asset_id = ?1", params![asset_id.to_string()])?;
        let mut insert = self.conn.prepare(
            "INSERT INTO shot_notes (asset_id, start_secs, end_secs, description, tags, written_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        for n in notes {
            insert.execute(params![
                asset_id.to_string(),
                n.start,
                n.end,
                n.description,
                serde_json::to_string(&n.tags)?,
                n.written_at.to_rfc3339(),
            ])?;
        }
        Ok(())
    }

    /// The scene changes of an asset, `None` when scene detection has not run for it.
    fn scene_changes_of(&self, asset_id: Uuid) -> Result<Option<Vec<f64>>> {
        let data = self
            .conn
            .query_row(
                "SELECT data FROM analysis WHERE asset_id = ?1",
                params![asset_id.to_string()],
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        let Some(json) = data else {
            return Ok(None);
        };
        let view: SceneView = serde_json::from_str(&json)?;
        let done = view.ran.contains(&AnalysisKind::Scenes) || !view.scene_changes.is_empty();
        Ok(done.then_some(view.scene_changes))
    }

    /// The stored notes of an asset, in time order.
    pub fn shot_notes(&self, asset_id: Uuid) -> Result<Vec<ShotNote>> {
        self.require_asset(asset_id)?;
        self.read_shot_notes(asset_id)
    }

    /// The asset, when it has a picture: only footage with one has shots to describe.
    fn picture_asset(&self, asset_id: Uuid) -> Result<Asset> {
        let asset = self.require_asset(asset_id)?;
        if asset.primary_kind() != StreamKind::Video {
            return Err(Error::InvalidArgument(format!(
                "{} has no picture, so it has no shots to describe",
                asset.name
            )));
        }
        Ok(asset)
    }

    /// Whether a relink to different media would drop anything of the asset's: its analysis or its shot notes.
    /// Database only.
    pub fn has_derived_data(&self, asset_id: Uuid) -> Result<bool> {
        if self.has_analysis(asset_id)? {
            return Ok(true);
        }
        if !store::has_table(&self.conn, "shot_notes") {
            return Ok(false);
        }
        Ok(self
            .conn
            .query_row(
                "SELECT 1 FROM shot_notes WHERE asset_id = ?1 LIMIT 1",
                params![asset_id.to_string()],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    /// An asset's shots: every note, and the stretches of its detected scenes nobody has described.
    pub fn shot_list(&self, asset_id: Uuid) -> Result<ShotList> {
        let asset = self.picture_asset(asset_id)?;
        let scenes = self.scene_changes_of(asset_id)?;
        let notes = self.read_shot_notes(asset_id)?;
        let length = shot_length(&asset);
        Ok(ShotList::new(asset.id, asset.name, length, scenes.as_deref(), &notes))
    }

    /// Describe stretches of an asset: each note takes its range, cutting back any note it overlaps
    /// ([`footage::paint`]). All or nothing, and not an edit of the cut: no revision, nothing staged — the
    /// descriptions are derived data, like the analysis cache, and land at once whoever writes them. An asset
    /// with no picture has no shots, so it takes no notes.
    pub fn set_shot_notes(&self, asset_id: Uuid, inputs: &[ShotNoteInput]) -> Result<ShotNotesWritten> {
        let asset = self.picture_asset(asset_id)?;
        let length = shot_length(&asset);
        let fresh = footage::check_notes(asset_id, length, inputs, Utc::now())?;
        let written = fresh.len();
        let scenes = self.scene_changes_of(asset_id)?;
        let tx = self.tx()?;
        let painted = footage::paint(&self.read_shot_notes(asset_id)?, fresh)?;
        self.replace_shot_notes(asset_id, &painted.notes)?;
        tx.commit()?;
        let undescribed = footage::shots(length, scenes.as_deref(), &painted.notes)
            .iter()
            .filter(|s| !s.described)
            .count();
        Ok(ShotNotesWritten {
            asset_id,
            written,
            trimmed: painted.trimmed,
            removed: painted.removed,
            total: painted.notes.len(),
            undescribed,
        })
    }

    /// Take notes off an asset: all of them, or the ones overlapping `range` (source seconds). The number
    /// removed.
    pub fn clear_shot_notes(&self, asset_id: Uuid, range: Option<(f64, f64)>) -> Result<usize> {
        self.require_asset(asset_id)?;
        let id = asset_id.to_string();
        let removed = match range {
            None => self.conn.execute("DELETE FROM shot_notes WHERE asset_id = ?1", params![id])?,
            Some((start, end)) => {
                if !(start.is_finite() && end.is_finite() && end > start) {
                    return Err(Error::InvalidArgument(
                        "the range to clear must be two numbers, the end after the start".to_string(),
                    ));
                }
                self.conn.execute(
                    "DELETE FROM shot_notes WHERE asset_id = ?1 AND end_secs > ?2 AND start_secs < ?3",
                    params![id, start, end],
                )?
            }
        };
        Ok(removed)
    }

    /// What [`footage::search_footage`] reads, under the lock: the assets in library order (only `asset_ids`,
    /// when given), their notes and the working timeline.
    pub fn footage_search_inputs(&self, asset_ids: Option<&[Uuid]>) -> Result<footage::FootageSearchInputs> {
        let library = self.list_assets()?;
        let named: Option<HashSet<Uuid>> = asset_ids.map(|ids| ids.iter().copied().collect());
        if let Some(missing) = named.iter().flatten().find(|id| !library.iter().any(|a| a.id == **id)) {
            return Err(Error::AssetNotFound(*missing));
        }
        let assets: Vec<IndexAsset> = library
            .into_iter()
            .filter(|a| named.as_ref().is_none_or(|n| n.contains(&a.id)))
            .map(|a| IndexAsset {
                has_picture: a.primary_kind() == StreamKind::Video,
                id: a.id,
                name: a.name,
            })
            .collect();
        let mut notes = Vec::new();
        for asset in &assets {
            notes.extend(self.read_shot_notes(asset.id)?);
        }
        Ok(footage::FootageSearchInputs {
            assets,
            notes,
            timeline: self.working_timeline()?,
        })
    }
}
