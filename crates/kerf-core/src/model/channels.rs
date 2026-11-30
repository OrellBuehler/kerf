//! Per-property animation channels (B5b): any one number of a clip can have keys of its own.
//!
//! [`Clip::keyframes`] animates the five numbers of a [`Transform`] *together*: every key
//! carries all of them, so the opacity cannot be keyed at other moments than the zoom. A
//! [`PropertyTrack`] is one number (a [`Property`]) with keys of its own — a time, a value
//! and the [`Easing`] of the segment that leaves it — and can be a transform number (scale,
//! position, rotation, opacity), a colour number (brightness, contrast, saturation, gamma,
//! temperature), the clip's volume, a number of its [`Mask`] (centre, size, feather) or its
//! **animated crop**.
//!
//! **The crop is keyed as a zoom and a pan, not as four edges.** The four static edges
//! ([`Transform::crop_left`] ...) change the picture's shape, and a filter graph fixes a picture's
//! size when it is configured: an edge that moves per frame would need a picture that changes
//! size per frame, which almost nothing downstream can follow. So the keyed crop is a window of
//! the (statically cropped) picture with the picture's own aspect: [`Property::CropZoom`] (1 = the
//! whole picture, 2 = half of it on each axis) and where that window sits in the room left over,
//! [`Property::CropX`] / [`Property::CropY`] (-1 = against the left / top edge, 0 = centred, 1 =
//! against the right / bottom one). It can never show anything outside the picture, its size
//! never changes, and its neutral values (1, 0, 0) are no crop at all ([`Clip::crop_window_at`]):
//! a crop whose zoom never leaves 1 is not animated.
//!
//! **One resolver.** What a property does is [`Clip::property_keys`], and everything else
//! reads that: the eased polyline ([`Clip::property_curve`]) the export writes into its
//! per-frame expressions, the sample ([`Clip::property_at`]) the still, the preview and
//! the GPU plan take, and the edits. A property with a track uses it (even an empty one: "static,
//! whatever the bundle says"); a transform property without one falls back to the legacy
//! bundle ([`Clip::keyframes`]); anything else is its static value. So a project saved before
//! channels existed has none, reads through the bundle exactly as it always did and renders
//! the graph it always did; and the first per-property write *detaches* just that property from
//! the bundle (its bundle keys are copied into a track, then edited), leaving the others where
//! they were. Nothing is converted behind anyone's back.
//!
//! Colour and volume values are held to the range the static setters accept
//! ([`Property::clamp`], applied to a track's keys on read — a hand-edited file never reaches
//! an `eq` or `volume` filter with a value it refuses), which is also what makes the export's
//! `1 + 0.3 * temperature` gamma exactly the model's.

use super::*;

/// The most a clip's volume channel may reach (the master bus's own ceiling, +12 dB).
pub const MAX_CHANNEL_VOLUME: f64 = MASTER_MAX_VOLUME;

/// One number of a clip that can be keyed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Property {
    Scale,
    PosX,
    PosY,
    Rotation,
    Opacity,
    Brightness,
    Contrast,
    Saturation,
    Gamma,
    Temperature,
    /// The clip's own gain, linear (`Clip::volume`).
    Volume,
    /// The [`Mask`]'s centre, size and feather (only drawn while the clip has a mask).
    MaskX,
    MaskY,
    MaskWidth,
    MaskHeight,
    MaskFeather,
    /// The animated crop: how far it zooms into the picture (1 = not at all) ...
    CropZoom,
    /// ... and where its window sits, -1 (left / top) to 1 (right / bottom).
    CropX,
    CropY,
    /// The stretch of the picture's width alone, a factor on [`Property::Scale`] ([`Transform::scale_x`]) ...
    ScaleX,
    /// ... and of its height alone ([`Transform::scale_y`]).
    ScaleY,
}

impl Property {
    pub const ALL: [Property; 21] = [
        Property::Scale,
        Property::PosX,
        Property::PosY,
        Property::Rotation,
        Property::Opacity,
        Property::Brightness,
        Property::Contrast,
        Property::Saturation,
        Property::Gamma,
        Property::Temperature,
        Property::Volume,
        Property::MaskX,
        Property::MaskY,
        Property::MaskWidth,
        Property::MaskHeight,
        Property::MaskFeather,
        Property::CropZoom,
        Property::CropX,
        Property::CropY,
        Property::ScaleX,
        Property::ScaleY,
    ];

    /// The five numbers of a [`Transform`] that [`Clip::keyframes`] animates together.
    pub const TRANSFORM: [Property; 5] = [
        Property::Scale,
        Property::PosX,
        Property::PosY,
        Property::Rotation,
        Property::Opacity,
    ];

    /// The five numbers of a [`Color`].
    pub const COLOR: [Property; 5] = [
        Property::Brightness,
        Property::Contrast,
        Property::Saturation,
        Property::Gamma,
        Property::Temperature,
    ];

    /// The five numbers of a [`Mask`].
    pub const MASK: [Property; 5] = [
        Property::MaskX,
        Property::MaskY,
        Property::MaskWidth,
        Property::MaskHeight,
        Property::MaskFeather,
    ];

    /// The three numbers of the animated crop.
    pub const CROP: [Property; 3] = [Property::CropZoom, Property::CropX, Property::CropY];

    /// The two numbers of the stretch: a [`Transform`]'s, but never in the bundle ([`Clip::keyframes`]
    /// predates them), so they are keyed in tracks of their own only.
    pub const STRETCH: [Property; 2] = [Property::ScaleX, Property::ScaleY];

    /// The wire name (the JSON the model, the Tauri commands and the MCP tools share).
    pub fn as_str(self) -> &'static str {
        match self {
            Property::Scale => "scale",
            Property::PosX => "pos_x",
            Property::PosY => "pos_y",
            Property::Rotation => "rotation",
            Property::Opacity => "opacity",
            Property::Brightness => "brightness",
            Property::Contrast => "contrast",
            Property::Saturation => "saturation",
            Property::Gamma => "gamma",
            Property::Temperature => "temperature",
            Property::Volume => "volume",
            Property::MaskX => "mask_x",
            Property::MaskY => "mask_y",
            Property::MaskWidth => "mask_width",
            Property::MaskHeight => "mask_height",
            Property::MaskFeather => "mask_feather",
            Property::CropZoom => "crop_zoom",
            Property::CropX => "crop_x",
            Property::CropY => "crop_y",
            Property::ScaleX => "scale_x",
            Property::ScaleY => "scale_y",
        }
    }

    /// Every wire name, for an "expected one of" message.
    pub fn wire_names() -> Vec<&'static str> {
        Self::ALL.iter().map(|p| p.as_str()).collect()
    }

    /// The property a wire name spells.
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.as_str() == s)
    }

    pub fn is_transform(self) -> bool {
        Self::TRANSFORM.contains(&self)
    }

    pub fn is_color(self) -> bool {
        Self::COLOR.contains(&self)
    }

    pub fn is_mask(self) -> bool {
        Self::MASK.contains(&self)
    }

    pub fn is_crop(self) -> bool {
        Self::CROP.contains(&self)
    }

    pub fn is_stretch(self) -> bool {
        Self::STRETCH.contains(&self)
    }

    /// A number that multiplies the picture's size, so it must stay above 0 (a size of 0 is "unset" to
    /// FFmpeg's `scale`): the zoom and the stretch.
    fn is_factor(self) -> bool {
        matches!(self, Property::Scale | Property::ScaleX | Property::ScaleY)
    }

    /// The range the static setter accepts (`None` is unbounded on that side) — what a key's
    /// value is checked against when it is written and held to when it is read.
    pub fn range(self) -> (Option<f64>, Option<f64>) {
        match self {
            Property::Scale => (Some(0.0), None),
            Property::PosX | Property::PosY | Property::Rotation => (None, None),
            Property::Opacity => (Some(0.0), Some(1.0)),
            Property::Brightness | Property::Temperature => (Some(-1.0), Some(1.0)),
            Property::Contrast => (Some(0.0), Some(4.0)),
            Property::Saturation => (Some(0.0), Some(3.0)),
            Property::Gamma => (Some(0.1), Some(10.0)),
            Property::Volume => (Some(0.0), Some(MAX_CHANNEL_VOLUME)),
            // What `Mask::normalized` holds a static mask to.
            Property::MaskX | Property::MaskY | Property::MaskFeather => (Some(0.0), Some(1.0)),
            Property::MaskWidth | Property::MaskHeight => (Some(MIN_MASK_SIZE), Some(MAX_MASK_SIZE)),
            Property::CropZoom => (Some(1.0), Some(MAX_CROP_ZOOM)),
            Property::CropX | Property::CropY => (Some(-1.0), Some(1.0)),
            Property::ScaleX | Property::ScaleY => (Some(0.0), Some(MAX_STRETCH)),
        }
    }

    /// Whether `value` is a legal key value (a finite number inside [`Property::range`]; a scale
    /// and a stretch are strictly positive).
    pub fn check(self, value: f64) -> Result<()> {
        let (lo, hi) = self.range();
        let bad = !value.is_finite()
            || (self.is_factor() && value <= 0.0)
            || lo.is_some_and(|lo| value < lo)
            || hi.is_some_and(|hi| value > hi);
        if bad {
            let range = match (lo, hi) {
                (Some(_), Some(hi)) if self.is_factor() => format!("a finite value > 0 and <= {hi}"),
                (Some(lo), Some(hi)) => format!("within {lo}..={hi}"),
                (Some(_), None) => "a finite value > 0".to_string(),
                _ => "finite".to_string(),
            };
            return Err(Error::InvalidArgument(format!(
                "{} keyframe values must be {range} (got {value})",
                self.as_str()
            )));
        }
        Ok(())
    }

    /// `value` brought into range (a number that is not one becomes the property's neutral
    /// value): what a stored key is read as, so a hand-edited file cannot hand a filter a value
    /// it refuses.
    pub fn clamp(self, value: f64) -> f64 {
        if !value.is_finite() {
            return self.neutral();
        }
        let (lo, hi) = self.range();
        let value = if self.is_factor() {
            value.max(MIN_CHANNEL_SCALE)
        } else {
            value
        };
        value.max(lo.unwrap_or(f64::NEG_INFINITY)).min(hi.unwrap_or(f64::INFINITY))
    }

    /// The value that changes nothing.
    pub fn neutral(self) -> f64 {
        match self {
            Property::Scale
            | Property::Opacity
            | Property::Contrast
            | Property::Saturation
            | Property::Gamma
            | Property::Volume
            | Property::CropZoom
            | Property::ScaleX
            | Property::ScaleY => 1.0,
            Property::MaskX | Property::MaskY | Property::MaskWidth | Property::MaskHeight => 0.5,
            Property::MaskFeather => DEFAULT_MASK_FEATHER,
            _ => 0.0,
        }
    }

    /// A short name for a sentence ("opacity keyframes 2 → 3").
    pub fn label(self) -> &'static str {
        match self {
            Property::PosX => "position x",
            Property::PosY => "position y",
            Property::MaskX => "mask x",
            Property::MaskY => "mask y",
            Property::MaskWidth => "mask width",
            Property::MaskHeight => "mask height",
            Property::MaskFeather => "mask feather",
            Property::CropZoom => "crop zoom",
            Property::CropX => "crop x",
            Property::CropY => "crop y",
            Property::ScaleX => "scale x",
            Property::ScaleY => "scale y",
            other => other.as_str(),
        }
    }
}

