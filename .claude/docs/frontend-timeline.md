# Frontend: the timeline

`Timeline.svelte` keeps the state and every handler; what it only declares or only draws
lives in `components/editor/timeline/`. `gesture.ts` has the types of the state each
gesture holds (`Drag`, `Nudge`, `TrimDrag`, `TrimGesture`, `Marquee`, `TitleDrag`,
`PointerLike`) and `DRAG_SLOP`; `ghosts.ts` `byTrack` (ghosts by lane); `flags.ts`
`flagBtn` (the S / L flag style). The children take the parent's values as props and own
no gesture, pointer capture or `bind:this`: `ProposalStrip` (the strip over the toolbar),
`OverviewStrip` (the minimap strip and its label), `LaneBackdrop` (under a lane's clips:
the empty-cut hint, the drag tint, what a proposal removes, the locked badge),
`LaneGhosts` (over them while a gesture is held: move, trim and roll / slip / slide
ghosts, razor and roll marks, the drop ghost) and `SnapLines`. Gesture handlers, anything
that writes an edit, the keyed clip buttons and the elements the script binds stay in
`Timeline.svelte`; several wiring tests read its source.

The **timeline is a bespoke NLE timeline** that renders **real `editor.timeline`
state** (ruler + tracks + clips positioned by `timeline_start`/duration at `ui.zoom`
px/sec + playhead), with scene markers / silence regions / **beat ticks** (the tempo grid
of audio-track clips, confidence-gated, hidden when beats land closer than 4px — from
`src/lib/beats.ts`, the TS mirror of the Rust beat math that the ruler, the drag
snapping and the browser harness's alignment all share, unit-tested with `bun test`)
and **bar ticks** (`barGrid`, the mirror of `Timeline::bar_grid`: the same grid over the
tempos' `downbeats`, which music with a fitted bar grid carries and speech does not; drawn
taller and heavier than a beat, in the same `--beat-marker` token, and kept when the beats
have folded away on zoom-out — a bar is ~4× sparser) mapped from `AssetAnalysis` and
real audio waveforms (below); the razor tool splits, Delete removes, Shift+Delete
ripple-deletes, clicks select (a click on a clip, a title or empty lane space leaves the playhead alone — see
*Gestures* below; the ruler seeks), and (pointer tool) **clips drag to reposition** — free
positioning with gaps, snapping to clip edges / playhead / 0 / beats, and **dropping onto another
same-kind track** (`move_clip`, via pointer events + `data-lane` hit-testing) — and
**edge-drag to trim** (6px `ew-resize` handles; clamped to source handles, neighbors and
a 0.05s minimum; left edges commit `trim_clip` with `timeline_start` so the right edge
stays put; stills extend freely since they loop).
**Gestures are frame-quantized** (`src/lib/frames.ts`, bun-tested; keyframes stay in
seconds): a trim, move, drop, razor cut and fade length land on a frame of the cut's
rate — `editor.fps`, i.e. `timelineFps`: the delivery frame's rate when the project states one (`Delivery.fps`), else the
first video clip's, else 30, which is `export_format`'s rule. Each rounds **once, from the raw pointer position** (a frame is
`k / fps` from an integer `k`, so equal frames are equal doubles and nothing drifts over
a long run of edits), the ghost and the commit use that one value, and a trim derives
every field from it (`trimEdit`). A magnet within reach (`ui.snap`: 0 / playhead / bars and beats
/ clip edges) still wins, unrounded — and of the grid's marks a **bar wins over a nearer beat**
(`beats.ts` `gridMagnets`: for each edge of the gesture, the bars in reach, else the beats; a
span puts either end on it; nearest of the result and the other magnets then wins, so a
nearer clip edge still beats a bar); frames are *not* a magnet and apply with snapping
off too. A landing within 1 µs of a neighbour's edge *is* that edge (`welds`):
`move_clip`'s overlap test is a strict float compare, and an edge computed as
`start + length / speed` can sit an ULP past its frame — so a tail butted against a
neighbour is placed by `startBefore` (the latest start whose `start + duration` does not
pass it, in the backend's own arithmetic; `tail - dur` is an ULP too high about as often
as not). Whether a press became a drag is judged on pointer travel (3 px), never on the
quantized position (one pixel is under a frame at high zoom), and an edge keeps the
offset it was grabbed at. A razor cut keeps half a frame
either side (`splitPoint`; a clip with no interior frame says so), the context menu's
split quantizes the playhead (and shows `edit.split`'s key, ⌘K; `C` is the Razor *tool*), and Escape / pointercancel / blur abandon a clip, edge or
title drag. The click that still follows an abandoned press when the button comes up lands on the lane
once the pointer has left the clip, so it is swallowed as a marquee's is (`resetDragState`, and the
roll / slip / slide tools' abandon): it would otherwise seek or clear the selection.
**Ripple, the selection set, group moves and zoom** are the timeline's editing layer, each
a pure bun-tested module under the component. *Ripple*: `editor.rippleMode` mirrors the
project flag — read in `load()` (so launch, New and Open) and again on the
`ripple-mode-changed` event an agent's `set_ripple_mode` emits (with a toast, since it is
the user's own toolbar setting that moved); the timeline toolbar's **Ripple** toggle (`R`,
`aria-pressed`) is lit while on, with a second cue in the ruler corner and an accented
ruler underline, and its tooltip says each track ripples on its own but a moved clip takes its linked partners along.
All the rippling is the backend's, but the GUI shows it: with ripple on, an edge drag is
no longer stopped by its neighbours (it pushes them — only the source's footage, the
0.05 s minimum and 0 stop it; `ripple-trim.ts`'s `trimBounds`), and its ghost is the
*outcome* (`linked-trim.ts`'s `linkedTrimPreview`, the generalisation of
`ripple-trim.ts`'s single-lane `rippleTrimPreview` — a bun test holds the two equal with
links off: the trim applied to a scratch copy of the lanes, then `ripple.ts`'s `rippleFrom`,
sync lock included — see Linked A/V below), because a left-edge trim keeps the clip's start
rather than holding the right edge — one ghost per clip it moves, on whichever track, the
moved clips dimmed, red and inert if the backend would decline the ripple. **A trim may not leave the trimmed clip on another clip of its lane** (judged after the ripple, which may make the room: `ripple.ts`'s `checkOwnLanes`, `Timeline::check_own_lanes`), nor ask for footage past the asset's end or before 0 — the same rule refuses an added clip, and `set_speed` is held to `MIN_SPEED..MAX_SPEED` (`link-ops.ts`, `clip-limits.test.ts`). The bounds are asked again at every move
and at the release, since the mode can flip mid-drag. `load()` reads the flag on every
load (so Open and New refresh it; `state-ripple.test.ts` pins that). *Selection* is a set: `selection.ts` holds every way of
changing `selectedClipIds` + the primary (`selectedClipId`, the clip the Inspector edits —
with several selected it shows an "N clips selected" note, since its sections act on that
one): a click replaces, Ctrl/Cmd toggles, Shift extends along the primary's track (adds
the clip when the primary is elsewhere), and a **marquee** (pointer tool; a drag from empty
lane, the titles lane or the space under the tracks) selects every clip its rectangle
touches — Shift adds, Ctrl/Cmd toggles — recomputed from the selection as the press found
it so the rectangle can shrink (`marqueeSelect`; `marquee.ts` tests the rectangle, in lane
space, against lane boxes measured from the DOM since the heights are CSS). Clips on a
locked track are not swept up (locking guards edits, and the selection is what every edit
acts on) but stay clickable. Escape mid-drag restores the selection; the click that ends (or follows an abandoned)
marquee is swallowed — held until it arrives or the next press, not on a timer — so it
does not seek and deselect; Escape otherwise clears (the page's
handler — the timeline's and the preview's abandon-a-gesture handlers run in the capture
phase and stop the event, so abandoning a drag never also clears). `#setTimeline` prunes
ids another edit removed. *Group move*: pressing a selected clip of several keeps them
(a click that never drags narrows to it), and dragging moves them all by the grabbed
clip's Δt — its start is the one snapped and frame-quantized, its group's own edges being
no magnet — plus one **lane offset applied within each kind's lanes** (`multi-move.ts`,
`planMove`). Its checks are `Timeline::move_clips`' (group as a group, before 0 refused not
clamped, locked or missing lane refused) and a property test replays random drags against
`multi-edit.ts`'s mirror, so the verdict drawn while dragging is the backend's: one ghost
per clip, red with the reason beside the pointer when refused (letting go then does
nothing), and a valid drop is ONE `editor.moveClips` — one revision, one undo. Delete is
`removeClips(ids)` (one revision; ripple follows the project's mode) and Shift+Delete
forces ripple; a clip on a locked track is left alone and stays selected, and Cut
(⌘/Ctrl+X) copies only what it can remove and says so when that is nothing (`ops.ts`
`deleteSelection` / `cutSelection`). Paste puts each clip back on the track it came from unless that track is
locked, then on the first unlocked one of its kind, or gone, then on one of the clip's own kind (`clipKind`: a
title or a picture alone is video, sound alone audio; footage with both, or not in the bin, refuses rather than
guesses), and says why when it cannot; Duplicate (which stays on
each clip's own track) is off with the lock named; the Inspector's Rate, Reverse, Remove and Ripple delete are off
on a locked track's clip (`track-locks.ts`; the core refuses all of them). *Zoom*
(`zoom.ts`): 0.05–2000 px/s, `ui.zoom` still px/s but stepped by ratio (+/-, buttons ×1.25)
and a logarithmic slider; ⌘/Ctrl + wheel is exponential in the delta (a pinch is smooth) and
holds the time under the pointer (`zoomAround`; the scroll is applied after the lane has
been rewidened); **⇧Z / the fit button** fits the cut (`ui.zoomToFit()` bumps `fitEpoch`,
since only the timeline knows its width). **Until anyone sets the zoom it follows the cut**
(`ui.zoomFollowsCut`, true again for each project; `ui.zoom` is an accessor whose setter is "a
person took it"; only `followZoom`'s own fit goes through `ui.fitZoomTo`, and an **explicit Fit is a person's
action too** — ⇧Z or the button ends the following, so a later resize does not swap the uncapped fit
for the 100 px/s-capped one): `followZoom` fits when a
project opens (`editor.loadEpoch`), when the first clip lands, when the window changes width (settled
150 ms, so a panel sash does not rescale the lane per frame) and when the cut outgrows the window —
but never past `AUTO_FIT_MAX` (100 px/s, so a 3 s cut is not blown up to the window) and not when
the cut shrinks or a clip is trimmed, which would rescale the lane under every edit. The follow fits **a tenth of room past the
cut** (`FOLLOW_HEADROOM`, 1.1: the cut is fitted as if it were 10 % longer), because an exact fit meant the first edit that
lengthened the cut by a frame (moving B-roll 150 px right shrank clip 1 from 999 to 925 px) rescaled every clip under the pointer;
it refits, again with the room, only once the cut outgrows the window; an explicit Fit stays exact; a window
under 160 px (a hidden dock tab) is nothing to fit to. **The lane box is at least the window wide**
(`min-width: calc(100% - var(--track-header-w))`, `laneW`): the ruler, the row borders and the grid
run to the edge, and what lies past the end of the cut (`cutEndX`) is dimmed behind a line, so a
short cut is not taken for a short timeline. Because the lane is sized from the scroller's width, **no
scrollbar may change that width**: the scroller keeps its vertical gutter (`scrollbar-gutter: stable`),
the lane clips what is drawn past its end (`overflow-x: clip`; a gesture or a library drop ghost widens
the lane instead, `gestureEnd`), and `laneWidth` does not round float dust up (a 30 s cut fitted to
1010 px has 962 px of room, `962 / 30 * 30` is `962.0000000000001`: a 1011 px lane). Without them,
with classic scrollbars (Windows) and tracks within a scrollbar of the panel's height, a 1 px overflow
brought the horizontal bar, that pushed the tracks past the fold, the vertical bar narrowed the view,
and the narrower view (ticks culled at the old edge, or the follow's refit) removed the overflow: the
bars came and went forever. The ceiling comes down for a very long cut so the lane stays under 8 M px
— the one thing a browser cannot lay out. Nothing else assumed a range: the waveform rung choice
scales to any px/s (bottoming out at the engine's 2 ms
bucket, 4 px at the ceiling) and frame snapping works in seconds. `ruler.ts` makes the
label step follow the zoom and renders only the ticks in the visible window (hundreds,
not an hour's worth).

**Long lanes are virtualised** (`timeline-cull.ts`, bun-tested; `LaneBlocks.svelte`). A lane of 48 clips or
more draws only the clips whose box (at least 6 px) meets the quantized, overscanned window the waveforms
already draw from (`visibleLaneRange`, so a scroll tick inside a quantum changes nothing). **Whether a clip is
a block is its width**: one narrower than 12 px of footage (nothing to read on it) is a block on **one canvas
per lane**, the visible window wide (clamped to the lane, so it never adds scroll range); a wider one is a
button however many are in view, so a readable clip is never flattened by its neighbours. The canvas draws
what the button would show (`blockMark`): the track's colours resolved from the theme, the selection ring
(`--kerf-400`), a staged proposal's add / shift (`--diff-add` / `--diff-shift`), what it touches
(`--agent-400`), a hovered clip's partners (`--kerf-300`) as the block's edge, faded while disabled or moved by
a gesture, grey when off, and the lane's own filter (a locked lane's desaturation, a silent track's grey).
**Only what the pointer or the keyboard holds is a button wherever it is** (`pinnedClips`): the pressed clip
(a drag's or a trim's, both sides of a rolled cut), the focused and the nudged one. What a
gesture only moves — a dragged selection, the clips a ripple trim shifts — is drawn from the model (the
ghosts, and of those only the ones in view: `ghostsInView`), so a select-all or a ripple trim over a long cut
mounts nothing more (`?long=1000`: Ctrl+A 9.7 s → 0.26 s, with `selectionUnits` made one pass — it was O(n²)
in the Inspector; a 20-step ripple trim 3.8 s → 2.1–2.5 s, 59 ghosts drawn instead of 1000). The canvas
promotes the block under the pointer to a button on pointer move (not while a button is down or a gesture
runs: `mayPromote`). **Hover is not an input of the drawing**: the promoted button is inserted beside it,
at its place in lane order (`laneButtons`) — where the drawing puts it once a press pins it, because a
keyed `{#each}` that moves a node (`.before()`) drops the pointer capture the press just took, and a
roll or slide on a promoted block then never got a move — so a hover change leaves every lane's `blocks` array, and its canvas, as it was; and
`hoverPartners` is one shared empty set for every clip without partners, so the draw effect, which reads
it for the `lit` mark, runs again only when partners light (`?long=3000` at fit: 121 → 17 ms a hover change),
and the promoted clip clears the hover when the pointer leaves it — the canvas does only when the pointer
leaves for something that is not a clip, or the two would swap for ever; a narrow clip's button has no
padding (`clipPadding`), so it is the block's 6 px and not 16. A press or right-click on a block without a
hover first (a pen, a touch) goes to the lane's own clip handlers with the block's clip; a press where no
block is (a gap, past the end of the cut) is the lane's (`pressOnEmpty`): a marquee or a seek. A shorter lane
is drawn whole, as before. The browser harness seeds a long cut with `?long=N` (N one-second pieces on V1 and
A1). Measured there (headless Chromium, 1600x1000): 3000 clips a lane went from 104 s to the first frame to
6 s, and a zoom step from 3 s to 0.6 s; 400 from 10 s to 4–7 s. **Caveats**: blocks are not in the tab order
(a clip reached by keyboard has to be in view first — the select keys pin the clip they land on while the focus is in the
lanes — and focus moving to a clip outside the window finds no button); the hover outline, focus ring and tooltip of a block appear only once it is promoted; a block's
proposal mark is its edge colour, not the dashed or dotted frame.

**The ruler is timecode.** Its steps are timecode steps (`rulerGrid(px/s, fps)`:
a second is `nominal` frames, 30 at 29.97, and a step under a second is 1 / 2 / 5 / 10 / half-second
frames), so a label is the project's `HH:MM:SS` (a whole-second step) or `HH:MM:SS:FF` (below it) of
a tick that stands on that frame, at any rate. Ruler rows: what the analysis found hangs from the
**top** edge (scene cuts, beats 3 px, bars 5 px), the label sits under it **beside its own major
tick**, and the ticks stand on the bottom edge — a 12 px major at every label, 4 px minors between
(ten, five, six… per step from a table of round divisions, never closer than 6 px) with a 7 px one
halfway when the division is even, and once a frame is 8 px wide the frame ticks (6 px) *are* the
minors. Beats and bars can no longer land on a label, which a bar tick used to.
**Roll, slip and slide** are three more tools beside Select and Razor (timeline toolbar buttons, and Edit › Tool;
`N` / `Y` / `U`; `Tool` is `'pointer' | 'razor' | TrimTool`) over `edit-modes.ts`.
`src/lib/trim-tools.ts` is everything a drag needs of them, pure and bun-tested;
`Timeline.svelte` is only pointer plumbing (`beginTrimTool` → `beginDrag`: capture,
Escape / cancel / blur abandon, **one** `editor.roll` / `slip` / `slide` on release).
*Roll* grabs the nearest cut within 8 px (`cutsOf` / `nearestCut` — two touching clips;
a press away from any cut is a click), lit on hover; the cut follows the pointer by the
offset it was grabbed at, snapped (playhead / beats / edges other than the pair's own) and
frame-rounded once. *Slip* is `slipDelta`: the content follows the pointer (drag right =
earlier footage = a negative backend `delta`, reversed clips included), rounded in
timeline frames then × speed (a ramped clip's *mean* speed: its footage moves by source
seconds and its keys are untouched, so the length stays), and the clip's filmstrip / waveform redraw from the slipped
window as you drag. *Slide* snaps the clip's start as a move does, minus the clips that
travel with it (`slideMembers`). The pointer is **held to the range** (`holdToRange` over
`rollRange` / `slipRange` / `slideRange`), not refused, and the ghost is the **outcome**:
`previewEdit` runs the mirror on a plain copy of the lane (`structuredClone` throws on
the editor's `$state` proxies) and returns the clips as they would stand. Ghost and
readout go amber when held at a limit (the reason beside the pointer) and red when the
backend would refuse (locked track, no longer a cut); release re-previews — the project
can move mid-drag — and toasts "Roll stopped at … — the incoming clip has no footage
left". `clamped` is judged client-side from that range, since the Tauri commands answer
with the timeline, not the `EditOutcome`. Meanwhile the Preview shows the **trim monitor**
(`ui.trimMonitor`, `TrimMonitor` / `TrimFrame`): `monitorFor` picks the frames either side
(a roll's outgoing last + incoming first, a slip's new in + out, a slide's two changed
neighbour edges; none on an audio track) and `getFrame` decodes them from the *source*,
single-flight, newest wins, and a request for the `{assetId, time}` already asked for is
skipped (a drag re-derives the cell on every pointer move; within one frame it is the same
picture) — the harness draws its stamped stand-in frames. A clip removed under a live
gesture (an agent's edit, an undo, Delete) abandons it (`subjectsPresent`, an effect in
`Timeline.svelte`): nothing is written and the ghost goes.
`ClipOverlays`' hit areas (`tooled`) are inert under any tool but Select; none of the
three ripples. **Trim start / end to playhead** (`Q` / `W`, the clip menu; `ops.ts` `trimSelection`) is `split_remove` on
every *selected* clip the playhead is inside (`planPlayheadTrim`: the razor's frame rule,
the 0.05 s floor as a sentence, locked tracks reported, one clip per track) as ONE
`split_remove_clips` — one revision, so a V1 clip and its A1 partner undo together —
following ripple mode (each track on its own), with a toast saying why when there is
nothing to cut; the clip menu's labels go plural (`Trim starts to playhead`) when several
clips are selected. The TS mirrors print numbers as the backend does: `format-fixed.ts`'s
`toFixedEven` rounds an exact binary tie to the even digit like Rust's `{:.N}` (JS's
`toFixed` takes the larger: 4.25 → `4.3` vs `4.2`), used by `formatTime` and the
refusals' `0.12s`.
**Linked A/V in the timeline** (`link-ui.ts`, `linked-trim.ts`, `multi-move.ts`, bun-tested; the chrome
is `Timeline.svelte`): a linked clip wears a **badge** — a chain, plus a muted speaker on a picture whose
sound was detached (`linkBadges`; the tooltip names the partners and says what Alt does) — and hovering
a clip outlines its partners. A **click selects the clip and its partners** (`clickSelectLinked`; Ctrl
toggles the pair, Shift brings in partners, a marquee sweeps them with the primary staying a clip it
touched); **Alt-click selects just the one**. **Alt is the escape hatch from links**, read live from the
pointer and the key (a "links off" chip lights in the toolbar): `link: false` on a drag, an edge trim, the
razor, roll / slip / slide, and the menu's *Remove only this clip*. The context menus are lists built by
hand on each right-click, so `menu-items.ts` (pure) keeps them honest: `tidyMenu` (run by `contextMenu.show`)
collapses doubled and edge separators when an optional group is missing, `muteItem` is the track menu's
eye-or-speaker row by track kind, `removeRows` the clip menu's delete rows (an icon each; the
*only this clip* pair has none, and no rule of its own: the menu is no taller for them). A drag's plan is a `$derived` of the
pointer, the cut and Alt (`planMove` with `{links}`): dragged clips take the lane offset, their partners
are **carried by the same Δt on their own track** (`withLinkedMoves`' rule; the grabbed clip's own
partners are never lane-shifted even when selected) and checked with the group — a locked partner or
one that would land on a clip / before 0 turns the drop red with that said — and drawn as `carried`
ghosts; `moves` names only the clips dragged (the backend adds the rest; a property test replays random
linked drags against the mirror). An edge trim's bounds are the clip's narrowed by each sharing partner's
neighbours (`linkedTrimBounds`; a partner's footage is no limit — it is trimmed less); its ghost
(`linkedTrimPreview`) is `trim_clip` + `carry_extent_edit` + the per-lane ripple + `conformLinks` (the trimmed
clip its anchor, the trim itself the timeline "moved apart" is judged on) + the carried-lane check + the sync guard on a scratch copy, so a
clip ripple pushes shows the partner it drags along on its own lane (a J/L-cut offset kept), and a refusal — a
locked partner, a clip outside its group or a picture in the way, a linked clip it would cover, a clip left under 0.05 s —
is red with its reason; a sound it cuts back to make room is drawn too and named (`trimmed`, an amber hint — the
revision's label says it afterwards) (`api-links.test.ts` holds it equal to the harness commit).
Roll / slip / slide run `previewEdit(…, links)` over the `*Linked` edits and `*RangeLinked` clamps:
partners are `partner`-role ghosts with a `trackId`, the readout says `· with A1`. `gestureReason` adds
"or hold Alt to edit this clip on its own" to a refusal about linked clips. The clip menu and keymap share
`linkPlans` (`ops.ts`): **Detach audio** (⇧D; **one revision for the whole selection** via `detach_audio_clips`,
the toast's Undo takes it back and names a skipped clip), **Reattach audio** (⇧⌘D; shown only where something is
detached, greyed with the reason when unmuting would double the sound; **one revision for the whole
selection** via `reattach_audio_clips`, so one Undo), **Link** (⌘L) / **Unlink** (⇧⌘L), each
disabled with the backend's reason under its label (`MenuItem.reason`; `planLink` / `planUnlink` are the
validation halves of `linkClips` / `unlinkClips`). A detached picture plays none of its sound: no volume
line, no mixer strip when a video track's clips are all detached, and the Inspector's Volume / Audio
effects give way to a note saying where it plays (its fades stay — they are the picture's). Picture clips
never drew a waveform, so there is none to hide.
**Locked tracks, clip names, the clock.** A **locked track looks locked**: its lane is hatched
(`[data-lane][data-locked]`, the muted text colour at 22 % so every theme draws it), its clips are desaturated
(`saturate(.45)`, not dimmed, which would drop the label's contrast) and a padlock chip stays at the left edge
of the window as the lane scrolls; the header's lock is a padlock glyph (open / closed, a neutral fill when on —
amber belongs to selection and solo), not the letter L. **A clip's name** (`.kname`, `clip-label.ts`) is
`position: sticky` at the window's left edge, so a clip that starts off-screen keeps its name for as long as any of it
is in view and never leaves the clip (the clip is `overflow: clip`, not `hidden`, because a hidden one is a scroll
container and the label would stick to the clip instead of the window); a clip under 40 px shows none and says it in
a tooltip; an audio clip's name (and a video clip's once it has thumbnails) sits at the foot on a 55 % scrim chip
(`NAME_CHIP_PCT`, held to 4.5:1 over the brightest waveform in every preset). A clip has a **keyboard focus ring**: two tones *outside* the
clip — the light `--clip-accent` hugging it (an `!important` box-shadow, since the selected clip's inline shadow would hide it) and the
app's `--focus-outline` beyond it, offset by its own width — so it reads on the lane, on a butted neighbour and on every clip body, and
is never mistaken for the selection, which is an amber border on the clip's own edge (`theme-guard.test.ts` holds both rings at 3:1 in
every preset). Enter / Space on a focused clip selects it.
**Gestures give feedback** (all of it pure and bun-tested; `Timeline.svelte` draws it). *Snap lines* (`snap.ts`):
a gesture that finishes an edge exactly on a magnet draws a full-height line at it with the magnet's name (`Playhead`,
`Start`, `Bar 12`, `Beat`, `Edge V1`, `Title edge`) — read off the *result* (`markAt` / `snapLines`: which of the marks in play the
edge sits on), not from a second snap, so it cannot disagree with where the clip went; a frame the edge merely rounded to is
on nothing, and nothing shows with snapping off. Clip moves, edge trims, roll, slide, titles and a bin drop have it. *Readouts*
(`gesture-readout.ts`, one `readoutChip` snippet, the roll / slip / slide chip's look; their times read in the interface's time mode — an optional `mode`, `time-format.ts`): an **edge trim** says
`Trim out −12 f · −0.40 s · length 00:00:09:18` beside the pointer, amber when the pointer asked for more than the clip may
have (`trimLimitWhy`: neighbour / footage / the 0.05 s floor / the cut's start), red with the engine's reason when a linked or
rippling trim would be refused; the part the trim takes away is hatched; and `ui.trimMonitor` gets a one-cell monitor of the
edge frame (`trimEdgeMonitor`, the source frame the edge would show). A **clip move** says
`Move +75 f · +2.50 s · 00:00:15:00 · V1` (the drop's refusal as its second line), the lane under the pointer takes a
`--selection-fill` tint and the lanes of the wrong kind are stood back. The **razor** draws the cut it would make before it is
pressed — a line through the clip under the pointer and through each linked partner it would take with it (none with Alt) at
`splitPoint(snapPoint(…))`, with `Cut 00:00:05:12 · with A1` (+ the magnet it is on). **Shift on the razor cuts every track**
(`split_all_tracks`, ONE revision, `ops.ts` `cutAllTracks`): Shift is read live like Alt (pointer and key, so pressing it with
the razor parked redraws the line), no clip has to be under the pointer, and the time snaps against every lane's edges
(`cutEveryPoint`). The preview is one dashed line down the whole lane stack (`data-razor-all`) with the bright cut-line in each
lane it would really go through (`cutAllLanes`, the engine's rule: `at` inside a clip by more than a frame's sliver each side,
linked partners taken along unless Alt, locked tracks named and left; **a locked track that holds a linked partner of what would
be cut refuses the whole cut**, as the engine does — no lane is lit, the readout is red, `unlock A1 first` from the key and the menus, with
`or hold Alt to cut the other clips on their own` only on the razor click, which has Alt: `cutAllLanes.blocked`, held equal to the port by a test), and the readout says `Cut every track · 00:00:06:08 ·
2 tracks` — amber when a locked track stays or nothing is there (`cutAllReadout`). It also works over a locked lane. A Shift-razor click on empty lane space that has nothing under it says `No clip is under that point
on an unlocked track`, not "move the playhead" (`cutAllWhy(lanes, 'pointer')`).
**Autoscroll** (`autoscroll.ts`): while a clip drag, edge trim, marquee, roll / slip / slide, title drag, ruler scrub or in / out /
marker drag is held, the pointer in the 48 px band along the lanes' edge (or beyond it) scrolls the view at a speed
proportional to its depth — a rate in px/s over real frame time with the sub-pixel remainder carried, 1400 px/s sideways at most,
700 vertically for the two gestures that go between tracks — and then the gesture reads the pointer again
(`rereadPointer`: the handlers take a `PointerLike`, so they do not need an event). A press that began inside the band waits
until the pointer has been in the interior or moved 16 px toward the edge, so a clip grabbed near the window's edge does not
run away on its first pixel. A slip counts the scroll as travel. The lane box **widens with the gesture** (`liveEnd`), so
there is room to scroll into past the end of the cut. Escape / pointercancel / blur / a lost pointer capture stop it with the gesture — a ruler scrub puts the
playhead back exactly where it was (`ui.restoreTime`, not re-rounded to a frame) and an in / out mark drag puts the marks back
(`scrubFrom` / `markFrom`), a marker drag writes nothing. The playhead's
*follow* is the same module (`followScroll`): while playing the view moves with it, pinned inside the edge it runs toward
(no 75 % page flip); a jump off screen scrolls there smoothly (instantly under `prefers-reduced-motion`); never while a gesture
is held.
**A click selects and nothing more**: a plain click on a clip (a locked one too), a title, or a roll / slip / slide press that
never drags leaves the playhead where it was parked, so a clip can be picked and then trimmed or cut at the playhead — **except in
the Color and Motion workspaces**, where the Preview and the scopes are what a look or a move is judged by and both show the frame
under the playhead (a look put on another clip than the one under it showed nothing and read as broken, J-H2): there a plain
selection of a clip the playhead is not on — a click that never became a drag, a right-click that selects it, Enter / Space on a
focused clip, the select keys (`selectTo`) — **parks the playhead on the clip's first frame** (`parkPlayheadOn` in `ops.ts` over the
pure `playhead-park.ts`: `parkTime`, `playheadInside` from the first frame up to, not including, the end; `ui.goToClip` seeks
`{ snap: 'up' }`), and so does entering Color or Motion with a clip selected (an effect on `workspace.shown` in `+page.svelte`). An
Alt-click parks: it is a plain selection of the clip without its linked partners, not a selection gesture. A playhead already on the
clip stays; **never while playing** (a selection must not jump the play); a Ctrl / Cmd or Shift click (which toggles or extends the
selection), a marquee and the press that starts a drag never park; a saved workspace reads as Edit and does not; Settings ›
Editing's *Move the playhead to the clip you select in Color and Motion* (`Settings.editing.park_playhead`, on by default) turns it
off. The ruler
(and the scrub bar, the minimap) seek. A click on empty lane space that has a selection to clear clears it and does not seek;
with nothing selected it seeks. **The playhead is on a frame**: `ui.seek` rounds to the *nearest* frame of the cut (`frames.ts`
`seekTime`; the end of the cut stays exactly the end), so a scrub or a click lands on `k / fps`, and
the timecode, the picture and the playhead agree. A programmatic "go to the *start* of X" — a title picked or its menu's Go to
start, a changed clip in the review card, a transcript line, `[` / `]` / Page Up / Page Down through a proposal — passes `{ snap: 'up' }` (the first
frame at or after it, capped at the span's end for one shorter than a frame): rounding to nearest could stand up to half a
frame *before* a title, where it is not yet on screen to select or drag. A **step** (← →, ⇧ a second, the scrub bar's keys) is
`stepFrames`, measured from the frame being *shown* (`shownFrame`, the timecode's floor): a playhead left mid-frame by playback
would otherwise round back onto the frame it shows, or skip one. A keyframe diamond seeks to the key exactly (`{ snap: 'exact' }`: keyframes are in seconds, and the Inspector's
keyframe-at-playhead check has a tolerance that assumes the playhead is *at* the key). A scrub bar's hover chip says the frame a
click would land on. It also **cannot stand past the end of the cut**: an effect in
`+page.svelte` takes it back to the new end when an edit shortens the cut (an empty cut reads `00:00:00:00 / 00:00:00:00`). With nothing on the timeline the lane says *Drop media here to start cutting.* **in the first lane** (sticky, left of the clip's landing place) — it was centred over the whole stack and sat on the line between V1 and A1.

**A library drop is a pointer drag**, not HTML5 drag-and-drop, which never reaches the page on Windows (`app.md`).
`MediaBin` starts it past a 4 px slop and writes `ui.dndAsset` / `ui.dndPoint`; the timeline hit-tests the lane under
the point (`laneAt`, `[data-lane]`) for the ghost, and the release calls `ui.assetDropTarget` (`onLaneDrop`, one
`editor.add`). Escape, pointercancel and blur abandon it. It works within one window: a bin in a popout does not drop
onto the main window's lanes.
A **sound effect** from the Sound FX panel drops the same way (`ui.dndSfx`, `ui.sfxDropTarget`, `onSfxDrop`) but only on an audio lane, and what lands
is its *hit*: the pointer's time snapped to the playhead, a cut between pictures, a beat or bar or a clip edge of the lane, the clip starting
earlier by how far in its hit is (`dropGhostFor`; the ghost is red where it cannot land or would overlap — with ripple on, running into the
front of a clip is a drop that pushes it, and only starting inside one is red — and a red one is refused on release, in words) — one
`addSoundEffects` with the lane's `track_id`. A panel popped out into a window does not drag.
The playhead's *head* lives in the sticky ruler, so it stays when the tracks scroll vertically.
**The render bar** (`RenderBar.svelte`, `render-bar.ts`) is a 3 px strip along the ruler's top edge saying how the
Preview will play each span, from `get_render_bar` (`kerf_core::render_bar`: the cut planned as a play session from
its start, `PlayCut`, every grid frame judged at the Preview's width (`ui.previewWidth`); asked again 400 ms after the
cut, the media, the GPU setting or that width changes, one request in flight and one more after it):
**red** (`stall`) where playback stalls whoever plays it — a reversed clip (the stream's `reverse` and the GPU cursor
both read the whole window first), a clip waiting for its proxy under Proxy only, a frame with no plan; with the GPU
preview **on**, **green** (`gpu`) where the compositor draws the frame exactly and in time at the Preview's size and
**yellow** (`stream`) where it hands over to the FFmpeg stream (a plan refusal by `Compositor::CAPS`, a moving title, a
cut whose rate the playing preview does not draw); where nothing is drawn (an audio-only cut, muted video, a gap) there
is no span;
with it **off** (the default) the stream plays everything else and the bar shows only the red. The tooltip names the
state, the span and the first frame's reason. What only a running session knows (self-test, untrusted seeks, a
backend that is down) is not in it; a cut over 25 000 frames (about a pixel each) is judged every n-th frame. A proxy
wait names the clip, not the build's progress, which the bar is not asked again for.
**A clip with the keyboard focus nudges**: ← / → move it (and the selection it is part of) a frame, ⇧ a second, Alt leaves its
linked partners (`nudge.ts`). A run of presses is one edit, written once the keys go quiet (450 ms), on Enter or when focus
leaves; until then the clip is drawn where it will land as a drag is (the plan is `planMove`'s, so overlaps, locks and links
are the drag's), Escape abandons it, and the undo key (`settings.actionFor(e) === 'edit.undo'`) during an unwritten run takes the
run back, not the edit before it (redo drops the run and goes on). A move the backend would refuse is said in a toast.
**Editing at the speed of a keyboard** (`edit-points.ts`, `gaps.ts`, `range-edit-ui.ts`, `undo-feedback.ts`, `ops.ts`; the
actions are in `frontend.md`'s keyboard registry). *Edit points*: ↑ / ↓ go to the cut before / after the playhead
(`stepEdit` = `stepPoint` rounding up, so a cut between frames is never still ahead of a playhead that just went to it), over the
tracks that hold the selection or every track with none (`targetedTracks`: there is no track-targeting switch, the selection is
how a person names the lanes); the end of the line is a quiet toast under one id, not one per press. *Selecting*: `D` picks the
topmost clip under the playhead not yet selected (so presses walk V2, V1, A1; a linked pair is one stop); ⌘← / ⌘→ move the
primary along its track and ⌘↑ / ⌘↓ to the nearest clip on the next lane that has one in drawn order; ⌘⇧ + arrow adds
(`stepSelection`; along a track it is Shift-click's range, across lanes the clip and its partners are added); with nothing selected
the clip at the playhead. Selecting goes through `editor.selectClip` (a click's linked rules), then `ui.revealClip`: the timeline
scrolls the clip into view and — only when the keyboard focus is already on a clip button — takes the focus along, so Space still
plays after a selection made from the page. The reveal is **one shot** (`ui.reveal`: the timeline that handles it clears it, one nobody
took lapses after 300 ms), or every timeline that mounted later — a workspace switch — would replay it. *The lanes are one tab stop*: every `.kclip` has `tabindex=-1` bar `rovingId` (the
focused clip, else the selected one, else the one under the playhead, else the first button), so Tab enters the lanes once and
leaves them once; the page never hears ↑ ↓ or ⌘ + arrow from a focused button (`operates`), so `onClipKey` hands the navigation
actions to `ops.ts` `runNav(action, clipId)` before the nudge — and a step starts at **the focused clip**, not at wherever the selection's
primary is — and the page's `needsEditorSurface` (`focus-area.ts`) keeps ↑ ↓ from stealing a panel's
scrolling. *Range edits*: Lift (`;`) and Extract (`'`) take the in / out marks, each rounded to a frame (`planMarkedRange`, the
sub-frame refusal is met only from a clip edge off the frame grid, with the engine's nearest range in the toast), on every unlocked
track; none says plainly what is missing (no marks, one mark). Every range edit says what it did and what it left — `skipped`
locked tracks, `not_cut` clips, `lock_trimmed` sound — in the toast's description, as a warning when anything was left
(`rangeSaid`, `cutAllSaid`, `gapSaid`); the marks stay after the edit and are forgotten when another project is opened
(`ui.projectReplaced`), since Lift and Extract act on them destructively. One named helper is **the grid edits snap to**
(`editGrid` in `ops.ts`, `editGridFps` in `timecode.ts` = `renderedFps`, what the engine's `RangeCtx.frame` reads), not `editor.fps`, and Split at playhead,
trim to playhead, stepping the playhead (the page's `step`, which seeks `exact`), the edit-point keys, a cut through every track, Lift and Extract all use it, so
the playhead, the marks and the engine's refusals are on the same frames (the timecode keeps `timelineFps`). *Ripple trim to playhead* (⇧Q / ⇧W, Premiere's Q / W
in that preset) is `trimSelection(side, true)`: `split_remove_clips` with `ripple`, the project's mode ignored. *Gaps*: the empty
stretch between two clips, or before the first (`gapsOf` / `gapAt`; none after a track's last clip, none on a locked lane), is
closed by `rippleDeleteGap` at its middle (one revision, the linked partners follow) from **the lane's context menu** — right-click a
gap: *Ripple delete gap*, with the gap lit (`ui.gap`, framed with its length) while the menu is open and not a moment longer
— or by `edit.rippleDeleteGap` (Alt+Delete), which acts on the gap under the playhead on **the lane last pressed or focused**
(`ui.activeLane`: a press on a lane or a clip, a clip's focus, a keyboard selection move) and on no other lane, saying "no gap
under the playhead on V2" or "click a track first" (`planGapClose`), naming a locked track. **A plain click on empty lane space
seeks, exactly as it always did, and selects no gap** (and Delete never closes one): a gap closed by clicking empty space and
pressing Delete would be a surprise. A neighbour that moves ends the lit gap (`gapStillThere`). *Undo and redo*
name the edit (`undoLabel` / `redoLabel`: the menu says `Undo Ripple delete`, the toolbar tip too) and say what they did in one
toast under one id — `Undid: Split clip`, then `Undid 3 edits, back to before Import` while presses keep coming within 1.4 s **and
nothing else was edited between them** (`nextBurst` is given the revision the project stood at before the press and compares it with the
one the burst left: undo, edit, undo is two lines of one) — with the opposite action beside it. The steps are **one at a time**
(`stepHistory`): a held key over IPC does not start the next before the history has been read back, and the press that arrives
meanwhile — the latest one, not a queue — runs when the step in flight is done. The end of the history is its own quiet toast
(`undo-end`, no Redo of the line before it, which is dismissed), and a backend `nothing to undo` that a press outran the history
to is the same notice, not a red one. A toast shown again under its id rewrites its log entry rather than adding one
(`notifications.svelte.ts`). The *transcript's selection* is drawn on the lanes from `ui.transcriptSpans` (`{clip_id, track_id,
start, end, cut}` in timeline seconds, drawn only for the part in view; the transcript panel is to publish it — **nothing writes it on
this branch yet**, the contract and the drawing are here ahead of it): the removal tint
(`--diff-remove`, solid) where `cut`, the same hue at a fifth of the strength and dashed where the same footage plays again. *The
clip menu* is `clip-menu.ts` (pure; `Timeline.svelte` only gathers the facts): the daily verbs on top (split, add edit to all tracks,
copy, duplicate, disable, remove, ripple delete) and `Trim to playhead ›`, `Audio ›`, `Link ›`, `Keyframes ›`, `Look ›`, `Fades ›`,
`Only this clip ›` one level down, a group of one row being that row; an off row is one line with its reason as the tooltip beside the menu
(`ContextMenu.svelte`; 444 px for a linked pair where it was 805), and `menuHeight` holds it under the window in a test. `Look ›`
(Copy look / Paste look) and the end of `Audio ›` (Copy / Paste audio effects) are `look-menu.ts`'s rows, built in `look-ops.ts`
(`lookMenuFor`) and handed in as `ClipMenuInput.look`, so `Timeline.svelte` adds one line (`frontend.md`, *Looks on a selection*).
**Track order is drawn, not stored**: the lanes and headers show the video group highest layer first, then the audio
(`track-order.ts` `displayTracks`: V3, V2, V1, A1, A2 — a later video track composites on top, and now it is drawn on top), with
a 2 px rule between the groups; the overview strip follows. `Timeline.tracks`, every edit, the export and the agent's tools keep
V1 … A1 order (`+ V` adds after the last video track, so it appears at the top). Lane lookup is by id (`data-track-id`), so
hit-testing and the marquee are unaffected, and a move names its destination by track id. The group move *is* told: its lane
offset ("two lanes down", applied within each kind) and the "no video track above V2" in its refusals are counted in the order
drawn, so `planMove` is handed `drawnMoveTracks` (`multi-move.ts`: `displayTracks` of `moveTracks`) — a picture dragged up a lane
takes its selected sound up too, as on screen, not toward A2.
**A proposal on the timeline is marked** (`staged-diff.ts` `diffView`, from the staged `TimelineDiff` entries matched by id
— `DiffEntry.overlay_id` carries the title an `overlay_*` entry is about — and the parked live cut for the geometry of what is
gone): while `editor.previewingStaged`, added clips and titles are outlined solid in `--diff-add`, moved / trimmed / adjusted
ones dashed in `--diff-shift` (the line style says it without the hue), a track the proposal adds or alters has a coloured bar on
its header, and a clip or title it removes is a hatched `--diff-remove` ghost where it stood (under whatever now fills the space,
with a strip along the lane's top that stays visible). The bar over the toolbar (`ProposalStrip`: the same bar that says a proposal is waiting, so previewing moves nothing — there is no banner above the dock) carries `‹ Place 2 of 3 › (5 changes in 3 places)` (places are the distinct times the
changes sit at, `changePoints`; changes are the entries, so the two counts are not mixed, and the words say how they relate: `placeStep`, `placesNote`), a legend and **Exit preview / Apply / Discard** (`ProposalActions`, the order the Agent panel's row has too). **The cut is read-only while it is previewed**: a press that would start a drag, an edge trim, a roll / slip / slide, a title drag or a marker drag does not start one (`holdForReview` remembers the press; the first move past the slop — or a razor click, or an arrow nudge — says "Exit the preview to edit", and the pointer going up, being cancelled or the window blurring ends the press), selecting still works, the toolbar's and the menus' editing controls are off with the reason (`heldForPreview`), and `editor` refuses any edit that gets through (frontend.md, *Agent panel*). The ruler's labels follow the time mode (`tickLabel`'s `mode`: `m:ss`, the fraction below a second). **Before it is previewed** a proposal is already on the timeline: a strip over the toolbar (`Agent proposes 4 changes — Tighten the intro · Preview · Apply · Discard`) and a faint dotted agent-hued frame on the live clips and titles it touches (`touchedOnLive`; what it only adds has no live clip to mark). Page Up / Page Down (and `[` / `]`, which
need a layout that types them without AltGr or Option; not the arrows, which a focused button keeps) — `review.prevChange` / `review.nextChange`, rebindable, only while a
proposal is on the timeline — step the playhead from place to place (`stepChange`, `snap: 'up'`). Page Up / Page Down scroll whichever panel has the keyboard, so the review takes
them only from the editor surface (`focus-area.ts`: the page, the timeline or the preview — panels mark `data-editor-surface` — or
the dock container around one); `[` / `]` work from anywhere. The mark is a frame drawn just
inside the clip's border (`::after`, under `ClipOverlays` — handles, edges and the link badge draw over it — and
`pointer-events: none`), not an outline, so the partner highlight and the focus ring still show on a marked clip.
**One timecode** (`timecode.ts`, the mirror of kerf-core `timecode.rs`; `timecode-entry.test.ts` replays its cases):
`HH:MM:SS:FF`, **drop-frame `HH;MM;SS;FF` at 29.97 and 59.94** (told by closeness to `30000/1001` / `60000/1001`,
since the rate is an `f64`), non-drop at every other rate, hours always there so `00:00:20:15` is not read as
minutes:seconds:frames — the transport, the timeline's clock, the status bar, the ruler (`HH:MM:SS` for a whole-second
step), the mark and marker tooltips, the trim readouts, the keyframe tooltips and the export range. `mm:ss.cc`
survives only in the Inspector's editable seconds fields and in the prose that mirrors Rust (`diff.ts`
`formatTime`). **The timeline's clock** is the ruler's corner (`data-timeline-time`: playhead in amber, `/`, the cut's length;
an empty cut is `00:00:00:00`, not the lane's 8 s minimum); the toolbar's unlabelled length is gone, and ripple's cue there
is its icon. At a drop-frame rate the ruler labels are drop-frame too, frames and all (`tickLabel`), so a tick reads as the playhead would there; its ticks stay on whole frames of nominal seconds. **The playhead's timecode is typed into**
(`TimecodeField.svelte`, in the clock and in the transport; **Go to timecode**, `playback.goToTimecode`, ⌘G by default,
focuses the timeline's, else the transport's): `parseTimecode` reads Premiere-style entry — any of `:;.,` between
fields, fewer fields filling from the right (`1.00` a second), bare digits as right-aligned pairs (`1000` is
`00:00:10:00`), `+15` / `-1.00` relative to the frame shown, an overflowing field carried into the next first, a dropped drop-frame label as its minute's first frame, all-empty fields (`:`) refused.
Enter seeks to the frame (`frameTime`); Escape, Tab or a click away leave the playhead alone; an unreadable entry
turns red and stays.

The transport's **scrub bar** (`ScrubBar.svelte`, `scrub.ts`) shows the time under the pointer on a chip above the rail
(`chipLeft` keeps it inside the bar, and it follows the pointer while the bar is held) and a tick per marker (`markerTicks`:
the marker's colour, one tick per spot).

**Waveforms** are one `<canvas>` per audio clip covering only the on-screen part of it
plus overscan (`ClipWaveform.svelte`; a one-hour clip at 96 px/s is 345 600 px, which no
canvas holds). `waveform-view.ts` is the pure geometry: `sourceAt` maps clip pixels to
source seconds through `source_in`/`source_out`, speed (a **speed ramp** through `along` /
`localAtAlong`, `speed-ramp.ts`) and reverse (a reversed clip is
read through the mapping, mirrored, never flipped), the bucket width is the widest rung
(the backend's 2 / 10 / 40 / 100 ms levels, then doubling) within 1.5 device pixels
(DPR capped at 2; a ramped clip is drawn at its slowest key's, `slowestSpeed`), and what is fetched is fixed **tiles** of 2048 buckets aligned to the
*source* clock — so a scroll, a trim, or a split's two halves land on cached tiles.
`waveform-cache.ts` (injectable fetcher; the app's instance is `waveforms.ts`) caches by
asset + window + bucket count, joins in-flight requests, runs three at a time newest
interest first and drops queued tiles nobody wants any more, remembers a failed asset
(one notification, no re-request per scroll; held off 30 s, doubling per failure in a row
up to 10 min, cleared by a tile arriving), and is LRU-bounded. `want` tells its owner
(microtask) when everything it asked for was already cached or the asset is held off,
because nothing else would — a clip that looked a moment before another clip's request
landed the same tiles would otherwise stay unpainted. The draw waits until every tile it
needs is cached and until then leaves the old bitmap where it was, placed by clip-local
*time* so a zoom or scroll shows it stretched, not blank; a clip scrolled out of range
releases its tiles and shrinks its canvas to 1x1 (a canvas keeps its whole backing store
otherwise), and a redraw only assigns the canvas size when it changed.
`waveform-draw.ts` fills one polygon per lane (not a line per sample), scaled by
`effectiveGain` — clip volume through the track fader, as the export multiplies them —
and marks columns at full scale (|peak| ≥ 0.999, or pushed there by gain) at their **tips**: 3 px of
`--danger` on the upper and the lower edge, one band each per run, the body between left the wave colour
(the whole column in red hid a loud passage behind a solid block that read as a rendering error);
a canvas cannot read `var()`, so `readPalette` resolves `--waveform` / `--danger` once per
`settings.theme` change. A stereo clip gets two lanes when its clip is at least
`STEREO_MIN_HEIGHT` (48) px tall (`laneCount`, a function of pixels so the track-height
presets drive it) and folds to one below that; the default 64 px track is stereo.
`get_waveform` is no longer used by the timeline (the MCP tool keeps it).
**A title clip** (a generated clip, `title-clips.ts`) has no filmstrip — it decodes no asset — and shows the template mark at
its head and its title's name (`titleName`) as its label (`data-title-clip`); every gesture, trim, roll, slip, slide and
transition handle is the clip's as for footage (its source limit is the engine's 24 h: `trimBounds` gives a title clip that
reach whatever the caller passes, so its right edge extends and its left edge stops at the document's start).
**Filmstrips** are the video twin: one `<canvas>` per video clip over its on-screen part
(`ClipFilmstrip.svelte`; the waveform's windowing, DPR cap and size discipline), blitted from
the asset's `get_filmstrip` sheets. `filmstrip-view.ts` is the pure layout: a clip is a row of
**slots**, each the thumbnail's aspect at the clip's height in whole px, the grid anchored at
the clip's left edge (a scroll moves nothing on it); slot `i` shows the frame at the source
time under the middle of its *visible* part, through `waveform-view.ts`'s `sourceAt` (trim /
speed / reverse — a reversed clip's footage runs backwards, never flipped) and
`filmstrip-geometry.ts`'s `frameAt` / `locate`; slot edges are rounded as *edges*, so
neighbours never seam; a still is its one thumbnail repeated. `filmstrip-draw.ts` paints;
`filmstrip-cache.ts` (injectable fetcher + decoder; the app's instance is `filmstrips.ts`,
which decodes a sheet's `data:` URL through an `Image` then `createImageBitmap` — never
`fetch`, `connect-src` refuses `data:`) keeps one decoded strip per **asset** (a split's two
clips share it): one in-flight load per asset, two at a time newest interest first, queued
loads nobody wants dropped, a failed asset held off with `backoff.ts`'s doubling cooldown (the
waveform cache's rule; one warning toast), memory bounded **in bytes** (192 MB): LRU applies only to
assets no visible clip holds (`hold`/`want` register a clip as owner, `release` drops it), so
a held asset is never evicted and a working set over budget overshoots until it scrolls away
rather than thrashing; `prune` and `clear` notify the owners of what they drop. A clip box under 28 px shows none and never fetches;
until drawn the clip keeps its plain look, and once drawn its label moves to the foot on a
scrim backing so a bright frame cannot swallow it.
**Track heights** are three named presets (`track-heights.ts`): compact 32 / medium 64 (what
it always was) / large 112 px of lane. Everything else is a function of the clip box the lane
leaves, so nothing else knows about presets: compact (21 px) folds a stereo waveform to one
lane, shows no thumbnails or clip grab handles, and drops the header's mixer strip; large
(101 px) gives two readable lanes and near-native thumbnails. It is a viewer's choice, not
part of the cut, so it is **UI-only** (`ui.heights`, per track id in `localStorage`
`kerf.timeline.heights`; a `Track.height` field would be engine work for a per-viewer
convenience): `all` is the global choice (what "all tracks" last set, what a track with no
choice of its own is, and what the **titles lane** follows), a track set to it drops its
override, "all tracks" clears every exception, and the table is capped at 256. The toolbar's
three glyph buttons set all tracks (lit when every track agrees; View › Track height is the same choice); a track header's name is its
menu (so is the header's right-click). Marquee hit-testing and lane `offsetTop` read the DOM,
so they follow the heights. The compact titles lane is 27 px (`MIN_TITLE_LANE_PX`: the 26 px
add button plus the lane's border). **With no title or caption on the cut the titles lane is a 16 px
strip** (`COLLAPSED_TITLE_PX`, `titleLaneHeightFor`): its header is one button ("T Titles +") that adds a title
at the playhead, and the lane still takes a right-click and a marquee; the first title expands it to the full
lane. (It does not open on hover: a lane that grows under the pointer on its way to a track moves the clip it
was aiming at.)
**Animated SVG titles share the titles lane.** `editor.svgOverlays` are drawn in the same packed rows as the text titles (`packRows` is
generic over `{id, start, end}`: `packRows([...overlays, ...svgOverlays])`, ties keep the order given), as `.ktitle[data-kind="svg"]`
blocks: a motion icon (`orbit`) before the display name (`svgDisplayName`: its name, else a preset's text, else `SVG`) on
`SVG_TITLE_FILL` (the text-title colour drawn toward the video track's, held to 4.5:1 under `--text-on-video` by the theme guard) with a
`--track-video-edge` edge, so it reads as artwork, not text. The gesture is the text title's — the same `titleDrag`, 6 px trim edges,
the clip drag's snapping with **the edges of the other animated titles added to the text titles' as magnets** (`otherTitleEdges`;
named `Title edge` on the snap line), a plain click selects and leaves the playhead alone, Escape / pointercancel / blur abandon — and
it writes **one** `update_svg_overlay({start, end})` on release (a preset re-times its own artwork in that revision; `retimeOverlay`
and its keyframe re-timing are for text only). Delete removes it, the item's menu is *Go to start* / *Edit SVG source* (custom
only) / *Remove animated title*, and the lane's menu adds each preset or a custom one at the playhead. `Titles · N` and the collapsed
strip count both kinds, and a staged proposal marks and ghosts them like titles.
The **toolbar** is `ToolbarToggle`s (`frontend.md`, Shared components): tools | Undo / Redo on the left, then
zoom | snapping and Ripple | the three track heights and the overview | `+ V` / `+ A` and the delivery frame on the right,
a rule between each group. Every one is 24 px high with a 24 px target at least, and lit the same way (amber outline
and wash) — a tool, snapping (a magnet, `aria-pressed`), Ripple, the heights, the overview, a fade that is set, and the delivery
frame once one is chosen (its label then carries the frame rate when it states one: `9:16 · 50 fps`). The track header's own S / L / DUCK toggles are not part of it.
The **minimap** (`Minimap.svelte` over the pure `minimap.ts`; toolbar toggle, remembered; **hidden while
the view already takes in 98 % of the cut** — `viewCoversCut`, so it costs its 37 px only once you are zoomed
in, and the window fitted at open never shows it) is the whole cut on a 36 px strip: a block per clip per track row (runs too fine to tell apart
merge, so blocks are bounded by the strip's width), the playhead, the in / out marks, and the
visible window as a box. The box and the timeline's `scrollLeft` / zoom are one thing seen two
ways (`windowRect` view -> box, `targetForRect` box -> view). Drag the body to scroll (the zoom
is kept *exactly*, not re-derived from a box widened to its 8 px minimum), drag an edge to
zoom (the other edge stays put, even after the zoom was clamped), press the bare strip to jump
there (and keep dragging), double-click to move the playhead. Gestures are absolute from the
press, Escape restores the view, and the timeline applies the result like a wheel zoom
(`pendingScroll`). `rowLayout` always fits the strip (the gap gives first, then 1 px rows,
then fractional rows), and the strip is `aria-hidden` on purpose: the timeline's own keys
(scroll, zoom, ⇧Z, J/K/L) are the accessible path.
**`ClipOverlays.svelte`** is everything on a clip beside its body: a **volume line**
(dB scale −36 dB…`MAX_GAIN` (+6 dB, `mixer.ts`) — one ceiling shared with the Inspector's
slider and the track fader, a clip set above it by an agent keeps its value and is drawn at
the top; the bottom edge is silence; a drag is relative to the clip's *real* level, so a
small drag moves a 6x clip from 6x instead of collapsing it, with a detent at exactly 0 dB,
since the export omits unity from the graph; double-click resets), **fade handles**
at the top corners (picture and sound both fade, so every clip has them; the volume line
is only for clips whose asset has audio; clamped to the clip and to each other,
double-click clears), the fade ramps, **keyframe diamonds** (clip-local seconds; click
seeks), and the **trim edges** with their halos — all drawn in **`--clip-accent`**, not `kerf-300`:
Kerf Light's amber scale is dark (it is for text on a white panel), which over its dark clip bodies
was 1.0–1.5:1, so the line and the handles were invisible; `clip-accent` is the light amber that holds 3:1 on
every clip body in every preset (`theme-guard.test.ts`), the volume line carries a 70 % scrim halo so it
also parts from a waveform of its own colour. The top 14 px of a clip is the handles'
alone and the line's travel stays below it; the edge strips and the line's grab band do
not overlap; nothing is hit-testable until the clip is hovered or selected, nor under the
razor, nor on a locked track (keyframes still seek). Every gesture is `drag.ts`'s
`beginDrag` (pointer capture; Escape / cancel / lost capture / blur abandon), shows its
value live (the waveform follows the volume line) and writes **one** edit on release,
holding the live value until that edit settles. The ruler renders **in/out marks**
(`I`/`O` set at the playhead, `⇧I`/`⇧O` clear) that drive range export. Transport is
**J/K/L shuttle** (repeat taps double to ±8×) plus Space; playback is **audible**:
`src/lib/audio.ts` is a Web Audio engine that fetches clip PCM windows over `get_audio`
and schedules them with volume / fades / speed / reverse applied. **Per-clip effect
chains are auralized**: passing `clipId` to `get_audio` decodes the window through that
clip's own ffmpeg chain (`audio_effects_filter`, the same string the export renders), so
the chain is part of the buffer cache key and retuning an EQ re-fetches. It runs before
this engine's gain envelope where the export runs it after the clip gain — audible only
to a level-dependent effect, and keeping volume in Web Audio is what lets the fader stay
live instead of re-fetching PCM on every drag. **Reverse shuttle is audible**: a negative rate
plays each clip behind the playhead backwards from where the playhead meets it (its end, or the
playhead inside it), varispeed like the forward shuttle, from a buffer stored the other way round
(`#buffer(clip, backwards)`: a forward clip's samples back-to-front, a reversed clip's front-to-back,
first padded to the window's own length so the buffer's first sample is the window's end even when
the decode ran out early — `audio_pcm` does not pad) and through the same gain envelope met in reverse
(`gainAutomationBack` in `audio-mix.ts`: the forward pass's points in the order they are reached, a
keyed step met from above); the clock counts down and the clips are asked for nearest first. The
`MAX_WINDOW` (600 s of source) window is held at the end the playhead enters by, so — the mirror of
forward — reverse is silent while the playhead is more than 600 s of source from a clip's end. A window
is cached one way round at a time: asked for the other, the cached copy is turned in memory and
replaces it (no second fetch, no second copy counted against `CACHE_CAP`). Decoding and turning both
write straight into the new buffer with an indexed loop: a per-sample callback (`Float32Array.from` with
a map) made a 600 s decode ~17× slower on the main thread. `audio.test.ts` pins it with
an offset oracle (speeds ±0.5..2, a `source_in`, an early-ending decode: each source heard at the time its
timeline time maps to), keyed volume, J→L re-anchoring and the teardown on stop. The
playhead follows the audio clock — edits mid-playback re-anchor via
`ui.resync()` from a `+page.svelte` effect. The timeline
toolbar's `+ V` / `+ A` add tracks and each track header has a `×` to remove one
(`add_track` / `remove_track`) and, on audio tracks, a **DUCK toggle**
(`set_track_duck`); the timeline is genuinely **multi-track**. Any track that can
actually be heard — an audio track, or a video track whose clips carry sound —
also gets a **mixer strip** (level fader + pan, double-click to return either to
neutral, tooltips in dB and L/R); a silent track gets none. `src/lib/mixer.ts` is
the *faithful* mirror of `Track::pan_gains`, because preview playback renders the
pan as the same balance the export does — a `StereoPannerNode`'s constant-power
law would quietly disagree with the file, and `get_audio` hands back mono, so the
two gain legs into a merger *are* the stereo pair. `src/lib/levels.ts` holds the master
bus's limits (the Rust constants), `levelNotes` (the *faithful* mirror of the advice
`Levels::new` writes) and `estimateLevels`, the browser harness's stand-in for `get_levels`
(an *approximation* from the sample analysis through faders, pan, master and limiter,
flagged `estimated`). The **Mixer panel** (`Mixer.svelte`, in the panel registry and the
Audio workspace preset, reachable from the Window menu) is one vertical `MixerStrip` per
audible track plus a `MasterStrip`. Which tracks are audible is `mixer-strips.ts`'s
`trackHasSound`, which the track header uses too. It mirrors the export graph's
`clip_sounds`: `Clip.source_audio`, written only when false, marks a picture whose sound
was detached, and a video track made only of those has no strip. Each strip has a dB-tapered fader with a unity
detent (a line across the rail, and a drag is caught on 0 within 0.25 dB: `UNITY_SNAP_DB`), pan, M / S / DUCK
and a meter. M, S and DUCK are the toolbar's `ToolbarToggle` — one "on" look (the amber outline and wash), not a red mute, a
solid solo and a solid duck — M and S its 24 px squares, which is why a strip is 108 px (`panels-polish.test.ts` does the
sum). The fader's value under it is a field: click to type a level (`-6`, `+3`, `-inf`; `parseLevelEntry` in `mixer.ts`: dB with
or without the unit, held to the fader's top, a level under -60 dB is silence, within 0.05 dB of 0 is exactly unity), Enter or
leaving writes it as one edit to the track the strip is for, Escape puts the old one back. The taper (`gainToFader` / `faderToGain` in `mixer.ts`:
unity at 0.75, floor −60 dB) is shared with the header's level slider, so a level sits
at the same place on both. `MixSlider` gives every fader and pan the same gesture, from
`slider-gesture.ts`: one edit per drag, written on release, and a run of arrow-key
nudges written once it goes quiet (or on Enter / blur). Escape abandons a gesture,
double-click resets, and Ctrl+Z during an unwritten run takes the run back rather than
undoing the edit before it. A press that moves less than `DRAG_SLOP` (4 px) is a click, not a drag — and where the drag begins is still where the press found the value
(the grab is taken up at the pointer when the slop is crossed), so the thumb does not jump by the slop: with the old 2 px a
steady-enough hand's double-click to reset wrote its wobble as an edit and the reset after it, two revisions for one gesture.

The meters are **measured**. `audio.ts` routes each track through a bus gain and its
pan legs, then a stereo pair of `AnalyserNode`s, into a master gain. That feeds the
limiter, then a master analyser. Where the webview can run it, the limiter is the **export's own**:
`alimiter.ts` ports FFmpeg's `alimiter` sample for sample as `limiter_filter` spells it (replayed to the bit
against an ffmpeg corpus, see `engine-cli.md`), run in an AudioWorklet (`limiter-worklet.ts`, registered as
`kerf-alimiter`). It limits the *preview's* mix, which is not the export's — a mono 32 kHz decode —
so even then it can limit a little differently; the tooltips say which limiter plays (`limiterNote` of
`audio.limiterKind()`: `pending`, `exact`, `approximate`, followed with `onLimiterKind`). The main thread
posts the limit only when it changes, and `{reset: true}` on every `start()` and whenever the worklet goes
back in the path (on → off → on, the module loading mid-play), so no lookahead or gain reduction of before
carries over. Vite bundles the worklet as a file of its own (`limiter-worklet-url.ts`,
`?worker&url`, imported on demand because bun cannot resolve the suffix), served from the app's origin, so
the CSP's `script-src 'self'` admits it with no `blob:`. A stream cannot trim `latency=1`'s lookahead, so
the sound is 5 ms late (`alimiterDelay`: 239 frames at 48 kHz) and `AudioEngine.outputLatency()` adds that
while the worklet is in the path, so the GPU picture waits for it. The module loads once per context; until
it has, and for good where it cannot (no AudioWorklet, a module refused: `AudioEnv.createLimiter`; said with
the reason by `AudioEnv.warn`, to the console and the app's log), or after the processor throws
(`onprocessorerror`: the compressor takes the master back rather than leaving it silent), the
limiter is the old `DynamicsCompressorNode` approximation (`limiterParams` in `audio-mix.ts`, which trims
its automatic makeup gain). True peak's oversampling is export-only. The fader moved
from the clip envelope (`clipGainAt`) onto the bus, which is the same product, so what
plays is unchanged. `meter.ts` holds the ballistics: peak with fall-off, smoothed RMS
and a held peak, and a clip that latches. The meters animate only while playing. Each meter has a clip
lamp over its bars (`LevelMeter`) that lights when a channel reached full scale and stays lit until the strip's peak
readout — the held peak in dBFS, red once it clipped — is clicked.

**Ducking is the preview's too** (`duck.ts`, `duck-plan.ts`, `duck-worklet.ts`, `duck-envelope.ts`; the J-M7 of the
2026-11-22 review: it could be heard only after an export). The export dips the tracks flagged Duck under the rest of
the mix, the *key*, in one of two ways (`filter_graph.rs`, `audio_graph.rs`): `sidechaincompress=threshold=0.05:ratio=8:
attack=20:release=400` (the default), or, when the master carries a `duck_depth_db`, a speech gate — a constant 1 through
`sidechaingate` (threshold 0.03, 10 ms in, 300 ms out, ratio 9000, so a switch) keyed by the key folded to mono with a
1e-6 floor, smoothed by 7 Hz and 1.2 Hz one-pole low-passes of which the larger is taken, then `1 - (1 - 10^(depth/20)) *
curve`. `Ducker` is both, per sample, in doubles: the compressor's `compressor()` / `output_gain()` and the gate chain,
checked against the real filter (`duck-corpus.ts` reads the chains out of the Rust and has ffmpeg 9.0.2 write
`fixtures/duck-corpus.json`, which `duck.test.ts` replays — the compressor to 0.001 dB, the float the filter writes, the gate to
0.06 dB; `KERF_BLESS_DUCK=1 bun test src/lib/duck.test.ts` blesses it (not `KERF_BLESS_CORPUS`, which is the Rust corpora's), recording no frame count and no gain in the last 0.25 s, which ffmpeg does not keep stable, with the ffmpeg in `crates/kerf-app/binaries` or
`KERF_FFMPEG`) and against the numbers of the Rust test `the_speech_gate_ducks_by_its_depth_and_recovers` (-12 dB while the
voice speaks within half a dB, back at unity within half a dB), and a test reads the constants out of the Rust source and
fails when they move. In the graph, `duckPlan` (the tracks that render with sounding clips: a ducked one *and* something to
key it, else the export leaves a flat sum) decides the wiring: the ducked tracks' buses go into the worklet's first input *instead
of* the master, the rest of the mix goes to the master *and* into its second (the key), and the worklet's output goes to the master;
meters tap the buses before it, as the export's per-track meters do. It is in the path only while a ducked mix plays
(`AudioEngine.#applyDuck`: it comes out on `stop()`), adds no latency — an `OfflineAudioContext` render of a ducked
mix with an open key is sample-identical to the flat one, lag 0, and `outputLatency()` is as it was — and a master depth
changed while a hand is on its slider glides in over 20 ms (`DUCK_GLIDE_MS`, `liveMaster`), never a step. It loads like the
limiter's, but only the first time a ducked mix plays (`AudioEnv.createDucker`, `audio.duckKind()`: `pending`,
`live`, `unavailable`, via `onDuckKind`); where it cannot, or after the processor throws, the ducked bus goes back to the master — at
its fader, never silent — and the strip says "export only". Measured through the preview's graph in an `OfflineAudioContext`
(a 220 Hz bed under a 1 kHz voice, 2 s to 4 s), the gain the bed gets is the machine's to 0.04 dB for the gate at -12 dB (0.07 at -20,
0.02 for the compressor): -12.00 dB while the voice speaks, 0.00 before and after.
Where it is an approximation, and the tooltips (`duckNote`, `duckToggleTip`) say so: the key and the bed are the preview's
mix — a mono 32 kHz decode, with the per-clip effect chains before the clip's gain where the export runs them after — and
the machine starts from nothing at the playhead, so the first 50 ms or so after a play from the middle of speech are not yet dipped;
the export's detector runs at the delivery's rate and the preview's at the context's, with the same time constants. **A ducked track plays
to its own end**, in both modes: a sidechain filter ends with the shorter of its inputs, so the export pads the key (`apad`) — the gate always did,
and the compressor's key is padded too (`duck_compressor_chains`). `duck.test.ts` holds the corpus
to the padded chain and asserts that the Rust source pads the compressor's key.

**The duck on the lanes** (`timeline/DuckEnvelope.svelte`, the pure `duck-envelope.ts`; written, and **awaiting its include** in `Timeline.svelte`'s lane
loop, beside `LaneBackdrop`, as `<DuckEnvelope {t} {pxPerSec} />` — the file belongs to another branch; it draws nothing for a track that is not
ducked): a ducked track's lane draws, quietly, the dip the export puts on it — a shaded fall from the lane's top edge, 24 dB to the bottom — and a
tick along its foot where the rest of the mix speaks (why it dips: `keySpans`). It is a *prediction* from the waveform's peaks (the same 100 a second `get_waveform_range` serves the lanes), not the
samples: each 10 ms hop's key is its peak, through the clip's own gain, the track's fader and pan, at `PEAK_POWER_SCALE` (0.6) of its square
(the machine's detector follows the peaks, 0.6 to 2 dB under them), and `duckEnvelope` runs the **same** `Ducker` over that power with each
step standing for 480 samples (`stride`: the smoothing coefficient raised to it). On a speaking key it is within half a dB on
average of the machine on the samples, the deepest dip within 2 dB and the edges a hop or two out (`duck-envelope.test.ts`); the
preview plays the real one. The Mixer's ducked strip says how far the preview is holding the track down while it plays (`duckHint`).

The master strip's **FX** is one line (`fxSummary`: `Limiter -1.5 dBFS`, `Speech gate`, `Off`, so a closed one does not hide a limiter
that is on) that opens a **popover** beside the strip (`MasterFx.svelte` in `MixerPopover.svelte`, in the Mixer's row, over the track
strips: not in the body, where a panel in a window of its own has no Svelte events) with the Limiter and True peak toggles, the Ceiling and the
Duck pair. They were a disclosure above the fader, which left the master 70 px of travel against a track's 190 at 1366x768; now the
strip is the fader, its readouts and Measure, the master is 120 px wide so two strips and it fit the 370 px the Audio workspace gives
the panel at 1366, and the master meter stays in view beside the popover while a ceiling is moved. The popover's keyboard (`mixer-popover.ts`, held by
`mixer-popover.test.ts`): it takes the focus on its first control, or itself (`tabindex="-1"`) when it has none — the delivery check is text — so Escape
is heard; Escape closes it from wherever the focus is (a window capture handler for the focus outside the box, so the page does not also clear the
selection) and hands the focus back to its button; a press outside, the window losing focus, and the focus leaving the box for something that is not
its button (a Tab past the last control, which would otherwise leave it open over the strips) close it; its keys do not reach the page, except a Ctrl / Cmd
chord it does not use (undo, redo and save work with it open), and never Delete or Backspace (`keymap.test.ts` lists `MixerPopover` among the files that
read the keyboard, as a widget's own). Its height is held to what the panel shows (`cqh` of the Mixer, a size container; the panel is scrolled to
the top when one opens), so at the 340x230 minimum it scrolls inside itself and its last line is reachable. A panel docked narrower than its strips scrolls them, a strip landing whole
(`scroll-snap`), the master staying put. A muted or empty strip
dims what it shows (name, pan, fader, meter) and keeps its M / S / D at full strength. The Duck pair chooses *how*
tracks flagged Duck dip (`MasterBus.duck_depth_db`, `set_master_duck`): a select
of **Compressor** (the sidechain compressor, no depth) or **Speech gate** (the ducked bus
drops by exactly the depth while the rest of the mix speaks), and a depth slider
(`levels.ts` `duckToPos` / `posToDuck` / `nudgeDuck`: -40 on the left to -1 on the right, whole
dB, double-click for -12; shown only under Speech gate, since under Compressor it was a stray unlabelled slider). Choosing Speech gate returns
to the last depth the strip held (-12 until one is set); the depth slider commits one edit per
gesture like the ceiling, and a held one is heard (`audio.liveMaster` posts the depth to the worklet). The harness keeps the key absent
for the compressor so the master goes back to absent too, like the saved file. A line says
"No track is set to Duck yet" while no track is flagged, since the mode then changes nothing.
**Measure** on the master strip calls
`get_levels` over the whole cut, or over in → out when both marks are set, and
`levels-view.ts` phrases the result. The master strip shows it **against what a delivery is held to**
(`deliveryCheck`: loudness against **the target the popover names** — the Export dialog's choice when the options it was last closed on
(`ui.exportDraft`, read, no backend call) hold one (`deliveryTarget`: "against -16 LUFS, the Apple target set in Export", the advice then about
hearing it there, since Export evens the file out to it), else the engine's streaming target, -14 LUFS ("the streaming target") — over by more than 1 LU or
under by more than 3 is off; true peak against -1 dBTP, any excess is over — the notes' own thresholds, and `levels-view.test.ts` holds the two to the same
verdict). On the strip it is **two lines**, the loudness and the true peak, each with a dot for whether it is on its line (a button that
opens the delivery popover, `MasterDelivery.svelte`): there each is its value, how far it is from the line and what to do when it is off,
naming the control — "Lower the master by 2.4 dB, or export with a loudness target", "Turn on the Limiter with True peak (FX), or
lower the master", "Lower the limiter's ceiling to about -2.6 dBFS (FX)", worded by the limiter's and true peak's state as the engine's notes are — with
a button that opens the master FX, and the engine's own verdict and notes under it (what the panel's bottom section used to carry, which cost every
fader its height once a measure existed). Nothing in it is a meter the engine does not feed: it is the numbers `get_levels`
returns, dimmed when the cut changed after (and named so: the strip's and the popover's accessible names say "out of date"), and `estimated` in the harness. It is a whole-mix decode under the heavy-job lease
(minutes on a long cut), so while it runs the button is a **Stop** (`ui.stopMeasure()` →
`cancel_levels`, then `Stopping…` until the backend gives up): the pass rejects with
`levels cancelled` (`isLevelsCancelled`), which is quiet — no toast, the last result
stays. In the browser harness, `sample-audio.ts`
synthesizes a voice-like signal per asset at its analysed loudness, so playback,
meters and faders are drivable under `bun run dev`. The old
`@xyflow/svelte` `TimelineCanvas`/`clip-node` scaffold was removed (the
dep is still in `package.json`, now unused).

**Fit to video** (music with a bar grid). `AssetAnalysis.music` (the engine's `MusicAnalysis`: a
fitted `BeatGrid`, one chroma per bar, repeating 4 / 8-bar phrases) makes a clip on an audio track
*music*: `music-ui.ts` `fitOffer` is the one gate the clip menu (**Fit to video…**), the Inspector's
**Music** section (summary `120 BPM · 4/4 · 29 bars`) and the dialog share — shown only with the
analysis, greyed with the backend's own refusal (locked track, still linked to a picture, not at
normal speed). Analyses are only loaded for assets something selected or analyzed, so Timeline asks
`editor.ensureAnalyses` for every asset on an audio track (once each; `load()` forgets) — without it a
reopened project has no beat / bar ticks and no menu entry until the music is clicked. The dialog
(`FitMusicDialog`, `ui.fitMusicDialog`, a modal like the voiceover's) calls `planMusicFit` on open and
whenever its question changes (newest answer wins) and shows target against fitted length, the splices,
the bars between intro and ending and the remainder in words (`describeRemainder`: exact, short, or over
— "cut at the target and faded out"); **To the picture** (the engine default: the clip's start to the
end of the last video clip) or **Custom** seconds; **Fade out at the end** (default on, enabled only when
the plan runs over). A refusal is shown in the card *and* noticed once; Apply is `editor.fitMusic` — one
`Fit music to length` revision, the clips that replace the music selected, a toast with Undo. Under
`bun run dev` the planner is `music-fit.ts`, the faithful mirror of `model/music_fit.rs` (plan walk,
`music_fit_clips`, and the checks / messages of `Project::fit_music`), replayed by `music-fit.test.ts`;
`sample-music.ts` is the harness's song (`music.mp3` in the library: 120 BPM, 29 bars, a loop and a
bridge, so a 20.5 s picture fits exactly), and **`?music=1`** lays it on a track A2 of its own so the
bar ticks and the menu entry are there at once.

**A ramped clip** (`Clip.speed_ramp`, `speed-ramp.ts`; the editor is the Inspector's, see frontend.md) wears a badge in
the constant speed's place — a small curve of its keys on the log speed axis (`miniCurve`) and its mean speed (`1.9×`,
`⟲` when reversed; the tooltip gives the range). Everything that draws footage on the timeline reads source time through
the ramp: filmstrip slots and waveform columns (`sourceAt` over `along`), the scene / silence / beat marks
(`sourceToTimeline`), captions and transcript lines, the clip's width (`clipDuration`) and the edge-trim bounds
(`headTime` / `tailTime`, the time the ramp takes to play the handle). An edge trim on a ramped clip commits one `trim`
and `Project::trim` rebases the ramp when the head moves (`Clip::follow_head`; the harness: `trimRamp`), so the far edge stays where the pointer put it;
`rippleTrimPreview` and `linkedTrimPreview` apply the same rebase to their scratch copies (`linkedTrimPreview` before `carryExtentEdit`, which reads the trimmed clip, so a partner is carried off the rebased ramp and a neighbour just past the far edge is not a false overlap).
