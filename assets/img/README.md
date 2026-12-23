# Screenshots & brand assets

This folder is the **single source of truth** for images used by both the repository
`README.md` and the Hugo landing site in [`../../site`](../../site). The Pages workflow
copies everything here into the site's `static/img/` at build time, so a file dropped
here appears in both places.

`kerf-mark.svg` is the Kerf logo — two clip bars split by the amber "cut" line. The
app icon is the same mark on navy: `crates/kerf-app/icons/icon-source.svg` is the 1024px
master every bundled icon is generated from (`bunx @tauri-apps/cli@2 icon <png> -o crates/kerf-app/icons`).

## Screenshots

| Filename                   | What it shows                                                              | Used by                                             |
| -------------------------- | -------------------------------------------------------------------------- | --------------------------------------------------- |
| `screenshot-editor.webp`   | The full editor: library, preview, inspector, timeline                     | README, under the badges                            |
| `screenshot-agent.webp`    | The Agent panel after a request, its proposal outlined on the timeline     | README, "The built-in assistant"; site, `#assistant` |

2880x1800 WebP (1440x900 at twice the density, quality 90), under 500 KB each: the commit hook refuses more.

**How they were made (2026-12-23).** From the browser harness (`bun run dev`) in a headless browser, not from the
desktop app: the interface is the real one, the project and the conversation are samples. The harness has no
decoder, so the capture script answered its frame and filmstrip calls with real frames of three short clips. The
clips are cut and sped up from NASA's "4K Earth Views Extended Cut for Earth Day 2021"
(`jsc2021m000138`, images.nasa.gov). NASA's footage is free to use with NASA named as the source and no
endorsement implied, so **keep "Footage: NASA" beside the images**.

A shot of the desktop app with a real project may replace either file under the same name. Dark theme, no OS chrome,
the amber playhead visible, no file names or faces that are not yours to publish. An inspector shot (an effects
chain or keyframes) is still missing.

## `og.png` — the social-card image

`og.png` (1200×630) is the site's `og:image`, and it is **generated, not captured**:
[`../og-source.html`](../og-source.html) is the layout, rendered headless at exactly
that size. It lives one level up so the Pages build, which mounts *this* folder at
`static/img/`, does not publish it as a page.

```bash
google-chrome --headless=new --disable-gpu --hide-scrollbars \
  --screenshot=assets/img/og.png --window-size=1200,630 \
  --virtual-time-budget=6000 "file://$PWD/assets/og-source.html"
```

The budget matters: the page pulls Space Grotesk / Inter / JetBrains Mono from Google
Fonts, and a shorter one screenshots the fallback faces.
