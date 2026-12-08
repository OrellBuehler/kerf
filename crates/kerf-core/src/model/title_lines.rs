//! A plain title's lines: where its text breaks, what is drawn on each line, and where each baseline sits.
//!
//! `drawtext` draws one line per filter, and so does Kerf. One `drawtext` given a text with a line feed lays
//! its lines out per build (the pitch is the font's line height on 6.1 and 9.0 and the ink height of the
//! tallest glyph run on 4.4, `text_align` is an unknown option there), so a title of several lines is a chain
//! of single-line `drawtext`s whose baselines Kerf places itself, from the font's pixel size alone: the same
//! pitch on every FFmpeg, in the export, the still, the preview and the compositor.
//!
//! A title with a box (`bg`) stays one line, as it always was: the box hugs the ink of each `drawtext` it
//! belongs to, and a chain of them leaves ragged plates that overlap or gap by the canvas' size (its padding is
//! a fixed 12 px). A break in the text of a boxed title is a space, as before ([`title_draws`]).
//!
//! The same numbers are mirrored by `frontend/src/lib/title-lines.ts`, which replays a corpus written from here.

use super::TextOverlay;
use crate::error::{Error, Result};

/// Most lines a title draws. More are refused where a title is edited and folded into the last line where
/// one is read (a hand-edited project), so a graph never holds more than this many `drawtext`s for a title.
pub const MAX_TITLE_LINES: usize = 8;

/// The distance between two baselines, in font sizes (rounded to whole pixels at the font's pixel size).
pub const LINE_PITCH_EM: f64 = 1.2;

/// How far below the middle of a line's slot its baseline sits, in font sizes: about half the height of a
/// capital, so the lines read as centred on the title's position.
pub const LINE_BASELINE_EM: f64 = 0.35;

/// Which line of a title of several a [`TitleDraw`] or a plan's text is: `index` of `count` slots (blank lines
/// in the middle count, and draw nothing).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TextLine {
    pub index: u32,
    pub count: u32,
}

/// A line break: LF, CR (CRLF is one break), U+2028 or U+2029.
pub fn is_line_break(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// Whether `text` has a line break in it.
pub fn has_line_break(text: &str) -> bool {
    text.contains(is_line_break)
}

/// The lines of a title as written, each as `drawtext` draws it (control characters other than the tab are
/// dropped), with the blank lines at either end gone: a stray final Enter moves nothing. A blank line between
/// two others stays, for it holds its place. There may be more than [`MAX_TITLE_LINES`].
pub fn split_title_lines(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                lines.push(std::mem::take(&mut line));
            }
            '\n' | '\u{2028}' | '\u{2029}' => lines.push(std::mem::take(&mut line)),
            c if c.is_control() && c != '\t' => {}
            c => line.push(c),
        }
    }
    lines.push(line);
    let blank = |l: &String| l.chars().all(char::is_whitespace);
    while lines.last().is_some_and(blank) {
        lines.pop();
    }
    let lead = lines.iter().take_while(|l| blank(l)).count();
    lines.drain(..lead);
    lines
}

/// [`split_title_lines`] held to [`MAX_TITLE_LINES`]: what is over joins the last line with a space.
pub fn title_lines(text: &str) -> Vec<String> {
    let mut lines = split_title_lines(text);
    if lines.len() > MAX_TITLE_LINES {
        let tail = lines.split_off(MAX_TITLE_LINES - 1);
        lines.push(
            tail.iter()
                .map(|l| l.trim())
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" "),
        );
    }
    lines
}

/// What `drawtext` is asked to draw for a title's text: its text, and its slot when the title is several lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitleDraw {
    pub text: String,
    pub line: Option<TextLine>,
}

