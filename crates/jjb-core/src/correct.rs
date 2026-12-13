// SPDX-License-Identifier: GPL-3.0-only

//! Corrections by a small language model that runs on this computer:
//! what it may change, and the review the writer gives it.
//!
//! The model is only ever trusted to *propose*. Each line goes out alone;
//! the reply is compared with the line word by word, and a difference
//! becomes a [`Fix`] only if it is a correction of the same word (a
//! spelling, an inflection, a homophone), a small grammar word, or
//! punctuation. A synonym, a rephrasing, a lost "not" or a touched tag,
//! link or marker is thrown away. So "never changes your words" is a rule
//! of this module, not a request to the model.
//!
//! [`Review`] holds the corrections put into a note until the writer has
//! accepted or undone each one; [`Review::original`] is the note without
//! the ones still waiting, which is what goes to disk.
//!
//! Talking to the model is `assist.rs`.

use crate::markdown::{self, Kind};
use std::ops::Range;

/// One proposed change within a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// Byte range within the line.
    pub range: Range<usize>,
    pub after: String,
}

/// A correction sitting in the note, waiting for the writer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fix {
    /// Where the corrected text is, in bytes of the note body.
    pub range: Range<usize>,
    /// What the writer had there.
    pub before: String,
}

// ---------------------------------------------------------------- lines

/// The lines of `body` worth sending: `(line index, text)`. Code, tables,
/// comments, pictures and lines without a word of prose stay home.
#[must_use]
pub fn prose_lines(body: &str) -> Vec<(usize, &str)> {
    let mut fence = false;
    let mut out = Vec::new();
    for (i, line) in body.split('\n').enumerate() {
        let (_, after) = markdown::scan_line(line, fence);
        let code = fence || after;
        fence = after;
        let t = line.trim_start();
        if code
            || t.starts_with('|')
            || t.starts_with("<!--")
            || t.starts_with("![")
            || t.starts_with("```")
            || t.starts_with("~~~")
        {
            continue;
        }
        let off_limits = protected(line);
        let prose = tokens(line).iter().any(|t| {
            t.word
                && t.text(line).chars().filter(|c| c.is_alphabetic()).count() > 1
                && !off_limits.iter().any(|p| overlaps(p, &t.range))
        });
        if prose {
            out.push((i, line));
        }
    }
    out
}

/// Stretches of a line that are not prose and must come back untouched.
fn protected(line: &str) -> Vec<Range<usize>> {
    let (spans, _) = markdown::scan_line(line, false);
    let mut out: Vec<Range<usize>> = spans
        .into_iter()
        .filter(|s| {
            matches!(
                s.kind,
                Kind::Marker
                    | Kind::Code
                    | Kind::CodeBlock
                    | Kind::Tag
                    | Kind::Link
                    | Kind::LinkUrl
                    | Kind::ListMarker
                    | Kind::NumMarker
                    | Kind::TaskBox
                    | Kind::TaskDone
                    | Kind::QuoteMarker
            )
        })
        .map(|s| s.range)
        .collect();
    // Bare addresses, emails and file paths.
    let mut at = 0;
    for chunk in line.split_inclusive(char::is_whitespace) {
        let word = chunk.trim_end();
        if word.contains("://")
            || word.starts_with("www.")
            || word.contains('@')
            || word.starts_with('/')
        {
            out.push(at..at + word.len());
        }
        at += chunk.len();
    }
    out
}

fn overlaps(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

// --------------------------------------------------------------- tokens

#[derive(Debug, Clone)]
struct Token {
    range: Range<usize>,
    word: bool,
}

impl Token {
    fn text<'a>(&self, line: &'a str) -> &'a str {
        &line[self.range.clone()]
    }
}

fn is_apostrophe(c: char) -> bool {
    matches!(c, '\'' | '’')
}

