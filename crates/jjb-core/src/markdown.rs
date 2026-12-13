// SPDX-License-Identifier: GPL-3.0-only

//! Line-oriented markdown scanner.
//!
//! The raw markdown stays the source of truth; this only decides what each
//! byte range of a line *is*: bold text, a tag, a link, or a syntax marker
//! the editor may ghost. Colours and fonts belong to the shell (the COSMIC
//! app's `markdown::style_for`, the web editor's CSS); the same scanner is
//! compiled to WASM for the browser-side editor, so its output must stay
//! plain data.

use serde::{Deserialize, Serialize};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Syntax that is not content: `**`, `#`, `[[`, fences, rules.
    Marker,
    Bold,
    Italic,
    BoldItalic,
    Code,
    CodeBlock,
    Heading,
    Tag,
    /// Wiki-link target or markdown link label.
    Link,
    /// A URL / image reference: shown ghosted.
    LinkUrl,
    ListMarker,
    /// A numbered-list marker (`1. `, `2) `): stays visible, unlike the
    /// dash that turns into a drawn dot.
    NumMarker,
    Quote,
    /// Text of a completed task.
    Done,
    Strike,
    /// `==highlighted==` text: drawn over a highlighter band.
    Mark,
    /// An unticked task box `[ ] ` (with its trailing space).
    TaskBox,
    /// A ticked task box `[x] ` (with its trailing space).
    TaskDone,
    /// The `> ` that opens a quote line.
    QuoteMarker,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub range: Range<usize>,
    pub kind: Kind,
}

/// Scan one line. `in_fence` is whether the line starts inside a ``` block;
/// the returned bool is the state for the next line.
pub fn scan_line(line: &str, in_fence: bool) -> (Vec<Span>, bool) {
    let trimmed = line.trim_start();
    let indent = line.len() - trimmed.len();
    if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
        return (
            vec![Span {
                range: 0..line.len(),
                kind: Kind::Marker,
            }],
            !in_fence,
        );
    }
    if in_fence {
        return (
            vec![Span {
                range: 0..line.len(),
                kind: Kind::CodeBlock,
            }],
            true,
        );
    }
    let t = trimmed.trim_end();
    if t.len() >= 3
        && (t.bytes().all(|b| b == b'-')
            || t.bytes().all(|b| b == b'*')
            || t.bytes().all(|b| b == b'_'))
    {
        return (
            vec![Span {
                range: 0..line.len(),
                kind: Kind::Marker,
            }],
            false,
        );
    }

    let mut spans = Vec::new();
    let mut pos = indent;
    let mut base: Option<Kind> = None;
    let bytes = line.as_bytes();

    // Heading: 1-6 hashes then a space.
    let hashes = bytes[pos..].iter().take_while(|&&b| b == b'#').count();
    if (1..=6).contains(&hashes) && bytes.get(pos + hashes) == Some(&b' ') {
        spans.push(Span {
            range: pos..pos + hashes + 1,
            kind: Kind::Marker,
        });
        pos += hashes + 1;
        base = Some(Kind::Heading);
    } else if bytes.get(pos) == Some(&b'>') {
        let end = if bytes.get(pos + 1) == Some(&b' ') {
            pos + 2
        } else {
            pos + 1
        };
        spans.push(Span {
            range: pos..end,
            kind: Kind::QuoteMarker,
        });
        pos = end;
        base = Some(Kind::Quote);
    } else if matches!(bytes.get(pos), Some(b'-' | b'*' | b'+'))
        && bytes.get(pos + 1) == Some(&b' ')
    {
        spans.push(Span {
            range: pos..pos + 2,
            kind: Kind::ListMarker,
        });
        pos += 2;
        // Task box: `[ ]` open, `[x]` / `[✓]` / `[🦆]` … done. The span
        // keeps its trailing space so a drawn box leaves a gap.
        if let Some((len, done)) = task_box(&line[pos..]) {
            spans.push(Span {
                range: pos..pos + len,
                kind: if done { Kind::TaskDone } else { Kind::TaskBox },
            });
            pos += len;
            if done {
                base = Some(Kind::Done);
            }
        }
    } else {
        let digits = bytes[pos..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if digits > 0
            && matches!(bytes.get(pos + digits), Some(b'.' | b')'))
            && bytes.get(pos + digits + 1) == Some(&b' ')
        {
            spans.push(Span {
                range: pos..pos + digits + 2,
                kind: Kind::NumMarker,
            });
            pos += digits + 2;
        }
    }

    scan_inline(line, pos, base, &mut spans);
    (spans, false)
}

