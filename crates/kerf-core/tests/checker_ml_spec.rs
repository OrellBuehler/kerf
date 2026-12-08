//! `checker/ml/spec`: the numbers and the splitting of a multi-line plain title, held to the spec as it is written down (pitch
//! `round(1.2 * px)`, `px = round(frame_h * size)`, a baseline `(2i - (n - 1)) * pitch / 2 + 0.35 * px` below the position to the
//! quarter pixel, blank middle lines keep their slot, at most 8 lines, a box keeps one line) and not as `title_lines.rs` computes it:
//! each model here is written in whole-number arithmetic or as a differently shaped splitter, so a constant or a rounding changed on
//! both sides of the parity harness (the graph and the compositor read the same function) is still caught. Pure; no FFmpeg.

use kerf_core::{
    has_line_break, line_offset, line_pitch, split_title_lines, text_px, title_draws, title_lines, TextLine, MAX_TITLE_LINES,
};

#[test]
fn the_pitch_is_one_point_two_px_rounded_to_a_whole_pixel() {
    // round(1.2 * px) = floor((12 * px + 5) / 10): 1.2 * px has a fraction of whole fifths, so there is no tie to break.
    for px in 1..=2000u32 {
        let want = f64::from((12 * px + 5) / 10);
        assert_eq!(line_pitch(f64::from(px)), want, "px {px}");
    }
    assert_eq!(line_pitch(0.0), 1.0, "a pitch is never less than a pixel");
}

#[test]
fn a_baseline_is_the_blocks_slot_plus_035_px_to_the_quarter_pixel() {
    // offset * 4 = 2 * (2i - (n - 1)) * pitch + 1.4 * px, and 1.4 * px = 7 * px / 5 has fifths for a fraction: the nearest whole
    // number is (7 * px + 2) / 5, and the first term is whole already.
    for px in 1..=600i64 {
        let pitch = (12 * px + 5) / 10;
        for n in 2..=8i64 {
            for i in 0..n {
                let quarters = 2 * (2 * i - (n - 1)) * pitch + (7 * px + 2) / 5;
                let want = quarters as f64 / 4.0;
                let got = line_offset(
                    TextLine {
                        index: i as u32,
                        count: n as u32,
                    },
                    px as f64,
                );
                assert_eq!(got, want, "line {i} of {n} at {px} px");
            }
        }
    }
}

#[test]
fn the_block_is_centred_on_the_position() {
    // The slots are symmetric about the position: line i and line n-1-i are the same distance either side of 0.35 px.
    for px in [9.0, 16.0, 23.0, 40.0, 97.0] {
        for n in 2..=8u32 {
            for i in 0..n {
                let a = line_offset(TextLine { index: i, count: n }, px) - 0.35 * px;
                let b = line_offset(
                    TextLine {
                        index: n - 1 - i,
                        count: n,
                    },
                    px,
                ) - 0.35 * px;
                assert!((a + b).abs() <= 0.5, "px {px}: {a} + {b}");
            }
        }
    }
}

#[test]
fn a_font_is_the_frame_height_times_the_size_rounded_half_away_from_zero_and_at_least_one_pixel() {
    // Exact ties (the products are exact binary fractions): 22.5 -> 23, 67.5 -> 68, 7.5 -> 8, 2.5 -> 3.
    for (h, size, px) in [
        (360.0, 0.0625, 23.0),
        (720.0, 0.03125, 23.0),
        (1080.0, 0.0625, 68.0),
        (480.0, 1.0 / 64.0, 8.0),
        (480.0, 3.0 / 64.0, 23.0),
        (640.0, 1.0 / 256.0, 3.0),
        (640.0, 3.0 / 256.0, 8.0),
        (640.0, 5.0 / 256.0, 13.0),
        (640.0, 9.0 / 256.0, 23.0),
        (360.0, 0.06, 22.0),
        (360.0, 0.0611, 22.0),
        (360.0, 0.0612, 22.0),
        (360.0, 0.0625 + 1e-9, 23.0),
        (360.0, 0.0625 - 1e-9, 22.0),
        (360.0, 0.0, 1.0),
        (360.0, 0.001, 1.0),
        (2.0, 0.2, 1.0),
    ] {
        assert_eq!(text_px(h, size), px, "{h} x {size}");
    }
}