/// Words (apostrophes inside them included) and single punctuation marks;
/// white space only separates.
fn tokens(line: &str) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::new();
    let mut chars = line.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        if c.is_whitespace() {
            continue;
        }
        let mut end = start + c.len_utf8();
        let word = c.is_alphanumeric();
        if word {
            while let Some(&(i, n)) = chars.peek() {
                let inner_apostrophe = is_apostrophe(n)
                    && line[i + n.len_utf8()..]
                        .chars()
                        .next()
                        .is_some_and(char::is_alphanumeric);
                if !(n.is_alphanumeric() || inner_apostrophe) {
                    break;
                }
                end = i + n.len_utf8();
                chars.next();
            }
        }
        out.push(Token {
            range: start..end,
            word,
        });
    }
    out
}

/// The differing stretches of two token lists, as index ranges in each.
fn hunks(a: &[&str], b: &[&str]) -> Vec<(Range<usize>, Range<usize>)> {
    let (n, m) = (a.len(), b.len());
    // Longest common subsequence, from the back.
    let mut len = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            len[i][j] = if a[i] == b[j] {
                len[i + 1][j + 1] + 1
            } else {
                len[i + 1][j].max(len[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < n || j < m {
        if i < n && j < m && a[i] == b[j] {
            i += 1;
            j += 1;
            continue;
        }
        let (i0, j0) = (i, j);
        while (i < n || j < m) && !(i < n && j < m && a[i] == b[j]) {
            if j >= m || (i < n && len[i + 1][j] >= len[i][j + 1]) {
                i += 1;
            } else {
                j += 1;
            }
        }
        out.push((i0..i, j0..j));
    }
    out
}

/// A word taken out here and one put in right beside it are one change
/// ("would of not" → "would not have"): half of it makes no sense alone.
fn joined(hunks: Vec<(Range<usize>, Range<usize>)>) -> Vec<(Range<usize>, Range<usize>)> {
    let mut out: Vec<(Range<usize>, Range<usize>)> = Vec::new();
    for (a, b) in hunks {
        if let Some((la, lb)) = out.last_mut()
            && a.start - la.end == 1
            && ((lb.is_empty() && a.is_empty()) || (la.is_empty() && b.is_empty()))
        {
            la.end = a.end;
            lb.end = b.end;
        } else {
            out.push((a, b));
        }
    }
    out
}

/// Longest line compared; beyond it the table above gets silly.
const MAX_TOKENS: usize = 1500;

/// The acceptable corrections in the model's `reply` to `line`, in order.
/// `known` says whether a word is in the dictionary.
#[must_use]
pub fn edits(line: &str, reply: &str, known: &dyn Fn(&str) -> bool) -> Vec<Edit> {
    let reply = reply.trim_matches(['\n', '\r', ' ']);
    if reply.contains('\n') || reply == line {
        return Vec::new();
    }
    let (ta, tb) = (tokens(line), tokens(reply));
    if ta.is_empty() || tb.is_empty() || ta.len().max(tb.len()) > MAX_TOKENS {
        return Vec::new();
    }
    let a: Vec<&str> = ta.iter().map(|t| t.text(line)).collect();
    let b: Vec<&str> = tb.iter().map(|t| t.text(reply)).collect();
    let off_limits = protected(line);
    let mut out: Vec<Edit> = Vec::new();
    for (mut ra, mut rb) in joined(hunks(&a, &b)) {
        let old: Vec<&Token> = ta[ra.clone()].iter().collect();
        let new: Vec<&Token> = tb[rb.clone()].iter().collect();
        if !allowed(&old, line, &new, reply, known) {
            continue;
        }
        // Something added or taken away has nothing of its own to underline
        // on one side: take the neighbouring word along.
        if ra.is_empty() || rb.is_empty() {
            if ra.start > 0 {
                ra.start -= 1;
                rb.start -= 1;
            } else if ra.end < ta.len() && rb.end < tb.len() {
                ra.end += 1;
                rb.end += 1;
            } else {
                continue;
            }
        }
        let range = ta[ra.start].range.start..ta[ra.end - 1].range.end;
        let after = reply[tb[rb.start].range.start..tb[rb.end - 1].range.end].to_owned();
        if off_limits.iter().any(|p| overlaps(p, &range)) || line[range.clone()] == after {
            continue;
        }
        // Two neighbours that now share a word stay one change, or none.
        if out.last().is_some_and(|l| l.range.end > range.start) {
            continue;
        }
        out.push(Edit { range, after });
    }
    out
}

// ---------------------------------------------------------------- guard

/// Grammar words a correction may add, drop or swap. Deliberately without
/// "not", "no", "or", "and", "but", "without", "never", "all", "can" and
/// the like: those carry the meaning.
const SMALL: &[&str] = &[
    "a", "an", "the", "of", "to", "in", "on", "at", "for", "from", "with", "by", "into", "is",
    "are", "was", "were", "be", "been", "being", "am", "has", "have", "had", "do", "does", "did",
    "as", "that", "which", "who", "whom", "than",
];

/// Words that are mistaken for one another, or are forms of one another
/// without looking alike. Compared without apostrophes, in lower case.
const FAMILIES: &[&[&str]] = &[
    &["there", "their", "theyre", "theirs"],
    &["your", "youre", "yours"],
    &["its", "it"],
    &["to", "too", "two"],
    &["then", "than"],
    &["where", "were", "was", "wear", "ware"],
    &["whos", "whose", "who", "whom"],
    &["threw", "through", "thru", "throw", "thrown"],
    &["affect", "effect", "affected", "effected"],
    &["accept", "except"],
    &["loose", "lose", "losing", "loosing"],
    &["passed", "past"],
    &["weather", "whether"],
    &["hear", "here"],
    &["know", "now", "no", "knew", "new", "known"],
    &["by", "buy", "bye", "bought"],
    &["break", "brake", "broke", "broken"],
    &["peace", "piece"],
    &["quiet", "quite"],
    &["right", "write", "wrote", "written"],
    &["brought", "bought", "bring"],
    &["dont", "doesnt", "didnt"],
    &["isnt", "arent", "aint", "wasnt", "werent"],
    &["hasnt", "havent", "hadnt"],
    &["i", "me", "my", "im", "ive"],
    &["he", "him", "his", "hes"],
    &["she", "her", "hers", "shes"],
    &["we", "us", "our"],
    &["they", "them"],
    &["this", "these"],
    &["that", "those", "thats"],
    &["go", "goes", "going", "went", "gone"],
    &["see", "sees", "saw", "seen"],
    &["eat", "ate", "eaten"],
    &["take", "took", "taken"],
    &["give", "gave", "given"],
    &["come", "came"],
    &["begin", "began", "begun"],
    &["drink", "drank", "drunk"],
    &["drive", "drove", "driven"],
    &["speak", "spoke", "spoken"],
    &["choose", "chose", "chosen"],
    &["get", "got", "gotten"],
    &["think", "thought"],
    &["teach", "taught"],
    &["catch", "caught"],
    &["buy", "bought"],
    &["run", "ran"],
    &["sit", "sat"],
    &["sing", "sang", "sung"],
    &["swim", "swam", "swum"],
    &["ring", "rang", "rung"],
    &["lie", "lay", "lain", "laid"],
    &["leave", "left"],
    &["feel", "felt"],
    &["find", "found"],
    &["hold", "held"],
    &["make", "made"],
    &["say", "said"],
    &["pay", "paid"],
    &["sell", "sold"],
    &["tell", "told"],
    &["stand", "stood"],
    &["man", "men"],
    &["woman", "women"],
    &["child", "children"],
    &["person", "people"],
    &["foot", "feet"],
    &["much", "many"],
    &["less", "fewer"],
    &["good", "well"],
    &["bad", "badly", "worse", "worst"],
];

/// Whether swapping `old` for `new` corrects the writing without changing
/// the words.
fn allowed(
    old: &[&Token],
    line: &str,
    new: &[&Token],
    reply: &str,
    known: &dyn Fn(&str) -> bool,
) -> bool {
    // Only ordinary punctuation may come or go; markdown may not.
    let marks_ok = |ts: &[&Token], s: &str| {
        ts.iter().filter(|t| !t.word).all(|t| {
            matches!(
                t.text(s),
                "." | ","
                    | ";"
                    | ":"
                    | "?"
                    | "!"
                    | "'"
                    | "’"
                    | "‘"
                    | "\""
                    | "“"
                    | "”"
                    | "-"
                    | "–"
                    | "—"
                    | "…"
                    | "("
                    | ")"
            )
        })
    };
    if !marks_ok(old, line) || !marks_ok(new, reply) {
        return false;
    }
    // "hehe.." trails off on purpose.
    if new.is_empty() && old.iter().all(|t| t.text(line) == ".") {
        return false;
    }
    let plain = |ts: &[&Token], s: &str| -> Vec<String> {
        ts.iter()
            .filter(|t| t.word)
            .map(|t| {
                t.text(s)
                    .chars()
                    .filter(|c| !is_apostrophe(*c))
                    .flat_map(char::to_lowercase)
                    .collect()
            })
            .collect()
    };
    let (old, new) = (plain(old, line), plain(new, reply));
    pairs_up(&old, &new, known)
}

/// Match the words of both sides in order: each pair the same word, the
/// leftovers small grammar words, or a word split or joined ("alot").
fn pairs_up(old: &[String], new: &[String], known: &dyn Fn(&str) -> bool) -> bool {
    match (old.split_first(), new.split_first()) {
        (None, None) => return true,
        (Some((o, os)), Some((n, ns))) => {
            if os.first().is_some_and(|o2| restyled(o, o2, n))
                || ns.first().is_some_and(|n2| restyled(n, n2, o))
            {
                return false;
            }
            if same_word(o, n, known) && pairs_up(os, ns, known) {
                return true;
            }
            // "their is" → "there's", "could of" → "could've", and back.
            if let Some((o2, rest)) = os.split_first()
                && contracts(o, o2, n, known)
                && pairs_up(rest, ns, known)
            {
                return true;
            }
            if let Some((n2, rest)) = ns.split_first()
                && contracts(n, n2, o, known)
                && pairs_up(os, rest, known)
            {
                return true;
            }
            // One word that should be two, or two that should be one.
            if let Some((n2, rest)) = ns.split_first()
                && *o == format!("{n}{n2}")
                && pairs_up(os, rest, known)
            {
                return true;
            }
            if let Some((o2, rest)) = os.split_first()
                && *n == format!("{o}{o2}")
                && pairs_up(rest, ns, known)
            {
                return true;
            }
        }
        _ => {}
    }
    // A word written twice ("the the") arrives here as one left over; only
    // small ones may go, which covers the doubles people type.
    let small = |w: &String| SMALL.contains(&w.as_str());
    old.split_first()
        .is_some_and(|(o, os)| small(o) && pairs_up(os, new, known))
        || new
            .split_first()
            .is_some_and(|(n, ns)| small(n) && pairs_up(old, ns, known))
}

/// What an ending after an apostrophe can stand for.
const CONTRACTIONS: &[(&str, &[&str])] = &[
    ("s", &["is", "has"]),
    ("re", &["are", "were"]),
    ("ve", &["have", "of"]),
    ("d", &["would", "had"]),
    ("ll", &["will"]),
    ("m", &["am"]),
];

/// `first second` and `short` say the same, and both are right.
fn restyled(first: &str, second: &str, short: &str) -> bool {
    second != "of"
        && CONTRACTIONS.iter().any(|(ending, words)| {
            words.contains(&second) && short.strip_suffix(ending) == Some(first)
        })
}

/// Whether `short` is `first` and `second` run together ("there", "is" and
/// "theres") with a mistake put right on the way. Shortening two words that
/// were fine is a matter of style, and not ours.
fn contracts(first: &str, second: &str, short: &str, known: &dyn Fn(&str) -> bool) -> bool {
    CONTRACTIONS.iter().any(|(ending, words)| {
        short.strip_suffix(ending).is_some_and(|stem| {
            words.contains(&second)
                && (second == "of" || stem != first)
                && same_word(first, stem, known)
        })
    })
}

fn same_word(old: &str, new: &str, known: &dyn Fn(&str) -> bool) -> bool {
    if old == new {
        return true;
    }
    // Numbers are facts.
    if old.chars().chain(new.chars()).any(|c| c.is_ascii_digit()) {
        return false;
    }
    if SMALL.contains(&old) && SMALL.contains(&new) {
        return true;
    }
    if FAMILIES
        .iter()
        .any(|f| f.contains(&old) && f.contains(&new))
    {
        return true;
    }
    if inflection(old, new) {
        return true;
    }
    let longest = old.chars().count().max(new.chars().count());
    let distance = distance(old, new);
    if known(old) {
        // A real word: only a near twin of a longish one ("advice" and
        // "advise"), else it is a different word.
        longest >= 5 && distance <= 1
    } else {
        // Not a word: a misspelling of something that looks like it.
        distance <= (longest / 2).clamp(1, 4) && distance < longest
    }
}

/// Two forms of one regular word: a shared stem and a grammatical ending.
fn inflection(a: &str, b: &str) -> bool {
    const ENDINGS: &[&str] = &[
        "", "s", "es", "ed", "d", "ing", "er", "r", "est", "ly", "y", "ies", "ied", "e", "en", "n",
    ];
    let stem: String = a
        .chars()
        .zip(b.chars())
        .take_while(|(x, y)| x == y)
        .map(|(x, _)| x)
        .collect();
    let (ea, eb) = (&a[stem.len()..], &b[stem.len()..]);
    // "stop" → "stopped": the doubled letter belongs to the ending.
    let undouble = |e: &str| -> String {
        match (e.chars().next(), stem.chars().last()) {
            (Some(x), Some(y)) if x == y => e[x.len_utf8()..].to_owned(),
            _ => e.to_owned(),
        }
    };
    let fits = |e: &str| ENDINGS.contains(&e) || ENDINGS.contains(&undouble(e).as_str());
    stem.chars().count() >= 3 && fits(ea) && fits(eb)
}

/// Edit distance where swapping two neighbours ("teh") counts as one.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let sub = d[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]);
            let mut best = sub.min(d[i - 1][j] + 1).min(d[i][j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = best;
        }
    }
    d[a.len()][b.len()]
}

// --------------------------------------------------------------- review

/// What the model found on one line, with the line as it was sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineEdits {
    pub line: usize,
    pub text: String,
    pub edits: Vec<Edit>,
}

/// Corrections in a note that the writer has not decided on yet.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Review {
    body: String,
    fixes: Vec<Fix>,
}