/// The deepest the animated crop zooms: a tenth of the picture on each axis.
pub const MAX_CROP_ZOOM: f64 = 10.0;

/// A scale smaller than this is read as this (a scale of 0 is "unset" to FFmpeg's `scale`).
const MIN_CHANNEL_SCALE: f64 = 1e-6;

/// One key of a [`PropertyTrack`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PropertyKey {
    /// Seconds from the clip's start (on the clip's own timeline, so speed is already in it).
    pub time: f64,
    pub value: f64,
    /// The shape of the segment from this key to the next ([`Easing`]); omitted when linear.
    #[serde(default, skip_serializing_if = "Easing::is_linear")]
    pub easing: Easing,
}

impl PropertyKey {
    pub fn new(time: f64, value: f64) -> Self {
        Self {
            time,
            value,
            easing: Easing::Linear,
        }
    }

    fn triple(&self) -> (f64, f64, Easing) {
        (self.time, self.value, self.easing)
    }
}

/// The keys of one [`Property`] of a clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PropertyTrack {
    pub prop: Property,
    #[serde(default)]
    pub keys: Vec<PropertyKey>,
}

/// The value of a bundle key's `prop` (a transform property).
fn bundle_value(k: &Keyframe, prop: Property) -> f64 {
    match prop {
        Property::Scale => k.scale,
        Property::PosX => k.pos_x,
        Property::PosY => k.pos_y,
        Property::Rotation => k.rotation,
        Property::Opacity => k.opacity,
        _ => prop.neutral(),
    }
}

fn by_time(keys: &mut [PropertyKey]) {
    keys.sort_by(|a, b| a.time.total_cmp(&b.time));
}

/// The polyline `keys` (sorted by time) are drawn as ([`eased_points`]).
pub fn key_polyline(keys: &[PropertyKey]) -> Vec<(f64, f64)> {
    eased_points(&keys.iter().map(PropertyKey::triple).collect::<Vec<_>>())
}

/// `keys` (sorted, in range) re-timed after the clip's start moved `by` seconds **later**: the
/// pose the head now opens on is pinned as a key at 0, the keys after it shift back, and a cut
/// inside an eased segment keeps the rest of it exactly (a hold keeps holding; a curve's
/// remaining pieces become plain keys — the curve *is* those pieces, see [`Easing`]).
/// [`Clip::rebase_animation`] does the same to a transform bundle.
fn rebase_head(keys: &[PropertyKey], by: f64) -> Vec<PropertyKey> {
    let Some(pose) = interpolate(&key_polyline(keys), by) else {
        return Vec::new();
    };
    let mut out = vec![PropertyKey::new(0.0, pose)];
    let segment = keys
        .windows(2)
        .find(|w| w[0].time <= by && by < w[1].time && w[1].time - w[0].time >= 1e-9);
    if let Some(&[a, b]) = segment {
        match a.easing {
            Easing::Linear => {}
            Easing::Hold => out[0].easing = Easing::Hold,
            curved => {
                for j in 1..EASE_STEPS {
                    let u = j as f64 / EASE_STEPS as f64;
                    let at = a.time + (b.time - a.time) * u;
                    if at > by {
                        out.push(PropertyKey::new(at - by, a.value + (b.value - a.value) * curved.curve(u)));
                    }
                }
            }
        }
    }
    out.extend(
        keys.iter()
            .filter(|k| k.time > by)
            .map(|k| PropertyKey { time: k.time - by, ..*k }),
    );
    out
}

/// `key` put into `keys` ([`Clip::insert_keyframe`]'s rule): a key within a microsecond of one
/// replaces it and keeps how that one leaves; one inside a segment splits it
/// ([`Easing::split`]), so a hold stays held and a curve stays the same curve.
pub(super) fn upsert(keys: &mut Vec<PropertyKey>, mut key: PropertyKey) {
    const SAME: f64 = 1e-6;
    by_time(keys);
    if let Some(old) = keys.iter().find(|k| (k.time - key.time).abs() <= SAME) {
        key.easing = old.easing;
    } else if let Some(i) = keys.windows(2).position(|w| w[0].time < key.time && key.time < w[1].time) {
        let u = (key.time - keys[i].time) / (keys[i + 1].time - keys[i].time);
        let (before, after) = keys[i].easing.split(u);
        key.easing = after;
        keys[i].easing = before;
    }
    keys.retain(|k| (k.time - key.time).abs() > SAME);
    keys.push(key);
    by_time(keys);
}

impl Clip {
    /// The track of `prop`, if the clip has one.
    pub fn channel(&self, prop: Property) -> Option<&PropertyTrack> {
        self.channels.iter().find(|c| c.prop == prop)
    }

    /// The keys that drive `prop`, sorted by time: the property's own track (values held to
    /// [`Property::range`]), else — for a transform property — the legacy bundle's keys
    /// ([`Clip::keyframes`], exactly as stored), else none. The one answer every reader takes.
    pub fn property_keys(&self, prop: Property) -> Vec<PropertyKey> {
        if let Some(track) = self.channel(prop) {
            let mut keys: Vec<PropertyKey> = track
                .keys
                .iter()
                .map(|k| PropertyKey {
                    value: prop.clamp(k.value),
                    ..*k
                })
                .collect();
            by_time(&mut keys);
            return keys;
        }
        if prop.is_transform() {
            return self
                .sorted_keyframes()
                .iter()
                .map(|k| PropertyKey {
                    time: k.time,
                    value: bundle_value(k, prop),
                    easing: k.easing,
                })
                .collect();
        }
        Vec::new()
    }

    /// Whether `prop` has any key.
    pub fn is_keyed(&self, prop: Property) -> bool {
        match self.channel(prop) {
            Some(track) => !track.keys.is_empty(),
            None => prop.is_transform() && !self.keyframes.is_empty(),
        }
    }

    /// The polyline every renderer draws for `prop` ([`eased_points`] over
    /// [`Clip::property_keys`]); empty when the property is not keyed.
    pub fn property_curve(&self, prop: Property) -> Vec<(f64, f64)> {
        key_polyline(&self.property_keys(prop))
    }

    /// The value `prop` is written as when it is not keyed.
    pub fn static_value(&self, prop: Property) -> f64 {
        match prop {
            Property::Scale => self.transform.scale,
            Property::PosX => self.transform.pos_x,
            Property::PosY => self.transform.pos_y,
            Property::Rotation => self.transform.rotation,
            Property::Opacity => self.transform.opacity,
            Property::Brightness => self.color.brightness,
            Property::Contrast => self.color.contrast,
            Property::Saturation => self.color.saturation,
            Property::Gamma => self.color.gamma,
            Property::Temperature => self.color.temperature,
            Property::Volume => f64::from(self.volume),
            Property::MaskX => self.mask.map_or(0.5, |m| m.normalized().x),
            Property::MaskY => self.mask.map_or(0.5, |m| m.normalized().y),
            Property::MaskWidth => self.mask.map_or(0.5, |m| m.normalized().width),
            Property::MaskHeight => self.mask.map_or(0.5, |m| m.normalized().height),
            Property::MaskFeather => self.mask.map_or(DEFAULT_MASK_FEATHER, |m| m.normalized().feather),
            Property::CropZoom => 1.0,
            Property::CropX | Property::CropY => 0.0,
            Property::ScaleX => self.transform.scale_x,
            Property::ScaleY => self.transform.scale_y,
        }
    }

    /// `prop` at `local` seconds from the clip's start: its curve, else its static value, with the
    /// clip's live behaviours applied on top ([`Clip::behaved`]) — the value the picture is drawn
    /// with. An edit that writes keys samples [`Clip::base_at`], the pose without them.
    pub fn property_at(&self, prop: Property, local: f64) -> f64 {
        self.behaved(prop, self.base_at(prop, local), local)
    }

    /// Whether any colour number is keyed (so the clip's `eq` is written per frame).
    pub fn color_animated(&self) -> bool {
        Property::COLOR.iter().any(|p| self.is_keyed(*p))
    }

    /// Whether the clip's volume is keyed.
    pub fn volume_animated(&self) -> bool {
        self.is_keyed(Property::Volume)
    }

    /// The (possibly animated) colour at `local` seconds from the clip's start. Used by the
    /// still / preview path and the GPU plan, which cannot evaluate the export's per-frame
    /// expressions.
    pub fn color_at(&self, local: f64) -> Color {
        if !self.color_animated() {
            return self.color;
        }
        Color {
            brightness: self.property_at(Property::Brightness, local),
            contrast: self.property_at(Property::Contrast, local),
            saturation: self.property_at(Property::Saturation, local),
            gamma: self.property_at(Property::Gamma, local),
            temperature: self.property_at(Property::Temperature, local),
        }
    }

    /// The clip's gain (linear) at `local` seconds from its start, fades and the track fader
    /// not included.
    pub fn volume_at(&self, local: f64) -> f64 {
        self.property_at(Property::Volume, local)
    }

    /// Whether a number of the clip's mask is keyed *and* the clip has a mask to key (keys of a
    /// mask that was taken away draw nothing).
    pub fn mask_animated(&self) -> bool {
        self.mask.is_some() && Property::MASK.iter().any(|p| self.is_keyed(*p))
    }

    /// Whether the animated crop cuts anything: its zoom is keyed and some key zooms in. A zoom
    /// held at 1 shows the whole picture whatever the pans say, so such keys draw nothing and
    /// cost nothing (as a keyed rotation at 0 or opacity at 1 do).
    pub fn crop_animated(&self) -> bool {
        self.property_keys(Property::CropZoom).iter().any(|k| k.value > 1.0)
    }