fn draws(text: &str, boxed: bool) -> Vec<(String, Option<(u32, u32)>)> {
    title_draws(text, boxed)
        .into_iter()
        .map(|d| (d.text, d.line.map(|l| (l.index, l.count))))
        .collect()
}

fn one(text: &str) -> (String, Option<(u32, u32)>) {
    (text.to_string(), None)
}

fn at(text: &str, i: u32, n: u32) -> (String, Option<(u32, u32)>) {
    (text.to_string(), Some((i, n)))
}

#[test]
fn the_slots_of_a_title_are_what_the_spec_says() {
    // Two to eight lines, in order.
    assert_eq!(draws("a\nb", false), [at("a", 0, 2), at("b", 1, 2)]);
    let eight = "1\n2\n3\n4\n5\n6\n7\n8";
    let want: Vec<_> = (0..8u32).map(|i| at(&(i + 1).to_string(), i, 8)).collect();
    assert_eq!(draws(eight, false), want);
    // A blank line in the middle holds its place and draws nothing, however it is blank.
    for blank in ["", " ", "\t", "  \t ", "\u{a0}", "\u{3000}", "\u{2003}", "\u{7}", "\u{b}"] {
        assert_eq!(
            draws(&format!("a\n{blank}\nb"), false),
            [at("a", 0, 3), at("b", 2, 3)],
            "blank {blank:?}"
        );
    }
    assert_eq!(
        draws("a\n\n\nb", false),
        [at("a", 0, 4), at("b", 3, 4)],
        "two blank lines are two slots"
    );
    // Blank lines at the ends move nothing and count for nothing.
    assert_eq!(draws("\n\n a\nb \n \n\n", false), [at(" a", 0, 2), at("b ", 1, 2)]);
    // Every kind of break, CRLF as one and a LF after a CR as another.
    assert_eq!(draws("a\rb", false), [at("a", 0, 2), at("b", 1, 2)]);
    assert_eq!(draws("a\r\nb", false), [at("a", 0, 2), at("b", 1, 2)]);
    assert_eq!(draws("a\n\rb", false), [at("a", 0, 3), at("b", 2, 3)]);
    assert_eq!(draws("a\r\n\r\nb", false), [at("a", 0, 3), at("b", 2, 3)]);
    assert_eq!(
        draws("a\u{2028}b\u{2029}c", false),
        [at("a", 0, 3), at("b", 1, 3), at("c", 2, 3)]
    );
    // A control character other than the tab is no part of a line; a tab is.
    assert_eq!(draws("a\u{7}b\nc\u{1b}", false), [at("ab", 0, 2), at("c", 1, 2)]);
    assert_eq!(draws("a\tb\nc", false), [at("a\tb", 0, 2), at("c", 1, 2)]);
}

#[test]
fn a_title_that_is_one_line_is_drawn_whole_and_with_no_slot() {
    for text in ["", "Hello", "  padded  ", "50% off: it's", "tab\there", "a b"] {
        assert_eq!(draws(text, false), [one(text)], "{text:?}");
    }
    // One line once the blank ends are gone: that line, with no slot (it is centred as a title always was).
    assert_eq!(draws("Solo\n", false), [one("Solo")]);
    assert_eq!(draws("\n\n  Solo  \n \n", false), [one("  Solo  ")]);
    // Nothing but blanks is what it was typed as: one whole text with no slot, for the plan and the graph to draw as nothing.
    assert_eq!(draws("\n \n", false), [one("\n \n")]);
}

#[test]
fn a_title_with_a_box_is_one_line_whatever_it_holds() {
    for text in [
        "Name\nRole",
        "a\r\nb\u{2028}c",
        "\n\nx\n\ny\n",
        "1\n2\n3\n4\n5\n6\n7\n8\n9\n10",
    ] {
        assert_eq!(draws(text, true), [one(text)], "{text:?}");
    }
}

