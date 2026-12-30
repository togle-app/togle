//! Strict layout ported from `vtlab/strict.py`.
//! It may add line breaks, remove EMPTY space, and resize rules and borders.
//! It never drops, moves, or changes a glyph. Anything it cannot prove keeps
//! the exact same characters stays as the program drew it (wider than the
//! screen if needed, for sideways scrolling).

use super::Part;
use crate::{Cell, Frame, Rgb};
use std::collections::{BTreeMap, BTreeSet};
use togle_session::{CellStyle, ColorSource, TerminalMarks};
use unicode_width::UnicodeWidthChar;

const H_CHARS: &str = "─━═╌╍┄┅┈┉▔▁";
const BV_CHARS: &str = "│┃║├┤┌┐└┘╭╮╰╯┬┴┼┏┓┗┛┣┫┳┻╋╔╗╚╝╠╣╦╩╬";
const SIDE_CHARS: &str = "│┃║";
const BAR_CHARS: &str = "▎▌▍▏";

fn is_h(ch: &str) -> bool {
    ch.chars().count() == 1 && H_CHARS.contains(ch)
}

fn is_bv(ch: &str) -> bool {
    ch.chars().count() == 1 && BV_CHARS.contains(ch)
}

fn is_side(ch: &str) -> bool {
    ch.chars().count() == 1 && SIDE_CHARS.contains(ch)
}

fn is_bar(ch: &str) -> bool {
    ch.chars().count() == 1 && BAR_CHARS.contains(ch)
}

fn is_char_h(ch: char) -> bool {
    H_CHARS.contains(ch)
}

fn is_char_bv(ch: char) -> bool {
    BV_CHARS.contains(ch)
}

fn is_wide_str(s: &str) -> bool {
    s.chars().next().is_some_and(|ch| ch.width() == Some(2))
}

#[derive(Clone, Debug)]
struct TCell {
    cell: Cell,
    origin: Option<(u16, u16)>,
    is_cursor: bool,
    /// Isolated inverse or non-default-background blank cell (program-drawn cursor).
    is_painted_mark: bool,
}

impl TCell {
    fn plain_space(bg: Rgb) -> Self {
        Self {
            cell: Cell {
                text: String::new(),
                style: CellStyle::default(),
                foreground: Rgb::default(),
                background: bg,
                selected: false,
            },
            origin: None,
            is_cursor: false,
            is_painted_mark: false,
        }
    }

    fn painted_space(like: &TCell, bg: Rgb) -> Self {
        if has_paint(like, bg) {
            Self {
                cell: Cell {
                    text: String::new(),
                    style: CellStyle {
                        flags: like.cell.style.flags & CellStyle::INVERSE,
                        foreground: if like.cell.style.has(CellStyle::INVERSE) {
                            like.cell.style.foreground
                        } else {
                            ColorSource::Default
                        },
                        background: like.cell.style.background,
                    },
                    foreground: if like.cell.style.has(CellStyle::INVERSE) {
                        like.cell.foreground
                    } else {
                        Rgb::default()
                    },
                    background: like.cell.background,
                    selected: false,
                },
                origin: None,
                is_cursor: false,
                is_painted_mark: false,
            }
        } else {
            Self::plain_space(bg)
        }
    }

    fn indent_space(like: Option<&TCell>, bg: Rgb) -> Self {
        if let Some(like) = like
            && !like.cell.style.has(CellStyle::INVERSE)
            && (like.cell.style.background != ColorSource::Default || like.cell.background != bg)
        {
            Self::painted_space(like, bg)
        } else {
            Self::plain_space(bg)
        }
    }
}

/// One output row paired with whether it soft-wraps into the following row.
#[derive(Clone, Debug)]
struct OutRow {
    cells: Vec<TCell>,
    content_len: usize,
    wraps: bool,
    joined_with_space: bool,
}