    /// Whether the picture moves on the frame: its zoom, its position or the animated crop changes
    /// over the clip (a still with any of these is a Ken Burns move, which the export draws in one
    /// resample of the picture, `engine::cli::still_motion`).
    pub fn picture_moves(&self) -> bool {
        let varies = |p: Property| {
            let keys = self.property_keys(p);
            keys.first()
                .is_some_and(|f| keys.iter().any(|k| (k.value - f.value).abs() > 1e-9))
        };
        self.zoom_animated()
            || varies(Property::PosX)
            || varies(Property::PosY)
            || self.behaves(Property::PosX)
            || self.behaves(Property::PosY)
            || self.crop_animated()
    }

    /// The clip's mask at `local` seconds from its start (normalized): every keyed number its
    /// curve's value, the rest the static mask's.
    pub fn mask_at(&self, local: f64) -> Option<Mask> {
        let mask = self.mask?.normalized();
        if !self.mask_animated() {
            return Some(mask);
        }
        Some(
            Mask {
                x: self.property_at(Property::MaskX, local),
                y: self.property_at(Property::MaskY, local),
                width: self.property_at(Property::MaskWidth, local),
                height: self.property_at(Property::MaskHeight, local),
                feather: self.property_at(Property::MaskFeather, local),
                ..mask
            }
            .normalized(),
        )
    }

    /// The window of the (statically cropped) picture the animated crop shows at `local`, as
    /// `(left, top, width, height)` fractions of it: `1 / zoom` of each side, placed by the pan
    /// in the room the zoom leaves. `(0, 0, 1, 1)` when nothing is keyed.
    pub fn crop_window_at(&self, local: f64) -> (f64, f64, f64, f64) {
        if !self.crop_animated() {
            return (0.0, 0.0, 1.0, 1.0);
        }
        let side = 1.0 / self.property_at(Property::CropZoom, local);
        let at = |pan: f64| (1.0 - side) * (1.0 + pan) / 2.0;
        (
            at(self.property_at(Property::CropX, local)),
            at(self.property_at(Property::CropY, local)),
            side,
            side,
        )
    }

    /// Whether the stretch moves: a keyed axis ([`Property::STRETCH`]) whose values differ from its first
    /// key's. The picture's width and height then change apart from frame to frame, which the export
    /// draws on a frame of a fixed size (`engine::cli::stretch`).
    pub fn stretch_moves(&self) -> bool {
        Property::STRETCH.iter().any(|p| {
            let keys = self.property_keys(*p);
            keys.first()
                .is_some_and(|f| keys.iter().any(|k| (k.value - f.value).abs() > 1e-9))
        })
    }

    /// The stretch the clip holds still at, `(width, height)` factors: each axis's static value
    /// ([`Transform::stretch`]), or the one value its keys hold. `None` for a stretch that moves.
    pub fn held_stretch(&self) -> Option<(f64, f64)> {
        if self.stretch_moves() {
            return None;
        }
        let (sx, sy) = self.transform.stretch();
        let held = |p: Property, s: f64| self.property_keys(p).first().map_or(s, |k| k.value);
        Some((held(Property::ScaleX, sx), held(Property::ScaleY, sy)))
    }

    /// Whether the picture's width and height are ever scaled apart: the stretch moves, or holds still
    /// off 1, 1. Keys that hold it at 1 throughout draw nothing (as a crop whose zoom never leaves 1).
    pub fn is_stretched(&self) -> bool {
        self.held_stretch() != Some((1.0, 1.0))
    }

    /// The most each axis is ever stretched, `(width, height)`: the greatest of its keys' values (the
    /// eased curve between them never passes them, [`Easing`]), else its static value.
    pub fn stretch_reach(&self) -> (f64, f64) {
        let (sx, sy) = self.transform.stretch();
        let most = |p: Property, s: f64| self.property_keys(p).iter().map(|k| k.value).reduce(f64::max).unwrap_or(s);
        (most(Property::ScaleX, sx), most(Property::ScaleY, sy))
    }

    // ---- edits ------------------------------------------------------------------

    /// Give `prop` a track to edit: the one it has, else a new one holding what drives it
    /// now (a transform property's bundle keys), so that taking a property over from the bundle
    /// changes nothing about how it moves.
    fn channel_mut(&mut self, prop: Property) -> &mut PropertyTrack {
        let at = match self.channels.iter().position(|c| c.prop == prop) {
            Some(i) => i,
            None => {
                let keys = self.property_keys(prop);
                self.channels.push(PropertyTrack { prop, keys });
                self.channels.len() - 1
            }
        };
        &mut self.channels[at]
    }

    /// Replace `prop`'s keys (sorted here). No keys leaves the property static — and if it was
    /// driven by the bundle, an empty track is kept to say so (it would otherwise fall back to
    /// the bundle).
    pub fn set_property_keys(&mut self, prop: Property, mut keys: Vec<PropertyKey>) {
        by_time(&mut keys);
        match self.channels.iter().position(|c| c.prop == prop) {
            Some(i) => self.channels[i].keys = keys,
            None => self.channels.push(PropertyTrack { prop, keys }),
        }
        self.prune_channels();
    }

    /// Drop the tracks that say nothing: an empty one, unless it is holding a property off the
    /// bundle.
    pub fn prune_channels(&mut self) {
        let bundled = !self.keyframes.is_empty();
        self.channels
            .retain(|c| !c.keys.is_empty() || (bundled && c.prop.is_transform()));
        self.channels.sort_by_key(|c| c.prop);
    }

    /// Put a key into `prop`'s animation ([`upsert`]).
    pub fn insert_property_key(&mut self, prop: Property, key: PropertyKey) {
        let track = self.channel_mut(prop);
        upsert(&mut track.keys, key);
        self.prune_channels();
    }

    /// Set the easing of the segment leaving `prop`'s key at `time` (the key nearest it within
    /// a millisecond). `false` when there is no such key.
    pub fn set_property_easing(&mut self, prop: Property, time: f64, easing: Easing) -> bool {
        if !self.property_keys(prop).iter().any(|k| (k.time - time).abs() <= 1e-3) {
            return false;
        }
        let track = self.channel_mut(prop);
        match track
            .keys
            .iter_mut()
            .filter(|k| (k.time - time).abs() <= 1e-3)
            .min_by(|a, b| (a.time - time).abs().total_cmp(&(b.time - time).abs()))
        {
            Some(key) => {
                key.easing = easing;
                true
            }
            None => false,
        }
    }

    /// Pose the transform as it should read `time` seconds into the clip, in one edit: a number
    /// of `patch` that is keyed gets a key there — in its own track when it has one, else in the
    /// bundle (the bundle's other numbers at their sampled values, as `add_keyframe` puts a key
    /// in) — and every other number, the crop edges always, becomes its static value. A track
    /// left empty to hold a number off the bundle is static, so it stays so.
    pub fn pose_transform(&mut self, time: f64, patch: &TransformPatch) {
        let numbers = patch.animatable();
        let tracked = |c: &Clip, p: Property| c.channel(p).is_some_and(|t| !t.keys.is_empty());
        // (Only the bundle's own five can be driven by it: a stretch with no track is static.)
        let bundled: Vec<(Property, f64)> = numbers
            .iter()
            .copied()
            .filter(|(p, _)| p.is_transform() && self.channel(*p).is_none() && self.is_keyed(*p))
            .collect();
        if !bundled.is_empty() {
            let mut kf = Keyframe::from_transform(time, &self.base_transform_at(time));
            for (p, v) in &bundled {
                match p {
                    Property::Scale => kf.scale = *v,
                    Property::PosX => kf.pos_x = *v,
                    Property::PosY => kf.pos_y = *v,
                    Property::Rotation => kf.rotation = *v,
                    _ => kf.opacity = *v,
                }
            }
            self.insert_keyframe(kf);
        }
        let mut statics = TransformPatch {
            crop_left: patch.crop_left,
            crop_right: patch.crop_right,
            crop_top: patch.crop_top,
            crop_bottom: patch.crop_bottom,
            ..TransformPatch::default()
        };
        for (p, v) in numbers {
            if tracked(self, p) {
                self.insert_property_key(p, PropertyKey::new(time, v));
            } else if !bundled.iter().any(|(b, _)| *b == p) {
                statics.set(p, v);
            }
        }
        statics.apply(&mut self.transform);
    }

    /// Back to the static transform: the bundle and every transform property's track go, the
    /// stretch's included.
    pub fn clear_transform_animation(&mut self) {
        self.keyframes.clear();
        self.channels.retain(|c| !c.prop.is_transform() && !c.prop.is_stretch());
    }

    /// The channels' share of [`Clip::rebase_animation`]: the start moved `by` seconds later
    /// (the head is cut: [`rebase_head`]) or earlier (every key shifts later).
    pub(super) fn rebase_channels(&mut self, by: f64) {
        let tracks: Vec<Property> = self.channels.iter().map(|c| c.prop).collect();
        for prop in tracks {
            let keys = self.property_keys(prop);
            let rebased = if by > 0.0 {
                rebase_head(&keys, by)
            } else {
                keys.into_iter().map(|k| PropertyKey { time: k.time - by, ..k }).collect()
            };
            if let Some(track) = self.channels.iter_mut().find(|c| c.prop == prop) {
                track.keys = rebased;
            }
        }
    }

    /// The keys of `props` (every keyed property when empty) as they would be on a clip whose
    /// start is `offset` seconds *later* than this one's: shifted by it, or — a negative offset
    /// — with the head cut off and the pose it opens on pinned at 0.
    pub fn property_keys_shifted(&self, props: &[Property], offset: f64) -> Vec<PropertyTrack> {
        let props: Vec<Property> = if props.is_empty() {
            Property::ALL.into_iter().filter(|p| self.is_keyed(*p)).collect()
        } else {
            props.to_vec()
        };
        props
            .into_iter()
            .map(|prop| {
                let keys = self.property_keys(prop);
                let keys = if keys.is_empty() {
                    keys
                } else if offset < 0.0 {
                    rebase_head(&keys, -offset)
                } else {
                    keys.into_iter()
                        .map(|k| PropertyKey {
                            time: k.time + offset,
                            ..k
                        })
                        .collect()
                };
                PropertyTrack { prop, keys }
            })
            .collect()
    }
}