/// What a title's text is drawn as: one [`TitleDraw`] with no slot, or one per non-blank line of two or more.
///
/// A text with no line break, and a `boxed` title whatever it holds, is drawn as it always was, one line whose
/// breaks (if any) are the spaces `drawtext` makes of them; the text is passed on unchanged. A title that
/// is one line once its blank edges are gone draws that line.
pub fn title_draws(text: &str, boxed: bool) -> Vec<TitleDraw> {
    let whole = || {
        vec![TitleDraw {
            text: text.to_string(),
            line: None,
        }]
    };
    if boxed || !has_line_break(text) {
        return whole();
    }
    let lines = title_lines(text);
    match lines.len() {
        0 => whole(),
        1 => vec![TitleDraw {
            text: lines.into_iter().next().unwrap_or_default(),
            line: None,
        }],
        n => lines
            .into_iter()
            .enumerate()
            .filter(|(_, l)| !l.chars().all(char::is_whitespace))
            .map(|(i, text)| TitleDraw {
                text,
                line: Some(TextLine {
                    index: i as u32,
                    count: n as u32,
                }),
            })
            .collect(),
    }
}

/// The pixel size of the font a title is drawn in on a frame `frame_h` high: `drawtext`'s `fontsize`.
pub fn text_px(frame_h: f64, size: f64) -> f64 {
    (frame_h * size).round().max(1.0)
}

/// The distance between two baselines of a title in a font of `px` pixels.
pub fn line_pitch(px: f64) -> f64 {
    (px * LINE_PITCH_EM).round().max(1.0)
}

/// How many pixels below the title's position (`pos_y` of the frame) the baseline of `line` sits, in a font of
/// `px` pixels: the block of `count` slots is centred on the position, and a baseline is [`LINE_BASELINE_EM`]
/// below the middle of its slot. To the quarter pixel, the finest `drawtext` draws at, so that the number
/// prints short and every route that evaluates it gets the same one.
pub fn line_offset(line: TextLine, px: f64) -> f64 {
    let (i, n) = (f64::from(line.index), f64::from(line.count));
    let offset = (2.0 * i - (n - 1.0)) * line_pitch(px) / 2.0 + LINE_BASELINE_EM * px;
    (offset * 4.0).round() / 4.0
}

impl TextOverlay {
    /// Whether the overlay is drawn with a box: it has one, and in a colour FFmpeg reads (else the box is left
    /// out, as `drawtext` is never given an unreadable one).
    pub fn draws_box(&self) -> bool {
        self.bg.as_deref().is_some_and(crate::engine::valid_color)
    }