impl Review {
    /// Put the corrections into `body`. A line that has changed since it
    /// was sent is left alone.
    #[must_use]
    pub fn apply(body: &str, found: &[LineEdits]) -> Review {
        let mut review = Review::default();
        for (i, line) in body.split('\n').enumerate() {
            if i > 0 {
                review.body.push('\n');
            }
            let mut at = 0;
            if let Some(f) = found.iter().find(|f| f.line == i && f.text == line) {
                for e in &f.edits {
                    review.body.push_str(&line[at..e.range.start]);
                    let start = review.body.len();
                    review.body.push_str(&e.after);
                    review.fixes.push(Fix {
                        range: start..review.body.len(),
                        before: line[e.range.clone()].to_owned(),
                    });
                    at = e.range.end;
                }
            }
            review.body.push_str(&line[at..]);
        }
        review
    }

    /// The note with the corrections in it, as shown.
    #[must_use]
    pub fn body(&self) -> &str {
        &self.body
    }

    #[must_use]
    pub fn fixes(&self) -> &[Fix] {
        &self.fixes
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.fixes.is_empty()
    }

    /// The corrected text of `fix`.
    #[must_use]
    pub fn after(&self, fix: &Fix) -> &str {
        &self.body[fix.range.clone()]
    }

    /// The note as it stands without the corrections still waiting. This
    /// is what is saved: nothing reaches the file before it is accepted.
    #[must_use]
    pub fn original(&self) -> String {
        let mut out = String::with_capacity(self.body.len());
        let mut at = 0;
        for f in &self.fixes {
            out.push_str(&self.body[at..f.range.start]);
            out.push_str(&f.before);
            at = f.range.end;
        }
        out.push_str(&self.body[at..]);
        out
    }