/// What differs between the channels of two versions of a clip, one phrase per property
/// that moved (the bundle is [`Timeline::diff`]'s own).
pub(super) fn channel_changes(before: &Clip, after: &Clip) -> Vec<String> {
    let mut parts = Vec::new();
    for prop in Property::ALL {
        if before.channel(prop) == after.channel(prop) {
            continue;
        }
        // What the render sees is what drives the number, not whether it has a track: a
        // transform number the bundle animates, taken over by an empty track (held static), has
        // no keys of its own on either side and still changed; one detached from the bundle with
        // the same keys has not. So compare the effective keys.
        let (a, b) = (before.property_keys(prop), after.property_keys(prop));
        if a == b {
            continue;
        }
        let label = prop.label();
        if a.len() != b.len() {
            parts.push(format!("{label} keyframes {} → {}", a.len(), b.len()));
            continue;
        }
        let plain = |k: &PropertyKey| PropertyKey {
            easing: Easing::Linear,
            ..*k
        };
        if a.iter().zip(&b).any(|(x, y)| plain(x) != plain(y)) {
            parts.push(format!("{label} keyframes changed"));
        }
        let eased = a.iter().zip(&b).filter(|(x, y)| x.easing != y.easing).count();
        if eased > 0 {
            parts.push(format!(
                "easing changed on {eased} {label} keyframe{}",
                if eased == 1 { "" } else { "s" }
            ));
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip() -> Clip {
        Clip::new(Uuid::new_v4(), 0.0, 10.0, 0.0)
    }

    fn key(time: f64, value: f64, easing: Easing) -> PropertyKey {
        PropertyKey { time, value, easing }
    }

    fn bundle_key(time: f64, scale: f64, opacity: f64, easing: Easing) -> Keyframe {
        Keyframe {
            time,
            scale,
            pos_x: 0.0,
            pos_y: 0.0,
            rotation: 0.0,
            opacity,
            easing,
        }
    }

    /// Every easing the editor offers plus an S that turns back.
    fn easings() -> [Easing; 6] {
        [
            Easing::Linear,
            Easing::Hold,
            Easing::EaseIn,
            Easing::EaseOut,
            Easing::EaseInOut,
            Easing::Bezier {
                x1: 0.2,
                y1: 0.9,
                x2: 0.3,
                y2: 0.1,
            },
        ]
    }

    #[test]
    fn a_project_saved_before_channels_has_none_and_writes_none() {
        let json = serde_json::to_value(clip()).unwrap();
        assert!(json.get("channels").is_none(), "{json}");
        let old: Clip = serde_json::from_value(json).unwrap();
        assert!(old.channels.is_empty());

        let mut c = clip();
        c.set_property_keys(
            Property::Brightness,
            vec![key(0.0, 0.0, Easing::EaseIn), key(2.0, 0.5, Easing::Linear)],
        );
        let json = serde_json::to_string(&c).unwrap();
        assert!(json.contains(r#""channels":[{"prop":"brightness","keys":[{"time":0.0,"value":0.0,"easing":"ease_in"},{"time":2.0,"value":0.5}]}]"#), "{json}");
        let back: Clip = serde_json::from_str(&json).unwrap();
        assert_eq!(back.channels, c.channels);
        // A key without an easing is linear, and a track without keys is an empty one.
        let bare: PropertyTrack = serde_json::from_str(r#"{"prop":"volume"}"#).unwrap();
        assert!(bare.keys.is_empty());
        let k: PropertyKey = serde_json::from_str(r#"{"time":1.0,"value":2.0}"#).unwrap();
        assert_eq!(k.easing, Easing::Linear);
        assert_eq!(Property::wire_names().len(), Property::ALL.len());
        for p in Property::ALL {
            assert_eq!(Property::parse(p.as_str()), Some(p));
            assert_eq!(serde_json::to_value(p).unwrap(), p.as_str());
        }
    }

    #[test]
    fn a_keyed_mask_is_sampled_over_the_static_one_and_a_mask_taken_away_draws_nothing() {
        let mut c = clip();
        assert_eq!(c.mask_at(1.0), None);
        c.set_property_keys(
            Property::MaskX,
            vec![key(0.0, 0.2, Easing::Linear), key(2.0, 0.6, Easing::Linear)],
        );
        assert!(!c.mask_animated() && c.mask_at(1.0).is_none(), "no mask, nothing to key");
        c.mask = Some(Mask {
            y: 0.3,
            feather: 0.4,
            ..Mask::default()
        });
        assert!(c.mask_animated());
        let m = c.mask_at(1.0).unwrap();
        assert!((m.x - 0.4).abs() < 1e-12 && m.y == 0.3 && m.feather == 0.4, "{m:?}");
        assert_eq!(c.static_value(Property::MaskY), 0.3);
        // Out of range on file, held to the static mask's range on read.
        c.set_property_keys(Property::MaskWidth, vec![key(0.0, 7.0, Easing::Linear)]);
        assert_eq!(c.mask_at(0.0).unwrap().width, MAX_MASK_SIZE);
        assert!(Property::MaskFeather.check(1.5).is_err() && Property::MaskX.check(0.5).is_ok());
    }

    #[test]
    fn a_keyed_crop_is_a_window_of_the_picture_s_own_shape_and_one_that_never_zooms_is_none() {
        let mut c = clip();
        assert_eq!(c.crop_window_at(0.0), (0.0, 0.0, 1.0, 1.0));
        // Pans and a zoom held at 1 show the whole picture: not animated, nothing to draw.
        c.set_property_keys(Property::CropX, vec![key(0.0, -1.0, Easing::Linear)]);
        c.set_property_keys(
            Property::CropZoom,
            vec![key(0.0, 1.0, Easing::Linear), key(2.0, 1.0, Easing::Linear)],
        );
        assert!(c.is_keyed(Property::CropZoom) && !c.crop_animated());
        assert_eq!(c.crop_window_at(1.0), (0.0, 0.0, 1.0, 1.0));
        c.set_property_keys(Property::CropX, vec![]);
        c.set_property_keys(
            Property::CropZoom,
            vec![key(0.0, 1.0, Easing::Linear), key(2.0, 4.0, Easing::Linear)],
        );
        assert!(c.crop_animated());
        // Centred by default: zoom 2.5 at 1 s is 0.4 of each side, 0.3 either side of it.
        let (l, t, w, h) = c.crop_window_at(1.0);
        assert!((w - 0.4).abs() < 1e-12 && w == h && (l - 0.3).abs() < 1e-12 && (t - 0.3).abs() < 1e-12);
        // A pan of -1 / 1 puts the window against the edge, never past it.
        c.set_property_keys(Property::CropX, vec![key(0.0, -1.0, Easing::Linear)]);
        c.set_property_keys(Property::CropY, vec![key(0.0, 1.0, Easing::Linear)]);
        let (l, t, w, h) = c.crop_window_at(1.0);
        assert!(l.abs() < 1e-12 && (t + h - 1.0).abs() < 1e-12 && (l + w) <= 1.0);
        // The zoom never goes out past the whole picture.
        assert!(Property::CropZoom.check(0.5).is_err() && Property::CropZoom.clamp(0.5) == 1.0);
        assert_eq!(Property::CropZoom.neutral(), 1.0);
    }

    #[test]
    fn an_unkeyed_property_is_its_static_value() {
        let mut c = clip();
        c.color.brightness = 0.25;
        c.volume = 0.5;
        assert!(!c.is_keyed(Property::Brightness) && !c.color_animated() && !c.volume_animated());
        assert_eq!(c.color_at(3.0), c.color);
        assert_eq!(c.volume_at(3.0), 0.5);
        assert_eq!(c.transform_at(3.0), c.transform);
        assert!(c.property_keys(Property::Brightness).is_empty());
    }

    #[test]
    fn a_channel_animates_one_number_and_leaves_the_rest_alone() {
        let mut c = clip();
        c.transform.scale = 1.5;
        c.color.contrast = 1.2;
        c.set_property_keys(
            Property::Opacity,
            vec![key(0.0, 0.0, Easing::Linear), key(2.0, 1.0, Easing::Linear)],
        );
        assert!(c.is_animated() && c.is_keyed(Property::Opacity) && !c.is_keyed(Property::Scale));
        let t = c.transform_at(1.0);
        assert!((t.opacity - 0.5).abs() < 1e-12, "{t:?}");
        assert_eq!((t.scale, t.pos_x, t.rotation), (1.5, 0.0, 0.0), "the static numbers stay");
        assert!(!c.zoom_animated());
        assert_eq!(c.color_at(1.0), c.color);

        c.set_property_keys(
            Property::Brightness,
            vec![key(1.0, -0.5, Easing::Linear), key(3.0, 0.5, Easing::Linear)],
        );
        assert!(c.color_animated());
        let col = c.color_at(2.0);
        assert!((col.brightness - 0.0).abs() < 1e-12 && col.contrast == 1.2, "{col:?}");
        // Held flat before the first key and after the last.
        assert_eq!(c.color_at(0.0).brightness, -0.5);
        assert_eq!(c.color_at(9.0).brightness, 0.5);

        c.set_property_keys(
            Property::Volume,
            vec![key(0.0, 0.0, Easing::Linear), key(4.0, 2.0, Easing::Linear)],
        );
        assert!((c.volume_at(1.0) - 0.5).abs() < 1e-12);
        // The static volume is the value of a clip with no track.
        c.set_property_keys(Property::Volume, vec![]);
        assert!(!c.volume_animated() && c.channel(Property::Volume).is_none());
    }

    #[test]
    fn a_track_is_read_in_range_and_in_time_order() {
        let mut c = clip();
        c.channels.push(PropertyTrack {
            prop: Property::Saturation,
            keys: vec![key(2.0, 99.0, Easing::Linear), key(0.0, f64::NAN, Easing::Linear)],
        });
        let keys = c.property_keys(Property::Saturation);
        assert_eq!(
            keys.iter().map(|k| (k.time, k.value)).collect::<Vec<_>>(),
            [(0.0, 1.0), (2.0, 3.0)],
            "NaN is neutral, the rest is held to 0..=3"
        );
        assert_eq!(Property::Scale.clamp(-3.0), 1e-6);
        assert_eq!(Property::Volume.clamp(40.0), MAX_CHANNEL_VOLUME);
        assert!(Property::Opacity.check(1.5).is_err() && Property::Opacity.check(0.5).is_ok());
        assert!(Property::Scale.check(0.0).is_err() && Property::PosX.check(f64::INFINITY).is_err());
        assert!(Property::Gamma.check(0.05).is_err() && Property::Temperature.check(-1.0).is_ok());
    }

    #[test]
    fn a_property_without_a_track_reads_through_the_legacy_bundle_untouched() {
        let mut c = clip();
        c.keyframes = vec![
            bundle_key(2.0, 2.0, 0.5, Easing::EaseOut),
            bundle_key(0.0, 1.0, 1.0, Easing::EaseIn),
        ];
        for p in Property::TRANSFORM {
            assert!(c.is_keyed(p));
        }
        assert!(!c.is_keyed(Property::Volume));
        // The same polyline the bundle has always drawn, sample for sample.
        assert_eq!(c.property_curve(Property::Scale), c.keyframe_channel(|k| k.scale));
        assert_eq!(c.property_curve(Property::Opacity), c.keyframe_channel(|k| k.opacity));
        let by_bundle = |local: f64| interpolate(&c.keyframe_channel(|k| k.scale), local).unwrap();
        for i in 0..=40 {
            let local = f64::from(i) * 0.06;
            assert_eq!(c.transform_at(local).scale, by_bundle(local));
        }
    }

    #[test]
    fn taking_a_property_over_from_the_bundle_changes_nothing_about_how_it_moves() {
        let mut c = clip();
        c.keyframes = vec![
            bundle_key(0.0, 1.0, 1.0, Easing::EaseInOut),
            bundle_key(2.0, 2.0, 0.5, Easing::Hold),
            bundle_key(3.0, 1.0, 0.0, Easing::Linear),
        ];
        let before = c.clone();
        // Keying the opacity once more: its bundle keys come along, and the new one splits a segment.
        c.insert_property_key(
            Property::Opacity,
            PropertyKey::new(1.0, before.property_at(Property::Opacity, 1.0)),
        );
        assert!(c.channel(Property::Opacity).is_some() && c.channel(Property::Scale).is_none());
        for i in 0..=120 {
            let local = f64::from(i) * 0.03;
            for p in Property::TRANSFORM {
                // The one that got a key re-draws its curve (see the next test); the others are as they were.
                let tol = if p == Property::Opacity { 1.5e-2 } else { 1e-9 };
                let (a, b) = (before.property_at(p, local), c.property_at(p, local));
                assert!((a - b).abs() < tol, "{p:?} at {local}: {a} became {b}");
            }
        }
        // ... and an empty track holds a property off the bundle without touching the others.
        c.set_property_keys(Property::Scale, vec![]);
        assert!(!c.is_keyed(Property::Scale) && c.is_keyed(Property::PosX));
        assert_eq!(c.property_at(Property::Scale, 1.0), c.transform.scale);
        assert!(c.channel(Property::Scale).is_some_and(|t| t.keys.is_empty()));
        // Once the bundle is gone the empty track has nothing to say.
        c.keyframes.clear();
        c.prune_channels();
        assert!(c.channel(Property::Scale).is_none());
        assert!(c.channel(Property::Opacity).is_some());
    }

    #[test]
    fn a_key_put_on_the_curve_does_not_change_it() {
        for easing in easings() {
            let mut c = clip();
            c.set_property_keys(
                Property::Brightness,
                vec![key(1.0, -0.4, easing), key(5.0, 0.6, Easing::Linear)],
            );
            let before = c.clone();
            let at = 2.7;
            c.insert_property_key(
                Property::Brightness,
                PropertyKey::new(at, before.property_at(Property::Brightness, at)),
            );
            assert_eq!(c.property_keys(Property::Brightness).len(), 3);
            // The same curve drawn in two pieces of 12 straight lines each differs from the one
            // drawn in 12 by how a steep stretch is drawn (about 0.003 of a range of 1 here);
            // the S that turns back is re-fitted (a few hundredths); a line and a hold are exact.
            let tol = match easing {
                Easing::Linear | Easing::Hold => 1e-9,
                Easing::Bezier { .. } => 0.05,
                _ => 1.5e-2,
            };
            for i in 0..=100 {
                let local = f64::from(i) * 0.06;
                let (a, b) = (before.color_at(local).brightness, c.color_at(local).brightness);
                assert!((a - b).abs() <= tol, "{easing:?} at {local}: {a} became {b}");
            }
        }
        // Re-keying a moment moves the value and keeps how it leaves.
        let mut c = clip();
        c.set_property_keys(
            Property::Gamma,
            vec![key(0.0, 1.0, Easing::Hold), key(2.0, 2.0, Easing::Linear)],
        );
        c.insert_property_key(Property::Gamma, PropertyKey::new(0.0, 1.5));
        assert_eq!(c.property_keys(Property::Gamma)[0], key(0.0, 1.5, Easing::Hold));
    }

    #[test]
    fn the_easing_of_a_segment_is_set_on_the_key_that_leaves_it() {
        let mut c = clip();
        c.set_property_keys(
            Property::Contrast,
            vec![key(0.0, 1.0, Easing::Linear), key(2.0, 2.0, Easing::Linear)],
        );
        assert!(c.set_property_easing(Property::Contrast, 0.0004, Easing::Hold));
        assert_eq!(c.property_keys(Property::Contrast)[0].easing, Easing::Hold);
        assert_eq!(c.property_at(Property::Contrast, 1.0), 1.0, "a hold steps at the next key");
        assert!(!c.set_property_easing(Property::Contrast, 1.0, Easing::Hold), "no key at 1 s");
        assert!(
            !c.set_property_easing(Property::Saturation, 0.0, Easing::Hold),
            "no track, no key"
        );
        assert!(
            c.channel(Property::Saturation).is_none(),
            "a refused easing leaves no track behind"
        );
        // A bundle-driven property is taken over by it.
        let mut b = clip();
        b.keyframes = vec![
            bundle_key(0.0, 1.0, 1.0, Easing::Linear),
            bundle_key(2.0, 2.0, 0.0, Easing::Linear),
        ];
        assert!(b.set_property_easing(Property::Opacity, 0.0, Easing::Hold));
        assert_eq!(b.property_at(Property::Opacity, 1.0), 1.0);
        assert_eq!(
            b.keyframes[0].easing,
            Easing::Linear,
            "the bundle's other numbers keep theirs"
        );
        assert!((b.property_at(Property::Scale, 1.0) - 1.5).abs() < 1e-12);
    }

    /// The channel's value at `at`, from the original, minus the head cut off.
    fn cut_matches(original: &Clip, prop: Property, by: f64, tol: f64) -> Clip {
        let mut cut = original.clone();
        cut.rebase_animation(by);
        for i in 0..=140 {
            let local = f64::from(i) * 0.05;
            let (a, b) = (original.property_at(prop, local + by), cut.property_at(prop, local));
            assert!(
                (a - b).abs() <= tol,
                "{prop:?} cut at {by}: at {local} the original is {a}, the cut {b}"
            );
        }
        cut
    }

    #[test]
    fn a_cut_head_keeps_every_channel_exactly_where_it_was() {
        for easing in easings() {
            let mut c = clip();
            c.set_property_keys(
                Property::Saturation,
                vec![
                    key(0.0, 1.0, easing),
                    key(2.0, 2.5, Easing::EaseInOut),
                    key(2.0 + 1e-3, 0.5, easing),
                    key(5.0, 1.5, Easing::Linear),
                ],
            );
            c.set_property_keys(
                Property::Volume,
                vec![
                    key(1.0, 0.2, easing),
                    key(4.0, 1.8, Easing::Hold),
                    key(6.0, 1.0, Easing::Linear),
                ],
            );
            // Before the first key, on a key, inside each kind of segment, past the last key.
            for by in [0.0, 0.5, 1.0, 1.7, 2.0, 2.0005, 3.0, 4.0, 4.5, 5.0, 6.0, 7.0] {
                if by == 0.0 {
                    continue;
                }
                for prop in [Property::Saturation, Property::Volume] {
                    cut_matches(&c, prop, by, 1e-9);
                }
            }
        }
    }

    #[test]
    fn a_cut_head_keeps_the_hold_and_the_bundle_beside_the_channels() {
        let mut c = clip();
        c.keyframes = vec![
            bundle_key(0.0, 1.0, 1.0, Easing::EaseIn),
            bundle_key(3.0, 2.0, 0.2, Easing::Linear),
        ];
        c.set_property_keys(
            Property::Gamma,
            vec![key(0.0, 1.0, Easing::Hold), key(4.0, 2.0, Easing::Linear)],
        );
        let cut = cut_matches(&c, Property::Gamma, 2.0, 1e-12);
        assert_eq!(cut.property_keys(Property::Gamma)[0].easing, Easing::Hold, "still a hold");
        assert_eq!(cut.property_keys(Property::Gamma).len(), 2);
        for prop in Property::TRANSFORM {
            cut_matches(&c, prop, 1.3, 1e-9);
        }
        // Earlier instead: every key moves later, the head holds the first key's value.
        let mut late = c.clone();
        late.rebase_animation(-1.5);
        assert_eq!(late.property_keys(Property::Gamma)[0].time, 1.5);
        assert_eq!(late.property_at(Property::Gamma, 0.0), 1.0);
        assert!((late.property_at(Property::Gamma, 3.5) - c.property_at(Property::Gamma, 2.0)).abs() < 1e-12);
    }

    #[test]
    fn a_range_slice_and_a_split_carry_channels_with_the_footage() {
        use crate::model::{Timeline, Track};
        let mut c = clip();
        c.set_property_keys(
            Property::Brightness,
            vec![key(0.0, -1.0, Easing::EaseInOut), key(8.0, 1.0, Easing::Linear)],
        );
        c.set_property_keys(
            Property::Volume,
            vec![key(2.0, 1.0, Easing::Linear), key(6.0, 0.0, Easing::Linear)],
        );
        let mut track = Track::new(StreamKind::Video, "V1");
        track.clips.push(c.clone());
        let mut tl = Timeline {
            tracks: vec![track],
            ..Timeline::default()
        };
        // A range export starting 3 s in.
        let sliced = tl.slice(3.0, 9.0);
        let s = &sliced.tracks[0].clips[0];
        for i in 0..=100 {
            let local = f64::from(i) * 0.05;
            assert!((s.color_at(local).brightness - c.color_at(local + 3.0).brightness).abs() < 1e-9);
            assert!((s.volume_at(local) - c.volume_at(local + 3.0)).abs() < 1e-9);
        }
        // A split: the two halves play the animation the whole clip did.
        let (left, right) = tl.split_clip(c.id, 3.0).unwrap();
        for i in 0..=100 {
            let local = f64::from(i) * 0.05;
            assert!(
                (right.color_at(local).brightness - c.color_at(local + 3.0).brightness).abs() < 1e-9,
                "right half at {local}"
            );
            assert!((right.volume_at(local) - c.volume_at(local + 3.0)).abs() < 1e-9);
            if local < 3.0 {
                assert!((left.color_at(local).brightness - c.color_at(local).brightness).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn a_split_also_keeps_the_legacy_bundle_playing_through() {
        use crate::model::{Timeline, Track};
        let mut c = clip();
        c.keyframes = vec![
            bundle_key(0.0, 1.0, 1.0, Easing::EaseInOut),
            bundle_key(6.0, 2.0, 0.0, Easing::Linear),
        ];
        let mut track = Track::new(StreamKind::Video, "V1");
        track.clips.push(c.clone());
        let mut tl = Timeline {
            tracks: vec![track],
            ..Timeline::default()
        };
        let (left, right) = tl.split_clip(c.id, 2.5).unwrap();
        for i in 0..=60 {
            let local = f64::from(i) * 0.05;
            assert!((right.transform_at(local).scale - c.transform_at(local + 2.5).scale).abs() < 1e-9);
            assert!((right.transform_at(local).opacity - c.transform_at(local + 2.5).opacity).abs() < 1e-9);
            assert_eq!(left.transform_at(local), c.transform_at(local));
        }
    }

    #[test]
    fn detached_sound_takes_the_volume_curve_through_the_fader_ratio() {
        use crate::model::{Timeline, Track};
        let mut c = clip();
        c.set_property_keys(
            Property::Volume,
            vec![key(0.0, 0.5, Easing::EaseIn), key(4.0, 1.0, Easing::Linear)],
        );
        let mut video = Track::new(StreamKind::Video, "V1");
        video.volume = 0.5;
        video.clips.push(c.clone());
        let mut audio = Track::new(StreamKind::Audio, "A1");
        audio.volume = 1.0;
        let mut tl = Timeline {
            tracks: vec![video, audio],
            ..Timeline::default()
        };
        let done = tl.detach_audio(c.id, true).unwrap();
        // The picture track's fader (0.5) rode this sound; the audio track's (1.0) rides it now.
        let keys = done.clip.property_keys(Property::Volume);
        assert_eq!(
            keys.iter().map(|k| (k.time, k.value, k.easing)).collect::<Vec<_>>(),
            [(0.0, 0.25, Easing::EaseIn), (4.0, 0.5, Easing::Linear)]
        );
        assert!(
            tl.clip(c.id).unwrap().volume_animated(),
            "the picture keeps its own, inert while muted"
        );
    }

    /// The audio track's gain through its fader, which is what is heard.
    fn heard(tl: &Timeline, id: Uuid, at: f64) -> f64 {
        let (ti, _) = tl.locate(id).unwrap();
        f64::from(tl.tracks[ti].volume) * tl.clip(id).unwrap().volume_at(at)
    }

    #[test]
    fn a_keyed_volume_that_the_fader_ratio_would_push_past_the_cap_goes_to_an_equal_fader_lane() {
        use crate::model::{Timeline, Track};
        let keyed = |top: f64| {
            let mut c = clip();
            c.set_property_keys(
                Property::Volume,
                vec![key(0.0, 0.5, Easing::Linear), key(4.0, top, Easing::Linear)],
            );
            c
        };
        let build = |picture: &Clip, v_fader: f32, a_fader: f32| {
            let mut video = Track::new(StreamKind::Video, "V1");
            video.volume = v_fader;
            video.clips.push(picture.clone());
            let mut audio = Track::new(StreamKind::Audio, "A1");
            audio.volume = a_fader;
            Timeline {
                tracks: vec![video, audio],
                ..Timeline::default()
            }
        };
        // Picture fader 4, audio fader 1: the ratio is 4, and 1.5 * 4 is past the cap of 4. The
        // sound goes to a new lane at the picture's fader with its keys as they are, and is
        // exactly as loud as it was (the picture's own gain through its fader).
        let picture = keyed(1.5);
        let mut tl = build(&picture, 4.0, 1.0);
        let done = tl.detach_audio(picture.id, true).unwrap();
        assert!(done.created_track);
        assert_eq!(tl.tracks[2].volume, 4.0);
        assert_eq!(done.clip.property_keys(Property::Volume)[1].value, 1.5);
        for t in [0.0, 1.0, 2.5, 4.0] {
            let was = 4.0 * picture.volume_at(t);
            assert!((heard(&tl, done.clip.id, t) - was).abs() < 1e-6, "at {t}: {was}");
        }
        // The same keys that stay under the cap take the ordinary route onto A1 and are scaled
        // by the ratio: 1.5 * 2 = 3.
        let picture = keyed(1.5);
        let mut tl = build(&picture, 2.0, 1.0);
        let done = tl.detach_audio(picture.id, true).unwrap();
        assert!(!done.created_track && tl.tracks.len() == 2);
        assert_eq!(done.clip.property_keys(Property::Volume)[1].value, 3.0);
        for t in [0.0, 2.0, 4.0] {
            assert!((heard(&tl, done.clip.id, t) - 2.0 * picture.volume_at(t)).abs() < 1e-6);
        }
        // An existing lane with the picture's fader is used before a new one is made.
        let picture = keyed(1.5);
        let mut tl = build(&picture, 4.0, 1.0);
        let mut same = Track::new(StreamKind::Audio, "A2");
        same.volume = 4.0;
        tl.tracks.push(same);
        let done = tl.detach_audio(picture.id, true).unwrap();
        assert!(!done.created_track);
        assert_eq!(tl.tracks[2].clips.len(), 1);
        // A ratio below one never reaches the cap, and a static volume is not capped at all.
        let picture = keyed(3.0);
        let mut tl = build(&picture, 1.0, 2.0);
        assert!(!tl.detach_audio(picture.id, true).unwrap().created_track);
        let mut plain = clip();
        plain.volume = 3.0;
        let mut tl = build(&plain, 4.0, 1.0);
        let done = tl.detach_audio(plain.id, true).unwrap();
        assert!(!done.created_track);
        assert_eq!(done.clip.volume, 12.0, "unchanged: the static path has no cap");
    }

    #[test]
    fn a_cut_range_tail_opens_on_the_pose_the_clip_had_there() {
        use crate::model::{Timeline, Track};
        let build = |c: &Clip| {
            let mut track = Track::new(StreamKind::Video, "V1");
            track.clips.push(c.clone());
            Timeline {
                tracks: vec![track],
                ..Timeline::default()
            }
        };
        let mut c = clip();
        c.keyframes = vec![
            bundle_key(0.0, 1.0, 1.0, Easing::EaseInOut),
            bundle_key(6.0, 2.0, 0.0, Easing::Linear),
        ];
        c.set_property_keys(
            Property::Brightness,
            vec![key(0.0, -0.5, Easing::EaseIn), key(8.0, 0.5, Easing::Linear)],
        );
        c.set_property_keys(
            Property::Volume,
            vec![key(0.0, 0.2, Easing::Hold), key(5.0, 1.0, Easing::Linear)],
        );
        // Source 2..4 is cut out of a 0..10 clip: the head plays 0..2, the tail 4..10, and the
        // tail starts 4 s into the whole clip's animation.
        let mut tl = build(&c);
        let pieces = tl.cut_clip_range(c.id, 2.0, 4.0).unwrap();
        let (head, tail) = (&pieces[0], &pieces[1]);
        assert_eq!((head.timeline_start, tail.timeline_start), (0.0, 2.0));
        for i in 0..=60 {
            let local = f64::from(i) * 0.05;
            let was = |at: f64| (c.transform_at(at).scale, c.color_at(at).brightness, c.volume_at(at));
            let now = |p: &Clip| (p.transform_at(local).scale, p.color_at(local).brightness, p.volume_at(local));
            assert_eq!(now(head), was(local), "the head plays what it played");
            let (a, b) = (now(tail), was(local + 4.0));
            assert!(
                (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9 && (a.2 - b.2).abs() < 1e-9,
                "at {local}: {a:?} against {b:?}"
            );
        }
        // A cut at the very head leaves the tail alone: a head trim of the same amount.
        let mut tl = build(&c);
        let pieces = tl.cut_clip_range(c.id, 0.0, 3.0).unwrap();
        assert_eq!(pieces.len(), 1);
        let tail = &pieces[0];
        assert_eq!((tail.id, tail.timeline_start), (c.id, 0.0));
        for i in 0..=40 {
            let local = f64::from(i) * 0.05;
            assert!((tail.volume_at(local) - c.volume_at(local + 3.0)).abs() < 1e-9);
            assert!((tail.transform_at(local).scale - c.transform_at(local + 3.0).scale).abs() < 1e-9);
        }
        // A reversed clip plays its upper span first; its tail is the lower one.
        let mut back = c.clone();
        back.speed = -1.0;
        let mut tl = build(&back);
        let pieces = tl.cut_clip_range(back.id, 2.0, 4.0).unwrap();
        let tail = &pieces[1];
        assert_eq!((pieces[0].source_in, tail.source_out), (4.0, 2.0));
        for i in 0..=40 {
            let local = f64::from(i) * 0.05;
            // 6 s of the head (source 4..10) plus the 2 s removed come first.
            assert!((tail.volume_at(local) - back.volume_at(local + 8.0)).abs() < 1e-9);
        }
        // And at speed 2 the animation is in timeline seconds: the head is 1 s, the cut 1 s.
        let mut fast = c.clone();
        fast.speed = 2.0;
        let mut tl = build(&fast);
        let pieces = tl.cut_clip_range(fast.id, 2.0, 4.0).unwrap();
        let tail = &pieces[1];
        for i in 0..=40 {
            let local = f64::from(i) * 0.05;
            assert!((tail.volume_at(local) - fast.volume_at(local + 2.0)).abs() < 1e-9);
        }
    }

    #[test]
    fn copying_keys_shifts_them_and_a_negative_offset_cuts_the_head() {
        let mut c = clip();
        c.set_property_keys(
            Property::Volume,
            vec![key(1.0, 0.0, Easing::Linear), key(3.0, 2.0, Easing::Linear)],
        );
        c.keyframes = vec![
            bundle_key(0.0, 1.0, 1.0, Easing::Linear),
            bundle_key(2.0, 2.0, 0.0, Easing::Linear),
        ];
        let all = c.property_keys_shifted(&[], 0.5);
        let props: Vec<Property> = all.iter().map(|t| t.prop).collect();
        assert_eq!(
            props,
            [
                Property::Scale,
                Property::PosX,
                Property::PosY,
                Property::Rotation,
                Property::Opacity,
                Property::Volume
            ]
        );
        let volume = all.iter().find(|t| t.prop == Property::Volume).unwrap();
        assert_eq!(volume.keys.iter().map(|k| k.time).collect::<Vec<_>>(), [1.5, 3.5]);
        let cut = c.property_keys_shifted(&[Property::Volume], -2.0);
        assert_eq!(
            cut[0].keys.iter().map(|k| (k.time, k.value)).collect::<Vec<_>>(),
            [(0.0, 1.0), (1.0, 2.0)],
            "2 s in, the volume is at 1 and the last key 1 s later"
        );
        assert!(c.property_keys_shifted(&[Property::Gamma], 1.0)[0].keys.is_empty());
    }

    /// The clip `frontend/src/lib/channels.test.ts` builds too.
    fn mirrored() -> Clip {
        let mut c = clip();
        c.keyframes = vec![
            bundle_key(0.0, 1.0, 1.0, Easing::EaseOut),
            bundle_key(2.0, 2.0, 0.5, Easing::Linear),
        ];
        c.set_property_keys(
            Property::Volume,
            vec![
                key(0.2, 0.2, Easing::EaseIn),
                key(1.1, 1.8, Easing::Linear),
                key(1.7, 0.4, Easing::Hold),
                key(2.2013, 1.0, Easing::Linear),
            ],
        );
        c.set_property_keys(
            Property::Brightness,
            vec![
                key(0.0, -0.3, Easing::EaseInOut),
                key(
                    2.0,
                    0.4,
                    Easing::Bezier {
                        x1: 0.2,
                        y1: 0.9,
                        x2: 0.3,
                        y2: 1.0,
                    },
                ),
                key(3.0, 0.0, Easing::Linear),
            ],
        );
        c
    }

    /// The numbers `frontend/src/lib/channels.test.ts` pins too: the TS mirror is the harness's
    /// whole idea of a channel, so a rule changed here has to change there.
    #[test]
    fn channels_match_the_frontend_mirror_bit_for_bit() {
        let c = mirrored();
        let volume = [
            (0.0, 0.2),
            (0.5, 0.449862273587892),
            (1.1, 1.8),
            (1.4, 1.1000000000000005),
            (1.7, 0.4),
            (1.9, 0.4),
            (2.2013, 1.0),
            (3.0, 1.0),
        ];
        for (t, want) in volume {
            assert_eq!(c.volume_at(t), want, "volume at {t}");
        }
        let brightness = [
            (0.25, -0.27559255044876013),
            (0.9, -0.0092929134307706),
            (1.6, 0.3402597151672505),
            (2.5, 0.020021298908220964),
        ];
        for (t, want) in brightness {
            assert_eq!(c.color_at(t).brightness, want, "brightness at {t}");
        }
        // The bundle still drives what has no track.
        let at = c.transform_at(1.0);
        assert_eq!((at.scale, at.opacity), (1.6846431874269898, 0.6576784062865051));
        // A head cut inside an eased segment: the pose pinned, the rest baked into plain keys.
        let rebased: Vec<(f64, f64, Easing)> = super::rebase_head(&c.property_keys(Property::Volume), 0.9)
            .iter()
            .map(|k| (k.time, k.value, k.easing))
            .collect();
        assert_eq!(
            rebased,
            [
                (0.0, 1.2578044843619944, Easing::Linear),
                (0.050000000000000155, 1.3834554717250953, Easing::Linear),
                (0.1250000000000001, 1.5842902877063407, Easing::Linear),
                (0.20000000000000007, 1.8, Easing::Linear),
                (0.7999999999999999, 0.4, Easing::Hold),
                (1.3013, 1.0, Easing::Linear),
            ]
        );
        // A key put inside an eased segment splits it (de Casteljau, each half in its own unit square).
        let mut split = c.clone();
        split.insert_property_key(Property::Volume, PropertyKey::new(0.7, 0.55));
        let keys: Vec<(f64, f64, Easing)> = split
            .property_keys(Property::Volume)
            .iter()
            .map(|k| (k.time, k.value, k.easing))
            .collect();
        let bezier = |x1, y1, x2, y2| Easing::Bezier { x1, y1, x2, y2 };
        assert_eq!(
            keys,
            [
                (
                    0.2,
                    0.2,
                    bezier(0.31544631633977743, 0.0, 0.681034420783558, 0.4617901153530115)
                ),
                (0.7, 0.55, bezier(0.5568358766841033, 0.4548965203318149, 1.0, 1.0)),
                (1.1, 1.8, Easing::Linear),
                (1.7, 0.4, Easing::Hold),
                (2.2013, 1.0, Easing::Linear),
            ]
        );
        // A transform number taken off the bundle keeps the bundle's keys and shapes, and splits.
        let mut taken = c;
        taken.insert_property_key(Property::Scale, PropertyKey::new(1.0, 1.5));
        let keys: Vec<(f64, f64, Easing)> = taken
            .property_keys(Property::Scale)
            .iter()
            .map(|k| (k.time, k.value, k.easing))
            .collect();
        assert_eq!(
            keys,
            [
                (0.0, 1.0, bezier(0.0, 0.0, 0.4542081650096481, 0.5719165400747731)),
                (
                    1.0,
                    1.5,
                    bezier(0.3264332254175324, 0.5558502990076779, 0.6856271141503777, 1.0)
                ),
                (2.0, 2.0, Easing::Linear),
            ]
        );
        // A keyed mask and crop, sampled.
        let mut m = clip();
        m.mask = Some(Mask::default());
        m.set_property_keys(
            Property::MaskX,
            vec![key(0.0, 0.2, Easing::EaseInOut), key(2.0, 0.8, Easing::Linear)],
        );
        m.set_property_keys(
            Property::MaskWidth,
            vec![key(0.5, 0.3, Easing::EaseOut), key(1.5, 2.5, Easing::Linear)],
        );
        m.set_property_keys(
            Property::CropZoom,
            vec![key(0.0, 1.0, bezier(0.2, 0.9, 0.3, 1.0)), key(2.0, 3.0, Easing::Linear)],
        );
        m.set_property_keys(
            Property::CropX,
            vec![key(0.0, -0.5, Easing::Linear), key(2.0, 0.5, Easing::Linear)],
        );
        let sampled: Vec<_> = [0.7, 1.3]
            .iter()
            .map(|&t| {
                let mask = m.mask_at(t).unwrap();
                (mask.x, mask.width, m.crop_window_at(t))
            })
            .collect();
        assert_eq!(
            sampled,
            [
                (
                    0.3543110794166814,
                    0.8226810657360628,
                    (
                        0.26972959942593694,
                        0.3173289405011023,
                        0.3653421189977955,
                        0.3653421189977955
                    )
                ),
                (
                    0.6456889205833187,
                    1.8910558007089358,
                    (
                        0.38105606409439846,
                        0.33135309921252043,
                        0.3372938015749592,
                        0.3372938015749592
                    )
                ),
            ]
        );
    }

    #[test]
    fn the_diff_names_the_property_that_moved() {
        let before = clip();
        let mut after = before.clone();
        after.set_property_keys(
            Property::Volume,
            vec![key(0.0, 1.0, Easing::Linear), key(2.0, 0.0, Easing::Linear)],
        );
        assert_eq!(channel_changes(&before, &after), ["volume keyframes 0 → 2"]);
        let mut later = after.clone();
        later.channels[0].keys[1].value = 0.5;
        assert_eq!(channel_changes(&after, &later), ["volume keyframes changed"]);
        let mut eased = after.clone();
        eased.channels[0].keys[0].easing = Easing::Hold;
        assert_eq!(channel_changes(&after, &eased), ["easing changed on 1 volume keyframe"]);
        assert!(channel_changes(&after, &after).is_empty());
    }

    #[test]
    fn holding_a_bundle_driven_number_static_is_a_change_and_taking_it_over_unchanged_is_not() {
        let mut before = clip();
        before.keyframes = vec![
            bundle_key(0.0, 1.0, 1.0, Easing::Linear),
            bundle_key(2.0, 2.0, 0.0, Easing::Linear),
        ];
        // The opacity held static by an empty track: the render changed, so the diff says so.
        let mut held = before.clone();
        held.set_property_keys(Property::Opacity, vec![]);
        assert_eq!(held.channels.len(), 1, "the empty track is kept: the bundle would drive it");
        assert_eq!(channel_changes(&before, &held), ["opacity keyframes 2 → 0"]);
        assert_eq!(channel_changes(&held, &before), ["opacity keyframes 0 → 2"]);
        // Taking a number over with the keys the bundle already gave it changes nothing the
        // render sees, and the diff does not claim it does.
        let mut taken = before.clone();
        taken.set_property_keys(Property::Scale, before.property_keys(Property::Scale));
        assert_eq!(taken.channels.len(), 1);
        assert!(channel_changes(&before, &taken).is_empty());
        // ... and a track that says nothing against a bundle that says nothing is no change.
        let (bare, mut idle) = (clip(), clip());
        idle.channels.push(PropertyTrack {
            prop: Property::Opacity,
            keys: vec![],
        });
        assert!(channel_changes(&bare, &idle).is_empty());
        // Retiming the keys it took over is a change to that number.
        let mut retimed = taken.clone();
        retimed.channels[0].keys[1].time = 3.0;
        assert_eq!(channel_changes(&taken, &retimed), ["scale keyframes changed"]);
    }

    fn moved(x: f64, y: f64) -> TransformPatch {
        TransformPatch {
            pos_x: Some(x),
            pos_y: Some(y),
            ..TransformPatch::default()
        }
    }

    #[test]
    fn posing_an_unkeyed_clip_writes_its_static_transform() {
        let mut c = clip();
        c.pose_transform(
            1.0,
            &TransformPatch {
                scale: Some(0.5),
                crop_left: Some(0.1),
                ..moved(0.2, -0.1)
            },
        );
        assert!(c.keyframes.is_empty() && c.channels.is_empty());
        assert_eq!(
            (c.transform.scale, c.transform.pos_x, c.transform.pos_y, c.transform.crop_left),
            (0.5, 0.2, -0.1, 0.1)
        );
    }

    #[test]
    fn posing_a_bundle_keyed_clip_keys_the_bundle_at_the_time() {
        let mut c = clip();
        c.keyframes = vec![
            bundle_key(0.0, 1.0, 1.0, Easing::Linear),
            bundle_key(2.0, 2.0, 0.0, Easing::Linear),
        ];
        c.pose_transform(
            1.0,
            &TransformPatch {
                crop_top: Some(0.2),
                ..moved(0.3, 0.1)
            },
        );
        assert_eq!(c.keyframes.len(), 3);
        let k = c.keyframes[1];
        // The moved numbers are what was asked; the others stay on the curve they were on.
        assert_eq!((k.time, k.pos_x, k.pos_y, k.scale, k.opacity), (1.0, 0.3, 0.1, 1.5, 0.5));
        assert_eq!((c.transform.pos_x, c.transform.crop_top), (0.0, 0.2), "the crop is static");
        assert!(c.channels.is_empty());
        assert_eq!(c.transform_at(1.0).pos_x, 0.3);
    }

    #[test]
    fn posing_keys_the_numbers_with_tracks_and_sets_the_rest_static() {
        let mut c = clip();
        c.set_property_keys(
            Property::PosX,
            vec![key(0.0, 0.0, Easing::Linear), key(2.0, 0.4, Easing::Linear)],
        );
        c.pose_transform(1.0, &moved(-0.2, 0.25));
        assert!(c.keyframes.is_empty(), "no bundle is started");
        assert_eq!(c.property_keys(Property::PosX).len(), 3);
        assert_eq!(c.property_at(Property::PosX, 1.0), -0.2);
        assert!(!c.is_keyed(Property::PosY));
        assert_eq!(c.transform.pos_y, 0.25);
        assert_eq!(c.transform.pos_x, 0.0, "a keyed number's static value is not touched");
    }

    #[test]
    fn posing_beside_a_bundle_keeps_each_number_where_it_is_driven_from() {
        let mut c = clip();
        c.keyframes = vec![
            bundle_key(0.0, 1.0, 1.0, Easing::Linear),
            bundle_key(2.0, 2.0, 0.0, Easing::Linear),
        ];
        // Scale has keys of its own; opacity is held static against the bundle by an empty track.
        c.set_property_keys(
            Property::Scale,
            vec![key(0.0, 1.0, Easing::Linear), key(2.0, 1.0, Easing::Linear)],
        );
        c.set_property_keys(Property::Opacity, vec![]);
        c.pose_transform(
            1.0,
            &TransformPatch {
                scale: Some(3.0),
                opacity: Some(0.7),
                pos_x: Some(0.1),
                ..TransformPatch::default()
            },
        );
        assert_eq!(c.property_at(Property::Scale, 1.0), 3.0);
        assert_eq!(c.property_keys(Property::Scale).len(), 3);
        assert!(!c.is_keyed(Property::Opacity), "the held number stays static");
        assert_eq!(c.transform.opacity, 0.7);
        assert_eq!(c.keyframes.len(), 3, "position is keyed in the bundle");
        assert_eq!(c.transform_at(1.0).pos_x, 0.1);
    }

    #[test]
    fn the_stretch_is_two_numbers_of_their_own_never_in_the_bundle() {
        assert_eq!(Property::STRETCH.map(Property::as_str), ["scale_x", "scale_y"]);
        assert_eq!(Property::ScaleX.label(), "scale x");
        assert!(Property::ScaleX.is_stretch() && !Property::ScaleX.is_transform());
        assert_eq!(Property::ScaleY.neutral(), 1.0);
        // A key is a finite factor above 0, at most MAX_STRETCH.
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY, MAX_STRETCH + 0.5] {
            let err = Property::ScaleX.check(bad).unwrap_err().to_string();
            assert!(
                err.contains("scale_x keyframe values must be a finite value > 0 and <= 10"),
                "{bad}: {err}"
            );
        }
        assert!(Property::ScaleY.check(1e-6).is_ok() && Property::ScaleY.check(MAX_STRETCH).is_ok());
        // Read back held to that, a number that is not one being no stretch.
        assert_eq!(Property::ScaleX.clamp(f64::NAN), 1.0);
        assert_eq!(Property::ScaleX.clamp(-3.0), 1e-6);
        assert_eq!(Property::ScaleY.clamp(1e9), MAX_STRETCH);
        // A bundle animates the five numbers it has, never the stretch.
        let mut c = clip();
        c.transform.scale_x = 1.5;
        c.keyframes = vec![
            bundle_key(0.0, 1.0, 1.0, Easing::Linear),
            bundle_key(2.0, 2.0, 0.5, Easing::Linear),
        ];
        assert!(!c.is_keyed(Property::ScaleX) && c.property_keys(Property::ScaleX).is_empty());
        assert_eq!(c.property_at(Property::ScaleX, 1.0), 1.5);
        assert_eq!(c.static_value(Property::ScaleY), 1.0);
        assert!((c.transform_at(1.0).scale - 1.5).abs() < 1e-12 && c.transform_at(1.0).scale_x == 1.5);
    }

    #[test]
    fn a_transform_without_a_stretch_writes_none_and_one_saved_before_it_reads_none() {
        let json = serde_json::to_string(&Transform::default()).unwrap();
        assert!(!json.contains("scale_x") && !json.contains("scale_y"), "{json}");
        let old: Transform = serde_json::from_str(r#"{"scale":2.0,"pos_x":0.1}"#).unwrap();
        assert_eq!((old.scale_x, old.scale_y), (1.0, 1.0));
        assert!(!old.is_stretched());
        let stretched = Transform {
            scale_x: 1.25,
            ..Transform::default()
        };
        let json = serde_json::to_string(&stretched).unwrap();
        assert!(json.starts_with(r#"{"scale":1.0,"scale_x":1.25,"pos_x""#), "{json}");
        assert_eq!(serde_json::from_str::<Transform>(&json).unwrap(), stretched);
        // A hand-edited file is drawn held to the keys' range: nothing for a number that is not one.
        for (x, drawn) in [(f64::NAN, 1.0), (0.0, 1e-6), (-2.0, 1e-6), (1e300, MAX_STRETCH), (0.5, 0.5)] {
            let t = Transform {
                scale_x: x,
                ..Transform::default()
            };
            assert_eq!(t.stretch(), (drawn, 1.0), "{x}");
        }
    }

    #[test]
    fn a_stretch_holds_moves_or_draws_nothing_and_reaches_its_greatest_key() {
        let mut c = clip();
        assert!(!c.is_stretched() && !c.stretch_moves());
        assert_eq!(c.held_stretch(), Some((1.0, 1.0)));
        // Static.
        c.transform.scale_y = 0.6;
        assert_eq!(c.held_stretch(), Some((1.0, 0.6)));
        assert!(c.is_stretched() && !c.is_animated(), "a static stretch is no animation");
        assert_eq!(c.stretch_reach(), (1.0, 0.6));
        // Keyed and held: the keys' value, not the static one.
        c.set_property_keys(
            Property::ScaleY,
            vec![key(0.0, 1.3, Easing::Linear), key(2.0, 1.3, Easing::Hold)],
        );
        assert_eq!(c.held_stretch(), Some((1.0, 1.3)));
        assert!(c.is_animated() && !c.stretch_moves());
        // Keyed at 1 throughout: nothing to draw.
        c.transform.scale_y = 2.0;
        c.set_property_keys(
            Property::ScaleY,
            vec![key(0.0, 1.0, Easing::Linear), key(1.0, 1.0, Easing::Linear)],
        );
        assert!(!c.is_stretched());
        // Moving: no held value; its reach is its greatest key, whatever the easing between.
        c.set_property_keys(
            Property::ScaleX,
            vec![
                key(0.0, 0.5, Easing::EaseInOut),
                key(
                    1.0,
                    2.5,
                    Easing::Bezier {
                        x1: 0.2,
                        y1: 1.0,
                        x2: 0.3,
                        y2: 1.0,
                    },
                ),
                key(2.0, 1.5, Easing::Linear),
            ],
        );
        assert!(c.stretch_moves() && c.is_stretched() && c.held_stretch().is_none());
        assert_eq!(c.stretch_reach(), (2.5, 1.0));
        for i in 0..=200 {
            let at = f64::from(i) * 0.01;
            let x = c.transform_at(at).scale_x;
            assert!((0.5..=2.5).contains(&x), "{at}: {x}");
        }
        // Out of range on file, held on read (the edits refuse it).
        let track = c.channels.iter_mut().find(|t| t.prop == Property::ScaleY).unwrap();
        track.keys = vec![key(0.0, f64::NAN, Easing::Linear), key(1.0, 50.0, Easing::Linear)];
        assert_eq!(
            c.property_keys(Property::ScaleY).iter().map(|k| k.value).collect::<Vec<_>>(),
            [1.0, MAX_STRETCH]
        );
        assert_eq!(c.stretch_reach(), (2.5, MAX_STRETCH));
    }

    #[test]
    fn a_pose_keys_a_keyed_stretch_and_sets_a_static_one_and_clearing_takes_its_keys() {
        let mut c = clip();
        c.keyframes = vec![
            bundle_key(0.0, 1.0, 1.0, Easing::Linear),
            bundle_key(2.0, 2.0, 1.0, Easing::Linear),
        ];
        c.set_property_keys(
            Property::ScaleX,
            vec![key(0.0, 1.0, Easing::Linear), key(2.0, 2.0, Easing::Linear)],
        );
        c.pose_transform(
            1.0,
            &TransformPatch {
                scale_x: Some(0.5),
                scale_y: Some(1.5),
                ..TransformPatch::default()
            },
        );
        assert_eq!(c.property_keys(Property::ScaleX).len(), 3, "keyed: a key at the pose's time");
        assert_eq!(c.property_at(Property::ScaleX, 1.0), 0.5);
        assert_eq!(c.transform.scale_y, 1.5, "unkeyed: its static value, not a key in the bundle");
        assert!(c.keyframes.iter().all(|k| k.time != 1.0), "nothing went into the bundle");
        assert_eq!(c.base_transform_at(1.0).scale_x, 0.5);
        let mut patch = TransformPatch::default();
        patch.set(Property::ScaleY, 0.75);
        patch.set(Property::Volume, 3.0);
        assert_eq!((patch.scale_y, patch.scale, patch.opacity), (Some(0.75), None, None));
        c.clear_transform_animation();
        assert!(c.channels.is_empty() && c.keyframes.is_empty());
        assert_eq!(c.transform_at(1.0).scale_x, 1.0, "back to the static value");
    }
}
