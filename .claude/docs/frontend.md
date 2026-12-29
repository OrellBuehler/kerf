# Frontend (`frontend/`)

SvelteKit 3 / Svelte 5 **runes** (forced on in `vite.config.ts`). Two layout quirks:
- **No `svelte.config.js`** — adapter and compiler options live inline in
  `vite.config.ts` via the `sveltekit()` plugin (new-style config). Static SPA via
  `adapter-static` (fallback `index.html`); `+layout.ts` sets `ssr = false` +
  `prerender = true`. Dev port is pinned to **1420** for Tauri.
- **Tailwind 4 = CSS config**, no `tailwind.config.js`. **Fonts are self-hosted**: Geist, Geist Mono
  and Space Grotesk come from `@fontsource-variable/*` imported first in `layout.css` (family names
  `'Geist Variable'`, `'Geist Mono Variable'`, `'Space Grotesk Variable'`, which is what `--font-sans` /
  `-mono` / `-display` name), bundled by Vite; Inter and JetBrains Mono ship beside them for the themes
  that choose them (`theme-fonts.ts` is the registry, with the platform's own faces as `System UI` /
  `System mono`), so nothing is fetched at first paint and the CSP has no font
  host (a `@import url(https://fonts.googleapis.com…)` sat after the Tailwind imports for a long time,
  which CSS ignores — the brand fonts never loaded and every screenshot was the system fallback).
  The fonts are SIL OFL 1.1, so their licence text ships with the installer: `crates/kerf-app/licenses/fonts-NOTICE.md`, listed in `bundle.resources` of `tauri.conf.json` *and* in the `resources` override of `pr-build.yml` / `release.yml` (a new notice file must go in all three; `bundle-resources.test.ts` holds the overrides to the committed list — a new face in an existing notice needs only its line in `fonts-NOTICE.md`, which all three already carry).
  `src/routes/layout.css` imports
  the **Kerf design tokens** (`src/lib/styles/kerf-tokens.css`) and maps the shadcn
  semantic vars onto them. **Every color is themable**: `src/lib/theme.ts` lists
  the opaque color tokens (grouped for the editor), three presets (Kerf Dark —
  bun-tested to equal the stylesheet's defaults — Kerf Light, High contrast),
  `parseTheme` (a stored or imported JSON, read field by field: unknown tokens dropped, a colour exactly `#rrggbb` or the
  whole theme refused, a name cleaned of control, zero-width and bidirectional-override characters and cut at 48, missing
  ones filled from the preset the colors it does carry are exactly — a High contrast saved before a token existed stays
  High contrast — else the scheme's; the review colours a file written before they existed lacks are its own success,
  error and warning hues) and `applyTheme`, which writes `themeProps` (the tokens, shape, density and typefaces) as
  inline properties on `<html>` (beating the stylesheet), toggles the `dark`
  class and `color-scheme`. Every translucent token in `kerf-tokens.css`
  (borders, fills, glows, the scrim) is a `color-mix` of an opaque base so a
  theme is a flat list of hex colors an `<input type=color>` can edit, and the
  editor components carry no color literals (`--scrim`, `--text-on-video`,
  `--drag-ghost`, `--frame-matte` exist for the few places that used to).
  A theme also carries a **shape** (`SHAPE_TOKENS`: `line-width`
  hairline borders / dividers / clip edges / ruler ticks, `line-emphasis` the
  selected-clip outline, `playhead-width`, and the slider's `slider-track`,
  `slider-track-radius`, `slider-thumb` plus a `round` / `bar` thumb style) —
  numbers clamped and snapped to their range by `parseTheme`, which fills a
  missing shape (an older theme file) from the scheme's preset (the shape also carries `radius-scale`, `density` and the two
  typefaces, below); `shapeProps`
  turns it into the custom properties `applyTheme` writes, and the Dark preset's
  shape is bun-tested equal to the stylesheet like its colors. Every
  `input[type=range]` is styled once in `routes/layout.css` (webkit and moz
  pseudo-elements) from those variables, with `--slider-accent` as the one
  per-slider choice; High contrast ships thicker lines. The shape also carries the **three border weights**
  (`border-alpha-subtle` / `-default` / `-strong`, the % of `border-base` that `--border-subtle` /
  `-default` / `-strong` are; Dark 6 / 10 / 16, Light 8 / 14 / 22, High contrast 30 / 45 / 70 so its
  component edges pass 3:1) and the **shadow strength** (`shadow-strength`, % of the Dark alphas; Light
  30), with `shadow-color` a colour token beside `scrim` (Light's is a cool `#141e32`, so its menus stop
  casting a grey smear); `SHAPE_TOKENS` carry a `unit` (`px` or `%`) that `shapeProps` appends, and every
  `--shadow-*` is a `color-mix` of `--shadow-color` scaled by `--shadow-strength`. `parseTheme` fills a
  value a stored theme lacks from the preset whose colours it is exactly (a High contrast saved before
  these existed stays High contrast), else the scheme's. `app.html` paints Kerf Dark before hydration
  (and the desktop window stays hidden until the theme is applied — see kerf-app).
  **Two bun guards keep this true** (`theme-guard.test.ts`): a scan fails on any
  color literal (`#hex`, `rgb()`, `hsl()`, …) in `src/` outside `theme.ts`,
  `kerf-tokens.css`, `app.html` (pinned to Kerf Dark's `surface-app`, as is the
  window's `backgroundColor`) and the two browser-harness image generators
  (`sample-frame.ts`, `sample-filmstrip.ts`, whose colors are picture, not
  interface); and every preset must meet WCAG contrast (`contrast.ts`) for the
  pairs the UI draws — 4.5:1 for reading text and the labels on solid fills
  (`text-primary` / `-secondary` on every surface, `text-muted` on the resting
  ones, `text-on-accent`, `agent-fg`, `text-on-video` on the clip bodies), 3:1 for
  muted text on hover / active, accent and status hues as text on the panels and
  the strokes that carry meaning (clip edges, the playhead / selection amber, the
  waveform, the drag ghost, and `clip-accent` — the volume line, fade handles and keyframes on every clip
  body), plus the `color-mix` fill of a generated caption's
  block (`GENERATED_TITLE_FILL`, resolved per preset by `mixSrgb` and held to 4.5
  under its label). `text-disabled` is exempt on a *disabled* control; it used to be
  the idle colour of live toggles too (DUCK / S / L, the bell), which is no longer so (see below),
  but it is still held to 3:1 on the resting surfaces so a greyed label can be found; the
  translucent hairlines are exempt.
  High contrast is also held to 7:1 on its reading text. **Tinted surfaces** are checked too: a badge, an
  analysis chip or an error block is its hue at 10–16 % over whatever it sits on (`TINTED` in `theme-contrast.ts`), with the hue's light shade as 10 px text on it, held to 4.5 on the three
  panels and the hover surface (`theme-contrast.ts` writes each tint as data, `{css, hue, weight}`, and the guard checks it against
  `kerf-tokens.css`); the filled buttons' hover / pressed shades (`kerf-600` / `-700`,
  `agent-600` / `-700`) under their labels; the focus outline's `kerf-400` on every resting surface; and
  High contrast's `border-alpha-default` / `-strong` against its panels at 3 / 4.5. Writing it moved Kerf
  Light's `green-400`, `orange-400`, `red-400`, `agent-300` and `kerf-300` darker (the v0.24.0 set and the
  one before `kerf-300` moved joined `SUPERSEDED_KERF_LIGHT`; `kerf-300` could only go as far as the S / L
  flags' 3:1 under their dark label allows, 3.1) and the amber `Badge` onto `kerf-200`. **`--text-disabled` is for what is off**:
  a scan allows it only in the menus' disabled rows, `controls.css`, and a few named exceptions (each with
  its reason in `theme-guard.test.ts`), because the status bar, every explanatory paragraph and the idle
  S / L / DUCK toggles used it at 3.3:1 — text people read is `text-muted`. **`type-guard.test.ts` keeps the
  scale a scale**: a `font-size` is a `var(--text-*)` or one of the literal steps (10 / 11 / 12 / 13 / 14 /
  16 / 20 / 26 / 34 / 46 px, read from the stylesheet), nothing under the 10 px floor, and a `var(--type-*)`
  / `var(--text-*)` must be defined (`--type-caption` was used and never existed, so its text took its
  parent's size). The pair list
  and its reasoning live in `theme-contrast.ts` (moved out of the guard so the editor shows the same list); a failing preset gets its
  *values* fixed, not the list. Writing it found real defects — Kerf Light's clip
  bodies were pale under white labels (1.5:1), the logo mark was a hard-coded
  near-white that vanished on Light, and five dialogs carried a dead `rgba`
  shadow fallback — so Light's clip fills, waveform, amber, three status hues,
  muted text, disabled text and `agent-fg` were adjusted (Dark and High contrast
  passed as they were). **A stored theme is a copy**, so users who had picked Kerf
  Light kept the old colors: `upgradeStoredTheme` (on what `settings` reads back,
  never on an import) moves a theme whose colors are *exactly* a
  `SUPERSEDED_KERF_LIGHT` set to the current preset — name and shape kept — and
  leaves anything else alone; whenever Light's colors change again, the outgoing
  set goes on that list. **Shape, density and type are part of a theme.** `radius-scale` (0–2 in quarters, shown as a percentage) multiplies the five
  radii in `kerf-tokens.css` (`--radius-xs…xl`, `--clip-radius`, shadcn's `--radius`; `--radius-full` and the literal 1–3 px
  corners are not scaled). `density` (`compact` / `default` / `comfortable`, `DENSITIES`) is whole pixels, not a multiplier:
  `--control-xs…lg`, `--control-tool` (timeline toggles and workspace tabs), `--row-h` (menu rows), `--tabstrip-h`, the title,
  status and dialog-header bars (the status bar is never under 26 px at any density, its buttons are 24, and keeps a `min-height` for a
  thick line); it never sets a text size (most `font-size`s are literal steps the type guard accepts, so a
  type scale would reach a third of the text) and padding written as a literal inside a component does not follow it.
  `theme.test.ts` holds every density to the 24 px pointer-target minimum and `type-guard.test.ts` holds the type steps and
  "a control is tall enough for its text" at each. `font-ui` / `font-mono` name a `FontChoice` (Geist, Inter, Space Grotesk,
  System UI / Geist Mono, JetBrains Mono, System mono); `fontProps` writes `--font-sans` / `--font-mono` and `--font-display`
  (Space Grotesk only in Kerf's own pairing, else the interface face), and `revealFonts` adds the chosen faces to what the
  startup reveal waits for. Three review colours, `diff-add` / `-remove` / `-shift`, are tokens of their own (they were
  aliases of the status hues; a theme without them takes its own).
  **Themes are a library** (`theme-library.ts` pure, `theme-book.svelte.ts` the live copy as `settings.themes`): the presets are
  read-only entries, anything the user makes is a `UserTheme` (`Theme` + an id `u-…` + `base`, the preset it was copied from) in a
  `ThemeBook` `{active, themes, follow: {on, light, dark}}`, at most `MAX_THEMES` (40; a copy, Customize and an import at the limit
  say so in the same words, the import before the picker opens), names unique ignoring case (`copyName`: a copy of a copy is
  `X copy 2`); the list shows the built-ins, then the user's by name (`entries`, numbers read as numbers), in a bounded scrolling
  box so the rows under it stay in reach. It is stored in the one opaque `Settings.theme` value (no Rust change, `types.ts` untouched): the
  theme in force as a flat 0.31 theme — so a build that knows no books still reads it, and downgrading loses the library only if a
  theme is then edited — with the book beside it as `library`. `readBook` reads it field by field (a bad entry is dropped, an id
  that collides with a built-in or another is replaced, a follow slot of the wrong scheme falls back); a flat theme with no
  `library` is 0.31's: it goes through `upgradeStoredTheme`, then is the built-in it exactly is (under its own name) or the user's
  `u-legacy` copy, and nothing is written until the first library change. A `library` of a *newer* version is not read (the flat theme beside it is what this build uses) and is written back
  exactly as found, with one toast that says so (`readStored`, `newer`). `settings.theme` is still the theme in force (the draft
  while editing), replaced on every change so the canvases that resolve tokens at draw time depend on it. The book is read once
  and written through `singleFlight`, newest wins. **Following the system** (`follow.on`) uses `prefers-color-scheme` (`matchMedia`,
  live), one theme per scheme. While on nothing is "in use": a pick, an import and a saved copy of a built-in assign the slot of their own scheme
  and a toast says which slot, what it replaced and whether the page changes now or when the system does (`placement` /
  `placementNote`; picking the theme that already has the slot says so too); turning it off keeps what is on screen (the resolved
  theme becomes `active`); the arrows in the list only move focus (`fromAction(roving, () => ({ follow: false }))`), Space or Enter picks, because
  every pick is written (and while following, reassigns a slot). A slotted theme that is saved with the other scheme gives the slot
  back to its default at save time (`update` returns `slotReset`, a toast says so), so the next launch has nothing to revert.
  **The editor** (`ThemeEditor.svelte`, `ThemeColorRow.svelte`, `ThemeShape.svelte`; pure sitting in `theme-session.ts`) opens from
  Appearance. It replaces the Settings dialog while open (`SettingsDialog` swaps it in, so `settings.open` stays true and the page
  stays inert) as a `Modal` with `side` (docked right, nothing dimmed, so the page is seen changing) and `tokens`: the whole panel is
  drawn in the theme the sitting began with (`themeStyle(session.saved)`), so a draft with unreadable text does not make its own editor
  unreadable. That takes more than the inline tokens: a `var()`-built property is substituted where it is declared and inherited as the
  result, so `kerf-tokens.css` and the shadcn block of `layout.css` are declared on `:root, [data-theme-scope]` (the `Modal` sets the
  attribute when it has `tokens`) and the scope re-states `font` / `color`, else the borders, radii, shadows, washes and `--type-*`
  would come from the draft (a red border after `border-base`, Inter after the typeface).
  **Docked, not floating** (`theme-dock.ts`): from a 1280 px window up the editor is a 480 px strip and the app shell is made narrower by it
  (`--shell-right` on the root, set by the editor, read by `+page.svelte`'s `inset`), so the Inspector, the Agent panel and the title bar's
  right-hand buttons stay on screen; the dock relayouts through the workspace's own resize path (`#watchResize`: it flushes what was pending,
  ignores the layout events the resize causes and retakes the reference), which writes nothing and restores the same shares afterwards; below
  1280 px it overlays the page. A built-in cannot be changed, so *Customize…* opens a copy that joins the library, and is used, only when saved. The draft
  is applied as it is edited and written nowhere until Save; Cancel and Escape put back what was there, after asking when `dirty`
  (`CONFIRM.discardThemeEdits`); a copy of a built-in is kept, added and used only if it changed (an untouched one says "Nothing to save"
  and adds nothing). Undo / redo is the page's own keys (`edit.undo` / `edit.redo` through `settings.actionFor`, left to the
  field while a text field has focus) over a bounded stack whose steps are coalesced by kind (`change(s, next, key)`: a colour drag or
  a typed name is one step, `endEdit` on `change` ends it); `resetColor` / `resetShape` put a value back to the `base` preset
  (`colorDefault`), `revertAll` to the sitting's start. Colours are eight plain-named groups (`COLOR_GROUPS`: Surfaces, Text, Accent, Agent,
  States, Edges and depth, Timeline and clips, Review diff), each row a swatch, a hex field (`parseTypedHex` takes `#abc` and no hash;
  a full colour applies as the sixth digit lands), the reset and — from `findings(colors)` in `theme-contrast.ts`, the guard's own pairs,
  tints and composites — the worst pair it is part of that the theme does not meet; a summary lists the pairs and jumps to the row.
  Contrast is a warning, never a block; High contrast's 7:1, edge and border-weight checks stay in the test. The scheme chip says so when
  the panels' luminance disagrees (`suggestScheme`): scheme sets what the browser draws itself (scrollbars, form controls, toasts).
  **Files**: the export is `themeFields` (name, version, scheme, base, colours, shape — never an id) as `version: 1` JSON, so a 0.31 file
  imports and a new file imports there; `readThemeFile` caps the text at 256 K characters before `JSON.parse`, parses with `parseTheme`
  and says what is wrong in a sentence (`themeProblem`); an import is added under a free name, used, and *not* upgraded
  (`upgradeStoredTheme` is for what settings read back). The desktop path is `read_text_file` / `write_text_file` (`.json`, 1 MiB); the
  harness reads an `<input type=file>` and downloads. **Startup**: the desktop window stays hidden until the theme is applied and its
  faces loaded (`revealWindow`), so a user of Light or a system-follow dark never sees Kerf Dark first; `app.html` and `popout.html` keep
  painting Kerf Dark for the browser harness and the instant before a detached window is mirrored. The window's own title bar stays the
  OS's: `setTheme` would also change the webview's `prefers-color-scheme`, which system-follow reads.
  `layout.css` is also the `tailwind.css` in `components.json`. Run
  `bunx shadcn-svelte add <name>` to add primitives.

The editor UI is implemented from the **Kerf design system** (claude.ai/design): an
editor-grade workspace under `src/lib/components/editor/` — bespoke atoms (`Btn`,
`IconBtn`, `Badge`, `Icon`, `KerfMark`) plus `TitleBar` (which holds the **menu bar**)
and `StatusBar` as fixed chrome around a **dockable workspace** (`Workspace.svelte`, composed by
`routes/+page.svelte`). The workspace is `dockview` (the vanilla package; its
`--dv-*` variables are mapped onto Kerf tokens in `styles/dockview-kerf.css` so
it follows the theme) hosting eleven panels — `LibraryPanel`, `Preview`, `Timeline`,
`Inspector`, `AgentPanel`, `DeliverPanel`, `Mixer`, `SoundFx`, `Scopes`, `DopeSheet` (*Keyframes*), `ProxyQueue` — each a Svelte component
`mount`ed into a dockview content element, so every panel is resizable by its
sash, movable by its tab (drop zones on any group edge, or tabbed into a group)
and closable; the **Window** menu reopens one (the library left of the
preview, the deliver panel, the mixer, the Sound FX panel and the proxy queue right of it while the preview is open; every other
panel, and every one with the preview closed, **where the workspace's preset puts it** (Edit's, for one the user saved) — `openingSpot`, the first place `insertPanel`
would look, relaxed to cut a cell either way because dockview splits one along either axis: with its tab mates, along the edge of the dock for the
timeline, else beside the panel it sat next to, taking the share the preset gives it while the row's other groups keep their proportions (a tab goes at the index the preset has it, `position.index`: the
inspector before the agent); only a
panel the preset has no place for goes beside the active group) or resets the workspace. **Workspaces** — Edit / Color / Audio / Motion / Deliver, and any the user saved (below),
toggle buttons in the **title bar** (`WorkspaceTabs`, the centre of a three-column
grid so they stay on the centre line; `aria-pressed`, since there is no tabpanel
to point a tablist at; a pointer click blurs the button, because a focused button
swallows Space and the transport shortcut would stop working) — are full dockview
presets. `src/lib/layout.ts` is
the pure, bun-tested side: the panel registry (titles, minimum sizes — the
Inspector's px-tuned controls need ~250), `PRESET_LAYOUTS` (each a row of panels
over a **full-width timeline** — the cut is what an editor looks at most, and a
timeline squeezed between two side panels showed thirty seconds of it; the agent
is a tab beside the inspector, or the deliver panel, in every one, so a proposal
that lands has somewhere to appear) and `sanitizeLayout`, which turns a stored
layout into one that can be trusted (known panel ids, each shown once,
titles/minimums re-taken from the registry, floating groups dropped) or `null` so
the preset is used. It also **migrates** a layout saved when the media bin and
transcript were panels of their own: the first of `media` / `bin` / `transcript`
found becomes `library`, the others drop, and an emptied group or branch is
pruned (a branch left with one child collapses into it). What is stored is
**`Settings.workspaces`** (`workspaces.ts`, bun-tested; an opaque `serde_json::Value` on the Rust side, so the shape lives
in `workspaces.ts` and `types.ts` alone): `{active, layouts:
{<workspace>: <layout>}, offered: {<workspace>: [<panel>…]}, library: {tabs:
{<workspace>: <tab>}, collapsed}, custom: [{id, name}…], order: [<workspace>…]}`, parsed field by field — one bad layout costs that workspace its arrangement, not the
other four — with the old `layout` becoming Edit only when there is *no*
`workspaces` value at all (a reset Edit must not be brought back by a layout from
the old build), and the old single `library.tab` becoming the active workspace's
own. `settings.svelte.ts` holds it as the live copy and writes it through
`single-flight.ts` — **one write in flight, newest wins**, the follow-up reading
the state when it starts (a dock save, a rail click and a switch overlap, and two
racing writes could leave the older on disk; bun-tested). `workspace.svelte.ts`
is the runes singleton: `switchTo` keeps the arrangement being left, swaps the
layout and shows the library tab that workspace last had (each remembers its own;
until one is picked it is the workspace's tool: Color → Effects, Audio → Audio,
Motion → Motion (it was Titles; titles are added in their own tab, not in the Inspector), Edit and Deliver → Media; a tab the user picked
in a workspace is stored and kept, only the unpicked default moved), and **touches no project state**
— cut, selection, playhead and playback are `editor` / `ui` and survive (dockview
rebuilds the panels, so a panel's own scroll starts over). **A layout is written
only if it was rearranged**: dockview reports layout changes for a great deal
that is not one (a restore, the library folding, a click that moves the active
group, a window resize), and writing each marked every workspace merely visited
as customised and brought a just-reset one straight back. So after a restore the
singleton waits two frames for the layout to settle, takes that as the reference,
and `shouldPersistLayout` (pure, bun-tested) writes only a layout that
`sameArrangement` finds different from it — same groups, panels and order, same
*shares* of each branch within 0.4 % (a dozen-pixel nudge of a sash counts; pixel
sizes, the active group and the active tab do not) — and, with no entry yet, from
the preset. What was written becomes the new reference; Reset clears the entry
and leaves none. **A stored layout is a snapshot, so each one is stored with the
panels its preset offered when it was saved** (`offered`, written by
`withLayout`; `readWorkspaces` / `adoptPanels` bring each one up to the preset of
the running build as it is read). A panel the preset opens now that the layout was
never offered and does not hold is new to it — the mixer in Audio, and later the Sound FX panel (tabbed with the mixer, so
the picture and the full-width timeline keep their room), which a layout saved before them would otherwise never get — and `insertPanel` (`layout.ts`, pure)
puts it where the preset does, reliably and in order: tabbed with the panels it
shares a group with in the preset; else — for a panel the preset runs across the whole dock, the timeline — at the edge of the dock it was at; else in a group of its own beside the nearest
panel it sits next to there, taking the share the preset gives it out of that row
(only when the row runs the same way); else as a tab beside the preview, or with the preview closed (it is a panel like the others) beside the inspector, the deliver panel, any group that is not the library's rail or the timeline, and last any. A layout
is never reset to make room, a notice says what was added (`describeAdopted`: `Audio workspace gained the Sound FX panel`; two at once are `the Mixer and Sound FX panels`), and
the result is written back once. A panel the layout *was* offered and lacks was
closed by the user and stays closed. A layout stored before the record is taken to
have been offered `UNSTAMPED_OFFERED` (the presets of that time: all but the
mixer and the Sound FX panel); if it is only a copy of today's preset — the build that wrote every
workspace the user merely visited left one for each — or of the earlier Audio
preset (`EARLIER_PRESETS`, checked with `sameArrangement`), it is dropped and the
workspace is its preset, today's. **Reset workspace** (`workspace.reset()`,
Window menu) forgets the arrangement, its record and the library tab picked in that
workspace (not the rail's fold, which is the rail's), drops a save still on the
debounce, rebuilds the dock from the preset and **says what it did** — including
"already in its default arrangement", because a workspace that never moved looks
the same afterwards and a reset that shows nothing reads as a broken one (that was
the report: Reset on a workspace whose stored layout merely equalled its preset).
It also reports a dock that takes neither the stored layout nor the preset
(`could not arrange`), which used to be silence. **Reset all workspaces**
(`resetAll()`) does that for the five (the ones the user saved are theirs and stay, a pending write for one is flushed rather than dropped, and the dock is not rebuilt for them; the Settings dialog's *Reset all settings* does take them, with the rest). A window resize can move shares too (where a group's minimum
binds), so a `ResizeObserver` on the dock host writes what was pending, ignores
the layout events the resize causes, and retakes the reference once the window has
held still for 150 ms — otherwise the next unrelated event, a click on a tab,
would write a layout nobody arranged. After
every `fromJSON` it forces `api.layout()` at the host's real size: a layout
is built at the size it was saved at and the dock learns its real one a frame
later, and a constraint changed in that gap makes dockview re-split the whole
grid evenly. `+page.svelte` mounts the dock only once the settings are loaded so
it restores rather than rebuilds. Panels own no width: their roots are
`flex:1;min-height:0`, and a panel's minimum comes from the registry.
**Dragging a panel is a pointer drag** (`dndStrategy: 'pointer'` in `Workspace.svelte`), not the browser's own: Tauri's drag-drop handler,
kept on for dropping files, answers an in-page HTML5 drag with `DROPEFFECT_NONE` on Windows, so WebView2 never delivered the
`dragover` / `drop` dockview's default drag needs and no panel could be moved in the packaged app at all (the Preview, which is
what was noticed, was no different from the others: in Chromium, which the browser harness is, every move was accepted). The Windows
condition was reproduced once, by hand, in Playwright: `dragenter` / `dragover` / `drop` swallowed in the capture phase before dockview hears
them (`stopImmediatePropagation`, `dropEffect = 'none'`) leaves the default HTML5 drag dead and the pointer one working; there is no such fixture in
`src` (a harness switch would be one more thing to keep true), so that is the check to repeat after touching the dock's options. A pointer drag
has no native Escape or lifetime, so `dock-drag.ts` (bun-tested) does what the browser's drag did, in the editor's terms: Escape and a blur of the
window the drag began in become a `pointercancel` of the pointer that holds it, which dockview ends without a drop; `abandon()` does the same and
is called **before the dock is rebuilt** (`workspace.attach`'s `beforeRebuild`, from `#restore` and `#restoreNow`: a switch, a reset, a delete of the
one on show, a settings reset) and when a window opens or closes — a drop after a rebuild would land on a panel of the *new* arrangement, whose
ids are the preset's, and be written as the user's. `onlyPrimaryDrags` keeps a press of any other button on a tab, the strip beside the tabs or
a group's header from dockview (its pointer source never looks at `event.button`: a right-click that only opens the tab's menu moved the panel);
it is installed on the editor window and on each window a panel is moved to (`PopoutHooks.window`). A drag between windows is a native one and does
not exist in this mode: a panel goes to a window of its own, and back, from its tab's menu.
**Floating groups stay off** (`disableFloatingGroups: true`; `sanitizeLayout` still drops them). Tried in the harness: Shift+drag floats a group
(a 300 px window over the dock), and it moves and sits where it is put, but a floating *Preview* over another panel is wrong under the GPU
preview's `window` technique — the native surface is seen **through** a transparent hole in the page, so everything behind the frame has to be
transparent, and behind a floating group is another panel's opaque background (`frameCovered` samples what is above the frame, not what is
behind it) — which cannot be checked without a surface; the stored layout, `sameArrangement`, `insertPanel` / `openingSpot` and `detachBlocked` know
no floating groups; and nothing offers it (the tab menu has no Float entry, Shift+drag is undiscoverable). Free docking and the windows of
*Move to new window* already put a panel anywhere; floating groups come back when the surface can be seen to work under them and a layout
can hold them (`dock-drag.test.ts` holds the option off).
**Workspaces the user saves.** A workspace is named by a *key*: one of the five ids, or the id of a saved one (`w-` and eight letters / digits,
`newWorkspaceKey`; the reader accepts only that shape, so no entry can stand in for a built-in one). `custom: [{id, name}]` holds the saved ones (at most
`MAX_CUSTOM_WORKSPACES` = 5, names at most `MAX_WORKSPACE_NAME` = 18 characters, tidied by `tidyName` — control characters become spaces, zero-width characters, joiners, the
byte-order mark and the bidi marks / embeddings / overrides / isolates go (`INVISIBLE`), so a name of only those is empty and one differing from another only by them is that
other — unique case-insensitively against *every* workspace, the built-in ones too: `checkName` on input, `readCustom` on read, where a clashing stored name is
**renamed** (`Review 2`, the base cut to fit the number, deterministic and settling: reading the result changes nothing) rather than the workspace dropped, and `changed` says
so), `order` is the buttons' order, every workspace once (what it leaves out is appended in default order, so a later build's
sixth built-in has a button), and a saved workspace's layout is `layouts[<id>]`. It has **no preset to follow**: no `offered`, no
adoption of a new panel (`withLayout` stamps `offered` for a built-in key only), and when its layout is unreadable it keeps its name and opens as **Edit's
preset** (`presetKey`, `layoutFor`) — one bad entry costs only itself; an entry with no id of ours or no name is dropped, a name too long is cut, and either
makes `readWorkspaces` say `changed` so the tidy value is written back. A value from before this (no `custom`, no `order`) reads as it did, `changed` false. The
pure operations — `addWorkspace`, `renameWorkspace`, `removeWorkspace` (the one on show gives way to the button before it, else after), `moveWorkspace`
(`to` is the place it ends up in), `stepWorkspace` — are bun-tested; `settings.svelte.ts` writes each through `singleFlight`, and `workspace.svelte.ts` does
the dock side: `saveAs(name)` flushes the workspace being left, stores `api.toJSON()` and **does not rebuild the dock** (it already is that arrangement; the
reference becomes it), `remove` drops the pending write of the workspace it deletes and builds the neighbour, `reset()` on a saved workspace says it has no default
(Window > Reset is greyed with the reason), `step(±1)` walks the buttons. `WorkspaceTabs.svelte` carries them: a **+** at the end, a menu on each button
(right-click or the menu key: Rename… / Delete… for a saved one, Reset to its default for a built-in one, Save as a new workspace…, Move left / right — the keyboard way to
reorder), and a **pointer drag** to reorder (`tab-reorder.ts`: `dropIndex`, `markerX`, a 5 px threshold; the click that ends a drag is not a choice; Escape, `pointercancel` and
a window blur abandon it; never the browser's drag, see *Dragging a panel* above). **The title bar at every width down to 960 px.** The bar is a grid `minmax(84px,1fr) auto minmax(380px,1fr)` (`LEFT_MIN_PX` / `RIGHT_MIN_PX` in `TitleBar.svelte`): the
sides keep what they need — the left the logo and the collapsed "Menu" button, the right the project's name (about 70 px, then an ellipsis) with its badge, Export, the gear, the
bell and the version — and the strip of workspace buttons is the `auto` track between them, so it is centred while both sides have more than that and sits off centre
when they have not (the old equal sides left the right 294 px at 960 and the project name 30). The five built-in buttons and the **+** need 328 px and fit at 960 with
nothing scrolling; saved ones beyond the room scroll **inside** the strip (`data-workspace-scroll`, not the border box): the **+** is outside the scrolling part and stays put,
the wheel scrolls it, the one on show is kept in view, an end that has more fades (`fadeMask`: a mask in `--surface-app`, so only its alpha is read; `fadeOf`
with a pixel of slack), a drag near an edge scrolls it (`edgeNudge`), and the buttons' spans, the pointer and the marker are all in the **content's** coordinates
(`contentX`: the strip's left less its `scrollLeft`), so the marker is on the boundary it will drop at however far it has scrolled. A name is drawn at most 132 px wide and ends in an
ellipsis (the browser cuts between grapheme clusters, never through a glyph; the tooltip has all of it), on a span inside the button so the button's own marker is not clipped.
Checked with 0, 3 and 5 saved workspaces at 960, 1100, 1366 and 1920 px in both themes; the numbers (strip `scrollWidth` / `clientWidth`, the name's width) and the
contact sheets are what a change to the bar is held to. `WorkspaceNameDialog` (a `Modal`, `workspace.naming` says which) names or
renames, saying what is wrong before it is asked; Delete asks (`deleteWorkspaceCopy`). The registry gained `workspace.next` / `workspace.previous`,
`window.saveWorkspace`, `window.renameWorkspace`, `window.deleteWorkspace`, all unbound; View › Workspace lists the saved ones (a `workspace` menu command) and the two steps, Window
holds the other three.
The **library** (`LibraryPanel.svelte`) replaces the old Media | Transcript tab
group with an icon **rail** (36 px icons in a 40 px column, tooltips and
`aria-label`s, a roving-tabindex tablist: arrows move focus, Enter / Space / click
choose; a pointer click does not leave focus on the rail): Media (`MediaBin`, whose
decoded thumbnails live in `thumbnails.ts` rather than the component — the library
remounts it on every tab switch, unfold and workspace switch, and each remount
used to decode every asset again; it keeps answers, including "no frame", but not
a failed decode, which is retried on the next mount), Titles (`TitlesControls`), Effects (color looks +
video effects), Transitions (the grouped picker), Motion (the presets below), Audio (audio effects + the
voiceover and music entry points), Transcript (`TranscriptPanel`). **The Media tab's header is the one place for the count and the
ways in**: `MEDIA · 3` (`MEDIA · 3 of 12` under a tag filter) with the tag-filter, music, voiceover and import buttons (`importMedia`, `import-media.ts`; the import tooltip carries
`file.import`'s key from the keymap) — the bin used to stack the dock tab, `MEDIA` and `3 ASSETS`. **A bin row is
compact**: name and duration on one line, the spec in 11 px under it, then the proxy badge (`proxy queued` / `proxy 42%` / `proxy ready` / `proxy failed` / `proxy not built` / `proxy off`), one **analysis pill**
(`3 of 5 analyzed`, `analysis queued`, `analysis failed`, the kinds one per line in its tooltip with what to do: `analysisMeter`, `analysis-steps.ts`) and `in 2 clips`
(it read `×2`, which looks like a multiplier; its tooltip says "Used in 2 clips"). While a pass is on the row it says where it is (`step 1 of 4 · detecting silence 35%`)
with **no Stop** — a row is for picking and dragging; Stop is the status bar's and the Inspector's. **A state is a round pill with a mark** (spinner, clock, check, alert, ring; `bin-status.ts`),
**an attribute — 360, voiceover, still, `in 2 clips` — is a square, neutral label with none**: a running proxy used to look like the amber `360` badge. The row is a size container (`container: binrow`):
**under 240 px of content** — the default library at 1366×768 — the two state pills are one (`mergedStatus`: the neediest, a count of the rest — `proxy 42% +1` — or `ready` when both are at rest) and the
use count is a film mark and a number, so the row keeps to the height it had (one line of state; ±1 px at 230 px, equal at 280 and 360). **Background work is amber (`--kerf-*`), Kerf's own; cyan is the agent's**:
a building proxy and a running analysis used to be cyan, the colour of the agent's chip and task cards (the Preview's analysis chip, the proxy queue's building row and the clip header's
pill are amber too, and the chip names the file being analyzed — `music.mp3 · step 1 of 3 · …` — where it used to sit unattributed beside the clip under the playhead; the contrast guard
holds the amber / red / green work lines to 4.5:1 on the bin row, the strip, the card's block and the selected row, and `surface-inset` is under the tints now). A kind the file cannot give — scenes of a song, speech of silent footage, anything of a still — is not
drawn (`applicable` / `chipsFor`) unless it ran, is running or failed; the Inspector's header keeps the five tags, minus those.
The row is a `role=button` with `aria-pressed`, takes Enter *and* Space, and its facts moved to the Inspector (below), so the
right-click menu is the actions. The **tile grid** of the Effects and Audio tabs is `minmax(96px, 1fr)` `Tile`s (one line, an ellipsis
and the tooltip when a name is longer — "Compressor" ran into its border at 76 px); the **Titles** controls are a 2-column grid of
equal `Btn sm` (`+ Title` / `+ Lower third` / `+ Caption` / `+ Text`; `Generate captions` or `Regenerate captions` with a trash icon for Clear (the two caption buttons share a row that stacks when the panel is narrow),
`Import`, `Write a voiceover…`) under `ADD TEXT` and `CAPTIONS` overlines, the two caption looks being the only chips.
`Reset` is a ghost `Btn` on the heading line of Color looks, never a chip among the looks. The Transcript marks the playhead's line with a
2 px accent bar and lights a line under the pointer, and its empty states are `EmptyState`s with `ProgressBar`s. Transitions act on the
selected clip; Effects and Audio act on **every selected clip they fit, as one revision** (pictures for a look or a video effect,
clips that play sound of their own for an audio effect; see **Looks on a selection** below); all say why they are off when nothing
fits; they own no
value (a look is a `Color`, an effect an entry in the clip's chain), so the
Inspector stays where you tune — the presets are `effect-presets.ts`, shared with
its pickers. Titles (`TitlesControls`, over `title-actions.ts`) is the one panel of
title controls; the caption look it shares with the lane's menu is `ui.captionStyle`.
**One place per action.** The Inspector is about the selection and creates nothing:
the Library adds (titles, looks, effects, transitions, audio), the timeline places and
trims, the Inspector tunes what is selected (its Color section heads with *Copy look* / *Paste look*, the clip menu's two: carrying a
look the clip already has is tuning, not adding — it offers none of the library's looks), and the menu bar (entries from the keymap
registry, so each carries the user's key) keeps the common adds reachable when the library is
folded or closed — *Edit › Add title at playhead* (`title.add`, ⌘T / Ctrl+T, also the
titles lane's +), *Generate captions* (`title.generateCaptions`, also the lane's
right-click, with *Clear captions*) and *File › Import captions…*; animated titles are also the
lane's right-click. The styled titles (lower third, caption, text), the caption look and the
templates are the Titles tab's alone (the rail and *Window › Library* bring it back). The Inspector used to
carry the whole Titles controls as a *Titles lane* section under every selection, the
look chips in its Color section and *Add text overlay / Generate captions* in its
right-click; each duplicated the Titles tab, the Effects tab or the lane and is gone
(`panels-polish.test.ts` holds it). Context menus stay: they are the selection's own
actions where the pointer is. Clicking the
active icon **folds** the content to the rail (`library.collapsed`, persisted and
shared by every workspace — the rail is a tool, not part of an arrangement) and
the panel gives its width back: the registry minimum is the rail's 40 px, an open
library raises its group's to 240 and a folded one pins min = max = 40 through
`group.api.setConstraints` — a group's explicit constraints win over its active
panel's minimum, which is set when the panel is created, and the *panel*-level
`setConstraints` has no listener on a dockview panel and does nothing — hides the
group's tab strip, and hands the width it frees or takes to the group beside it
(dockview would give it to the last group in the row). Folding from the header's
chevron by keyboard moves focus to the rail's active tab, since the chevron
unmounts with the content. A library sharing a group with another panel cannot
fold — it has no width of its own to give back.
**Detached panels** (`popout.svelte.ts` over dockview's popout groups; the backend half is
`popout.rs`, see kerf-app). Any panel can go into a window of its own for a second screen:
**Window › Panel windows** (a tick per panel, in a window while ticked; *Return all panels to the
editor window*, `window.dockAll`) or the tab's right-click menu (*Move to new window* / *Return to the
editor window*, dockview's `getTabContextMenuItems`). **The editor window says where they went**: a panel that left the dock is not
simply missing from it — the status bar names it (`detachedNote`, pure in `popouts.ts`: `Inspector in its own window`, two by name,
more counted; `popout.count` says how many windows, so two panels tabbed in one are *in a window of their own*), a press raises its
window (`popout.revealAll`) and **Return** / **Return all** gives it back (`dockBack` / `dockAll`): a pointer click lets go of the button,
and from the keyboard focus follows the panel back to its tab once it is in the dock (`popout.focusWhenBack`), not to the page — only while
focus is still on the page's body or that button, so a field the user went to meanwhile keeps it.
The editor window keeps at least one panel
(`detachBlocked`, pure; the menu entry is greyed out with its reason). A window that failed to open
gives its label up (`#failed`), unless dockview refused the URL before the backend saw it. Every open goes through `PopoutState.#open`, which **announces** the window
(`popoutExpect`) and hands the label it gets to the window that opens (`LabelBook`, a FIFO: `window.open`
carries nothing to say which announcement it is for, so opens are serialised and the backend hands them
out in order); closing a window is dockview's own (it re-docks the panels where they came from) and
the *Return* entries just close the window. What it gives a window beyond dockview's: the live theme
(`mirrorRoot` copies `<html>`'s class and inline custom properties from a MutationObserver, otherwise a
window shows the stylesheet's defaults whatever the theme), a title (`Library — Kerf`), a slider-fill
observer of its own, **`inert` while a modal is open**, the shortcut handler (`windows.listen`) and the CSP-violation logger (`watchCspViolations`: its document is its own, so the editor window's listener never hears it).
**The rule for panel code: `window` and `document` are the editor window's, and an event that happens in a
detached window is dispatched there and never reaches a listener on this one.** So `windows.svelte.ts`
(the registry; `version` moves when a window opens or closes or a panel moves) and `realm.ts` (pure:
`windowOf(el)`, `documentOf(el)`, `resizeObserverFor` / `intersectionObserverFor` — an observer made by the
editor window's constructor reports a detached window's element **not intersecting for good**) are how a
panel asks which window it is in; `window-events.ts`'s `onWindow({ pointermove, … })` is
`<svelte:window on…>` as an attachment that follows the element (a `capture` suffix is the capture phase);
`windows.listen` is for what is the app's (shortcuts, the click that dismisses a menu), heard in every
window. `beginDrag` listens on the window of its element. **Svelte registers delegated handlers
(`click`, …) on its own mount root**, so anything drawn outside a panel's root in a detached window needs
a root of its own there: the context menu is one `ContextMenu` per window (`contextMenu.win` is where
it was opened; mounted by `Workspace.svelte`'s `window` hook). The transport clock draws frames from
`windows.requestFrame` — the editor window's when it is showing, else a detached window that is (a
hidden window pauses its frames) — and reads `performance.now()` itself because a frame's timestamp
counts from its own window's start. **The choice is not final**: the registry owns the handle and a
frame waiting in a window that then hides or closes is asked for again where one shows — on each
window's `visibilitychange`, when a window is added or removed, and by one lazy 250 ms watchdog for a
platform that says nothing (a frame that outlives two ticks) — so the clock and the meters do not
freeze while the picture plays on the other screen. The library cannot fold while it has a window to itself. **Layouts
keep their windows**: `sanitizeLayout` reads dockview's `popoutGroups` (a window of one group or a
nested layout) through the same walk as the grid, so a panel is still shown once; the page is always
the popout page; a place that is not numbers is the platform's choice; the group a popped-out group
leaves behind in the grid — empty and hidden, holding the place its panels return to — is kept only while
a window points at it; `sameArrangement` counts each window's panels and place (12 px of slack for the
title bars a platform adds), so a window the user moved is written and one the platform nudged is not.
Restoring a workspace with windows **announces them first** (`announce`, in order — dockview restores
each from a timer) and then builds the dock; saving waits until `popoutRestorationPromise` (8 s at most)
so the windows opening are not taken for a rearrangement, and `settle` forgets any announcement nobody
took. Each workspace has its own windows: a switch closes one set and opens the other.
**The Preview panel in a window of its own** measures from there: the transport bar's width
(`transport-bar.ts`) is read with the panel's window (`windowOf`, its `requestAnimationFrame` and
`resize`, an observer of its own realm, read again on `windows.version`). The GPU preview's surface and
bounds belong to the editor window, so a Preview in a popout is routed to the JPEG (`routePreview`'s
`detached` input, `describeWhy`: "the panel is in a window of its own"), the bounds observers stand down
and the surface is hidden by the cleanup that reports the panel gone; docking it back resumes them.
**The chrome is a title bar over the dock, and the menu bar is in it.** There is no
toolbar row and no rule between the title bar and the dock: the dock starts where
the bar ends. The window keeps its native decorations (`tauri.conf.json` sets none
of its own, so the OS caption buttons are above Kerf's `TitleBar`, which is a row of
content — `-webkit-app-region` marks it draggable and every control `no-drag`);
custom window decorations, which would put the menus in the caption bar like VS Code,
are a possible follow-up and not this change. `TitleBar` is three cells (so the
workspace tabs stay on the centre line): the logo and the **menu bar** on the left;
the workspaces in the middle; the project's name with its Saved / Unsaved badge, an
**Export** button (a primary `Btn`, `file.export`'s key in its tooltip: the app's goal had no button outside the Deliver
workspace; off, with the reason as its tooltip, while the cut has no clips — `exportButtonState`, and `aria-disabled` rather than `disabled` so it stays focusable and the keyboard reaches the reason; File › Export… is greyed with the same reason and Ctrl+E answers it in a toast; while a render runs the button shows `42%` with a spinner, reopens the dialog and is on), the settings gear, the
notification bell and the version chip on the right. A pending agent proposal adds a cyan **Review 4 changes** chip
left of Export (`proposalIndicator`, `agent-status.ts`; it is its icon and count in a right cell narrower than 560 px — `reviewChipText`, 1366×768 has 513 — so the project's name keeps its room) that raises the Agent panel, and a count on the Agent dock tab
(`Workspace.svelte` sets `data-pending` on the tab's label, `dockview-kerf.css` draws it; the tab's `aria-label` becomes `Agent, 4 changes to review`: `agentTabLabel`) — in
Audio and Deliver the agent is only a tab, and a proposal there was invisible. The bell's badge sits off the corner with a
ring in the bar's colour, and a red one carries a warning triangle before the count so it is not colour alone (a mono `!` read as a `1`). The version chip
still turns amber when an update is waiting, which is why it stayed out of Help; Help also
has *Check for updates…*. The OS window's title is `• interview.kerf — Kerf` (`window-title.ts`; the dot leads while there is
unsaved work), set through `setWindowTitle` and the `core:window:allow-set-title` capability. The project's path moved to the status bar. **The menus**
(`MenuBar.svelte` over the pure, bun-tested `menus.ts`): *File* (New, Open…, Save…,
Import media…, Import captions…, Compose music…, Export…, Save cover frame…, an **Export as** submenu — Export captions…,
Export OTIO…, Export EDL…, Export markers as CSV…, Export YouTube chapters…, the last two off until
there is a marker (`MenuState.hasMarkers`) —, Settings, Quit — Save is
"as…" once the project has a file, since a saved project is its own SQLite file and
`save_project_as` is the only save there is), *Edit* (**Undo <edit>** / **Redo <edit>**, named from
the history's labels — `MenuState.undoLabel` / `redoLabel`, `undo-feedback.ts` — and **Show edit history**, which brings the Agent
panel forward and scrolls its History section into view (`showHistory`, `menu-commands.ts`; it finds the section by a
`data-history` hook the panel may put on it, else by the heading's text, so `AgentPanel.svelte` is untouched and whoever moves the history
keeps the hook), Cut / Copy / Paste / Duplicate, **Split at playhead**, **Add edit to all tracks**, Delete / Ripple delete, **Range**
(a submenu: **Lift** / **Extract the marked range**, off with "Set an in point and an out point first", and **Ripple delete gap**: the
menu with every one of them was 712 px and scrolled under ~750 px; `menus.test.ts` models its height and holds it to 1366×700 and
1280×720), Select all, **Select**,
**Tool**, **Clip** and **Roll, slip, slide** submenus — the five tools as radios, trim / ripple trim / detach / link, and the
one-frame roll / slip / slide keys — **Add title at playhead** and **Generate captions** (off until the cut has a clip),
Ripple mode and Snapping as ticks, Customize keyboard shortcuts…), *View* (zoom, **Focus the timeline**, **Track height**, Overview strip, Safe-area guides,
**Project frame** and **Project frame rate**, **Workspace**), *Window* (every panel as a tick, Reset <workspace>
workspace, Reset all workspaces — which asks first when any arrangement is stored),
*Playback* (Play / pause, Go to start / end, Go to timecode, back and forward a frame and a second,
Shuttle J / K / L, Set / Clear in and out, markers — the transport lives in the Preview
panel and a panel can be closed, so the whole of it is here as registry actions with
their bindings), *Help* (Keyboard shortcuts… — the cheat sheet —, Customize keyboard shortcuts…, Check for updates…, Release notes, Show log folder,
About). **An ellipsis promises a dialog or a picker and nothing else** — `Settings…`, `Keyboard
shortcuts…`, `Reset all workspaces…` (it asks), `Import media…`; an action's name in a sentence is
`plainLabel()` (`keymap.ts`), so the shortcut recorder says "already used by Open project", not
"Open project…." (`copy-guard.test.ts` holds both rules). A menu bar is text-first: **no entry carries
an icon** (a ragged icon column read as a rendering bug), only the check column of ticks and radios; the
key beside an entry is `Kbd` (`.k-kbd`, `accel.ts`: 11 px mono, muted, a punctuation key in a small
keycap, an arrow a size larger) — the same look as the context menus and the tooltips. **Every entry names a keymap action**
(`file.importCaptions`, `file.saveCover`, `app.quit`, `tool.snap` — default `S` —,
`view.minimap`, `view.motionPath`, `view.safeAreas`, `workspace.<id>`, `window.resetWorkspace` /
`resetAllWorkspaces`, `app.keyboard` / `checkUpdate` / `releases` / `logs` / `about`
were added, the new ones unbound by default so a build never takes a key — bar the editing keys every editor has, which come with defaults because a stored customisation still beats a new default, `resolveBindings`) and runs
the page's own `run` handler for it, so a menu and its shortcut are one piece of
code and the key printed beside the entry is `settings.shortcut(id)`, the user's. What
is one of a family and has no key (a delivery shape, a track height, a panel) is a
`MenuCommand`, run by `menu-commands.ts` (`setDeliveryPreset` is shared with the
timeline's own picker). Quit asks about unsaved work like the window's close button and
ends in the same `destroy` that guard ends with (`quitApp` in `api.ts`) — no new
capability. **Keyboard**: the ARIA menubar pattern with a roving tab stop; a click
opens a menu and, once one is open, hovering another title switches to it (the click
that finishes that hover does not close it again); ← → move along the bar and between
open menus, ↓ ↑ Home End move in a menu, → opens a submenu and ← closes it, Enter /
Space run, Esc closes one level and then leaves the bar, a letter jumps to the next
entry that starts with it (`stepFocus` / `typeahead`, pure); **Alt on its own, or F10,
focuses the bar** — F10 not when the user has bound it, neither while a field is being
typed in. Alt counts only as a tap (`alt-tap.ts`, a pure state machine, bun-tested): it
is never armed while a pointer button is held (the timeline reads Alt live as its
"leave the links alone" override on a drag, a trim or a razor cut, and an Alt pressed or
released mid-drag must not take focus — a stuck press whose release was missed is cleared by
the next move with no button down), another key, a pointer press or a wheel turn between
its down and up cancels it, and so does the window losing focus (Alt+Tab). A menu title
takes focus on a click (WKWebView does not focus a button a click lands on, and Esc
needs focus inside the bar), a pending hover timer is cleared when the pointer moves to
another title, and a chord that closes a menu gives focus back to where it was before the
bar took it. Menus are
`menu` panels of `menuitem` / `menuitemcheckbox` / `menuitemradio` entries
(`aria-checked`, `aria-haspopup`, `aria-expanded`, `aria-disabled` with the reason as the
title); a disabled entry still takes focus. Panels are `fixed`, placed from the rect of what
opened them and kept inside the window (a submenu flips to its parent's other side and,
failing that, slides in over it; a menu taller than the room scrolls — nested submenus are
not positioned inside a scrolling panel, which would clip them). Too narrow for its six
titles the bar becomes one "Menu" button whose entries are the menus as submenus: the
test is the width of the title bar's **left cell** (`MENU_FULL_PX`, 320 — the bar and the
logo measure ~331 at their widest, and the workspace tabs and the right cluster take their
share of the window first), not the window's width, so a ~1000 px window has them in full and
the 960 px minimum collapses them. A modal closes the menus and the bar is `inert` behind it like the rest
of the page; a letter or arrow typed in a menu never reaches the page's shortcuts (the page
returns early for events from inside `[role=menubar]` / `[role=menu]`, and the bar
`preventDefault`s what it takes); a chord closes the menus and goes on to the page. The
tokens are the guarded pairs (`text-secondary` on `surface-app`, `text-primary` and
`text-muted` on `surface-raised` / `surface-hover`, `kerf-400` for the tick), so the
contrast guard covers it. **Where the old toolbar's controls went**: the transport (go to
start, play / pause, go to end, the timecode with the timeline's fps; J / K / L stay on
the keyboard) is the **Preview**'s own bar, which sheds the duration and the rate below
~380 px of its *measured* width (`transport-bar.ts`, bun-tested: an unknown or 0 width is the
full bar, and the buttons, timecode and scrub bar never go) — see **the Preview frame and its
scrub bar** below; the tools, Ripple, Snapping,
Undo / Redo and the delivery-frame picker are the **Timeline**'s toolbar (every button a `ToolbarToggle`), which wraps to a
second row rather than clip
(its "Timeline" caption is gone — the dock tab says it); New / Open / Save / Export and
Panels are the File and Window menus. `menus.test.ts` holds each of those paths, and
that no entry of the old toolbar lost its place.
The **Deliver panel** (`DeliverPanel.svelte`) is where the project's frame is set and where the cut is going, top to
bottom: *This cut* (length as the exact timecode with the platform-check `m:ss` beside it, clips), **Project frame**, *Shapes to write*,
the platform check, *Recent exports* (when the session has any: the newest alone, the earlier ones in a folded *Earlier*),
*Thumbnails*, and a pinned footer that says what **Export…** will do (`Web 1080p · 1 file` and the
settings in one mono line, `export-plan.ts`: the dialog's remembered options or the frame's own preset) with the button
that opens the dialog, or the progress and Stop while one runs. **The delivery-frame model (one meaning, one home):** the
*project frame* — shape, fit, rate (`Timeline.format`, the code's `Delivery`) — is what the cut is composed in; the Preview
is it and an export renders it, so it is called **Project frame** everywhere a person reads it and is set in exactly
one place, `ProjectFrame.svelte` in this panel (Shape as a radio group of `DELIVERY_PRESETS` — *Footage* follows the
footage, then 16:9 / 9:16 / 1:1 / 4:5, and a checked **Custom** chip saying its size when an agent set a frame outside them (`frameShapes`);
under the chips the frame is always stated in words, `frameLine` —, Fit, Frame rate; all through `setDeliveryPreset` / `setDeliveryFit` /
`setDeliveryFps`, one edit each, read-only while a proposal is previewed). **One choice, one revision**: an arrow on the chips only moves focus
(`follow={false}`; Space / Enter choose) and on the Fit / Frame rate selects it is held (`select-keys.ts`: a closed native select
chooses on every arrow, so the list opens and Enter chooses once), and the shape the project already is writes nothing — no revision,
no notice, and the project's own fit is not put back to the preset's (`project-frame-commands.test.ts`). The timeline's **Frame** button (`Frame: 9:16 · 50
fps`, `Frame: Footage`, `deliveryLabel`) and View › Project frame / Project frame rate are the same three commands behind a
menu, so they *reflect* it and cannot disagree; the dialog shows it read-only (*Project frame* row) and points here. What
an export may do **besides** is not a frame: the dialog's Resolution / Fit / Frame rate override the frame *for that export
only* (their hints say so), and **Shapes to write** (`DeliverTo`, `ui.deliverShapes`) writes one file per ticked shape
*instead of* the single file at the project frame (a ticked list replaces it; nothing ticked is the single export) — the
word *deliver* is no longer used for both. The panel and the dialog share `Readiness` / `DeliverTo` / `SectionHead` — no fork:
the shape choice and the smart-crop toggle live on `ui` (`deliverShapes`, `deliverSmartCrop`) because both
places edit them (session-global, so a shape ticked in the panel is ticked when the
dialog opens), and `Readiness` re-judges on every `editor.timeline` change
(docked beside a timeline being edited, a verdict cached at tick time goes
stale), keeping the newest answer. Shapes and the platform check are for a picture, so the panel hides
them, and the button never says "Export N files", for a cut with no video clip
(`hasPicture`, the same gate the dialog uses; `shapesWritten` in `export-plan.ts` is the one rule for both). The render still goes through the full dialog
(`ui.openExport()`); hosting preset / destination / range in the panel (the dialog's body as one component in two hosts) is
the open end. **What an export left behind is kept, not toasted**: `ui.exportOutcomes` (`export-outcomes.ts`, the last five of
the session, newest first, **cleared when another project is opened** (`projectReplaced`: the panel is about this cut, and the log
still has each file's folder)) holds each export's files — path, size, length as
the probe read them back — or the reason it failed, recorded by the dialog's run whichever dialog (or none) is open when it
ends; `ExportOutcomes.svelte` draws them in the panel's *Recent exports* and in the dialog, with **Show in folder** per
file (`reveal_path` opens the folder, so it works for a file since moved). A failure's reason can be the tail of ffmpeg's own
output — a dozen lines — so it is **bounded wherever it is shown** (`reasonLines`: the first line is the heading and the toast; the rest
scrolls in a box capped at 72 px in the panel's card and 84 px in the dialog's footer strip, with a **Copy** button, and the toast's
`detail` option hands it to the log as the description). The panel's and the dialog's scrolling bodies are
`ScrollArea` (a fade and a chevron while there is more under the pinned footer, `scroll-cue.ts`).
A picture and its linked sound are **one selection**: the Inspector's "N clips selected" notice counts
link groups (`selectionUnits`, `link-ui.ts`) and a linked clip carries a quiet "Linked to A1" chip beside
its track badge instead. The `Inspector` is **mounted whether or not a clip is selected** and shows the
selection: a title, an animated title, a clip, else the library asset selected in the bin,
else an empty state that says where titles are added. Its sections are `InspectorSection`s — native `<details>`
disclosures, so they are keyboard-operable for free — each with a one-line
**summary** on the right (`1.00×`, `Cropped`, `2 keyframes`) so a collapsed
section still says what it holds; Timing and Volume are open by default in Edit,
everything else is folded (the other workspaces open the sections of their task: see *The Inspector follows the task*). It edits the selected clip —
trim, volume, fades, speed, transform, color, **curves / color wheels / LUT** (`GradeSections.svelte`, see *The grade is a control surface*; the preview shows the
grade through FFmpeg because the GPU preview refuses a graded clip), a **Blend** select under Opacity in the Transform
section (`blend-modes.ts`: `BLEND_MODES`, the core's `BlendMode` ids, labels and a hint each shown by `tip`; one
`set_blend_mode` on change, nothing written for the mode the clip has; `blendModeOf` reads an absent field as `normal`; the
harness writes `normal` as no field and refuses a clip on an audio track, `blend-modes.test.ts`; the preview of a blended clip
is the GPU's only where the plan draws it (the modes this FFmpeg's blend probe matched, a layer at its own size, opaque, upright or
turned by a quarter, in a composite matrix the probe covers: `core-render-plan.md`, `gpu.md` "Blend modes"), else FFmpeg's), **behaviours** (`BehaviorsSection.svelte`, B8b, right after Transform: **Add** opens a menu of
the five kinds (`ADD_CHOICES`: sway, breathe, spin, drift, shake, each with its starting numbers) and appends one at those numbers
(a shake with a random seed); **Bake** turns them into keys at the delivery rate, and a refusal (nothing to bake, a clip too long for
its keys) is shown in the section as an alert, not toasted; one group per behaviour, named "Sway" / "Sway 2" (`rowName`), with an
x to remove it, `SliderRow`s for its numbers (`behavior-ui.ts` `behaviorFields`: the slider travel is the useful stretch and a typed
entry goes on to the core's limit — 180° of sway, 30 Hz, 90 % of breath, 10 turns a second, 5 frames a second, 25 % of shake — in
units a person has: °/s for a spin, %/s of the frame for a drift) and **Phase**, plus a seed field and a "another shake" button on a
shake. The section's summary names them in order (`behaviorsSummary`: "Sway · Shake", "Sway ×2", "None"). Every write replaces the clip's
**whole list** with one `set_behaviors` edit, read from the timeline as it is when the gesture *ends* with only that row's number
changed (so a slider released after the selection moved still lands on its clip); a slider is one edit on release and Escape,
pointercancel and blur abandon it (`SliderRow`); the seed field commits on Enter / blur and Escape puts it back. A clip carries at most
8; Add is off at the limit. The preview shows the clip through FFmpeg (the GPU preview refuses a behaviour), so it moves),
**stabilize** (`StabilizeSection.svelte`, offered for
moving footage on a video track only, `stabilize.ts`'s `canStabilize`: a switch, a strength `SliderRow`, an automatic-zoom
switch and a zoom slider when it is off, each one `set_clip_stabilize`; a status badge and line from
`clip_stabilization_status` and `stabilize-progress`; the panel starts `analyze_clip_stabilization` itself for a clip whose
status is `missing`, once per clip, setting and window — never one the user stopped (`noteStopped`, until Analyze is pressed
again) — and offers Analyze after a failure and Stop while it runs; the export dialog says how many stabilized clips will export
as shot (`unsteadyNote` over `clip_stabilization_status`) without refusing the export; the harness
keeps the backend's refusals and reads `missing` until its stand-in analysis lands), **transition** (a grouped picker
over `src/lib/transitions.ts` — fade / slide / push, then a direction, because
that is the order the choice is actually made and a flat list of eleven names
hides it; its bun test pins the ids against `TransitionKind::ALL`), plus **video / audio
effect chains** (add / tune / remove), **keyframe animation** (the Transform panel
auto-keyframes at the playhead and shows the sampled pose; each key but the last has an
**easing** picker in the Animation section — linear, ease in-out / out / in, hold and three
own bezier presets, `EASING_CHOICES` — which writes `set_keyframe_easing`; **colour and volume
animate from the same panel**: a ◇ beside each colour number and the volume keys it at the playhead at
the value it has there (◆ when a key sits there, and clicking it takes the key out; the last one makes
the number static), and once a number is keyed its slider shows the curve at the playhead and an edit
writes a key there — `setCol` / `setGain` / `keyAtPlayhead` over `set_property_keyframes` with the
mirror's `upsertKey`, so a drag is one edit (every number row is a `SliderRow`, below). The Transform sliders do the same for numbers keyed on
their own, and so do the **mask's** five numbers (`maskAt`, `setMaskNumber`: a key at the playhead while keyed, else the
static mask; a live drag of a keyed one is not drafted, `maskDraft` returns null as `colorDraft` does). The Framing section's
**Crop motion** rows (Zoom, Pan X, Pan Y — the animated crop, a window of the picture inside the static edges above) have no
static value: an edit there is always a key at the playhead (`setCropNumber`), and the group's *Clear* takes every crop key out
in one edit (*Reset crop* is the static edges'); the section's summary names both (`Cropped · Crop motion`); the Animation list is still the legacy bundle's. **The dope sheet** (`DopeSheet.svelte`, panel id
`keyframes`, titled *Keyframes*; in the Motion preset between the preview and the inspector, `EARLIER_PRESETS.motion`
is the arrangement before it) shows the selected clip: one row per keyed number (`dopeRows`, the resolver's keys, so a
bundle-driven transform number has a row too), its keys as diamonds on one axis over the clip's span (and past it, shaded,
when a key lies beyond the end), labelled in the cut's time with the timeline ruler's steps (`rulerGrid` / `tickLabel`);
a diamond is round when its segment is eased and square when it holds. Click selects a key and seeks to it (exactly),
Shift / Ctrl add or toggle, a drag on empty lane space is a marquee, the ruler seeks and scrubs (Escape puts the playhead
back). Dragging a key retimes the selection across rows: the grabbed key lands on a magnet within 6 px (the playhead, the
clip's ends, a key that is not moving, `dragMagnets` / `snapShift`) or else on a frame of the cut's grid (not the clip's,
which is off it when the clip starts between frames), and nothing goes before 0; **Alt at
the release** (the ghost follows Alt live) leaves the originals and drops copies; a key landed on gives way. While the
panel has focus the editor's own Copy / Cut / Paste / Delete / Select all bindings (`settings.actionFor`, so a rebound
key follows; `dopeKey` routes them, a held key repeating only where the registry allows) copy the selected keys (spacing
kept, the clipboard outlives the panel and works on another clip), cut them, paste them with the earliest at the
playhead, delete them (a row left empty is static) and select every key, and ripple delete / duplicate / split are
swallowed rather than reaching the clip behind the panel; Escape clears the selection. **The panel's words, its way in and its keyboard** (UI-J). The status
is in the corner above the row labels (`sheetStatus`: *3 selected*, else *6 numbers*), not in the bar, which holds only the *Keys* / *Graph*
chips, *Easing* and copy / paste / delete, so nothing is truncated at the 300 px minimum (the bar's "5 a…" and "No key…" were the first
thing the row lost). Row labels are the Inspector's (`property-labels.ts`: `PROPERTY_NAMES`, with the section said where the label alone
would not: *Mask · Width*, *Crop · Pan X*, *Volume*); `property-labels.test.ts` reads `Inspector.svelte` and fails when a row there is
called something else (the Inspector still spells its labels inline: it can import the table). The stretch's *Scale X* / *Scale Y*
(`scale_x` / `scale_y`, GAP-2) are in the table, the Keyframes panel lists them (the engine keys and draws them) and the Inspector has
their rows (below; the test no longer skips `STRETCH_PROPERTIES`). The Inspector **admits the stretch**: `transformKeyRows` counts the stretch's keys with the five's (a
moment held by a stretch key alone is a transform key, as `set_keyframe_easing` / `clear_keyframes` have it), so a clip keyed only
there reads its keyframes, its rows carry the stretch (`stretch`, drawn `· stretch 1.5 × 1`) and *Clear keyframes* is offered; the
Transform summary says it (`transformSummary`: `100% · 0° · stretched 1.5 × 1`, `· stretched` for one that moves); and the Transform section of every
picture clip has ONE line at the top, above its rows, with a More (`aria-expanded`; how the stretch is drawn and dragged in the Preview): a static
or keyed stretch says so (`stretchNote`: `Stretch 1.5 × 1`, `Stretch 1 × 1.3 · keyed`, `Stretch keyed, changing over the clip`;
`data-stretch-note`) beside **Reset stretch**; a clip with none says how to get one (`Ctrl-drag an edge in the Preview to stretch it.`,
`data-stretch-hint`), or, under a Fill & crop frame that cuts its picture where the Preview has no edge to stretch it by yet
(`stretchStartsInRows`, the clip-only form of `stretchReach`, tested to agree with it), `Stretch it with Scale X and Scale Y.`; the More's
Fill & crop sentence shows only there, its Reset and odd-height sentences only on a stretched clip. **Reset stretch**
(`editor.resetStretch` → `stretchResetEdits`: `set_transform` with both at 1 plus `set_property_tracks` emptying both axes'
tracks, ONE `apply_edits` named *Reset stretch*; both always, not only the axes the page's copy shows keyed, so a key an edit
lands in between cannot stay behind, and an empty track is pruned). **Scale X / Scale Y are two rows of the Transform section**, right
after *Scale* (UI-STRETCH): the kit's `rangeRow` / `SliderRow` over `STRETCH_ROW` (`slider-row.ts`, `slider-row.test.ts`: Scale's own
travel 10-200 %, step 5 %, the rest tick and the double-click at 100 %, shown as a percentage, a typed entry held to 1 %-1000 %, the core's
`(0, MAX_STRETCH]` less the least a gesture leaves, `MIN_STRETCH` in `channels.ts` beside `MAX_STRETCH`, one floor for the row and the edge drag), each with the ◇ slot. An edit is `setStretch`, not `setTf`: the stretch is never in
the whole-transform bundle (its keys are tracks of their own), so `setTf`'s routing by the bundle's keys is not its way in; a keyed axis
is a key at the playhead (`keyAtPlayhead`, the row is off while the playhead is off the clip, `editWritesKey`), an unkeyed one one
`set_transform` of that number; the GPU draft (`transformDraft`) draws a static stretch and none for a keyed axis. The rows show the
pose without behaviours at the playhead (`baseTransformAt`, a stretch of 1 as 100 %) and, like their neighbours, act on the highlighted
clip when several are selected (the selection notice says so); a double-click puts one axis back to 100 % (a key at the playhead when it
is keyed), *Reset stretch* takes both and their keys. *Reset transform* (the
Inspector's context menu) is one `set_transform` of `DEFAULT_TRANSFORM`, which is `Transform::default()` with `scale_x` /
`scale_y` at 1, so it clears a static stretch; like the other numbers it leaves keys alone. The harness's `setTransform` /
`setTransformAt` check a patch as `TransformPatch::check_values` does (the stretch's `(0, 10]` included, and the crop) and leave a
stretch of 1 out of the stored transform as the backend's JSON does (`storedTransform`). The panels list a clip's
numbers in `PANEL_ORDER` (`property-labels.ts`: kerf-core's order with the stretch right after *Scale*, which it multiplies; the dope
sheet's rows, selections, paste and focus walk it, `clipProperties` returns it). It is display only: `PROPERTIES` stays the mirror of
`Property::ALL`, which the core sorts a clip's tracks by on write and lists the diff in, and the harness's `pruneChannels` with it. The
harness's `setKeyframeEasing` without a property shapes the stretch's keys at that moment as `set_keyframe_easing` does (a moment held by a
stretch key alone is a transform key). A clip with nothing animated offers an
action that works from where the playhead is: *Key the pose here* (the Animation section's own `addKeyframe`: scale, position, rotation and
opacity together) when the playhead is on the clip, *Go to the clip* when it is not, *Paste keys* when the clipboard holds some; nothing is
keyed while the playhead is off the clip: the button, the toolbar and key-menu pastes and the key press all refuse (`keyRefusal`, the
Inspector's rule). Keys are reached from the keyboard: Tab walks them, Up / Down jump to the nearest key of the next row (`neighbourKey`),
Space selects, and the step and jump actions (`playback.stepBack` … `jumpForward`, whatever they are bound to; `nudgeOf`) move the selected
keys a frame / a second while any is selected (the focused one is selected first), else they are the editor's and step the playhead. A run of
presses is ONE retime (`extendRun` / `runShift`, drawn as its ghost), written when the keys have been quiet for `KEY_COMMIT_MS`, on Enter
(which is then not also the key's own press: it does not toggle it), on a chord or when focus leaves the panel; Escape, or an undo chord,
drops it unwritten; a modifier going down on its way to a chord is not a chord (Ctrl, then Z must still find the run); it writes to the
clip it began on, and its late settle selects only on that clip. **A run holds the keys on the clip and lets nothing give way** (`fitRun`):
`0..=duration` is where the playhead can key, so at either end the run lands exactly on it and a press that would go further moves nothing
(a key already past the end may only come back); a press that would land a key on one that is not moving is refused, one step short of it
(`landsOn`), the corner saying what stopped it (`stopText`); a drag, by contrast, lets the key it lands on give way. The run is a plain
variable that `finishRun` takes and clears before it writes, so focus leaving and the panel being torn down write once. **Focus stays in
the panel**: key buttons are keyed by their time (`keyIds`, not their place in the row), so a deleted key takes its own button, and when a
write takes the focused element away (a delete, a paste, an undo, a view switch, a run that re-times its key) the panel puts focus on the
key it should be on or the nearest left (`nearestKey`), else on itself (`restoreFocus`, from `focusin` / the removed element's `focusout`
checked a tick later, since Chrome says an element was removed with no new owner, and from the rows changing): never the page, where the next
Delete is the timeline's. Delete with the panel focused removes the selected keys and never the clip. Keys, the graph's keys and handles and
the speed ramp's keys are 24 px to hit and 8-14 px drawn; in the graph a key's own glyph (6 px) wins over a handle's outer ring, and a handle
press that ends without moving selects the key under it (`keyUnder`), because an ease-out's arrival and an ease-in's start sit exactly on
a key. A key is named for a screen reader with its easing (*Position X key at 00:00:12:15, ease out*, `easingName`). **Paste keys** is cut
to the numbers the clip has (`clipProperties`: what the Inspector has rows for; a sound clip has the volume and nothing else, `fitBoard`), says
what it left out, and is off with the reason when nothing fits. The lane clips its own contents (`overflow: clip`, with the axis padded so
a key's whole box is in the lane and the graph's value labels in a gutter of their own): focusing anything in the sheet cannot scroll it
sideways out of reach. A clip's **speed ramp** is a row of its own at the foot of the sheet (so a ramped clip never reads as un-animated),
**read-only**: its keys are outlined diamonds (a square for a hold) at their clip-local times (`rampMarks`), each at its speed in a row of its
own (`rampLevels`: on a log scale between the slowest, the fastest and 1×, so a slowdown falls and a speed-up rises; its faint line is
`rampLine`, the speed is written beside each mark, 1× is dashed), a press seeks to one, and its label opens the Inspector's Speed section
(`revealSection`, after bringing the Inspector forward). Keys further out than `RAMP_REACH` clip lengths are counted at the lane's end
(*+2*), never drawn, so a key eleven days out neither squeezes the axis nor leaves a tab stop off the lane; the marks sit above the playhead
on a panel-coloured fill so its line does not strike through the t = 0 one. It is not editable here because it is
another store with its own write (`set_speed_ramp`, which `planRampWrite` routes through the earliest linked partner) and it changes the
clip's length, so the axis would move under the pointer and a gesture could not be ONE edit. The graph colours each curve by its row's
place (`CURVE_HUES`, theme tokens) and the row labels carry the same dot, the active one bold; value labels and ruler labels sit on the
panel's colour and the playhead has a 1 px halo, so its line never strikes through a number; a ruler label that would run past the lane's
edge flips to the left of its tick or is dropped (`fitTickLabels`). *Easing* is never dead: with no key that starts a segment it opens the
popover with the reason (`easingReason`) in place of the presets. **The easing popover** (`EasingPopover.svelte`, from the bar's *Easing* button — which toggles it — or a diamond's
*Easing…*; drawn in the document's body because a dock group is a containing block, and so listening for its keys and
clicks on the box itself: Svelte delegates a detached panel's events from the panel's mount root, which the body is not) shows
the twelve presets of `EASING_CHOICES` (eight before, now also Glide / Settle / Lift / Whip — the Inspector's picker
lists the same) as curves drawn from the renderers' polyline (`easingPath`), lights the one the selected segments share,
and shapes the segment each selected key starts (`easingTargets`: a row's last key starts none); arrows move between
presets, Escape / a press outside / blur / scroll close it without writing. **The graph view** (the bar's *Keys* / *Graph*
chips, kept while the panel moves; `DopeGraph.svelte`, pure half `graph-editor.ts`) draws the same rows as curves on the
same time axis and ruler — the renderers' polyline (`curvePath` over `easedPoints`), held out before the first key and after
the last. The active row (picked by its label, else the last selected key's row, else the first: `activeProp`) is drawn on
its own value axis (`valueRange`: the finite key values' span, an eased segment never leaves it; gridlines on round steps,
`valueTicks`, labelled with the decimals of their step) with a handle at each control point of every segment that is neither
a hold nor flat (a line's are its thirds, `handlesOf`; `isFlat`: a segment between two equal values draws a flat line
whatever its easing); the other rows are faint, each on its own range. Handles are painted above keys, so a handle sitting on
its key (an ease-in's arrival, one pushed into a corner) is still the one a press takes. Dragging a handle puts that control
point at the pointer inside the segment's box (`dragHandle`: held to `0..=1` on both axes, so no overshoot) and writes one
`easeKeys` edit of a bezier on the key that starts it (`handleEdit`, on the clip as it is at the release — none if the clip or
the key is gone), ghosted until then, keeping the selection; Escape / pointercancel / blur abandon it. A focused handle's
plain arrows nudge it a twentieth of its box (`nudgeHandle`; up is up on the screen), one edit a press and none for a held
key; a modified arrow is not taken (though the page's dispatcher takes no arrow from a focused button either). A handle that ends on the curve it started from
(`sameEasing`: the same control points, so a preset stays a preset) writes nothing. Clicking a key selects it and seeks
there, Shift / Ctrl toggles it. Select all, Delete and Cut act on the selection across every row, as in the lanes, not only
on the row drawn with handles. **Every gesture is one
`set_property_tracks` edit** of only the rows it touched (`retimeKeys`, `deleteKeys`, `pasteKeys`, `easeKeys` in the pure,
bun-tested `dope-sheet.ts`; a gesture that changes nothing writes nothing), shown as its ghost until the edit settles,
and Escape / pointercancel / blur abandon a drag (`beginDrag`). Keys are named by number and time, not index, so the
selection that comes back is where the gesture put them. The preview of a proposal is read-only here too
(`holdForPreview`). The preview's Web Audio gain follows a keyed volume — `gainAutomation`
ramps linearly through the curve's points and the fade edges, and **steps where the curve does** (a hold
or two keys at one time: the ramp arrives at the value the step leaves and a `setValueAtTime` lands the
next, read `1e-9 s` either side of the step because `(start + t) - start` can fall an ulp short of `t`),
as the export's `if(lt(t,..))` does — but the timeline's volume line and
waveform scaling still draw the static gain), a **Framing** section
(a `Smart crop` button that frames *this* shot for the delivery frame, plus
`Reset crop`, above the crop sliders it writes — greyed out with a reason when the shot is 360 or already lands on the frame's
shape: its own, or the one its held stretch makes of it, `framedAspect` = `FramingStretch::of(clip).frame(aspect, fit).0`, the
shape `smart_crop_inputs` asks `needs_crop` of, so the button is offered exactly when the core has a window to choose — a 16:9
shot stretched 1.33 wide in a 16:9 Contain cut gets a 4:3 one, a 1440×1080 anamorphic shot stretched 4/3 there has nothing to
reframe, *Stretched as it is, this shot already lands on the project frame*), a **Mask** section (pictures only — as is every picture section, Transform to Animation: `picture` is a
picture asset *on a picture track*, so the sound half of a linked pair has none; None / Rectangle /
Ellipse chips, then centre / size / feather / invert; picking a shape starts from
a visible default rather than a collapsed one, and the caption carries the recipe
the shape alone does not suggest — a lower track shows through, so a blurred face
is a duplicated, blurred copy above, masked), a **360 reframe**
section (yaw / pitch / roll / FOV, auto-keyframing
at the playhead like Transform — note its `lerpAngle` takes the shortest arc, which
plain `lerp` would read as a 340° swing across the seam; a source Kerf did not
detect as 360 has no such section — its projection picker, which marks the whole asset via
`set_asset_projection`, is the collapsed **Advanced** section, below), and an always-visible
**Text overlays** section (add titles / lower-thirds, caption the whole cut in
a **Lines / Word punch** style chosen by two chips above the button — the
selection is deliberately *not* derived from the overlays already there, since
a caption's style is not recoverable from its text and guessing it from the
word count would flip the chip whenever a sentence happened to be short —
the button relabels to `Regenerate captions` once there are generated captions, since a
later trim moves the words out from under them, with `Clear` beside it taking
only the generated ones (imported ones included) — and edit text / timing / position / size / color /
box / bold).
**Speed ramps** (`speed-ramp.ts`, `speed-ramp-edit.ts`, `SpeedRamp.svelte`; the model is `speed_ramp.rs`, read it before changing either). `Clip.speed_ramp` is a list of `{time, speed, easing?}` keys in clip-local *timeline* seconds (speed a magnitude in `MIN_SPEED..=MAX_SPEED`, `easing` `linear` or `hold`, at most 16, a time within `MAX_RAMP_TIME` of the start; a key *handed in* is `0..=MAX_RAMP_TIME`); while it is well formed (`rampIsValid`, else it is ignored) the keys decide the rate and `speed` only gives the direction. **`speed-ramp.ts` is the TS mirror and the one clock map**: `along(clip, local)` / `localAtAlong` (the trapezoid and its quadratic-root inverse, tested case for case against the Rust tests) under `clipDuration` (`types.ts` re-exports it), `sourceToTimeline`, `timelineToSource`, `meanSpeed`, `speedAt`; an unramped clip takes the old `* speedMag` / `/ speedMag` branch, to the last bit. **Anything that converts between the timeline and source clocks through `speed` must go through it** — waveform / filmstrip columns (`sourceAt` / `pxAtSource`, the level of detail from `slowestSpeed`), captions, the transcript, the beat grid and cut-to-beat, the preview's source time, trim bounds (`headTime` / `tailTime`: the time the ramp takes to play a handle), the edge-trim maths (`trimEdit`) and the Web Audio preview, which automates `playbackRate` along the keys (`rateAutomation`: a ramp per linear segment, a step per hold, descending for a reverse shuttle; a test integrates it against `rampAlong`). **The harness replays the engine's rules** (`links.ts`, `link-ops.ts`, `edit-modes.ts`): `ops.setSpeedRamp` sorts and checks the keys (`checkedRamp`, `check_speed_ramp`'s words: time `0..=1e6`, speed in range, no two at a time, at most 16; empty clears, and clearing a clip with no ramp is an error), keeps the source window so the length changes and ripples like a speed change, and gives linked partners **the same ramp on the timeline** (`setSpeedRampLinked`: keys shifted by the partners' start offset — a partner that starts later holds keys before its own start, which the Inspector folds into a key at 0 — and speeds by the partner's pace against the named clip's, a speed that leaves `MIN_SPEED..=MAX_SPEED` refused); `setSpeed` clears the ramp (a partner's too); a head moved by a trim, a split, a roll / slide, a cut range or a split-and-remove **rebases** it like keyframes (`rebaseRamp`: the speed there pinned as a key at 0 — holding when inside a hold — keys at or before it dropped, the rest shifted back; a head pulled earlier shifts every key later), a tail move reads the area under the curve (`tailSource`), a slip keeps the keys (its footage is in source seconds; a drag converts the pointer's travel at the *mean* speed; a linked slip converts by the speed ratio of a plain pair, 1 for two clips on one ramp, and refuses a ramp against another pace: `slipSpeeds`), and a detached sound runs the picture's ramp. **The sync lock and guard judge a ramped group by footage, not by an offset** (`contentShift` / `stepAnchor` in `link-groups.ts`: each asset's members are measured at one footage point they all hold; `samePace` / `stepGap` for the guard and `soundAlreadyPlaying`): a ramp has no offset, and the one a plain clip has (where source 0 would play) moves with every head trim. `trim` rebases on a head change (`trimRamp`, `Clip::follow_head`) so the right edge stays where the pointer put it. **The Inspector's Speed section** keeps the constant *Rate* and *Reverse* and adds the ramp editor under them: a graph of speed over the clip's length on a log axis (0.1×-10× at the least, a decade wider when a key is outside), a handle per key (a diamond, a square when it holds) that drags in time (frames of the cut, held between its neighbours) and speed (two significant digits, 1× is a magnet), ONE `set_speed_ramp` on release with the ghost and the clip's new length (`Length 8.0 s → 3.8 s`) shown until then, Escape / pointercancel / blur abandoning it (`beginDrag`); a focused handle's arrows nudge a frame or a tenth of a stop, Delete removes it, a double-click on the graph adds a key; *Add key at playhead* takes the speed the clip runs at there (a key inside a hold holds), a clip without a ramp gets a key at its start too; the selected key's *Linear / Hold* and *Delete*; presets *Ramp up*, *Ramp down*, *Slow-mo at playhead* (1× → 0.3× → 1× over half a second either side), *Speed up middle*; *Clear ramp*. While a ramp is set the summary reads `Ramp · 0.3×-4×`, a note says a ramp sets the speed, and **Rate and Reverse are off** until it is cleared (the Rate slider used to stay live and wipe the ramp when touched) (the engine's `set_speed` would clear the ramp; reverse first, then ramp). **Every write goes through `planRampWrite`** (`speed-ramp-edit.ts`): keys the clip shows already are not sent (clicking the set easing chip, a preset that changes nothing), and an edit on a clip that starts after a linked partner is routed through the *earliest-starting* partner — `set_speed_ramp_linked` makes the named clip the authority, so a write from the later clip would overwrite the keys the earlier one holds before the later one's start (`keysOf` folds them into a key at 0, which is not what the earlier clip has). The route keeps the earlier clip's keys before this clip's start, pins this clip's start (so a first key after 0 still leaves the head flat) and translates `next` into the earlier clip's clock with speeds divided by the ratio the backend multiplies back; a clear writes straight. `moveKey` keeps a key's time between neighbours less than `2 * MIN_KEY_GAP` apart (the order never changes). A ramped clip carries a small curve and its mean speed where the constant speed badge is (`miniCurve`), and music fit / audio sync refuse it like any clip off normal speed.
**What the engine could always do and the interface did not reach** (`ops.ts`): *Export transcript as .srt…* (the library's menu, the asset's Inspector panel and the transcript's header; off with a reason until the asset has a transcript; the desktop app asks where through `pickExportPath('srt', name)` and `export_srt` writes it, the harness builds the same text with `toSrt` — the faithful mirror of `transcript_to_srt` — and hands it to the download manager), *Append all N files to the timeline* (the library's menu: `concatenate`, one revision, a picture on the first picture track and a sound on the first sound track) and **Copy / Paste keyframes** (the clip menu and the Inspector's Animation section: `editor.keyframeSource` remembers the clip, so a paste reads the animation as it is then; `keyframeOffer` says why each is off; `copy_keyframes` with no offset keeps the keys' distance from the clip's start).
**A control that is busy keeps focus.** An edit in flight (or the proposal on screen: `editor.locked` = `busy || previewingStaged`) used to switch the Inspector's controls to native `disabled`, which drops keyboard focus — the key after the edit went nowhere. `Btn`, `IconBtn`, `Chip`, `Tile` and `CheckRow` take **`pending`**: `aria-disabled` (drawn as off by the same rules as `:disabled` in `controls.css`, not hovered) and a swallowed press; text and number fields are `readonly` + `aria-disabled` (`off` in the Inspector), selects and the colour box swallow the press that would open them, and `SliderRow`'s number box is read-only. A real reason (nothing selected, no picture) still uses `disabled`. `Btn` and `IconBtn` set `aria-disabled` *after* the caller's attributes, so a caller's own `aria-disabled` cannot undo `pending` (the Inspector's Copy / Paste keyframes used to: `pending={editor.locked || offer.copy.disabled}` now). A select that is only pending still takes the keys that change it, so its handler writes nothing while `editor.locked` and puts the control back to what the cut has (`patchTitle` / `patchSvg` / `setEasing`, the colour boxes through the same two; `review-readonly.test.ts` scans). `pending-controls.test.ts` keeps `disabled={editor.busy}` out of the Inspector, effects, transitions and titles. An export no longer raises `busy` (`exportRun` is the status bar's and the dialog's; only a multi-format export's framing pass, which writes to the clips, blocks) — an export that takes minutes must not freeze the editor — and New / Open decline while one runs.
**The Inspector follows the task** (`inspector-state.ts`, pure and bun-tested; `InspectorSection.svelte`, `Inspector.svelte`). Each workspace asks the clip's Inspector for the blocks of its task first and for which sections are open: `PROFILES` puts Color on the grade, then Color (the numbers), Mask, Video effects, and draws the grade's own sections Color wheels, LUT, Curves there (`gradeOrder`, `gradeSectionOrder`; every other workspace draws Curves, Color wheels, LUT: `GradeSections` reads `workspace.shown` and renders its three sections in that order); Color wheels, LUT and Color open, Curves folded, Timing, Volume, Sound effect and Composed music folded (the wheels first because a 1366×768 Inspector has 468 px: wheels 289, the LUT open to its Choose LUT… button 111, and the LUT ends at 452); Audio on Sound effect, Composed music, Volume, Fades, Audio effects, Music (Volume, Fades, Audio effects open; Timing folded); Motion on Transform, Animation, Speed, Behaviours, Framing, 360 reframe (Transform and Animation open); Deliver on Framing, 360 reframe, Transform (Framing open); Edit is the order the panel always had with its own open sections (Timing and Volume), and an id that is none of the five (a workspace the user saved) reads as Edit. The rest follow in Edit's order. `clipBlocks(ClipFacts)` is the one rule for which blocks a clip has (a picture's, a sound's, a title on a track's, 360, a detached sound), `orderBlocks(workspace, blocks)` the placing; `Inspector.svelte` draws them with `{#each blocks}` over one `clipBlock` snippet, and the conditions (`picture`, `hasAudio`, `soundDetached`, …) live in `clipBlocks`, not in the markup. A section is kept under `sectionId(title)` (the lower-case hyphenated title: `color-wheels`), so a component that draws its own (`GradeSections`, `BehaviorsSection`, `StabilizeSection`) needs no id. Ids are namespaced by the kind of subject, because two kinds that share a word must not share state: the clip's sections are bare (`composed-music`, `timing`), a text title's are `title-…`, an animated title's `animated-title-…`, an asset's `asset-…`, a template card's `template-card-…`; the one exception is `TemplateSection` / `TextSection`, drawn by a title on a track and by an animated title alike, which are the same sections and keep `template` / `text`. `inspector-state.test.ts` reads the sources and fails on an id two kinds share. Open and closed is the section's own `open`, overridden by the workspace, overridden by what the user did: `InspectorMemory` (module-level, per workspace, kept for the session) records only a choice that differs from the default, so a default that moves later is followed. The panel is rebuilt on every workspace switch, so the `<details>` cannot hold it: `InspectorSection` reads the memory when it is drawn (and is keyed by `workspace.shown`, so a panel that stays on screen across a switch starts again from the new workspace's say) and writes it on `toggle`; a section opened from code (`revealSection`: an effect was just added, the SVG source was asked for) is shown but is not the user's choice, and is shut again the next time the workspace is entered. The scroll is kept per workspace and per kind of subject (clip, title, animated title, template, asset, empty) and restored on mount, asking again for a few frames until the dock has given the panel a height. Adding an effect to the selected clip (from the Library's tiles or anywhere) opens and scrolls to Video effects / Audio effects. The clip header is **one line** — kind tile, name, track, what it is linked to, and one analysis pill (`analysisPill`: `5/5`, `2/3`, `Analyze` when nothing has run, `Analyzing`, `Off`) that opens the Analyze menu; the five chips are asset facts and the bin and the asset's own Inspector draw them in full; a running pass adds its `AnalysisRun` row, and a failed proxy is the one proxy state said there. The name is never squeezed under 120 px: the facts (track, link, analysis) are a group that wraps under it in a narrow panel and whose track and link badges ellipsize (measured at 250, 280, 322 and 420 px). The link badge reads "Linked to A1" to a screen reader (`sr-only`). The two one-line notes (a selection of several clips edits one; a detached sound's level lives on its audio clip) keep their explanation behind a *More* button with `aria-expanded`, not a tooltip, so a keyboard reaches it. The form is held to 480 px and centred (`FORM_MAX`), so a wide Inspector does not put a label at one edge and its value at the other. The Transform rows (Scale, Position X / Y, Rotation, Opacity) carry the keyframe ◇ like colour, crop motion, mask and volume; the Dope sheet's empty state refers to it. A ◇ writes a number's own channel and *Keyframe at playhead* the whole-transform bundle, so the Transform summary, the Animation section (its count, its rows, its Clear) read both (`transformKeyRows` is the union of the keys the two stores hold, merged by millisecond, whatever tracks exist — a number's empty track no longer hides the bundle's key; Clear is offered whenever either store holds one). Removing a row takes out every key that merged into it from whichever store holds it (`keyRemoval`): one edit when one store holds it or it is all the pose has keyed (`clear_keyframes`), but **two undo steps** when both hold it and something else is keyed — the numbers' tracks (`set_property_tracks`), then the bundle (`set_keyframes`). Nothing the page has takes a key out of both; what is missing is a Tauri command over `Project::batch` (kerf-core `project/batch.rs`, which only the MCP `batch` tool reaches) or one core op that takes a moment out of the bundle and every transform track in one `edit_timeline`. While the playhead is not on the clip (`onClipAt`) every ◇, the pose key button and the camera key are off with their reason, *Remove keyframe at the playhead* is not offered by a key the playhead merely clamps to (`keyHere`: `keyTime` clamps a playhead before the clip to its first frame), and a number whose edit *is* a key — keyed, the pose has bundle keys, the animated crop, the camera with keys (`editWritesKey`) — is off with the reason as its row's tooltip (`data-key-refused`); every writer of a key at the playhead refuses as well (`refuseOffClip`, a toast), so a typed entry that got through still writes nothing. The Animation lists' times are timecode like every other readout. One way to write a time: a *place* in time (In, Out, a title's or an animated title's Start / End) is timecode in a field (`timeRow`: the kit's `NumberField` at its time width, reading and showing through `timeDisplay`, the arrows a frame, Shift ten, a refusal says the spellings; it runs to the row's end like the text fields, and so do the read-outs, whose digits end where a box's do), a *length* of time (a fade, a transition's Duration) is seconds on a slider row; section summaries go through `timeDisplay.fmt`. A title's Color and Box are a swatch, the `#rrggbb` (a name is spelled out), and the opacity in the number column; in a narrow panel the opacity drops under the hex, which keeps 72 px. `title-color.ts` is the port of the engine's `valid_color` (ffmpeg's `av_parse_color`), and like the engine it does not trim what is stored (` white` is no colour and shows as it is; only what is typed is trimmed): its name table is ffmpeg's (so `grey` is not a colour and `crimson` is), an alpha is read the way the engine reads it (`@0x80` is 128/255, a decimal is cut to a byte), nothing writes a spelling the engine refuses, and `title-color.test.ts` reads `engine/colors.rs` to hold the table and the accepted / refused lists to it. A change is `colorEdit(titleTheEditBeganOn, field, change)` — built from the title `commitTitleField` (`title-field-edit.ts`) resolved from the field's noted scope, never from the one that is selected when the blur commits (a click on another title blurs the field after the selection has moved and the field has been drawn again with that title's value, and a colour built from it was written onto the first). So every colour swatch notes what was picked on `input` (`oninput={noteTyped}`: a native colour box fires `change` only when let go, by which time its value is the other title's), and a field with nothing to write goes back to the row it is drawn from *now*, not the title the edit began on (`title-field-edit.test.ts` drives input → selection change → change, and the no-op case); it writes nothing for what changes nothing; typing a hex keeps the opacity the field had, an empty Box starts at 55 %; Box has an x for none, and a colour the swatch cannot draw shows a checker. The typed number of a slider row is ended by `leaveEntry`, which reads the row "as it is now" only when no edit began (`Pending.end` takes a function): the click that blurs the field may select a clip that has no such section, and what the row's props read is gone, so an eager read threw and the number was lost. **Reset** goes back to a default (Reset color, Reset crop, a curve's or the wheels' Reset), **Clear** takes keys, a ramp or a LUT out (Clear keys, Clear keyframes, Clear ramp, Clear), and both are a small secondary `Btn`, never the ghost, which reads as off (the grade sections follow it too). While a speed ramp is set Rate is off like Reverse (clear the ramp to set a constant rate); the ramp presets are an equal grid of two under a Presets caption. A row's label is `--text-secondary`, the ink of the slider rows' labels, in every section (a hint is `--text-muted`); the template controls are rows of the same grid. The multi-line title field half of the review's J-H6 is not done: the engine collapses a line break to a space on purpose (`escape_drawtext`), so a text area would draw one line.

**The grade is a control surface** (`GradeSections.svelte` holds the three sections; `GradeWheel`, `GradeField`, `GradeSlider`, `CurveEditor` are its controls; the logic is pure and bun-tested in `grade-wheel.ts`, `wheel-keys.ts`, `curve-edit.ts`, `curve-control.ts`, `key-route.ts`, `step-keys.ts`, `key-run.ts`, `grade-write.ts`, `lut-problem.ts`, `page-keys.ts`, and `grade.ts` stays the mirror of `model/grade.rs`). Nothing in a grade is keyable (`model/grade.rs`: "Nothing here is keyable"), so no row has a ◇ and no keyframe rule applies; the Color numbers above them are what animate. The 2026-11-22 review (S-H3) found the wheels pointer-only (`tabindex="-1"`, no key handler), the R G B triple read-only, unlabelled and colliding with the range name at the 250 px minimum ("Shadows0.00 0.00", the third number on a line of its own) and the curve a fixed 200 px square in a 400 px panel. Now the disc is a `role="slider"` with `tabindex="0"`, `aria-roledescription="color wheel"` and an `aria-valuetext` in words (`wheelWords`: "Hue 120 degrees, green; amount 40 percent"). **The disc's keys** (`WheelKeys`): arrows move the puck a hundredth of the radius (the digit the boxes show), Shift five of them, Alt a tenth — the slider rows' keys, in which Shift is coarse, not fine; Home, Delete, Backspace or a double-click put the puck in the middle and leave the lightness (the slider's own double-click resets that, and the ↺ in the wheel's head resets both), and the disc and the ↺ say exactly that in their tooltip and, always, in an `aria-describedby` (`DISC_NOTE`, `RESET_NOTE`); End, Page Up and Page Down are the wheel's too and do nothing. **Every key a control owns is stopped, acting or not** (an edit in flight, a drag under way): with the wheel focused Backspace deleted the selected clip and its linked partner and End moved the playhead, and the curve's early return let the same through while it was held. Space and the letters of the page's shortcuts are not the wheel's and go on. The page itself changed one guard (`page-keys.ts`, `leavesKeyToControl`; `+page.svelte` asks it): a `[role="slider"]` is operated by the arrows and Enter and not by Space, so Space plays with a fader, a wheel or a lightness focused (it did nothing there, for every slider of the app), and Delete / Backspace under a slider never take the clip it was set on. **A run of keys** is one edit (`KeyRun`: written 450 ms after the last key, on Enter or on blur) and is dropped by Escape or by the history's undo — which `key-route.ts` (`routeKey`, `applyRoute`) recognises as the user's own key (`settings.actionFor(e) === 'edit.undo'`, as the Timeline does), not a hard-coded Z, and never on the Control that begins it: the keyboard sends the Control's own keydown first, with `ctrlKey` already true, and that was read as "another shortcut", which wrote the run and left Z with nothing to drop, so the global undo then took the edit before it (the mixer slider had the same flaw; `MixSlider` and `GradeField` now share `StepKeys`, `WheelKeys` and `CurveControl` use the same router, and a bare modifier is ignored everywhere). A drag is one edit on release (`beginDrag`), and a click that only puts the puck down still waits 300 ms for a double-click. Each wheel is a `role="group"` named by its range: the name and its ↺, the disc, a lightness `MixSlider` (`GradeSlider` is `SliderRow`'s glue without its label and number: a row's 72 + 60 px columns do not fit under a 95 px disc) and four `GradeField` boxes, R, G, B and L. R, G, B are the three numbers `colorbalance` gets (`wheelRgb`, lightness included), and a typed one lands on `rgbToWheel`, the exact inverse (the three sum to three times the lightness and what is left of each is the puck's), so typing R = 0.30 on a neutral wheel puts the puck at x 0.2 and the lightness at 0.1, and G and B stay as they were. A triple no puck inside the disc makes (1, 1, -1) is held to the rim, and all three numbers move (0.83, 0.83, -0.67): the boxes show what was applied, the one typed is outlined in `--warning` with a tooltip and a status line ("B -1.00 is past the wheel's rim: held to R 0.83 · G 0.83 · B -0.67.", `heldNote`) until the wheel is edited again. A box is held to ±1 and to the digits shown; ArrowUp / ArrowDown step it (Shift five steps, Alt the last digit shown, which in a box of hundredths is a full step), and `GradeField` keeps `SliderRow`'s `Pending` / `leaveEntry`, so an entry written by the click that selects another clip goes to the clip it began on. The letter sits above the number: inline it left 30 px for "-0.12", which is 33 px at 11 px mono, in a 45 px box. The layout is a container query on `.wheels` (the section's own width, not the window's): three across above 287 px (the 322 px Inspector of 1366 is 298 px of content: discs of 95 px), a row each below, with the name across the top and the disc on the left with the slider and the boxes beside it — the DOM order is name and ↺, disc, slider, boxes in both layouts, so Tab follows the eye (it did not: the boxes were drawn before the slider and tabbed after it). At 1366×768 (468 px of Inspector) the wheels' section is 289 px, down from 343; with the old Color workspace order (Color open 211 px and Curves 33 above the wheels) the three discs ended at 464 px but the LUT row at 630, 162 px below the fold; the Color profile now puts the grade first: wheels 46..335 with their boxes and Reset wheels, then the LUT: no LUT 341..452 (Choose LUT… and its hint), a LUT 341..438, a missing LUT 341..462, all inside 468 with the wheels untightened; Curves (folded) and Color (open) follow.

**The grade's writes, curve and LUT.** A write goes to the clip the gesture began on: the controls hand `onChange(clipId, change)` a *function* of that clip's wheel or points, and `gradeWriter` applies it (`curveChange`, `wheelChange`) to the grade of that clip as the cut has it when its turn comes, one write after another, a change that changes nothing returning `null` for no write (before, `{ ...grade, wheels }` merged into the grade of whichever clip was on screen, so a key run written by the click that selects another clip copied that clip's curves into this one, and two quick clicks each read a grade the other had not yet changed). **A curve's points are named by their input, never by their place in a list** (`removeAtX`, `moveAtX`, `setAtX`, `addAt`; no two points are nearer than 0.01): the editor draws a draft that the cut does not have until a write lands, and a double-click on empty space used to add its point to the draft only (written 300 ms later), then remove "the point under the pointer" by the draft's index against the cut's list — on [(0,0), (0.3,0.6), (1,1)] a double-click at x 0.6 wrote [(0,0), (0.3,0.6)]. The gestures (`CurveControl`, driven in the browser's event order by `curve-control.test.ts`): a click on empty space adds a point, one edit written on release (a drag that follows is part of it), so the 300 ms wait is gone for the curve (the wheel's puck keeps it); a press on a point takes hold of it (one edit if it moved; Escape or pointercancel write nothing and put the selection back); a double-click on a point or a right-click takes it out; a double-click on empty space adds the one point and removes nothing, because its second click lands on the very point the first one added, which the controller remembers for 600 ms. The curve canvas fills its column (`curveSide`, 96..288 px) inside a 7 px margin, so a point on the edge is a whole circle; on `--surface-inset`, a quarter grid in `--border-default` (the middle `--border-strong`), the identity as a dashed `--text-muted` line (a curve laid over it still reads), the channels in the scopes' `--scope-red` / `-green` / `-blue` (the info hue is cyan, so the blue curve was not blue), the selected point ringed with dotted guides to the axes, colours resolved from the canvas again on a theme change. With 380 px of room the selected point's In and Out (typeable boxes, the point named by its input) and Remove point are a column beside it, else a row under it. The canvas sits in a focusable `role="application"` wrapper (it keeps the arrows; a pointer press focuses it): arrows move the selected point, PageUp / PageDown pick the previous / next one, Home / End the first / last, Delete or Backspace takes it out, Enter adds one half-way along the curve after it (`addAfter`, on the curve, so the shape stays); a point is hit from 10 px (`hitRadius`). A polite live region says the point ("Point 2 of 3: in 0.50, out 0.62") on a press on a point, on a release and on a key, never on a pointer move (it said it 19 times in a 20-move drag). Each channel chip shows a dot when it has points and Reset acts on the channel shown (Reset goes back to a default, Clear is for keys and ramps). The LUT row is two rows: a file box (the name ends in an ellipsis, `overflow-wrap: anywhere`, the size it reads at the right, the path and where it sits in the chain as the tooltip) with a Choose another LUT… and a Remove LUT icon button, and the Intensity `SliderRow`; no LUT is a Choose LUT… button and its hint. A file that cannot be used outlines the box, says so in one line ("File not found — export will not start.") and says the rest in that line's tooltip and, always, to a screen reader (`lutProblem`: missing, unreadable, not a LUT, too large; the preview leaves the look out and an export is refused, `check_export_luts`); the words never repeat the file's name (the row shows it, and an underscored name with no break in it clipped a warning that did), and the folded section's summary reads "File missing · look.cube". The file is looked at again when the path changes, when "Choose the file again…" picks the very same path (it did not: the check ran only when the path moved) and when the section is opened (`checks`, a `toggle` listener). `?missing=1` in the harness hands back a LUT file that is gone until it is picked a second time (the file was put back), and `devLutLooks` lists every path `inspectLut` was asked about.

**The Inspector's finish.** Every field is one height (`--control-sm`, 28 px): numbers in mono and right-aligned, words in the sans
(a title's text was typed in the number face), and a field of seconds says so with an `s` in the keyframe slot beside it. A section
header is 32 px (it was 49) with a flex summary that ends in an ellipsis beside the title, and its summary says what it holds: Timing
`Start 0:00.0 · Dur 0:12.5`, Color `None` for an ungraded clip (it read `Custom`), the look it matches, `Custom`, or `Animated · 2 keys`
(`inspector-summary.ts`). **One formatter for a time** (`time-format.ts`, pure and bun-tested; `timeDisplay` in `time-display.svelte.ts` is the reactive singleton every readout calls): a *mode* — `timecode` (the default: `HH:MM:SS:FF`, frames counted at the rate it is asked in — drop-frame `HH;MM;SS;FF` at 29.97 / 59.94, `formatTimecode` / `timecodeFrames`; the ruler's labels and `TimecodeField` follow `timeDisplay`) or `seconds` (`m:ss.d`, what the review card prints) — over the timeline's playhead and readouts, the transport, the scrub bar, the Inspector, the titles list, the status bar's `Cut`, the export range, the Deliver panel, the ruler's labels (`tickLabel(k, grid, fps, mode)`: `m:ss` on a whole-second step, the fraction to the millisecond below one), the Mixer's measured range (`scopeLabel(range, duration, fmt)`) and the Stems / Fit-music dialogs (`describeFit(report, fmt)`). Settings wires the mode (`timeDisplay.mode = …`); nothing else sets it. A bin row keeps its `m:ss` duration, the platform check its `m:ss` (it states the same length as the limit messages the backend writes), and the review card's `m:ss.d` is a mirror of the backend's phrasing (`diff.ts`) — a sentence the backend wrote is not re-spelled here. **A field is edited, so it shows what can be typed back**: the Inspector's In / Out and a title's Start / End are text fields (`timeRow`) showing timecode (or decimal seconds to the frame, never `4.633333`) and taking either spelling — `12.5`, `375f`, `0:12.5`, `00:00:12:15` (`parseTime(text, fps, mode)`; **a bare colon time is read the way the mode prints one**: timecode mode `1:05` is a second and five frames (the last field is frames, a field past the rate is refused), seconds mode it is a minute and five seconds (`M:SS` / `H:MM:SS`, `75:10` is minutes, `1:75` is refused); four fields are timecode and a decimal on the last is a clock, in both; the refusal's toast says what to type in the mode, `timeHint`) — put on a frame (`parseFrameTime`). In / Out count frames at the *source's* rate, not the cut's. The Source range read-only row went: it said what In and Out already show. A ◇ is amber and outlined when the
number is keyed somewhere, filled when a key sits at the playhead, and its tooltip names the row (`warmth`, not `temperature`). Crop is
`Left / Right / Top / Bottom`, the mask `Center X / Y`, the title's `Position X / Y`, the section `Transition` with an `Into clip` select.
**Footage Kerf did not detect as 360 has no 360 section**: the override (a source select and `This is 360 footage`) is a collapsed
`Advanced` section at the end of a picture clip's list, summarised `Not 360`; detected or reframed footage keeps its `360 reframe`
section. A title's Color and Box are a **swatch (native colour input) plus the free-text field** (`title-color.ts`: the engine's own
spelling — a name, `#rrggbb[aa]`, `@alpha` — read for the swatch, and a pick written back keeping the alpha; a box with none starts at
`@0.55`). Reverse, Bold and Invert are `CheckRow`s, box first. The destructive pair is one row of two small buttons (`Remove clip`,
`Ripple delete`; Remove is red ink on the neutral edge — `data-quiet` on a destructive `Btn` — not an outline in alarm colour). **With no clip or title selected, a library asset selected in the bin is the Inspector's subject**
(`AssetInspector`, `asset-facts.ts`) — and **a click in the bin (or a right-click, or a click on a template card) drops the timeline's
selection** (`editor.pickAsset` calls `clearSelection`; the timeline's own `editor.select(c.asset_id)` does not), so the Inspector is on
what was clicked last; before, an asset picked while a title or clip was selected left the Inspector on the title. The name is
`data-selectable` and its right-click copies the name or the path; a right-click on any fact row copies it (the Path row also *Copy file
name* and *Show in folder*). Under the name is **`AssetPreview`** (`source-player.svelte.ts`): the picture at 640 px (the bin's thumbnail
until the first read), **a still wherever the pointer is over it** (`hover`, one `getFrame(…, accurate = false)` at a time, the newest
request winning; a click seeks), a scrub bar and **Play**: the picture is `startAssetPlayback` (the timeline stream's machinery on a
one-clip timeline of the asset, so it supersedes the timeline's stream and is superseded by it; above 30 fps it asks for half or a
quarter of the rate), the sound is `getAudio` in 12 s windows on a context of its own, started where the picture is once the first
window is decoded (the picture leads; an audio-only asset runs off the context's clock). Starting it pauses the transport and the
transport starting pauses it (`ui.playing`); a drag of the scrub bar shows stills and restarts the stream once, on release; the
component's inputs are primitives (`id`, `duration`, …) because a tag edit hands over a new asset object and must not stop playback;
a shot picked in the library's search stands it at the shot's start, paused (`ui.sourceCue`, taken once by `ui.takeCue`: the load takes it for another
asset via `SourcePlayer.load(…, at)`, a second effect seeks the one already shown). With the Inspector closed the cue waits, and is dropped once
anything else is picked (another asset, a clip, a title, a template card) or a project loads (`ui.dropStaleCue`, `heldCue`): it used to be
applied whenever the Inspector next opened;
a stream with frames and then none for 0.4 s near the end has ended (the bridge has no end event). Then name and kind, *Add at playhead* / *Append* as one row of two, then — **only while the proxy or the analysis is going,
waiting or has failed** — **the status strip** (`assetWork`, `background-work.ts`): **one line each** — `Proxy` / `Analysis`, what it is doing
(`building 42% · about 7 s left`, `step 1 of 4 · detecting silence 35%`, `waiting its turn — one file is analyzed at a time`, `failed`) and a small
button (**Stop**, or **Try again** for the proxy rebuilt or the failed steps run together) — a 3 px bar under a running one, and **one footer line**: whether to
wait (*You can start cutting now: editing never waits for this. Previews play the original until the proxy is ready.*) or, for a failure, what it means
meanwhile first and the reason after (`Previews play the original instead. Could not generate preview proxy: …`; `The other steps still ran.` only when a step did).
Full text is the tooltip. It is sized to sit under the Add buttons of a 1366×768 window **without scrolling**, with two failures, two running lines or both
(measured: strip 374–454 of a panel visible to 472 px). It is where the wait is felt, and at rest it is not there. Its text is not a live region: a
visually hidden `role="status"` beside it says only `Proxy in progress. Analysis waiting.` (`liveWords`: no percentage, no step counter), so a
screen reader speaks on a change of state, not on each tick; each button has a name of its own (`Try again: Proxy`, `Try again: Analysis (Loudness)`,
`Run Silence`); a line is keyed by its slot (`workSlot`) and a row by its step, and a press of **Try again** / **Run** puts keyboard focus on that line or row —
which stay — rather than lose it with the button (and on the Inspector's *Add at playhead* if even the line goes). A run **an agent started** (the backend's per-asset
status says a step is running while the page's own run is not) is in the strip (`… · started by an agent`, no Stop), the status bar, the Preview's chip and the card, and
every Run button and Analyze entry is off while it goes (`ui.activeRun`, `ui.analysisBusy`, `activeRun` in `analysis-steps.ts`). Then one section per
subject with its own actions — **Media** (the facts; the bin row keeps the spec line), **Analysis** (summary in the bin pill's own words — `2 of 3 analyzed`,
counted over what the file can give, where it used to say `2 of 5` beside a pill that said `2 of 3` — then *the one place that says what analysis
is*: "Analysis reads a file once so you can cut by what is in it: silences, loudness, the beat, speech. Editing never waits for it.", then **one row per step**
(`facts.rows`, `assetFacts` in `asset-facts.ts`: a mark, the name, what it found — `3 gaps · 4.2 s` — or, until it has run, a line on what it will give: Silence "the quiet
gaps are shaded on the timeline and Remove silences cuts them", Scenes marks, Loudness feeds the mixer's readout, Rhythm "Cut to the beat, the beat grid and Fit
to video", Transcript "the Transcript tab cuts by text and captions are made from it" — with **Run** / **Try again** on the row, none while any pass runs (one at a time), for a
voiceover, or for a transcript with no speech backend; a failure keeps the backend's reason on the row; steps off for one reason (`Analysis on import is off in Settings`) say it once above the rows (`offReason`), not under each; a step that ran and found nothing says so — `no gaps found`,
`no beat found`, `no speech` — rather than `done`, and *Analyze everything* of a song leaves out the scenes it has no picture to find them in), *Analyze* and *Export .srt*), **Proxy** (its
facts, one sentence on what a proxy is — "a light copy of the video that Kerf plays while you edit. Export always reads your original." — and, while it builds, that
previews play the original meanwhile; *Rebuild* / *Delete*) — and *Relink…* / *Remove…* last, the row a clip keeps its Remove in (Relink is the missing
callout's alone while the file is gone). **Under Settings › Preview › Proxy only the words follow the setting** (`previewMode`, `proxyNoWait`, `proxyFallback`): the preview, not editing, waits for the
proxy, and a failed or missing one leaves it empty, so the bin's badge, the strip and the status bar never say "previews play the original" there. **One vocabulary** (`proxy-info.ts` `PROXY_WHAT` / `proxyNoWait`, `analysis-steps.ts` `ANALYSIS_WHAT` / `NO_WAIT` / each
kind's `gives`): the word *proxy* is kept (Settings, the queue and the Window menu say it) and glossed where it is first met; the states are *queued*, *building 42%*,
*ready*, *failed*, *off* for a proxy and *queued*, *running (step n of m)*, *done*, *failed*, *off*, *not run* for analysis, in the bin, the Inspector, the status bar and the
empty Preview alike. The rows are what the bin's right-click menu used to list as twenty (it was 960 px
tall; it is the actions now, with Analyze as one entry that opens its own menu).
**Asset tags** (the model is `tags.ts`, the port of `model/tags.rs`; this is how a person gets at it). *Selecting*: the bin picks several
assets — `editor.selectedAssetIds`, with `selectedAssetId` still the **primary** (the Inspector's asset; a drag out of the bin takes the
asset it began on and moves nothing else — Escape during it only gives the drag up, as the timeline's gestures do). A plain click replaces, Ctrl/Cmd toggles, Shift extends from the primary across the rows *shown* (`bin-selection.ts` over
`selection.ts`, the clips' own rules); `editor.select` always resets to one. **The bin sorts and filters like a file manager**
(`bin-view.ts`, pure and bun-tested; `ui.binFilter` / `ui.binSort`, and `ui.binAssets` is *the* list the bin draws, Shift-click runs
across, the header counts and the selection is restricted to — tag filter first, then the file filter, then the sort): a toolbar row
over the list with a name field (every word must be in the name), a Filter menu (Media kinds; groups of properties — resolution,
shape, frame rate, sound, used on the timeline, tagged, 360 — where any of a group may hold and every group must; *Date range…*
opens two `<input type="date">`, both days included, local time) and a Sort menu (import order, name with numeric collation, date,
file size, length; picking the key in force turns it round; an asset with no answer sorts last either way). The file's size and
modified time are not on `Asset`: `mediaStatus.files` reads `asset_files` with the other statuses, and the date is the file's
modified time, falling back to `imported_at`. Filters in force are chips beside the tag terms, each taking itself off; a project
load clears filters (`ui.clearBinFilters`) and keeps the sort. Escape is the existing `edit.clearSelection` action (no
shortcut added): several shrink to the primary. A tag filter that hides part of the selection takes those out of it (a page effect,
`restrictToVisible`; one that hides all of it leaves the Inspector's asset alone). A right-click inside a selection of several is its own
menu (`Tag N assets…`, `Select only <the clicked asset>`); on one asset the menu has `Tag…`; *Append all N files* is the shown ones under a filter
(`Append 3 shown files to the timeline`). *Showing*: a row draws its first three tags as compact
`TagChip`s (`key: value`, key muted; `rowChips`) and `+N` with every tag in its tooltip. The Media header's tag button opens the
vocabulary as a menu (`filterGroups` over `editor.tagVocabulary`: a group per key with `Any <key>` first, then the plain tags; a count
in the new `meta` slot of a `MenuItem`, a tick on the terms in force); the terms are `ui.tagFilter`, combined with AND through `tagsMatch`, listed
as removable chips with *Clear* over the bin, the header reads `MEDIA · 3 of 12`, and a project load clears the filter. The vocabulary is
`listTags`, read again by a page effect whenever `tagsSignature(editor.assets)` moves; `refreshAssets` also notices tags an agent changed; every write of `editor.assets` goes through `#setAssets`, which stales a read
in flight (`Generation`, as `refreshTimeline`), and a primary that disappears passes to another selected asset (`#pruneAssetSelection`).
The vocabulary reads are ordered by `ReadOrder`.
*Editing*: **`TagDialog`** (`ui.tagDialog`, so it is in the page's `modalOpen`) is the after-import prompt (`mode: 'import'`, from
`finishImport` before the analysis starts, **only when `settings.askTagsOnImport`, which is off until the person turns it on**: the first
import used to open a modal about tagging media for agents before the picture or any analysis, on by default, titled in the singular over a body in the
plural, with 150 px of empty room — a first run should land on the clip, so tags are offered where they are shown (the asset Inspector's
Tags section, the bin's *Tag…*); a settings file that stored a choice keeps it, and since every save writes every field a stored `true` is a
choice as far as the file can tell, so someone who already saved settings keeps being asked until they say otherwise; *Skip*, and *Don’t ask
again* writes the setting on any way out; Settings › Editing has the switch) and the bin's bulk dialog. Its prose agrees with how many it
is about (`dialogCopy`: "this file" / "these files", and it quotes the real button — `“Apply” puts the list on the file`, `“Tag 3 files” puts the list on all 3` —
`applyLabel`; **one noun** per mode in the title, the prose and the button: *files* after an import, *assets* from the bin), the names line is only for several files (one name is the
title), and the suggestion list's room (`reserve`) is only kept once the library has tags to suggest. A second prompt while one is open waits (`ui.openTagDialog` queues; the page
keys the dialog by its number so the next starts afresh) — two imports finishing together each get theirs; *Don’t ask again* drops the waiting
import prompts. The tags the assets carry are chips with `all` / `some (n)` (`tallyTags`) and
an × that marks one for removal (struck through; the same button restores it); typed tags wait as pending chips above the field
(`planAdd`: one already there, or on every asset, says so instead). Apply is **one** `editor.tagAssets` = one `edit_asset_tags` for every
asset (`pendingEdit`, remove then add), what is typed and not yet added counts, and the engine's refusal is said under the field
(`tidyReason`) with nothing changed; a tag edit is no revision and has no undo. **`TagInput`** is the field both dialogs and the Inspector
use (a `combobox`): `suggestTags` offers keys first (accepting one types `key: `), then plain tags, then keyed tags by a word of their value;
after a colon the values of that key; nearest match first, then most used; Tab fills the field with the lit suggestion (`fillFor`; with none lit it
moves focus on), only Enter adds — the lit one or what is typed —,
Escape closes the list before it closes a dialog. The list is drawn in the flow, not floated (a dialog clips what hangs out of it), and the
dialog reserves its room (`reserve`) so the centred dialog does not jump. The Inspector's **Tags** section is the chips (× removes) and the
same field, each change one `tagAssets` (queued in order, so a second × is never dropped, and a result that lands after the Inspector moved to
another asset says nothing there), and a note with *Tag N assets…* when several are selected.
**Polish presets** (`src/lib/style-presets.ts`, pure data over the existing
surfaces): one-click **looks** — the library Effects tab's
Punchy / Warm / Cool / Faded / B&W chips (the active one highlights; the Inspector's Color
sliders show exactly what a chip applied, its summary names the look, and *Reset color* under them goes back to none) built on `Color.temperature`, a warm-cool
channel in -1..1 rendered as opposing `eq` per-channel gammas (`eq_filter` —
omitted at 0 so old graphs stay byte-identical; plain saturation/gamma can't
tint) — and the Titles tab leads with **Title / Lower third /
Caption** style buttons that create a styled overlay at the playhead with
fade-in/out opacity keyframes (each says in its tooltip what it looks like and where it goes, and that it is one line — the
lower third's points to the animated Lower third for a name over a role; *Animated* is a disclosure, a chevron that does not turn
primary when open; the list of what is on the cut keeps its place last, since captions can be hundreds of rows, under an
*On the cut · N* heading); the caption style matches what
`generate_captions` writes in its `lines` style, so manual and generated
captions look alike (`CAPTION_LOOKS` in the same file is only the two
generate-time labels; their numbers live in `captions.ts`).
**Looks on a selection** (`looks.ts` pure, `look-ops.ts` the clicks, `look-menu.ts` the clip menu's rows, `user-looks.ts` the saved
ones). A *look* is a clip's five colour numbers, its grade (curves, wheels, LUT) and its video effects; its sound is not part of
it, nor anything that moves or shapes the picture (Copy keyframes carries the animation). Everything that puts one on clips — a
library colour chip, Reset, an effect tile, Paste look, a saved look — goes on every selected clip with a picture (`lookTargets`:
the Inspector's `clipBlocks` rule, so the sound half of a linked pair is left out and a title is in) as **one** `editor.applyEdits`
revision named for what it did (`Look Cool (3 clips)`, `Paste look (2 clips)`); each op writes only what differs (`set_color` with
all five numbers, `set_grade` with the parts that differ — `{}` clears curves or wheels, `""` removes a LUT —, the whole chain), and a
clip that already has it gets nothing, so a click that changes nothing writes nothing. A plan of more ops than one batch takes
(`MAX_EDITS`, 300; a look is up to three a clip) is refused before anything is asked, in words that give a number of clips that
always fits whichever are picked — the cap over the most ops any one clip needs (`planTooBig`: "select up to 100 at a time") —, never
the backend's "`ops` lists 360 edits". The line over the chips says how many clips a look goes
on and, when part of the selection cannot take one, of how many selected (`selectionLine`: "3 of the 4 selected clips have a
picture"; the Audio tab says it for sound). A library chip is lit when *every* clip it would go on has it. **Reset is the colour
numbers only**, back to neutral on every picture selected as one revision (`Reset color (3 clips)`) — what the Inspector's *Reset
color* is: curves, wheels,
a LUT file (costly to choose again) and the effects stay, each with its own way off; Reset is off while the numbers are neutral.
**A look carries its LUT file**: a pasted or saved look puts its LUT on every clip that lacks it in the same revision
(`set_grade` with `lut_path` and `lut_intensity`, the path through `literal`; `LookPlan.lutFile`; a clip with the same file only
has its intensity matched). The GUI's `apply_edits` reads the file once, before it takes the lock, and refuses the whole batch
when it cannot be used (`app.md`), so a 300-clip paste reads it once. **A file that cannot be used** (gone, unreadable, no LUT —
a saved look keeps its LUT by path, so the file can go): the look goes on *without* it, an honest part of the look said rather
than none of it — the standalone `set_grade` refuses such a file, so the LUT is what is refused, not the colour, curves and
effects beside it. On a refusal of a batch that carried the file, `runPlan` asks the file itself (`withoutLut`: one `inspectLut`,
only then, since the batch's words name an op, not the look); if the file is why, the look is planned again with `lut: false`
(`lutLeft`, those clips keep the LUT they have) on the clips as the cut has them **now** — looked up again by id, a gone one dropped,
so an edit that landed during the two round trips is neither undone nor tripped over — and run, and one warning says so *in place of* the success line (with its Undo;
`lutNotice`): the file by name and how many clips it was left off, in its own clause (`… onto 1 clip — film.cube was left off 2
clips`: the clips changed and the clips without the LUT are two counts), then where it is and why (`Kerf can't find /looks/film.cube`,
`can't open`, `is not a LUT Kerf can use`, from `lutProblem`), what to do, and that a clip with a LUT of its own keeps it. A file that
reads, or a second refusal, is the batch's own error (`report`). The harness's batch asks its `inspectLut` about each file first
(`readLuts`), so a `?missing=1` LUT is refused there as the app refuses a gone one and the fallback can be walked in the harness. A clip whose colour numbers are keyed is named after the edit (its keys, not a
look's static numbers, decide its colour), and a look copied or saved from one says its colour keys are not part of it.
**Copy look / Paste look** (clip menu's *Look* group, the Inspector's Color section
head, `edit.copyLook` ⌘⌥C / Ctrl+Alt+C and `edit.pasteLook` ⌘⌥V / Ctrl+Alt+V, as Premiere's Paste Attributes and Final Cut's Paste
Effects): the copy is a value (`ui.lookClipboard`), taken when copied — an edit of the source afterwards is not pasted, and it
outlives the clip and the project; a copy only reads, so it works on a proposal on screen too — from the clip menu or its key (the
Inspector is inert then); the pastes are held (`heldForPreview` in `look-menu.ts`); Paste says how many clips it goes on and is off with the reason when nothing is held, nothing
selected has a picture, or every target has it already. **Audio effects have their own pair** (*Copy audio effects* / *Paste audio
effects*, the end of the clip menu's *Audio* group, `ui.audioFxClipboard`): pasting a look onto footage must not change what it
sounds like; a paste replaces each sound clip's chain. **Saved looks** are chips after the five (`settings.looks`, the opaque
`Settings.looks` = `{ version: 1, looks: [{ id, name, color, grade, effects }] }`, read once and written through one write at a time
like the workspaces; `parseUserLooks` reads it field by field: a bad look costs only itself, numbers held to the engine's ranges,
unknown effects dropped, a chroma key whose colour the engine would refuse dropped (`validColor`, else the whole apply would fail),
at most 32 effects a look and 40 looks, names tidied as a workspace's, ≤ 24 characters, never a built-in look's or another's). A
saved chip is never natively disabled (`pending` instead): a disabled control may get no events in WebKit, and its menu must stay
reachable with nothing selected; its tooltip always ends in the right-click hint. *Save
look* (a ghost `Btn` after the chips, off with the reason: no picture selected, that look saved already, more than 32 effects, the
room) keeps the
selection's look as `Look N` and opens its name in place (selected, Enter names it, Escape keeps `Look N`, blur names it; a name that
cannot be used is said and Enter keeps the field open); a saved chip's right-click is Apply / Rename / Delete, Delete with an Undo
on its toast that puts it back where it was. A chip click says nothing when all went on (the chip lights).
**The Preview's off-playhead chip** ("Playhead is outside broll.mp4 · Go to clip", a HUD button beside the name of what is on screen, `Preview.svelte`
over pure `off-playhead.ts`): a look put on clips none of which the playhead is on sets `ui.lookOffPlayhead` (`{clipIds, epoch}`,
`null` when one is under it), `ui.selectionOffPlayhead` is the selected clip while the playhead is off it, and `ui.goToClip(id)` seeks
its first frame; `look-ops.test.ts` holds all three. **When it shows:** in Color and Motion (`PARKING_WORKSPACES`, where the picture
is the work) for as long as the selected *picture* is off the playhead — parking puts the playhead on a selection there, so this is
the playhead moved away on purpose or parking turned off; in **every** workspace only after a look landed off the playhead, until
the playhead is on one of its clips, the selection has left all of them, or the chip was pressed (that look's epoch is kept in the
Preview's module scope, since a workspace switch rebuilds the panel; a newer look is news again). So Edit is never nagged by a
selection alone, which is the point of a click that selects and nothing more. Never while playing (the playhead is passing over
clips). A look on several clips names the first in time and "and N more"; pressing it goes to that one and blurs the button (Space
stays the transport's). An effect added
from a tile brings an open Inspector to the front of its group (`workspace.surface`: a
closed one is not opened, a window of its own is not raised, and nothing happens when the Inspector is a tab of the library's own
group, which it would hide), and the Inspector's reveal scrolls to the effect's own row (`data-fx-row`), not only its section.
Everything is styled with the CSS-variable tokens directly (inline `style`), not Tailwind
utilities — **except what has to react to the pointer, because an inline style cannot say `:hover` and
an inline background beats any stylesheet rule**. `styles/controls.css` (imported by `layout.css`) holds
the shared controls as classes with attribute hooks: `.k-btn` (`Btn`: `data-variant` primary / agent /
secondary / ghost / destructive, `data-size`; a filled button steps to its 600 shade hovered and 700
pressed, ghost / secondary step up the surfaces, disabled is a plain outline in `text-disabled` rather than
a dimmed copy of the live look), `.k-ibtn` (`IconBtn`, the title bar's gear / bell / version chip and the
library rail: `aria-pressed` / `aria-selected` / `data-on` is the on state, `data-tone="quiet"` the rail's
muted rest, `data-accent` the version chip when an update waits; `IconBtn` writes `aria-pressed` only when
it is given `active`, since a plain icon button announced as "not pressed" reads as a switch; both default to **`type="button"`** — a bare `<button>` inside a `<form>` submits it, and Enter in the Save-as-template dialog's Name field pressed "Add control" — so a form's own Save says `type="submit"`, here with `form="<id>"` from the modal's footer) and `.k-tab`
(the workspace tabs). Everything else that is a plain `<button>` or `role=button` and keeps its colours
inline gets one **veil** (`--hover-fill` / `--press-fill`, an inset `box-shadow` of `text-primary` that
paints over any fill, because inline styles never set `box-shadow`), except the timeline clips, menu
rows and dockview's own controls (its close X has a hover of its own; matched by class-token start, `[class^='dv-']` / `[class*=' dv-']`, not a substring), and a disabled one falls back to `opacity:.5` with a `default` cursor (not
`not-allowed`: a red circle on a greyed Undo reads as an error) — a control that must stay legible when off
sets `opacity:1` itself (the context menu's rows, the transcript's cut lines, which used to be dimmed twice).
Dock tabs hover and press in `dockview-kerf.css`; a tab strip is 30 px, a tab's close X shows on hover or keyboard focus (`:focus-visible`) rather than on
the active tab all the time — dimmed to nothing, not hidden, so it stays in the accessibility tree, and without a pointer until it shows (Preview, Timeline and Library were one mis-click from gone; right-click on a tab still offers Close), and
a sash lights at 65 % amber after 0.1 s over its 8 px grip. A workspace tab's amber marker is a bar inset from the pill's corners, not an inset
shadow that curled up its sides. **One keyboard focus indicator**: `--focus-outline`
(2 px `kerf-400`, offset `--focus-offset`) from a zero-specificity `:where(button, summary, input, select,
textarea, a[href], [role=button], [role=tab])` rule in `layout.css`, inset in dense strips (the menu bar, the library rail, which clips an outset ring, dock
tabs — dockview's own was a 1 px outline in the divider colour, invisible), and a bordered wrapper around a bare
`<input>` (`.k-field`: the agent composer, the keyboard search) carries it while the *input* has keyboard focus (`:has(input:focus-visible)`, so the Queue button beside it does not ring the field too), and the slider thumb draws the
same colour and width as a ring (`--focus-ring`); `outline-ring/50` is gone from the base layer. **Toasts
are in the theme** (`ui/sonner`): Kerf's scheme (not the OS's, since `ModeWatcher` is not mounted), an
offset above the status bar, the menu's surface / shadow / radius, a ghost accent action instead of
sonner's inverse pill, and — one list shared with the notification log, `status-look.ts`: a circle-check, circle-x, triangle, info — a glyph and a 3 px edge in the kind's `-400` hue, with a 12 % wash of it over the toast for success / error / warning (`layout.css`; `status-look.test.ts` holds the stylesheet and both components to the list, and the contrast guard holds the text on those washes to 4.5:1). **An info notice is neutral**: it is Kerf talking (a locked track, a refusal, a hint), and cyan is the agent's, so its glyph and edge are `--info`, which is `--text-secondary` (it was `--agent-300`, so every refusal read as the agent's); and **what the agent did is a kind of its own**, `toast.agent` (a proposal arrived, the project it switched to, the ripple mode it
moved): the one kind drawn in the agent's cyan (`--agent-300`, the agent's 10 % wash, a `bot` glyph), recorded as `agent` in the log;
sonner has no type for it, so it is the class `k-agent-toast`, and its glyph is a component the toaster hands over when it mounts
(`useAgentGlyph`: the module does not import one itself, since bun's tests load it without Svelte). `status-look.test.ts` holds that only
the agent kind is cyan and that the three agent notices of `+page.svelte` use it. A toast's action (Undo, Review, Show in folder) is
`--toast-action` (kerf-300), held to 4.5:1 on every toast wash and the agent toast's title on its wash (`TOAST_WASHES` in
`theme-contrast.ts`): the old kerf-400 read 3.5:1 on Kerf Light's washes. A plain note is a speech bubble (`message-square`) in
the log, not the bell that opens the log. **Titles are their own items, not part of a clip.** `Timeline.overlays` has always
been timeline-level, and the UI now says so: the Timeline has a **titles lane**
(`T`, above V1; `data-title-lane`) where every title / lower-third / caption is a
block from `start` to `end` (generated captions dashed and dimmer; overlapping
items stack into rows via `packRows`). Click selects (`editor.selectOverlay`,
exclusive with the clip selection; click also seeks into the title), the body
drags in time, the 6px edges trim, with the clip drag's snapping (0 / playhead /
beats / every clip edge / other titles), Delete removes it, and one
`update_overlay` is written per gesture. A selected title makes the Inspector show
**that title's editor** (text, timing, position, size, colour, box, font, bold,
keyframes) *instead of* the clip sections; adding and captioning are the Titles tab's,
the lane's + and right-click menu's and the Edit menu's. The **Preview** draws an interactive box over each
title visible at the playhead (hidden while playing): drag to move, corner
handles to resize (scales `size` by the pointer's distance from the box centre),
Escape / pointercancel / blur abandon it, pointer capture holds it, local state
updates live and **one** backend edit lands on release. The box is laid out in
the engine's units: `cqh` against a size container covering the drawn picture,
centred on `(pos_x, pos_y)`, font `size` of the height, browser text metrics
standing in for drawtext's (the family the engine draws: the title's `font`, else — also when that one is
not installed — the shipped Geist, `'Geist Variable'` here), `boxborderw` as padding. **The box is as tall as the
string's ink**, as `drawtext`'s `text_h` is (`H` 0.71 of the font size in Geist, `x` 0.53, `Hxg` 0.87), not the
font's line height (1.30): the single line's `line-height` is the ink, with no explicit `height` (preflight's
`border-box` would swallow the box padding), and `inkBox` measures it with a canvas (`actualBoundingBoxAscent + Descent` at 100 px, cached,
not remembered while the face is still loading), `FALLBACK_INK` 0.9 where there is no canvas, and shifts the
ghost's glyphs from the line box's centre to the ink's, as the engine centres the ink at `(pos_x, pos_y)`; the headless
harness reads 0.71 / 0.54 / 0.88 for `H` / `x` / `Hxg`. It is aligned to within font-metric differences.
A **keyframed** title follows the Transform convention:
moving it keyframes the position at the playhead (`editor.moveOverlay`, updating
an existing keyframe within 20 ms, else inserting one carrying the opacity in
force), because the static `pos_x/pos_y` is not what an animated render reads;
resizing always writes the static `size`. Pure logic (box math, keyframe upsert,
row packing, snapping, span trim) is `src/lib/titles.ts`, bun-tested.

**A title is typed where it is drawn** (`Preview.svelte` over pure `title-editor.ts`). A double-click on a title's box, or
Enter on the selected box (the selected box is `role="button"`, `tabindex=0`; a click that does not drag leaves the keyboard on
it), opens a field over it in the title's font and size, everything selected. Keys typed there are the field's: the page's key
handler leaves a text field alone, so Space types a space, Delete and J / K / L edit the text, and the undo key undoes typing, not
the cut; a key that belongs to an input method's composition (`isComposing`, `keyCode` 229) is the IME's, Enter and Escape
included. It writes **ONE** edit when it is left — Enter, or focus going elsewhere in the window (a click on the transport, the
timeline, another panel: the edit lands before the click's own action) — and **none on Escape**; Enter and Escape give the
keyboard back to the box. **It opens on the text as it is drawn and writes nothing when that is left as it was** (`from` is
that text): a plain title stored with a break (an agent's `Name\nRole` through `add_text_overlay`) opens as its lines with every kind of break a line
feed and the controls but the tab dropped (`titleLinesText`), or, when it has a box, with the break as the
space drawtext draws and its other control characters but the tab dropped, as `clean_drawtext`'s arms do (`drawnTitleText`),
so no word gap is lost and no box is shown for a character never drawn; a preset's text and subtitle are each flattened as
`clean_text` draws them (`drawnPresetLine`: a control is a space, then a split on Rust's `char::is_whitespace` set — the
`White_Space` property, not JS `\s`, which also takes U+FEFF), so a break inside the text stays in the text, no word moves to the
subtitle, and an edit of the subtitle writes no space into the text. The Inspector's Text fields (a plain title's, a preset's
Text and Subtitle) show and compare against the same drawn text: an `<input>` given the stored text deleted the break.
**What the engine would refuse keeps the field open** with what was typed and the reason under it (a preset with no text, a
text or subtitle over 200 characters, `check_params`'s words, worked out before the field closes); Escape puts the title back.
A refusal that came from a blur gives the keyboard back to the field, so that note is true, unless focus went to another text
field. A window that loses focus keeps the field open (`document.hasFocus()` at the blur). It opens only while
the box is on screen (paused, no proposal previewed: `holdForPreview` says why otherwise) and goes, unwritten, with its box (a play
started without leaving it, the title gone under an undo or an agent's edit). **What the field may hold is what can be drawn:** a
plain title is **its lines** (`title-lines.ts`, kerf-core's `model/title_lines.rs`, replayed by `title-lines-corpus.test.ts` against a corpus the
engine writes): one `drawtext` per line, centred on the title's position at Kerf's own pitch (1.2 x the font size, a baseline 0.35 x below the
middle of its slot), at most 8 (`MAX_TITLE_LINES`; more are refused in the engine's words, `plainTitleRefusal`, and keep the field open), a
blank line between two holding its place and the blank edges drawing nothing. So the field of a title with no box is a `<textarea>` (sized by a hidden
copy of its text, lines centred) in which **Enter writes and Shift+Enter starts a line** (`onFieldKey`: `many`), and its box in the page
(`linesBox`, in `titles.ts`) is the lines' ink where the engine puts their baselines, not a box centred on the position. **A title with a box stays one
line, as it always was** (`titleHasBox`: a `bg` in a colour the engine reads, `titleDrawsBox` = `TextOverlay::draws_box` through `validColor`; one it cannot read is no box, so such a title is as many lines as its text says, in the page as in the render; the corpus pins both directions, `boxes`): its
field is one `<input>`, a pasted break the space the render draws (`plainTitleEdit`, whose test reads `text.rs`), with a note under it that a title
with a box has one line (`BOXED_TITLE_NOTE`). The engine refuses an edit that combines a box with more than one line (`check_lines`: "a title with a
box is one line: clear its box (bg) to put the text on several lines"), the Inspector's Text row says so for a boxed title that already has several lines,
and the browser harness refuses the same (`api.ts`). An animated **preset** title draws a second line only as its subtitle (`fade_up`,
`typewriter`, `lower_third`; not `word_pop`, by `list_svg_presets` and else that rule): its field is a two-row `<textarea>` placed
where the preset draws its text (`presetTextAnchor`: the lower third from 6 % across and its bar at 74 % down, the others centred,
from `presets.rs`' layout; `artworkPoint` fits the artwork into the title's box as the engine does), the first line the text and
the second the subtitle (Enter makes the second line while there is none, then keeps; a paste
of more lines folds into the second, each preset line being one line too, `clean_text`), written as one `update_svg_overlay` with
every parameter (`presetEdit`; no text is refused in the engine's words). A custom or template title's text is its source's or its
template controls' (the Inspector): no field. The Inspector's title Text is the same pair: a `<textarea>` of the title's lines (Enter starts a
line, the edit is written when the field is left) for a title with no box, an `<input>` for one with a box. The field counts as a page overlay for `routePreview`.

**Transform handles in the Preview** (`TransformHandles.svelte`, pure math in `transform-handles.ts`). The selected clip's
picture at the playhead (paused, not streaming, no proposal previewed, no trim monitor; not on a locked track, not a 360
reframe) gets a box drawn **where the export puts it**: the canvas is `renderCanvas` (`export_format` without options — the
delivery frame, else the first picture of the rendered cut, even sides, the delivery's fit), the box is
`layer-geometry.ts`, a faithful port of kerf-core's `layer_geometry.rs` (crop / fit / second scale / rotate / overlay
rounding, chroma grids, `pix_fmt_subsampling`) replayed against a Rust-written corpus (`core-render-plan.md`), at the
clip's picture at the playhead (`transformAt`, live behaviours included; a drag writes the pose under them, see below). A translucent picture of odd size has the box it has opaque (the geometry
resolves it; whether the GPU draws its pixels is the render's, `GpuCaps::translucent_odd`): opacity moves nothing; only a picture nothing draws (an empty
crop) has no box. **A stretched picture is placed with its stretch** (Scale X / Scale Y held off 1, or keyed to move;
`isStretched`): `layersAt` hands the geometry `placementOf` (`clip-placement.ts`) — the clip's fit order (`fitOrder` = `Clip::fit_order`:
a zoom in under Contain is the fit's own `scale`, a Cover picture with more to show is not cut first, so a squash under Cover is the
whole cover squashed) and, for a stretch that moves, the frame the still draws it on (`stretchFrameOf` = `engine::stretch_frame`, the clip
on its own) — so the box is the stretched picture where the file draws it, at the playhead's factor for a moving one (`pictureBox`
reads `LayerGeometry.stretch`). **An unstretched clip keeps the fit-then-zoom box** (`STILL`), exactly as before the stretch, but for one whose transform is animated, which is never padded to the frame (`sampledKeys` = `Keyed::SAMPLED`): a letterboxed picture at a pose that samples to the identity is its fitted box, where the file draws it, not the whole canvas. A
stretched picture is a snap target, has a motion path, and the click area is the box (`topLayerAt`: a squashed picture is found on
itself only, a click beside it reaches the clip below; the old `hitBox` that grew the unstretched box is gone). A gesture's ghost is
placed as the clip the edit would leave (`ghostGeometry`, `posedClip`: `poseTransform` on a copy, so a number keyed in the legacy
bundle is keyed there too; a zoom crossing 1 changes a stretched clip's order, a move or a zoom its moving frame); gestures snap
against the box pressed, as they always did. A box larger than the frame (a Contain zoom in, a stretched Cover clip) can put
handles off the panel, as it always could; the transport bar is a stacking context of its own above the pane (`data-transport`,
`position:relative; z-index:1`), so nothing an overlay draws past the frame (a box, a handle, a mask's puck, a motion path's dot) sits
over it or takes its clicks: Play is always clickable. Move, corner scale and rotate
write `pos_x` / `pos_y`, `scale`, `rotation` only, never the stretch (`toBase`, `scalePose` know `scale` only); an edge crops a
held stretch in place (`cropPose` shifts by the stretched picture's own axes) and not a moving one (`croppable`), or stretches it (below). **One picture gets no
box** (`Layer.unplaced`): a stretch that moves on a picture of odd height, whose last row the frame's `pad` covers or copies as the
clip's other filters fall (`engine-cli.md`, "The frame's `pad` and an odd picture"), so its bottom edge is not known to a row times the
factor: the handles show a note (*Moving stretch, odd-height picture: transform in the Inspector*, `TRANSFORM_REFUSED_UNPLACED`; the Inspector's stretch note says the same under *More*), it is no
snap target and has no motion path, and a click on it stops there (`onHitDown` selects it and starts no gesture; a locked layer still
passes the click through). When the clip under a picture is already selected, that clip's transform box sits above the hit layer, so a
press there is the box's and a drag moves the lower clip, as wherever two pictures overlap. The port's identity counts the stretch as
`Transform::is_identity` does (a bun test reads the struct's fields from `look.rs`). (A zoom in under Contain, and a Cover clip that zooms or pans, are one `scale` from the source in the file now
(`engine-cli.md`, "A zoom is part of the fit"): for an unstretched clip the port still places fit-then-zoom, within a pixel or two for
Contain and, for Cover, as the zoomed *frame* where the file has the larger cover cut by the canvas; a stretched clip is placed in its
order, so the same zoomed Cover clip's box jumps to the whole cover once a stretch is held on it.) A click on a picture selects the topmost clip under it (later video tracks
on top) and can carry straight into a move. Body = move, corners = scale about the centre, the knob = rotate, edges =
crop — only under a Contain fit with position / scale / rotation unkeyed, and it moves the scale and position so the rest
of the picture stays put (the export re-fits and re-centres a cropped window) — or stretch (Ctrl / Command + drag, or plain where an edge cannot crop; see **An edge stretches one axis**). Snapping (on with the timeline's snap
toggle, **Alt** inverts it, 6 px) puts an edge or the centre of the bounds on the frame's edges and centre lines, the
title-safe box and the platform chrome when the safe-area guides are drawn, and the other pictures' edges and centres;
scale also stops at 100 %; rotation lands on a right angle within 5°, **Shift** turns in 15° steps and keeps a move to one
axis — the tooltip names both with `settings.modLabel`. While held, the box is an exact ghost of the pose (D9: the picture
under it settles on release) with a readout (`· key` when a keyed number is moving). **One `setTransformAt` on release**
(`set_transform_at`: a keyed number keyed at the playhead, the rest static — one revision even when position x is keyed
and y is not) at `keyTime` — the unrounded clip-local playhead, the moment the pose is sampled at (a 1 ms grid can land
after it, where a hold still reads the old value); the Inspector's keyed writes use it too, so both hit one key. Only a
number whose value, rounded as the gesture writes it, differs from the start is sent, so the other axis of a Shift move
gets no key and a drag back to the start writes nothing; Escape / pointercancel / lost capture / blur abandon it.
The handles count as page overlays for `routePreview` (`handles`), so on an X11 child-window surface the frame falls back
to the JPEG while they show (a click on the surface itself never reaches the page there: select the clip in the timeline);
under a transparent webview they draw over the surface.

**An edge stretches one axis** (UI-STRETCH; `stretchPose`, `edgeAxis`, `stretchReach`, `primaryHeld` in `transform-handles.ts`, the drag kind
`'stretch'`): the left and right edges write Scale X, the top and bottom Scale Y, along the picture's OWN axis and about the box's centre as a
corner scales — the opposite edge goes the same distance the other way, so a drag writes ONE number and position, zoom, turn and crop stay
(a keyed position is not keyed by it). The pointer is read in the box's own frame (`toLocal`), so 100 px along a 30° axis is the factor
`(w/2 + 100) / (w/2)`, 100 px across it nothing, and a screen-horizontal drag counts its projection. The factor is the pointer's distance
from the centre along that axis against the press's (a press a pixel or two off the edge does not jump; one under 1 px from the centre
writes nothing), multiplied into the stretch the pose has (held, or a keyed one sampled at the playhead, `stretchOf`), held to `MIN_STRETCH`
(0.01) ..= `MAX_STRETCH` (10), a pointer taken across the centre leaving the least. Snapping is the corners' (6 px, **Alt** inverts): the
stretch stops at none (1, the detent writes exactly 1, which clears a held one; not where the unstretched picture has no box where a stretch
puts it, `stretchRests`: under a Fill & crop frame its picture overflows, placement is the frame's window at exactly 1 and the whole cover either
side, so the stop is skipped and the ghost does not flash the window as the drag crosses 1 — the way back to none there is the rows'
double-click or *Reset stretch*, though a pointer that lands on 1.0000 by chance still writes it) and an edge of the bounds stops on a frame, safe-area or
other picture's line, solved on the bounds' half extents as the factor grows (`reach * factor + keep` along each frame axis, so a quarter-turned
picture reaches the horizontal lines with its width); of two lines equally near the one on the dragged edge's side gets the guide. **Shift does
nothing** on a stretch, as on a corner. The ghost is `ghostGeometry` of the clip as the edit would leave it, the readout `Scale X 150%` (`· key`
for a keyed axis), and one `set_transform_at` lands on release (`scale_x` / `scale_y` only, and only when it differs from the start at four
decimals; a keyed axis a key at `keyTime`, else its static value), Escape / pointercancel / lost capture / blur abandon it like every handle
gesture. **Which edge is which**: an edge that can crop still crops, with the same hollow grip and the same gesture, untouched; **Ctrl
(Command on a Mac) + drag** stretches instead. What a press does is decided by the press's own modifiers and nothing remembered: `edgeKind` is
`edgePress(crop, stretchable, primaryHeld(the pointerdown event))`, so a Ctrl released while the listeners were away (`active` goes false for a
play or a proposal's preview, and the window listeners unmount with it) cannot turn a plain press on a crop grip into a stretch. The solid look
of the four grips while the key is down (`edgeLook`) is only the hint ahead of a press: `primary` follows `keydowncapture` / `keyupcapture` and
every pointer move over the layer (so it is right again as soon as the pointer moves), is cleared by a blur and whenever `active` goes false, and
a grip being dragged keeps its kind (the crop grip must stay mounted under the pointer); an edge that cannot crop (a Fill & crop frame, position / scale / rotation keyed or moved by a behaviour, a stretch that moves) is a solid
stretch grip with no modifier. The box's tooltip says which (`…an edge to crop; Ctrl-drag an edge to stretch`, or `…an edge to stretch`).
**Where the box is not the picture there is no stretch edge** (`stretchReach`): `placementOf` places an unstretched clip as the plain still and a
stretched one in its fit order, which differ under a Fill & crop frame the picture overflows (the unstretched box is the frame's window, the
stretched one the whole cover), so the edge would run off from the pointer at the first pixel. The probe stretches each axis by a quarter through
`ghostGeometry` and asks the box to follow on that axis (and keep its other side) within 3 px + 0.5 %, so a Contain or blurred clip, a zoomed, a
turned and a stretched one pass and a 16:9 clip in a 9:16 Fill & crop frame, unstretched or only zoomed, does not: the Inspector's Scale X / Y
write its first stretch, after which its box is the whole cover (its edges may lie beyond the panel, as the corners' always could). Nothing
in how an unstretched clip is placed, snapped or cropped is touched (`placementOf`, `layersAt`, `cropPose`, the snapping and the acceptance
tests below are as they were).

Not done: a box on a moving stretch's odd-height picture
(`Layer.unplaced`), an edge stretch on touch or a pen (the gesture is a modifier plus a drag, and there is no key to hold on those: the Inspector's rows
are their way), a live GPU picture during the drag (A3), and **every clip in its fit order with its handles in reach**: an
unstretched clip's box is still fit-then-zoom, so a zoomed Fill & crop clip's box is the frame's window where the still draws the
whole cover, and it jumps to the cover once a stretch is held on it; a box larger than the frame can put handles off the panel. A
package that places every clip in its order (`placementOf` as `stillPlacementOf`, which the mask handles already use) and keeps the handles reachable must pass, besides
`transform-handles.test.ts`' "gestures on an ordinary clip write what they always did": (1) snapping against a whole-pixel ghost
box must not write rounding noise (a full-frame Contain clip released in the 100 % detent writes nothing, not 1.0008; a centred PiP
dragged away and back writes nothing, not `{pos_x: 0.0008, pos_y: 0.0016}`; an unchanged edit writes no revision and no key); (2) a
crop handle must stay mounted while its edge leaves the frame, so the crop is still written on release; (3) clamped corners must not
stack on the box centre when it sits on a frame edge (zoom = start·d1/d0 with d0 near 0 jumped to 724 % for 5 px); (4) a clip just
off the frame must still be grabbable in the pane's side space (no frame-sized clip of the move area); (5) every full-frame clip's
rotate knob and stem stay where they are (a tried version moved it 6 px and lost the stem).

**Motion presets** (B8a) are the library's **Motion** tab (`MotionTab.svelte`, rail icon `move`, between Transitions and Audio; the Motion
workspace opens on it; its Mode / Length / Strength are fields with the label above, not a label column, because beside the 40 px rail a
label column left Strength 36-96 px of track and wrapped *Replace* at the narrowest — the track is now 108-168 px and starts where the
chips do, its gap and the half-thumb inset taken back; Length is the Inspector's 28 px mono field), a tab of its own rather than a group in Effects because it is a third kind of thing a click writes (keys on the
transform numbers, which neither a look nor an effect chain nor a transition is), has options of its own, and 23 tiles would have swamped
Effects. Three groups, **Entrance / Exit / Emphasis** (`MOTION_GROUPS` in `motion-ui.ts`), each preset a `Tile` named by its label with the
hint, the length and where it lands in its tooltip (`presetTip`); the list is `listMotionPresets()` (the backend's, the page's
`motionPresets()` until it answers). A click is `applyMotion(preset)` (`ops.ts`) — one `apply_motion_preset` edit for every selected
**picture** clip (`motionTargets`: a clip on an audio track is left out, since the core would refuse the whole call, and a linked picture
is selected with its sound), through `holdForPreview` and `report` like any edit; the tiles are off with a `Hint` saying why when nothing
or only sounds are selected (`motionReason`). The options above the tiles are `ui.motionMode` (Add, the default: keeps the clip's own
animation outside the window; Replace), `ui.motionLength` (the kit's `NumberField` with `MOTION_LENGTH`: blank = the preset's own, a number held to a hundredth of a second, arrows a tenth; an exit still ends at the clip's end)
and `ui.motionIntensity` (a `SliderRow`, 0.25 to 2); they outlive the tab and are what every click sends (`motionOptions` leaves the
defaults out). A **fourth group, Behaviours** (B8b), is five tiles (Sway, Breathe, Spin, Drift, Shake): a click is `addBehavior(kind)`
(`ops.ts`) — the kind at its starting numbers appended to each selected **picture** clip's behaviours, through `holdForPreview` and
`report`, off with the same reason as the presets; Mode, Length and Strength are the presets' and do not apply. Clips that carry the same
list are **one** `set_behaviors` edit (the usual case, none having any); clips that differ (`additions` groups them by list) are one edit per
distinct list, since the command replaces one list on all its clips; a clip already at 8 refuses the lot with a notice, as the backend would. The one thing said afterwards, in a toast, is a window a clip cut short (`clampedNotice`, from the windows the command
returns). The clip's context menu has **Motion presets…** (not a submenu: context menus are flat lists) which opens the panel, the tab and
the rail. The browser harness runs the same presets through `motion-presets.ts` (a port of kerf-core's table, window rules and
`apply_motion`, replayed bit for bit over `fixtures/motion-presets-corpus.json` by `motion-presets.test.ts`, which also holds the labels and
hints to the Rust table) and records `Apply motion preset Pop in (3 clips)` as one revision.

**Live behaviours in the TS mirror** (B8b). `behaviors.ts` is the faithful port of `model/behavior.rs` (the five closed forms, `u32`
seed hash with `Math.imul`, limits, `sanitized` / `isNeutral` / `behaviorProblem`, `shifted` / `rebaseBehaviors`); `behavior-ops.ts` of
`Clip::bake_behaviors` and `Project::set_behaviors` / `bake_behaviors` (the harness's `set_behaviors` / `bake_behaviors`, with the
backend's labels, refusals and all-or-nothing); both are replayed over `fixtures/behaviors-corpus.json` (written by kerf-core) by
`behaviors.test.ts`: limits, shake table, seed phases, base and picture poses at moments of 12 clips plus the flags built on them, what is
held and what is refused, rebase vectors (via `rebaseAnimation`) and bake vectors with the exact words of the refusals (a pose is read
to a billionth: Rust's `sin` and V8's differ by an ulp). **The resolver has the core's two views**: `channels.ts` `propertyAt` /
`transformAt` are the *picture* (keys or the static value, behaviours on top), `baseAt` / `baseTransformAt` the *pose* without them, and
`isDriven` / `transformAnimated` (keyed or behaved) are `Clip::is_driven` / `is_animated` while `transformKeyed` is the keys alone (what
routes an Inspector edit). **Every edit that writes keys samples the base**: `poseTransform`, the harness's `addKeyframe`,
`motion-presets.ts`, `rebaseAnimation` (which also shifts each behaviour's `phase` by the cut) and `motion-path.ts` (which reads
`propertyCurve` / `staticValue` and never the picture). The Inspector's Transform sliders and their keyed writes show and write the
base too, so a sway does not make the numbers swim.

**Behaviours in the Preview.** The transform box is drawn **at the picture** (`layersAt`: `Layer.pose` is `transformAt`, behaviours
included, so the box follows the wobble exactly as the frame does; `Layer.base` is the pose they ride on), the gesture is worked
out there (the ghost follows the pointer), and what is written is `toBase(layer, patch)`: a position and a rotation less what the
behaviours add at the playhead, a zoom divided by the factor a breath multiplies it by — a drag moves the pose and the behaviour
goes on moving it. The readout shows the pose's numbers, as the Inspector does; a clip a behaviour moves is not cropped in place
(`croppable` counts `isDriven`). **The motion path draws the base keyed path**: its curve, dots and ticks are the keys' (a behaviour is
not a key and has no dot), the frame's shift is still the geometry's rounding only (it is made from the picture's pose, since the box
is), so the box visibly leaves the path by what the behaviours add; a drag of a dot writes keyed numbers with no wobble in them. A clip
with only behaviours and no position keys has no path.

**The motion path** (`MotionPath.svelte`, mounted beside the handles with the same `active` — so hidden while playing, streaming,
previewing a proposal or in the trim monitor — pure math in `motion-path.ts`; **View › Motion path**, `view.motionPath`, no
default key, `ui.motionPath`, on by default and remembered in `localStorage` like the overview strip). While **one** picture is
selected under the playhead, not on a locked track, and its position is keyed (`pos_x` or `pos_y`, a track or the legacy bundle:
`positionKeyed` over `channels.ts`' resolver) the Preview draws where its centre goes over the clip's whole duration: the eased
polyline of both numbers (`propertyCurve`, the curve every renderer draws; a hold is the straight jump) sampled every frame (every
few on a long clip, `MAX_SAMPLES`), in the canvas the handles use. A position is a fraction of the frame from its centre, and
`PathFrame.shift` adds what the integer geometry does to the box's centre at the playhead (overlay's even rounding, a letterbox's
odd pixel) so the path meets the transform box exactly there and stays smooth elsewhere. **A position key is the union of the two
numbers' key times** (a dot each, `pathKeys`; the number with no key at that moment is read off its curve); the key within a
frame of the playhead is the lit one (`hereKey`). Tick marks across the path at equal steps of time (`pathTicks`, a frame
apart, or every few on a long clip) make the easing visible as spacing: close where the clip is slow, wide where it is fast; none
at a dot or where it stands still. **Click a dot** seeks to the key (exactly; a key at the clip's very end goes to its last
frame, still inside the clip: `seekTarget`). **Drag a dot** moves that key (`dragKey`: `movePose` of the transform handles on a
point, so the same snapping — frame edges and centre lines, the title-safe box and chrome while the guides are drawn, the other
pictures, 6 px, **Alt** inverts, the timeline's snap toggle — and **Shift** to one axis; snapped and written in the frame's own
units, so a centre line is position 0 and not the playhead's rounding), one `set_property_tracks` edit on release
(`moveKeyTracks`), nothing written for a drag that moves nothing, Escape / pointercancel / lost capture / blur abandon it
(`beginDrag`). While held the path and dots redraw from the clip as the edit would leave it (`withTracks`, the resolver's
replace-a-track rule), with the transform handles' snap guides and readout; the transform box itself settles on release. Only
the numbers that moved are written: a number with a key there takes the value (how it leaves kept; a key it had none at splits
the segment, `upsertKey`), a number the legacy bundle drives is **detached alone** (its track appears, the other four numbers
stay in the bundle), and a number **nobody keys** that a free drag moves is keyed at every position key, holding its value
everywhere but the dragged one, with the other number's easing, so the rest of the path stays put (Shift keeps it unkeyed).
Dragging a dot that is a key of one number only moves the neighbouring dots that are keys of the other number too, as their
value is read off the changed curve. **Double-click the path** keys every keyed position number at the nearest frame of the
cut (`nearestOnPath`, `snapKeyTime`, `addKeyTracks`: the value its curve has there, splitting the segment, so the shape stays)
in one edit; a number that is not keyed stays so. The dots are buttons named `Position key at <time>` (Enter / Space seek).
The path counts as a page overlay for `routePreview` like the handles. The harness's starter cut moves the b-roll clip
(position keyed on both numbers at different moments, scale 40 %) so the path is there to see.

**Mask handles in the Preview** (`MaskHandles.svelte`, pure math in `mask-handles.ts`, mounted after the transform handles and
the motion path with the same `active`). The selected picture under the playhead, when it has a mask and is not on a locked
track, shows its mask on the picture the mask is cut on: its fractions are of the picture the clip's chain hands the mask's
`geq` — after the crop, the fit and the clip's own zoom, before the rotation (`video_chain.rs`, `still_graph.rs`) — so the frame is
the picture box of the still's own placement (`maskGeometry` = `stillPlacementOf`: the pose, the keyed numbers, the clip's fit order, a
moving stretch's frame), turned with it (`maskFrame`) — the transform handles' box (`Layer.box`) for a clip fitted then zoomed or stretched, but
not for an unstretched one in its `Folded` order (a zoom in under Contain: up to 2 px off) or its `Uncropped` order (refused below), where the
handles keep fit-then-zoom — except a letterboxed layer with an unanimated identity transform, whose picture is padded to the whole canvas
before the mask is cut (the frame is then the layer). Where the page
cannot put the handles on the box the export cuts the mask on *and* the paused picture shows it on, it draws none (below). A moved, scaled, cropped or turned clip carries its mask
with it, and the delivery fit is the geometry's. The outline is drawn with the inner edge of its feather dashed (where the mask is
fully kept, `1 - feather` of the way out, as the `geq` measures it: `max` of the axes for a rectangle, `hypot` for an ellipse,
`shapeDistance`). **The centre puck moves it**, **an edge handle sizes it** (the opposite edge stays; **Shift** sizes about the
centre and keeps a move to one axis), **the feather knob** softens it: it is measured on the mask's vertical axis, at the
feather's inner edge (`1 - feather` of the half-height up, that edge for both shapes), and drawn `FEATHER_KNOB_OFFSET` (16 px)
right of that point so it stays clear of the top edge handle at no feather and of the puck at full feather — on a mask under
`KNOB_CLEAR_HALF_WIDTH` (28 px) a side on screen, past its right edge instead, clear of that edge handle (`featherKnobOffset`); dragged along its
axis (down softer, up harder, across nothing), measured from where the press began so a press beside it does not jump; snapping (the timeline's toggle, **Alt** inverts, 6 px) brings the
centre or an edge onto the picture's edges and centre lines and the feather onto a hard edge; a side is held to the engine's
`0.01..=2`, the centre to the picture. While held the outline is a ghost of the numbers, the part the mask cuts away shaded
(outside the shape, or inside it when **inverted**), with the transform handles' snap guides and a readout (`· key` when a keyed
number moves), and on the GPU route a `maskDraft` of the unkeyed numbers that moved. **One edit on release** (`maskWrite`): only
numbers that changed (rounded to four places, as the transform handles write), the static mask (`set_mask`, built on the clip's
own) for those that are not keyed, a key at `keyTime` (`set_property_tracks`, `upsertKey`) for those that are, and the pair as
**one** `apply_edits` revision when a gesture moved one of each; Escape / pointercancel / lost capture / blur abandon it
(`beginDrag`), as do the clip leaving the playhead mid-gesture and the Preview unmounting mid-drag (a teardown effect; the
gesture's bookkeeping is `MaskGesture`, which ends once and clears its draft when abandoned). **Precedence:** title boxes and the title field are above the
mask handles, the mask handles above the transform handles; only the puck, the edge handles and the knob take the pointer, so a
drag anywhere else on the picture still moves the clip (a mask handle wins where it sits on a crop handle). **Refused, not
guessed** — no handles, only a note to set the mask in the Inspector (`maskRefusal`). (A **stretched** clip is placed: a stretch that
holds still is drawn before the mask is cut, so the frame is the stretched picture, the transform box; one that moves after it, the masked
picture stretched about its frame's centre, so the frame is that whole picture times the factor, `maskFrame` = `LayerGeometry::mask_box`:
the box, and on an odd picture one pixel times the factor past its right / bottom edge, which `pad` covers or copies after the mask —
`video_chain.rs`, `still_graph.rs`; a bun test pins the order; rendered within the `geq`'s pixel-index edges, 1.3 px. A moving stretch is
`Fitted`, so the zoom rule below skips it; a held one is refused by that rule exactly where `fit_order` makes it `Uncropped`.) **A clip whose transform is animated is placed** (a transform number keyed, the stretch's included, or moved by a behaviour, `Clip::is_animated` = `transformAnimated`, pinned by a bun test reading `clip.rs` / `channels.rs`): no renderer pads it (the export's `geom_identity = t.is_identity() && !anim`, and the scrubbed still and the plan's still mode follow it, `Keyed::SAMPLED`; `engine-cli.md`, "The still pads a clip as the export does"), so its mask is cut on the fitted picture even where its pose samples to the identity, where the unanimated clip's is the padded layer (720x540 in 640x360: mask `x` 0.5, width 0.5 is 200..440 of the row, 160..480 padded; 1440x1080 in 1920x1080: 600..1320, 480..1440 padded).

**The sampled order** (`Keyed::SAMPLED`, all four of scale / rotation / rotates / opacity false): the planner keys a layer only for an animated clip, `Keyed { opacity: keyed opacity, ..SAMPLED }`, and the still resolves it as every clip it draws: the pose sampled at `t - timeline_start` (clamped at 0, `transformAt` with the behaviours), crop, the fit's `scale`, then no `pad` / matte (it stays the picture), the clip's zoom as a static `scale` in its `fit_order`, the moving stretch's frame, a static `rotate` (the tight box of the turned picture, not the keyed `hypot` one), and the overlay at `(frame - layer)/2 + pos * frame` truncated and rounded to even. The page ports it as `stillPlacementOf` (`clip-placement.ts`: `sampledKeys`, `fitOrder`, `stretchFrameOf`) and the mask reads it through `maskGeometry`, whatever the clip, so `maskFrame` is the engine's `LayerGeometry::mask_box` for every clip, a `Folded` one included (under the old fit-then-zoom its frame was up to 2 px off). The Rust side writes `fixtures/sampled-placement-corpus.json` (`layer_geometry/sampled_corpus.rs`: ~670 planner-placed clips, hand-made and seeded random, keyed zoom / position / rotation / opacity, the legacy bundle, behaviours, crop, a held and a moving stretch, clips that start late (the keys and behaviours are on the clip's own clock, `keyTime`) and play at another speed or reversed, odd sizes, several canvases, `Contain` / `Cover` / `Blur`; it asserts the planner keys a layer exactly when `is_animated`) and `sampled-placement.test.ts` replays it: the pose, the keyed numbers, the order, the layer's box and the mask's. The corpus holds the blessing machine's libm's poses, so its freshness test compares **numerically** (`1e-9` relative; shape, strings and integers exactly) as the behaviours corpus does, a test shows that another libm (`with_libm_ulps`) moves no integer in it, and the replay reads every integer box exactly and only an angle, a pose number and a moving stretch's factor to that tolerance. Mutating the port (no `SAMPLED`, no order, a `keyTime` that ignores the clip's start) fails 583, 78 and 190 of the cases. **Not placed, not refused:** a zoom or a position that moves is drawn by the engine through a sub-pixel `perspective` on a canvas-sized frame (`Placed`); the page's integer geometry is within 3 px of it (measured: up to 2.5 px, p99 2.3, over 200k cases), the tolerance the transform handles have.

**Refused, still** (`maskRefusal`, `MASK_REFUSED_ZOOMED`): a Fill & crop picture of the frame's own shape held zoomed in (`FitOrder::Uncropped`: the cover is cut to a window around the overlay's reach, `bound_crop`, before the mask is laid over it, which the page does not work out; `coverOverflows` and `heldScale` ported, `coverOverflows` reading the crop alone as `cover_overflows` does, the stretch neutral). The refusal is exactly `fit_order == Uncropped` over the corpus (a bun test), so there is no other. An unknown pixel format with a crop that rounds differently across chroma grids is refused by the engine and placed on 4:2:0 here, as the transform handles do. The handles count as page overlays for `routePreview`. Besides the geometry (`maskGeometry`, `pictureBox`, `resolveLayer`), `maskRefusal` reads the transform (`isStretched`, `heldScale`, `coverOverflows`).


**The delivery frame has a frame rate** (`Delivery.fps`, optional, 1..240): what exports, the playback and the stills default
to, instead of the first clip's (arbitrary in mixed footage). It is part of the frame, so it is chosen where the frame
is: the toolbar menu lists *Frame rate: Footage’s rate / 23.976 / 24 / 25 / 29.97 / 30 / 50 / 59.94 / 60 fps*
(`rateChoices`, the project's ticked, one it lacks added; only with a frame set, as the fit rows are) and View › Project frame
rate has the same as a radio group (`deliveryFps` `MenuCommand`, off without a frame with the reason, and while previewing),
both through `setDeliveryFps` in `menu-commands.ts`, which keeps the frame and sets the rate in one edit. The button reads
`Frame: 9:16 · 50 fps` once a rate is set (`deliveryLabel`; the tip says it too). **A new shape keeps the rate** (`keepRate` in
`setDeliveryPreset`: `set_delivery_format` takes the rate with the frame, so a call without it clears it); picking *Footage*
clears the frame and its rate. `delivery-formats.ts` mirrors `check_delivery_fps` (`checkDeliveryFps`: the range, and
`29.97` made `30000/1001`) for the browser harness, whose `setDeliveryFormat` refuses and normalises like the backend and
writes the backend's history label (`deliverLabel`); `sameRate` compares a typed and a stored NTSC rate. The
rate is the cut's everywhere the page counts frames: `timelineFps` / `renderedFps` (`timecode.ts`) return it ahead of any
clip's (a stored value out of range is ignored, as `Delivery::rate()` ignores it), so timecode, frame-quantized gestures, the
playback ladder and the status bar's `50 fps · 1080×1920` follow. The Deliver panel's *Frame rate* select (`rateOptions`) sets it — *Footage's rate (24 fps)* first, then the rates —
and is off, with the reason, while the project follows the footage (a rate belongs to a frame). **The export dialog**: its Frame rate
select's *Source* reads *Project rate (50 fps)* when the frame states one (`frameRateOptions(fps, projectFps)`, with a line under
it, as the resolution's *Project frame*), `initialExport` starts a project with a rate on *that* instead of the preset's own
(the social presets say 30, which would override the rate the user set), and the remembered draft is dropped when the
rate changed (`frameKey` carries `@fps`, only when set, so other keys are unchanged).

The timeline toolbar carries the **Frame button** (`Frame: Footage` / `Frame: 9:16`, a menu headed *Project frame*; also View › Project frame; Footage / 16:9 / 9:16 / 1:1 / 4:5,
from `src/lib/delivery-formats.ts`, bun-tested; with a frame set the toolbar's menu adds *Footage: fill & crop / fit &
letterbox / fit & blurred fill*, `DELIVERY_FITS` through `setDeliveryFit` in `menu-commands.ts`, which keeps the frame and
changes `fit`; the export dialog's fit select offers the same three, `FITS`, named by `fitName` so all three places say *Fill & crop* / *Fit & letterbox* / *Fit & blurred fill*) that sets `Timeline.format` — the
preview pane then *is* that frame (sized with `100cqh` container units so a 1:1
frame is height-bound in a wide pane, not squashed), and for a vertical or square
delivery it draws **safe-area guides** (the platform's top strip / caption rail /
action column, plus a title-safe box; `settings.safeAreas`, **off by default**, toggled from
Settings › Preview or the preview context menu, which both write the same
persisted `Settings.safe_areas` — it is held process-wide in `settings.rs`
rather than in the engine, since nothing in kerf-core cares about it). Every shape ticked under **Shapes to write**
(`ui.deliverShapes`) that is not the frame's own draws a **shape guide** over the picture the cut renders (the canvas,
letterboxed as the handles' is), read from what the export is handed (`formatsFor`: each shape's frame *and its fit*, which
`Timeline::for_delivery` keeps). A **Fill & crop** shape (`cover`: 9:16, 1:1, 4:5) is a dashed window, `9:16 · cropped`: the centred
window of that shape a shot filling the frame keeps — smart crop moves it per shot and titles are laid out again for the shape,
so it is a guide to keep a face or a caption inside the file, not each shot's crop. A **Fit** shape (`contain`: 16:9, or a blurred
fill) keeps the whole picture with bars, so it has no window, only a label at the top right (`16:9 · whole frame, with bars`). The
labels are one column at the top right, placed under the HUD's measured height (its chips wrap to more rows in a narrow pane:
the off-playhead chip, the analysis and proxy pills), never offset from a window's own top; a window's label carries a sample of
the line it is drawn in (dashed, dotted, solid, in order) (`shape-guides.ts`). The guides are drawn **only while paused** (not playing, not
streaming) and count as page overlays for `routePreview` only then, so ticking a shape never sends the GPU preview or GPU playback
to the JPEG during a play. The export dialog's "Source" resolution relabels to
**Project frame (WxH)** so the two surfaces cannot silently disagree. The dialog
is **preset → destination → shapes to write → picture → sound → platform check → Advanced encoding** (the preset select is grouped Video / Social / Master / Audio, each described in a plain sentence of what you get and what it costs — `presetsByGroup`), with a
`Quality` select of three named CRF points (Smaller file / Balanced / Higher
quality, derived from the codec's CRF range) standing in for the encoder; the
codec, rate control, tune/profile/pixel format, audio codec and container knobs
all live behind one **Advanced encoding** disclosure (an `InspectorSection` whose right-hand summary is the settings in one
line, `buildSummary`, which says a format once — `GIF`, not `GIF · GIF` — and holds the *ffmpeg command* as a nested one), and a CRF typed there
reads back as `Custom` in the select. **The dialog is drawn from the shared kit, not from controls of its own** (S-H4: it had
32 px native selects with the browser's chevron beside the kit's 28 px `.k-select`, a 233 px loudness select that started at another x, a checkbox
at the far right where `.k-check` puts the box first, a native `<details>` ▶ next to the Inspector's chevron, and ⚠ / ▸ typed as text): every
row is a `FormRow` — one label column (`FORM_LABEL_W`, 120 px) and one control column, every select starting at the same x and 28 px
tall, a hint under its control and never beside or under the name — selects are `class="k-select"`, a box is a `CheckRow`, the rate
control is `ChoiceChips`, a `SliderRow` starts its track where the control column does (`FORM_SLIDER_LABEL_W`: the row keeps only its 8 px gap, the thumb's room at the ends is taken back into it, so its label column is short of the control column by that), the custom size is two
`NumberField`s, paths use the kit's 28 px field recipe in the mono face, disclosures are `InspectorSection`, alerts are `Icon alert-triangle`; `export-dialog-kit.test.ts`
holds it (no `selectCss`, no 32 px, no `<details>`, no `⚠▸▾▶`, no hand-drawn button). The *Project frame* row at the top of Picture is read-only
(`frameLine`) and says where it is set and that the rows below change this export only. **A run's end stays in the dialog**: it does not close on
success but shows the result (`ExportOutcomes`: the file, its size and length, *Show in folder*, what the file measured) with *Export again* /
*Done* (focus on Done); a failure shows its reason in a strip above the footer with *Dismiss*, and the dialog opened later shows what
arrived since it opened, so a run that ends while the dialog was closed lands on the result when it is reopened; older exports are a closed *Recent exports*
disclosure. A stop the user asked for records nothing. Loudness normalization sits beside
`Include audio` rather than in Advanced, because for the social-video user it is
a polish switch, not an encoder setting. It is a **select of targets** — Off /
YouTube −14 / Spotify −14 / Apple −16 / Broadcast −23 LUFS (`LOUDNESS_TARGETS`, all
−1 dBTP) — writing `ExportOptions.loudness`; the old `loudnorm` boolean is the YouTube
target and `loudness` wins over it exactly as in the engine (`loudnessChoice`), and
`withLoudness` clears the flag in the same move so Off cannot be turned back into YouTube
by a flag left set. The chosen target also reads in the summary line (`… · AAC 192k · -16 LUFS`).
With a target, **Keep the dynamics** writes `ExportOptions.loudness_static` (one measured gain and a
true-peak limiter instead of `loudnorm`; the hint under it says which). The Mixer's master FX popover has a
**True peak** toggle beside the limiter (`setMasterTruePeak`, dimmed while the limiter is off; export-only —
the preview's limiter is the same either way, and `fxSummary` does not mention it).
The clip menu offers **Sync by audio** when exactly two clips are selected and one is right-clicked:
`audio-sync.ts` `syncOffer` greys it with the backend's refusals (no sound, speed ≠ 1, linked to each other,
both on one track, the clicked clip's or a partner's track locked); `editor.syncByAudio` moves the clicked
clip to the other (`describeSync` toast, and a **Move anyway** action — `force`, which applies the
measurement just made — for a match that was not reliable). A sync queued behind another job shows a
toast with Cancel (`onAudioSyncProgress` / `cancelAudioSync`; the cancelled rejection stays quiet). The harness answers as if both
recordings started together.
The options are remembered for the session (`export-draft.ts`: `ui.exportDraft`, written when the
dialog closes, restored by `restoreDraft` unless the project has been re-cut for another frame since —
a remembered 9:16 preset must not open on a 16:9 cut — and dropped by `ui.projectReplaced()` when a
project is opened or created), and a click on the scrim does not close the
dialog (Esc, Cancel and ✕ do). The frame-rate select is `frameRateOptions(fps)`: `FRAME_RATES`
(15 / 12 / 10 are the GIF's) plus the current value when the list lacks it, never a blank select.
The **Platform check** (`Readiness`, over the pure `platform-verdict.ts`) is for a *video
export of a cut with a picture* and says nothing otherwise: `judgeable` is false for audio
containers, a GIF and a cut with no video clip, and the verdict is `null` for a cut with
no length (the dialog and the Deliver panel both gate on it). With **no shape ticked** it is
one neutral line stating the file and where it already fits — "1920×1080, 16:9, 0:20. Fine for
YouTube and the web. For Reels, Shorts or TikTok, tick 9:16 under Shapes to write." (the length is `m:ss`, `lengthClock`, rounded exactly as the platform messages round it, so "3:01" never sits beside "3:01 is over …" for a 180.6 s cut — a timecode there ("00:03:00:18 long") would not match the backend's limit wording; the Deliver panel's *Length* row shows the exact timecode and this `m:ss` beside it;
the platforms are the ones whose check had no `shape` issue at that
frame, so a 1:1 cut is "fine for YouTube Shorts and Instagram feed" and never told it is
letterboxed) — and amber / red appear only for a *length* limit of a platform that frame is made for
(the reach warning, the hard cap, the minimum). A low resolution (one tip for the frame, naming every
platform that would upscale it, and the size they are made for) and the muted-feed captions tip are folded tips, never amber (the
captions tip is not given for YouTube). With **shapes ticked**
each file is a row ("9:16 · Ready for Instagram Reels · YouTube Shorts · TikTok", then its length
problems), judged only for the platforms that take that shape, and the single-file line is gone.
The one shape sentence — "Instagram Reels, YouTube Shorts and TikTok are vertical (9:16). This 16:9
cut would be letterboxed. Tick 9:16 under Shapes to write for a vertical version." — appears only
when the *project* is cut for a shape and the file the options write is wider (a 9:16 project sent
through "Web 1080p"), naming the platforms that frame is for; a landscape project exported 9:16 is
a reframe the user asked for and says nothing. The check is judged at the frame the render
will produce (`opts.resolution`, else the project's) and the length it will write (the marked In → out
when chosen): `platform_check(width, height, range)` answers a `PlatformReport` — the targets *and*
the `CutSummary` they judged, so the line states the file's real frame and length, not a second reading.
Rust summarises the range on the *sliced* timeline the export builds (`Project::cut_summary_in`), so the
frame, sound and titles are those of the span; the harness mirror (`exportSpan`, `api.ts`) clamps the
span and re-reads the titles over it, and keeps the sample's frame and sound.
There are no size rules: `kerf_core::platform` has length and shape limits only (TikTok's 500 MB / 2 GB
caps are prose in its `notes`), so a size warning would need an engine estimate first.
`kerf_core::platform` decides what each platform accepts; `platform-verdict.ts` only decides which of
its answers to show. `src/lib/platforms.ts` is a bun-tested
mirror used **only** by the browser harness, so the panel is drivable under
`bun run dev`. `src/lib/smart-crop.ts` mirrors smart crop's *shape* arithmetic
(`needs_crop`, `FramingStretch::frame` as `frameStretch`, `FramingStretch::of` as `framingStretchOf`, whose `coverCutFirst` is
`Clip::fit_order(Cover, true) == Fitted` for a held stretch, pinned to the Rust's clauses by a bun test that reads them), and it is
not the harness's alone: the Inspector's *Smart crop* button gates on it (`framedAspect`). The harness frames with it too, but has
no decoder to sample with and so lands on the centre window — which part of the shot survives is the half that only exists with
media behind it. `src/lib/captions.ts` is the
same arrangement again, but *faithful* rather than approximate — captioning is
arithmetic all the way down, so the harness produces exactly the captions the
backend would (the mirror caught the two-captions-at-once collision the Rust
tests had not) — and `caption-import.ts` carries the subtitle parsers and
`captions.ts` `placeCues` the same way, which is how `importCaptionsText` (the
variant the harness and a file input use; `importCaptions(path)` needs the desktop
app) imports for real under `bun run dev`, with `describeImport` the toast line.
**Import captions…** is a button in `TitlesControls` (the library's Titles tab),
*File › Import captions…* and an entry in the titles-lane context menu
(plus one per clip the cut shows, up to three). The button opens an inline options
row — not a dialog, the controls live in a narrow column — and *Choose file…* runs
`importCaptionFile` (`title-actions.ts`): `pickCaptionFile` (desktop: the dialog
plugin, answering a *path* the backend reads with its guards; harness: an `<input
type=file>` read as text, opened before any `await` or the click is no longer a user
gesture) → `confirmAction` when generated captions exist ("Replace the 12 captions
already on the cut with those in x.srt?" — asked after the pick so it can name the
file, counted on `editor.liveTimeline`, the cut the edit lands on rather than a
proposal being previewed) → `editor.importCaptions` /
`importCaptionsText` → a `describeImport` toast, a *warning* when any cue was
dropped or unreadable (`importTone`). The selection is left alone. Timing is
**Timed to the cut** (default) or **to a source clip**, offered only the assets a
*rendering* clip shows (`importableAssets` — a muted track or disabled clip has no
footage to caption), defaulting to the selected clip's; the choice lives on `ui`
beside `captionStyle` (so both copies of the controls agree) and `resolveChoice`
falls back to the cut when nothing is offered. An imported set and a generated one
are both `generated` and cannot be told apart, so Recaption's and Clear's tooltips
say they replace / remove *either* instead of guessing — and so does the confirm:
`confirmReplaceCaptions` (`title-actions.ts`) asks "Replace the 12 captions already on
the cut?" before **Captions / Recaption** (and the lane's menu entry and *Edit › Generate captions*,
which call the same `makeCaptions`) and the **AgentPanel's "Caption the cut" chip** (asked before
the task is queued, so declining leaves nothing behind) write over a set, counted on
`editor.liveTimeline` like the import's — the same count the options row and the
button label show (`#liveTimeline` is `$state.raw` so they follow a parked update).
The options row also has **Keep the file's lines** and **Shift times**: the first sends
`KEEP_LINES` (`max_words` / `max_chars` of a whole cue) so a professionally timed
cue is one caption instead of being re-split; **its default follows the delivery
frame** (`keepLinesDefault`: on for landscape and unframed, off for square and tall,
until the box is touched, `ui.captionImportKeepLines` being `null` until then)
because `fit_size` shrinks a kept ~80-character line to the frame's *width* — a
legible 60% at 16:9, a 19-pixel smear at 9:16 — and it is never sent in Word punch,
whose one-word-at-a-time look it would defeat. The second is the `offset` (negative
allowed; `normalizeOffset` holds it to what the engine takes). The words and the
request are `caption-import-ui.ts` (pure); the flow is bun-tested over the harness in
`title-actions.test.ts`, which stubs `./api` and `./notifications.svelte` at module
load (svelte-sonner cannot load under bun), and the desktop half — the dialog's
filters, the `import_captions` arguments — in `api-caption-import.test.ts`.
**Thumbnails** are designed in the Deliver panel (`ThumbnailSection.svelte`, under *Thumbnails*, for a cut with a picture):
a select of the project's thumbnails, + (a new one at the playhead) and remove; the engine's preview (`thumbnail_preview`, PNG
bytes as an object URL, asked 300 ms after the thumbnail or the cut last changed, the old URL revoked; the harness draws none and
says so); the frame (Use playhead, Suggest → chips of `suggest_thumbnail_frames` times that seek and set it), size chips, which of
the video's graphics the background keeps, focus sliders, and the layers — a headline's text / subtitle / colour, a template's
text values, a Top / Middle / Bottom band (`HEADLINE_PLACEMENTS`), remove — plus Add headline / Add a template. Every change is
one `editor.setThumbnail` (`set_thumbnail` with a `ThumbnailSpec`, the stack rebuilt from `keptLayers`), a field on change.
*Save thumbnail…* is `saveThumbnail` (`file-actions.ts`, the cover's run and toasts). `thumbnail-design.ts` holds the sizes, the
default shape and the harness's `putThumbnail` (bun-tested against the engine's rules); the default headline colours are in
`title-color.ts`.
The **cover frame** is saved from the preview's context menu
(`Save cover frame…` → `export_cover` at the playhead), and both a finished
export and a saved cover offer **Show in folder** in their toast.
The side-file exports (`file-actions.ts`: `exportCaptionFile`, `exportInterchangeFile`,
`exportMarkerList`) ask for a path (`pickSavePath`) and toast the backend's `Report` as the
description (`export-report.ts`: warnings first, `(×n)` counts; a warning toast when anything was
dropped), so the notification log keeps what an OTIO / EDL could not carry; the harness writes no
file and says so. The **export dialog** has a *Captions & chapters* section when the cut has
captions or chapter markers: embed as a subtitle track (only for a container that carries one,
`carriesSubtitles`, mirrored in `validateExport`; switching to one that cannot turns it off),
*Keep captions out of the picture* (`skip_burned_captions`, with a line on why: the embedded
track is off by default and the captions are otherwise burned in), `.srt` / `.vtt` sidecars, and
a line saying how many chapter markers become chapters; with no captions in the cut all of these
are reset to off. A sidecar that already exists comes back as a refusal naming it, which the
dialog turns into a *Replace caption files?* confirmation and a rerun with `overwrite_sidecars`.
**Markers** are edited in `MarkerDialog.svelte` (the marker's context menu, *Edit marker…*:
name, Comment / Chapter, length, comment, one `update_marker` through `marker-edit.ts`, which
sends only what changed); *Make it a chapter / a comment* flips the kind; a marker with a length
draws its span under the ruler chip, and the tooltip names the kind, span and comment.
`Preview` shows the composited frame under the playhead, and during
**forward 1× playback it switches to the streamed frame source** (`start_playback`)
— per-frame `get_timeline_frame` decodes stay for scrubbing, shuttle and the
settled frame, where you want *one* frame rather than all of them. Its effect keys
off `ui.seekEpoch` (bumped only by a deliberate seek or a fresh play) and never off
`ui.time`, which ticks every animation frame and would respawn ffmpeg 60×/sec; it
also restarts for the pane's request width (`boxWidth`, which moves a few times in a
session) but not for the source cap, which changes as the playhead crosses clips.
**The stream plays at the cut's own frame rate and at the width the pane asks for.** The rate is
`renderedFps(timeline, assets)` (`timecode.ts`, held to 1..60 by `playbackFps`): the first clip with
video **in the cut as it renders**, the way the engine reads it (`export_format` of `for_render()`:
muted and solo-shadowed tracks, `trackRenders`, and disabled clips do not set it), where
`timelineFps` — what timecode counts frames in — scans every track and clip as edited. The page
leaves `fps` out at the top of the ladder and the engine reads the same number (`playback_params`),
so the ladder and the gate start from the rate the stream really runs at; the twin of the engine's
`the_rate_is_the_cut_as_it_renders_not_a_muted_tracks_footage` is in `timecode.test.ts`. The width
is `frameWidth` (the pane's, held to the source at the playhead) and is always sent, so a playing
frame is as sharp as the paused one.
**Its frames are raw JPEG bytes**, not data URLs: `api.ts` `startPlayback` parses each channel
message (`frame-transport.ts` `parsePlaybackMessage`: an `f64` time, then the JPEG, a view into the
message; the handler cannot throw into the channel's own ordering) into `{ time, jpeg }`, and only a
frame the gate lets through is turned into anything: `jpegDataUrl` (`Uint8Array.toBase64` where the
webview has it, a chunked `btoa` otherwise) goes to `frames.showStreamed`, into `frameUrl`, the one slot the
settled stills share with it. **The picture is double-buffered** (`picture-buffer.ts`, bun-tested): the pane has **two
stacked `<img decoding="async">`** that stay mounted across every route (hidden with `visibility`, never `{#if}`, for
the GPU's surface or the canvas), and a new `src` is set on the one that is *not* on show, `await img.decode()`d, and
only then made the visible one (`pictureSlot`) — an `<img>` whose `src` is replaced paints its own background for the
frames a data URL takes to decode, and the matte is black in every theme (a black flash on WebView2, and an animated
SVG title, which FFmpeg burns into the streamed JPEGs, flickered with it; a fresh async `<img>` at each GPU↔stream
hand-over was blank the same way). One decode at a time, the newest picture waiting; pictures are shown in the order
`frameUrl` was handed them (`frameSeq` counts every one, an identical URL included, so a stream frame cannot land over a
newer still), a decode that finishes with a newer picture waiting is dropped (at most `MAX_DROPS` in a row, so a
machine that decodes slower than the rate still moves), a decode that rejects keeps the picture on show, and a null
`frameUrl` (nothing on the cut) resets it. A picture that replaces the surface's or the canvas's (`frameCovers`) does
not show the picture from before the GPU played, which is seconds old: it is hidden and the frame is transparent (the
surface under it stays) until the new one has decoded. `showStreamed` also marks every request made so far stale
(`shown = asked + 1`), so a still fetched before the play cannot land over its frames once it ends. The aspect
(`pictureAspect`, for the title layer) is reported when a picture is put on show. `CANVAS_PAINTER` (`frame-transport.ts`, **off**) is the alternative: a
stream painter (`createStreamPainter`: two decodes in flight at most, the newest waiting frame wins,
a frame that finishes after a newer one is dropped, nothing is drawn after `stop`) decodes with
`createImageBitmap` (`frame-canvas.ts`, with a data-URL `Image` fallback it only commits to after
five bad frames in a row) onto a `<canvas>` over the still, and `streamShown` says it holds the
picture until a fetched frame clears it. Turn it on per engine only after measuring there. In the
browser harness `startPlayback` **synthesizes** JPEG bytes (`sampleFrameJpeg`) at the rate and width
asked for (the cut's own rate when none is) behind a deliberate 90 ms lag, through the same route,
so playback moves under `bun run dev` and the failure modes are reproducible without a desktop build.
Which frames survive is `playback-sync.ts`'s `createFrameGate` (`show`/`skip`/
`resync`/`degrade`, unit-tested): every frame
arrives late by a *constant* transport cost (ffmpeg's spawn, then IPC and the decode)
that on its own exceeds the two-frame `staleAfter` budget (not less than 75 ms: `ui.time` is written
once per animation frame, 17 ms of jitter in every lag, so 50 ms at 60 fps left 33 ms for the rest), so
lag is judged against the smallest this stream has managed (its `floor()`) rather
than against zero — measuring from zero dropped every frame forever and froze the pane.
Only growth past that floor is drift: `staleAfter` skips the frame, `RESYNC_AFTER` restarts
the stream from the playhead rather than playing it out in slow motion against the sound.
**A stream that renders slower than it plays** (60 fps asked of a machine that does 50: the
frames are a sixth of a second further behind every second) would be skipped to a frozen
pane for the six seconds it takes to drift a second behind, so the gate counts a run of skips
whose drift is still growing and after `OVERLOAD_AFTER` (0.4 s of frames) says `degrade` (a
burst after a hiccup is a run of skips too, but its drift shrinks). **A stream that catches up
slowly** is the same freeze the other way round (a 600 ms stall caught up at 1.1x real time heals at
a ninth of a second per second: six seconds of skips under the one-second resync): once a run of skips
has been watched for `HEAL_WATCH` (0.2 s, timed by the `at` the page passes), the gate projects how long
the pane stays frozen until the drift is back inside the budget and says `resync` when that is more
than a restart costs (`RESTART_COST` 0.5 s, or the stream's own floor when longer; only when the drift
is `HEAL_MARGIN` past the budget, since it is only as good as `ui.time`'s 17 ms). A quick catch-up (the
burst after a hiccup; four times real time) is waited out. `degrade` — and a `resync`
that follows another within 10 s — restarts the stream from the playhead one rung cheaper
(`stepDown`): **frames are dropped from the source, not from the stream** — ffmpeg has no
wall clock, so dropping the ones it already rendered saves nothing — halving a rate above 30
first (60 → 30), then narrowing the width a step at a time to 960 (1920 → 1440 → 960), then
halving again (30 → 15), then the narrowest step; smooth motion before a sharp picture that is
moving. **A stream starts the cut's usual start-up ahead of the playhead** (`startAt`): the sound goes on
while ffmpeg spawns, and a stream started at the playhead would show its first frame that long behind it
for good, since the gate judges lag against its own floor. The ladder remembers, per key (cut, proxy epoch,
pane width), the **least** start-up any of its streams has taken — a stream is in step by its floor, so its
start-up is the floor plus the head start it was given — and starts every later stream, a Play, a seek or a
lag restart, that far ahead, capped at `MAX_LEAD` (0.25 s: a longer one is a stall that landed in a start-up,
not one to make up for) and at the end of the cut **as it renders** (`renderedDuration`: the engine refuses a
start at or past it). The first Play of a cut has nothing to lead by. The minimum, not the latest, because a
start that comes in quicker than the last one would put the picture ahead of the sound, which is worse than
behind it. (Replayed on the recorded traces, the restarted stream's first frame was 294 ms behind the sound
without a head start and 54 ms with it, and never ahead.) The ladder is `createLadder` (`playback-sync.ts`,
tested): the steps down this cut is at (remembered for a minute after the last restart, `stepsToStart`: a stream
that met a busy moment finds out; one that cannot is stepped down again within a second), that start-up, and
**whether the next stream may be restarted to heal a slow catch-up**: not for `REPEAT_RESYNC_WINDOW_MS` (10 s)
after a lag restart (`heal`; the gate is built with `healWatch: Infinity`), because a stall that comes with
every start (a decoder's first second) would be restarted into itself over and over (a simulation of a 0.6 s
stall a second into every stream, caught up at 1.1x: 20 restarts and 21 s of frozen picture in 40 s with the
ladder stepping to the floor; with the breaker, one restart). The gate adds the head start a stream was given to
its floor for what a restart costs. It is a counter read when the stream starts, not state; an explicit `fps`
goes to the backend only from the first step down. At the cheapest rung the gate is built without `degrade` (a
restart is an ffmpeg spawn on a machine that is already short): it skips to the resync, as it did before. A
stream that dropped anything leaves a line in the log when it ends (rate, width, frames shown and skipped, why it
restarted).
`start_playback` logs `frames` / `first_frame_ms` / `late_frames` per run, which is what separates
"never started" from "sent but dropped" from "could not keep up".
**What the transport measured** (headless Chromium, software rendering, 4 shared cores, 300
unique JPEG frames per size, medians): raw bytes are 25% fewer through the channel (76 → 57 KB at
1080p) and no base64 / JSON at the backend's end, but **not** the 2-4x decode win the review expected.
The old path's `JSON.parse` of the message is 0.1 ms and `img.src =` 0.1-0.3 ms — Chromium decodes
a data-URL image lazily and off the main thread — and its `decode()` took 3.5 / 5.9 / 9.3 ms at 960 /
1280 / 1920 px, where header + `Blob` + `createImageBitmap` + canvas draw took 5.2 / 7.2 / 12.2 ms; the
browser's CPU per painted frame at 30 and 60 fps was within 10% either way, and the canvas path
keeps the main thread busier (a software `drawImage`; `bitmaprenderer` was no better). So the page
keeps the `<img>`: building the data URL in JS from the raw bytes costs the same per frame as the old
`JSON.parse` + `img.src =` (0.1 / 0.2 / 0.2 ms synchronous with `toBase64`, 0.3 / 0.5 / 0.7 ms with the
chunked `btoa` fallback, at 960 / 1280 / 1920 px; load time and paced CPU unchanged). WebKit and WebView2
are unmeasured.
`ExportDialog` (⌘E) drives
the full `ExportOptions` surface — presets, containers/codecs, rate control, resolution,
a loudness target, and a **Range: In → out** choice when marks are set. It **opens on
the frame the project is cut for** (`initialExport`): the preset whose resolution is
that frame when one matches, else the default preset with its resolution cleared so
"Project frame" renders — otherwise a 9:16 project opened its export already
landscape and the platform check warned about the shape the user had just chosen.
**Fast (GPU)** (`gpuPreset(hw)`, after Web 1080p) is listed only when `hw_encoders` verified an
H.264 hardware encoder (`api.hwEncoders()`, whose answer `knownHwEncoders()` keeps so a reopened
dialog lists it at once) and is never what the dialog opens on: it is Web 1080p with that encoder
(first of NVENC, QuickSync, VideoToolbox, AMF, VAAPI), Web 1080p's CRF 20 (the engine maps it to the
equal-quality QP on AMF and VAAPI; the other families take the number as it is) and GPU decode. The x264
presets stay the defaults until the hardware encoders' quality is confirmed on real footage.
`hwQp` mirrors the engine's CRF→QP offset for the command preview. Under `bun run dev`,
**`?hw=h264_amf,hevc_amf`** answers `hw_encoders` as a machine with those encoders (none by default).
**`?export=ok`** / **`?export=fail`** make an export run for about two seconds (progress, Stop, a fake save path) and end in written
files or in a refusal (`exportSimulated`, `simulateExport` in `api.ts`; nothing is written; `fail` answers with fourteen lines of ffmpeg's own output, which is what a real refusal looks like), so the dialog's run, the Deliver
panel's *Recent exports* and the notification can be driven without the desktop app; without the flag the harness refuses an export as it always did. **`?frame=3840x2160`** opens the harness cut for a frame outside the presets (as an agent could set), so the panel's Custom chip is there to see.
Its **Shapes to write** section is the multi-format export: shape chips (the
`DELIVERY_PRESETS` minus Footage) that each write a file beside the chosen path
named by shape (`variantPath`, the bun-tested mirror of
`ExportVariant::beside`) — instead of the single file, not as well as it —, a *Smart crop each shot for every shape* toggle, and a
per-file row in the platform check judged at that file's frame (`platformCheck([w, h])`),
in place of the single-file line — with shapes picked, the Scaling rows hide (each
delivery brings its own resolution and fit) and the button reads `Export N
files`; `export-progress` then carries `variant` / `total`, and `together` when the files render in one
pass (the default; `exportVariants`' `singlePass`), which the progress text shows as `3 at once ·`
instead of `1/3 ·`; an export rendered in parts (`ExportProgress.part`, `export-progress.ts`'s `exportPartLabel`)
adds `rendering part 2 of 5 ·` / `encoding ·` in front of the percentage (the dialog, the Deliver panel, the status bar); a stopped single pass rejects with `export cancelled; all N files were removed`, which
the dialog's toast repeats. The
**Transcript tab** of the library (`TranscriptPanel.svelte`, over the pure, bun-tested `src/lib/transcript.ts` and
`src/lib/transcript-select.ts`) **is text you select and cut**. Its pieces are a line's words when the line has word times, else
the whole line (`layoutTranscript`; both it and the filter draw `wordsOf`, so a match is a word on screen). Click a word to move the
playhead to it (it does not play), drag or Shift-click to select a run, a line's time selects the line, a double-click too; the drag is `beginDrag`, writes
nothing, and Escape / pointercancel / blur put back the selection there was. **The list is one tab stop** (roving tabindex on the
`role="option"` lines; the × on a line is pointer-only, `tabindex=-1`, and the bar under the list is the keyboard's way to
it — it was a button per line plus an × per line): ↑ ↓ take the line before / after whole, ← → step a word or collapse a
selection, Shift extends (a line at a time from the anchor, a whole line staying whole), Enter moves the playhead to the selection,
Escape lets it go; Delete, Select all and Copy are whatever keys `edit.delete` / `edit.rippleDelete`, `edit.selectAll` and
`edit.copy` are bound to (`listIntent` asks `settings.actionFor`) and are taken before the page sees them (Copy with nothing
selected too: it is not the timeline's from here). A line's × and the selection bar's buttons never take the focus from a press
(`onmousedown` `preventDefault`, the line or the list's tab stop focused instead; pressed from the keys, the bar's give it back to
the list once the edit is done, unless the focus has gone somewhere else meanwhile, the filter say): a × that kept it was pressed
again by Space (play) — also after a press slid off it, which fires no click — and one that blurred handed the next Delete or
arrow to the timeline. The toolbar's Export .srt, Label speakers and Show all are ordinary buttons and do take it. The option is named by `aria-labelledby` (its time and words), not by
the buttons in it; the selection's count is a polite live region mounted all along (inside the bar it came and went with
the selection, so its first words were never announced). **A selection is cut as ONE
revision** (`planCut` → `editor.applyEdits`): each run of selected pieces (a line the filter hides ends a run) is one source span
from its first word's start to its last word's end — the pauses inside it go, those either side stay — and every part of it on the
timeline is a `cut_clip_range` of one clip that shows it, the first by track, then time, its linked partners losing the same
stretch; another clip showing the same footage is left alone (drawn `cut: false`). By track and `not "the sound first"`: a linked
cut closes up only the named clip's own track and on its partners' tracks moves only linked clips, so naming the interview's sound
on A1 left the b-roll on V1 standing behind a gap. The ops run latest on the timeline first, so the piece before each cut keeps
its clip's id and no op needs a `"$K"` reference; it is one op per clip a run touches, so only a selection over more than
`MAX_EDITS` (300, `MAX_USER_OPS`) pieces of the cut is refused, before asking, as is one on a locked track. The plan's spans are
`ui.transcriptSpans` while something is selected, cleared when the panel goes. Everything that looks clips up reads one
`indexClips` per timeline (clips by footage start for halving, link groups); the plan
subtracts only the stretches a part overlaps — the first version re-scanned every clip per part and per partner, 226–498 ms a
timeline change on 2,000 lines over 600 linked pairs, now a few ms (`a long transcript` in the test bounds it loosely).
**What is gone is struck through word by word** (`goneTokens`: no clip of the asset shows more than `SHOWN_EPS` = 1e-6 s of it
— `clipShowing` holds the same — because a linked partner's piece comes out of a cut at `0.30000000000000004` or
`4.899999999999999`, and with "any overlap" the last cut word stayed unstruck and read "1 word · 0.0 s").
Cut words stay struck through; the cut's toast has Undo (`undoAction`, acting only while the cut is the newest edit), and a struck line's tooltip says Restore puts it back (and Undo, right after the cut), the key read from the registry.
**Restoring a cut from the transcript is the kerf-core op `restore_source_range(asset_id, from, to, track_id?)`, never a trim.** A rippling
`trim` of the piece before the cut is not the cut undone: its ripple moves clips the cut left standing on the partners' tracks, and
the sync lock moves clips on other tracks and can shorten a linked sound there (`settle_followers`), which no trim gives back — a
version that offered it under ever tighter rules was found wrong by independent probes on the real engine (341 of 6,105 offers at
the last), so the page offers the real inverse and only that. `planRestoreWords` (`transcript-select.ts`) takes each run of selected
*cut* words (a word still on the timeline ends a run), subtracts the footage some clip still shows (the pauses a cut left either side
stay) and makes one `restore_source_range` op per stretch that is missing, earliest first: ONE `applyEdits` revision, `Restore “…”`.
With a timeline it **tries every op on a copy of the cut, in order, through the TS mirror** (`restore.ts`, `restoreRange`: the same
refusals as the engine's, the corpus replays them), so the Restore button (selection bar), a struck line's ↺ and the menu row are
off with the engine's own sentence as the reason, not after a failed click (the struck line's ↺ is asked when the pointer or the
focus reaches it — `askLine`, cached per revision — not for every struck line at every change of the cut, so a click that beat the
question is refused by `restore()` itself with the same sentence; a line inside the selection answers with the selection's). That costs a few whole-edit clones per op, so the panel
asks only about a *settled* selection (150 ms after it stops changing, never mid-drag) and only up to `LIVE_RESTORE_CHECKS` = 24 ops;
a larger one is checked by the edit itself, whose refusal the toast says. A stretch in the **middle** of a cut has no footage beside
it and is refused (the reason is rewritten to "restore from the first or the last cut word"). **The track the cut was made on** is
told to the engine (`track_id` on each op) when the panel made the cut: `planCut` returns `cuts` (the footage and the track of
the clip each op names), `rememberCuts` keeps them in `ui.transcriptCuts` as `CutMemo`s stamped with the revision the cut left
(`revisionStamp(editor.history)`: the current revision's `seq` **and** its `created_at`), and `cutTrack` answers for a stretch only
while that exact revision is current. The number alone is not an identity — `record_revision` deletes what lies after the head and
assigns head + 1, so a cut at seq 2, an undo and an unrelated edit leave a *different* revision under seq 2, which a number-stamped
memo took for the cut's — and the revision list exposes no id, so the time it was recorded at (ns in the engine; it differs for any
two revisions a human edit apart, which is the only way an undo's number gets reused) goes with it. Any edit from elsewhere, the
user's own or an agent's, or an undo ends the memory; a redo brings the very same revision back, and the memo with it. The panel's
own cut or restore re-stamps what is still true and drops the rest (a memo stamped before an edit that was not the panel's). The
clock is the only thing the stamp trusts: two revisions recorded in the same instant would alias (the browser harness stamps in ms). A cut the panel did not make, whose track matters (an unlinked clip after it), is refused by the engine and
the sentence is rewritten (`restoreReason`): "cannot tell which track this cut was made on (V1 or A1) … undo the cut instead" when two
tracks both work and differ, and "… put back as one made on V1 it works, as one made on A1 it does not (<reason>); undo the cut instead"
when only some work (the engine's `if the cut was made on A1: … (made on V1 it would be put back: name the track …)`).
When a restore grew a linked clip at the cut's edge (`edge_partners` in an op's answer, read from `AppliedEdits.results`), the toast
says so once: the clip grew by the same amount, which may be more than it had. `edit.restoreWords` (registry, `Mod+Shift+Backspace`, `edits: 'cut'`;
not `Mod+Alt+Backspace`, which is Ctrl+Alt+Backspace on Linux, the X server's zap on some desktops, and AltGr on Windows keyboards that have
one; the legacy-default guard in `keymap.test.ts` lists it in `ADDED_MOD_SHIFT`) runs it from the list; from the timeline the page's handler
calls `ui.restoreTranscriptWords`, which the mounted panel sets (the selection is drawn there; a panel's cleanup clears the slot only
if it is still its own, so a second panel mounting and going does not take it from the first), and answers `false` without a panel. The panel's right-click menu (`transcript-menu.ts`: Cut, Restore,
Copy text, each off with a reason, held for a proposal on screen) takes the word under the pointer first when it is outside the selection.
The filter
(`filterTranscript`) is `search_transcripts`' phrase match and folding (`transcript-search.ts`'s `matches`, its last word a
prefix so it narrows while typing): it narrows the lines and underlines the words. A line still resolves to the clip showing most
of its cut range (not its midpoint), so a line whose words are gone reads as cut. With two or more speakers a label heads each
change of speaker and a select filters the lines to one; a transcript with no speakers offers **Label
speakers** (`ui.refineTranscript` → `refine_transcript`, shown and stoppable like an analysis pass). The harness's interview has
word times on its first two lines and none on the third, so both kinds can be walked.
When it is *empty* it says which
of the five reasons applies (nothing selected / no backend / model not downloaded /
not analyzed / no speech) and offers the matching action — a model picker + download,
or Analyze — instead of a dead end. The **agent panel has two halves** — Kerf's own assistant (a chat) and an external agent's task queue — under one status line, review card, quick edits and history. The queue half is a real MCP task queue (one status line · review card · queue · quick edits · history · composer): a connected
LLM claims tasks over MCP. The queue is `agent` state (`src/lib/agent.svelte.ts`, a third
runes singleton) backed by the `tasks` table over Tauri/MCP: the add-task box and preset chips
`agent.add(...)` real tasks, and `ready` tasks show Apply/Dismiss (`resolve_task`/`remove_task`). **With review off a finished task is `done` straight away** (`complete_task` settles it: the badge reads *Applied* and the agent's summary is its line, no Apply button, since the edits landed as they were made and sit in the history as the agent's); a `ready` task is one whose work still waits (review on, or a proposal still open), and its card offers Apply only when no proposal of its own is in the review card (`readyCard`). The empty-queue line and the Quick edits legend follow the switch (`queueEmptyHint`, `queuedChipLegend`).

**The assistant's half of the agent panel (in-app agent).** The loop runs in the backend (`app.md`, "The in-app agent"); the page draws it and never holds the API key. `AgentPanel.svelte` shows a *Work with* radio group (`ChoiceChips`, `agent-mode-chat` / `agent-mode-queue`): **Kerf's assistant** (`AgentChat.svelte` in the queue's place, `AgentChatComposer.svelte` as the composer) or **External agent** (the queue and the task composer, unchanged). The default half is `chat.modeFor(connected)`: the user's pick (`chat.choice`, not remembered across launches), else the chat when the provider misses nothing (`chat.ready`) or no external agent has spoken lately, else the queue; so a user with an agent connected and nothing set up lands where they were. The review card, `ProposalActions`, Quick edits, History and the Connect card are shared: what the assistant stages is the same proposal as any agent's. In the chat half the status line is the assistant's (`chatLine`: *No API key set* / *No server address* / *No model chosen* / *Assistant ready · model*, with *on HOST* for anything but Anthropic / *Assistant working · the retry status*), because the endpoint's "last call" is stamped by the assistant's own tool calls and would read as an external agent; the endpoint-down *Fix in Settings* button shows only in the queue half. A Quick edit chip that would be queued for an agent is sent to the assistant instead while the chat half shows and the provider misses nothing (`runPreset`, through `chat.sendText`, which leaves `chat.draft` alone: a half-typed message is not overwritten by a chip). `agent-chat.ts` is the pure reducer: `fromSnapshot`, `applyChatEvent` (ignores an event whose `seq` is at or below the state's, replaced rows by `id`, `delta` appends to an assistant row, `reset` empties), `canSend`, `contextLabel`, `chatLine`, `hasDetail`, `picturesNote`, `toolDetail` (Kerf's own `find_tools` row reads like Anthropic's tool search: the words in, the names out); `agent-chat.svelte.ts` is the runes singleton `chat` over it (`load` reads the snapshot and subscribes once to `agent-chat`, adopting the snapshot only if it is not older than the events already folded; `sync` re-reads after a project is replaced — `agent.loadForProject()` calls it, and only the places that replace the project do (open, new, recover, an agent's `project-replaced`); an ordinary `project-changed` refresh calls `agent.load()`, which does not touch the chat, since a read costs the backend a snapshot, two settings files and the whole conversation — but never mid-run, whose events are the news, a project switched under a run ending in a `reset` event; `send` sends the draft and clears it once taken, keeps it and says why when it was refused; `sendText` sends other text and leaves the draft alone). The conversation is rows: the user's words (an inset card), the assistant's text (pre-wrapped plain text with the agent's left rule, not markdown), a tool call as a compact row (spinner, check, alert or x by status; it opens, when it has anything, to its input and answer as `pre` blocks and says how many pictures went to the model; a tool search is a row too), and notices (info, warn, error, an error as `role="alert"`). It sticks to the end while it grows unless the user has scrolled up, and a message just sent always brings it back (`$effect.pre` measures before the update). The composer is a textarea in a `.k-field` (`controls.css` extends the focus ring to `textarea`): Enter sends, Shift+Enter is a newline, IME composition is left alone, it grows to five lines (a hidden dock tab measures 0 and keeps one line), the send button is *Stop* while a run is on, *New chat* is disabled while one is. With something missing (`chat.provider.missing`, never `key_set`: a server of one's own needs no key and can miss its address or its model) the empty state has that thing's own sentence and button (`missingCopy`; `settings.openSection('agent', row)` opens the section with that field focused) and *Connect an external agent* (switches to the queue half and opens the Connect card), says where frames and transcripts of the footage go (`privacyNote`), and the field is disabled; the composer's placeholder and hint say the same and the hint links to the field. With nothing missing it offers three example prompts. The composer hint names the model, and the host for anything but Anthropic; **while a run is going they are the run's** (`chat.destination`: the store takes provider and model at the send, since the backend fixes them then and the settings may be changed under it; a refused send takes nothing), as is the *Work with* hint, what the settings still miss is said once the run is over, and the settings' destination line adds *The run in progress still sends to HOST* (`runningNote`). In a panel under 520 px it is the field's description only for Anthropic, and for another provider one line *model on host* stays, since the 260 px status line cuts off before the host. Enter in the field is the field's own key, not a shortcut (listed in `keymap.test.ts` beside the task field's). Its settings are the first rows of **Settings › Agent** (below). The browser harness (`agent-chat-harness.ts`, `api.ts` `agentChat*` / `setAgentApiKey` / `clearAgentApiKey` / `onAgentChat` outside Tauri) is a scripted conversation that streams, searches for a tool, calls three (one returns a picture), proposes nothing and answers, folding its events through the same reducer; `?agentkey=1` starts with a key set (without it the panel offers to add one and the key field validates the shape), `?agentchat=error` scripts a rate-limit retry and an overload, `?agentprovider=anthropic|openai|custom` with `?agenturl=` / `?agentmodel=` (empty: none set) starts on a provider, `?agentserver=refused` is a custom server that does not answer and `?agentserver=many` one that lists 420 models; settings and models are kept in `localStorage`, and model ids and addresses are refused as the backend refuses them (`parse_address` is ported, not left to the browser's `URL`, which tidies what the backend rejects; `agent-chat-harness.test.ts` holds the backend's tables).

**The assistant's providers (Settings › Agent).** `assistant-provider` is a `ChoiceChips` of Anthropic, OpenAI and Custom server that saves at once, with the line under it saying where footage goes (`destinationLine`, from the backend's `provider.host` / `local`, never worked out in the page). `local` says only where the server is, so no sentence says footage *stays* on the computer: it is sent to the server on this computer, and what that passes on (a gateway, a cloud model behind a local server) is up to it; `privacyNote` likewise says a key is stored here and sent only to its provider; the rest of the block is the chosen provider's. Anthropic and OpenAI have the key row and the model row (the built-in chips from `ChatSnapshot.models` and an id of one's own; OpenAI's full list, which holds models that cannot chat, only behind *Show all models*). A custom server has address, format, model, key, in that order (`assistant-url`, `assistant-format`, both `only: 'custom'` in `settings-index.ts`: `entriesFor(provider)` keeps them out of search results while no such row is on screen). What is typed and not saved is each provider's own, so switching loses nothing and mixes nothing (a custom server's key is the exception: it belongs to the address it was typed for, below), and a saved key is never shown again (*Replace…*, *Remove*, which asks: `CONFIRM.removeApiKey` / `removeServerKey`).

**Nothing acts on an address that is not saved** (`AddressField`, `agent-address.svelte.ts`). The address saves on Enter or blur, never per keystroke; a refusal stands under the field in the backend's words with the typed text kept, and Escape restores the saved address before it may close the dialog. **A key typed for one server is never saved for another**: the custom key is a `KeyEntry` bound to the address the field named when it was typed (`CustomServer`, `agent-key.svelte.ts`, ties the two), so an edit of the address, Escape or an address changed from elsewhere takes it, its error and *Replace* away; it follows only the backend's tidying of its own address, and a save still waiting for the address does not go. While the field is unsaved the row offers no *Replace…* / *Remove*, which would act on the old server's key. A key saved while the field shows another address would go to the old server, so the key, a typed or picked model, the format and Refresh all `await address.settle()` (save what is due, wait for every save on its way) and do not go when the address is refused; `set_agent_api_key` takes the `url` the page shows and the backend refuses another origin. **A button that waits for the address must not blur the field first** (`holdAddressFocus`, a `preventDefault` on its `mousedown` while unsaved): the blur saves, the model list above *Save key* comes back and moves the button before the press ends, and the click is lost (Chromium's scroll anchoring hides this; WebKit has none). Closing the page with a refused address says why in a toast, since the press on the close button saves, is refused and closes.

**Late answers are dropped.** Settings writes run concurrently in the backend, so the page writes the assistant's one at a time (`settings.assistantQueue`, `SerialQueue`; `absorb` leaves these fields alone while one is queued, since the view answering an older write is older than the screen). A write that changes whose snapshot it is (provider, address) goes through `chat.reconfigure`: provider, key state and models are forgotten at once, so nothing of the old one is ever shown as the new one's, and no read begun before it lands (`ReadOrder`). The server's model list (`ModelList`, `agent-models.ts`) keeps only the latest ask, and asks only once the settings naming the server are written: when the address is set and by Refresh, never while typing. A list can hold hundreds of entries (a gateway), so `AssistantModelList.svelte` draws at most 100 rows, narrowed by what is typed in the id field, as a listbox with one tab stop whose arrows move focus and pick nothing (a pick writes a setting).
The panel is **one status line** (`agentLine`: `Agent connected` / `No agent connected` / `Last seen 4m ago` /
`Agent working` / the endpoint's error — it had an `idle` badge over a "No agent connected" row, two statuses that could
disagree) with a **Connect** button that opens the setup card *under it* (the code rows wrap; with the endpoint down — the port is taken — it is **Fix in Settings**, which opens Settings › Agent, since a setup card cannot help then), then, under two section tabs (*Agent* | *History*, below), **review card → queue
(ready first) → quick edits → history** (the setup card folds itself away when a proposal arrives — at 1280×720 it pushed the proposal off the screen — and when an agent connects), the **Preview / Apply / Discard row pinned under the scrolling list** (`data-review-actions`, the panel's own row between the scroll area and the composer, so it is on screen whatever the list holds; it is `ProposalActions`, below), and a one-row **composer** (32 px; its hint line shows only when the panel is at least
520 px tall — `showComposerHint` — and is the field's description otherwise). The sections share the overline-and-rule heading; Quick
edits folds from a chevron in it, and its one legend line says what the two icons mean (`play` runs now, `list-plus` is queued). A task's badge is
`STATUS_MAP`: queued neutral with a clock, working and ready the agent's cyan, **applied green, failed red with an alert icon**. Since it shares a tab group with the Inspector by default, a proposal that lands must be seen — and it is, without the panel
being brought forward: `+page.svelte` shows **one calm toast** when a proposal is first seen (`arrivalNotice`: "The agent proposed 4 changes — Tighten the intro",
nine seconds, a *Review* button that raises the panel; once per proposal — `agent.announce` keys it by `created_at`, so one the user brings back with Restore (`agent.markAnnounced`) is not an arrival — under one id, `proposal-arrived`, and **dismissed** when the proposal is applied, discarded or previewed, so a notice about a proposal that is gone does not sit there and the bell logs it once), on top of the three signposts that stay (the title-bar chip, the count on the Agent tab, the bar over the timeline). It used to raise the panel itself, which — sharing a group with the Inspector — took the
Inspector away from someone in the middle of a slider; a review nobody can see is not a review, but one that takes the screen is not a good one either. Nothing moves focus or changes what is on screen. Under **Quick
edits**, four preset chips run an edit now (`quick-edits.ts`: `Remove silences` / `Frame for the delivery`
/ `Caption the cut` (analyzes whatever is in the cut but not yet transcribed — `cutAssets`, which
leaves out titles on tracks: they have no asset — then captions it) / `Cut to the beat` — which
analyzes whatever is on the audio tracks first, then calls `snap_to_beats`, and says
"No cuts were near a beat" instead of claiming an alignment when the grid never reached
them); **the task is recorded only after the edit has run** (`record`: add, then resolve), so a connected agent never sees a task it could claim and redo (short of a window of two IPC round trips: `add_task` has no already-done form, so the task is `queued` until the `resolve_task` that follows — closing it needs a backend command that creates it done), and a failed edit leaves nothing in the queue. The rest enqueue for the agent — `Assemble rough cut` is one of them now: it used to run the same silence removal as `Remove silences` under a bigger name. Remove silences acts on `quickTarget`: the footage of the selected clip, else the selected library asset, else the first picture on the cut, and says which (a line under the chips, the toast naming it, "Nothing to remove" when the cut did not change); the local chips are off while a proposal is previewed. In the browser there is no agent, so
queued tasks correctly just wait. Above the queue sits the **review card** — the
panel's whole point while review is on, since an agent's task edits then never touch the open cut (with it off there is no proposal for a task, and the card is absent unless a stage_edits proposal or one left from before the switch is open). It renders
`editor.staged`: the agent's note, a headline (`4 changes · 00:00:20:15 → 00:00:17:00 (-3.5s)`: `headlineParts`, the Rust headline's words with its durations at the frame),
the changes grouped by what they touch and tinted by the design system's own
`--diff-add`/`--diff-remove`/`--diff-shift`, each row clicking through to the moment
it describes. **The times in a change's sentence are the editor's own** (`respellTimes`, `proposal-ui.ts`): kerf-core phrases a change in `m:ss.d` (`Trimmed clip on V1 at 0:12.5`) and the ruler, the transport and the Inspector read `00:00:12:15`, so the card respells each `m:ss.d` token in the sentence and its detail through `timeDisplay.mode` (the seconds mode leaves the sentence as it came) — never between curly quotes, where a title's own words are, and to the frame when it is a time the entry knows exactly (its `at`, the cut's two durations) instead of the tenth the backend rounded it to. `diffHeadline` stays the mirror of the Rust headline; this is display only. The card is **compact on purpose**, and more so when the panel is short: at 1366×768 the panel has ~250 px of scroll above the pinned row, so below the height at which the composer's hint goes (`compact`: `!showComposerHint(panelHeight)`) the header is two lines (the note as the title, one headline in the sans face), the change rows are **one line each** (ellipsis, the full sentence in the tooltip) and the pick line is one line; wider and taller, the same card wraps. The pick line says what Apply does (`pickLine`: "Nothing changes until you apply. Tick changes to apply only those."; once something is ticked, "2 of 5 picked · 1 more comes along · 2 stay in the proposal" — what happens to the rest is said before the press, and Apply's tooltip, `applyTip`, says the same); the agent's own steps can be taken back one at a time from a *Last step: … Undo step* row at the foot of the card (it was an unlabelled arrow beside the *review* badge, which read as the editor's Undo). **The card warns, in one callout under the header, about what applying would do** (`reviewWarning`, the first thing under the header so its buttons are on screen without scrolling): the cut changed since the proposal was staged ("Your cut changed since this was proposed — 3 edits since. Apply replaces your cut; Undo brings it back." — for a partial apply "Apply puts the ticked changes on your cut", never "replaces", since a partial apply merges each pick onto the cut), and/or the cut is **stepped back in History** ("You stepped back in History — Applying drops the 2 edits you stepped back from: “Remove clip” and “Trim clip”."). **Why that is a warning at all**: going back deletes nothing (`restore` only moves `HISTORY_HEAD`), but the next edit does (`record_revision`: `DELETE FROM history WHERE seq > head`), and an apply *is* that edit — so "Go back to that cut", then Apply, used to destroy the user's edits without a word; the copy that said going back "keeps the work" now says for how long ("kept only until you make a new edit — and applying the proposal is one"). Its ways out are buttons: **Go back to that cut** (`returnToProposalBase`, held while previewing) and **Go forward** (`goForwardToLatest`: redo to the newest edit, so the apply goes over the latest cut, which Undo can take back, instead of dropping edits, which nothing can). **Every apply asks when it would drop something**, whole or partial, from the card or the bar (`confirmApply` → `applyConfirmCopy`): "Applying drops the 2 edits you stepped back from: “Remove clip” and “Trim clip”. They cannot be brought back after that… To keep them, cancel and go forward first" (*Apply and drop* / *Cancel*), with the stale sentence added when both; a stale cut alone asks as before, with a whole apply told "puts the agent's version in place of your cut" and a partial one "puts each onto your cut as it is now; one whose clip you have since removed is skipped and listed" (`staleApplyCopy(edits, partial)`). A head older than the newest page of History (stepped back more than a hundred edits) is found first (`loadHeadOfHistory`: older pages are read, up to 20, until the current row is in), and the count says "at least" when it still is not (`undoneBranch.exact`). **Ticking every change is Apply** (`agent.coversAll`: the same whole apply, the same Undo toast, not a partial apply that merges onto the cut). **The number of edits since is only given when it can be stood behind**: revision numbers are recycled after an undo and a new edit (the backend judges `stale` by *content*, `staged_view`), so the revision the proposal started from is remembered by number *and* time the first time the proposal is seen fitting (`agent.baseRef`, noted by `observeProposal` from the page; re-noted when a partial apply re-bases it) and its distance (`agent.editsSince`) is given only while that very revision is still in the history; otherwise the callout says the cut changed and gives no count and no way back. After a go-back the backend is asked again (`revertTo` re-reads the proposal): if it is *still* stale that is said (a warning with *Apply…*), never a success; a revision that is gone is a sentence (`revertRefusal`: "That edit is no longer in History…"), not `revision not found: 7`. **Apply and Discard each say how to take them back**: an apply's toast carries *Undo* (nine seconds; only for the whole proposal, ticking every change included — a partial apply leaves the rest re-based, and undoing the applied part would make it stale), a discard's carries *Undo* that restores it, the discarded card says "Restore brings it back for review, until the agent proposes something new" (`discardProposalCopy`'s question says the same: the kept copy is dropped when a newer proposal is applied, or replaces it when another is discarded, so a restore is not promised beyond that, and the more-than-three-changes question stays). **An Undo on a toast acts only while the edit it names is the newest** (`undo-guard.ts`, `revision-ref.ts`): the button used to call `editor.undo()`, which undoes whatever is the head when it is pressed — apply, delete a clip within nine seconds, press Undo on "Applied…", and it undid the delete. `undoAction()` / `backToAction()` capture the revision the action produced by number *and* time, re-read the history when pressed, and otherwise say "The cut has been edited since, so Undo here would undo something else. Use Edit › Undo, or History." and do nothing (the quick edits' toasts, the go-back toasts and History's move all use them; with the head unknown there is no Undo to offer). **Preview** swaps the editor onto the proposed timeline
(`editor.previewingStaged`; a fresh `load()` drops back to
the live cut, and `refreshTimeline` parks an incoming live update rather than
yanking the view) — so the proposal can be *watched*, not only read, and the timeline marks what it
changes (outlines on added / moved clips and titles, hatched ghosts for what it removes, Page Up / Page Down to step through the
changes, a `Place 2 of 3 (5 changes in 3 places)` stepper in the bar over the timeline — `placeStep`, `placesNote`: "place 1 of 3" and "4 changes" are both true because several changes can sit at one place, and the words say so: frontend-timeline.md, *A proposal on the timeline is marked*). **The preview is read-only**: the cut on screen is not the project's, so an edit is refused *before the backend is asked* (`#apply` takes a thunk for that reason, and a refusal is a `PreviewReadOnly` — said as a notice, "Exit the preview to edit — you are looking at the agent's proposed cut, not yours", with an **Exit preview** button and one `id` so five tries are one notice: `previewHeldNotice`, `ops.ts`) — apply and discard are the two edits that end it — and the Inspector is `inert` with a line saying why; the preview is dropped only after an edit has gone through, so a refused apply leaves it exactly as it was. **Every way into an edit says so first and says it as a notice.** An action that reads the cut on screen before it asks the backend — delete, cut, split, trim, roll / slip / slide, detach / reattach / link / unlink, paste, duplicate, a marker, append all, paste keyframes, caption import, a delivery frame, a quick edit (which would analyze media and read the proposal's cut) — starts with `holdForPreview()` (`ops.ts`: the notice, and it returns before anything is planned, copied to the clipboard or remembered; `cutSelection` used to copy first), and every rejection is shown through `report(e)` (a `PreviewReadOnly` is `toast.info`, anything else `toast.error`) — no component writes its own `toast.error(e.message)` for an edit (`review-readonly.test.ts` scans). Menus are held by data: `MenuState.previewing` turns every editing entry of the menu bar off with the reason (`hold` in `menus.ts`; copy, select all, the tools, ripple and snapping stay), and the context menus pass their editing rows through `heldForPreview` (`menu-items.ts`; go to, copy, analyze stay). The timeline's toolbar (undo / redo, `+ V` / `+ A`, fades, the delivery frame), the track level and pan faders and the lanes as a drop target are off, the preview draws no title placement boxes, and the Agent panel's quick edits are off in the chips *and* the right-click menu (`heldWhilePreviewing`). Reads of the proposal are ordered (`ReadOrder`, `generation.ts`: of the reads that *come back* the one that started last writes, and it re-checks the preview after every await; a project loaded or a proposal settled `invalidate()`s every read in flight), so a newer read that failed does not cost an older, successful one its answer. An edit while one waits re-reads it so its `stale` flag is the backend's at once, and a failed read says nothing about the proposal. **One group of answers, in one order** (`ProposalActions.svelte`: **Preview, Apply, Discard** — the safe action first, the one that changes your cut second, the one that throws the proposal away last and in the red ink of a removal, `variant="destructive" data-quiet`; Exit preview takes Preview's place, so the toggle stays under the pointer) serves the card's pinned row and the bar over the timeline; they were three orders in three places (Apply | Preview | Discard in the card, Preview | Apply | Discard in the strip, Apply | Discard | Exit preview in the banner). **One bar over the timeline, two modes, one height** (`timeline/ProposalStrip.svelte`, 38 px): while the cut on screen is still the user's it says a proposal is waiting ("Agent proposes 4 changes — Tighten the intro · outlined on the cut"); once previewed the same bar says the cut on screen is the agent's and read-only ("Previewing the agent's proposal — read-only, your timeline is unchanged"), steps through the places, and carries the legend. There used to be a second banner above the whole dock, which pushed every panel down by its own 35 px the moment Preview was pressed (and took the strip's Preview button from under the pointer); a bar that only changes its words moves nothing. While previewing, `+page.svelte` draws a 2 px agent-coloured frame round the window (`data-previewing-frame`: fixed, `pointer-events:none`, z-index 30, under the dock's overlay), the mode marker that cannot be missed from anywhere, with a small label on its bottom edge, centred over the status bar's free middle ("Previewing the agent's proposal — read-only", hidden under 1100 px) — and **the title-bar chip becomes the way out**: `Previewing · Exit` (`Exit` where the cell is as narrow as the count chip's second tier, `previewChipText`; its name is "Exit the proposal preview"). With the Timeline panel closed (Window › Timeline) or in another window there is no bar over it, and without those the frame was the only cue that the cut on screen is not the user's; **a stale proposal is flagged in the bar too** ("Your cut changed since the agent proposed 4 changes", a red alert icon and rule; `proposalBarLine`), and while it is stale **the safe action is the bright one** — Preview is `primary` and Apply steps back to `secondary` (in the bar and the card's row), so Apply is not the brightest button under a red "your cut changed" box; the strip's container queries drop the legend, then the explanation, then the stepper as the timeline narrows, never the buttons. **Ticks are `agent`'s** (`agent.picks`, `agent.along`, `agent.applyText`, `agent.syncProposal`): the Apply under the timeline applies what the card ticked (`applyReview`), instead of the whole proposal under a card that says "Apply 2 of 4". They belong to one proposal: `syncProposal` clears them when its `created_at` changes, so ticks never carry into a different proposal whose changes happen to have the same ids. Apply and Discard are `pending`, not `disabled`, while one answer is under way (a disabled button drops keyboard focus to the page — `Btn` says so), and Preview is a button whose label changes, not also an `aria-pressed` toggle. **One set of answers** (`proposal-actions.ts`: `applyProposal`, `applyReview`, `discardProposal`, `inspectChange`, `stepProposal` for the keys and the stepper's arrows) serves them: Apply confirms first when it went `stale`, a Discard of **more than three changes asks** (`discardNeedsConfirm`; the same question when a task's ✕ would discard its proposal), and a row of the proposal selects through `reviewTarget` — a clip or title that only exists in the proposal opens the preview and is selected there, instead of selecting a clip the live cut does not have. The title-bar chip is `Review 4 changes` in a right cell of 560 px or more, `4 changes` from 440 (1280×720 has ~470, 1366×768 513; the project's name is what gives way) and only below that the bare count, with `Review 4 changes` as its accessible name and `badgeTip` as its tooltip (`reviewChipText`). The stepper's counter tooltip names the keys the user has bound (`reviewStepTip`, `settings.keysFor`), not Page Up / Page Down. The queue card of the
task whose edits are staged has no buttons of its own (`readyCard`: one Apply, in the review card);
any other ready task's Apply / Dismiss and the remove ✕ report a refusal as a toast (`agent-tasks.ts`). The
headline arithmetic is `src/lib/diff.ts`, the bun-tested TS mirror of
`TimelineDiff::headline`; the entries themselves are phrased by kerf-core, which is
why `revisionDiff` returns `null` in the browser instead of a second, divergent diff
engine. **History is a section of its own** (`<section data-history aria-labelledby="agent-history-h">`, headed *History*; Edit › Show edit history finds it by that attribute — or, failing that, by the heading's text — and scrolls it into view, so it works whatever the panel does around it; the scroller has `scroll-padding-top` for the sticky tabs, so a focused row is not under them). It is the edit log of the whole project, not the agent's, so it has its own tab: *Agent | History N* are a sticky pair at the top of the panel's one scroll (the History tab turns on when the section is in the upper part of the panel or the scroll is at its end — an observer made from the panel's own window, `intersectionObserverFor`, since a detached panel reads as never intersecting through the editor's — plus `onscroll`), and *History* is one click from the top instead of the last thing below a queue and the quick edits. It stays in the Agent panel and is **not** a dock panel: another change brings the Agent panel forward and looks for `[data-history]`, a new panel would have needed `layout.ts` (registry, presets, `UNSTAMPED_OFFERED`) *and* a change to that command; a panel of its own is a later option, not a need. Rows (`history-view.ts`, `editor.history`, newest first) tell the user's edits from the agent's by an icon, the word (*You* / *Agent* / *Kerf*, a legend under the heading) and a cyan edge on the agent's, say how long ago (`relativeTime`, made from each row's `iso` as the clock moves — only while the section is looked at, every 30 s, so the list is not rebuilt; the exact time in the tooltip), mark the revision the cut is at (*now*, `aria-current="step"`) and show the ones after it as **undone** — struck through, in the secondary text colour (not faded: 4.5:1 holds), with "Redo to here" at full strength. Each Go back / Redo is named with its revision and time (`goName`: "Go back to: Split clip, 10:42"). The list is windowed (`windowRows`: 40 rows, widened to take in the current one, *Show more*), the older page is read until the current row is in it, and the count of undone edits says "at least" when it is not. **Going back loses nothing by itself and asks nothing, but what is after it is kept only until the next edit** — `revert_to` only moves the head (`restore` sets `HISTORY_HEAD`), the revisions after it stay as the redo branch, and it is the *next edit* that deletes them (`record_revision`: `DELETE FROM history WHERE seq > head`), an applied proposal included (the card asks before that: above). So the note over the list says "You are 2 edits back. What comes after this point is kept only until you make a new edit; applying an agent's proposal is one, and it drops them", and the notice after a move ("Went back to “Split clip” — The 2 later edits are kept only until you make a new edit." with an *Undo* that holds only while the cut is where the move put it; a refusal is reported, a revision that is gone is a sentence). Each row still expands to *what* that revision changed (`revision_diff`, the times respelled).

**Editor context.** So that an agent knows what "this clip" is, the page reports the playhead,
selection, in/out marks, `ui.timelineView` (the timeline's visible seconds), `ui.focusedPanel`
(dockview's active panel) and the selected asset through `reportUiContext` (`editor-context.ts`:
throttled, unchanged state not re-sent, a 30 s heartbeat; a no-op in the harness) — `app.md`.

**The Preview with nothing on the timeline** is `PreviewEmpty` (it was a clapperboard and "No media loaded"): a card of three steps — *Import
media*, *Cut it on the timeline*, *Export* — each marked done / current / to do from the project (`firstRunSteps`, `first-run.ts`: an
asset in the library finishes the first, a clip the second), with the keymap's own key for import and export in the line, an
*Import media…* — or, with media in the library and the library on screen, *Add selected to timeline* (`firstRunAction`; *Open Library* only when the library is closed: it used to sit over an open library and do nothing) — and an *Export…* button (off, with the reason in its tooltip, until a clip is on the timeline — as the title
bar's is: `exportButtonState`, which stays on while a render runs, since the button reopens its dialog), and a row about the agent that says what it is for in one line and leads somewhere in every state (`firstRunAgent`, over the connection `agent.watch()` shares with the panel): "Or let an agent propose a first cut for you to review." with **Connect an agent**, which opens the Agent panel *with its setup card already open* (`agent.connectOpen`; it used to raise the tab collapsed and need a second click); once an agent has spoken lately, "Your agent is connected. Ask it for a first cut." with *Open the Agent panel*; with the endpoint down, "The agent endpoint isn't running." with *Open Settings › Agent*. **The setup card** says what an agent is for (`agentPurpose`: "An agent reads your footage and proposes cuts. Nothing changes until you apply them." — with review off, that edits land as it makes them), where the connection stands (`connectState`: *Waiting for an agent* — "This turns to Connected when it first calls Kerf" / *Connected* — "Your agent called Kerf 4s ago" / *Not connected right now* / *Kerf's agent endpoint is not running* with the reason and "Settings › Agent"), then the endpoint and the per-client setup, and that the address, the token and whether edits are reviewed live in Settings › Agent; it folds away by itself the moment one connects. The status line says when it last called ("Agent connected · last call 4s ago"), and an empty queue with no agent offers *Connect an agent* instead of a hint about one that is not there. **Connected is "has spoken within two minutes"** (`isConnected`, a streamable-HTTP client holds no connection to watch), polled every five seconds by one shared timer (`agent.watch()`, counted: the panel and the first-run card share it). **What the background is doing with the media just imported** is a block under the buttons (`libraryWork`, `background-work.ts`: "Getting your media
ready — you can start cutting now", then `Proxy interview.mp4 · building 42% · 2 more waiting` and `Analysis interview.mp4 · step 1 of 4 · detecting silence
35% · 2 more queued`, a failure in red with where to go, and one line that says what the two are for — `WORK_GLOSS`); it is only there while something is going or
has failed, the first step's own line goes once it is done, and at 1366×768 the gloss and the agent row make way for it (it is under 345 px: the card's lines stay
one each) so the button is never pushed out of the card. The step lines say the import is read in the background, so one need not wait for it. **The first clip** says what landed in a toast with a **Play** button the first time this session (`firstClipNotice`) — the card is gone the moment it lands and nothing else pointed at Play; a toast is dismissible and over nothing. **The first import lands on the clip**: `finishImport` brings the library forward
on its Media tab (`landingAfterImport`: opening it when it is closed, **unfolding it from its icon rail** when it is folded, switching from another tab) when the library was empty, and says nothing of the
layout for a later import, which goes where the user already is; no tagging prompt (off by default). The card fills the pane, which is a size container, and gives way by its
height rather than spilling over the transport: spacing tightens under 345 px of content (1366×768 has 326), the lines under each step go
under 310 (1280×720 has 296), the agent row under 260 (960×640 has 247), and what still does not fit scrolls inside the card.

**Z-order** (no tokens yet; the layers in use, low to high): the timeline's sticky and ghost layers 24–29, dockview's own overlay 45, dialogs 50
(`Modal`, later siblings stack over earlier), the file-drop overlay 60, the notification log 70, the menu bar's panels 950, a context menu 1000,
and the toaster (Sonner's own, very large) above them all. A new overlay takes the layer of what it is most like.

**The Preview frame and its scrub bar.** The frame is the delivery shape at `min(100%, 100cqh × aspect)` of its
pane — the 720 px cap it had left it 62 % of the pane at 1920×1080 and a postage stamp at 2560×1440. What is asked of the
backend follows the box: `preview-size.ts` `requestWidth(css width, dpr)` rounds `ceil(css × dpr)` up to 480 / 960 /
1440 / 1920 (the top is the MCP frame tools' own cap; the backend takes any width and never scales a picture past its
own, so the bound is only on cost), measured from the frame element by a `ResizeObserver`, the window's resize and a
`(resolution: Xdppx)` media query (a window dragged to another monitor fires neither of the first two),
**settled 200 ms** so a dragged panel edge is a few requests, not one per pixel; a box with no width (a hidden dock
tab) is not a measurement — the last one stands, or nothing is asked. The width is then **held to the widest source the
preview reads at the playhead** (`proxy-info.ts` `previewSourceWidth`: a ready proxy's width when the preview decodes it,
else the original's; `capToSource`), since the default proxy is 1280 px wide and a 1440 / 1920 px composite of it is the
same picture upscaled at several times the decode cost on every scrub frame — not under a delivery frame, whose canvas is
not the source's shape (`data-request-width` on the frame says what it asked). The pump (`frame-pump.svelte.ts`) takes it as `width()`, reads it in `run()` — a different
step is a new frame — and asks nothing until the box has been measured, so a first frame is not decoded at a guess
and again at the real size. **On the GPU route the pump is not single-flight** (the JPEG route is: one fetch, the latest wanted frame
waiting): the backend's `get_preview_frame` is latest-wins (`app.md`), so a request goes out for every wanted time, an
answer `superseded` is ignored, and an answer older than the one on show (`asked` / `shown` counters) is dropped, which keeps a
slow JPEG from landing over a newer picture across a route change. Each GPU request also says which it is
(`PreviewOrder`: the pump's own name and its `asked` number, passed to `get_preview_frame`), because separate IPC calls can reach the
backend reversed and the backend then drops the older one instead of drawing it last. **A GPU request the backend does not answer for `GPU_ANSWER_LIMIT_MS` (8 s) means the worker that draws is stuck** (a decode or a driver that does not come back; the page cannot kill it): that frame is FFmpeg's, from `get_timeline_frame`, which does not go through the worker, `workerStuck(true)` hides the surface and says so in the status bar (`gpuPreview.stuck`), and every later frame is the JPEG route's (`gpuStuck`; the Play decision leaves the GPU out too, `mayPlayOnGpu`, or a play from rest would hold the picture for `STALL_AFTER_FIRST`) until the answer that was late comes (a `superseded` one is the caller's own thread's, not the worker's, and says nothing). **That late answer is `recovered`**: the worker drew into the surface while the page showed the JPEG, so a `gpu` answer hides the surface (`surfaceStale`, it holds a picture of a time that has passed) and the frame wanted *now* is asked for again; a late JPEG or a rejection only asks again. The limit is 8 s for a backend that has **drawn a frame** since the setting was last switched on (`backendDrawn`, the module's, not the pump's: a panel mounted again against a warm backend is not given 90 s once more, and a JPEG the backend answers with, a self-test's or a refusal's, is not a frame drawn), and **`GPU_FIRST_ANSWER_LIMIT_MS` (90 s) before that** (the backend is made in 10 s, the probes are bounded at 45 s, the first decode at 30 s: a start is not a stuck worker). The pane is not left empty for those 90 s: **at 8 s the JPEG of the frame stands in provisionally** (`standIn`: `get_timeline_frame`, shown unless the backend has answered meanwhile) and nothing is latched, not `gpuStuck`, not the status note, not the Play exclusion, until the long limit. A frame that is only slow in the middle of a session (a probe for a new kind of clip) can still pass 8 s and costs a JPEG, and the late answer brings the GPU back; a second late answer does not hide a surface a newer answer of the worker's is on. **Switching the setting off and on is not a retry of a stuck worker** and the page does not look as if it were: the backend is not rebuilt (a worker inside a driver call, possibly under the render lock, cannot be), `gpuStuck` and `gpuPreview.stuck` survive the switch, and Settings says to restart Kerf; a stuck session ends with the process, and a run the user has to kill counts as a strike (`app.md`). `dispose()` (the panel unmounting) clears every limit in flight and ignores what a late answer would do. `gpu-preview-checked` (the backend's first-use self-test has a
verdict) refreshes the preview like `proxy-ready`. (Playback's streamed frames ask for the same width, read when the stream starts.) The picture is clipped to the
frame's radius and the frame's border is `border-strong`, since a black matte is 1.05:1 on the pane. **The HUD** over the
picture is scrim chips with `text-on-video` (the name, ellipsised at 62 % of the width so a long file name never reaches the
format, then `1920×1080 · 30 fps` in the transport's own rate format, and the proxy / analysis status chips with a dot) — bare
tinted text was unreadable on a snow shot and on the Light theme's pale placeholder — and it no longer prints the timecode, which
is the transport's. **`ScrubBar.svelte`** is a 16 px hit area around a 4 px rail (`--scrub-rail`, an alias of `text-disabled`, so
the 3:1 it is held to covers it and it shows in High contrast, where the old `surface-inset` rail on the black bar was 1.05:1) with
the in / out range behind the fill and a thumb that grows while held. A press moves the playhead there and a drag moves it
*live* (`scrub.ts`: `scrubTime`, and `frameLimited` — at most one `ui.seek` per animation frame, with the newest position, since
each seek is an FFmpeg composite); it is `beginDrag` (pointer capture, so the pointer may leave the bar; Escape /
pointercancel / lost capture / blur put the playhead back where the press found it), playback is paused while the bar is held
and resumes at either end of the gesture — except when it was let go at the very end of the cut, where `play()` would start
the cut over (a seek mid-play restarts the audio each time). It is a `role=slider` with the cut's
timecode as its value text; a press does not focus it (a focused slider owns Space and the arrows — the page stands down for
the keys a slider operates — so one left focused after a click would silence the transport shortcuts), and once Tab has
put focus there its own keys are ← → a frame, ⇧← ⇧→ a second, Home / End the ends, Space play.

**The GPU preview in the page** (`Preview.svelte`, `preview-bounds.ts`,
`gpu-preview.svelte.ts`). With the setting on, a frame whose route is `gpu`
(`routePreview`: pure and bun-tested — setting, platform support, playback streaming, an
empty timeline, overlays, covered) is asked of `getPreviewFrame` instead of
`getTimelineFrame`, and when the backend says `renderer: 'gpu'` the frame draws *nothing*
(`gpuShown`: the two images hidden, no backdrop — the surface is what is seen); a frame it hands back is
the JPEG as ever. The frame's content box is reported to `set_preview_bounds` by a
`ResizeObserver`, the window events and a 150 ms poll, one report at a time (`singleFlight`),
`deviceRect` rounding both edges so neighbours never gap at 125 / 150 %, and a hidden report
goes out when the panel unmounts (a workspace switch) or the setting goes off. Under technique
`window` the frame's ancestors get `data-surface-hole` (transparent, in `layout.css`) and the
pane's surround is a layer with an even-odd `clip-path` hole at the frame (`holePolygon`) that
covers the **pane only** — it is positioned, so it paints above the unpositioned transport bar,
and one spanning the whole panel hid every control in the bar but the scrub dot — so nothing else
on the page changes; `?gpusurface=1` makes the browser harness answer as such a
surface (there is no GPU there), and a headless-Chrome screenshot with a transparent default
background shows the hole. The status bar names the renderer of the frame on screen (`GPU
430×240 · 23 ms · llvmpipe`, or `FFmpeg · <why>`), only while the setting is on, and the
Settings dialog's Preview section carries the toggle and the machine's status line.
**The Preview is a panel like the others and may be closed or sit behind another tab** (`Workspace.svelte` hands it its `panelApi`;
`shown` is dockview's `isVisible`: the active tab of a visible group). Closed, it is unmounted and its effects end what they began: the
stream or the GPU session stops, the bounds effect's cleanup reports the panel gone (`visible: false`, so the surface is hidden and a
frame drawn meanwhile is the backend's `Concluded::Hidden`), and the status bar's renderer clears. Behind a tab it is still mounted but
dockview has taken its content out of the document, so `frameRect()` is null and the 150 ms poll reports it hidden; what it must not do
is make frames for a picture nobody sees, so the pump's `width` is `null` while it is not `shown` (nothing asked, the frame comes back
with the panel) and the playback effect starts no stream or GPU session (a stream running when it goes behind a tab is ended, and
starts again from where the sound is when it returns). The clock, the sound and the transport shortcuts are `ui`'s, not the panel's:
playback goes on with no Preview in sight, and the Playback menu keeps the whole transport reachable. (The decisions are `preview-shown.ts` — `pumpWidth`,
`picturePlays`, `rendererNote` — and bun-tested, `frame-pump.test.ts` holds that a pump with no width asks nothing and asks once when it gets one; what it
was checked against is the harness with `?gpusurface=1`, whose bounds reports go visible, hidden behind a tab, visible, hidden on close. A Preview
that *mounts* hidden says nothing in the status bar: `rendererNote` is `clear` while it is not shown, so the JPEG route's "no preview surface" is not
named for a frame that is not on screen.)

**Drag frames (A3, `preview-draft.ts`).** A gesture under way puts what it would write in the one draft slot (`ui.setDraft(owner,
draft)`, read as `ui.previewDraft`; `PreviewDraft`: the clips and titles it changes, whole) and clears it once its edit has landed or
it was abandoned, so the picture does not step back to the cut before it in between. The slot has an **owner** (`putDraft`): each
writer (a `SliderRow`, the timeline, the Preview's title box) passes its own symbol, its `null` clears only its own draft, and a draft
equal by value to the one held leaves the slot as it was (`sameDraft`), so pointer events that change nothing ask for no frame. A
`SliderRow` that unmounts mid-gesture clears its draft, and the Preview drops any draft naming a clip, track or title the cut no
longer holds (`draftHolds`: an undo mid-gesture), which the backend would refuse. The Preview sends the draft only while it changes
the frame at the playhead (`draftTouches`: a clip on a video track at the playhead where it is or where it goes, give or take a frame
and the transitions of its tracks, or a title on screen there); otherwise the frame is the cut's. The frame pump reads it **on the GPU
route only** and sends it with the frame (`getPreviewFrame(.., draft)`), so the surface shows the frame the release will write; on the
JPEG route (the setting off, a title box or the trim monitor over a surface above the page) it is not read and asks for nothing — the
edit's frame once written, as before. While a proposal is previewed none is sent. The pump's `drawnDraft` is the draft of the frame on
show (`null` for any other picture). The builders mirror the edits and say `null` where the outcome is not known
exactly: `transformDraft` / `colorDraft` (`setTf` / `setCol`; a keyed number is written as a key the backend places, so it is not
drafted), `maskDraft`, `fadeDraft` (held to the clip's length), `titleMoveDraft` (`moveOverlay`: a key at the playhead for an
animated title, `withKeyframeAt`) and `titleSizeDraft`, `moveDraft` (every ghost of `planMove`'s plan, partners included; nothing
while the drop is refused or a no-op) and `trimDraft` (`trimEdit`'s fields). Sources: `SliderRow`'s `onLive` (the value of a drag or
a run of keys, then `null`; `Pending.scope` is the clip it began on) for the Inspector's transform, crop, colour, mask, fade and
title rows; the Preview's title box drags (the ghost text is hidden once the GPU has presented a frame of this drag's draft,
`drawnDraft`, not before); the timeline's moves and nudges and a trim of a clip alone (`gestureDraft`; a move or trim is held through
its write by `landWith`, a nudge by `nudge.writing`, which keeps its plan until the edit lands). A trim that ripples or carries partners, roll /
slip / slide, animated SVG titles, speed and the grade sections draw the cut as it is until released. Tests: `preview-draft.test.ts`,
the draft cases of `frame-pump.test.ts` (`drawnDraft` included), `Pending.scope` in `slider-row.test.ts`.

**GPU playback in the page** (`gpu-playback.ts`, `output-latency.ts`, `frame-pump.svelte.ts`, `Preview.svelte`; the backend's half is in
`app.md`). With the GPU preview on and the route `gpu` at the moment Play starts (the setting, a surface, nothing over the frame that a surface above
the page cannot show, not a detached panel), the **playback effect starts a `GpuPlayback` session instead of the stream** and the frame pump
takes over (`playback` / `playClock` deps): the webview stays the clock owner, and the audio stays the clock. Once per animation frame (the
effect on `ui.time`), the pump asks `getPreviewFrame(time, …, { session })` (`hint: 'forward'`) for **`pictureTime(clock, outputLatency, roundTrip)`**:
the audio clock less the sound's **output latency** (`audio.outputLatency()`; `outputLatency(ctx)`: `getOutputTimestamp()`'s context time against the
render head, else the browser's `outputLatency + baseLatency`, else 0; held to 0.5 s and smoothed by a median of 9) plus the **median round trip** of
the requests that drew a frame (held to 0.25 s), so a picture lands on the screen when its sound lands in the room and a slow frame is asked for
ahead by what it will cost. A frame of the cut is asked for **once** (`frameIndex`; never twice, never an earlier one when an estimate moves), and the
first request of a session is the only one in flight until it is answered, because it **decides the session** (`renderer: 'gpu'` or `'stream'`);
requests the backend replaced answer `superseded` and change nothing (**skip, never slow down** is the latest-wins mailbox's, not a gate's: a GPU
that overruns a slot loses the frames it overran, and `createFrameGate` stays the stream's). A `stream` answer, a rejected request (the GPU is marked
failed and the surface hidden), or a GPU whose median round trip is over **three frame periods for a second** (`OVERLOAD_PERIODS`, `OVERLOAD_AFTER`)
**hands the session to the stream at once** (`handOverToStream(now)`), as does a request the backend has not answered at all for 1.5 s (5 s before the first
answer; `STALL_AFTER`, `GpuPlayback.stalled`: only a request *waiting* counts, a clock that stands still asks for nothing) — a decode that hangs blocks the one worker that draws; an answer's **`play.ahead`** (the first frame the GPU will not draw and the
time a stream must start at) hands over **when the time that is heard is within the stream's start-up of it** (`handoverDue`; the ladder's
measured start-up, else 0.15 s). **The takeover stream is in the GPU's time** (`ladder.start({latency, ahead})`): it reads the clock less the same median output latency the GPU's pictures
do (`GpuPlayback.offsetAt`: zero until a frame was drawn unless the session was begun from the audible picture, a running play rebuilt; never before the
playhead the play started from), so the picture does not jump forward by the
latency at the hand-over (`ui.time - offset - f.time` in the gate), and the same latency carries over the restarts of that stream in the same play
(`takeoverLatency`, reset wherever a stream that is not its continuation begins). **It starts at the engine's hand-over only when a window is open and the
page was on time** (`takeoverStart`): `ahead.handover` is before `ahead.at` only when the refused frame sits in a fade, a dissolve or a slide
(`SpanPlan::handover` is the frame itself when none is open, and an answer to a request is a round trip old, so starting there would be early for
nothing), and a slice that began inside the window would drop it and pop the clip in. The paced stream keeps the offset it starts with and the gate judges
drift against its own floor, so a stream started `d` before where the start-up puts it trails the sound by `d` for the rest of the play, unseen:
**synchronisation wins over the transition when the hand-over is late**. The hand-over is honoured within `MAX_BEHIND` (50 ms, a frame or two of the
trigger's lateness) of the plain start, and past that the stream starts at the playhead and the window is cut. An **at-once** hand-over (the GPU gave up:
overload, silence) is told nothing about a refusal that is still ahead (`takeoverAhead`; one that is due is kept): otherwise the pane would hold the GPU's last
picture until the stream reached it, up to five seconds. **With no start-up measured for this cut** (the ladder's key resets on every edit, so a GPU play's takeover is usually the first stream it sees) the takeover is led by
the start-up of the last key that had one (`createLadder`'s seed: the spawn and the first frame are the machine's, not the cut's; `ladder.expected` is what the
page's trigger reads too), and only the very first of a page session by `DEFAULT_STARTUP` (150 ms), as `handoverDue`'s trigger assumes, not at the playhead.
**A takeover led by such a guess is retimed once** (`createFrameGate`'s `retime`, `RETIME_AFTER_FRAMES` = 4): the gate judges drift against its own floor and
cannot see a constant lag, and the backend paces from the first frame, so a stream that starts slower than the guess (a 250 ms start-up for 150) would trail the sound by
the difference (100 ms) for the rest of the play, and one that starts faster would lead it. After four frames settle the floor, one that is further off than the
staleness budget (75 ms or more) says `retime` once; `ladder.retimed(floor)` makes what that stream really took (the head start it was given and the floor) this cut's start-up, replacing the guess, so a key
retimes at most once and a stream started where it was for another reason (a fade's window, the end of the cut) never. A takeover that has **not yet taken
the pane** (its first frames are before where the GPU stops, or it has not shown one) and whose restart would be led differently (`retimeHelps`: a start-up past `MAX_LEAD` is led by `MAX_LEAD` again, so `ladder.retimed` says no and the stream plays on)
is restarted from where the sound is (`beginStream` from a microtask, never from inside the callback; the decision is `restartsOnRetime`), as a takeover again, so the GPU's session goes on drawing and the pane never shows an older picture; one that is **on the pane** plays on, because a
restart would freeze it for a start-up to win back a lag of a tenth of a second, and only the next stream is led right. A plain stream is led as it always was and never retimes. `playback-sync.test.ts` runs a takeover through the real
ladder and gate for no window, a window on time, a window late and an unmeasured ladder, and holds the steady lag to a frame (three for the slow first start). **A play holds the picture at the playhead it
started from** (`new GpuPlayback(fps, playStart(ui.time, outputLatency, midPlay))`) until the audible time reaches it: the first requests are not for the clock
less the latency, which is before the paused frame (up to nine frames replayed with a Bluetooth headset). Rebuilt in a running play (an edit, a resize: the
effect ran again without a seek, `playSession`) the session starts at the audible picture instead, `ui.time - latency`, which is what is on the screen — and no earlier
than the playhead the play began at, so a rebuild within the latency of Play or a seek does not rewind the picture. A hand-over starts the stream through the same ladder (`takeover`): the stream is *not* `streaming` (so the route stays `gpu` and the
surface stays up) until its first frame **at or past where the GPU stops** is shown, and only then does the GPU's session end and the surface go. A
session that was given up on is **barred** for the rest of that play (`gpuBarred`: until a deliberate seek or an edit, not for a stream restart for
lag), so a GPU that failed or cannot keep up never flips back and forth with the stream. **A play the stream took over at a refusal is taken back**
(`TakeBack`, `gpu-playback.ts`): when the session stopped where the engine said (`GpuPlayback.resumable`: a planned hand-over, or a decline at Play
whose answer names the refused frame; not `failed`: a frame that failed, `session`, an overload, or a request that was rejected or never answered,
`giveUp`), the stream, once it has been on show for `READY_SETTLE` (1 s), asks `frames.ready(at, ..)` (`hint: 'ready'`, with the pump's `client` and
next `seq`, so a ready request that reaches the backend after a newer request of the page, the paused frame once the play stops, is superseded and
primes nothing over it) for `lead` past what is heard and no earlier than the refused frame: `READY_LEAD` (0.6 s), twice what the last answer
took, or room for the GPU's session to begin its first frame early after the route is back (first frame + `SHOW_AHEAD` + 0.1 s), whichever is
most, capped at `READY_MAX_LEAD` (2.5 s) so what is made ready is played well inside the backend's 10 s. Only `stream` with no `play` ends the
take-back for the play (`never`: the setting, no surface, no plan from there); `stream` with `play.ahead` (nothing within the backend's 4 s yet), a
superseded answer and a request that failed (logged) are `later`, asked again `READY_EVERY` (1 s) after the answer came, doubling with each `later`
in a row up to `READY_MAX_WAIT` (8 s), so a cut the GPU draws none of costs the one worker that draws a scan every 8 s at most. A `ready` answer's
`play.resume` is where the play from there is made ready. The GPU's session begins a first frame's cost before it (`firstFrameLead`: what the last
take-back's first frame cost, `learnedLead`, kept apart from the steady round trip of the session the stream took over, `handoverTrip`, which is the
estimate until a take-back has been measured; never less than a frame), and `SHOW_AHEAD` (0.3 s) before the session begins the route is the
surface's again (`returning`: `streaming && !returning` in the route, so the bounds go out visible; the surface is not shown before a frame is drawn on
it, and the pump, `streaming && gpuPlay === null`, asks nothing). The `GpuPlayback(fps, resume, true)` holds its picture at `resume`, and once its
first frame is on the screen (`gpuShown`) the stream stops, the bar is lifted and the play is the GPU's again (and may hand over again later). A
session that declines before it drew (a refused frame, the bounds not delivered yet, something over the frame on a surface above the page) leaves
the stream playing; one that failed ends the take-back (`abandonTakeBack`). A declined session and a time made ready that went by (`MISSED_AFTER`)
are asked about again after a wait of their own count (`TakeBack.retry`: 1, 2, 4, 8 s, which a `ready` answer does not reset and only a play taken
back does, the next hand-over's `TakeBack` starting from nothing), so a take-back that keeps failing at the switch costs a primed play every 8 s at
most, and pausing, a seek or an edit ends it. **What is left at the switch:** the first frame is begun by an estimate of what it
costs. That estimate is the first frame a session drew (`GpuPlayback.firstTrip`, which opens the cursors and so costs more than the steady round trip the
median settles at; a first frame over `FIRST_TRIP_MAX` (0.5 s) was a cold start, the backend built or a probe measured, and is not kept) until a take-back has measured its own
(`learnedLead`), so the first take-back no longer begins by a steady-state number that is too small and lands late. It can still land a frame early
(the picture holds a frame ahead of the sound) or late (the stream already showed a frame or two past `resume`, and they are shown again) by what the estimate is off:
the cost of a first frame is the backend's and is not measured here. **A take-back from a stream that never was the GPU's** (declined at Play, read from the plain
clock) no longer steps the picture back by the output latency: the take-back is asked for in the time the stream's picture is in (`shownTime`: the clock less
`takeoverLatency`, which is nothing for such a stream), and the session is begun with that latency (`GpuPlayback`'s `startLatency`) and eases from it into the sound's
(`latencyAt`: over `EASE_PER_SECOND` seconds for each second of the difference, 1 to 4 s, so the picture runs at most an eighth slower than the clock meanwhile and
never stands still or goes back); a stream that took a GPU session over is already in the sound's time and nothing eases. **A stream that takes the session over in the middle of an ease** reads the clock less the sound's latency
(`GpuPlayback.settledOffsetAt`), not where the ease had got to (`offsetAt`, the picture's, which the hand-over trigger and `takeoverAhead` still use): a stream keeps the offset it starts with, so the eased value would leave it ahead of the sound by what was left of the ease until its next restart, and the settled one is a single step at the hand-over. Under Proxy only the first request is rejected as the stream is (`playWaiting` →
`playbackWaiting`). The status bar names the renderer of each drawn frame (`GPU 960×540 · 14 ms · adapter`; a repeat is not a new frame and
changes nothing). Pausing ends the session (the effect's cleanup), and the settled frame comes back through the ordinary GPU route. In the
browser harness `getPreviewFrame` answers a forward request `stream` (no GPU), so playback is the synthesised stream as ever; `?gpusurface=1` pretends
a surface and has the GPU play, `&gpuplay=stream` has it decline every session and `&gpuplay=ahead` has it draw for two seconds and announce a
refusal (the hand-over), and take the play back at once when asked (`ready`), so a play cycles GPU, stream, GPU. Tests: `gpu-playback.test.ts`
(the request arithmetic, the decision, the hand-over, the overload, `resumable` and `TakeBack`), the Preview's wiring pinned in `playback-sync.test.ts`,
`output-latency.test.ts`, the `GPU playback` cases of `frame-pump.test.ts` (the pump over the real Svelte runtime), and the ladder's `startup`.

**Shared components** (`components/editor/`; `shared-components.test.ts` keeps the dialogs, the Inspector's rows and the toolbar on them).
**`Modal`** is the shell of every dialog: the scrim (`--scrim` at 55 %, one `z-index` of 50 — a later sibling, the
update dialog, stacks over an earlier), the panel (`--line-width` border, `--shadow-lg`), a header with an icon, the title (the
dialog's accessible name, `aria-labelledby`) and a named close button (an `IconBtn`, `title="Close"`, an `x` icon), `trapFocus`,
Escape, and an optional `footer` snippet drawn under a rule; the body is the dialog's own. What differs is props:
`width` / `height` (px, never wider than the window), `busy` (a run that cannot be walked away from: Escape, the scrim *and* the
close button are off, and the button is gone), `dismissOnScrim` (off for a dialog holding typed input or chosen options),
`initial` (a selector for the field that takes focus on open) and `rescue` (see below). The close rules are the pure
`mayClose(via, {busy, dismissOnScrim})` and `scrimClick` in `modal.ts`: a click closes only if the *press* began on the scrim
too, so selecting text in a field and letting go over the dark no longer closes the dialog. Policy per dialog: Export
`dismissOnScrim={false}` and never `busy` (closing mid-render leaves it running); Voiceover `busy={generating}`,
`dismissOnScrim={scrimCloses(text, generating)}`, `initial="textarea"`; Compose music `busy={generating}`, `dismissOnScrim={false}`, `initial="[data-initial]"`; Fit / Stems / Update `busy` while they run; Settings none.
**`SliderRow`** is one numeric property: label, slider, number field, and a 24 px slot for the keyframe button, on one grid
(`72px 1fr 60px 24px` — `NUMBER_COL`, room for `100.00s` in the 12 px mono type — the slot kept when empty so every slider in the panel is the same length; `reserve={false}` in
a dialog; `minmax(0, 1fr)` so the row shrinks to the Inspector's 260 px minimum without clipping a value). The row is a size container: a labelled row under
`STACK_BELOW` (280 px) puts its label and number on one line and the slider the whole width under them (S-M1: at the Inspector's 250 px minimum the
track was 28 px and is 226), and the thumb's room at the ends of the travel (`MixSlider`'s `--pad`) is taken back into the gaps beside it, so the visible
track starts and ends where its column does (S-P2) and shares its left edge with the select or field above it — taken back by half a
thumb but never more than the 8 px gap (`trackFit`: up to a 16 px thumb the track starts on the column's edge, the theme's 24 px thumb
starts it 4 px in), so neither the slider nor a thumb at an end crosses into the label or the number column. The slider is
`MixSlider` (`solid`: drawn like the plain range) so a drag writes **one edit on release**, Escape / pointercancel / blur
abandon it, a run of arrow keys is one edit and a double-click puts the property back to its rest value. **Only the thumb
takes hold, so a click elsewhere on the track no longer jumps the value** — a deliberate change from the native range it
replaced, as in the mixer: a jump on the first click would make a double-click three edits (jump, jump, reset). The rest value (`neutral`) is a
tick on the travel, and a property that goes both ways (`bipolar`, by default a travel across zero) fills from it instead of
from the left. The number is a field (click, type, Enter or Tab to write, Escape to put it back; `1.1` on a 0.25 step is fine):
what is shown is `value × scale` with `digits` decimals and a `unit` (`PERCENT`, `DEGREES`, `TIMES`, `SECONDS`), and the geometry,
snapping, readout, entry parsing and key steps are the pure, bun-tested `slider-row.ts` (a typed entry is NFKC-normalised, so full-width digits parse, and held to `limit`, a fade
as long as its clip on a 5 s slider, and to the digits shown: a fade is 0.01 s, a title's size 0.1 %). A value is *at rest* only when it
is exactly there — a 0.4° rotation reads 0° and can still be reset or typed to 0. **A write goes to what the edit began on**: a typed
entry is written when the field blurs, and the click that selects another clip blurs it after the selection has moved, so the row
reads its `scope` (clip, title, playhead time; `Pending` in `slider-row.ts`) when a drag, a key run or a typed entry *starts* and hands it
back with the value (`at`); the entry is parsed with the **spec it began with** too (a fade typed on a 20 s clip and committed by the click on a 3 s one is not
clamped to 3 s), and focusing the number field starts a fresh `Pending`, so one left behind by a row that was disabled mid-focus is not inherited; the Inspector's helpers (`setTf`, `setCol`, `setCam`, `patchMask`, `setFade`, `moveTitle`, and a keyed
number's `keyAtPlayhead`) read that clip. **A plain field** (`numRow`, a title's Text / Color / Box / Font / Bold, an effect's parameters, the
Transitions tab's length) is no different: its `change` comes with the blur, by when the selection has moved *and the field has been
re-rendered with the new selection's value*, so reading either writes the other clip's number onto this one. `FieldEdits`
(`field-edit.ts`) notes the scope on `focus` and the typed text on `input` and `compositionend`, and the commit takes both from there (`noteFocus` /
`noteTyped` / `endEdit` in the Inspector); a select or a checkbox changes at once and only needs the scope (an effect's
boolean parameter, denoise's `track_noise`, is a `CheckRow` with `pending`). A bun test holds every
text and number input of the Inspector to this. Rest values are the model's
`DEFAULT_TRANSFORM` / `DEFAULT_COLOR` / `DEFAULT_REFRAME` / `DEFAULT_MASK`. The Inspector's other rows (read-only values, plain number
fields) share the label column and end where the sliders' numbers do, a field's unit (`s`) sitting in the keyframe slot. The ◇ is a 24 px `IconBtn` with a `diamond` icon (filled while a key sits at the playhead).
A plain `<input type=range>` (Settings, the timeline zoom) gets an 18 px hit box and `min-width:0` from `layout.css`.
**`ToolbarToggle`** is a button of the timeline toolbar: 24 px high and at least 24 px wide, one radius, and one "on" for every kind
of button — the amber outline and wash (`kerf-400` border, `kerf-300` on `selection-fill`, a pair the contrast guard holds to 4.5:1)
whether it is a tool, a mode (snapping is a pressed magnet, not a word that changes width), a view or a menu with something chosen.
`pressed` is a toggle (announced as one), `on` lights without announcing, neither is an action; `bare` is no outline while idle (tools,
zoom), `square` a picture-only button. Its states are `.k-tt` in `controls.css`, which the veil leaves alone.
**One control scale for the panels**: `Btn sm` is `--control-sm` (28 px; it was 30) beside every field, chip and tile in a panel.
**`Chip`** (`.k-chip`) is for what is *on or off* among choices — `pressed` is required, so a chip never reads as an action; an action is
a `Btn`, and a ghost `Btn` is a quiet one (the hover wash is the veil's). **`ChoiceChips`** (one of several: a radio group, one tab stop,
the arrows move and choose) draws `Chip`s with `role="radio"`, which say they are chosen with `aria-checked` in the same on look; an
option that cannot be chosen is `disabled` and a held group `pending`, both the disabled ink, never `opacity`. So every chip in the panels
and dialogs is one height (28 at the default density: they were 29.4, 27.4 and 21.4), and none is drawn by a style helper (`chip.ts`,
`settings-ui.ts`' `chip` and the dialogs' copies are gone). `a11y-guard.test.ts` reads every plain `<button>`'s `style` where
declarations go in it — its start, or after a `;`, in a quoted style or a template literal — and fails on a call there to any helper,
plain or a member (`look(on)`, `looks.chip(on)`), but the two it names with why (the keyboard editor's `keycap`, an action that
records a shortcut, and a track header's `flagBtn`); on such a call handed a state, or a choice there between two written looks
(`on ? 'border-color:…' : '…'`), on a button that does not say its state (`aria-pressed` / `-checked` / `-selected` / `-current` /
`-expanded`); and on the chip's on wash written on a button. It does not see `style:` or `class:` toggles, a helper's value inside a
declaration (`color:{tone(x)}`), or a component's `style` prop. **`NumberField`** (`.k-num`, `number-field.ts`) is the one number in a box: 28 px, mono, right-aligned, its unit inside the box,
`xs` 58 / `sm` 90 / `tc` 110 px, the edge every field and select has; Up / Down step the text (Shift ten), Enter or leaving writes once
(a run of arrows and Enter is one edit), Escape puts the text back and is the field's only when there was something to put back.
**The kit does not change what gets written**: a typed number past `min` / `max` is *refused* — the box goes back, nothing is written,
`onRefuse(typed, why)` says it — unless the field always held one to its end (`outside="clamp"`: the editing lengths in Settings,
whose stored value `clampSeconds` holds too, and a transition's 0.05 s floor, whose `check` still refuses 0 and less); a word or an
empty box is refused the same way; a field with rules of its own reads by them (`read`: a time by `timeDisplay.parseFrame`, a
template's number by `valueRefusal`, a text box's width by `boxWidthRefusal`, an animation's timing by `checkAnimation`, Motion's
length by `parseMotionLength`) and what they read is written exactly, never rounded or held to an end (the ends only hold the
arrows); nothing that does not change the value is written, judged relative to its size (`same`: an hour in, a fixed 1e-9 took a
re-typed timecode for a change and `toPrecision(12)` moved it off its frame), and for a field that shows its own way, nothing that
would show what the box already showed: a time stored off its frame (a new title's 3.0 s end at 29.97 fps reads `00;00;03;00`, an In
of 1/30 s on a 25 fps clip reads `00:00:00:01`) typed back, or stepped up and down again, keeps the stored time — only a step or an
entry that changes what is shown writes, and then the frame's time exactly. The write goes to `scope` as it was at focus; while it is
in flight the box shows it only on that scope (`sameTarget`, the Inspector's ignores the playhead). While the field is `pending` (an
edit in flight; the box is read-only, so this is text typed before it began) Enter and leaving drop it (`whilePending="drop"`):
the time fields and a title text's fields dropped it before too; the effect parameters and the Transitions tab's length used to write
it regardless of the lock and now drop it; a template's number hands it on (`whilePending="hand"`) and `TemplateSection` holds it and
makes it when the edit is done, as it always did. The unit shows beside a number or what is being typed, not beside an empty box's
placeholder. It is the Motion tab's Length, the export's custom size (2..65 535 whole pixels, `MAX_EXPORT_SIDE`: a bound on what is
typed, GIF's own largest side, not the engine's, which takes any `u32` — a codec's own limit is the export's to report; the settings
line, the platform check and the harness's export say the size as the engine evens it, `evenSize`), a template's
number, the editing lengths in Settings, an effect's number, the Inspector's times, the Transitions tab's length, the caption import's
Shift times and a title text's box width, delay and duration; `controls-kit-guard.test.ts` parses every component's markup (any quoting
of `type="number"` or `inputmode` decimal / numeric, whatever other attributes hold) and names every other number input and why it
stays (the slider row's own, the grade's, the mixer's, the playhead's timecode, a shake's seed, a title colour's opacity, the forms
that validate a draft on save). **`SectionHead`** is the one heading over a group: small caps in the muted ink, a rule of
`--line-width` out to the edge (on by default, `rule={false}` in a dense spot), what the heading carries (a Reset, a count, a menu) as
`children`, `level` for an `h3`, `as="span"` inside a disclosure's button, `icon` before the label; one margin, `12px 0 8px` (`.k-head`),
none above the first thing in its box and none below the last; `data-section-head` marks the label (`history-ui.ts` finds History by
it). `.k-overline`, `OVERLINE`, the proxy queue's `h3` and the settings' own `.06em` caps are gone, the library's Titles tab's too. **`--panel-pad`** (12 px, `kerf-tokens.css`) is every panel's
inset from its edge: the Inspector, the library's tabs and header, Deliver, the scopes, the dope sheet's bar and labels, Sound FX, the
proxy queue, the agent (its tab strip reaches the edges through it) and the transcript; it was 8 in the scopes and the dope sheet, 10 in
Sound FX and the proxy queue, 14 in Deliver. The mixer keeps 8 between its strips (two 108 px strips and the 120 px master fit the
Audio workspace's 370 px at 1366 only so) and its strips start their words 12 in. **`Tile`** (`.k-tile`) is a preset in a grid: one line, an ellipsis, the
tooltip. **`Hint`** is the box that says why a tab's controls are off, the same in Effects, Transitions and Audio. **`CheckRow`**
(`.k-check`) is a checkbox with its words, box first, the whole row the target. **`EmptyState`** is a panel with nothing to show: one icon,
one line, one reason, optionally a button (the Inspector, the notification log, the Transcript and the dock's watermark, which offers
*Open Library* and *Reset workspace*). Two small classes in `controls.css`: `.k-select` (a native select drawn as a field, its
chevron two gradients of the muted ink, so it follows the theme; use `background-color`, never the `background` shorthand, beside it),
and `.k-swatch` (a colour input as a field-high swatch). `tip-guard.test.ts` lists `Chip`, `Tile`,
`EmptyState`, `NumberField` and `SectionHead` among the components whose `title` is theirs. Pills (`radius-full`) are for count badges and dots; chips, buttons and the shell's small controls are `--radius-sm`.

**Tooltips are the `tip` action, not `title=`** (`tip.ts`, attached with `{@attach fromAction(tip, () => …)}`: Svelte 5.63
warns on `use:`, `class:` and `{@const}`, and `bun run check` fails on warnings; `tip-guard.test.ts` fails on a native `title` on any plain element, on a
component that would pass one on to a plain element, and on one set from script — `Btn`, `IconBtn` and `ToolbarToggle` take a `title`
prop and route it to the action). It takes a string or `{ text, keys, detail }` — `settings.tip(label, actionId, detail?)` makes
one with the user's key (`keys`, drawn as keycaps by `accel.ts`) and a muted second line, so a long hint is a noun plus a sentence
instead of a paragraph in one line (a string's lines after the first are its detail). One tip is up at a time: it shows after 400 ms
(60 ms right after another has gone, so a row of buttons reads as one sweep, and at once when the keyboard focuses a control —
`:focus-visible` only, a click that focuses is not asking, and never a field you type in — `raisesFocusTip`: it would cover the next one),
and goes on a press, a scroll, leaving or Escape. **Escape only dismisses; it is never consumed**, so a slider's Escape-to-abandon and a dialog's Close
work with a tip showing. It is dismissible and
persistent but **not hoverable by design** — a tip that took the pointer would sit over the next toolbar row and eat the click meant for
it. **A context menu holds every tip back while it is open** (`holdTips`; the menu's own info rows used to raise one over the label beside them — the info row's detail is a line under it now). It is the menu's surface (`--surface-raised`, `--shadow-md`, `--radius-sm`), `role=tooltip`, and `aria-describedby` points at it
while it shows — the whole tip when it says more than the element's name, only its detail when the name *is* the tip's text
(`describeTarget`: a screen reader would say the label twice); an element with no name of its own (an icon button) takes the tip's text as its
`aria-label`, since the `title` that used to name it is gone. One element per *document* (`realm.ts`), so a detached panel window draws its own; no fade under
`prefers-reduced-motion`. The timing (`createTipController`), placement (`placeTip`) and the rest are pure and bun-tested; the tip
does not appear on a disabled control in engines that drop its pointer events (Chromium delivers them; WebKit untested).
**Context menus are keyboard menus** (`ContextMenu.svelte` over `menu-nav.ts`, shared with the menu bar's `stepFocus` / `typeahead`): it
takes focus when it opens — the panel for a pointer, the first row when it was opened from the keyboard (the Menu key, Shift+F10, Enter
on a button; judged from the invoker's `:focus-visible`) — ↓ ↑ wrap, Home / End jump, Enter / Space run, a letter jumps to the next row
that starts with it, Escape closes and gives focus back to the invoker, Tab closes and goes on. Rows are roving-tabindex `menuitem`s; a disabled
row is `aria-disabled`, not `disabled`, so it takes focus and says why; the lit row is one at a time (`:hover` and the keys' `:focus-visible`, the
pointer moving focus to the row it is over). The capture-phase key handler keeps a menu's keys from reaching the page's shortcuts. An action that
opens a dialog finds focus on the invoker, so the dialog's own focus return works. At 1366×768 an ArrowDown used to scroll the page and
close the menu. A menu opened from the keyboard starts on its first *runnable* row (`startRow`). **A row may open a submenu** (`type: 'submenu'`, one
level, drawn as a panel of its own beside the menu because a scrolling panel clips what is positioned inside it): → or Enter opens it
and focuses its first row, ← or Escape closes it (Escape closes one level), hovering opens it and a pause of 260 ms lets it go, the
parent stays lit while it is open, and `tidyMenu` / `heldForPreview` / `contextRows` treat its rows like the menu's. **A row that is off is
one line**: its `reason` is a tooltip beside the panel (`role="tooltip"`, never over a row) while the row is lit by the pointer, the keys or a
tap / click on it (`lightRow`: a touch screen has no hover and not every browser focuses a tapped button), not a second line — five off
rows doubled the clip menu to 805 px. The bubble goes on the side **away from the open sibling panel** (`menu-bubble.ts`): with a submenu
opened to the left of a menu against the window's edge it hangs beyond the submenu rather than over the row that opened it. A group of radio chips (Settings' proxy size and preview
source) is one tab stop (`tabStop`: the chosen chip if it can take focus, else the first that can — Preview source disables all but "Always original"
while proxies are off) the arrows move through (`roving.ts`; selection follows focus, except Proxy size, where a choice rebuilds every proxy, so its
arrows only move focus and Space / Enter choose); a chip that is on or off carries `aria-pressed`, the Settings rail `aria-current="page"`, and a button that is a picture or a glyph has a name
(`a11y-guard.test.ts` scans the markup for each, and that the one focus rule lists `textarea`).
**Progress bars say what they know** (`ProgressBar.svelte`, `.k-progress` in `controls.css`): a `progressbar` with an accessible name that fills to its
value, or — with none (a download of unknown size, a stage that reports nothing, an export waiting on its proxy) — sweeps a segment along the track
rather than parking it at 30 %; under `prefers-reduced-motion` the whole track is tinted instead (`progress-guard.test.ts`). Its `flex` is `1 1 auto`: with `flex: 1` (basis 0) a bar under a label in a column — every run dialog — was drawn 0 px tall.
**About Kerf** is a dialog (`AboutDialog`, `ui.aboutDialog`; `about.ts`): version, platform, build, licence, and *Copy version info* — the text a bug
report needs, the same lines that are on screen.

**Modals are modal.** Every dialog is a `Modal` (above), which uses the
`trapFocus` action (`src/lib/modal.ts`: takes focus, wraps Tab, restores focus on
close; Voiceover starts on its textarea via `initial`), and `+page.svelte` makes the app behind them `inert` and returns early from its global key handler while
any is open — Space / Delete / J-K-L / ⌘Z would
otherwise edit the live project under a dialog; a file drop is ignored then too.
Every shortcut — bare keys and ⌘ chords alike — stands down inside any text input /
textarea / select / contenteditable. **Focus survives a run and a menu.** A dialog whose footer
swaps for a run (Export, Voiceover, Stems, Fit, Update) passes `rescue` and marks its footer actions
`data-rescue`: when the button that had focus is replaced or disabled a `MutationObserver` moves it to
the live action (Generate → Cancel, and back to Generate when the run ends) or to the dialog root,
not `<body>` (`focusLost`, pure). On close focus goes back to the control that had it; if that is
gone (the menu entry that opened the dialog) to the menu bar's tab stop (`data-focus-return`) **when
a menu entry that opened a dialog was run from the keyboard** — anyone else is left on `body`, since
a focused menu title would take Space from play / pause. The bar's `byKeys` ends with a pointer press,
Tab, or focus given back (Escape, a chord), so it cannot leak into a later dialog a shortcut opens. **A scrim click never loses typed input**: Export ignores it (its options
come back too); Voiceover ignores it while the script is non-empty (`scrimCloses`) and keeps the
script as a draft (`kerf.voiceover.draft`, cleared by a successful generate, not kept for a script
regenerated from an existing voiceover); Settings / Update / Fit / Stems still close on it.
**Recovering a crashed untitled project**: after the first load (and before a launch file is
opened) `offerRecoveries` in `+page.svelte` asks `listRecoveries` and, per session, newest first,
`askRecovery(recoveryCopy(info))` — a native three-button dialog, **Recover · Discard · Not now**
(`recovery.ts` holds the copy and `recoveryChoice`; a dismissed or unrecognised answer is Not now, and
the two-button fallback offers Recover / Not now, never Discard). Recover asks about this project's
unsaved work first (`okToReplace`), then `editor.recoverProject(id)`; after one recovery the rest wait
for the next launch. The browser harness has none.
**Nothing unsaved is dropped silently**: once saved a project is a
SQLite file and every edit is committed as it happens, so only a never-saved,
non-empty project (`editor.hasUnsavedWork`) can be lost — New, Open, the window's
close request (`onWindowCloseRequested`) and the updater's *Restart now* all
confirm first (the plugin replaces `window.confirm` with an async one, so it cannot be used as a
guard). **A confirm names its buttons as verbs** (`confirm-copy.ts` is the copy deck as data): the
unsaved-project prompts are `askUnsaved` — a native three-button dialog, **Save… · Don't save ·
Cancel** (Discard on New / Open), "Save…" opening the save dialog and going ahead only once a file was
written (`proceedAfter`), and a dismissed or unrecognised answer always Cancel so nothing is lost; the
rest are `confirmAction(message, title, { ok, cancel })` — *Restart anyway*, *Reset all*, *Apply and
replace*, *Replace* — where `labels` is a required argument, so a Yes / No prompt cannot be asked. A platform that cannot show
named buttons falls back to the plugin's own two-button `ask` with the same labels (without Save); the browser harness has `window.confirm`. A
render is `editor.exportRun` (progress + cancelling), not dialog state: closing
the export dialog mid-render leaves it running, the status bar shows it with a
**Stop**, and reopening the dialog shows the same bar; how it *ended* is `ui.exportOutcomes`, also not dialog state
(the Deliver panel's *Recent exports*, the dialog's result view — see the Deliver panel). The `invoke` wrapper
rejects any argument holding NaN / Infinity (an emptied `<input type=number>`),
which JSON would turn into `null` and the backend into an opaque deserialize
error; the Inspector's number fields also snap back to the clip's value when
the entry is empty, negative or clamped, and keep a title's End after its Start.

Every toast is also a **notification log** entry (`src/lib/notifications.svelte.ts`,
a fourth runes singleton). Components import `toast` from *there* rather than from
`svelte-sonner` — a drop-in wrapper, so no call site changed — because a toast is
gone in four seconds, which is fine for "Clip copied" and useless for the model
download that failed with a reason worth reading. The title bar's bell opens
`NotificationCenter.svelte` (All / Unread / Problems as `Chip`s, per-row read toggle, `Mark all read` and `Clear`
as `Btn sm` — the panels' one 28 px scale, no longer 22 px pills) and badges the unread count, red when anything unread actually failed.
Errors and warnings also linger longer on screen than sonner's default. **The log keeps a notice's
`description`** (the reason under a failure — "permission denied (os error 13)") and shows it under the
line; the panel takes focus when it opens and Escape gives it back to the bell. A failure toast leads with what was being done
and then says why — `Export failed — Permission denied (os error 13)` (`failure-copy.ts`: the backend's
`invalid argument:` / `media engine error:` layer off, the first letter up; `Couldn't …`, never `Could
not`) — and a finished file is named by its file, `Exported cut-1x1.mp4` with *Show in folder*. The finished-file toast stays ten seconds, not sonner's four (`FILE_TOAST_MS`), and **the log keeps where the file is**:
a notice may carry `reveal` (the path, as data; `toast.success(line, { reveal })`, stripped before it reaches sonner) and
`NotificationCenter` draws **Show in folder** for it — safe to replay an hour later, since it opens the file's folder
(`reveal_path`), unlike an action closure. Every file result — an export, the cover frame, a thumbnail, the project, a captions / interchange / marker file, a transcript — takes
its options from `folderOption(path)` (`folder-option.ts`), which gives the toast its button and the log the path; a toast that draws
`action: { label: 'Show in folder'` itself fails `folder-option.test.ts`. A long reason is a toast's first line and the log's `detail`.
The log is
deliberately *not* replayable — a toast's "Undo" action is dropped rather than kept (as is any other `action`), and a toast shown again
under its own `id` (a progress line, a held Ctrl+Z's count) rewrites its entry instead of adding one,
since an hour later it would undo whatever the newest revision is, not the edit the
notice was about. It is also why the failure paths that used to reject into nothing
(`fetchSpeechModel`, `analyzeQueue`'s per-asset catch, the media bin's `runAnalysis`
calls) now report: a notice that is never raised cannot be recovered from a log.

**Keyboard shortcuts are an action registry, not key checks.** `src/lib/keymap.ts`
(pure, bun-tested) names every shortcut as an action — id, label, group, default
chord(s) — and `+page.svelte`'s one window handler asks `settings.actionFor(e)`
which action an event is and runs that id's entry in a `Record<ActionId, handler>`
(an action without a handler is a type error; a handler returns `false` when it
did not take the key). Nothing else spells a key: menus and tooltips read
`settings.shortcut(id)` / `withShortcut(label, id)`, and `keymap.test.ts` scans the
sources so a hand-written `(⌘Z)` or `shortcut: 'Del'` fails. Chords match what the
key *types* (`KeyboardEvent.key`, so AZERTY / Dvorak get their Z; a non-ASCII
character falls back to the physical key's US letter; Shift is dropped from
punctuation, since `+` is Shift+= on one layout and bare on another; a key that
would not read back from its stored spelling — `ß`, macOS's no-break space for ⌥Space
(which is `Space`) — is never recorded as something that silently vanishes). `Mod` in the
stored spelling is ⌘ on macOS and Ctrl elsewhere, and a chord means *exactly* its
modifiers — the old handler ignored extra Shift/Alt and took ⌘ or Ctrl everywhere;
`keymap.test.ts` holds the defaults against a copy of it (the differences: ⌘⇧S
stays Save as a second default, ⇧J-style accidents and Ctrl-on-Mac are gone), plus the
bare keys added since (`ADDED`: N / Y / U / Q / W / S) and the modified chords added for linked A/V
(`ADDED_SHIFT` ⇧D detach, `ADDED_MOD` ⌘L link, ⌘K split, ⌘G go to timecode and ⌘T add title, `ADDED_MOD_SHIFT` ⇧⌘D reattach / ⇧⌘L unlink). **Edits that name a time or a range** (`edit.splitAll` ⌘⇧K *Add edit to all tracks*, `edit.lift` `;`, `edit.extract` `'`,
`edit.rippleTrimStart` / `edit.rippleTrimEnd` ⇧Q / ⇧W, `edit.rippleDeleteGap` Alt+Delete, `edit.history` unbound) and **moving about the
cut** (`playback.prevEdit` / `nextEdit` ↑ / ↓, `select.atPlayhead` `D`, `select.prevClip` / `nextClip` / `laneAbove` / `laneBelow` ⌘ + arrow,
`select.extend…` ⌘⇧ + arrow, a *Selecting clips* group) are the registry's; `focus-area.ts` `needsEditorSurface` keeps ↑ ↓ and the page keys
from stealing a panel's scrolling, and a focused clip hands its arrows to `ops.ts` `runNav` (`frontend-timeline.md`, *Editing at the speed of a keyboard*).
The test's `ADDED`, `ADDED_SHIFT`, `ADDED_MOD` and `ADDED_MOD_SHIFT` hold each of them. **Where a key may edit the cut** (the root of the "a key meant for a panel reached a clip" bugs: the grade wheel, the transcript, the dope sheet): every `ActionDef` carries `edits: 'cut' | 'none'`,
required, so an action added without the decision does not compile, and `focus-area.test.ts` names the set. A `'cut'` action — one that changes
the cut or the clip selection — is run by the page handler only when the keyboard is in the timeline or the preview (`[data-editor-surface]`, and
their dock tabs: a tab names its panel in `data-tab-panel-id`, a group's header is the panel its active tab opens), or on nothing in particular
*and the timeline is the last dock area the user worked in* (`mayEditCut`). **Nothing in particular** is the editor window's page body, the menu
bar's menus, and every control outside the dock — the title bar's buttons, the status bar, a banner, a toast, a dialog's return — so Export, Settings
or the bell closed with Esc, focus back on its button, leave Delete on the still-selected clip working. A **detached window's body is not** nothing in
particular: it is the panels popped out into it, a `panel`, unless the editor itself is in it (`areaOf` is told the main document; Delete in a popped-out
Inspector's body never deletes a clip). `noteArea` listens for `pointerdown` and `focusin` in every window and remembers `editor` or `panel`; the last
area **starts as the timeline** (a fresh start and an opened project, `forgetArea`, called from `ui.projectReplaced`), a clip dropped on the timeline from
the library says so (`setLastArea`), and so does *Focus the timeline*. So Delete after focus fell to `<body>` from the Inspector, the transcript, the
dope sheet, the library or the mixer does nothing to a clip, however the panel lost its element; transport, undo and redo, tools, view, file actions
and `marker.add` (tapping M while playing) are `'none'` and stay global; `title.add` and `sfx.add` stay `'cut'`. **A refused key says so**
(`ops.cutKeyRefused`): one quiet, deduplicated notice under one id — "Delete selection edits the timeline — click it first, or press F6" — unless the user
has a text selection (their copy and cut are the browser's, and are not prevented); a refused Select all *is* taken (`cutDenied`), so it does not
highlight the page. The shortcut sheet says the same in one line (`editNote`). **Focus the timeline** (`view.focusTimeline`, F6, View menu; `'none'`)
raises the timeline panel, focuses the lanes' one tab stop (`timelineStop`: the tab-stop clip, else any clip, else the toolbar's first button), sets the
area, and is the one key a text field does not keep, so a keyboard-only user is never stranded in a panel. Escape is `'none'` and still shrinks the bin's
asset selection, but lets go of the clips only from where the clips are (`keyMayEdit`). While a **context menu** or its submenu is open *in a window
that is still open* (`contextMenu.holdsKeys()`; a menu whose window closed is closed, and `pagehide` closes it) the page handler ignores every key, chords
included. Unmodified keys inside the menu bar are the bar's only while one of its menus is open — a title that got focus back after Esc is as good as any
button. The dope sheet's own `dopeKey` table keeps its job (copy / cut / paste / delete of
*keyframes*); its `swallow` entries are now redundant for keeping a clip safe — the area rule stops the page whatever the table holds — so a new
edit action needs no entry there. `elementOf` takes an event target in any window (a detached panel's `Element` is not this window's). **Split at playhead** is `edit.split` (⌘K; Edit menu and the clip menu, which says why when it is off): the selected clips the playhead is inside, or — nothing selected — every clip under it, cut on the frame it is on, a link group as one cut (`planPlayheadSplit`, `key-edits.ts`; one Undo per cut made). **Roll, slip and slide have keys**, a frame a press (`repeat: false`, since each press is a revision): `<` / `>` roll the cut nearest the playhead (the playhead follows it), `Alt+,` / `Alt+.` slip the selected clip's footage, `Mod+Alt+,` / `Mod+Alt+.` slide it — each tried first on a scratch copy through `previewEdit` (the drags' own port), so a limit or a locked track is a sentence, not a refusal from the backend. **`?` opens the shortcut cheat sheet** (`ShortcutSheet`, `shortcut-sheet.ts`: every key in force, grouped as the settings list is, read-only; Help › Keyboard shortcuts…) and *Customize keyboard shortcuts…* is the rebinding editor (`app.keyboard`) — the two used to be one dialog. The registry's *Save project…* is one label for one command; the File menu says *Save project as…* once the project has a file.
**A long timeline lane culls its clips** (`frontend-timeline.md`): a clip outside the visible window, or a narrow one drawn on the lane's canvas, has no button, so Tab and the clip keys reach only the clips in view; scroll or zoom to one first. The lanes are one Tab stop (roving `tabindex`).
**Only what the user changed is stored** (`Settings.keybindings`, opaque to Rust
like `theme`: `{ version, bindings: { id: [chord…] } }`, patch-written, `null` when
nothing is customised), so an untouched action follows the running build's defaults
and changing a default needs no migration; `KEYMAP_VERSION` / `MIGRATIONS` carry a
customisation across a rename or split, and `parseKeyOverrides` drops unknown ids
and unreadable chords and forgets anything equal to the defaults (a stored `[]` is
a deliberate unbind). `resolveBindings` keeps what fires unambiguous: a customised
chord beats another action's *default* (a later build's new default never steals a
key already in use), and any other collision goes to the earlier registry entry.
An action marked `repeat: false` (paste, duplicate, marker, ripple toggle, play /
pause, the file commands, …) acts once per press — the page swallows a held key's
auto-repeat — while stepping, zooming and undo keep repeating.
**Settings › Keyboard** (`KeyboardSettings.svelte`) is search, click-to-record
(Esc cancels, Backspace removes, Tab leaves), a conflict prompt naming the other
action with Swap / Unbind / Cancel (`applyRebind` never guesses; Cancel has the
focus, so a held Enter cannot answer it), per-row Reset — on offer whenever the
chords in force differ from the defaults, and asking the same question when another
action has since taken one (`applyReset`) — and Reset all, and a read-only list of the keys that are *not* rebindable (Esc
abandoning drags and closing menus and dialogs, Tab, Enter / Space on a focused
control, a widget's arrows, wheel and click modifiers). Focus goes back to a row
after every change: focus left on the page behind a modal stops Escape closing it.
**Presets** (`KEY_PRESETS` in `keymap.ts`): Kerf (the defaults), Premiere Pro, DaVinci Resolve and
Final Cut Pro, each an override table over existing action ids (a `mac` table where the Mac's keys
differ), applied as ordinary overrides (`presetOverrides`), so resolving, conflicts and per-row Reset are
the usual ones. The Keyboard section's **Preset** select shows the one in force (`presetOf`, *Custom* when
none) and replaces stored changes only after a Replace / Keep question. `keymap-presets.test.ts` holds
every preset to known action ids, readable chords and no collision on either platform. Left out, and why:

| Preset | Not mapped | Why |
| --- | --- | --- |
| Premiere Pro | Ripple Edit / Rate Stretch / Pen / Hand / Zoom / Type tools, Insert / Overwrite (, .), 5-frame steps, workspaces (⌥⇧1–9), Duplicate (⌘⇧/), apply transitions (⌘D, ⇧D) | No such action in Kerf; ⌥⇧ / ⇧ + digit types a symbol, which a layout-following chord reads as the symbol; ⇧/ is not a chord. Ripple mode takes B. Add Edit (⌘K), Add Edit to All Tracks (⌘⇧K), Lift (;), Extract ('), Select Clip at Playhead (D) and next / previous edit (↓ ↑) are Kerf's own defaults; Q / W are `edit.rippleTrimStart` / `edit.rippleTrimEnd` (Premiere's Ripple Trim Previous / Next Edit to Playhead) and the trims that follow ripple mode move to ⇧Q / ⇧W. |
| DaVinci Resolve | Pages (⇧2–8), Trim mode's roll / slip / slide split, Blade at playhead (⌘B), Insert / Overwrite (F9 F10), Loop (⌘/), Select Clip at Playhead, a Lift / Extract key (Resolve deletes a marked range with Delete / ⇧Delete) | No such action, or ⇧ + digit (as above), or no Resolve key; the Trim tool (T) is Roll. Ripple Start / End to Playhead are `{` / `}` (what ⇧[ / ⇧] type on a US layout; `edit.rippleTrimStart` / `edit.rippleTrimEnd`), which a layout that needs AltGr for them cannot press; the trims that follow ripple mode keep Q / W. Split Clip (⌘\) is `edit.split`; Resolve's runs on every auto-select track, Kerf's on the selection, and Add Edit to All Tracks keeps ⌘⇧K. Next / previous edit are ↓ / ↑ (the marker steps are ⇧↓ / ⇧↑). |
| Final Cut Pro | Position / Range / Hand / Zoom tools, Connect / Insert / Append (Q W E), 10-frame steps, Share destinations, a marked-range Lift / Extract (a range selection with ⇧⌫ / ⌫, which are the clip deletes here) | No such action; ⇧← / ⇧→ stay a second. Blade All is ⌘⇧B (`edit.splitAll`), Select Clip is C (`select.atPlayhead`), previous / next edit are ↑ / ↓. |

The vendor keys above were set from memory of each editor's documentation, not checked against a running copy of it.

**Settings** are their own runes singleton (`src/lib/settings.svelte.ts`) behind the title bar's gear (⌘,). `SettingsDialog.svelte` is a
rail of **nine sections** — General, Appearance, Editing, Preview & playback, Performance, Analysis, Agent, Keyboard, Advanced; it opens on
General — and a **search box** on top of the rail. A section is a component of its own (`Settings<Name>.svelte`) made of `SettingRow`s
(`id`, label, hint, control right or stacked), and `settings-index.ts` lists every row's id with the words that should find it: a query
hides every row it does not match (`useFilter()` context, `settings-filter.ts`), the panel then shows each section with a match under its
heading (counts on the rail; a rail click scrolls to the section), Escape clears the box before it closes the dialog.
`settings-index.test.ts` scans the section files and holds rows and index to each other, so a row that cannot be found, or an entry
nothing answers to, fails a test. **A row says what it does in two lines**: its `hint` (an attribute or a snippet) is held to 190 characters by
the same test, about two lines in the narrowest text column; what else there is to know is the row's `detail`, behind a **More** button at the
end of the hint (`aria-expanded`, `aria-controls`; *Less* closes it) — the Inspector's notes' button, not a tooltip a keyboard cannot reach — and
a check of this machine or the server's state is the row's `now` snippet, under the words and their More (descriptions ran to four and five
lines). The guard **fails closed**: an expression in a row's words must be a string literal, a ternary of literals (`+` is a sum), or
`TABLE[key]` with the table in the same file, else the test fails and says how to write it; a value that is not words (a time, a count) is
listed with its width (`VALUES`), and words kept in another module are measured from it (`ELSEWHERE`: Preview source reads
`PREVIEW_SOURCES`). A row's `now` line has its own bound, 120 characters a run of words; the transcription's on / off line is the
speech-model row's `now`, one line. Each More is named for its
row (`More about Reset all settings`). A lone button on the right of a row takes a 128 px column (`SettingRow`'s `.ctl.side:has(> .k-btn:only-child)`), so Open logs / Show
file / Reset layout… / Reset all… line up instead of four ragged left edges. The Keyboard page opens under the same heading and blurb as every
other section (`SettingsDialog` hands it its `sectionHead` snippet; its own search, for actions and keys, stays, since the dialog's search does
not index shortcuts). Where each setting lives (**every control is wired end to end**):
**General** — *Time display* (`time_display`: timecode / seconds; `settings.setTimeMode` sets `timeDisplay.mode`, which every readout
follows, and is read back on launch), *Reopen the last project* (`reopen_last_project`) and *Recent projects* (the list `recentProjects`
prunes, with *Clear* behind a confirm; the same list is File › Open Recent). **Appearance** — the theme library (pick one and it is in use at once; per
row a text button *Customize…* / *Edit…* — the one way into the editor, which holds colours, corners, spacing and typefaces — and
copy, export, and for the user's own rename and delete), *Match the system's light and dark setting* with a theme for each, and
Import… / Export…. The row of themes is also what the settings search finds for every colour, shape and typeface word. **Editing** — the defaults a fresh session starts with, one opaque JSON object
`Settings.editing` (`{snap, still_seconds, title_seconds, park_playhead}`, `editing-prefs.ts`, read field by field and clamped, never trusted;
*Move the playhead to the clip you select in Color and Motion*, `park_playhead`, on by default, is `frontend-timeline.md`'s parking):
*Snapping on at launch* (sets `ui.snap` once on load and again when changed; the toolbar toggle stays the session's), *Length of a still
image* (`placementOut(asset, still_seconds)` is the source end of every single placement — the bin's *Add at playhead* / *Append*, the
Inspector's, the empty Preview's and a bin drag — *Append all* is the backend's `concatenate` and keeps its default) and *Length of a new
title* (`addTitleHere` — the titles lane's +, *Edit › Add title at playhead* — and *Add text*). **Preview & playback** — proxy size and preview source (`ChoiceChips`, the one radio-chip
component: one tab stop, arrows move; proxy size only moves focus because choosing one rebuilds every proxy), safe areas, the GPU preview
and its status line. **Performance** — the CPU limit as three named budgets over the kit's `SliderRow` (a field to type in, one write on release, double-click back
to Balanced; it was a bare range with a readout), read back as "9 of 12 cores for Kerf · 3 left"; while it is dragged or stepped the presets,
the cores and the words follow it (`onLive`, counted by `threadsFor` in `cpu-budget.ts`, the mirror of the engine's `threads_for` that
replays its tests), and what is written is on the presets' 5 % steps (`snapPercent`: a typed 33 is 35).
**Analysis** — a master "analyze on import" and one switch per kind (`auto_analysis`; the same set decides what an agent's `analyze_asset`
runs when it names no steps), the **speech model** (select, status, *Download now* with a progress bar showing bytes and a **Stop**:
`ui.fetchSpeechModel` / `ui.stopModelDownload` over `model-progress`, a stopped download is a notice, not an error) and the voiceover
model. **Agent** — *Review the agent's edits* (`agent_review`; turning it **off** asks, and the question says that task work lands too and that a proposal already waiting stays; the hint and the Agent panel's review-off strip, `reviewOffNote` in `agent-status.ts`, say the same, and the strip does not claim edits land while a proposal is still open), *Let agents connect* with the listener's state
(`mcpStatus`: off / listening on URL / why it is not / starting) and when an agent last came, the *address* (validated before it is sent,
`addressProblem`; the server restarts by itself; `KERF_MCP_ADDR` in the environment wins and the row says so — a restart-required note
rather than a silent no-op; a network address needs the token), the *access token* (require switch; masked until *Show*; *Copy*;
*New token…* asks; **a `token_problem` — the token could not be saved or made — is said under the switch and in `McpConnect`**, `?tokenproblem=1` seeds it in the harness), and **Connect an agent** (`McpConnect.svelte`, also the Agent panel's Connect card: the endpoint plus per-client setup
— Claude Code's one-line command with the `Authorization: Bearer` header, a `mcpServers` JSON for Cursor / Windsurf / Cline / Zed, VS Code's
`.vscode/mcp.json`, Claude Desktop through `mcp-remote`; `mcp-clients.ts`; the token is dots in the snippet until *Show token*, a copy
always takes the real text; outside the compact card, chips pick **tool sets** from `tool_sets` — *All* by default — and `withToolSets`
(`mcp-connect.ts`) puts `?tools=…` on the endpoint and both snippets, Claude Code's URL quoted; the pick is the page's state, not a setting). All of it goes through `setMcpSettings` / `mcpConnectionInfo` / `regenerateMcpToken`; **turning the server off or the token requirement off asks** (`CONFIRM.serverOff` / `tokenOff`), and a switch whose write is refused puts its box back (`flip`: the box moved by itself, the state it shows did not). A change that restarts the listener (address, switch, token requirement) is followed with `awaitListener` — read again until `listenerSettled` (up / off / failed), at most five seconds — and the address says what happened (`addressNotice`: listening on it, why it did not, `KERF_MCP_ADDR` wins, or *Address saved* while it is still starting), never what was hoped for. A `settings-changed`
event (an agent's `set_settings`) carries the `SettingsView` and is `settings.noteChanged(view)`; one without it (`null`) reads the settings again. Every on/off setting is a **`Switch`**: the native checkbox (`role="switch"`, so Space flips it) drawn as a switch (`.k-switch`: a 28 × 16 track whose corners follow the theme's roundness, the knob muted on the inset when off and `text-on-accent` on the amber when on, pairs the contrast guard already holds), in a 36 × 28 px label so the press need not land on the track; its `SettingRow` takes `for` so the row's name toggles it. The lengths of a still and a new title are `NumberField`s (arrows half a second, Shift five, held to `LENGTH_RANGE` as `clampSeconds` holds a stored one); the − / + stepper is gone. **Keyboard** — described above.
**Advanced** — *Open logs*, *Show the settings file* (`reveal_settings_file`), *Reset layout* (every workspace to its preset, the question
Window › Reset all workspaces asks: `resetAllWorkspacesAsked`) and *Reset all settings* (confirm; `reset_settings` keeps the old file beside
the new one and the agent door — address, token — as it was; `settings.resetAll()` reads everything that is read once again and the dock
is rebuilt, `workspace.rebuild()`). The percentage is clamped by the engine, so the view that comes *back* from `set_settings` is what
renders, not the value asked for; in the browser harness `api.ts` answers from localStorage (`kerf.settings.*`, the layout, theme,
workspaces, keybindings and editing defaults as JSON strings) over `navigator.hardwareConcurrency` so the dialog is drivable under
`bun run dev`.

**Media that has gone, media taken out** (`library-actions.ts`, words and counts in `library-copy.ts`). `mediaStatus.missing` is what `missing_assets` says
(read with every status refresh and once more when a project comes up: `checkMissingOnOpen` opens **`RelinkDialog`** by itself when anything is
gone). A bin card carries a `missing` badge, the bin a banner with *Relink…*, the asset's Inspector a callout, and the bin's menu *Relink to another
file…* / *Remove from project…*. **Relink** (`pickRelinkPath` → `check_relink` → `relink_asset`) keeps the asset's id, place and every clip; the dry run refuses a file that cannot stand in before
anything is asked, and for a different recording of an asset that *has* analysis asks first (`relinkDropsAnalysisCopy`); it says afterwards that the analysis was dropped. The dialog
speaks of one file or several (`relinkIntro`), and each row's buttons carry the asset's name (`Locate broll.mp4…`). `?relinkto=other.mp4` makes the harness picker choose a different file. **Remove** confirms: unused media is a plain question; media a clip (or the open proposal —
`getStagedTimeline` is counted) uses says what goes with it and passes `force`, one `Remove media` step that cannot be undone (the media is gone);
both are held while a proposal is previewed.
**Partial accept** (`review-picks.ts`, the Agent panel's card): every change has a checkbox (and each group header a tri-state one, library changes
a `Library` group); nothing ticked is the whole proposal. Ticked changes go to `apply_staged_subset` (`editor.applyStagedSubset` → `#apply` with
`review`, the proposal closes only when the backend says `closed`; a stale cut asks first, as for Apply). **A linked picture and sound go together**: the card says
*Comes along — linked to a clip you picked* beforehand (`comingAlong` runs `closeOver` — the one closure `staged-subset.ts` also takes before it merges, the port of `merge_subset`: links, the new track, and the moves that leave a track picked for removal — over the live cut and the proposal; the base is not on the page, so the live cut stands in for it) and the toast
is the backend's own sentence (what came along, what no longer applied, how many are left). The Apply button says `Apply 2 of 4`. *Undo step*
(`undo_staged_edit`, a small icon beside the badge) takes back the agent's latest step inside the proposal. **A discard is restorable**: the toast's
Undo and the panel's *Restore* card (`editor.discarded`, read whenever no proposal is open — a read that fails or was overtaken by a project load / a new proposal leaves no card; an edit re-reads it, so the card says *The timeline has changed since* and *Restore* asks first, `CONFIRM.restoreStale`) call `restore_discarded_edits`. Core drops the kept copy when a newer proposal is applied or the project is replaced (`core-project.md`).
**Export asks before it replaces a file** (`export-overwrite.ts`): the files the render will write (the path, or one `-9x16` sibling per delivery shape)
go through `pathsExist`; the file the native save dialog returned is skipped (it asked), every other one that exists is asked about once.
**Music structure** (`MusicStructure.svelte`, `music-structure.ts`) is the Inspector's view of `get_music_structure`: the energy curve (`getEnergy`, asked
once per asset), a line per bar, the intro and a coloured band wherever a stretch repeats (the longest repeating phrase wins over the halves inside it);
under the clip's *Music* section and the asset's *Music structure*.
**File › Open Recent** is `settings.recent` (`recentProjects`, pruned; refreshed on open and save) in a submenu with *Clear recent projects…* (asks); the page runs
it (`onMenuCommand` → `openProjectAt(path, true)`, the unsaved-work question included). **Jobs you may stop** (`job-line.ts`): the status bar shows
the one in front — framing the shots (`smart-crop-progress`, `cancel_smart_crop`), a cover frame, a speech model download, an import (also a ✕ in the
library header and a Stop on the empty bin) — with its percentage and **Stop**; a stopped run is a notice (`isCancelled` in `report`), not an error.
**Long lists are read a page at a time** (`paging.ts`): `getHistory(limit)` / `listTasks(limit)` return the newest 100 edits / 30 tasks, the Agent panel
says `100+ edits` and *Show older edits* / *Show older tasks* ask for more; undo / redo cope with a head older than the page (`undoable`, `redoable`).
**The refusals the engine gained are mirrored** (`clip-limits.test.ts` replays `review_tests.rs`): `link-ops.ts` `addClip` / `trim` / `setSpeed` refuse
footage past the end (`SOURCE_EPS`), a negative start, a clip left on another of its lane *after* the ripple (`checkOwnLanes`, `runEdit`'s `lanes`) and a
speed outside `MIN_SPEED..MAX_SPEED` (a linked partner too); the harness runs them, and the Inspector's typed In / Out asks `trimRefusal` first so the
sentence is the backend's, said at once.

The **update flow** is its own runes singleton (`src/lib/updater.svelte.ts`,
alongside `editor`/`ui`/`agent`): it runs a *silent* check at startup and every 6 h through `api.ts`'s `checkUpdate` / `installUpdate` / `relaunchApp` (on Windows, where the plugin ends the process itself inside the install, `installUpdate` downloads, then tells the backend that the run may end without a `RunEvent::Exit` (`gpu_preview_leaving`) and installs, and says `gpu_preview_staying` if the install failed: `installAfterDownload` in `update-exit.ts`, only with a GPU backend up (read after the status was asked for again, `readyAfterRefresh`: the page's copy is not refreshed when the renderer goes from FFmpeg's to the GPU's), both words bounded at 2 s so the install's own error always shows, and a failed install lets go of the installer package the plugin holds (`discard`, `releaseDownload`: the downloaded bytes, not the update, which a retry downloads again); elsewhere `downloadAndInstall` as ever), and drives
`idle → checking → { current | available → downloading → ready } | error`. The
title bar's version chip turns into an amber "⬇ 0.18.0" button when something is
available and opens `UpdateDialog` (release notes, download progress, then
**Restart now** — which warns first when the project has unsaved changes (the same fact in the dialog's
banner). The download **holds the dialog still** (`busy`, no Hide): on Windows the plugin's `downloadAndInstall` launches the
installer and exits the app when it is done, past every close guard, so a hidden download could take unsaved work and a running
export with it, silently. **Install asks first, on Windows only** (`installPrompt(risk, isWindows())`, `confirm-copy.ts`; macOS and Linux do not exit after the
download — the update waits for *Restart now*, which asks about unsaved work itself — so they keep the plain flow; `downloadingNote` is
then null, and on Windows it is *Kerf may close when the download is done, to install it.* under the progress bar, never a footer line that
repeats the title): with an unsaved project the three-button *Save… · Install anyway · Cancel*, with only an export, an analysis or an import
(or 360 stitch) running a two-button one saying it will be stopped, and nothing at stake no question; `install()` itself ignores a second press while one runs. The line over the body reads `Current 0.24.0 → 0.25.0 · 1 Oct 2026`
(`versionLine`, not "Installed … →"); a failed *check* is titled
"Couldn't check for updates", never "up to date", says so in a sentence with the raw error under a
*Details* disclosure, and the AppImage fallback note shows only for a failed install on Linux
(`isLinux`, `keymap.ts`) — `update-copy.ts`). **The card does not move between available, downloading and installed**: the Modal
centres it, so while an update is on offer (`u.update`; checking, up to date and a failed check keep their own height) the body keeps the
tallest height it has had (a `ResizeObserver` floor read unrounded from `borderBoxSize` — `offsetHeight` rounds, and a floor half a pixel
over the body grew it and logged a ResizeObserver loop as an error — never less than
`BODY_MIN_PX` = 140, the tallest of downloading and installed with the unsaved warning on two lines) and the footer keeps the buttons' height
while the download leaves it empty; its warnings are `Icon`s, not a typed ⚠. The
dialog auto-opens the first time a given version is seen (remembered under
`kerf.update.seen` in localStorage) so declining doesn't nag every launch. The
`Update` handle the plugin returns stays module-local in `api.ts`, which hands the
UI plain data — so the browser harness can fake the whole flow: `bun run dev`
with **`?update=1`** offers a synthetic 0.99.0 and simulates the download, making
the dialog explorable without a signed desktop build.
`bun run dev` with **`?staged=1`** seeds a synthetic agent proposal (a tightened
intro) *and* the ready task it belongs to (without the flag there is no ready task: a card offering to apply a change that does not exist), which is how the whole review flow — card, preview swap, apply, discard — is
driven end-to-end without a desktop build; its `stale` flag is computed as the backend's is (the history head is not where it branched), so editing first makes Apply ask. **`?empty=1`** is a first run (an empty library, a cut with its two empty tracks, no queue; **Import media** there is not a dead end: the harness has no picker or disk, so each press brings in the next of its three sample files — `pickMediaPaths` / `importAsset` answer from `sampleCatalog`, a video's proxy is queued as the backend does, and once all three are in the library the press says "Importing media is available in the desktop app" again; `harnessCanImport`; **`?import=all`** is a picker that chose every file left, so a batch and its analysis queue can be looked at; an imported sample starts un-analyzed and gets its numbers as each step finishes, as a real file does; **`?analysis=failed`** fails the b-roll's loudness step until it is run again, so a failed analysis is explorable; **`?agent=analysis`** starts an analysis of the song a moment after load that the page did not start, as an agent's does; **`?agent=connected|quiet|down`** is an agent that spoke 4 s ago, one that did 10 minutes ago, and an endpoint that is not listening, so each state of the Agent panel's status line, its setup card and the first-run card's agent row can be seen — with none of them the harness has no agent at all); **`?slow=1`** makes the simulated analysis steps last 2.4 s each, with progress ticks, so the step counter and Stop can be looked at (with `?music=1` as well it also removes the song, so there is a removal
to draw). **`?music=1`** lays the harness's song (`music.mp3`,
always in the library, with a bar grid) on its own track A2 — bar ticks on the ruler and
*Fit to video* (see frontend-timeline.md) are then one right-click away.
The library and review commands the desktop app answers have harness twins with the backend's wording:
**`?missing=1`** leaves the b-roll and the song without a file, and hands back a LUT file that is gone from Choose LUT… (`pickLutFile`, `inspectLut`) (`missingAssets`, `relinkAsset` — kinds judged by
extension, analysis kept only for the same file name — and `removeAsset`, which refuses a used asset without `force`
in the backend's words), **`?tags=1`** tags the interview (`location: Cumbuco`) and the b-roll (`location: Jeri`) — `editAssetTags`, `listTags` and `assembleByTag` run on
the in-memory assets with the spelling, edits, filter, vocabulary and grouping of `tags.ts` (the faithful, bun-tested port of `model/tags.rs`; the
assembly's plan, `planAssembleByTag`, is `Project::assemble_by_tag_inputs`), **`?recent=1`** seeds `recentProjects`, **`?exists=1`** makes `pathsExist` answer yes (the
overwrite prompt), and the staged proposal carries core's entry ids so `applyStagedSubset` (the port in
`staged-subset.ts`, tested case for case against `model/subset.rs`), `undoStagedEdit`, `discardedStagedEdit` and
`restoreDiscardedEdits` run on it. Playback ids are `session * 2^32 + n` (`playback-id.ts`, session from
`playback_session`; see app.md).
`data.ts` keeps only the `STATUS_MAP`/`PRESETS` presentation bits —
all project data renders from the real backend.

`src/lib/api.ts` is the backend bridge: `inTauri()` decides between `invoke(...)` and a
**seeded in-memory sample with working local timeline ops** (what the page hands a harness setter is copied at the boundary,
`fromPage`, as the desktop's IPC copies an argument: a chain or a key list built from a clip on screen holds Svelte `$state`
proxies, which the harness's `structuredClone` of its cut cannot copy — `setVideoEffects`, `setAudioEffects` and `setKeyframes`
threw with an entry already in the chain), so every edit/analysis/waveform
is explorable in a plain browser via `bun run dev` (frames return `null` there → Preview
keeps its placeholder; `getWaveformRange` answers from `src/lib/sample-waveform.ts`, a
deterministic stand-in shaped like the engine's pyramid read — stereo or mono per the
asset, zeros outside the media, the analysis's silences as a noise floor, and a clipped
stretch so the clipping colour is visible; `getFilmstrip` answers from
`src/lib/sample-filmstrip.ts` with a strip of the engine's *shape* — generated SVG
sheets labelled with each thumbnail's source time and index, black padding after the
last one — whose geometry comes from `src/lib/filmstrip-geometry.ts`, the faithful,
bun-tested mirror of the engine's interval ladder, thumbnail width, sheet layout, plan
and `Filmstrip::frame_at` / `locate` (the lookups a consumer makes against a real strip
too)). **Ripple in the harness is a port, not a
lookalike**: `src/lib/ripple.ts` is the *faithful*, bun-tested mirror of
`Timeline::ripple_from` (its test replays the Rust tests case for case, same clips and
numbers, so a rule changed in kerf-core has to change there or a test names it) and
`src/lib/multi-edit.ts` the same for `Timeline::move_clips` / `remove_clips` (same
checks, same messages), and `src/lib/edit-modes.ts` for the edit modes
(`rollEdit` / `slipClip` / `slideClip` / `splitRemove` plus their `*Range`
functions — the clamp a drag holds the pointer to — replaying the Rust tests, messages
included; `api.ts` runs them in the harness, `editor.roll` / `slip` / `slide` /
`splitRemove` / `splitRemoveClips` are the thin actions over them). **Linked A/V is the same
arrangement**: `link-groups.ts` + `links.ts` mirror `model/links.rs`, the `*Linked` modes live
in `edit-modes.ts`, `conformLinks` (the sync lock) in `ripple.ts`, and `links.test.ts` replays
the Rust cases name for name; **`link-ops.ts` is the pure mirror of `Project`'s link-aware ops
and of `run_edit`** (`runEdit`: scratch copy, per-lane ripple, sync lock with the named clips as
anchors, guard, orphan dissolve), which `api.ts` composes through `devRun` (a scratch copy, so a
locked partner leaves the harness untouched, like the backend), every edit taking an optional
trailing `link` (`false` = the named clip alone), plus `detachAudio` / `detachAudioClips` /
`extractAudio` (answers `AudioDetached {timeline, detached, skipped}`) / `addAssetAudio` /
`reattachAudio` / `reattachAudioClips` / `linkClips` / `unlinkClips`; `links-corpus.test.ts` replays kerf-core's own answers
(see Linked A/V above) through it. **Range edits** (`range-edit.ts`, the port of `model/range_edit.rs`: `splitAllTracks`,
`liftRange`, `extractRange`, `rippleDeleteGap`, built from `splitClip` / `splitClipLinked`, `cutEndAt` / `cutStartAt` (the two cuts
`splitRemove` is made of, now exported by `edit-modes.ts` as Rust shares them), `relinkSides`, `spansOverlap` / `runsIntoUnlinked`,
with `link-ops.ts` as `project/range_ops.rs`: `runEdit` with ripple **off**, the sync lock and guard on, the label `Split all tracks (N clips)`
/ `Lift range (N clips)` / `Extract range (N clips)` / `Ripple delete gap`): `range-edit.test.ts` replays the Rust unit tests and
`range_ops_tests.rs` (and the random lane-legal and in-step runs with the engine's own LCG), `links-corpus.test.ts` the
engine's answers for 112 more cases, the harness not mirroring `Timeline::check_new`. `api.ts` `splitAllTracks(at, trackIds?, link?)` /
`liftRange(from, to, trackIds?, link?)` / `extractRange(..)` / `rippleDeleteGap(trackId, at, link?)` answer `EditDone<R>`
`{timeline, result}` (`result` = `CutAll` / `RangeEdit` / `GapClosed`; `skipped` names the locked tracks left alone),
none takes `ripple` (the harness and the backend ignore the project's mode for them), `trackIds` omitted is every unlocked
track; one frame is `1 / renderedFps(timeline, assets)` held to 1–240 fps (`EditEnv.frameRate`, which `devEnv` fills and the corpus
replay states as 30; `RangeCtx.nameOf` names a clip from `env.asset`), so a range that would leave a remainder shorter than it
is refused with the nearest range that works (never changed; `not_cut` for a cut); `lock_trimmed` is read as Rust reads it, by
comparing the timeline the op left with the one `runEdit` returns; `editor.splitAllTracks` / `liftRange` / `extractRange` / `rippleDeleteGap` resolve to `result`; `splitRemoveClips(cuts, side, link?, ripple?)`
takes `ripple: true` for Premiere's ripple trim to the playhead in one call (`api-range-edit.test.ts`). `audio.ts` schedules no clip with
`source_audio === false` — scheduling both a picture and its detached sound *is* the
doubling; the editor chrome for it is the Linked A/V paragraph above. **The harness cut starts
detached-and-linked** (V1 `c1` silent with `link_id`, A1 `c3` its sound for the same span — heard once;
`Project::sample` detaches the same way but then unlinks, because the kerf-core tests built on it
edit one clip at a time), so `bun run dev` shows the feature; tests that want the old shape start
from `reattachAudio('c1')` or `unlinkClips`. `api.ts` keeps the project's ripple flag in the harness state
(`getRippleMode` / `setRippleMode`; not an edit, no revision) and runs every local edit
that can change how much footage sits ahead of a clip — add, split, trim, speed, remove,
voiceover placement — through `devEdit`, `edit_timeline` in miniature (snapshot, edit,
`rippleFrom`), while the layout-deciding ones (move, reorder, ripple delete, cut range,
beat snap, paste) skip it as in the core; `moveClips` / `removeClips(ids, ripple?)`
reject as the backend does and leave nothing behind. `api-ripple.test.ts` drives it all.
**`applyEdits(edits, label?, {dryRun?})`** is several edits as **one** revision (`apply_edits`, `app.md`): `edits` are `{tool, args}` of the MCP
server's quick edit tools with that tool's own snake_case arguments (`ripple` / `link` per op; a string `"$K.path"` is op K's answer), and it resolves to
`{timeline, results, applied, label?}` (`AppliedEdits`). `editor.applyEdits(edits, label?)` is the `#apply` action (the proposal preview refuses it
first; a failing op rejects as an `EditRefused` naming it, `op 3 (trim): …`) and resolves to `results`. The harness has no backend, so `devApplyEdits`
in `api.ts` runs each op through its **single-op function** (`trimClip`, `setKeyframes`, … — the edit itself, refusals, ripple and links are the
single call's) and folds the revisions they recorded into one (`devHistory` cut back to the batch's start, one `user` revision named `label`, else the
edit's own or `N edits: kinds`, as `Project::batch`'s `batch_label`); a failing op or `dryRun` puts the timeline, the history and its redo branch back
(`api-batch.test.ts`). `batch-edits.ts` is the pure half and the table: `checkEdits` (what `check` refuses before the lock: no ops, more than
`MAX_EDITS` = `MAX_USER_OPS` = 300, a tool that is no edit, an unknown argument or edit field, `args` that is no map, a `lut_path` written as a
`"$K…"` reference — the backend reads the file before any op runs), `resolve`
(`"$K.path"`: digits only, own keys only, at most `MAX_REFERENCE_BYTES` copied per batch), **`literal(text)`** (a string that starts with `$` is a
reference, so text a user typed — a marker's name, a title's words — goes into `args` through it, `$100` becoming `$$100`; `batch-edits.test.ts` and
`mcp/batch.rs` hold the same vectors), `capLabel` (a name is cut at `MAX_LABEL_CHARS`, 200), `compactAnswer` (clips cut down to
id, asset, place and span), `batchLabel`, and `harnessEdits(api)` — the **clip-level** ops (cut and arrange, the range edits among them, volume / fade / speed, transform, colour,
grade, transition, effects, mask, blend mode, keyframes, motion presets, behaviours; each with the keys of its MCP parameter struct and the
answer the tool gives: the clip as it ended up, the pieces a cut left, `{left, right}`, a range edit's `CutAll` / `RangeEdit` / `GapClosed`, `"ok"`, or `null` where the harness does not know it: roll /
slip / slide, group move, `remove_clips`). A tool the backend runs that is not in the table (tracks, the master, markers, titles, captions, reframe,
library audio, linking, `add_clip_to_timeline`, `fit_music`, …) is refused in the harness by name; a clip an op names that the cut lacks is refused
(several single-op functions let it pass); `ripple` on an op is the project's flag forced for that call (`withRipple`). **The arguments
are the MCP tool's, which differ from the same-named `api.ts` function in places** (`set_delivery_format` without `fps` keeps the rate, the
function's clears it; `set_grade` patches, and its `lut_path` is a file the backend reads once before the batch takes the project (a file that
cannot be used refuses the batch; every path named is checked, so leave out one that is not changing; the harness asks its `inspectLut` about
each file before any op runs, `readLuts`, refusing as `op K (set_grade): …`, then sets the path at the intensity given, else the clip's of
that file, else 1); `set_mask` keeps what it leaves out; `set_transition` takes a `kind` and a
`duration`). The tests that drive the harness restore ripple mode, the history and the editor in an `afterAll`. `batch-edits.test.ts` fails
when `BATCHABLE_TOOLS` or `MAX_EDITS` differs from `mcp/batch.rs`.
`music-fit.ts` is the same arrangement for fit-to-length (`plan_music_fit`, `music_fit_clips` and
`Project::fit_music`'s checks, messages included; `music-fit.test.ts` replays the Rust cases), behind
`planMusicFit` / `fitMusic`.
**`types.ts` is checked against the serde types** (`types-mirror.test.ts`). It tokenizes the non-test `.rs` of `kerf-core` and `kerf-app`
(`#[cfg(test)]` items and the files only a `#[cfg(test)] mod x;` pulls in are left out), collects every struct and enum that derives or
hand-implements `Serialize` / `Deserialize` with the names serde puts on the wire (`rename`, `rename_all`, `skip*`, `alias`, `flatten` of a type it can
resolve, `tag` / `content`), reads `types.ts` with TypeScript 7's API (`typescript/async`: the `sync` client fails under Bun) (`extends`, `&`, `Partial` / `Pick` / `Omit` followed) and compares, for
each exported name that is also a Rust serde type: field names, a unit enum's variants with the literal union, an internally tagged enum's tags
**and each variant's fields**, an externally tagged enum's keys. **Names only**: not field types, not optionality. A Rust type whose shape the
source does not decide is *unjudged*, never failed: a hand-written `impl`, `flatten` of a map, an enum or a type it cannot find, `untagged`,
`transparent`, `from` / `into`, a tuple struct. It cannot see a payload built with `json!`, a macro-made type, or a command's loose arguments. A name on
one side only is fine; two Rust types of one name (`Easing`, `Curves`) pass the `types.ts` type when it agrees with **any** of them. **On a failure**
fix `types.ts` (a Rust field missing: add it, `Option` / `skip_serializing_if` is `?`; a property Rust lacks: remove it unless something reads
it), or, if the difference is on purpose, add an `EXCEPTIONS` entry (`type`, `side`, `member`, `why`; `rust` pins one file) — each is checked to
still be needed. A `types.ts` type that mirrors a Rust type of another name (`AnimationCurve` is `Curve`, `ExportProgress` is the core's
`VariantProgress`) goes in `MIRRORS`. CI's frontend job runs it on every code change, and the prek `types-mirror` hook runs this one file (under a second) on a commit that
touches a `.rs` of either crate, where `bun-test` fires only on a frontend `.ts` change.
**Composed music and band balance.** `api.ts`: `musicStatus` / `prepareMusic` (the SoundFont, ~32 MB) / `composeMusic(ComposeRequest)` →
`ComposeResult` (`Composed` + the refreshed `timeline`) / `cancelMusic` / `onMusicProgress` (`music-progress`:
`download_soundfont`, `waiting`, `render`, an agent's runs included), `getBandBalance(BandBalanceRequest)` →
`BandBalance` / `cancelBandBalance`; a stopped run rejects `music cancelled` (`MUSIC_CANCELLED`) /
`band balance cancelled` (`BAND_BALANCE_CANCELLED`), which a dialog stays quiet on. The ids are snake_case
inside the request (`track_id`, `replace_clip_id`), unlike the camelCase arguments of the older commands.
`music-score.ts` is the faithful mirror of the score's pure half — `scoreDuration`, `sectionSpans`,
`validateScore` (the engine's refusals, word for word, naming the section or chord; a seed over 2^53 - 1 is refused
too, `MAX_SEED`), `chordError` / `keyError` (the grammar only), `resolvedChords` (the chords **as played**: the last bar
of an outro that ends the piece is the tonic, as `resolve()` has it) and `planScoreToPicture` (validates the score
going in and the one coming out; never picks a tempo that ends the piece before a hit it already has; stops adding
hits at `MAX_HITS` and says how many it left out) — replayed from the Rust cases in `music-score.test.ts`, for the
dialog's live length and errors and for the harness. `music-place.ts` mirrors the placement in `project/music.rs`
(`musicBed`, `musicStart`, `putMusic`, `rehearseMusic`; `music-place.test.ts`) and `music-wire.ts` the structs' `deny_unknown_fields` (serde's "unknown field `x`, expected one of …" in Tauri's "invalid
args for command" frame, nested structs included). Under `bun run dev` `composeMusic` fakes the SoundFont download and render ticks and
lands an audio-only asset as long as the score on the `M` track (the same score is the same asset by path; its tempo
and bar analysis written from the score, from the chords as played), aligns to the first video track's cuts or the
markers, and refuses what the engine refuses. A placement is rehearsed on a copy of the cut with the render's length
**before** the render (a piece over another clip of its track — `{at: 0}` and then `{at: 2}` on `M` — is refused with
`the clip would overlap another clip on M at … — move or trim that one first`, unless ripple is on and only pushes it)
and checked again when it lands, as one edit that ripples like any other (`runEdit` with the clip as a lane); the asset
and its analysis are stored only after that, so a refusal leaves neither. `replace_clip_id` replaces the **whole music
bed** — every clip of that asset on the track — with one clip at the earliest start, the named clip's id, the first
clip's level / fade-in / effects / keys and the last one's fade-out (`Composed.replaced` is the ids, in time order,
`[]` for an added clip); a locked track, a bed linked to a picture and a clip that is not composed music are refused in
the core's words. `getBandBalance` picks its windows as `project/music.rs` does and words its
`notes` as `balance_notes` (`band-balance.ts`) but the measurement itself is made up (in a browser it takes
~0.6 s and honours Stop; under bun it is at once). `api-compose.test.ts` drives the bridge.
**Sound effects bridge** (`api.ts`; the panel that uses it is *Sound FX panel*, below). `sfxCatalogue()` → `SfxPreset[]`, `previewSoundEffect(spec)` →
the **bytes of the WAV** for `decodeAudioData` (the CSP has no `media-src` and there is no asset protocol; `null` in the harness, which
synthesizes nothing), `addSoundEffects(placements, ripple?)` → `{clips, timeline}`, `updateSoundEffect(clipId, spec, volumeDb?, ripple?)` →
`{clip, timeline}` (the **whole** spec: what it leaves out is back at its default) and `suggestSoundEffects(request?)` → `SfxSuggestion[]`
(a read; each `placement` goes to `addSoundEffects` as it is). A placement is a spec's fields flat plus `at` — **where the hit lands**, not where
the clip starts (a whoosh peaks 55 % in, an impact starts on it, a riser ends on it) — and `volume_db?` / `track_id?`; the types are `SfxSpec`
(what the backend writes: every field but `duration_s`), `SfxSpecInput` (what a caller may write: `{kind}` alone is one) and `SfxPlacement`;
`Asset.sound_effect` marks an effect's asset. `sfx.ts` is the harness's half and is pure: `SFX_CATALOGUE` is a **copy of the Rust table**
(`sfx.test.ts` parses `model/sfx.rs` and fails when a row, the kind order or a category label differs), `sfxAnchor` / `resolvedDuration` /
`sfxSpecProblem` the spec rules in the engine's words, `checkSfxPlacements` / `checkSfxSpec` / `checkSfxSuggestRequest` serde's refusals
(`unknown field …, expected one of …`), `planSoundEffects` / `putSoundEffects` / `rehearseSoundEffects` / `replaceEffect` /
`planSoundEffectUpdate` the placement of `project/sfx.rs` (the `FX`, `FX 2` … lanes where a span fits and a locked one is skipped, a start under
`SFX_HEAD_SNAP_S` before 0 put at 0, a deeper one cut off the head with a 4 ms fade-in, one under `MIN_SFX_CLIP_S` left refused naming the
time it can land, the rehearsal before anything is stored) and `suggestSoundEffects` a **lossy** mirror of `model/sfx_suggest.rs` (cuts,
transitions, punch-ins, titles, composed drops, analysed section changes, markers named `sfx:<kind>`, the opening, the density spacing and
thinning, the lower gain over speech; not the scene changes inside a clip nor the cover of a higher track). Under `bun run dev` an add places
stand-in assets of the right length (the same spec is the same asset by path), in one `Add sound effects` revision that ripples like any
other (`runEdit` with the clips as lanes) and stores the assets only once the placement went through. `api-sfx.test.ts` drives the bridge.
**The Compose music dialog** (`ComposeMusicDialog`, `ui.composeDialog`, `ui.openCompose(prefill?)`, inert-behind like
the voiceover's) is the voiceover's arrangement: `musicStatus` first, saying what the first piece downloads
(`soundfontNote`), then `music-progress` stages (`musicStageLabel`) under a **Cancel** (`cancelMusic`; `music cancelled`
stays quiet and returns to the form); failures are `Composing failed — …` toasts, `PreviewReadOnly` a notice. It cannot
be dismissed mid-run (`busy`) and holds what was typed (`dismissOnScrim={false}`, like Export). The form is
`compose-form.ts` (pure, bun-tested): style chips (a style moves the tempo only while it is still the old style's
default: `setStyle`), tempo, key, **Variation** (the score's `seed`, with a reroll button), and a **section list** —
kind, bars, a **chords line** (`I V vi IV`, `C | G | Am | F`; an arrow or dash between chords is not a chord:
`parseChords`), optional energy (the placeholder is the kind's default), up / down / remove and a start time. Faults are
shown per field as typed (`formIssues`: chord and key messages are the engine's, from `chordError` / `keyError`;
`general` is what only the whole score can say — no section, over 400 bars / 600 s, a kept hit past the end — and
`validateScore` is the oracle: a bun test holds `formIssues().any` to `validateScore() !== null` over a table), with the
live total (`24 bars · 54 s`); Compose's tooltip names the first (`firstIssue`). **Fit to the picture** lands on a video
track's *cuts* (a picker when several have any) or the *markers*, with a *Tempo change* slider (0–25 %, 6 %); it is off,
with the reason, until there is a cut or a marker (`alignChoices` / `alignProblem`, the cut count of `cut_times`). Hits an
earlier alignment wrote are kept (*Clear hits*): they sit at fixed times in the score. *Place*: after the music on `M`
(default) or at the playhead. With an alignment the dialog stays on a **result** (cuts on a beat / downbeat before →
after, the tempo change, hits added, the engine's notes: `alignRows`) and Done; without one it closes on a toast with
Undo. Either way the new clip is selected (`editor.composeMusic`, which also refreshes the assets and loads the analysis
the core wrote) and the playhead goes to its start unless it is already inside (`revealAt`). `Composed.replaced` is read
through `wasReplaced` (the ids of the clips replaced). Re-composing replaces the **whole music bed** — every
clip of that asset on the track, the segments Fit to video made of one piece (`musicBed`, `replaceNote`) — and is off,
with the core's reason, on a locked track or a bed linked to a picture (`composeOffer`). Reached from **File › Compose
music…** (`file.composeMusic`, unbound, held while a proposal is previewed), the Media tab's header (a music icon beside
the microphone) and empty bin, the Audio tab's *Music* block, the bin's **Edit & compose again…** (an asset's score, no
clip to replace) and a clip's right-click and Inspector **Edit & re-compose…** (`replaceClipId`; the button reads
*Re-compose*). The Titles tab does not offer it. An asset with a `music_score` — in the Inspector for a clip, and for a
library asset — has a **Composed music** section (`ComposedMusic`): the score's facts, its sections as a contour (width
by bars, height by energy: `sectionContour`), the edit button and **Band balance**: *Measure* calls
`getBandBalance({ clip_id })` (`{ asset_id }` without a clip), *Stop* `cancelBandBalance`; the answer is a row per window,
the whole stretch first, with a bar per band (sub, bass, L-M, mid, H-M, air: its share of the window's energy, the
dominant one lit, one scale for every row; `band-view.ts`) and the loudness, then the engine's notes. It is dropped when
the clip, its asset, trim or level changes, and cancelled when the section goes away.
This browser sample is a **dev harness only** — the desktop app always
uses the real backend and starts empty. State is two runes singletons: `src/lib/state.svelte.ts`
(`export const editor` — assets, timeline, analyses, selection, and the editing actions that
call the backend and apply the returned `Timeline`) and `src/lib/editor-ui.svelte.ts`
(`export const ui` — chrome state, playhead/zoom/playback, and `analyzeQueue` /
`runAnalysis(id, steps?)` / `stopAnalysis`: a batch analyzes **one asset at a time** — each pass is
ffmpeg-bound, so running them together only makes each slower — and stopping drops
the whole rest of the queue. `analyzeImported(ids, auto)` is what an import calls: nothing when the
master is off, else per asset only the kinds that are on and **not already done** (`autoSteps`; a
re-imported file redoes nothing, a failed kind is retried, transcript needs a backend), and
`ensureAnalysis(id, needed)` is what the Agent panel's quick edits call (`autoSteps` also skips what a file
cannot give: silent b-roll gets scenes only, a still nothing) — — Remove silences runs only
`silence`, Cut to the beat only `rhythm`, Caption the cut only `transcript` (`QUICK_EDIT_STEPS`).
`runAnalysis` re-reads the statuses afterwards and toasts each requested step that failed, once — "Couldn't detect silence for X" with the reason as the description, which the log keeps, and a **Try again** that runs that step alone, since the others still ran).
`ui.analysisWaiting` is the ids queued behind the run (`analysisQueued` is how many), so a bin row waiting its turn says `analysis queued` rather than `not analyzed`.
There is **no scripted demo phase machine**: the
editor chrome derives from real state — `MediaBin` shows a dropzone until `editor.assets` is
non-empty, `StatusBar` names two things apart (`status-facts.ts`) — the **project** (`30 fps · 1920×1080`: the delivery frame, else the first picture on the cut) with the cut's length, and, after a rule, `Selected broll.mp4 · 24 fps · 3840×2160 · h264`, the library asset's own facts, which it used to print unlabelled beside the cut's timecode — (plus the analysis, **with its file named** — `Analyzing music.mp3 · step 1 of 4 · detecting silence 35% · 2 more queued`, `analysisStatusLine`, the Preview's own chip names the clip under the playhead, often another — and a **Stop**; the tooltip says what analysis is and that editing never waits for it), and
`Preview` shows the decoded frame or, with nothing on the timeline, the first-run card (`PreviewEmpty`, below).
Each **bin row is the asset's specs**, not just its name: a real decoded frame
(`get_frame` 10% in, cached per asset across re-docks; the icon stays in the
browser harness, which has no decoder), the name with its `m:ss` duration beside it, the spec line
(`1920×1080 · 29.97 fps · h264 · stereo`), then one line of status — badges for 360 / still / how many
clips already use it, and **`MediaChips`** in its `compact` form: the preview proxy's badge (`queued` / `proxy 42%` / `proxy` /
`proxy failed`, tooltip carrying the reason; nothing for a still or audio file) and **one analysis pill** — `analyzed`,
`3 of 5 analyzed`, `not analyzed`, `analyzing…`, `1 failed` or `analysis off`, its tooltip listing the five kinds with their states (`analysisMeter`; a
kind the file cannot give is not counted: `applicable` / `chipsFor`). State is a mark and a tint as well as a colour. The Inspector's
clip header draws the five kinds *as words* (`Silence` `Scenes` `Loudness` `Rhythm` `Transcript` — the two-to-four letter tags needed a tooltip to be read: done ✓ green, not run outlined, running spinning, failed `!` red,
off dashed `–`; minus the kinds the file cannot give) from the same store plus an **Analyze** button — which, while a run is on that asset, is replaced by **`AnalysisRun`**: `step 2 of 5 · detecting scenes 35%` and a **Stop** (the same on the bin card, and the status bar's label carries the counter; `stepCounter` in `analysis-steps.ts`, the plan being the `steps` the run was asked for — unknown for a run left to Settings' switches, which counts nothing; the speech model's download is the transcript's step), and the timeline clip
menu lists how many are done and an `Analyze…` entry. The store is `media-status.svelte.ts`
(`mediaStatus`): `proxy-progress` / `analysis-status` events note into it, and it is re-read when the set of
assets changes and after a setting that moves what a status means. The **status bar** says which file
the frame under the playhead is decoded from (`preview from proxy (1280 px)`, `preview from original (proxy 42%)`, in red `(proxy failed)`,
`preview waiting for proxy (42%)` under Proxy only, which also puts a badge in the Preview pane —
`previewSourceNote`, judged from the statuses already held, nothing asked per frame; while that proxy is building or waiting (`queue`) the note is a
button that opens the *Proxy queue* panel, as the bin's proxy badge is for those two states and the Preview's waiting chips are, and is
underlined (dotted) so it reads as a way somewhere before the pointer is over it). **The status bar is one typeface**: the project's path
was mono beside a sans bar, now everything is the UI face with tabular figures. Its **context menu is the actions only** — the facts moved to the Inspector (`AssetInspector`, `asset-facts.ts`: the
frame, rate, codec, audio, projection, the stitched lens pair, the use count, the import date, how much of the analysis has run
and what it found, the proxy's state), which shows the selected asset when no clip or title is selected. The menu: add at the
playhead / append, the audio action — labelled for what the backend will do (`extract_audio` or, for an asset not
playing its own sound, `add_asset_audio`)
(`media-info.ts` `audioExtraction`: `Detach audio from N clips` when clips of the asset still play
their own sound, else `Add audio to A1`, with `(a second copy)` when its sound is already on an audio
track), remove silences (greyed out until silence has been detected), **Separate stems…** (assets with sound; see below), **Analyze…**
(one entry that opens the Analyze menu where the pointer was: one item per kind — "Detect silence", "Find scene changes",
"Measure loudness", "Find the beat and tempo", "Transcribe speech", "Analyze everything" — each saying `done · run again` /
`failed · retry`, disabled with the reason for a voiceover, a running pass, a file with no audio or no speech backend — and
Stop analysis), **Rebuild / Build / Restart proxy** and **Delete / Cancel proxy** (`proxyActions`), mark the asset 360 (a globe)
or flat, copy the path, show in folder. The phrasing is `src/lib/media-info.ts` and `asset-facts.ts`, pure and bun-tested, so the
row, the Inspector and the menu cannot drift apart; `MenuItem` has `header` / `info` rows (the timeline's menus use `info`), which the
shared `ContextMenu` renders non-interactively.
**Shots** (`ShotNotes.svelte`, an `InspectorSection` of the asset Inspector for anything with a picture, between Analysis and Proxy; pure words in `shot-notes.ts`). What an agent wrote down with
`set_shot_notes`: the header says `2 described · 4 left` (or `none`), the body lists the described shots in time order (`clockRange`, the description, the tags as compact `TagChip`s; the
first `SHOWN_SHOTS` = 50, then `and N more`) and a *Clear shot notes* button that asks first (`clearShotNotesCopy`: the notes are kept nowhere else). It is **read-only otherwise**: the
descriptions are the agent's to write, and the empty state says so. It reads `listShots(asset.id)` (a stale answer for a previous asset is dropped) and again on `onShotNotesChanged`
(the backend's `shot-notes-changed` for an agent's write, and the page's own `clearShotNotes` and a `relinkAsset` to different media, announced in `api.ts` like `templates-changed`) and when the asset's analysis changes
(new scene detection moves the undescribed stretches). The library searches them as well (**Shot search**, below). The harness seeds two notes on the interview sample (the b-roll has none) and drops them with the analysis on a relink to another file or a removal; a relink to different media asks
first when the asset has analysis **or** shot notes (`check_relink`'s `has_analysis`; `relinkDropsAnalysisCopy` names both). Tests: `shot-notes`, `footage-index`, `api-footage`.
**Shot search** (`ShotResults.svelte` in `MediaBin`, pure side `shot-search.ts`). **One box, two answers**: the filter field's text keeps filtering the tiles by name exactly as before
(`matchesFilter` is unchanged), and, once any asset has notes, a **Shots** section under the tiles lists what `searchFootage` finds for it. Names decide tiles, notes decide shots, and neither hides the
other's results. It sits **under** the tiles: above them, five rows pushed a name match out of sight. Whether anybody has described anything is asked with a one-hit search
(`NOTES_PROBE`: `indexed_assets` counts every asset with notes whatever matched) on each library or notes change, and the field's placeholder / label names the shots only then
(`ui.hasShotNotes`). The kind / property / date / tag filters in force hold the shots to the assets that pass them, the **name text does not** (`ui.shotAssetIds`, `shotPool`, sent as
`asset_ids` only when such a filter is active). The search is debounced 200 ms, an older answer is dropped (`newestOnly`), and it runs again on note, library and cut changes (`in cut`
is the backend's `in_cut`, of the live cut). Five hits, then *Show all N*, which asks again from the top (`loadShots` pages with `offset` / `limit`):
a note written meanwhile moves the order, so asking only for the rest listed a hit twice, the keyed list threw `each_key_duplicate` and the new first
hit was missing. A hit that comes twice between two pages is listed once (`hitKey`). A row: a thumbnail of the shot's middle (`getFrame` at
160 px, exact seek so it is the shot itself, two at a time, only once scrolled into view, cached by file and time in `shotThumbnails`), the description on two lines, `clockRange`,
the asset's name, *in cut*, compact tags; under 240 px of row the time, name and tags take the full width. A click or Enter drops the timeline selection, selects the asset, brings an open
Inspector forward and stands its preview at the shot; the **+** over the thumbnail (hover or keyboard focus) and the context menu's *Add at playhead* add exactly `start`..`end` in source
seconds through `editor.add` (off while a proposal is previewed). No hits is one line with how many videos nobody has described; no notes anywhere is no section at all. While shots
are searched the empty tile line says *No file name matches…* and offers no *Clear the filter* (it would take the shots away). The header collapses (`ui.shotsOpen`). A failed search
is one quiet line. A pointer click on the header,
a row, the **+** or *Show all* gives the focus back (a focused button swallows Space); a key press keeps it. A row is named by everything it shows:
no `data-tip-named`, which is the `tip` action's marker for a name it may replace with the tip's text.
Tests: `shot-search`, `shot-cue`, `shot-search-wiring`.
**Stem separation** (Demucs: drums / bass / other / vocals). One modal, `StemsDialog` (`ui.stemsDialog`,
`ui.openStems(assetId, clipId?)`, inert-behind like the voiceover's), reached from the bin's **Separate
stems…** (the stems join the library as `<name> · drums` …, the cut is untouched) and the clip menu's
**Separate stems under this clip…** (also four new audio tracks Drums / Bass / Other / Vocals at the
clip's position and span, and the clip's own sound switched off — an audio clip disabled, a picture's
`source_audio` off — as one `Separate stems` revision with a toast Undo; the four new clips are
selected). `stems.ts` `stemsOffer` is the clip menu's gate: shown when the asset has an audio stream,
greyed with the backend's refusals (locked track; a picture whose sound is on a linked audio clip —
separate that clip). The dialog follows the voiceover's arrangement: it asks `stemsStatus` first and
says what the first run downloads (`downloadNote`: the ~174 MB model, the audio runtime), then streams
`stems-progress` (`download_runtime` / `download_model` / `separate` / `encode`, a bar per stage) with a
**Cancel** (`cancelStems`; the run rejects with `stems cancelled`, which stays quiet and returns to the
form) and a success toast (`describeStems`); other failures are error toasts. It cannot be dismissed
mid-run, and `editor.separateStems` refreshes the asset list on a failure, because the core stores the
stems *before* it places them, so a refused placement still leaves them in the library. Under `bun run
dev` `separateStems` fakes the progress (a first-use "download", then separate / encode), makes four
stem assets and, with a clip, runs `stems.ts` `placeStems` — the faithful mirror of
`Project::place_stems` (same checks and messages, same lanes, sound-off rule), replayed by
`stems.test.ts`; a second run of the same asset finds the stems again by path and reports no
progress, like the app's per-file cache. `api-stems.test.ts` drives the bridge.
**Dropping files onto the window imports them** (`+page.svelte` listens for Tauri's
`onDragDropEvent`, filters by `isMediaPath` — the same extension list the picker
filters by, so a dropped folder of mixed files doesn't answer with one error per
README — and runs the same `editor.importPaths` the picker resolves to), which is
what the bin's "Drop media to start" had been promising. `editor.error` renders as a
dismissible banner under the title bar: it was recorded and never shown, so a `.kerf`
that would not open opened as silence.

The browser harness fakes all of it so the bin, menus and settings can be looked at under `bun run dev`
(`api.ts` `devProxy` / `devAnalyze`): the interview's proxy is building at 42 %, the b-roll's ready;
`?proxy=failed` makes the b-roll's a failed one; `?proxy=queued` is a **live queue** (`devLine`, one build at a time, built from
the statuses): the interview building at 42 % and advancing, the b-roll and three more clips (added to the library) queued behind it
with times, one failed — `getProxyQueue` answers the core's `ProxyQueue` (a job's time counts the jobs before it; a paused queue has
one only for the build under way), `prioritizeProxy` puts a job in front of the waiting ones, `cancelProxy` / `cancelProxyQueue` take
them out as *not built*, `pauseProxyQueue` / `resumeProxyQueue` hold what has not started, and `onProxyQueueChanged` fires once per
call (not for progress, as the core's); `?proxy=waiting` is the same with an export holding the machine (nothing builds, `waiting_on`
says so; a pause clears it). Without a queue flag every build still starts at once (the seeded one stays at 42 %, `prioritizeProxy`
starts a build like Rebuild). Rebuild runs a timed build,
Analyze steps run in ~450 ms each and announce themselves through the same `analysis-status` path.
The pure phrasing is `analysis-steps.ts` and `proxy-info.ts` (bun-tested).

**Proxy only in the preview.** The backend refuses a frame or playback whose clip has no proxy yet with a
message starting `waiting for the preview proxy` (`proxy-wait.ts`, import-free because the frame pump is
compiled alone in its test). The pump treats that as the preview waiting — the picture and the GPU surface
stay, nothing falls back to the JPEG — and `Preview.svelte` shows `playback waits for the proxy` instead of
a `Playback preview failed:` toast, restarting the stream when a proxy lands. Both of its chips (`playback waits for the proxy` and
`waiting for proxy · 42%`) are buttons that open the Proxy queue panel and, once the queue is read, end in how many are in it and how long
they should take (`hudLine`: `214 in the queue · about 42 min`, the time only when known — not while paused or held up by another job). A queued export reads
`Export waiting for the preview proxy…` (`ExportProgress.waiting`) instead of a stuck 0%. **The export's words come
from `export-progress.ts`** (`progressLine` for the dialog and the Deliver panel, `statusText` for the status bar;
bun-tested) over `ExportProgress.stage`: `Metering loudness · 4%` (a static-loudness pass), `Opening the footage… 12s`
on an indeterminate bar (ffmpeg writes nothing while it seeks a range's start in a long recording),
`46% · 1m 23s left` (the render; `2/3 · ` or `3 at once · ` ahead of it for several files), `Finishing the file…`,
`Checking the file…`. The fraction is over the whole export and never runs back. **The export's last notice
carries what the written file measured** (`ExportReport`, `export-written.ts` `writtenNotice`, bun-tested): the
toast's description is the file's own `-14.2 LUFS · true peak -1.2 dBTP · LRA 6.1 LU` (a line per file, named, for
several), and a true peak over the target's ceiling turns it into a warning — `True peak -0.4 dBTP is 0.6 dB over the
-1.0 dBTP ceiling (-14.2 LUFS)`; a measurement that failed adds `not measured: …` without alarm. `exportTimeline`
answers one `ExportReport`, `exportVariants` an array (`editor.export` / `exportVariants` pass them on).

**Animated SVG titles in `api.ts`.** `addSvgOverlay(source, start, end?, layout?)` / `updateSvgOverlay(id, patch)` /
`removeSvgOverlay(id)` (each answers the refreshed `Timeline`), `validateSvg(svg)` → `SvgCheck`, `listSvgPresets()` and
`svgPresetPreview(kind, params, duration?)` → SVG text, which the page may only show through an `<img>` data URL.
The harness stand-in is `svg-dev.ts`: kerf-core's refusals (placement ranges, `end > start`, fifty titles, empty
preset text, `svg` xor `preset_params` / `preset_kind`, a refused update changes nothing) over the dev timeline, with
`svg_overlays` absent again when it empties. Preset artwork is **kerf-core's own**, written down in
`fixtures/svg-presets.json` (each preset drawn once for 1920×1080 and four seconds with placeholder text; the
harness swaps in text, colours and font and does not re-time it, and custom SVG is not sanitised —
`validateSvg` only drops and reports scripts, foreign objects and `animateMotion`, but refuses at a glance what the engine
does: over 128 KiB, not XML (the browser's `DOMParser`, guarded because bun has none), a root without
`xmlns="http://www.w3.org/2000/svg"`, no `viewBox` / pixel `width` + `height`; preset colours go through `isSvgColour`, which
reads names, `#rgb[a]` / `#rrggbb[aa]` and `rgb[a]()` / `hsl[a]()` as `svgtypes` does). A preset change in
`kerf-core/src/svg/presets.rs` fails `svg_preset_fixture_is_what_this_engine_does` until
`KERF_BLESS_SVG_PRESETS=1 cargo test -p kerf-core --no-default-features -- svg_preset_fixture` rewrites it;
`api-svg.test.ts` drives the harness. A patch with `svg` also drops `template` (the controls pointed into the old artwork).

**Motion templates in `api.ts`** (surfaces only; the library UI is separate). `listTemplates()` → `TemplateList`,
`templatePoster(id)` → a `data:` URL or `null`, `svgElementIds(svg)` → `[{id, tag}]`, `templateImageValue(path)` → the
`data:` URL an `image` control takes, `saveTemplate(overlayId, name, controls, description?)` → `TemplateSaved`,
`applyTemplate(templateId, values, start, end?, layout?)` and `setTemplateValues(overlayId, values)` → `TemplateEdit`
(`{timeline, overlay_id, warnings}`: the refreshed cut, the title to select, what could not be honoured),
`importTemplate(path)` → `ImportOutcome`, `exportTemplate(id, path)` → where it went, `deleteTemplate(id)`. A title from a
template has `SvgOverlay.template` (`TemplateInstance`: `template_id`, `name`, `controls`, `values`); **`values` is read
back from the title's own `svg` and has no `image` controls**, and changing one is `setTemplateValues`, never a patch of
`svg` (that ends the template). The harness stand-in is `template-dev.ts`: an in-memory library seeded with one sample
template (`SAMPLE_TEMPLATE_ID`; `resetDevTemplates()` puts it back), kerf-core's refusals for controls and values (ids, kinds
and their attributes, a missing or repeated element id, colours without `rgb()`, unitless numbers within `min` / `max`,
partial values, unknown control ids), values spliced into the artwork by element id with the same escaping and read back,
and `import_template` never overwriting; there is no file system, so an exported "file" is kept under its path for
`importTemplate` to read back, and any image path answers one fixed picture. `api-templates.test.ts` drives it.

**Motion templates in the editor.** The library, the saving, the splicing and the sanitiser are the engine's; the page
asks well and shows the result through `<img>` data URLs only. A template title's `svg` holds its text as glyph outlines
(`<g data-kerf-text="">` keeps the element's id, attributes and text): the save dialog's tags come from `svg_element_ids`, which
reports such an element as the `text` it was, and its attribute reads (`elementAttributes`, `holds`) see the same attributes.
**A title's text** (`title-text.ts`, pure, bun-tested): `textForm` is a port of kerf-core's `restore_text` (a token walk:
the marked `<g …>` back to `<text`, its direct `data-kerf-glyphs` child cut, its `</g>` back to `</text>`), replayed against
kerf-core's own outlines by `outline-corpus.test.ts` (`fixtures/outline-corpus.json`, blessed with `KERF_BLESS_CORPUS=1 …
-- outline_corpus`). The Inspector's **SVG source** box shows and compares the text form (`shownSource`), noting that applying
a change to an outlined custom title draws it with its fonts until it is outlined again. **`TextSection.svelte`** (after the
Template section, for every title but a preset, floating or on a track) lists each `<text>` with an id no other element
has (`titleTexts`, so the `{#each}` key is unique and the engine would take it: the box read off its start tag, which an
outlined text keeps, its `style`'s `inline-size` first as `text_box_of` reads it) under its template control's label or
`#id`: a width (empty is no
box; `boxWidthRefusal` before the round trip) and *Wrap lines* / *Shrink to fit*, each commit one `setTitleTextBox` edit
(nothing while locked, busy or previewing a proposal; the engine's notes said as a toast), and for a custom title *Draw as
outlines* / *Draw with fonts* (`convertTitleText`). The harness writes the box (`withTextBox`, `set_text_box`'s splice: the
width first in the `style`, `!important`; the value's entities decoded before `declarations` splits it, quotes and comments
kept whole, and written back as `escape_attr` writes it; the engine's `<style>` check; a box a template control sets refused),
replayed against kerf-core by `text-box-corpus.test.ts` (`fixtures/text-box-corpus.json`, `KERF_BLESS_CORPUS=1 … --
text_box_corpus`), and
draws text with its fonts, saying so (`HARNESS_NOTE`). **Text animations** (`text-animation.ts`, pure, bun-tested): the
bounds (`checkAnimation`, `TextAnimation::check`'s words), `animationJson` (the JSON an attribute holds, byte for byte what
`to_attribute` writes: fields in the engine's order, a whole number as `1.0`), `parseAnimation` (defaults laid under what is
there, an unknown field — own names only, so `constructor` is one —, a wrong type, a seed that is not an integer *literal* (`7.0`,
`1e3`), or a number out of bounds is `null`; `curves` are read as serde reads `Curves`: a property may be `null`, a curve is a
`kind` and exactly that kind's numbers), `TEXT_ANIMATION_PRESETS` (the picker's list and what `presetOf` matches a text's animation
against, **ignoring its curves**: a preset with a spring on it is still that preset), `CURVE_PRESETS` (the six curves),
`withMotionCurve` / `motionCurveOf` / `curveIdOf` / `hasMotion` (`with_motion_curve` and `motion_curve`: a curve goes on the x, y, scale
and rotation the animation changes and is refused for one that changes none; opacity's and blur's curves stay) and, in `title-text.ts`, `withTextAnimation` (`set_text_animation`'s splice:
the attribute replaced or taken away at the end of the start tag, single-quoted) and the `animation` each `titleTexts` entry
carries — all replayed against kerf-core by `text-animation-corpus.test.ts` (`fixtures/text-animation-corpus.json`,
`KERF_BLESS_CORPUS=1 … -- text_animation_corpus`; the presets too). `TextSection` gives each text a **preset picker** (*No
animation*, the eight presets from `list_text_animation_presets` with the page's copy standing in until it answers, *Custom*
when a text's animation matches none) with a delay and a duration field once there is one: each commit one
`setTitleTextAnimation` edit (nothing while locked, busy or previewing; `checkAnimation` before the round trip). An animation that
moves, scales or turns something also gets a **motion curve select** (the six curves from `list_text_animation_curves`, the page's copy
standing in; *Custom curve* when the properties differ or the curve is not a preset), one `setTitleTextAnimation` edit per pick
(`withMotionCurve`); a fade or a blur has none. Picking a preset replaces the whole animation, its curves included. The harness
writes the attribute and says it plays nothing (`HARNESS_ANIMATION_NOTE`). `template-ui.ts` is the pure side (bun-tested): `slugId`
(a control id from its label: lower case, accents dropped, `-2` past a taken one), `defaultAttribute` (a color's `stop-color`
on a `stop`, else `fill`; an image's `href`; a font's `font-family`; a number's usual size), `elementsFor` (text at
`text` / `tspan`, an image at `<image>`; an id that two or more elements carry is **not targetable** — the engine refuses it
— and `ambiguousFor` lists it apart, as a disabled "used by N elements" option, so it is not simply missing), the draft model
(`DraftControl`, `relabel` / `changeKind` / `pickElement` / `editId`: the id follows the label only until it has been edited,
and an id emptied by hand stays empty and says so instead of snapping back to the slug),
`controlProblem` / `checkDraft` (kerf-core's `validate_controls` said before the round trip — the engine still has the last
word: ids, targets and attributes, **text that holds another control's target** — `holds`, a walk of the source's tags with a
stack —, control characters in a name, description or label, lengths in characters of the trimmed text; a **blank name is
allowed**, `build_template` takes the title's own), `valueRefusal` / `validSvgColor` / `normalizeValue` / `plainDecimal` (a
value as the engine takes it: numbers unitless, plain decimal; a color is `valid_svg_color` exactly — four hex lengths, one of
the 148 `svgtypes` names in any case (`svg-color-names.ts`, shared with the harness), `none`, `currentColor` spelled so,
nothing else),
`pickColor` / `swatchOf`, and the words (`savedLine`, `importLine`, `appliedLine`). It reads a title's *source* only for
names and values (`elementAttributes`, `imageHref`: a regular-expression walk of the start tags, so an element is offered
the attribute it has; a picture is shown only if it is a `data:image/png|jpeg|gif|webp` URL). `template-actions.ts` runs
them (`addTemplateHere`, `importTemplateFile`, `exportTemplateFile`, `deleteTemplateFile` — asks first —,
`saveTitleAsTemplate`, `setTemplateValue`, `setTemplateImage`; `posterOf` caches a poster per id) and says outcomes through
`notifications` (the engine's warnings are the toast's description); `editor.applyTemplate` / `setTemplateValues` take
the `TemplateEdit`'s timeline like any edit and the first selects the new title. **Library**: `TemplatesSection` is part
of `TitlesControls`, the Titles tab: an `Import…` ghost button on the
`TEMPLATES` heading, one `TemplateCard` each (poster in the delivery frame's shape, the duration as a chip over it, name,
`N controls`, font families; **a click selects it** — `ui.selectedTemplate`, which drops the timeline's selection and is dropped by the
next one, by a bin click and by a project load; the Inspector then shows `TemplateInspector`: the animation playing in a loop
(`template-frames.ts`: one `templateFrames` call draws up to 64 pictures at 12 a second, kept for the last four templates and
cleared on `templates-changed`), what it is and can change, *Add at playhead* / *Add to a track*, *Export…* / *Delete…* — and **a
double-click adds it at the playhead** (a single click did, before there was anything to look at first); the `⋯` button (named "More actions for <name>") and a right-click offer *Add at the
playhead*, *Export…* — a save dialog for `.kerftemplate`, the harness answers `/harness/<name>` and keeps the "file" for
`importTemplate` — and *Delete…* — confirmed, titles made from it keep working). The grid reads the library when it opens
and on `templates-changed` (`onTemplatesChanged`), which fires for the backend's event (an agent's change: the Tauri
commands emit none) **and** for the page's own save, import and delete — `api.ts` announces them once the call has
resolved, in the app and in the harness alike — so the Titles tab refreshes wherever it is mounted; `problems` are a collapsed one-line `<details>`; an empty library explains how to make one. There is no drag to
the timeline: the preset tiles have none either. **Save as template…** (`SaveTemplateDialog` over `Modal`; `ui.saveTemplateDialog`,
mounted by the page and counted in `modalOpen`): name (blank = the title's own name, as the engine has it; it is the field's placeholder), description, and
a list of controls (`TemplateControlEditor`; every field of a row is named by its control's label, or `control N` before it has
one): label, kind, an id that follows the label until edited, the element(s)
from `svgElementIds` (`id · tag`, only those the kind can aim at), the attribute (a select for color / image, fixed for
font, none for text, free with the element's own numeric attributes as suggestions for a number), min / max for a
number; each control's problem is under it and Save waits on all — Save is the form's submit button, so Enter in a field saves
once nothing is wrong; the engine's refusal (through `tidyReason`) is shown in the dialog and its
warnings (a font that could not be embedded) in a toast. A title that is itself from a template starts with its
controls. **Inspector**: an animated title gets a **Template** section (`TemplateSection`) — first, above Timing, when it
came from a template (a field per control: text, a swatch + hex field, a number with its `min` / `max`, a font select
over `ui.availableFonts`, an image thumbnail + *Choose image…* → `pickImageFile` → `templateImageValue`; one
`set_template_values` edit per committed change — text, color and font on `change`, a **number on blur or Enter** (its spinner
and arrow keys fire `change` at every step), never per keystroke, to the title the field took focus on (`FieldEdits`), unchanged
values write nothing, a refused one toasts and puts the field back; a change that arrives while another edit is in flight
(`editor.busy`) is **held with what was typed** and made when that edit ends, one at a time, not put back (the proposal on
screen says so, `holdForPreview`, and puts the field back); a control whose
element left the artwork says so) and last, for custom artwork, as *Save as template…*; preset titles have no ids to
aim at and no section. Editing the SVG source ends the link (the section says so). A swatch for a color *name* asks the
browser's canvas (`css-color.ts`). Harness: `?empty=1` has no templates, `?templateproblems=1` lists an unreadable file;
`template-dev.ts` now refuses what core does (nested text controls, `attribute_name_ok`, control characters in name /
description / label, a blank name falling back to the title's, Rust's `f64` grammar for numbers, 128 KiB after the
splice). Tests: `template-ui`, `template-actions`, `template-wiring`, `css-color`, `api-templates`, `api-templates-changed` (the desktop half of `templates-changed`).

**Titles on tracks in the editor.** A title clip is a `Clip` with `generator: {kind: 'title', name, svg, template?}` and
`asset_id` `GENERATED_ASSET` (`types.ts`); `title-clips.ts` (bun-tested) is the pure side — `isTitleClip` / `titleOf` /
`titleName`, `findTitle(timeline, id)` (a `TitleRef` for a floating title or a title clip: what `TemplateSection`, the save
dialog and `setTemplateValue` read through `editor.titleById`), `titleClip` and `placeTitleClip` (kerf-core's placement: the named
video track, else the lowest unlocked one free over the span, else a new `V{n}` on top). `api.ts`: `applyTemplateClip(templateId,
values, start, duration?, trackId?, name?)`, `addTitleClip(svg, start, duration?, trackId?, name?)`, `updateTitleClip(clipId,
patch)` → `TemplateEdit` with `clip_id`; `setTemplateValues` takes either id (the harness's `setTemplateValuesIn` answers
`overlay` or `clip`, `applyTemplateClipTo` places one, and `setSpeed` refuses a title as the engine's invariant does).
`editor.applyTemplateClip` / `addTitleClip` / `updateTitleClip` select the clip they made; `editor.select` of the generated asset
looks nothing up. **Template card**: *Add to a track at the playhead* beside *Add at the playhead*. **Inspector**: a selected
title clip shows its name with the template mark, a **Title** section (the name field, through `FieldEdits` like every plain
field: `renameTitle` writes to the clip it took focus on) and the **Template** section of a floating title (`TemplateSection`
takes `{id, svg, template}`), and has no Speed section; Timing, Fades, Transform (keyframes: an animated placement), Color, Mask
and Transition are the clip's. Tests: `title-clips.test.ts`.

**Animated SVG titles in the editor.** The engine draws the artwork (resvg, into every preview and export frame), so the
page **never inlines the SVG** — `svg-titles.test.ts` fails on any `{@html}` / `innerHTML` in `src/` — and shows it only as an
`<img>` data URL (`svgDataUrl`; the CSP's `img-src` has `data:`) for a preset's thumbnail. `svg-titles.ts` is the pure side
(bun-tested): the four presets' labels / hints / sample text (held to `fixtures/svg-presets.json`), `svgDisplayName`, the sample
document a new custom title starts from (`sampleSvg`: a gold plate sliding in, viewBox = the delivery frame, named colours only),
and the placement box maths (`dragRect` / `roundRect` / `rectPatch`). **State**: `editor.svgOverlays` (a getter over
`timeline.svg_overlays`, so it is live under the bun runes stand-in), `selectedSvgOverlayId` — exclusive with the clip and text-title
selections (`selectSvgOverlay` / `selectOverlay` / `selectClip` … each clear the others), pruned in `#setTimeline` when an undo or
agent edit removes it — and `addSvgOverlay` / `addSvgTitle` (selects what it made) / `updateSvgOverlay` / `removeSvgOverlay`. **Add**:
the Titles controls' `ANIMATED` section is a `+ Animated` button that opens tiles of the four
presets with thumbnails (`presetThumbnail`: `svg_preset_preview` drawn for 600 s so the browser's own SMIL player plays the entrance
and holds it, replayed on hover; cached per frame shape; the thumbnail span is `pointer-events:none` — replacing the `<img>` under a
pressed pointer swallowed the click) and `Custom SVG…` (`addCustomSvgTitle`: the sample, selected, and `ui.svgSourceFocus` makes the
Inspector open and focus its source box). Every new one starts at the playhead; the lane's right-click menu offers the same. **Inspector**
(a selected animated title replaces the clip sections, like a text title): Timing (name, start, end), Placement (x / y / width /
height / opacity — fractions of the frame, shown as percentages; the artwork is fitted "contain" and centred inside), then a **Preset**
section — kind chips, text, subtitle / colour / accent / font only for the parameters `list_svg_presets` says that kind takes, and
*Convert to custom* (`update_svg_overlay` with the title's own `svg`, which drops the preset) — or, for custom artwork, a monospace **SVG
source** textarea with Apply / Revert: Apply asks `validate_svg` first (a refusal is shown under the box and nothing is written), writes
one `update_svg_overlay`, and lists the warnings the engine could not honour (mutating commands do not return them). **A preset patch
always carries every parameter** (the backend fills a missing one with its default, so `{text}` alone would reset the colours), and
a refused field edit puts the field back. The kind chips are `changePreset`: one `update_svg_overlay` with `preset_kind` (one
revision; the title keeps its id, name, params, timing, placement and place in the draw order, and stays selected).
**Preview**: the selected animated title at the playhead (paused) gets a placement box over its rectangle in the same layer as the
title boxes (drag to move, corner handles to resize with the opposite corner held, one `update_svg_overlay` on release, Escape /
pointercancel / lost capture / blur abandon; `data-svg-box`, never the artwork), and counts toward `titlesShown`, so it routes the
preview like a title. Delete removes it with an Undo toast. **Review**: `staged-diff.ts` marks an animated title by its
`overlay_id` like a text title, and resolves an `overlay_removed` against `svg_overlays` too (the ghost's `svg` flag, named by
`svgDisplayName`). Wiring is held by `svg-wiring.test.ts`, the actions by `title-actions-svg.test.ts`, the state by `state-svg.test.ts`.

## Scopes panel

`Scopes.svelte`, docked in the Color preset between the preview and the inspector (a layout stored before it is
offered it like the mixer in Audio: `UNSTAMPED_OFFERED` leaves it out, `EARLIER_PRESETS.color` is the old Color). A
selector (the kit's `ChoiceChips`: one tab stop, the arrows move through it and choose; named in full from 390 px, in words from 300 (measured in Inter, the widest of the theme typefaces, inside the 12 px inset); the legend
under the plot keeps the pieces that fit its line measured in its own face (`fitLegend` with a measure that reads the face at each
measure, made again when the theme's typeface changes or a font finishes loading), so the 285 px Color preset still says the size
(*Wave / Parade / Vector / Histogram*, never a cut-off like "Histo"), and below that four icon buttons with the chosen scope's name beside
them, `kindLook` / `kindOptions`, the full name always in the tooltip) picks waveform / RGB parade / vectorscope / histogram (remembered in
`localStorage`), drawn on a canvas from `get_scopes`' grids by `scopes-view.ts` (pure, bun-tested: log density, row 0 at the bottom, 75 %
targets and the skin-tone line on the vectorscope). The graticule has its numbers: 0 / 25 / 50 / 75 / 100 down the left of the waveform and
parade (a gutter, so the trace is not under them), along the foot of the histogram, and the 75 / 100 rings and *Skin* on the vectorscope
(`showsScale`: only where the scope is big enough), in the label font at 10 px resolved from `--text-2xs`. Its lines and numbers are
`--scope-graticule` / `--scope-label`, derived from `--text-on-video`, not the border colour: the plot is the preview matte, dark in every
theme, and a light theme's dark border colour made the graticule vanish on it. The readout is one short line per thing the scope shows
(`readoutLines`: luma and clipping for the brightness scopes, the three channels for the parade with clipping only where there is some,
the colour for the vectorscope; a clipped channel is counted in pixels and warns), then a legend of what was measured (`legendText`: the
frame's time, *original media* — the scopes never read the proxy — its size and matrix; it keeps the front parts that fit one line and drops
the size and matrix first, `fitLegend`, never wrapping a dot to a line's end); it is the readout that scrolls when the panel is short, the
plot keeps its height. With no picture to measure the plot says so and nothing is asked (`scopeSubject`, which mirrors what the renderer
keeps, `Timeline::for_render`: a muted picture track, one shadowed by a soloed track (`trackRenders`) and a disabled clip draw nothing, a
title is drawn whatever the tracks do: *Nothing to measure* when nothing draws a picture at all, *No picture under the playhead* in a gap),
instead of drawing black as a finding. The canvas is drawn again when the display's pixel ratio changes (a resolution media query made
again each time it fires, and a `resize`, both removed with the panel). The scope numbers are held to a contrast against the matte in the
list the theme editor shares (`SCOPE_LABEL` 4.5:1, `SCOPE_GRATICULE` 1.5:1 in `theme-contrast.ts`): both are mixes of `--text-on-video`
over the user-editable `--frame-matte`, so a theme with a light matte is warned. The frame is the export's still from the originals at 960 wide, niced, so it is a real
decode: one request in flight, the newest playhead and cut asked for once it lands, 150 ms after the last change while
paused and every 2 s while playing, nothing while the panel is hidden. Colours are the `--scope-*` tokens (derived from
the theme's bases in `kerf-tokens.css`; the parade's blue is the theme's own `blue-500`), resolved again on a theme
change. The harness answers colour bars (`harnessScopes`).

## Sound FX panel

`SoundFx.svelte`, dock id `sfx`, title **Sound FX** (minimum 300 × 260), a tab of the mixer's group in the Audio preset (a layout saved
before it is given it there by the same migration as the mixer; `UNSTAMPED_OFFERED` leaves it out) and in the Window menu. Its state is the
singleton `sfxPanel` (`sfx-panel.svelte.ts`: the catalogue, search and category, the picked kind and its draft spec, gain, the audition, the
auto-design list and its ticks) because a workspace switch rebuilds the panel. The catalogue is read **once, from `onMount`** (never an
`$effect`: reading it reads and writes the state an effect would track, and a failing backend would be asked again for ever); `load()` shares
the read in flight and a failed read waits for **Try again** or the next press of `sfx.add`. A kind this build's table does not know is left
out of the grid, shown with a plain glyph and sketch in a suggestion row, and in the Inspector is a sentence (it plays; it cannot be reshaped); the rules are `sfx-panel.ts` (pure, bun-tested), the sounds
are `sfx.ts`'s catalogue and spec rules, the bridge is `api.ts`' (see *Sound effects bridge*).

**Library.** A search (every word must be in the name, kind, category or description; Escape clears it) and `ChoiceChips` for All /
Transitions / Impacts / Builds / UI / Textures over a grid of `SfxTile`s. **The head stays in sight and is one line when narrow**: it is
`position: sticky` at the top of the scroll, so a short panel scrolls the sounds under the search; it is a container of its own (`sfxhead`:
side by side it is only the sounds' column wide), and under `SFX_CHIPS_PX` (400 px of its content) the chips — which would wrap to a second
line — give way to a category `select` beside the search (`.k-select`, the same choice; only one of the two is on screen). At 300 × 220 that left about 88 px of sounds between the head and the bar where two rows of chips had left 17
(`sfx-panel.test.ts` holds the container queries to `SFX_SIDE_BY_SIDE_PX` / `SFX_CHIPS_PX`). **Nothing that takes focus stays under the
sticky head**: a browser counts an element behind it as in view, so an arrow up the grid or a Tab into the shape could land out of sight;
the scroll keeps the head's measured height free at its top (`scroll-padding-top: var(--sfx-head)`) and a **keyboard** focus under it is
scrolled out (`focusin` → `scrollIntoView({ block: 'nearest' })` only for `:focus-visible`). Not a pointer click (it lands on what the pointer
can see; scrolling made a half-hidden tile jump 30 px), not the grid itself (a click in a gap or an empty cell focuses it, and it is taller
than the scroll: its bottom edge was lined up and the Shape left view), not anything taller than the scroll, and not a focus coming back
to the element it left (`relatedTarget` null and the same target: Chrome re-fires `focusin` when the window, a popout or a native dialog
gives focus back, which snapped the panel back to a tile scrolled away from). The panel's minimum is 260 tall: the head, two rows of tiles and the bar. An `SfxTile` is a `Tile` made taller (the grid is a `role=listbox`, one tab stop,
arrows / Home / End move focus by what is drawn per row — `gridStep`). A tile is a glyph (`SFX_GLYPHS`, an `icons.ts` key), the name and an
envelope **sketch** (`sketchOf`: a mirrored path from a small per-kind envelope — nothing is rendered and nothing is random — with a
dashed tick at the hit point, mirrored by Reverse), drawn in the category's theme token (`CATEGORY_HUES`). Click picks and auditions;
Enter or a double-click adds at the playhead; a drag past 4 px (`beginDrag`, so Escape, `pointercancel`, a lost capture and a blur abandon
it, and the click that ends it is not a pick) carries it onto the timeline: `ui.dndSfx` + `ui.dndPoint` (the bin's pointer drag, not
HTML5 drag-and-drop) and `ui.sfxDropTarget`, set by `Timeline.svelte`, which draws a ghost over an **audio** lane only (`dropGhostFor`,
`sfxSpan`'s rule: the clip starts earlier by how far in its hit is) with the hit snapped (`sfxDropHit`) to the playhead, a cut between
pictures, a beat or bar, or a clip edge of the lane, and on release calls `sfxPanel.dropOn(trackId, at)` — one `addSoundEffects` with
`track_id`. A video lane takes nothing (a notice says so). **Red** is a drop the core would refuse, and it is refused on release in words
(`dropRefusal`, like the bin's) before the engine is asked: a hit too near the start, or — ripple off — any overlap; with **ripple on** an
add pushes along the clips that start at or after its own start, so an effect that only runs into the front of a clip is drawn as a
drop that *pushes the clips after it*, and only one that starts *inside* a clip is red (`sfx-panel.test.ts` holds the ghost to the
harness's own rehearsal of the add, `planSoundEffects`, in both modes; the sync lock is not weighed, so pushing a clip that is linked to a
picture can still be refused by the engine, in its words, as a toast). A panel in a window of its own does not drag at all
(`popout.isDetached('sfx')`: its pointer is that window's, a drop would be read against the wrong lanes) — there a sound is added at the
playhead; the click that ends a drag is not a pick (a flag cleared 60 ms later, so a cancelled pointer cannot leave it set).

**Shape.** `SfxShape` (shared with the Inspector): Length (the kind's min..max), Pitch (±12 semitones, written `3st`: a row's unit follows its
number with no space, as `0.0dB` and `1.00s` do; the summary line under it is prose and keeps its spaces), Intensity, Tail, optional Gain (dB),
Reverse, Variation (`nextSeed`) — `SliderRow`s, so a drag is one change on release and Escape drops it. In the panel a change goes to the
**draft** only; nothing is written to the cut until Add, and a released slider re-auditions. **Audition** (`previewSoundEffect` → the WAV's
bytes → `Auditioner` in `sfx-audition.ts`: its own `AudioContext`, one sound at a time, a second press or a new sound stops the old, a
newer render overtakes an older; the harness answers `null` and the panel says so quietly). The context is made and asked to run
**synchronously from the press** (`Auditioner.prime`, before the render is awaited — a webview lets audio start only from a gesture, and
a context first made after the await can stay suspended, so the first audition was silent); a `resume()` that is never answered is given
up on after 750 ms with a toast instead of holding `rendering`, and the Inspector primes before its own write is awaited and **Add at playhead** live in a bar pinned
under the panel's scroll, with the picked sound's length and changes (`shapeLine`) and the anchor note (`anchorNote`: which part lands on
the playhead and how long before it the clip starts). `sfx.add` (keymap, unbound by default, `repeat: false`, also in the Edit menu) runs the same add — it waits for the catalogue
if that is still being read, reads it again if that failed and says so (`addFromShortcut`) — and its key is in the button's tooltip. Add is off for `editor.locked` (an edit in flight or a proposal being previewed; the tooltip says which) and a
refusal is a `Couldn't add the sound effect — …` toast (`PreviewReadOnly` a notice, `SFX_CANCELLED` silence). It adds through
`editor.addSoundEffects` (`#apply`, then the bin is re-read **before** the cut shows the clips, so nothing points at an asset the bin lacks)
and selects the placed clips; the toast offers Undo.

**Auto sound design** (`SfxAuto`): density chips (Subtle / Balanced / Punchy, each saying what it counts) and a category, **Find moments**
(`suggestSoundEffects`, a read; a newer find overtakes an older; off with nothing on the timeline and while a proposal is previewed,
since moments are read from the live cut; it and **Add N effects** are `Btn sm`, the size of Variation beside them, and only the pinned bar's
Audition / Add at playhead are the larger footer buttons) → working (`ProgressBar`), error
(`EmptyState` + Try again + a toast), empty (`nothingFoundLine`) or a list of rows (time as the user's timecode, kind glyph, kind, source,
gain, the reason, a checkbox, and a jump button that seeks the playhead). Everything is ticked at first; All / None; **Add N effects** is
one `addSoundEffects` with the ticked placements as the engine suggested them. A list belongs to the cut it was found on (`stampOf` of the
current revision, path and load): after any edit it says *out of date*, is dimmed and cannot be added until found again; after an add it
is cleared, says what was added, and focus goes to Find moments (the button it was on is gone).

**Inspector.** A clip whose asset has `sound_effect` gets a *Sound effect* section (`SoundEffectSection`: the sketch, the same `SfxShape`
without Gain — the level is the Volume section's — and Audition). A slider commits **one** `editor.updateSoundEffect(clipId, wholeSpec)` on
release (a switch or Variation when pressed): the clip's asset is swapped in place, the hit, fades, effects and level stay, one
`Edit sound effect` revision; the section is off while `editor.locked` (its switch and buttons are `pending`/`aria-disabled`, so they keep keyboard focus; `Switch` has the
same `pending` as `Btn`), keeps its focus across the swap, and plays the result unless the cut is playing or the section has gone (the
clip was deselected while the write was in flight). **Library.** The Audio tab has a *Sound effects* block whose button opens or shows the panel (`workspace.show('sfx')`).
Tests: `sfx-panel.test.ts` (glyphs, sketches, filtering, grid keys, sliders, patching, placements, the drop ghost, auto-design rules),
`sfx-audition.test.ts`, `sfx-panel-state.test.ts` (the catalogue read, the key, finding), `sfx-wiring.test.ts` (what is written and when), `layout.test.ts` / `workspaces.test.ts` (the preset, the migration
and the notice).

## Proxy queue panel

`ProxyQueue.svelte`, dock id `proxyQueue`, title **Proxy queue** (minimum 280 × 160, opens 380 wide, to the right of the preview). It is in **no preset**:
it is opened where the wait is felt — the Preview's waiting chips, the status bar's source note, a queued or building proxy's badge in the bin
(`workspace.show('proxyQueue')`, which also raises it when open) — or from **Window › Proxy queue**, which is an action of the registry
(`window.proxyQueue`, unbound, `repeat: false`; a panel with a key to bind is an action entry in `menus.ts`, the rest are one `panel` command family). So
no layout is offered it (`UNSTAMPED_OFFERED`, `insertPanel` have nothing to do) and a layout the user put it in keeps it, per workspace, like any
panel the user opened (`layout.test.ts`); it goes to a window of its own like the others (the panel's code runs in the editor window: it uses
`intersectionObserverFor`, never the global `window`).

**What it says** (`proxy-queue.ts`, pure and bun-tested; `get_proxy_queue`'s `ProxyQueue`). **One way to say how long**: every wait on a proxy — the
queue's rows and header, the Preview's chip, the bin's badge, the Inspector's strip — says `about 42 min left` (`etaText` over `fmtEta`, which rounds the
duration as it is sure of); they said `3 s left`, `done in 21 s`, `about 2 min, done ~2:51` and `about 0:43 left`. A header of three short lines at most,
so a short panel keeps its height for the list (64 px at 280 and 380 wide, where it was 100): `214 proxies · built on the CPU` (`pipelineLine`; it said
`Encoder [Software]`, whose meaning was only in its tooltip, which `pipelineHint` still is; under 340 px of panel it goes rather than end in an
ellipsis, and with nothing queued it is not said) with **Pause / Resume** and **Cancel all** beside it (Cancel all only with something
to cancel, so a paused, empty queue reads on one line beside Resume), then across the width `about 42 min left, done around 15:20` (the clock time to the
minute in the user's own way of writing one, with the day when it is not today: `clockTime`) or `estimating…` while the engine has no rate; with
nothing queued and nothing paused there is nothing to steer, so the two buttons are not drawn (a keyboard Resume that empties the header puts focus on the
panel); and one line that says why nothing moves — paused (the build under way finishes, nothing new starts) or `Waiting on an export or another job you started.`
(`waiting_on`; the time is then `then about 42 min`, with no clock time, since the engine counts it from when the machine is free). A job's `eta_secs`
is seconds from the moment the queue was read, so the clock time is anchored at `readAt` and does not drift while the answer ages; a job with no
estimate makes none up (a build says `estimating…`, a job waiting says nothing; its tip says why, e.g. the queue is paused). The rows are the jobs in
run order: position, name, `3840×2160 · 1:30`, `about 5 min left` (the same words for a build, which adds a progress bar and
`42% · about 12× real time`; a waiting job's time counts the jobs before it, and its tip says so). The speed is
`rate / (width × height)`, the rate the estimates themselves use, and is **only said for a build running on the pipeline that rate was measured on** with a
picture size to weigh it by (`realTimeSpeed`); a job on another pipeline than the queue's says which instead. Row actions: **Build next**
(`prioritize_proxy`, an arrow up to a line and its words where the panel has room — from 360 px; the glyph and its tooltip below that —
its name beginning with them; not on the first job waiting nor on a build — `canPrioritize`) and **Cancel** (`cancel_proxy`, icon buttons whose names carry the
asset's); **Failed (N)** lists `FailedProxy` with the reason as a sentence and **Rebuild**. Cancel all asks first (`cancelProxyQueueCopy`, buttons *Cancel all* /
*Keep building*; destructive, `data-quiet`). A queue of hundreds draws `ROW_CAP` (100) rows and `and 114 more` with **Show 100 more**: rows are keyed by asset,
so a job that moves keeps its element, but a moved element loses focus, so after a keyboard Build next focus is put back on the job and after a keyboard Cancel it goes to the row now in its place. A pointer click blurs the button
(a focused button swallows Space); a refusal is `report(e)`.

**State** is the singleton `proxyQueue` (`proxy-queue.svelte.ts`, `ProxyQueueState` over a backend and a clock it is given, so `proxy-queue-state.test.ts` has neither). It listens
**only while a view watches** — `watch()` returns the way to stop; the panel watches while it is on screen (an `IntersectionObserver` of its own window), the Preview while
one of its waiting chips is drawn; the status bar and the bin only link — and the first view makes the one pair of subscriptions and reads the queue, the last
to let go drops both. `proxy-queue-changed` (order, membership, pause, a failure) is read at once; `proxy-progress` moves the estimates and nothing else, so it is read at most once
a second (`PROGRESS_EVERY_MS`: the first at once, the rest as one when the second is up). Reads are single-flight (a change that arrives meanwhile is one more read after it) and ordered
(`ReadOrder`: the answer of Pause / Resume is itself a queue and takes its place in line, so a read that began before it cannot overwrite it); a failed read keeps the queue
that was read and says why. A call about one asset (`busy`) or about the whole queue (`working`) is one at a time and its buttons are `pending`, which keeps focus. The harness answers all of it under
`?proxy=queued` / `?proxy=waiting`. Tests: `proxy-queue.test.ts` (words, time, speed, rows, the cap), `proxy-queue-state.test.ts` (watching, throttle, order, steering),
`proxy-queue-wiring.test.ts` (the panel, the three links, the menu), `confirm-copy.test.ts`, `layout.test.ts`, `menus.test.ts`.