    /// The correction stays; it is the writer's text now.
    pub fn accept(&mut self, i: usize) {
        if i < self.fixes.len() {
            self.fixes.remove(i);
        }
    }

    pub fn accept_all(&mut self) {
        self.fixes.clear();
    }

    /// Put back what the writer had.
    pub fn undo(&mut self, i: usize) {
        if i >= self.fixes.len() {
            return;
        }
        let f = self.fixes.remove(i);
        self.body.replace_range(f.range.clone(), &f.before);
        for later in &mut self.fixes[i..] {
            later.range = shift(&later.range, f.range.len(), f.before.len());
        }
    }

    pub fn undo_all(&mut self) {
        self.body = self.original();
        self.fixes.clear();
    }

    /// The note was edited while corrections wait: move them along with
    /// their text. One the writer typed into is theirs now, and is done.
    pub fn follow(&mut self, body: &str) {
        if body == self.body {
            return;
        }
        let (old, new) = (self.body.as_bytes(), body.as_bytes());
        let short = old.len().min(new.len());
        let head = (0..short).take_while(|&i| old[i] == new[i]).count();
        let tail = (0..short - head)
            .take_while(|&i| old[old.len() - 1 - i] == new[new.len() - 1 - i])
            .count();
        let old_end = old.len() - tail;
        let new_end = new.len() - tail;
        let before = std::mem::replace(&mut self.body, body.to_owned());
        self.fixes.retain_mut(|f| {
            if f.range.end <= head {
                return true;
            }
            if f.range.start >= old_end {
                f.range = shift(&f.range, old_end, new_end);
                return true;
            }
            // Inside the changed stretch. A moved picture or a rewritten
            // paragraph elsewhere can span untouched lines: if this one is
            // still there, once, word for word, so is its correction.
            let start = before[..f.range.start].rfind('\n').map_or(0, |i| i + 1);
            let end = before[f.range.end..]
                .find('\n')
                .map_or(before.len(), |i| f.range.end + i);
            let line = &before[start..end];
            let mut at = 0;
            let mut found = None;
            for l in body.split('\n') {
                if l == line && found.replace(at).is_some() {
                    return false;
                }
                at += l.len() + 1;
            }
            match found {
                Some(at) => {
                    f.range = at + f.range.start - start..at + f.range.end - start;
                    true
                }
                None => false,
            }
        });
        self.fixes.sort_by_key(|f| f.range.start);
    }