    /// What an edit may leave a title's text as: at most [`MAX_TITLE_LINES`] lines, and one line when the title
    /// has a box (a box behind several lines is not drawn: the box stays one line, the others are drawn as one).
    pub fn check_lines(&self) -> Result<()> {
        let lines = split_title_lines(&self.text).len();
        if lines > MAX_TITLE_LINES {
            return Err(Error::InvalidArgument(format!(
                "a title has at most {MAX_TITLE_LINES} lines; this one has {lines}"
            )));
        }
        if lines > 1 && self.draws_box() {
            return Err(Error::InvalidArgument(
                "a title with a box is one line: clear its box (bg) to put the text on several lines".to_string(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(s: &str) -> Vec<String> {
        title_lines(s)
    }

    #[test]
    fn every_kind_of_break_is_one_break_and_crlf_is_not_two() {
        for text in ["a\nb", "a\rb", "a\r\nb", "a\u{2028}b", "a\u{2029}b"] {
            assert_eq!(lines(text), ["a", "b"], "{text:?}");
        }
        assert_eq!(lines("a\n\r\nb"), ["a", "", "b"], "a CRLF after an LF is a second break");
        assert_eq!(lines("a\r\rb"), ["a", "", "b"]);
    }

    #[test]
    fn controls_but_the_tab_are_dropped_and_the_blank_edges_go() {
        assert_eq!(lines("\n\n  Name\u{7}\n\tRole \n \n"), ["  Name", "\tRole "]);
        assert_eq!(lines("\u{85}a\u{b}b"), ["ab"], "NEL and VT are controls, not breaks");
        assert!(lines("").is_empty());
        assert!(lines(" \n \t\n").is_empty());
    }

    #[test]
    fn a_blank_line_between_two_holds_its_place() {
        assert_eq!(lines("a\n\nb"), ["a", "", "b"]);
        let draws = title_draws("a\n \nb", false);
        let slots: Vec<_> = draws.iter().map(|d| d.line.map(|l| (l.index, l.count))).collect();
        assert_eq!(slots, [Some((0, 3)), Some((2, 3))]);
    }

    #[test]
    fn what_is_over_the_cap_joins_the_last_line_and_nothing_is_lost() {
        let text = (1..=11).map(|i| format!("w{i}")).collect::<Vec<_>>().join("\n");
        assert_eq!(split_title_lines(&text).len(), 11);
        let held = title_lines(&text);
        assert_eq!(held.len(), MAX_TITLE_LINES);
        assert_eq!(held[MAX_TITLE_LINES - 1], "w8 w9 w10 w11");
        assert_eq!(held[0], "w1");
    }

    #[test]
    fn a_text_without_a_break_and_a_boxed_title_are_drawn_whole_as_before() {
        for text in ["Hello", "  padded  ", "", "50% off: it's", "tab\there"] {
            assert_eq!(
                title_draws(text, false),
                [TitleDraw {
                    text: text.to_string(),
                    line: None
                }]
            );
        }
        for text in ["Name\nRole", "a\r\nb", "x\u{2028}y"] {
            assert_eq!(
                title_draws(text, true),
                [TitleDraw {
                    text: text.to_string(),
                    line: None
                }],
                "a box keeps the text for drawtext to flatten"
            );
        }
    }

    #[test]
    fn a_title_that_is_one_line_once_its_edges_are_gone_draws_that_line() {
        assert_eq!(
            title_draws("Name\n", false),
            [TitleDraw {
                text: "Name".to_string(),
                line: None
            }]
        );
        assert_eq!(
            title_draws("\n\nName", false),
            [TitleDraw {
                text: "Name".to_string(),
                line: None
            }]
        );
        assert_eq!(
            title_draws("\n \n", false)[0].line,
            None,
            "nothing but breaks is the text as it was"
        );
    }

    #[test]
    fn two_or_more_lines_are_a_slot_each() {
        let draws = title_draws("Name\nRole\nCompany", false);
        let got: Vec<_> = draws.iter().map(|d| (d.text.as_str(), d.line.unwrap())).collect();
        let slot = |index| TextLine { index, count: 3 };
        assert_eq!(got, [("Name", slot(0)), ("Role", slot(1)), ("Company", slot(2))]);
    }

    #[test]
    fn the_pitch_and_the_baselines_are_the_numbers_the_page_replays() {
        // px 65 (1080p at 6 %): pitch 78, the lines of two on either side of the position.
        assert_eq!(line_pitch(65.0), 78.0);
        let at = |index, count, px| line_offset(TextLine { index, count }, px);
        assert_eq!(at(0, 2, 65.0), -16.25);
        assert_eq!(at(1, 2, 65.0), 61.75);
        assert_eq!(at(1, 3, 65.0), 22.75);
        // px 48: 57.6 pitch rounds to 58, and 0.35 of 48 is 16.8, which is 16.75 at a quarter pixel.
        assert_eq!(line_pitch(48.0), 58.0);
        assert_eq!(at(0, 2, 48.0), -12.25);
        assert_eq!(at(1, 2, 48.0), 45.75);
        // The lines of any count are evenly spaced by the pitch and centred on the position (plus the baseline offset).
        for n in 1..=MAX_TITLE_LINES as u32 {
            for px in [1.0, 13.0, 22.0, 43.0, 65.0, 97.0, 300.0] {
                let p = line_pitch(px);
                let offsets: Vec<f64> = (0..n).map(|i| at(i, n, px)).collect();
                for w in offsets.windows(2) {
                    assert!((w[1] - w[0] - p).abs() <= 0.25, "n {n} px {px}: {offsets:?}");
                }
                let middle = offsets.iter().sum::<f64>() / f64::from(n);
                assert!((middle - LINE_BASELINE_EM * px).abs() <= 0.25, "n {n} px {px}: {middle}");
            }
        }
        assert_eq!(text_px(1080.0, 0.06), 65.0);
        assert_eq!(text_px(10.0, 0.001), 1.0, "a font is at least a pixel");
    }

    #[test]
    fn a_title_with_a_box_is_one_line_and_none_has_more_than_the_cap() {
        let mut o = TextOverlay::new("Name\nRole", 0.0, 1.0);
        assert!(o.check_lines().is_ok());
        o.bg = Some("black@0.5".into());
        let why = o.check_lines().unwrap_err().to_string();
        assert!(why.contains("a title with a box is one line"), "{why}");
        o.bg = Some("not a colour".into());
        assert!(o.check_lines().is_ok(), "a box FFmpeg cannot read is not drawn");
        o.bg = None;
        o.text = ["x"; MAX_TITLE_LINES + 1].join("\n");
        let why = o.check_lines().unwrap_err().to_string();
        assert!(why.contains("at most 8 lines"), "{why}");
        o.text = ["x"; MAX_TITLE_LINES].join("\n") + "\n\n";
        assert!(o.check_lines().is_ok(), "the blank edges are not lines");
    }

    const CORPUS_PATH: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../frontend/src/lib/fixtures/title-lines-corpus.json"
    );

    /// Texts, what each draws as (with a box and without), what an edit may leave it as, and the baselines of
    /// every count at several font sizes: for the frontend's port (`title-lines.ts`, replayed by
    /// `title-lines-corpus.test.ts`).
    fn corpus() -> serde_json::Value {
        let texts = [
            "",
            "Hello",
            "Name\nRole",
            "Name\nRole\n",
            "\n\nName\nRole\n \n",
            "A\nB\n\nD",
            "A\n \nB",
            "a\r\nb",
            "a\rb",
            "a\n\r\nb",
            "a\r\rb",
            "x\u{2028}y\u{2029}z",
            "\n \t\n",
            "tab\there\nx",
            "ctl\u{7}\nab\u{85}cd\u{b}",
            "1\n2\n3\n4\n5\n6\n7\n8",
            "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n\n11",
            "w1\n\nw2\n\nw3\n\nw4\n\nw5\n\nw6",
            "50% off\nit's \"quoted\"",
            "\u{65e5}\u{672c}\u{8a9e}\n\u{fc}n\u{ef}",
            // Blank by Rust's `char::is_whitespace`, which the page's `WHITE` set must be: NBSP, ideographic space and the
            // rest of Unicode's `White_Space`...
            "a\n\u{a0}\nb",
            "a\n\u{3000}\nb",
            "\u{a0}\u{3000}\nx\n\u{2007}\u{202f}\u{205f}\u{1680}",
            "x\u{85}\ny\u{2000}\u{200a}",
            // ...and what looks blank and is not: a zero-width no-break space or space is a line that draws nothing visible.
            "a\n\u{feff}\nb",
            "\u{feff}\nx",
            "\u{200b}\nx\n\u{180e}",
            // The fold of more than eight lines trims each tail line with the same set.
            "1\u{a0}\n\u{3000}2\n3\n4\n5\n6\n7\n8\n\u{a0}9\u{3000}\n\u{feff}10\n\u{2003}",
        ];
        let line = |l: Option<TextLine>| match l {
            Some(l) => serde_json::json!({ "index": l.index, "count": l.count }),
            None => serde_json::Value::Null,
        };
        let drawn = |text: &str, boxed: bool| -> Vec<serde_json::Value> {
            (title_draws(text, boxed).into_iter())
                .map(|d| serde_json::json!({ "text": d.text, "line": line(d.line) }))
                .collect()
        };
        let checked = |text: &str, bg: Option<&str>| {
            let mut o = TextOverlay::new(text, 0.0, 1.0);
            o.bg = bg.map(String::from);
            match o.check_lines() {
                Ok(()) => serde_json::json!({ "ok": true }),
                Err(Error::InvalidArgument(why)) => serde_json::json!({ "err": why }),
                Err(e) => serde_json::json!({ "err": e.to_string() }),
            }
        };
        let texts: Vec<serde_json::Value> = texts
            .iter()
            .map(|text| {
                serde_json::json!({
                    "text": text,
                    "split": split_title_lines(text),
                    "held": title_lines(text),
                    "plain": drawn(text, false),
                    "boxed": drawn(text, true),
                    "check": checked(text, None),
                    "check_boxed": checked(text, Some("black@0.5")),
                    "check_unreadable_box": checked(text, Some("not a colour")),
                })
            })
            .collect();
        let mut baselines = Vec::new();
        for px in [1.0, 7.0, 13.0, 22.0, 48.0, 65.0, 97.0, 300.0] {
            for count in 1..=MAX_TITLE_LINES as u32 {
                let offsets: Vec<f64> = (0..count).map(|index| line_offset(TextLine { index, count }, px)).collect();
                baselines.push(serde_json::json!({ "px": px, "count": count, "pitch": line_pitch(px), "offsets": offsets }));
            }
        }
        let sizes: Vec<serde_json::Value> = [(1080.0, 0.06), (720.0, 0.05), (10.0, 0.001), (2160.0, 0.2), (1920.0, 0.035)]
            .into_iter()
            .map(|(frame_h, size)| serde_json::json!({ "frame_h": frame_h, "size": size, "px": text_px(frame_h, size) }))
            .collect();
        // Whether a `bg` is a box: only a colour the engine reads is. A title of several lines with one it cannot read is
        // still several lines.
        let boxes: Vec<serde_json::Value> = [
            "",
            "black",
            "black@0.5",
            "#112233",
            "0x00ff00@0.25",
            "bad:colour",
            "not a colour",
            "black@2",
            "black@",
            "#12345",
            "Black",
            " black",
            "red,blue",
        ]
        .into_iter()
        .map(|bg| {
            let mut o = TextOverlay::new("Name\nRole", 0.0, 1.0);
            o.bg = Some(bg.to_string());
            let check = match o.check_lines() {
                Ok(()) => serde_json::json!({ "ok": true }),
                Err(Error::InvalidArgument(why)) => serde_json::json!({ "err": why }),
                Err(e) => serde_json::json!({ "err": e.to_string() }),
            };
            serde_json::json!({
                "bg": bg,
                "draws_box": o.draws_box(),
                "draws": drawn(&o.text, o.draws_box()),
                "check": check,
            })
        })
        .collect();
        serde_json::json!({
            "about": "Written by kerf-core (model/title_lines.rs); replayed by title-lines-corpus.test.ts. Regenerate: KERF_BLESS_CORPUS=1 cargo test -p kerf-core --no-default-features -- title_lines_corpus",
            "max_lines": MAX_TITLE_LINES,
            "boxes": boxes,
            "texts": texts,
            "baselines": baselines,
            "sizes": sizes,
        })
    }

    #[test]
    fn title_lines_corpus_is_what_this_engine_writes() {
        let fresh = format!("{}\n", serde_json::to_string(&corpus()).expect("serializes"));
        if std::env::var_os("KERF_BLESS_CORPUS").is_some() {
            std::fs::write(CORPUS_PATH, &fresh).expect("writes the corpus");
            return;
        }
        let on_disk = std::fs::read_to_string(CORPUS_PATH)
            .expect("frontend/src/lib/fixtures/title-lines-corpus.json — generate it with KERF_BLESS_CORPUS=1")
            .replace("\r\n", "\n");
        assert!(
            on_disk == fresh,
            "the title lines corpus is stale: regenerate with KERF_BLESS_CORPUS=1 cargo test -p kerf-core \
             --no-default-features -- title_lines_corpus, then run `bun test` — the replay says what title-lines.ts has to follow"
        );
    }
}
