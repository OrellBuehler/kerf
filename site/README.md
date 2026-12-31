# The site

The marketing page at the address in `hugo.toml`, built with Hugo and published by `.github/workflows/pages.yml`
on every push to `main` that touches `site/**` or `assets/img/**`. A pull request that touches them builds it without
publishing.

```bash
cd site && hugo server      # http://localhost:1313
```

## When the app changes

A change a user can see is not done until this page says so. In the same pull request:

| What changed | What to edit |
| --- | --- |
| A new feature, or one that works differently | `data/features.yaml` (one line each), or the section of `layouts/index.html` that already shows it |
| An MCP tool added, renamed or removed | `data/tools.yaml`: a test in `kerf-app` fails until it is the server's exact list. The page counts it itself |
| Platforms, installers, signing, system requirements | `layouts/partials/platforms.html`, `download-button.html`, the asset patterns in `assets/js/download.js`, `data/faq.yaml` |
| What leaves the machine, licence, price, how the agent connects | `data/faq.yaml`, and the `#agent` and `#mcp` sections |
| The look of the editor | the screenshots in [`assets/img/`](../assets/img) |

The version, file sizes and release date come from the GitHub release when the page loads, so a release needs no edit
here. Before one, read the page against the release notes: whatever the notes announce and the page does not know is
missing here.

Everything the page claims has to be true of the current build. The scripted requests in the hero
(`assets/js/reel.js`) name real tools, and the same test checks that they exist.

## What is where

| Path | What it is |
| --- | --- |
| `layouts/index.html` | the page, section by section |
| `layouts/partials/reel.html`, `assets/js/reel.js`, `data/reel.json` | the hero: a small timeline over real clips, with split, delete, undo, scrubbing and four scripted requests |
| `assets/js/page.js`, `data/narration.json` | the parting field, the grade wipe, the transcript, the delivery shapes, the tool list |
| `assets/js/download.js` | the platform's own download, from the latest GitHub release |
| `assets/css/kerf.css` | all styles. Amber is you and the cut, cyan is the agent, as in the app |
| `static/fonts/` | Mona Sans and JetBrains Mono, the Latin files Google Fonts serves, unchanged, under the OFL (`OFL.txt`). The page loads no font from another host |
| `static/media/` | the footage, sound and stills below |

The page works without JavaScript (the hero is then a still) and stands still under `prefers-reduced-motion`.

## Where the footage and sound come from

The footage is NASA's, free to use with NASA named and no endorsement implied, so keep the credit in the hero and the
footer. The clips are 1280x720 at 24 fps with a keyframe every 12 frames, so that scrubbing is quick.

| File | Source on images.nasa.gov | From |
| --- | --- | --- |
| `aurora`, `nile`, `cities`, `sunstar` | *Earth in 4K, Expedition 67-68 Edition* (`jsc2023m000111`) | 8:36, 7:34, 48:08, 49:36 |
| `sunrise`, `storm`, `cargo` | *Earth in 4K, Expedition 65 Edition* (`jsc2022m000172`) | 44:20, 13:08, 10:34 |

The rest was made in Kerf 0.35.0, over its MCP server: `score.m4a` (`compose_music`, 90 bpm, its hits on the cuts),
`narration.m4a` (`generate_voiceover`), `skim.webp` (`skim_timeline` on the hero's cut), `grade-after.webp`
(`set_color`: saturation 1.5, temperature 0.12, one master curve) and `scope-*.webp` (`get_scopes`).