    /// Each waiting correction as `(line index, byte range in that line)`.
    #[must_use]
    pub fn places(&self) -> Vec<(usize, Range<usize>)> {
        self.fixes
            .iter()
            .map(|f| {
                let before = &self.body[..f.range.start];
                let start = before.rfind('\n').map_or(0, |i| i + 1);
                let line = before.matches('\n').count();
                (line, f.range.start - start..f.range.end - start)
            })
            .collect()
    }
}

/// Move `r` from after a stretch that was `old` long to one `new` long.
fn shift(r: &Range<usize>, old: usize, new: usize) -> Range<usize> {
    r.start - old + new..r.end - old + new
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORDS: &[&str] = &[
        "advice", "big", "car", "cat", "large", "house", "home", "happy", "glad", "bright", "boat",
        "said", "coat", "he", "she",
    ];

    fn run(line: &str, reply: &str) -> String {
        let found = edits(line, reply, &|w| WORDS.contains(&w));
        let r = Review::apply(
            line,
            &[LineEdits {
                line: 0,
                text: line.to_owned(),
                edits: found,
            }],
        );
        assert_eq!(r.original(), line, "the original is always recoverable");
        r.body().to_owned()
    }

    /// The reply is taken whole.
    fn takes(line: &str, reply: &str) {
        assert_eq!(run(line, reply), reply);
    }

    /// The reply is refused whole.
    fn refuses(line: &str, reply: &str) {
        assert_eq!(run(line, reply), line);
    }

    #[test]
    fn corrections_are_taken() {
        takes("I recieved teh package.", "I received the package.");
        takes("Their going with there dog", "They're going with their dog");
        takes(
            "She dont like it, its to bright.",
            "She doesn't like it, it's too bright.",
        );
        takes("I could of went", "I could have gone");
        takes("I could of gone", "I could've gone");
        takes("So their is this thing", "So there's this thing");
        takes("So their is this thing", "So there is this thing");
        takes("would of not been", "would not have been");
        takes("for a an refund", "for a refund");
        takes("me and Dave was late", "me and Dave were late");
        takes("we stoped alot", "we stopped a lot");
        takes("We walked threw town", "We walked through town");
        takes("hello there how are you", "Hello there, how are you?");
    }

    #[test]
    fn other_words_are_refused() {
        refuses("a big house", "a large house");
        refuses("I am happy", "I am glad");
        refuses("the cat", "the car");
        refuses("I am not going", "I am going");
        refuses("tea or coffee", "tea and coffee");
        refuses("paid 42 dollars", "paid 24 dollars");
        refuses("he said", "she said");
        refuses("Nice day", "Nice day, and I hope yours was lovely too");
        refuses("one line", "one line\nand another");
        refuses("so far, hehe..", "so far, hehe.");
        refuses("there is a thing", "there's a thing");
        refuses("I could have gone", "I could've gone");
        refuses("me and Dave went", "Dave and I went");
    }

    #[test]
    fn a_bad_change_does_not_cost_the_good_ones() {
        assert_eq!(
            run("I recieved a big box", "I received a large box"),
            "I received a big box"
        );
    }

    #[test]
    fn a_word_that_moves_is_one_change() {
        let found = edits("would of not been", "would not have been", &|_| true);
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn syntax_is_untouched() {
        refuses("see [[Shoping list]]", "see [[Shopping list]]");
        refuses("buy milk #grocerys", "buy milk #groceries");
        refuses("run `teh` now", "run `the` now");
        refuses("a **big** one", "a big one");
        refuses(
            "go to https://exmple.com/teh",
            "go to https://example.com/the",
        );
        takes("- [ ] buy brocolli #food", "- [ ] buy broccoli #food");
    }

    #[test]
    fn only_prose_is_sent() {
        let body = "# Titel\n\n```\ncode hre\n```\n| a | b |\n![x](y.png)\n#tag\ntext hre";
        let lines: Vec<usize> = prose_lines(body).into_iter().map(|(i, _)| i).collect();
        assert_eq!(lines, vec![0, 8]);
    }

    fn two() -> Review {
        let line = "teh café has recieved it";
        Review::apply(
            &format!("# T\n{line}\nend"),
            &[LineEdits {
                line: 1,
                text: line.to_owned(),
                edits: edits(line, "the café has received it", &|_| false),
            }],
        )
    }

    #[test]
    fn accept_and_undo() {
        let mut r = two();
        assert_eq!(r.body(), "# T\nthe café has received it\nend");
        assert_eq!(r.places(), vec![(1, 0..3), (1, 14..22)]);
        r.undo(0);
        assert_eq!(r.body(), "# T\nteh café has received it\nend");
        assert_eq!(r.after(&r.fixes()[0]), "received");
        r.accept(0);
        assert!(r.is_empty());
        assert_eq!(r.original(), "# T\nteh café has received it\nend");
        let mut r = two();
        r.undo_all();
        assert_eq!(r.body(), "# T\nteh café has recieved it\nend");
    }

    #[test]
    fn typing_carries_the_marks_along() {
        let mut r = two();
        // Above, between and below.
        r.follow("# Title\nthe café has received it\nend");
        r.follow("# Title\nthe old café has received it\nend");
        r.follow("# Title\nthe old café has received it\nend!");
        assert_eq!(r.fixes().len(), 2);
        assert_eq!(r.original(), "# Title\nteh old café has recieved it\nend!");
        // Into a corrected word: that one is settled.
        r.follow("# Title\nthe old café has receiXved it\nend!");
        assert_eq!(r.fixes().len(), 1);
        assert_eq!(r.original(), "# Title\nteh old café has receiXved it\nend!");
        // Undoing the whole thing leaves nothing to review.
        let mut r = two();
        r.follow("# T\nteh café has recieved it\nend");
        assert!(r.is_empty());
    }

    #[test]
    fn a_moved_line_keeps_its_marks() {
        let mut r = two();
        r.follow("the café has received it\n# T\nend");
        assert_eq!(r.original(), "teh café has recieved it\n# T\nend");
    }

    #[test]
    fn a_line_edited_meanwhile_is_left_alone() {
        let r = Review::apply(
            "teh end",
            &[LineEdits {
                line: 0,
                text: "teh start".to_owned(),
                edits: vec![Edit {
                    range: 0..3,
                    after: "the".to_owned(),
                }],
            }],
        );
        assert!(r.is_empty());
        assert_eq!(r.body(), "teh end");
    }
}
