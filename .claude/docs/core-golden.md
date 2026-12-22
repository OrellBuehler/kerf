# kerf-core: the golden argv oracle (`engine/cli/golden.rs`)

- `engine/cli/golden.rs` — **the golden argv oracle** (test-only, a child of `cli` so it
  reaches the private builders). 4000 seeded timelines (every transition kind with / without
  a source handle / across a gap, fades, speed, reverse, stills, keyframes, masks, effects,
  chroma, reframe, HDR, overlays, delivery format and fit, the audio mix, and **every
  `ExportOptions` field** with the one-, two- and no-pass encoder spellings), plus **800
  appended** with a master bus (`master_for`, no dice of its own, so the first 4000 never
  moved — a new family appends blocks, it does not re-bless old ones) and **800 more** with
  per-property channels (`channels_for`: colour numbers, a volume, some transform numbers keyed beside
  the rest, a number taken off a legacy bundle or held static by an empty track — on its own dice
  seeded by case and clip, so `0..4800` are the digests the commit before channels gave; coverage
  families `colour-keyed-*`, `volume-keyed*`, `channel-*`) and **400 more** with an AMF or VAAPI
  encoder (`hw_encoder_for`, by index: `h264/hevc/av1_amf` and `h264/hevc/av1_vaapi`, which exist
  nowhere in the first 5600; families `codec-amf-av1`, `codec-vaapi-*`, `rate-amf-quality`,
  `rate-vaapi-*`, `vaapi-device`, `vaapi-upload`) and **400 more** with animated SVG titles (`svg_for`, on dice seeded by the case:
  one to three overlays of four fixed artworks — never a preset, whose text would put the machine's libm in the cache key — half in a box
  that may hang off the frame, a third translucent, a fifth part-way into their animation; every eighth case forced to the gif container,
  no dice; the cache directory pinned at `/kerf-test/svg` by `pinned`, and a still or the playhead may land on a title's edge (the edge
  list gains the titles' edges, a different pick from the same single draw; every third case plays from a frame of the stream's own grid
  in the middle of its first title, `svg_playhead`, no dice, because the drawn playhead is between frames and a stream from one never reads
  `-start_number`); families `svg-input`, `svg-held`, `svg-overlay`, `svg-two`, `svg-partly-off`, `svg-restamp`, `still-svg`,
  `still-svg-one-file`, `preview-svg-*` (`input`, `held`, `seek`, `overlay`) and
  the structural `svg-under-text`, `svg-gif`, `svg-offset`, which gave 28 to hundreds of cases each), **400 more**
  exported at two or three delivery frames by one run (`together_for`, on dice of its own: framings on the clips,
  titles on every other case, captions and chapters to mux on a quarter, the encode made one the run takes, every
  tenth an audio-only container that none does; their export text is `together::build_together_args` plus its
  `sinks_from_end`; families `together-*`), **400 more** with titles on tracks (`title_clip_for`, on dice seeded by
  the case, the same four artworks: after the last clip of the lowest video track — touching it under a transition of any
  kind or across a gap — or over the cut on a video track of their own, some head-trimmed, faded or placed; the title
  cases get none of the SVG, gif, playhead or multi-delivery tweaks of the families before; families `title-clip-held`,
  `preview-title-clip-held` and the structural `title-clip`, `title-clip-dip`, `title-clip-under-transition`,
  `still-title-clip`, `preview-title-clip`; appending them moved none of the first 6800 cases) and **400 more** with a
  blurred fill (`Fit::Blur` on the export options and on the delivery frame when the cut has one, no dice, no titles; an
  HDR clip's fill composes in `yuv420p10`; families `blur-fill`, `still-blur-fill`, `preview-blur-fill`, needle `boxblur=`:
  appending it added four block lines a file and moved none of the first 7200 cases; each appended family is bounded to
  its own range of cases) and **400 more** with a keyed mask or crop (`mask_crop_for`, on dice seeded by case and
  clip, without titles or a second delivery frame: some mask numbers keyed on a mask the clip had or was given, a
  feather keyed to nothing in places, the crop's zoom and pan each with its own chance; families `mask-keyed`,
  `mask-keyed-feather`, `preview-mask-keyed`, `crop-keyed`, `preview-crop-keyed`; the first 7600 digests did not
  move, 4 block lines appended to each file), have their
  `build_export_args_phase`, `build_still_args` and `build_preview_args_with` argv reduced to
  FNV-1a digests, committed as 80 block digests each in
  `engine/cli/golden/{export,still,preview}.txt` (LF: `.gitattributes`, and the comparison
  ignores `\r`). A refactor of the graph builders must leave all three untouched; an
  intended argv change moves the files of the builders it touched. (`build_proxy_args` and
  the probe `generate_proxy` now runs for its sidecar are outside it: the oracle covers the
  export, still and preview builders, and the sidecar changed none of them.) **Bless** with
  `KERF_GOLDEN_BLESS=1 cargo test -p kerf-core --no-default-features golden -- --nocapture`
  (exactly `1`): it rewrites **all three** files and says so, and `git diff` is the guard —
  only the files you meant to change should move. It is **machine-independent**: the
  builders read the machine in ten places and each is pinned (the sixth is the animated titles' cache
  directory, `svg::raster::with_pinned_dir`; the seventh `afftdn_delays()`, pinned by `with_afftdn_delay` to the
  delaying filter of FFmpeg 5.1 on, the old spelling being unit-tested; the eighth and ninth are whether the ffmpeg has
  vid.stab, `with_vidstab`, and the stabilization analyses on disk, `stabilize::pinned`; the tenth is whether
  `scale` honours a frame's chroma location, `with_chroma_reset`, pinned **off**: `engine-cli.md` "The chroma location") — the preview's
  `decode_hwaccel()` (through `build_preview_args_with`), `zscale_available()` (a `cfg(test)`
  thread-local override; every HDR case is built both ways), `alimiter_latency_available()`
  (the same kind of override, `with_alimiter_latency`; every case is built with the option,
  and a case with the master limiter on has its **export** argv appended once more without
  it — the still and the preview carry no sound, so those two files do not see it, and the
  limiter families `master-limiter-no-latency[-loudnorm]` fail the test if they stop being
  covered), `drawtext`'s resolved font path
  (no overlay names a font) and **libm** (`db_to_linear` is `powf`, whose last digits differ
  between glibc with and without FMA, macOS, Windows and arm, so `round_libm` keeps the
  compressor / gate numbers to 10 significant digits; the generator seeds dB values known to
  differ, so a run under `GLIBC_TUNABLES=glibc.cpu.hwcaps=-FMA,-FMA4` fails without it; a speed ramp's `atempo` stages
  and advance are computed without libm at the source, `clip_timing/ramp.rs::stage_tempo`, since `round_libm` keeps only the
  compressor / gate numbers; **a behaviour's `sin` / `cos` are libm too**, but reach only the scrubbed still's printed numbers, so the
  behaviour family's still text is digested through `round_floats`, every number to 10 significant digits and below `1e-12` as `0`, a
  unary minus going with it; `Case.libm_stills`, set for the cases from `BEHAVIOR_FIRST` on, so the first 10000 digests are untouched). The
  digests are identical blessed with `KERF_HWACCEL` unset, `none` and `auto`. A coverage
  table (`family needle` lines, plus the branch `transition_fx` took and a few structural
  tags) fails the test if a family hits fewer than 20 cases — the generator stopped covering
  it, or the argv text changed; digest and coverage failures are reported together.
  The reset has no corpus of its own: `the_chroma_reset_goes_ahead_of_every_video_input` builds every case (parts
  included) with it on, requires every video input to open with it (`unreset_inputs`), and requires the argv with the
  resets taken out to be the corpus's own. A builder outside the corpus is covered by a test of its own module.
  `KERF_GOLDEN_CASES=<file>` writes a digest per case (diff base vs change to find the case
  in a failing block), `KERF_GOLDEN_DUMP=<n>` prints one case's argv,
  `KERF_GOLDEN_COVERAGE=1` the thinnest families. Two intended changes since it landed:
  the still's `-ss` going from `{:.3}` to `{:.6}` re-blessed `still.txt` alone (only `-ss`
  values differ in any still argv), and the pool gained head-padded proxy twins of four
  assets (`.../kerf/proxies/<hex>.lead.mp4`, so `ClipFx.head_pad` and its
  `trim=start_frame=1` are covered), reached only by `retarget` — every seventh case, no
  dice of its own — so all three files re-blessed but only 428 of the 4000 per-case digests
  moved (`KERF_GOLDEN_CASES` before / after) and the rest are byte-identical. Raising
  `LIBRARY` (a new generated asset) moves the draws of every case; a new twin moves none.
  Reading an animated title differently (a document that cannot move as one looped file, a stream
  reading the title's sequence from `-start_number`, a still as `-f image2 -pattern_type none`) re-blessed
  all three files and moved **only blocks 60..63** (the title cases): the diff is four lines a file.
  The **keyed-zoom fix** (zoom last in the chain, `rotate` filling `black@0` when keyed)
  re-blessed `export.txt` and `preview.txt` and left `still.txt` alone: 2027 export and 1507
  preview of 4000 cases moved, exactly the ones whose graph holds a moving zoom (1814 / 1298,
  the `zoom-keyed-last` families) or a keyed rotation (1748 / 1249, `rotate-keyed-transparent`,
  213 / 209 of them with no moving zoom: the fill fix is the one change not confined to a
  zoom), and with the fix compiled out the argv equals the committed digests. `KERF_GOLDEN_FAMILIES=<file>`
  writes the families each case hit, which is how a moved set is tied to a kind of case; a
  keyed clip whose scale holds still is byte-identical unless it also rotates (of the 482
  cases that carry only such clips, the 196 that moved are exactly the ones with a keyed
  rotation). The second round (the still following the export's order, the tiny-scale clamp,
  even sizes ahead of a tone-map, alpha sources kept) went in **one change at a time with
  `KERF_GOLDEN_CASES` between**, each moved set tied to its family: the generator's own
  inputs first (three no-dice retargets like the padded twins — `-alpha` twins of `still` /
  `wide` / `interview`, `i % 11 == 5`; a 4:3 HLG twin, `i % 13 == 8`; a 0.0004 scale,
  `i % 17 == 4` — moved 477 export / 171 still / 310 preview cases, all of them retargeted
  ones), then the still's zoom (still only: 616, exactly `still-zoom-last`, a chain that ends
  in the zoom), the clamp (138 / 66 / 116 = `tiny-scale`), the even sizes (export and
  preview 1733 / 1442 = `hdr-even-fit` or `hdr-even-zoom`; the still has no tone-map after
  the geometry) and the alpha chain (98 / 68 = `alpha-kept`: a clip chain whose last filter is
  `format=yuva420p` and not a zoom). Against the digests committed before the round 1920
  export, 750 still and 1550 preview cases differ. `zoom-keyed-last`, `alpha-kept` and
  `still-zoom-last` are structural families (read off how the chains *end*: the text of a moving
  zoom and of an alpha source's terminal format is the same `format=yuva420p`).
- **A moving zoom or position placed at sub-pixel positions** (`placement_filters`; `engine-cli.md`) re-blessed
  all four files: 5383 export and 4177 preview cases of 9600 moved, **exactly** the structural families `placed` / `preview-placed` (a clip chain ending in the placement's `crop`
  at `x='2*floor((iw-`; renamed from `zoom-keyed-last`), none outside them and none of them unmoved; `still.txt` 2838,
  exactly `still-placed` (renamed from `still-zoom-last`: the still runs the same placement); `parts.txt` moved
  4651 cases, all `placed`, the 732 `placed` ones that did not being the cases with no parts (one shared digest).
  `chain_tails` now splits at unquoted `;` only (a reframe's `sendcmd` text holds them) and reads a multi-delivery
  run's `d<n>_` labels; it had been missing both kinds of case.
- **The still inside a transition** (fades, tails and travel drawn as the export draws them,
  `engine/cli/still_fx.rs`) re-blessed `still.txt` alone: 1577 of 5600 still cases moved, exactly the
  cases hitting the new `still-fade` (`settb=expr=`; plus `still-fade-alpha`, `still-fade-white`,
  `still-fade-pixel-format`), `still-tail` and `still-travel` (structural: a clip kept past its end,
  a clip a slide or push moves) families; export and preview digests are identical per case. The
  review round moved 11 of them again: 3 clips that fade after a dissolve (the chain stays on an
  alpha plane) and 8 whose tail window closes inside the still's frame (1581 against the base);
  all in the same families.
- **The default font and the `drawtext` escapes** (two commits, `export.txt` / `still.txt` / `preview.txt` each time). Every overlay now names a
  font file (`fontfile='...'`, the shipped Geist, pinned in the oracle at `/kerf-test/fonts/Geist-*.ttf` by `fonts::with_pinned_default_font`, with
  `fonts::PINNED_FAMILY` — a family with no bold face — standing in for the named-font and synthetic-bold branches: a bold overlay that is not `generated`
  names it, chosen from draws already made so no other case moves). 1481 export / 388 still / 795 preview of 5600 cases moved, exactly the cases hitting
  the new families `overlay-default-font[-bold]`, `overlay-named-font` (and their `still-` / `preview-` forms). Then the three-level escape of apostrophe, colon and
  backslash (`overlay-quote`, `overlay-colon`, `overlay-backslash` and their `still-` / `preview-` forms): 801 / 148 / 402 cases moved, exactly those. Both sets
  tied with `KERF_GOLDEN_CASES` before / after and `KERF_GOLDEN_FAMILIES`.
- **Line breaks in overlay text** (`export.txt` / `still.txt` / `preview.txt`): half of the draws of the pool text `"two\nlines"` (those whose `start` has
  a fraction of at least one half, from draws already made so no other case moves) are `"one\rtwo\r\nthree\u{2028}four\u{2029}five"`, which every kind of break turns
  into one space. New families `overlay-linebreak` (`one two three four five`) and its `still-` / `preview-` forms: 152 / 23 / 85 cases moved
  (180 of 5600), exactly the cases hitting them.
- **Late-starting sources** (`export.txt` / `still.txt` / `preview.txt`): the pool gained `-late` twins of `interview` (lead 80 ms) and
  `phone` (0.5 s) and an `interview-late-padded` proxy that keeps the original's lead, reached only by `retarget_late` (`i % 19 == 6`, no dice:
  the clip's id picks the twin and moves half of them to the head of the file, length kept). The extended pool alone moved nothing; the
  retarget moved 248 of 6400 cases (235 export / 89 still / 151 preview), all of them `i % 19 == 6` (`KERF_GOLDEN_CASES` before / after). New
  families `late-start-delay` / `preview-late-start-delay` (`)/TB`, the `+(start+delay)/TB` spelling): 110 / 74 cases. Starting a
  fade-in on the first picture then moved 77 cases (65 export / 8 still / 36 preview), all `i % 19 == 6` and all but three of them
  with a fade, dip or dissolve family (with the fade change compiled out the committed digests held). Ending a late
  clip's dissolve ramp with the outgoing tail (and never emitting a fade of no length) moved 2 export cases, both
  `i % 19 == 6` dissolves; still and preview stayed.
- **Sample-exact `adelay`** (a clip starting between milliseconds is delayed by samples)
  re-blessed `export.txt` alone: 2718 of 4800 cases moved, exactly the new
  `audio-delay-samples` family (`S:all=1`); still and preview carry no sound.
- **Clip edges** (a forward clip's picture read past its out point, cut at `end_frame` with `trim=end_pts=`, the
  `enable` window opened a frame early): `export.txt`, `preview.txt` and `parts.txt` re-blessed, `still.txt` untouched (the still
  reads one frame at `-ss`). 6904 export / 5758 preview of 8000 cases moved: every case of the new families `clip-end-cut` /
  `preview-clip-end-cut` (`,trim=end_pts=`: 6265 / 5758), and 639 more exports, all `image-input` without a video graph (an
  audio-only container still opens a still's `-loop` input, whose `-t` reads past the window too).
- **The animated-title round** (appended, nothing re-blessed): the three files gained exactly four block lines each (`60`..`63`, 12 insertions,
  0 deletions in `git diff`), so every one of the 6000 earlier per-case digests is the one the commit before gave. The HW swap is now restricted
  to its own range (`5600..6000`) so it does not reach the title cases, and the time draws take the titles' edges only where titles exist.
- **The hardware-encoder round** (AMF recalibrated, `-quality quality`, VAAPI): `export.txt`
  re-blessed, `still.txt` / `preview.txt` only gained the four appended block lines. Of the first
  5600 cases exactly 282 export digests moved (`KERF_GOLDEN_CASES` before / after) — every case whose
  argv holds `-c:v h264_amf` (140) or `hevc_amf` (142), the families `codec-amf-h264` / `codec-amf`
  (`KERF_GOLDEN_FAMILIES`) — and no other: no still, no preview, no case of any other encoder. All 56
  old export *blocks* differ only because each holds AMF cases. The appended cases' codec swap has no
  dice, so the generator's draws are untouched.
- **The BT.709 label** (`setparams=colorspace=bt709` on an untagged HD clip that shares its graph with an input naming a
  matrix; `engine-cli.md`) re-blessed all three files as one new family: `bt709-label`, `still-bt709-label`,
  `preview-bt709-label` (the needle in the argv). Of 6000 cases 3054 export, 644 still and 2139 preview digests moved
  (2852 / 610 / 1993 of the first 5600), exactly the cases hitting those families, and `KERF_GOLDEN_CASES` before / after
  with the label text (`setparams=colorspace=bt709,`, the first filter of the chain) stripped from the new argv gives the old
  digest of every case in all three kinds, so the label is the only change. (Moving it from behind the geometry to the head of
  the chain, once a dip to white showed a label behind the fit `scale` is not a tag, moved the same 3054 / 644 / 2139 cases
  and no other.) The corpus holds HDR as its only matrix-naming footage, so the cases are the ones that put an untagged
  HD clip (`interview`, `broll`, `phone`, `wide`, `sphere`, `lenses` and their padded twins) in a graph with an HLG or PQ
  one. The structural families `bt709-mix`, `still-bt709-mix` and `preview-bt709-mix` are an oracle by asset *name* (the
  export's graph is the range's slice, the preview's the cut from the playhead, a still's the layers on screen), and the
  test fails unless the label is in an argv exactly when it says so: no single-clip case, no case of untagged footage
  only and no audio-only export moved. Tagged SDR footage, SD, MJPEG, RGB and alpha are covered by the builders' unit
  tests (`engine/cli/bt709_label.rs`), and the corpus' blind spot, its stills carrying no tag, by a **metamorphic test**
  (`a_decoders_default_tag_names_no_matrix_in_any_graph_of_the_corpus`, no digests): each case that holds an HDR clip is built
  again with that clip replaced, same size and place, by a shape the probe really gives (a PNG with alpha or grey, `gbr`; a JPEG,
  a WebP and MJPEG video, `bt470bg`; RGB video; and one shape per rule, each kept off by that rule alone: a moving `rgba` with `gbr`,
  MJPEG and SpeedHQ at `yuv422p`, JPEG-LS grey, a decode-only `thp`, AMV, an `rgb24` with `bt470bg` from FFV1) and the label must be in no argv, and by explicitly tagged H.264
  clips (`bt709`, `smpte170m`, full-range `yuvj420p` `bt709`) and must then be exactly where the HDR clip's was. It moves no digest.
  The 400 animated-title cases (`6000..6400`) were blessed with the label in (blocks `60`..`63`; the first 6000 are the digests the label gave);
  with the label text stripped from every argv all 64 block digests of the time equal the ones committed before it.
- **The export in parts** (`golden/parts.txt`, the fourth digest file, **new**: none of the other three moved, so only it was
  blessed): `the_parts_argv_builders_produce_the_golden_digests` plans every case of the corpus (`0..TOTAL`) with
  `plan_export` under `PARTS_LIMITS` (5 Mpx, 4 inputs, no limit on blended forks, 10 s of pre-roll: the corpus' footage is 1080p and up, so most
  cases are cut; a gif, an audio-only container and a VAAPI encode are `NO-PARTS`) and digests the argv of **every part
  and of the last pass** (`build_part_args` with `-fps_mode` pinned, `build_final_args` with the case's own two-pass phase) in blocks
  of `BLOCK` cases like the others, under the same `pinned` machine. Its own coverage table (`PARTS_FAMILIES`, at least
  `MIN_PER_FAMILY` each): `parts`, `parts-refused`, `parts-many`, `parts-straddler` (a clip is an input of two parts),
  `parts-restart` (a still picked up at a cut), `parts-bare-canvas` (a part with no clip), `parts-sound` (`-vn`),
  `parts-svg-pictures` (`-start_number`), `parts-held`, `parts-two-pass`, `parts-10-bit`, `parts-hdr`, `parts-caption`,
  `parts-faststart`. `KERF_GOLDEN_PARTS_CASES=<file>` writes a digest per case, `KERF_GOLDEN_PARTS_DUMP=<case>` prints one
  case's argv. (The corpus has at most 6 blended clips on a track, under `blend::FOLD_MIN`: no case folds a run, and the folded graph and the
  blend backstop are held by `blend_fold_tests.rs` and `blend_fold_rendered.rs` instead.) The three single-run files are the proof that a small export is unchanged: they hold, per case, the digests
  the commit before gave. A change to a clip's chain moves this file along with the others, so **check what moved**:
  `a_part_draws_every_clip_of_the_corpus_as_the_whole_export_does` builds, for every case that is cut, the whole export
  and every part and asserts each clip a part holds has the whole export's chain (stamps aside) and `overlay` — 4932
  cases, 74k clips — so a moved digest is the chain's change and not one the parts made alone. It found a still restarted
  at a cut judged by the frame's size where the whole export judges it by its own picture (the fit order of a Cover still
  with a mask, or one that reveals what the frame crops; 9 cases, fixed in `video_clip_chain_stamped`). Re-blessed once when the zoom-in fit order
  (`Clip::fit_order`) landed: 3270 of 8000 cases moved, 3269 of them with the export family `zoom-folded` or
  `cover-uncropped`, the other (6509) a `together` case planned on its base Contain options, whose whole export is folded
  (its listed families are its deliveries'). Of the 597 zoom cases that did not move, 536 are `NO-PARTS`, 49 are
  `together` cases whose base options hold nothing to fold, and 12 hold a zoomed clip shorter than a frame that no part draws.
- **Speed ramps** (`ramp_for`; `engine-cli.md`, "Speed ramps"), **appended, nothing re-blessed**: the 400 cases after the keyed mask and
  crop ones draw from the same generator (with the channel family's channels, one delivery frame, no titles), then most of their clips
  get a ramp on dice of their own seeded by the case and the clip: one to five keys (sixteen now and then, the most the export nests), a
  hold here and there, speeds from 0.2x to 8x, a quarter played backwards, a still image and a title left alone, and the track
  rippled so clips that touched still touch (a ramp changes a clip's length: without it no transition would find its partner and no
  tail would be covered). `git diff` of the four digest files is **16 insertions, 0 deletions** (four block lines each, `parts.txt`
  included), so the first 8000 per-case digests are the ones the commit before gave. Families `speed-ramp` (`setpts='st(0,`: 287 of
  the 400), `speed-ramp-linear` (`sqrt((`), `speed-ramp-audio` (`acrossfade=d=`), `preview-speed-ramp` and `preview-speed-ramp-linear`
  by needle, and structurally `speed-ramp-hold`, `speed-ramp-reversed`, `speed-ramp-tail` (a ramped outgoing clip under a
  transition: 124) and `still-speed-ramp` (a ramped clip on screen in a still). The still carries no sound and no `setpts`
  of a ramp (its `-ss` is the map's source time), so it has the one structural family.
- **Constant-power crossfades** (`afade …:curve=qsin` only on a fade that is wholly one half of a real
  pair: a dissolve or motion transition from an adjacent clip whose overlap plays different sound — not a
  fade up from black, not a dip, not a cut inside one take) re-blessed `export.txt` alone: 1304 of 6400
  export cases moved (`KERF_GOLDEN_CASES` before / after, with the curve compiled out for the before —
  which also equals the committed digests), exactly the new `audio-crossfade-qsin` family
  (`KERF_GOLDEN_FAMILIES`); no still or preview digest moved. `MasterBus.true_peak` and
  `ExportOptions.loudness_static` landed in the same change and move nothing (both off in every case).
- **`-aac_pns 0` under a peak ceiling** (`-c:a aac` with the master limiter or a loudness target; `engine-cli.md`)
  re-blessed `export.txt` alone: 66 of 8000 export cases moved (36 block lines), exactly the new `audio-aac-pns-off`
  family (needle `-c:a aac -aac_pns 0`; `KERF_GOLDEN_CASES` before / after with the option compiled out for the before) and
  exactly the `audio-aac` cases that also hit `master-limiter` or `loudnorm`: no AAC case without a ceiling, no other
  codec, no still or preview digest moved.
- **The compressor duck's padded key** (`duck_compressor_chains`: `[akside]apad[akpad]` before the `sidechaincompress`; `engine-cli.md`,
  "Traps") re-blessed `export.txt` and `parts.txt`, not `still.txt` or `preview.txt` (no sound there): 1511 of 10400 export cases moved
  (`KERF_GOLDEN_CASES` before / after, with the chain compiled back to the unpadded one for the before — which also equals the committed
  digests), exactly the cases of the `ducking` family (`KERF_GOLDEN_FAMILIES`; needle `sidechaincompress`: 1511 of them, none outside, none
  unmoved) — all 104 block lines of both files, since every block of 100 has one; 1113 parts cases moved, all in the family and in the
  export's moved set. A case with no ducked track, and every speech-gate case (its key was already padded), kept its digest.
- **The ducked bus made endless and cut back** (`duck_bus_open_chains` / `duck_bus_close_chains`: `[abus]` split, `[abusin]apad[aduck]`, and
  `[abusend]aeval=1:c=same` x `[aducked]` by `amultiply` into `[aduckend]`; `engine-cli.md`, "Traps") re-blessed `export.txt` and `parts.txt`,
  not `still.txt` or `preview.txt`: the same 1511 of 10400 export cases moved (`KERF_GOLDEN_CASES` before / after, the before being the
  unmodified tree, which equals the committed digests), exactly the `ducking` family (needle `sidechaincompress`: all 1511, none outside, none
  unmoved) and 1113 parts cases, all in the family and in the export's moved set. The corpus draws no speech-gate case (`duck_depth_db` is
  never set), so the gate's new graph is unit-tested and rendered, not in the oracle. The families `master-fader-ducked` and
  `master-limiter-ducked` changed needle (`[aducked]amix=` to `[aduckend]amix=`, the sum's input) and keep their 53 and 57 cases.
- **A zoom taken in the fit's own scale** (`Clip::fit_order`; `engine-cli.md`) went in as two changes, each blessed alone with
  `KERF_GOLDEN_CASES` / `KERF_GOLDEN_FAMILIES` between, of 8000 cases. **Contain, zoom in** (`scale=W*S:H*S:force_original_aspect_ratio=decrease`
  for the fit and the zoom): export 2305, still 964 and preview 2291 moved, exactly the new structural families `zoom-folded`,
  `still-zoom-folded` and `preview-zoom-folded` (read off the text: a `scale` whose box is a product and that fits with `decrease`; no case
  of a family stayed, none outside one moved). **Cover, no crop to the frame** (a centred `crop=w='iw-4*floor(` after the cover `scale`, a
  still's cover `scale` with no `crop=` after it): export 1654, still 656 and preview 523 moved, exactly `cover-uncropped`,
  `still-cover-uncropped` and `preview-cover-uncropped`. Everything else is byte-identical: the identity, Cover at scale 1 with no pan, a
  zoom out under Contain, a moving zoom, a Cover clip of the frame's own shape that only moves or zooms out. The families split
  the graph on `;` and `,` **outside quotes, with a backslash escaping outside them** (`split_unquoted`): a keyed mask's `;`-separated
  statements and a title's `\'` would otherwise merge chains.
- **Noise reduction** (`denoise_for`; `engine-cli.md`), **appended, nothing re-blessed**: the 400 cases after the speed-ramp
  ones draw from the same generator (with the channel family's channels), then 70% of their clips get a `Denoise` anywhere in
  their audio chain, on dice of their own seeded by the case and the clip (reduction 0.5..96 dB, floor −79..−21 dB, the floor
  tracked a third of the time). The diff of the four digest files is **16 insertions, 0 deletions**, so the first 8400
  per-case digests are the ones the commit before gave. Families `audio-denoise` (`afftdn=nr=`: 232 of the 400),
  `audio-denoise-track` (`:tn=1`: 167) and `audio-denoise-delay` (`apad=pad_dur=0.024995,afftdn=`: 232, the wrap that takes
  the delay out); the still and the preview carry no sound, so their four lines are the new cases' pictures.
- **Blend modes** (`blend_for`; `engine-cli.md`, "Blend modes"), **appended, nothing re-blessed**: the 400 cases after the
  noise-reduction ones draw from the same generator (with the channel family's channels), then 60 % of the clips on video tracks
  get a mode other than `normal` on dice of their own (`5 << 40`, seeded by the case and the clip; footage, stills and titles
  alike). The diff against main of the four digest files is **16 insertions, 0 deletions** (blocks 88–91), so the first 8800
  per-case digests are main's. Families `blend`, `still-blend`, `preview-blend` (`blend=c0_mode=`) and the two FFmpeg names that
  differ from the mode's own, `blend-hardlight` (overlay) and `blend-addition` (add). `parts_draw_as_whole` compares a blended
  clip's placement (its colour stage's `overlay`) and its `blend` between a part and the whole export (so the composite's matrix
  is decided over the whole timeline).
- **Stabilization** (`stabilize_for`; `engine-cli.md`), **appended, nothing re-blessed**: the 400 cases after the blend-mode
  ones (`STABILIZE_FIRST`, blocks 92–95, its dice on `6 << 40`) draw from the same generator and stabilize most clips of footage
  on dice of their own (a strength, a fixed zoom on a third, now and then read through the asset's padded proxy twin); every
  fourth case is built for an ffmpeg without vid.stab (`Case.vidstab`, `with_vidstab`). `pinned` hands over a made-up analysis
  per pool asset, measured at most 1920 wide as the detect pass measures (`pinned_analyses`, plain arithmetic, no libm), and names
  slice files instead of writing them (`/kerf-test/stabilize/<asset>-<k0>-<k1>-<scale>.trf`); the zoom in the argv is rounded to
  a thousandth. `git diff origin/main` of the four digest files is 16 insertions, 0 deletions. Families `stabilize-vidstab`,
  `stabilize-deshake`, `stabilize-proxy` (a proxy's slice scaled to 0.6667), `stabilize-4k` (a 4K original's, scaled by 2),
  `stabilize-hdr` (tone-mapped before it is steadied) and their `still-` / `preview-` forms. The order of the appended families
  is speed ramps, noise reduction (84–87), blend modes (88–91), stabilization (92–95).
- **Live behaviours** (`behavior_for`; `core-model.md`), **appended, nothing re-blessed**: the 400 cases after the moving-still ones
  (`BEHAVIOR_FIRST`, blocks 100–103, its dice on `8 << 40`, seeded by the case and the clip) draw from the same generator (with the
  channel family's channels) and give 75 % of the clips on video tracks one to three behaviours of the five kinds, from fixed decimals
  (so the export's, the preview's and the parts' expression text is the same on every machine: it prints no transcendental constant; the
  scrubbed still prints the pose's numbers, the platform's `sin` / `cos`, so its digest goes through `round_floats`), now and then one that
  moves nothing (amount 0, which the graph leaves out); the first still of
  each case is in the middle of its first clip with a live behaviour (`behavior_still`, no dice). `behavior_digests_survive_another_libm`
  builds every case with the model's `sin` / `cos` 1, -1 and 4 units in the last place off (`with_libm_ulps`, test builds) and holds the
  four texts' digests (and the export, preview and parts text itself) to the platform's, with the raw still text as the control that does
  move. `git diff` of the four digest files
  (`parts.txt` included) is **16 insertions, 0 deletions**, so the first 10000 per-case digests are the ones the commit before gave. Structural
  families `behavior-sway`, `behavior-spin` (a live one of the kind and `rotate=a='` in the export), `behavior-breathe` (`)*(1+`),
  `behavior-drift` (`*PI/180)*`), `behavior-shake` (`0.5*sin(2*PI*`), `behavior-on-keys` (a behaviour on a keyed number),
  `behavior-neutral` (one that moves nothing is in the list and not in the argv), `still-behavior` and `preview-behavior`. The ken-burns
  range now ends at `BEHAVIOR_FIRST` instead of `TOTAL`.
- **The stretch** (`stretch_for`, GAP-2; `engine-cli.md`, "The stretch in the graph"), **appended, nothing re-blessed**: the 400 cases after
  the live-behaviour ones (`STRETCH_FIRST`, blocks 104–107, dice on `9 << 40` seeded by the case and the clip) draw from the same generator
  (with the channel family's channels) and stretch 80 % of the clips on video tracks: static on both axes or the height alone, keyed and
  held, moving (two or three keys, any easing; a third with the other axis held at 0.9, a third turned 15, 90 or -30 degrees) or keyed at
  1 throughout (nothing drawn); the first still of each case is in the middle of its first clip whose stretch moves (`stretch_still`, no
  dice). `git diff` of the four digest files is **16 insertions, 0 deletions**, so the first 10400 per-case digests are the ones the commit
  before gave, and `KERF_GOLDEN_FAMILIES` puts no stretch family on any of them. Families by needle `stretch-box`, `still-stretch-box`,
  `preview-stretch-box` (`perspective=x0='(0+0.5-W/2)/(`, the moving stretch's frame: 172 / 214 / 126 cases), `stretch-box-wide`
  (`pad=w='iw+4*ceil(iw*`: 161), and structural `stretch-held` / `still-stretch-held` / `preview-stretch-held` (a `scale` whose sides
  differ past the axis: 273 / 178 / 238), `stretch-keyed-held` (with `eval=frame`: 41), `stretch-folded` (after a folded fit: 67),
  `stretch-cover-uncropped` (between the cover's `scale` and its bounding `crop`: 68), `stretch-box-turned` (the frame ahead of a `rotate`:
  120) and `stretch-neutral` (keys at 1, no stage: 241). The behaviour family's ranges (`case`, `libm_stills`, the libm test) now end at
  `STRETCH_FIRST`; `sample_timelines` gains the family's first case with a moving and a static stretch (`persisted/timelines-v22.json`).
  **Re-blessed once, the family alone**, when a moving stretch's frame was bounded by what the canvas shows and took the whole zoom
  (review round 1; `engine-cli.md`, "The frame is bounded"): the unblessed run reported the export, still, preview and parts argv moved
  in blocks `["104", "105", "106", "107"]` and no other, and `git diff` of the four files is 16 insertions, 16 deletions, all on those
  lines. The needle of `stretch-box-wide` became `pad=w='iw+4*ceil(max(0,min(iw*` (162 cases); the other counts did not move.
- **Multi-line titles** (`lines_for`, `engine-cli.md`, "A plain title is one `drawtext` per line"), **appended, nothing re-blessed**: the 400 cases
  after the stretch ones (`LINES_FIRST`, blocks 108–111, dice on `10 << 40` seeded by the case and the title) draw from the same generator and
  give every title they hold (and one or two more where there were none) a text of one to ten lines from fourteen (every kind of break, a blank
  line between two, blank edges, exactly the cap and one past it, a break plus only controls, `Solo\n`), placed inside the cut, a sixth with a box
  (which keeps it one line), a sixth with a box FFmpeg cannot read (no box), a quarter keyed; the first still and the preview are in the middle of the
  first title with several lines (`lines_still`, no dice). **Proof that nothing else moved:** `KERF_GOLDEN_CASES` on the base commit (`c1aa8f09`) and on the
  change agree on all 10800 per-case digests (export, still and preview: 0 differing lines), and `git diff` of the four digest files is **16 insertions,
  0 deletions**. **Making that true took one change to the generator, not to a builder**: a title with no box draws each line of its own now, so the two
  texts of `overlay` that held breaks (`two\nlines`, and the CR / CRLF / U+2028 / U+2029 one; 789 cases, 860 overlays, in every block) are written in the
  generator as the spaces they were drawn as when the title has no box (`draws_box`), and a boxed one keeps them (it is still one line, and
  `overlay-linebreak` keeps pinning that). The second text keeps one control character `drawtext` drops (invisible in the argv): a caption's size for a
  delivery frame is fitted on the length of the raw text (`fit_size`, a CRLF counts two) and **without it two export digests moved** (cases 6464 and
  6498, block 64: `fontsize=68` against 70) — found by running both commits' `KERF_GOLDEN_CASES` against each other. Families by needle
  `title-lines`, `still-title-lines`, `preview-title-lines` (`-ascent)`, a line placed by its baseline: 252 / 363 / 250 cases) and `title-lines-keyed`
  (`-ascent)'`, the quoted expression repeated per line: 148), and structural `title-lines-blank` (an interior blank line: 23), `title-lines-folded`
  (past the cap: 24), `title-lines-trimmed` (a break at either end of two or more lines: 29), `title-lines-breaks` (CR / U+2028 / U+2029 between lines:
  25) and `title-lines-boxed` (a boxed title with a break, one line: 433, 334 of them older cases, so this one is not "none of the first 10800"). The stretch
  ranges (`case`, `sample_timelines`) now end at `LINES_FIRST`.
- **The still draws a keyed clip at the identity pose and an uncropped cover as the export does** (`engine-cli.md`, "The still pads a
  clip as the export does", "bounds an `Uncropped` picture"): **`still.txt` alone re-blessed**, export / preview / parts byte-identical per
  case (`KERF_GOLDEN_CASES` on the commit before and after: 0 / 0 export / preview cases moved, the bless rewrote the other three
  files unchanged). 1068 of 10800 still cases moved (blocks 0..107 but 72), **exactly** the union of three structural families, each
  case of them moved: `still-keyed-identity` (new: a clip keyed in its transform that a still samples to the identity, under Contain
  or Blur, not on the moving still's route nor a moving stretch: 126, the pad gone), `still-cover-uncropped` (now read in the
  export's bounded form, `cover_uncropped` lost its `bounded` flag: 920, the window added; 940 by the old unbounded reading, the 22
  others being a held stretch between the cover and the window; cases 714 and 3808 are keyed clips under Cover at the identity pose,
  now in their own uncropped order) and `still-stretch-cover-uncropped` (new, the still form of `stretch-cover-uncropped`: 27).
  A keyed clip under Cover in the `Fitted` order is byte-identical, as is every unkeyed identity clip. **Then** a title's picture
  read as the frame's re-blessed `still.txt` alone again: against the digests above only three cases differ, titles zoomed out under
  Cover (6901, 7093, 7195: no longer uncropped; their argv dumped before and after; a title under Cover with a transform is in only 4
  cases, too few for a family), the lines of blocks 69, 70 and 71 (`KERF_GOLDEN_CASES` on both: 0 export, 0 preview, those 3 still
  cases). A window keeping the still's blur reach unscaled was blessed in between (43 more, a structural `still-bound-blur-preview`)
  and reverted with its family, because it moved a blurred clip's mask at a preview's size. `export.txt`, `parts.txt`,
  `preview.txt` are main's.
- **A keyed opacity in the still is the export's `geq`** (`engine-cli.md`, "A keyed opacity is the export's"): `still.txt` alone re-blessed;
  3000 of 10800 still cases moved, **exactly** the new structural `still-opacity-keyed` (a still layer whose clip has an opacity key below 1:
  its `colorchannelmixer` became the `geq`, at 1 a `geq` appeared, under a mask the `geq` gained the value), every member moved, none outside;
  0 export and 0 preview cases (`KERF_GOLDEN_CASES` on the commit before and after); `export.txt`, `parts.txt`, `preview.txt` are main's.
- **The scrubbed moving still draws from the export's copy** (`engine-cli.md`, "A moving still"): `still.txt` alone re-blessed; 51 of 10800
  still cases moved (12 of 108 blocks), **exactly** the new structural `still-ken-burns-clip-copy` (a still layer on the moving still's route
  whose copy for its canvas, made for the clip's greatest zoom over every frame, differs from the one its own moment's zoom would make:
  `scale=Q:flags=lanczos,crop=..` and so the `perspective` numbers after it), every member moved, none outside; the other 3565 of the 3616
  `still-ken-burns` cases kept their argv (the copy for their moment was already the clip's). Attributed with a temporary switch
  per change in one build (base = both off, each alone, both on; removed before the bless): 0 export, 0 preview and 0 parts cases moved
  (`KERF_GOLDEN_CASES` / `KERF_GOLDEN_PARTS_CASES`); `export.txt`, `parts.txt`, `preview.txt` are main's.
- **A blurred uncropped cover is cut twice in the still** (`engine-cli.md`, "With a blur the still cuts the window twice"): `still.txt` alone
  re-blessed; 42 of 10800 still cases moved (33 blocks), **exactly** the new structural `still-blur-window-twice` (a `crop=w='iw-4*floor(` ahead
  of the last `gblur` and the same kind right behind it: the still of a blurred `Uncropped` cover on a canvas narrower than the delivery's),
  every member moved, none outside; no case is in both this and `still-ken-burns-clip-copy` (51 + 42 = 93 moved with both changes on one
  build, `KERF_GOLDEN_CASES`); 0 export, 0 preview, 0 parts cases; `export.txt`, `parts.txt`, `preview.txt` are main's.