fn scan_inline(line: &str, start: usize, base: Option<Kind>, spans: &mut Vec<Span>) {
    let bytes = line.as_bytes();
    let n = bytes.len();
    let mut i = start;
    let mut gap_start = start;

    let push =
        |spans: &mut Vec<Span>, gap_start: &mut usize, from: usize, to: usize, kind: Kind| {
            if let Some(base) = base
                && from > *gap_start
            {
                spans.push(Span {
                    range: *gap_start..from,
                    kind: base,
                });
            }
            if to > from {
                spans.push(Span {
                    range: from..to,
                    kind,
                });
            }
            *gap_start = to;
        };

    while i < n {
        let b = bytes[i];
        match b {
            b'`' => {
                if let Some(rel) = line[i + 1..].find('`') {
                    let j = i + 1 + rel;
                    push(spans, &mut gap_start, i, i + 1, Kind::Marker);
                    push(spans, &mut gap_start, i + 1, j, Kind::Code);
                    push(spans, &mut gap_start, j, j + 1, Kind::Marker);
                    i = j + 1;
                    continue;
                }
                i += 1;
            }
            b'*' | b'_' | b'~' | b'=' => {
                let run = bytes[i..].iter().take_while(|&&c| c == b).count().min(3);
                // Strike and mark come only as doubles: `~~s~~`, `==m==`.
                let run = if b == b'~' || b == b'=' {
                    if run >= 2 { 2 } else { 0 }
                } else {
                    run
                };
                let after = i + run;
                let flanking = run > 0 && after < n && !bytes[after].is_ascii_whitespace();
                if flanking {
                    let delim = &line[i..after];
                    if let Some(rel) = find_closing(line, after, delim) {
                        let k = after + rel;
                        let kind = match (b, run) {
                            (b'~', _) => Kind::Strike,
                            (b'=', _) => Kind::Mark,
                            (_, 1) => Kind::Italic,
                            (_, 2) => Kind::Bold,
                            _ => Kind::BoldItalic,
                        };
                        push(spans, &mut gap_start, i, after, Kind::Marker);
                        push(spans, &mut gap_start, after, k, kind);
                        push(spans, &mut gap_start, k, k + run, Kind::Marker);
                        i = k + run;
                        continue;
                    }
                }
                i += run.max(1);
            }
            b'!' if bytes.get(i + 1) == Some(&b'[') => {
                if let Some(mut end) = link_end(line, i + 1) {
                    // Trailing `{frame=… size=…}` attributes belong to the image.
                    if bytes.get(end) == Some(&b'{')
                        && let Some(close) = line[end..].find('}')
                    {
                        end = end + close + 1;
                    }
                    push(spans, &mut gap_start, i, end, Kind::LinkUrl);
                    i = end;
                    continue;
                }
                i += 1;
            }
            b'[' if bytes.get(i + 1) == Some(&b'[') => {
                if let Some(rel) = line[i + 2..].find("]]") {
                    let j = i + 2 + rel;
                    push(spans, &mut gap_start, i, i + 2, Kind::Marker);
                    push(spans, &mut gap_start, i + 2, j, Kind::Link);
                    push(spans, &mut gap_start, j, j + 2, Kind::Marker);
                    i = j + 2;
                    continue;
                }
                i += 1;
            }
            b'[' => {
                if let Some(close) = line[i + 1..].find(']').map(|r| r + i + 1)
                    && bytes.get(close + 1) == Some(&b'(')
                    && let Some(end) = address_end(&line[close + 2..]).map(|r| r + close + 2)
                {
                    push(spans, &mut gap_start, i, i + 1, Kind::Marker);
                    push(spans, &mut gap_start, i + 1, close, Kind::Link);
                    push(spans, &mut gap_start, close, close + 2, Kind::Marker);
                    push(spans, &mut gap_start, close + 2, end, Kind::LinkUrl);
                    push(spans, &mut gap_start, end, end + 1, Kind::Marker);
                    i = end + 1;
                    continue;
                }
                i += 1;
            }
            b'#' => {
                let boundary = i == start
                    || bytes[i - 1].is_ascii_whitespace()
                    || matches!(bytes[i - 1], b'(' | b'[' | b'{' | b',' | b';');
                if boundary {
                    let tag_len: usize = line[i + 1..]
                        .chars()
                        .take_while(|&c| c.is_alphanumeric() || matches!(c, '_' | '-' | '/'))
                        .map(char::len_utf8)
                        .sum();
                    let tag = &line[i + 1..i + 1 + tag_len];
                    if tag.chars().any(char::is_alphabetic) {
                        push(spans, &mut gap_start, i, i + 1 + tag_len, Kind::Tag);
                        i += 1 + tag_len;
                        continue;
                    }
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    if let Some(base) = base
        && n > gap_start
    {
        spans.push(Span {
            range: gap_start..n,
            kind: base,
        });
    }
}

/// Find `delim` at or after `from`, where the char before it is not whitespace.
fn find_closing(line: &str, from: usize, delim: &str) -> Option<usize> {
    let mut search = from;
    while let Some(rel) = line[search..].find(delim) {
        let k = search + rel;
        let prev_ws = line[..k]
            .chars()
            .next_back()
            .is_some_and(char::is_whitespace);
        if k > from && !prev_ws {
            return Some(k - from);
        }
        search = k + delim.len();
    }
    None
}

/// For `[label](target)` with `line[start] == '['`, the byte index just past `)`.
fn link_end(line: &str, start: usize) -> Option<usize> {
    let close = line[start..].find(']')? + start;
    if line.as_bytes().get(close + 1) != Some(&b'(') {
        return None;
    }
    let end = address_end(&line[close + 2..])? + close + 2;
    Some(end + 1)
}

// ---------- line markers ----------

/// A task box at the start of `s`: `[ ]` is open, `[` + anything else + `]`
/// is done (`x` by convention; the app lets the user pick ✓, 🦆, …).
/// Returns the byte length of the box including one trailing space when
/// present, and whether it is done. The box must end the line or be
/// followed by a space.
pub fn task_box(s: &str) -> Option<(usize, bool)> {
    let rest = s.strip_prefix('[')?;
    let close = rest.find(']')?;
    let inner = &rest[..close];
    if inner.is_empty() || inner.len() > 12 || (inner != " " && inner.contains(' ')) {
        return None;
    }
    let after = &rest[close + 1..];
    let len = if after.starts_with(' ') {
        close + 3
    } else if after.is_empty() {
        close + 2
    } else {
        return None;
    };
    Some((len, inner != " "))
}

/// Length of a list marker (`- `, `* `, `+ `) at the start of `s`.
pub fn list_marker(s: &str) -> Option<usize> {
    (s.starts_with("- ") || s.starts_with("* ") || s.starts_with("+ ")).then_some(2)
}

/// Length of a numbered marker (`1. `, `12) `) at the start of `s`, with
/// its number.
pub fn numbered_marker(s: &str) -> Option<(usize, u32)> {
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || digits > 9 {
        return None;
    }
    let rest = &s[digits..];
    if !(rest.starts_with(". ") || rest.starts_with(") ")) {
        return None;
    }
    Some((digits + 2, s[..digits].parse().ok()?))
}

// ---------- the highlighter pen ----------

/// The rendered `==marks==` on a line, markers included.
fn marks(line: &str) -> Vec<Range<usize>> {
    scan_line(line, false)
        .0
        .into_iter()
        .filter(|s| s.kind == Kind::Mark)
        .map(|s| s.range.start - 2..s.range.end + 2)
        .collect()
}

/// `start..end` without the whitespace at either end; `None` when nothing
/// is left. Markers only render hugging their text, so they must not wrap
/// a space.
pub fn trim_range(line: &str, start: usize, end: usize) -> Option<Range<usize>> {
    let chosen = line.get(start..end)?;
    let a = start + (chosen.len() - chosen.trim_start().len());
    let b = a + chosen.trim().len();
    (a < b).then_some(a..b)
}

/// The mark `start..end` lies wholly inside, if any: sweeping over
/// highlighted text rubs it out.
pub fn mark_around(line: &str, start: usize, end: usize) -> Option<Range<usize>> {
    // A bare caret (`start == end`) asks about the mark it sits in.
    let r = trim_range(line, start, end).or((start == end).then_some(start..end))?;
    marks(line)
        .into_iter()
        .find(|m| m.start <= r.start && r.end <= m.end)
}

/// Take the markers off the mark at `mark` (as `mark_around` found it).
/// Returns the new line and where the freed text now sits.
pub fn unmark(line: &str, mark: Range<usize>) -> (String, Range<usize>) {
    let inner = &line[mark.start + 2..mark.end - 2];
    let out = format!("{}{inner}{}", &line[..mark.start], &line[mark.end..]);
    (out, mark.start..mark.start + inner.len())
}

/// Highlight `start..end`: one clean `==…==` pair, whatever was there.
/// Marks the range overlaps or touches are merged into it and any stray
/// `==` inside is dropped, so markers never nest or pile up. Returns the
/// new line and where the marked text sits, or `None` when there is
/// nothing to mark.
pub fn mark(line: &str, start: usize, end: usize) -> Option<(String, Range<usize>)> {
    let Range {
        start: mut lo,
        end: mut hi,
    } = trim_range(line, start, end)?;
    // A mark a space away counts as touching: the band should run on.
    let near_lo = line[..lo].trim_end().len();
    let near_hi = hi + (line[hi..].len() - line[hi..].trim_start().len());
    for m in marks(line) {
        if m.start <= near_hi && m.end >= near_lo {
            lo = lo.min(m.start);
            hi = hi.max(m.end);
        }
    }
    // A loose `==` right against the range would turn ours into `====`.
    while line[..lo].ends_with("==") {
        lo -= 2;
    }
    while line[hi..].starts_with("==") {
        hi += 2;
    }
    // Old markers may have hugged spaces the new pair must not: those
    // stay in the line, outside it.
    let freed = line[lo..hi].replace("==", "");
    let inner = freed.trim();
    if inner.is_empty() {
        return None;
    }
    let pad_l = &freed[..freed.len() - freed.trim_start().len()];
    let pad_r = &freed[freed.trim_end().len()..];
    let head = format!("{}{pad_l}==", &line[..lo]);
    let out = format!("{head}{inner}=={pad_r}{}", &line[hi..]);
    Some((out, head.len()..head.len() + inner.len()))
}

/// A swept range pulled out to whole words, the way a highlighter pen is
/// used: the start always reaches back to its word's first letter (the
/// button tends to land a little into the sweep), the end goes to
/// whichever edge of its word is nearer.
pub fn snap_to_words(line: &str, start: usize, end: usize) -> Range<usize> {
    let is_word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '\'' | '’');
    let back = |mut i: usize| {
        while let Some(c) = line[..i].chars().next_back().filter(|c| is_word(*c)) {
            i -= c.len_utf8();
        }
        i
    };
    let forward = |mut i: usize| {
        while let Some(c) = line[i..].chars().next().filter(|c| is_word(*c)) {
            i += c.len_utf8();
        }
        i
    };
    let a = back(start);
    let (ws, we) = (back(end), forward(end));
    let b = if end - ws >= we - end || ws <= a {
        we
    } else {
        ws
    };
    a..b
}

/// Where a link's address ends: the `)` closing it, given the text after
/// the `(`. The address may hold pairs of its own, as in
/// `photo-(edited).jpg`; when they do not pair up, the first `)` ends it.
pub fn address_end(after: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (i, b) in after.bytes().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' if depth == 0 => return Some(i),
            b')' => depth -= 1,
            _ => {}
        }
    }
    after.find(')')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(line: &str) -> Vec<(&str, Kind)> {
        let (spans, _) = scan_line(line, false);
        spans
            .iter()
            .map(|s| (&line[s.range.clone()], s.kind))
            .collect()
    }

    #[test]
    fn heading_with_inline() {
        assert_eq!(
            kinds("## Big **bold** day"),
            vec![
                ("## ", Kind::Marker),
                ("Big ", Kind::Heading),
                ("**", Kind::Marker),
                ("bold", Kind::Bold),
                ("**", Kind::Marker),
                (" day", Kind::Heading),
            ]
        );
    }

    #[test]
    fn emphasis_code_tags_links() {
        assert_eq!(
            kinds("a *b* `c` #tag [[Note|x]] [l](u) ~~s~~ x*y"),
            vec![
                ("*", Kind::Marker),
                ("b", Kind::Italic),
                ("*", Kind::Marker),
                ("`", Kind::Marker),
                ("c", Kind::Code),
                ("`", Kind::Marker),
                ("#tag", Kind::Tag),
                ("[[", Kind::Marker),
                ("Note|x", Kind::Link),
                ("]]", Kind::Marker),
                ("[", Kind::Marker),
                ("l", Kind::Link),
                ("](", Kind::Marker),
                ("u", Kind::LinkUrl),
                (")", Kind::Marker),
                ("~~", Kind::Marker),
                ("s", Kind::Strike),
                ("~~", Kind::Marker),
            ]
        );
    }

    #[test]
    fn image_lines_ghost_their_attributes() {
        assert_eq!(
            kinds("![alt](assets/a.png){frame=tint size=l} after"),
            vec![("![alt](assets/a.png){frame=tint size=l}", Kind::LinkUrl)]
        );
        let edited = "![a (b)](assets/a-(edited).jpg){frame=plain}";
        assert_eq!(kinds(edited), vec![(edited, Kind::LinkUrl)]);
    }

    #[test]
    fn unmatched_markers_are_literal() {
        assert_eq!(kinds("2 * 3 and a_b and **open"), vec![]);
        assert_eq!(kinds("not#tag #123"), vec![]);
    }

    #[test]
    fn highlight_marks() {
        assert_eq!(
            kinds("a ==marked run== b"),
            vec![
                ("==", Kind::Marker),
                ("marked run", Kind::Mark),
                ("==", Kind::Marker),
            ]
        );
        // A lone `=` or a spaced pair is plain text.
        assert_eq!(kinds("a = b == c"), vec![]);
    }

    #[test]
    fn lists_tasks_quotes_rules_fences() {
        assert_eq!(
            kinds("- [x] done ✓"),
            vec![
                ("- ", Kind::ListMarker),
                ("[x] ", Kind::TaskDone),
                ("done ✓", Kind::Done)
            ]
        );
        assert_eq!(kinds("3. third"), vec![("3. ", Kind::NumMarker)]);
        assert_eq!(
            kinds("> quoted"),
            vec![("> ", Kind::QuoteMarker), ("quoted", Kind::Quote)]
        );
        assert_eq!(kinds("---"), vec![("---", Kind::Marker)]);
        let (_, fence) = scan_line("```rust", false);
        assert!(fence);
        let (spans, still) = scan_line("let x = 1; **not bold**", true);
        assert_eq!(spans[0].kind, Kind::CodeBlock);
        assert!(still);
    }

    #[test]
    fn unicode_is_safe() {
        // Ranges must land on char boundaries.
        for line in [
            "héllo **wörld** #tägs",
            "日本語 *強調* [[リンク]]",
            "— ünïcödé —",
        ] {
            let (spans, _) = scan_line(line, false);
            for s in spans {
                assert!(line.is_char_boundary(s.range.start) && line.is_char_boundary(s.range.end));
            }
        }
    }
    #[test]
    fn marking_wraps_trims_and_merges() {
        // Spaces stay outside the markers, or the mark would not render.
        assert_eq!(
            mark("• A drop down calendar", 3, 24).unwrap().0,
            "• ==A drop down calendar=="
        );
        assert_eq!(mark("a  b", 1, 3), None);
        // Over an existing mark and beyond: one pair, not nested ones.
        let (line, at) = mark("oh yeah that's fi==xed!==", 2, 25).unwrap();
        assert_eq!(line, "oh ==yeah that's fixed!==");
        assert_eq!(&line[at], "yeah that's fixed!");
        // Touching marks join up; hidden markers at the seam don't pile up.
        assert_eq!(mark("==one== two", 7, 11).unwrap().0, "==one two==");
        assert_eq!(mark("one ==two==", 0, 4).unwrap().0, "==one two==");
        // A line an older build mangled heals on the next sweep.
        assert_eq!(
            mark("oh== yeah that's fi==xed!====", 0, 29).unwrap().0,
            "==oh yeah that's fixed!=="
        );
        // Every result renders as a single mark.
        for l in ["==one two==", "oh ==yeah that's fixed!=="] {
            assert_eq!(marks(l).len(), 1, "{l}");
        }
    }

    #[test]
    fn sweeping_inside_a_mark_rubs_it_out() {
        let line = "a ==marked run== b";
        let m = mark_around(line, 6, 10).unwrap();
        assert_eq!(m, 2..16);
        let (out, at) = unmark(line, m);
        assert_eq!(out, "a marked run b");
        assert_eq!(&out[at], "marked run");
        // The hidden markers may come along in the selection.
        assert_eq!(mark_around(line, 2, 16), Some(2..16));
        assert_eq!(mark_around(line, 0, 10), None);
    }

    #[test]
    fn sweeps_snap_to_whole_words() {
        let l = "• Dock repositioning up, down, side";
        let at = |s: &str| l.find(s).unwrap();
        // Landed mid-word: back to the word's start.
        let r = snap_to_words(l, at("ioning"), at(", side"));
        assert_eq!(&l[r], "repositioning up, down");
        // The end goes to the nearer edge of its word.
        let r = snap_to_words(l, at("Dock"), at("ositioning"));
        assert_eq!(&l[r], "Dock ");
        let r = snap_to_words(l, at("Dock"), at("ning"));
        assert_eq!(&l[r], "Dock repositioning");
        // A sweep inside one word takes the word.
        let r = snap_to_words(l, at("posit"), at("sitioning"));
        assert_eq!(&l[r], "repositioning");
        // Markers are not word characters: snapping stops at them.
        let m = "a ==bcd== e";
        assert_eq!(snap_to_words(m, 5, 6), 4..7);
    }
}