impl OutRow {
    fn plain(cells: Vec<TCell>) -> Self {
        let content_len = cells.len();
        Self {
            cells,
            content_len,
            wraps: false,
            joined_with_space: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PaintKey {
    bg_source: ColorSource,
    bg_rgb: Rgb,
    inverse: bool,
    inv_fg_source: ColorSource,
    inv_fg_rgb: Rgb,
}

fn paint_key(c: &TCell, default_bg: Rgb) -> PaintKey {
    let inverse = c.cell.style.has(CellStyle::INVERSE);
    let bg_source = c.cell.style.background;
    let bg_rgb = if bg_source != ColorSource::Default {
        c.cell.background
    } else if c.cell.background != default_bg {
        c.cell.background
    } else {
        Rgb(0, 0, 0)
    };
    let (inv_fg_source, inv_fg_rgb) = if inverse {
        (c.cell.style.foreground, c.cell.foreground)
    } else {
        (ColorSource::Default, Rgb(0, 0, 0))
    };
    PaintKey {
        bg_source,
        bg_rgb,
        inverse,
        inv_fg_source,
        inv_fg_rgb,
    }
}

fn has_paint(c: &TCell, default_bg: Rgb) -> bool {
    let inverse = c.cell.style.has(CellStyle::INVERSE);
    inverse
        || c.cell.style.background != ColorSource::Default
        || c.cell.background != default_bg
        || c.cell.selected
}

fn is_wide_at(r: &[TCell], i: usize) -> bool {
    is_wide_str(&r[i].cell.text)
}

fn is_empty(r: &[TCell], i: usize) -> bool {
    let text = r[i].cell.text.as_str();
    let blank_text = text.trim().is_empty();
    let trailing_wide = i > 0 && is_wide_at(r, i - 1) && text.is_empty();
    blank_text && !trailing_wide && !r[i].is_cursor && !r[i].is_painted_mark && !r[i].cell.selected
}

/// Used width counting non-empty text, cursor, selection, or isolated styled cells.
fn used(r: &[TCell]) -> usize {
    (0..r.len())
        .rev()
        .find(|&i| !is_empty(r, i))
        .map_or(0, |i| i + 1)
}

fn first(r: &[TCell]) -> usize {
    (0..r.len()).find(|&i| !is_empty(r, i)).unwrap_or(0)
}

fn filled(r: &[TCell], default_bg: Rgb) -> usize {
    (0..r.len())
        .rev()
        .find(|&i| has_paint(&r[i], default_bg))
        .map_or(0, |i| i + 1)
}

fn row_text(r: &[TCell], a: usize, b: usize) -> String {
    let end = b.min(r.len());
    let mut out = String::new();
    for i in a..end {
        if i > 0 && is_wide_at(r, i - 1) && r[i].cell.text.is_empty() {
            continue;
        }
        if r[i].cell.text.is_empty() {
            out.push(' ');
        } else {
            out.push_str(&r[i].cell.text);
        }
    }
    out
}

fn lines_of(rows: &[Vec<TCell>]) -> Vec<String> {
    rows.iter()
        .map(|r| {
            let mut s = String::new();
            for c in r {
                if c.cell.text.is_empty() {
                    s.push(' ');
                } else {
                    s.push_str(&c.cell.text);
                }
            }
            s.trim_end().to_owned()
        })
        .collect()
}

fn gaps(r: &[TCell]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = first(r);
    let n = used(r);
    while i < n {
        if is_empty(r, i) {
            let mut j = i;
            while j < n && is_empty(r, j) {
                j += 1;
            }
            out.push((i, j));
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

fn units(cs: &[TCell]) -> Vec<&[TCell]> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        let k = if is_wide_str(&cs[i].cell.text)
            && i + 1 < cs.len()
            && cs[i + 1].cell.text.is_empty()
        {
            2
        } else {
            1
        };
        out.push(&cs[i..i + k]);
        i += k;
    }
    out
}

fn is_sp_unit(u: &[TCell]) -> bool {
    u.len() == 1
        && u[0].cell.text.trim().is_empty()
        && !u[0].is_cursor
        && !u[0].is_painted_mark
        && !u[0].cell.selected
}

fn wrap(cs: &[TCell], width: usize, a: usize, hang: usize, bg: Rgb) -> Vec<(Vec<TCell>, bool)> {
    let mut us = units(cs);
    let mut rows = Vec::new();
    let mut ind = a;
    loop {
        let cap = width.saturating_sub(ind).max(4);
        let mut n = 0usize;
        let mut k = 0usize;
        while k < us.len() && n + us[k].len() <= cap {
            n += us[k].len();
            k += 1;
        }
        if k == us.len() {
            let ind_cell = TCell::indent_space(us.first().and_then(|u| u.first()), bg);
            let mut row = Vec::with_capacity(ind + n);
            row.resize_with(ind, || ind_cell.clone());
            for u in us {
                row.extend_from_slice(u);
            }
            rows.push((row, false));
            return rows;
        }
        let cut = if is_sp_unit(us[k]) {
            k
        } else {
            (1..=k)
                .rev()
                .find(|&j| is_sp_unit(us[j - 1]) || us[j - 1].len() == 2 || us[j].len() == 2)
                .unwrap_or(k)
        };
        let mut row_us = us[..cut].to_vec();
        let mut trimmed_sp: Option<Vec<TCell>> = None;
        let mut had_break_space = false;
        while row_us.last().is_some_and(|u| is_sp_unit(u)) {
            if let Some(sp) = row_us.pop() {
                trimmed_sp = Some(sp.to_vec());
                had_break_space = true;
            }
        }
        let actual_cut = if row_us.is_empty() {
            trimmed_sp = None;
            had_break_space = false;
            row_us = us[..k].to_vec();
            k
        } else {
            cut
        };
        let ind_cell = TCell::indent_space(row_us.first().and_then(|u| u.first()), bg);
        let mut row = Vec::new();
        row.resize_with(ind, || ind_cell.clone());
        for u in row_us {
            row.extend_from_slice(u);
        }
        us.drain(..actual_cut);
        let mut drained_sp: Option<Vec<TCell>> = None;
        while us.first().is_some_and(|u| is_sp_unit(u)) {
            let sp = us.remove(0);
            if trimmed_sp.is_none() && drained_sp.is_none() {
                drained_sp = Some(sp.to_vec());
            }
            had_break_space = true;
        }
        let first_sp = trimmed_sp.or(drained_sp);
        let jws = if let Some(sp) = first_sp {
            if row.len() + sp.len() <= width {
                row.extend_from_slice(&sp);
                false
            } else {
                true
            }
        } else {
            had_break_space
        };
        rows.push((row, jws && !us.is_empty()));
        if us.is_empty() {
            return rows;
        }
        let only_mark_left = us.iter().all(|u| {
            u.len() == 1
                && (u[0].is_cursor || u[0].is_painted_mark)
                && u[0].cell.text.trim().is_empty()
        });
        ind = if only_mark_left { 0 } else { hang };
    }
}

/// Matches `re.compile(r'(?:[^\w\s]{1,2}|\d+[.)]|[A-Za-z][.)])\s+')` at start of `s`.
/// Returns byte length of the prefix match (converted to cell column count by caller).
fn mark_prefix_len(s: &str) -> Option<usize> {
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    if chars.is_empty() {
        return None;
    }
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut end_idx = None;
    // Branch 1: [^\w\s]{1,2}\s+
    if !is_word(chars[0].1) && !chars[0].1.is_whitespace() {
        if chars.len() >= 3
            && !is_word(chars[1].1)
            && !chars[1].1.is_whitespace()
            && chars[2].1.is_whitespace()
        {
            end_idx = Some(2);
        } else if chars.len() >= 2 && chars[1].1.is_whitespace() {
            end_idx = Some(1);
        }
    }
    // Branch 2: \d+[.)]\s+
    if end_idx.is_none() && chars[0].1.is_ascii_digit() {
        let mut i = 1;
        while i < chars.len() && chars[i].1.is_ascii_digit() {
            i += 1;
        }
        if i + 1 < chars.len() && matches!(chars[i].1, '.' | ')') && chars[i + 1].1.is_whitespace()
        {
            end_idx = Some(i + 1);
        }
    }
    // Branch 3: [A-Za-z][.)]\s+
    if end_idx.is_none()
        && chars.len() >= 3
        && chars[0].1.is_ascii_alphabetic()
        && matches!(chars[1].1, '.' | ')')
        && chars[2].1.is_whitespace()
    {
        end_idx = Some(2);
    }
    let mut j = end_idx?;
    while j < chars.len() && chars[j].1.is_whitespace() {
        j += 1;
    }
    let cols = s[..chars.get(j).map_or(s.len(), |&(idx, _)| idx)]
        .chars()
        .map(|c| c.width().unwrap_or(1))
        .sum();
    Some(cols)
}

fn is_plain_rule_text(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| matches!(c, '-' | '=' | '+' | '|') || c.is_whitespace())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Blank,
    Rule,
    Grid,
    Bar,
    Box,
    Edge,
    Text,
}

fn kind(r: &[TCell], src: usize) -> Kind {
    let n = used(r);
    if n == 0 {
        return Kind::Blank;
    }
    let a = first(r);
    let s = row_text(r, a, n);
    let Some(first_ch) = s.chars().next() else {
        return Kind::Blank;
    };
    let Some(last_ch) = s.chars().last() else {
        return Kind::Blank;
    };
    let hs = s.chars().filter(|&c| is_char_h(c)).count();
    let body_len = s.chars().filter(|&c| c != ' ').count();
    if is_char_h(first_ch)
        && is_char_h(last_ch)
        && (hs as f64) >= (body_len as f64) * 0.5
        && !s.chars().any(is_char_bv)
    {
        return if !s.contains(' ') || hs < body_len {
            Kind::Rule
        } else {
            Kind::Grid
        };
    }
    if BAR_CHARS.contains(first_ch) {
        return Kind::Bar;
    }
    if s.chars().any(is_char_bv) {
        return Kind::Box;
    }
    let gs = gaps(r);
    let wide_gaps: Vec<_> = gs.into_iter().filter(|&(p, q)| q - p >= 8).collect();
    if n >= src.saturating_sub(3)
        && ((wide_gaps
            .last()
            .is_some_and(|&(_, q)| a < 20 && n.saturating_sub(q) <= 40))
            || (a >= src / 2 && n.saturating_sub(a) <= 60))
    {
        return Kind::Edge;
    }
    Kind::Text
}

fn shape(word: &str) -> String {
    let mut out = String::new();
    let mut prev = 0u8; // 0 none, 1 alpha, 2 digit
    for ch in word.chars() {
        if ch.is_ascii_alphabetic() {
            if prev != 1 {
                out.push('a');
                prev = 1;
            }
        } else if ch.is_ascii_digit() {
            if prev != 2 {
                out.push('0');
                prev = 2;
            }
        } else {
            out.push(ch);
            prev = 0;
        }
    }
    out
}

fn listy(p: &str, q: &str) -> bool {
    let a = shape(p.split(' ').next().unwrap_or(""));
    let b = shape(q.split(' ').next().unwrap_or(""));
    a == b && a != "a"
}

fn prose(t: &str) -> bool {
    if t.is_empty() {
        return false;
    }
    if t.chars().any(|c| c.width() == Some(2)) {
        let alpha = t.chars().filter(|c| c.is_alphabetic()).count();
        return (alpha as f64) >= (t.chars().count() as f64) * 0.8;
    }
    let words: Vec<&str> = t.split_whitespace().collect();
    if words.len() < 5 {
        return false;
    }
    let trim_chars: &[char] = &[
        '.', ',', ';', ':', '!', '?', '(', ')', '[', ']', '"', '\'', '`', '*', '“', '”', '‘', '’',
        '…',
    ];
    let plain = words
        .iter()
        .filter(|w| {
            let cleaned: String = w
                .trim_matches(trim_chars)
                .chars()
                .filter(|&c| c != '-' && c != '\'' && c != '’')
                .collect();
            !cleaned.is_empty() && cleaned.chars().all(|c| c.is_alphabetic())
        })
        .count();
    let commas = words.iter().filter(|w| w.ends_with(',')).count();
    let last_ch = t.chars().last().unwrap_or(' ');
    (commas as f64) <= (words.len() as f64) * 0.4
        && (plain as f64) >= (words.len() as f64) * 0.75
        && !matches!(
            last_ch,
            '{' | '}' | ';' | '=' | '<' | '>' | '|' | '&' | '\\'
        )
}

fn calm(rows: &[Vec<TCell>], y: usize, x: usize) -> bool {
    !gaps(&rows[y]).into_iter().any(|(p, q)| p >= x && q - p > 1)
}

fn para(
    rows: &[Vec<TCell>],
    kinds: &[Kind],
    i: usize,
    src: usize,
    bg: Rgb,
    pads: &mut BTreeMap<usize, BTreeSet<usize>>,
) -> (Vec<TCell>, usize, usize, usize) {
    let r = &rows[i];
    let a = first(r);
    let r_used = used(r);
    let t = row_text(r, a, r_used);
    let hang = a + mark_prefix_len(&t).unwrap_or(0);
    let mut j = i + 1;
    let slice_after_hang = {
        let offset = hang.saturating_sub(a);
        row_text(r, (a + offset).min(r_used), r_used)
    };
    if calm(rows, i, hang) && prose(&slice_after_hang) {
        let paint_a = paint_key(&r[a.min(r.len().saturating_sub(1))], bg);
        while j < rows.len()
            && kinds[j] == Kind::Text
            && first(&rows[j]) == hang
            && calm(rows, j, hang)
            && rows[j]
                .get(hang)
                .is_some_and(|c| paint_key(c, bg) == paint_a)
        {
            let q_used = used(&rows[j]);
            let q_text = row_text(&rows[j], hang, q_used);
            let Some(q_first) = q_text.chars().next() else {
                break;
            };
            let prev_used = used(&rows[j - 1]);
            if prev_used >= src
                || (!q_first.is_alphanumeric()
                    && !matches!(q_first, '\'' | '"' | '(' | '`' | '“' | '‘' | '['))
            {
                break;
            }
            let prev_from_hang = row_text(&rows[j - 1], hang, prev_used);
            if j > i + 1 && !prose(&prev_from_hang) {
                break;
            }
            let q_words = q_text.split_whitespace().count();
            if q_words >= 5 {
                let mut test = q_text.trim_end_matches('.').to_owned();
                test.push('a');
                if !prose(&test) {
                    break;
                }
            }
            let prev_all = row_text(&rows[j - 1], first(&rows[j - 1]), prev_used);
            if mark_prefix_len(&q_text).is_some()
                || listy(&prev_all, &q_text)
                || listy(&slice_after_hang, &q_text)
            {
                break;
            }
            j += 1;
        }
    }

    let known: BTreeSet<usize> = pads.get(&src).cloned().unwrap_or_else(|| (0..7).collect());
    for q in (i + 2..=j).rev() {
        let mut cs: Vec<TCell> = r[a.min(r_used)..r_used].to_vec();
        for y in i + 1..q {
            let y_used = used(&rows[y]);
            let nxt = &rows[y][hang.min(y_used)..y_used];
            let join_no_space = !nxt.is_empty()
                && is_wide_str(&nxt[0].cell.text)
                && cs.len() > 1
                && is_wide_str(&cs[cs.len() - 2].cell.text);
            if !join_no_space {
                let prev_used = used(&rows[y - 1]);
                let like = prev_used
                    .checked_sub(1)
                    .and_then(|idx| rows[y - 1].get(idx));
                cs.push(
                    like.map_or_else(|| TCell::plain_space(bg), |c| TCell::painted_space(c, bg)),
                );
            }
            cs.extend_from_slice(nxt);
        }
        let want_rows: Vec<Vec<TCell>> = rows[i..q].iter().map(|x| x[..used(x)].to_vec()).collect();
        let want = lines_of(&want_rows);
        let ok: BTreeSet<usize> = (0..7)
            .filter(|&p| {
                let wrapped: Vec<Vec<TCell>> = wrap(&cs, src.saturating_sub(p), a, hang, bg)
                    .into_iter()
                    .map(|(r, _)| r)
                    .collect();
                lines_of(&wrapped) == want
            })
            .collect();
        let inter: BTreeSet<usize> = ok.intersection(&known).copied().collect();
        if !inter.is_empty() {
            pads.insert(src, inter);
            return (cs, a, hang, q);
        }
    }
    (r[a.min(r_used)..r_used].to_vec(), a, hang, i + 1)
}

fn stretch(r: &[TCell], n: usize, src: usize, width: usize, bg: Rgb) -> Vec<TCell> {
    let want = if n >= src.saturating_sub(3) {
        width.saturating_sub(src.saturating_sub(n))
    } else {
        n.min(width)
    };
    let mut best = (0usize, 0usize);
    let mut i = 0usize;
    while i < n {
        let mut j = i;
        while j < n && r[j].cell.text == r[i].cell.text && is_h(&r[i].cell.text) {
            j += 1;
        }
        if j - i > best.1 - best.0 {
            best = (i, j);
        }
        i = j.max(i + 1);
    }
    let (a, b) = best;
    if a >= n || a == b {
        return r[..n.min(want)].to_vec();
    }
    let target_len = (b - a + want).saturating_sub(n).max(1);
    let mut out = Vec::with_capacity(a + target_len + n.saturating_sub(b));
    out.extend_from_slice(&r[..a]);
    let fill = TCell {
        origin: None,
        is_cursor: false,
        is_painted_mark: false,
        cell: r[a].cell.clone(),
    };
    // Preserve origin on the first glyph of the run if needed.
    out.push(r[a].clone());
    for _ in 1..target_len {
        out.push(fill.clone());
    }
    out.extend_from_slice(&r[b..n]);
    if out.is_empty() {
        out.push(TCell::plain_space(bg));
    }
    out
}

fn pad_to_width(rows: &[Vec<TCell>], w: usize, bg: Rgb) -> Vec<Vec<TCell>> {
    rows.iter()
        .map(|r| {
            let mut v = r.iter().take(w).cloned().collect::<Vec<_>>();
            v.resize_with(w, || TCell::plain_space(bg));
            v
        })
        .collect()
}

fn carve(rows: &[Vec<TCell>], width: usize, bg: Rgb) -> Option<Vec<Vec<TCell>>> {
    let w = rows.iter().map(|r| used(r)).max().unwrap_or(0);
    if w == 0 {
        return Some(rows.iter().map(|_| Vec::new()).collect());
    }
    let pure: Vec<bool> = rows
        .iter()
        .map(|r| used(r) > 0 && is_plain_rule_text(&row_text(r, 0, r.len())))
        .collect();
    let padded = pad_to_width(rows, w, bg);
    let mut soft = vec![false; w];
    for x in 1..w {
        soft[x] = padded.iter().zip(&pure).all(|(r, &u)| {
            (is_empty(r, x) && is_empty(r, x - 1))
                || ((is_h(&r[x].cell.text)
                    || (u
                        && !r[x].cell.text.is_empty()
                        && matches!(r[x].cell.text.as_str(), "-" | "=")))
                    && r[x - 1].cell.text == r[x].cell.text)
        });
    }
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut x = 0;
    while x < w {
        if soft[x] {
            let mut y = x;
            while y < w && soft[y] {
                y += 1;
            }
            groups.push((x..y).collect());
            x = y;
        } else {
            x += 1;
        }
    }
    let mut drop = BTreeSet::new();
    while w.saturating_sub(drop.len()) > width {
        let Some(best_idx) = groups
            .iter()
            .enumerate()
            .filter(|(_, g)| !g.is_empty())
            .max_by_key(|(_, g)| g.len())
            .map(|(i, _)| i)
        else {
            break;
        };
        if let Some(col) = groups[best_idx].pop() {
            drop.insert(col);
        }
    }
    if w.saturating_sub(drop.len()) > width {
        return None;
    }
    Some(
        padded
            .into_iter()
            .map(|r| {
                r.into_iter()
                    .enumerate()
                    .filter(|(x, _)| !drop.contains(x))
                    .map(|(_, c)| c)
                    .collect()
            })
            .collect(),
    )
}

fn narrow(block: &[Vec<TCell>], cross: &[usize], bg: Rgb) -> Vec<Vec<TCell>> {
    let w = block.iter().map(|r| used(r)).max().unwrap_or(0);
    let padded = pad_to_width(block, w, bg);
    let text_rows: Vec<&Vec<TCell>> = padded
        .iter()
        .filter(|r| {
            (0..w).any(|x| !is_empty(r, x) && !is_h(&r[x].cell.text) && !is_bv(&r[x].cell.text))
        })
        .collect();
    let mut sorted_cross = cross.to_vec();
    sorted_cross.sort_unstable();
    let mut edges: Vec<isize> = vec![-1];
    edges.extend(sorted_cross.into_iter().map(|c| c as isize));
    edges.push(w as isize);
    let mut drop = BTreeSet::new();
    for pair in edges.windows(2) {
        let a = pair[0];
        let b = pair[1];
        let start = (a + 1).max(0) as usize;
        let end = b.max(0) as usize;
        let last = text_rows
            .iter()
            .flat_map(|r| (start..end).filter(|&x| !is_empty(r, x)))
            .max()
            .unwrap_or(start);
        for x in (last + 2)..end {
            drop.insert(x);
        }
    }
    padded
        .into_iter()
        .map(|r| {
            let kept: Vec<TCell> = r
                .into_iter()
                .enumerate()
                .filter(|(x, _)| !drop.contains(x))
                .map(|(_, c)| c)
                .collect();
            let u = used(&kept);
            kept[..u].to_vec()
        })
        .collect()
}

fn table(block: &[Vec<TCell>], width: usize, bg: Rgb) -> Option<Vec<Vec<TCell>>> {
    let boxed = block.iter().any(|r| r.iter().any(|c| is_bv(&c.cell.text)));
    let is_rule = |r: &Vec<TCell>| {
        let u = used(r);
        u > 0
            && (0..u).all(|i| {
                is_empty(r, i)
                    || is_h(&r[i].cell.text)
                    || (is_bv(&r[i].cell.text) && !is_side(&r[i].cell.text))
            })
    };
    let rule_rows: Vec<usize> = block
        .iter()
        .enumerate()
        .filter(|(_, r)| is_rule(r))
        .map(|(y, _)| y)
        .collect();
    let body: Vec<usize> = (0..block.len())
        .filter(|y| !rule_rows.contains(y))
        .collect();
    if rule_rows.len() < 2
        || body.len() < if boxed { 1 } else { 3 }
        || body.iter().any(|y| body.contains(&(y + 1)))
    {
        return None;
    }
    let base = &block[rule_rows[0]];
    let n = used(base);
    let a = first(base);
    let cols: Vec<(usize, usize)> = if boxed {
        let cut: Vec<usize> = (0..n).filter(|&x| is_bv(&base[x].cell.text)).collect();
        cut.windows(2).map(|w| (w[0] + 1, w[1])).collect()
    } else {
        let gs = gaps(base);
        let mut xs = vec![a];
        for (p, q) in gs {
            xs.push(p);
            xs.push(q);
        }
        xs.push(n);
        xs.chunks(2)
            .filter(|c| c.len() == 2)
            .map(|c| (c[0], c[1]))
            .collect()
    };
    if cols.len() < 2 {
        return None;
    }
    for &y in &body {
        for x in a..used(&block[y]) {
            let in_col = cols.iter().any(|&(p, q)| p <= x && x < q);
            if !in_col && !is_empty(&block[y], x) && !(boxed && is_side(&block[y][x].cell.text)) {
                return None;
            }
        }
    }
    let pad = if boxed { 1 } else { 0 };
    let frame_w = a + if boxed {
        cols.len() + 1
    } else {
        2 * (cols.len() - 1)
    };
    let mut cells: BTreeMap<(usize, usize), Vec<TCell>> = BTreeMap::new();
    for &y in &body {
        for (i, &(p, q)) in cols.iter().enumerate() {
            let end = q.min(block[y].len());
            let slice = if p < end { &block[y][p..end] } else { &[] };
            let u = used(slice);
            let f = first(slice);
            let content = if u > 0 {
                slice[f..u].to_vec()
            } else {
                Vec::new()
            };
            cells.insert((y, i), content);
        }
    }
    let mut size: Vec<usize> = (0..cols.len())
        .map(|i| {
            body.iter()
                .map(|&y| cells[&(y, i)].len())
                .max()
                .unwrap_or(0)
                + 2 * pad
        })
        .collect();
    let least: Vec<usize> = (0..cols.len())
        .map(|i| {
            body.iter()
                .map(|&y| {
                    let c = &cells[&(y, i)];
                    row_text(c, 0, c.len())
                        .split_whitespace()
                        .map(str::len)
                        .max()
                        .unwrap_or(1)
                })
                .max()
                .unwrap_or(1)
                + 2 * pad
        })
        .collect();
    while size.iter().sum::<usize>() + frame_w > width {
        let Some(idx) = (0..cols.len())
            .filter(|&i| size[i] > least[i])
            .max_by_key(|&i| size[i])
        else {
            return None;
        };
        size[idx] -= 1;
    }
    let mut out = Vec::new();
    for (y, r) in block.iter().enumerate() {
        if rule_rows.contains(&y) {
            let mut x = vec![TCell::plain_space(bg); a];
            let ru = used(r);
            for (i, &(p, _)) in cols.iter().enumerate() {
                if boxed {
                    if let Some(left_c) = r.get(p.saturating_sub(1)) {
                        x.push(left_c.clone());
                    } else {
                        x.push(TCell::plain_space(bg));
                    }
                } else if i > 0 {
                    x.push(TCell::plain_space(bg));
                    x.push(TCell::plain_space(bg));
                }
                let fill_cell = r
                    .get(p.min(ru.saturating_sub(1)))
                    .cloned()
                    .unwrap_or_else(|| TCell::plain_space(bg));
                for _ in 0..size[i] {
                    x.push(TCell {
                        origin: None,
                        is_cursor: false,
                        is_painted_mark: false,
                        cell: fill_cell.cell.clone(),
                    });
                }
            }
            if boxed {
                let last_idx = cols[cols.len() - 1].1;
                x.push(
                    r.get(last_idx)
                        .cloned()
                        .unwrap_or_else(|| TCell::plain_space(bg)),
                );
            }
            out.push(x);
            continue;
        }
        let parts: Vec<Vec<Vec<TCell>>> = (0..cols.len())
            .map(|i| {
                let c = &cells[&(y, i)];
                if c.is_empty() {
                    vec![Vec::new()]
                } else {
                    wrap(c, size[i].saturating_sub(2 * pad), 0, 0, bg)
                        .into_iter()
                        .map(|(r, _)| r)
                        .collect()
                }
            })
            .collect();
        let max_lines = parts.iter().map(Vec::len).max().unwrap_or(1);
        for k in 0..max_lines {
            let mut x = vec![TCell::plain_space(bg); a];
            for (i, &(p, _)) in cols.iter().enumerate() {
                let t = parts[i].get(k).map(Vec::as_slice).unwrap_or(&[]);
                if boxed {
                    x.push(
                        r.get(p.saturating_sub(1))
                            .cloned()
                            .unwrap_or_else(|| TCell::plain_space(bg)),
                    );
                    x.push(TCell::plain_space(bg));
                } else if i > 0 {
                    x.push(TCell::plain_space(bg));
                    x.push(TCell::plain_space(bg));
                }
                x.extend_from_slice(t);
                let fill_n = size[i].saturating_sub(2 * pad).saturating_sub(t.len()) + pad;
                x.resize_with(x.len() + fill_n, || TCell::plain_space(bg));
            }
            if boxed {
                let last_idx = cols[cols.len() - 1].1;
                x.push(
                    r.get(last_idx)
                        .cloned()
                        .unwrap_or_else(|| TCell::plain_space(bg)),
                );
            }
            out.push(x);
        }
    }
    Some(out)
}

fn boxes(
    block: &[Vec<TCell>],
    width: usize,
    src: usize,
    bg: Rgb,
    pads: &mut BTreeMap<usize, BTreeSet<usize>>,
    alt: bool,
) -> Vec<Vec<TCell>> {
    let w = block.iter().map(|r| used(r)).max().unwrap_or(0);
    let cols: Vec<Vec<usize>> = block
        .iter()
        .map(|r| {
            r.iter()
                .enumerate()
                .filter(|(_, c)| is_bv(&c.cell.text))
                .map(|(x, _)| x)
                .collect()
        })
        .collect();
    let flat = |r: &Vec<TCell>| r.iter().any(|c| is_h(&c.cell.text));
    let body: Vec<&Vec<usize>> = block
        .iter()
        .zip(&cols)
        .filter(|(r, _)| !flat(r))
        .map(|(_, c)| c)
        .collect();
    if !body.is_empty()
        && body.iter().all(|c| *c == body[0])
        && matches!(body[0].len(), 1 | 2)
        && cols
            .iter()
            .all(|c| c.first() == body[0].first() && c.last() == body[0].last())
    {
        let l = body[0][0];
        let two = body[0].len() == 2;
        let r2 = if two { *body[0].last().unwrap() } else { src };
        if block
            .iter()
            .all(|r| first(r) == l && (!two || used(r).saturating_sub(1) == r2))
        {
            let margin = src.saturating_sub(1).saturating_sub(r2);
            let w3 = if two {
                if margin < 3 || margin.abs_diff(l) <= 1 {
                    width.saturating_sub(margin)
                } else {
                    (r2 + 1).min(width)
                }
            } else {
                width
            };
            let inner_w = w3.saturating_sub(l).saturating_sub(if two { 2 } else { 1 });
            let outer_w = r2.saturating_sub(l).saturating_sub(1);
            if inner_w > 8
                && (inner_w < outer_w || (two && (margin < 3 || margin.abs_diff(l) <= 1)))
            {
                let mut out = Vec::new();
                let mut i = 0;
                while i < block.len() {
                    if flat(&block[i]) {
                        let mid = if r2 <= block[i].len() && l + 1 <= r2 {
                            &block[i][l + 1..r2]
                        } else if l + 1 < block[i].len() {
                            &block[i][l + 1..]
                        } else {
                            &[]
                        };
                        let stretched = stretch(mid, outer_w.min(mid.len()), outer_w, inner_w, bg);
                        let mut line = block[i][..(l + 1).min(block[i].len())].to_vec();
                        line.extend(stretched.into_iter().take(inner_w));
                        if two && let Some(rc) = block[i].get(r2) {
                            line.push(rc.clone());
                        }
                        out.push(line);
                        i += 1;
                        continue;
                    }
                    let mut j = i;
                    while j < block.len() && !flat(&block[j]) {
                        j += 1;
                    }
                    let inner_rows: Vec<Vec<TCell>> = block[i..j]
                        .iter()
                        .map(|r| {
                            let end = r2.min(r.len());
                            let start = (l + 1).min(end);
                            let mut v = r[start..end].to_vec();
                            v.resize_with(outer_w, || TCell::plain_space(bg));
                            v
                        })
                        .collect();
                    let inner = fit(&inner_rows, inner_w, outer_w, bg, pads, alt);
                    if two && inner.iter().any(|x| used(&x.cells) > inner_w) {
                        return block.iter().map(|r| r[..used(r)].to_vec()).collect();
                    }
                    for x in inner {
                        let mut line = block[i][..(l + 1).min(block[i].len())].to_vec();
                        let x_len = x.cells.len();
                        line.extend(x.cells);
                        if two {
                            let pad_like = r2.checked_sub(1).and_then(|idx| block[i].get(idx));
                            for _ in 0..inner_w.saturating_sub(x_len) {
                                line.push(pad_like.map_or_else(
                                    || TCell::plain_space(bg),
                                    |c| TCell::painted_space(c, bg),
                                ));
                            }
                            if let Some(rc) = block[i].get(r2) {
                                line.push(rc.clone());
                            }
                        }
                        out.push(line);
                    }
                    i = j;
                }
                return out;
            }
        }
    }
    if w <= width {
        return block.iter().map(|r| r[..used(r)].to_vec()).collect();
    }
    let rules: Vec<&Vec<usize>> = block
        .iter()
        .zip(&cols)
        .filter(|(r, c)| {
            !c.is_empty()
                && (0..used(r))
                    .all(|i| is_empty(r, i) || is_h(&r[i].cell.text) || is_bv(&r[i].cell.text))
                && flat(r)
        })
        .map(|(_, c)| c)
        .collect();
    let real = !rules.is_empty()
        && !body.is_empty()
        && body.iter().all(|c| {
            let r0: BTreeSet<usize> = rules[0].iter().copied().collect();
            let cs: BTreeSet<usize> = c.iter().copied().collect();
            let mut expect = r0.clone();
            if let Some(&mn) = rules[0].first() {
                expect.remove(&mn);
            }
            if let Some(&mx) = rules[0].last() {
                expect.remove(&mx);
            }
            cs.is_subset(&r0) && c.len() == expect.union(&cs).count()
        });
    if let Some(carved) = carve(block, width, bg) {
        return carved;
    }
    if let Some(tab) = table(block, width, bg) {
        return tab;
    }
    if real {
        narrow(block, rules[0], bg)
    } else {
        block.iter().map(|r| r[..used(r)].to_vec()).collect()
    }
}

fn aligned(rows: &[Vec<TCell>], i: usize, kinds: &[Kind]) -> usize {
    let mut e = i;
    while e < rows.len() && matches!(kinds[e], Kind::Text | Kind::Edge | Kind::Rule) {
        e += 1;
    }
    let body: Vec<usize> = (i..e)
        .filter(|&y| !is_plain_rule_text(&row_text(&rows[y], 0, rows[y].len())))
        .collect();
    if body.len() < 3 {
        return i;
    }
    let gs: Vec<BTreeSet<usize>> = body
        .iter()
        .map(|&y| {
            gaps(&rows[y])
                .into_iter()
                .filter(|&(p, q)| q - p > 1)
                .flat_map(|(p, q)| p..q - 1)
                .collect()
        })
        .collect();
    let all_x: BTreeSet<usize> = gs.iter().flat_map(|g| g.iter().copied()).collect();
    let need = ((body.len() as f64) * 0.8).max(3.0);
    if all_x
        .into_iter()
        .any(|x| (gs.iter().filter(|g| g.contains(&x)).count() as f64) >= need)
    {
        e
    } else {
        i
    }
}

fn edge(cs: &[TCell], width: usize) -> Vec<Vec<TCell>> {
    let mut out = Vec::new();
    let mut row = Vec::new();
    for u in units(cs) {
        if row.len() + u.len() > width && !row.is_empty() {
            out.push(row);
            row = Vec::new();
        }
        row.extend_from_slice(u);
    }
    out.push(row);
    out
}

fn fit(
    rows: &[Vec<TCell>],
    width: usize,
    src: usize,
    bg: Rgb,
    pads: &mut BTreeMap<usize, BTreeSet<usize>>,
    alt: bool,
) -> Vec<OutRow> {
    let kinds: Vec<Kind> = rows.iter().map(|r| kind(r, src)).collect();
    let mut out = Vec::new();
    let mut i = 0;
    let push_filled = |out: &mut Vec<OutRow>,
                       mut r: Vec<TCell>,
                       wraps: bool,
                       joined_with_space: bool,
                       like: &[TCell]| {
        let content_len = r.len();
        let f = filled(like, bg);
        if f > 0 && !wraps {
            let need = width.saturating_sub(src.saturating_sub(f));
            if r.len() < need {
                let sample = &like[f - 1];
                r.resize_with(need, || TCell::painted_space(sample, bg));
            }
        } else if f > 0 && wraps && r.len() < width {
            let sample = r.last().unwrap_or(&like[f - 1]).clone();
            r.resize_with(width, || TCell::painted_space(&sample, bg));
        }
        out.push(OutRow {
            cells: r,
            content_len,
            wraps,
            joined_with_space,
        });
    };
    while i < rows.len() {
        let r = &rows[i];
        match kinds[i] {
            Kind::Blank => {
                push_filled(&mut out, Vec::new(), false, false, r);
                i += 1;
            }
            Kind::Rule => {
                push_filled(
                    &mut out,
                    stretch(r, used(r), src, width, bg),
                    false,
                    false,
                    r,
                );
                i += 1;
            }
            Kind::Box | Kind::Grid => {
                let mut j = i + 1;
                while j < rows.len()
                    && (matches!(kinds[j], Kind::Box | Kind::Grid)
                        || (kinds[j] == Kind::Text && kinds[j - 1] == Kind::Grid))
                {
                    j += 1;
                }
                for x in boxes(&rows[i..j], width, src, bg, pads, alt) {
                    push_filled(&mut out, x, false, false, r);
                }
                i = j;
            }
            Kind::Text if i + 1 < rows.len() && kinds[i + 1] == Kind::Grid => {
                let mut j = i + 1;
                while j < rows.len()
                    && (matches!(kinds[j], Kind::Box | Kind::Grid)
                        || (kinds[j] == Kind::Text && kinds[j - 1] == Kind::Grid))
                {
                    j += 1;
                }
                for x in boxes(&rows[i..j], width, src, bg, pads, alt) {
                    push_filled(&mut out, x, false, false, r);
                }
                i = j;
            }
            Kind::Bar => {
                let a = first(r);
                let mut j = i;
                while j < rows.len() && kinds[j] == Kind::Bar && first(&rows[j]) == a {
                    j += 1;
                }
                let sub: Vec<Vec<TCell>> = rows[i..j]
                    .iter()
                    .map(|q| q[(a + 1).min(q.len())..].to_vec())
                    .collect();
                for x in fit(
                    &sub,
                    width.saturating_sub(a + 1),
                    src.saturating_sub(a + 1),
                    bg,
                    pads,
                    alt,
                ) {
                    let mut line = r[..(a + 1).min(r.len())].to_vec();
                    line.extend(x.cells);
                    push_filled(&mut out, line, x.wraps, x.joined_with_space, r);
                }
                i = j;
            }
            _ => {
                let t = aligned(rows, i, &kinds);
                if t > i {
                    let block = &rows[i..t];
                    let max_u = block.iter().map(|q| used(q)).max().unwrap_or(0);
                    let fitted: Vec<OutRow> = if max_u <= width {
                        block
                            .iter()
                            .map(|q| OutRow::plain(q[..used(q)].to_vec()))
                            .collect()
                    } else if let Some(carved) = carve(block, width, bg) {
                        carved.into_iter().map(OutRow::plain).collect()
                    } else if alt
                        || block
                            .iter()
                            .any(|q| used(q) > 0 && is_plain_rule_text(&row_text(q, 0, q.len())))
                    {
                        block
                            .iter()
                            .map(|q| OutRow::plain(q[..used(q)].to_vec()))
                            .collect()
                    } else {
                        block
                            .iter()
                            .flat_map(|q| {
                                let pieces = edge(&q[..used(q)], width);
                                let n = pieces.len();
                                pieces.into_iter().enumerate().map(move |(idx, row)| {
                                    let content_len = row.len();
                                    OutRow {
                                        cells: row,
                                        content_len,
                                        wraps: idx + 1 < n,
                                        joined_with_space: false,
                                    }
                                })
                            })
                            .collect()
                    };
                    for x in fitted {
                        let u = used(&x.cells);
                        push_filled(
                            &mut out,
                            x.cells[..u].to_vec(),
                            x.wraps,
                            x.joined_with_space,
                            r,
                        );
                    }
                    i = t;
                } else if kinds[i] == Kind::Edge {
                    let wide_gaps: Vec<_> =
                        gaps(r).into_iter().filter(|&(p, q)| q - p >= 8).collect();
                    let a = first(r);
                    let r_used = used(r);
                    let has_left = !wide_gaps.is_empty() && a < 20;
                    let (left, b, right) = if has_left {
                        let (gp, gq) = *wide_gaps.last().unwrap();
                        (&r[..gp], gq, &r[gq..r_used])
                    } else {
                        (&[][..], a, &r[a..r_used])
                    };
                    let room = width
                        .saturating_sub(src.saturating_sub(r_used))
                        .saturating_sub(right.len());
                    if room >= left.len() + if left.is_empty() { 0 } else { 2 } {
                        let mut line = left.to_vec();
                        let sample = b.checked_sub(1).and_then(|idx| r.get(idx));
                        let gap_n = room - left.len();
                        for _ in 0..gap_n {
                            line.push(sample.map_or_else(
                                || TCell::plain_space(bg),
                                |c| TCell::painted_space(c, bg),
                            ));
                        }
                        line.extend_from_slice(right);
                        push_filled(&mut out, line, false, false, r);
                    } else {
                        if !left.is_empty() {
                            let lf = first(left);
                            let pieces = wrap(&left[lf..], width, lf, lf, bg);
                            let n = pieces.len();
                            for (idx, (x, jws)) in pieces.into_iter().enumerate() {
                                push_filled(&mut out, x, idx + 1 < n, jws && idx + 1 < n, r);
                            }
                        }
                        let ind = room.min(2);
                        let pieces = wrap(right, width.saturating_sub(1).max(4), ind, 2, bg);
                        let n = pieces.len();
                        for (idx, (x, jws)) in pieces.into_iter().enumerate() {
                            push_filled(&mut out, x, idx + 1 < n, jws && idx + 1 < n, r);
                        }
                    }
                    i += 1;
                } else {
                    let (cs, a, hang, q) = para(rows, &kinds, i, src, bg, pads);
                    let pad = if q == i + 1 {
                        0
                    } else {
                        pads.get(&src)
                            .and_then(|s| s.iter().copied().min())
                            .unwrap_or(1)
                    };
                    if q == i + 1 && used(r) <= width {
                        push_filled(&mut out, r[..used(r)].to_vec(), false, false, r);
                    } else if q == i + 1 && {
                        let fa = first(r);
                        let ru = used(r);
                        fa >= width
                            && r[fa..ru].iter().all(|c| {
                                (c.is_cursor || c.is_painted_mark) && c.cell.text.trim().is_empty()
                            })
                    } {
                        let fa = first(r);
                        let ru = used(r);
                        push_filled(&mut out, Vec::new(), true, false, r);
                        push_filled(&mut out, r[fa..ru].to_vec(), false, false, r);
                    } else {
                        let hang_w = if (hang as f64) < (width as f64) * 0.6 {
                            hang
                        } else if (a as f64) < (width as f64) * 0.6 {
                            a
                        } else {
                            0
                        };
                        let pieces = wrap(&cs, width.saturating_sub(pad).max(1), a, hang_w, bg);
                        let n = pieces.len();
                        for (idx, (x, jws)) in pieces.into_iter().enumerate() {
                            push_filled(&mut out, x, idx + 1 < n, jws && idx + 1 < n, r);
                        }
                    }
                    i = q;
                }
            }
        }
    }
    out
}

fn signs(rows: &[Vec<TCell>]) -> BTreeMap<String, usize> {
    let mut map = BTreeMap::new();
    for r in rows {
        for c in r {
            let t = c.cell.text.as_str();
            if !t.trim().is_empty() && !is_h(t) && !is_bv(t) && !is_bar(t) {
                *map.entry(t.to_owned()).or_insert(0) += 1;
            }
        }
    }
    map
}

fn signs_out(rows: &[OutRow]) -> BTreeMap<String, usize> {
    let mut map = BTreeMap::new();
    for r in rows {
        for c in &r.cells {
            let t = c.cell.text.as_str();
            if !t.trim().is_empty() && !is_h(t) && !is_bv(t) && !is_bar(t) {
                *map.entry(t.to_owned()).or_insert(0) += 1;
            }
        }
    }
    map
}

fn proven(
    old: &[Vec<TCell>],
    width: usize,
    src: usize,
    bg: Rgb,
    pads: &mut BTreeMap<usize, BTreeSet<usize>>,
    alt: bool,
) -> Vec<OutRow> {
    let new = fit(old, width, src, bg, pads, alt);
    if signs(old) == signs_out(&new) {
        return new;
    }
    let mut out = Vec::new();
    let mut part: Vec<Vec<TCell>> = Vec::new();
    for r in old {
        if used(r) == 0 {
            if !part.is_empty() {
                let f = fit(&part, width, src, bg, pads, alt);
                if signs(&part) == signs_out(&f) {
                    out.extend(f);
                } else {
                    out.extend(part.iter().map(|q| OutRow::plain(q[..used(q)].to_vec())));
                }
                part.clear();
            }
            out.extend(fit(std::slice::from_ref(r), width, src, bg, pads, alt));
        } else {
            part.push(r.clone());
        }
    }
    if !part.is_empty() {
        let f = fit(&part, width, src, bg, pads, alt);
        if signs(&part) == signs_out(&f) {
            out.extend(f);
        } else {
            out.extend(part.iter().map(|q| OutRow::plain(q[..used(q)].to_vec())));
        }
    }
    out
}

pub(super) struct StrictOutput {
    pub frame: Frame,
    pub origins: Vec<Vec<Option<(u16, u16)>>>,
    pub wrapped_out: Vec<bool>,
    pub joined_with_space: Vec<bool>,
    pub parts: Vec<Part>,
    pub source_rows: Vec<u16>,
    pub source_line_count: usize,
}

fn mark_isolated_painted_cells(row: &mut [TCell], bg: Rgb) {
    let paper = |c: &Cell| {
        if c.style.has(CellStyle::INVERSE) {
            (c.foreground, true)
        } else {
            (c.background, false)
        }
    };
    let is_blank = |c: &Cell| c.text.is_empty() || c.text == " ";
    let Some(last) = row.iter().rposition(|tc| {
        tc.cell.selected || tc.is_cursor || paper(&tc.cell) != (bg, false) || !is_blank(&tc.cell)
    }) else {
        return;
    };
    let end = last + 1;
    let last_paper = paper(&row[last].cell);
    let last_sel = row[last].cell.selected;
    let last_text = row[last].cell.text.clone();
    let run = row[..end]
        .iter()
        .rev()
        .take_while(|tc| {
            let even = (paper(&tc.cell), tc.cell.selected) == (last_paper, last_sel);
            even && (tc.cell.text == last_text || (is_blank(&tc.cell) && is_blank(&row[last].cell)))
        })
        .count();
    let fills = run > 1 && (is_blank(&row[last].cell) || is_h(&last_text));
    if !fills && is_blank(&row[last].cell) && paper(&row[last].cell) != (bg, false) {
        row[last].is_painted_mark = true;
    }
}

pub(super) fn view(
    source: &Frame,
    marks: &TerminalMarks,
    columns: usize,
    alt: bool,
) -> StrictOutput {
    let columns = columns.max(1);
    let src_cols = source.rows.first().map_or(0, Vec::len).max(1);
    let bg = source.background;

    let mut tagged: Vec<Vec<TCell>> = source
        .rows
        .iter()
        .enumerate()
        .map(|(y, row)| {
            let mut trow: Vec<TCell> = row
                .iter()
                .enumerate()
                .map(|(x, cell)| TCell {
                    cell: cell.clone(),
                    origin: Some((x as u16, y as u16)),
                    is_cursor: source.cursor == Some((x as u16, y as u16)),
                    is_painted_mark: false,
                })
                .collect();
            mark_isolated_painted_cells(&mut trow, bg);
            trow
        })
        .collect();

    // Trim trailing blank rows (keep cursor row and painted strips).
    let last_used = tagged
        .iter()
        .rposition(|r| used(r) > 0 || filled(r, bg) > 0)
        .unwrap_or(0);
    let kept_len = if tagged.is_empty() { 0 } else { last_used + 1 };
    tagged.truncate(kept_len);
    let wrapped_set: BTreeSet<u16> = marks.wrapped.iter().copied().collect();
    let mut pads: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();

    let mut raw_out: Vec<OutRow> = Vec::new();
    let mut hold: Vec<Vec<TCell>> = Vec::new();
    let mut i = 0;

    while i <= kept_len {
        if i == kept_len || wrapped_set.contains(&(i as u16)) {
            if !hold.is_empty() {
                raw_out.extend(proven(&hold, columns, src_cols, bg, &mut pads, alt));
                hold.clear();
            }
            if i == kept_len {
                break;
            }
            let mut joined = Vec::new();
            let mut j = i;
            while wrapped_set.contains(&(j as u16)) && j + 1 < kept_len {
                joined.extend_from_slice(&tagged[j]);
                j += 1;
            }
            joined.extend_from_slice(&tagged[j]);
            let u = used(&joined);
            let pieces = edge(&joined[..u], columns);
            let piece_count = pieces.len();
            for (idx, row) in pieces.into_iter().enumerate() {
                let content_len = row.len();
                raw_out.push(OutRow {
                    cells: row,
                    content_len,
                    wraps: idx + 1 < piece_count,
                    joined_with_space: false,
                });
            }
            i = j + 1;
        } else {
            hold.push(tagged[i].clone());
            i += 1;
        }
    }

    if raw_out.is_empty() {
        raw_out.push(OutRow::plain(Vec::new()));
    }

    let out_cols = raw_out
        .iter()
        .map(|r| r.cells.len())
        .max()
        .unwrap_or(0)
        .max(columns);
    let mut rows = Vec::with_capacity(raw_out.len());
    let mut origins = Vec::with_capacity(raw_out.len());
    let mut wrapped_out = Vec::with_capacity(raw_out.len());
    let mut joined_with_space = Vec::with_capacity(raw_out.len());
    let mut parts = Vec::with_capacity(raw_out.len());
    let mut source_rows = Vec::with_capacity(raw_out.len());
    let mut out_cursor = None;

    for (ry, out_row) in raw_out.into_iter().enumerate() {
        let OutRow {
            mut cells,
            content_len,
            wraps,
            joined_with_space: jws,
        } = out_row;
        let first_origin = cells.iter().find_map(|c| c.origin);
        let sy = first_origin.map_or(0, |(_, y)| y);
        let start_x = first_origin.map_or(0, |(x, _)| usize::from(x));
        for (rx, tc) in cells.iter().enumerate() {
            if tc.is_cursor {
                out_cursor = Some((rx as u16, ry as u16));
            }
        }
        let mut row_origins: Vec<Option<(u16, u16)>> = cells.iter().map(|c| c.origin).collect();
        row_origins.resize(out_cols, None);
        cells.resize_with(out_cols, || TCell::plain_space(bg));
        rows.push(cells.into_iter().map(|tc| tc.cell).collect());
        origins.push(row_origins);
        wrapped_out.push(wraps);
        joined_with_space.push(jws);
        parts.push(Part {
            start: start_x,
            shown: content_len,
            continued: wraps,
        });
        source_rows.push(sy);
    }

    // Handle cursor sitting past `kept_len` on an empty line if somehow missed.
    if out_cursor.is_none()
        && let Some((cx, cy)) = source.cursor
        && usize::from(cy) < kept_len
    {
        for (ry, row_o) in origins.iter().enumerate() {
            if let Some(rx) = row_o.iter().position(|&o| o == Some((cx, cy))) {
                out_cursor = Some((rx as u16, ry as u16));
                break;
            }
        }
    }

    StrictOutput {
        frame: Frame {
            rows,
            background: bg,
            cursor: out_cursor,
        },
        origins,
        wrapped_out,
        joined_with_space,
        parts,
        source_rows,
        source_line_count: kept_len,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: usize = 190;
    const BLACK: Rgb = Rgb(0, 0, 0);

    fn make_frame(lines: &[&str]) -> Frame {
        let rows = lines
            .iter()
            .map(|line| {
                let mut row = Vec::new();
                for ch in line.chars() {
                    row.push(Cell {
                        text: if ch == ' ' {
                            String::new()
                        } else {
                            ch.to_string()
                        },
                        style: CellStyle::default(),
                        foreground: Rgb(255, 255, 255),
                        background: BLACK,
                        selected: false,
                    });
                    if ch.width() == Some(2) {
                        row.push(Cell {
                            text: String::new(),
                            style: CellStyle::default(),
                            foreground: Rgb(255, 255, 255),
                            background: BLACK,
                            selected: false,
                        });
                    }
                }
                row.resize(
                    SRC,
                    Cell {
                        text: String::new(),
                        style: CellStyle::default(),
                        foreground: Rgb(255, 255, 255),
                        background: BLACK,
                        selected: false,
                    },
                );
                row.truncate(SRC);
                row
            })
            .collect();
        Frame {
            rows,
            background: BLACK,
            cursor: None,
        }
    }

    fn text_rows(frame: &Frame) -> Vec<String> {
        frame
            .rows
            .iter()
            .map(|row| {
                let mut s = String::new();
                for (i, c) in row.iter().enumerate() {
                    if i > 0 && is_wide_str(&row[i - 1].text) && c.text.is_empty() {
                        continue;
                    }
                    if c.text.is_empty() {
                        s.push(' ');
                    } else {
                        s.push_str(&c.text);
                    }
                }
                s.trim_end().to_owned()
            })
            .collect()
    }

    fn squash(s: &str) -> String {
        s.chars()
            .filter(|c| !c.is_whitespace() && !"-=─━═╌╍┄┅┈┉▔▁│┃║├┤┌┐└┘╭╮╰╯┬┴┼▎".contains(*c))
            .collect()
    }

    fn check_once(src: &Frame, out: &StrictOutput) -> Result<(), String> {
        let pure: BTreeSet<usize> = src
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                r.iter().all(|c| {
                    c.text.trim().is_empty() || matches!(c.text.as_str(), "-" | "=" | "+" | "|")
                })
            })
            .map(|(y, _)| y)
            .collect();
        let is_soft = |t: &str| is_h(t) || is_bv(t) || is_bar(t);
        let mut seen: BTreeMap<(u16, u16), usize> = BTreeMap::new();
        for (ry, (row, origs)) in out.frame.rows.iter().zip(&out.origins).enumerate() {
            for (rx, (cell, orig)) in row.iter().zip(origs).enumerate() {
                if let Some((sx, sy)) = *orig {
                    let src_cell = &src.rows[usize::from(sy)][usize::from(sx)];
                    if src_cell.text != cell.text {
                        return Err(format!(
                            "cell mismatch at ({rx},{ry}): src=({sx},{sy}) {:?} != {:?}",
                            src_cell.text, cell.text
                        ));
                    }
                    if !cell.text.trim().is_empty()
                        && !is_soft(&cell.text)
                        && !pure.contains(&usize::from(sy))
                    {
                        *seen.entry((sx, sy)).or_insert(0) += 1;
                    }
                }
                if is_wide_str(&cell.text) && (rx + 1 >= row.len() || !row[rx + 1].text.is_empty())
                {
                    return Err(format!(
                        "wide char lost second half at ({rx},{ry}): {:?}",
                        cell.text
                    ));
                }
            }
        }
        let mut real = BTreeSet::new();
        for (y, row) in src.rows.iter().enumerate() {
            if pure.contains(&y) {
                continue;
            }
            for (x, cell) in row.iter().enumerate() {
                if !cell.text.trim().is_empty() && !is_soft(&cell.text) {
                    real.insert((x as u16, y as u16));
                }
            }
        }
        if let Some((pos, _)) = seen.iter().find(|&(_, &n)| n > 1) {
            return Err(format!("letter duplicated: {pos:?}"));
        }
        let seen_keys: BTreeSet<(u16, u16)> = seen.into_keys().collect();
        if seen_keys != real {
            let missing = real.difference(&seen_keys).count();
            return Err(format!("{missing} letters missing"));
        }
        Ok(())
    }

    fn check_layout(name: &str, lines: &[String], width: usize, same_col: Option<char>) {
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let src = make_frame(&refs);
        let marks = TerminalMarks::default();
        let out = view(&src, &marks, width, false);
        let t = text_rows(&out.frame);
        let src_t: Vec<String> = text_rows(&src)
            .into_iter()
            .filter(|l| !l.trim().is_empty())
            .collect();
        let lost = squash(&src_t.join("")) != squash(&t.join(""));
        let cut = out.frame.rows.iter().any(|r| r.len() > width);
        assert!(
            !lost || cut,
            "{name} at {width}: text lost\nsrc={src_t:?}\nout={t:?}"
        );
        for l in &src_t {
            let lead = l.len() - l.trim_start().len();
            let prefix: String = l.trim_start().chars().take(9).collect();
            let mark = format!("{}{prefix}", " ".repeat(lead));
            assert!(
                t.iter().any(|x| x.starts_with(&mark)),
                "{name} at {width}: lost start/indent for {mark:?}\nout={t:?}"
            );
        }
        if let Err(err) = check_once(&src, &out) {
            panic!("{name} at {width}: {err}");
        }
        if let Some(col_ch) = same_col {
            let col_str = col_ch.to_string();
            let mut positions = BTreeSet::new();
            for row in &out.frame.rows {
                let has_text = row.iter().any(|c| !c.text.trim().is_empty());
                let only_border = row.iter().all(|c| {
                    c.text.is_empty()
                        || "-=+| ─━╭╮╰╯┌┐└┘├┤┬┴┼".contains(&c.text)
                        || (c.text.chars().all(char::is_alphabetic)
                            && row.iter().any(|x| matches!(x.text.as_str(), "╭" | "┌")))
                });
                if has_text && !only_border {
                    let pos: Vec<usize> = row
                        .iter()
                        .enumerate()
                        .filter(|(_, c)| c.text == col_str)
                        .map(|(i, _)| i)
                        .collect();
                    positions.insert(pos);
                }
            }
            assert_eq!(
                positions.len(),
                1,
                "{name} at {width}: columns misaligned: {positions:?}\nout={t:?}"
            );
        }
    }

    #[test]
    fn all_36_hard_layouts_pass_without_damage() {
        let code: Vec<String> = vec![
            format!(
                "{}let base: u64 = lines.iter().map(|line| line.price).sum();",
                " ".repeat(24)
            ),
            format!(
                "{}if base == 0 {{ return Err(fmt::Error); }}",
                " ".repeat(28)
            ),
            format!("{}Ok(base)", " ".repeat(24)),
        ];
        let long_code: Vec<String> = vec![
            format!(
                "{}let base: u64 = lines.iter().map(|line| line.price * u64::from(line.qty)).filter(|price| *price > 0).chain(extra.iter().map(|item| item.price)).inspect(|x| log(x)).sum::<u64>();",
                " ".repeat(24)
            ),
            format!("{}Ok(base)", " ".repeat(24)),
        ];
        let pane = |a: String, b: String| format!("│ {a:<90} │ {b:<90} │");
        let split: Vec<String> = (40..46)
            .map(|i| {
                pane(
                    format!("{i:3}   let old_value_{i} = compute(cart, coupon, discount, line_{i}, \"a longer text here\");"),
                    format!("{i:3}   let new_value_{i} = compute_once(cart, coupon, line_{i}, \"a longer text here\", {i});"),
                )
            })
            .collect();
        let mut ruled = vec![format!("┌{}┬{}┐", "─".repeat(92), "─".repeat(92))];
        ruled.extend(split.clone());
        ruled.push(format!("└{}┴{}┘", "─".repeat(92), "─".repeat(92)));

        let rrow = |a: &str, b: &str, c: &str| format!("│ {a:<30} │ {b:<50} │ {c:<40} │");
        let mut rich = vec![
            format!("┌{}┬{}┬{}┐", "─".repeat(32), "─".repeat(52), "─".repeat(42)),
            rrow("Name", "What it does", "Where"),
            format!("├{}┼{}┼{}┤", "─".repeat(32), "─".repeat(52), "─".repeat(42)),
        ];
        for i in 1..6 {
            rich.push(rrow(
                &format!("service-number-{i}"),
                &format!("Prints the orders of kitchen {i} on the paper there"),
                &format!("src/kitchen/printer_{i}/main.rs"),
            ));
        }
        rich.push(format!(
            "└{}┴{}┴{}┘",
            "─".repeat(32),
            "─".repeat(52),
            "─".repeat(42)
        ));

        let bar: Vec<String> = [
            "▎ fn total() {",
            "▎     let base = 1;",
            "▎         deeper(base);",
            "▎ }",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        let tree: Vec<String> = [
            "shop",
            "├── src",
            "│   ├── cart",
            "│   │   ├── total.rs",
            "│   │   └── line.rs",
            "│   └── main.rs",
            "└── Cargo.toml",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        let logs: Vec<String> = (0..6)
            .map(|i| {
                let fields = (0..8).map(|k| format!("field{k}=value{k}")).collect::<Vec<_>>().join(" ");
                let s = format!("2026-12-29 02:1{i}:07 INFO kitchen::printer order={} state=printed {fields} {}", 1000 + i, "x".repeat(14 + i % 3));
                s.chars().take(188).collect()
            })
            .collect();
        let cjk: Vec<String> = vec![
            "面条和米饭都很好吃".repeat(12),
            format!("  - {}", "订单打印了两次因为打印机没有及时回答".repeat(6)),
        ];
        let mut ps = vec![
            "PID     USER      PRI  NI  VIRT   RES    SHR S  CPU% MEM%   TIME+  Command".to_owned(),
        ];
        for i in 0..8 {
            ps.push(format!("{:<7} lume      20   0  {}M  {}M  {}M S   {i}.0  0.{i}   0:0{i}.11 /usr/local/bin/some-server --port {} --config /etc/server-{i}.toml --verbose", 1000 + i, 400 + i, 80 + i, 20 + i, 8000 + i));
        }
        let mut psql = vec![
            format!(" id   | customer                       | address                                                      | total   | note{}", " ".repeat(30)),
            "------+--------------------------------+--------------------------------------------------------------+---------+------------------------------".to_owned(),
        ];
        for i in 0..5 {
            psql.push(format!(
                " {} | {:<30} | {:<60} | {i}2.50   | paid on day {i}",
                1000 + i,
                format!("Customer number {i}"),
                format!("{i} Long Street, some town far away")
            ));
        }
        let mut git = vec![format!(
            "╭─Files{}╮╭─Diff{}╮",
            "─".repeat(54),
            "─".repeat(121)
        )];
        for i in 0..6 {
            git.push(format!(
                "│{:<60}││{:<126}│",
                format!(" M src/cart/part_{i}.rs"),
                format!(" {} + let part_{i} = compute(cart, coupon, line_{i}).map(|x| x.price * u64::from(x.qty)).unwrap_or_default(); // number {i}", 40 + i)
            ));
        }
        git.push(format!("╰{}╯╰{}╯", "─".repeat(60), "─".repeat(126)));
        let cut: Vec<String> = (0..5)
            .map(|i| {
                let s = format!(
                    "    let value_{i} = {}",
                    "compute(cart, coupon, line) + ".repeat(9)
                );
                s.chars().take(186).collect()
            })
            .collect();
        let art: Vec<String> = [
            "   ▐▛███▜▌   Some Tool v1.0",
            "  ▝▜█████▛▘  a line beside the picture",
            "    ▘▘ ▝▝    ~/some/folder",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        let deep: Vec<String> = [
            "{",
            "  \"orders\": [",
            "    { \"id\": 1001,   \"total\": 12.5,  \"paid\": true  },",
            "    { \"id\": 1002,   \"total\": 7,     \"paid\": false },",
            "    { \"id\": 1003,   \"total\": 150.75,\"paid\": true  }",
            "  ]",
            "}",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        let p1 =
            "The coupon is taken off once for the whole order and not again for every line of it. "
                .repeat(3);
        let p2 = "Each line keeps its own discount and the receipt shows both of them below each other. ".repeat(3);
        let mut two = Vec::new();
        for _ in 0..2 {
            for k in 0..2 {
                let a: String = p1.chars().skip(k * 84).take(84).collect();
                let b: String = p2.chars().skip(k * 84).take(84).collect();
                two.push(format!("{a:<90} │ {b:<90}"));
            }
        }
        let verse: Vec<String> = [
            "Two words that rhyme",
            "and then a line",
            "that ends before",
            "the edge is near",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        let note: Vec<String> = vec![
            "  Note   that this text has  odd   spacing on purpose, and it is long enough that a small screen has to break it somewhere    in the middle.".to_owned(),
        ];

        for width in [105, 46] {
            check_layout("indented code", &code, width, None);
            check_layout("indented code edge", &long_code, width, None);
            check_layout("side-by-side diff no frame", &split, width, Some('│'));
            check_layout("side-by-side diff framed", &ruled, width, Some('│'));
            check_layout("table rule under header", &rich, width, Some('│'));
            check_layout("code behind bar", &bar, width, None);
            check_layout("directory tree", &tree, width, None);
            check_layout("log lines", &logs, width, None);
            check_layout("Chinese text", &cjk, width, None);
            check_layout("process list", &ps, width, None);
            check_layout("database table", &psql, width, Some('|'));
            check_layout("two panels", &git, width, Some('│'));
            check_layout("lines cut at edge", &cut, width, None);
            check_layout("picture beside text", &art, width, None);
            check_layout("JSON spacing", &deep, width, None);
            check_layout("two columns prose", &two, width, Some('│'));
            check_layout("short lines poem", &verse, width, None);
            check_layout("odd spacing", &note, width, None);
        }

        // Alt-screen aligned columns stay untouched.
        let src_ps = make_frame(&ps.iter().map(String::as_str).collect::<Vec<_>>());
        let alt_out = view(&src_ps, &TerminalMarks::default(), 46, true);
        let alt_t = text_rows(&alt_out.frame);
        let src_t = text_rows(&src_ps);
        assert_eq!(alt_t, src_t);
    }
}