#[test]
fn what_is_over_eight_lines_is_folded_into_the_eighth() {
    for n in 9..=30usize {
        let text = (1..=n).map(|i| format!("w{i}")).collect::<Vec<_>>().join("\n");
        let got = draws(&text, false);
        assert_eq!(got.len(), MAX_TITLE_LINES, "{n} lines");
        let tail = (MAX_TITLE_LINES..=n).map(|i| format!("w{i}")).collect::<Vec<_>>().join(" ");
        assert_eq!(got[MAX_TITLE_LINES - 1], at(&tail, 7, 8), "{n} lines");
        for (i, (t, slot)) in got.iter().take(MAX_TITLE_LINES - 1).enumerate() {
            assert_eq!((t.as_str(), *slot), (format!("w{}", i + 1).as_str(), Some((i as u32, 8))));
        }
    }
    // Blank lines in what folds are dropped (the space joins words), spaces round a folded line are trimmed.
    let text = "a\nb\nc\nd\ne\nf\ng\n h \n\n  \n i\n";
    assert_eq!(draws(text, false)[7], at("h i", 7, 8));
    // The 8th line itself blank (a blank slot at the cap) keeps its slot: eight slots, the seventh drawn and the last the fold.
    let text = "a\nb\nc\nd\ne\nf\n\ng\nh";
    let got = draws(text, false);
    assert_eq!(got.len(), 7, "{got:?}");
    assert_eq!(got[6], at("g h", 7, 8), "{got:?}");
    assert_eq!(got[5], at("f", 5, 8), "{got:?}");
}

/// The splitter, written the other way round: normalise every break to a line feed, split, keep what `drawtext` keeps of each line,
/// drop the blank ends, fold the tail.
fn reference(text: &str, boxed: bool) -> Vec<(String, Option<(u32, u32)>)> {
    let breaks = |c: char| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}');
    if boxed || !text.contains(breaks) {
        return vec![(text.to_string(), None)];
    }
    let flat = text.replace("\r\n", "\n").replace(['\r', '\u{2028}', '\u{2029}'], "\n");
    let mut lines: Vec<String> = flat
        .split('\n')
        .map(|l| l.chars().filter(|c| !c.is_control() || *c == '\t').collect())
        .collect();
    let blank = |l: &str| l.chars().all(char::is_whitespace);
    while lines.last().is_some_and(|l| blank(l)) {
        lines.pop();
    }
    let lead = lines.iter().take_while(|l| blank(l)).count();
    lines.drain(..lead);
    if lines.len() > 8 {
        let folded = lines[7..]
            .iter()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        lines.truncate(7);
        lines.push(folded);
    }
    match lines.len() {
        0 => vec![(text.to_string(), None)],
        1 => vec![(lines.remove(0), None)],
        n => lines
            .into_iter()
            .enumerate()
            .filter(|(_, l)| !blank(l))
            .map(|(i, l)| (l, Some((i as u32, n as u32))))
            .collect(),
    }
}

#[test]
fn the_splitter_agrees_with_a_second_one_over_a_large_random_corpus() {
    // xorshift: deterministic, no dependency.
    let mut s = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s
    };
    let alphabet: Vec<char> = vec![
        'a', 'b', 'W', ' ', ' ', '\t', '\n', '\n', '\n', '\r', '\u{2028}', '\u{2029}', '\u{a0}', '\u{3000}', '\u{7}', '\u{85}',
        '\u{b}', '\u{200b}', 'é', '%', '\\', '\'',
    ];
    for round in 0..30_000 {
        let len = (next() % 40) as usize;
        let text: String = (0..len)
            .map(|_| alphabet[(next() % alphabet.len() as u64) as usize])
            .collect();
        for boxed in [false, true] {
            assert_eq!(
                draws(&text, boxed),
                reference(&text, boxed),
                "round {round}: {text:?} boxed {boxed}"
            );
        }
        // The invariants of the whole: at most eight draws, in order, no slot out of its count, no blank line drawn.
        let got = draws(&text, false);
        assert!(got.len() <= MAX_TITLE_LINES, "{text:?}");
        let mut last = None;
        for (t, slot) in &got {
            if let Some((i, n)) = slot {
                assert!(*n >= 2 && *n as usize <= MAX_TITLE_LINES && i < n, "{text:?}: {got:?}");
                assert!(last.is_none_or(|l| *i > l), "{text:?}: slots out of order {got:?}");
                last = Some(*i);
                assert!(!t.chars().all(char::is_whitespace), "{text:?}: a blank line is drawn");
                assert!(
                    !t.contains(['\n', '\r', '\u{2028}', '\u{2029}']),
                    "{text:?}: a break inside a line"
                );
            }
        }
        // The same split through the other entry points.
        if has_line_break(&text) {
            let lines = title_lines(&text);
            assert!(lines.len() <= MAX_TITLE_LINES);
            assert!(split_title_lines(&text).len() >= lines.len());
        }
    }
}
