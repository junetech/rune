use std::borrow::Cow;
use std::ops::Range;

use rune_markdown::{Event, Options, Tag, TagEnd};

use super::DisplayBlock;

/// A display equation can have list or footnote indentation before the first blockquote
/// marker (`>`) and after the last one. With no markers, `post_quote_indent` covers it all.
#[derive(Clone, Copy, Default)]
struct Prefix {
    quote_depth: usize,
    pre_quote_indent: usize,
    post_quote_indent: usize,
    /// Extra indentation allowed on the opening line based on the first line of the block.
    extra: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Quote,
    Item,
    Note,
}

/// A quote, a list item or a footnote definition.
struct Container {
    parent: Option<usize>,
    kind: Kind,
    range: Range<usize>,
    /// Nesting depth, counting this container.
    depth: usize,
    /// The prefix that keeps a later line in this container.
    prefix: Prefix,
    /// Column where the text starts on the first line.
    text_col: usize,
}

/// The containers read so far, with columns counted as `rune-markdown` counts them.
struct Containers<'a> {
    src: &'a str,
    all: Vec<Container>,
    /// The innermost open container.
    inner: Option<usize>,
}

impl Containers<'_> {
    fn innermost(&self) -> Option<&Container> {
        self.inner.map(|i| &self.all[i])
    }

    fn open(&mut self, kind: Kind, range: Range<usize>) {
        let (src, start) = (self.src, range.start);
        let len = match kind {
            Kind::Quote => 1,
            Kind::Item => src[start..].bytes().take_while(u8::is_ascii_digit).count() + 1,
            // A label has no `]`.
            Kind::Note => src[start..].find("]:").map_or(0, |i| i + 2),
        };
        let line_start = line_start_of(src, start);
        let rest = &src[start + len..];
        let text = rest.trim_start_matches([' ', '\t']);
        let marker_end = column(src, line_start, start + len);
        let spaces = column(src, line_start, src.len() - text.len()) - marker_end;
        let has_text = !text.is_empty() && !text.starts_with(['\n', '\r']);
        let text_col = marker_end
            + match kind {
                Kind::Item if has_text && spaces <= 4 => spaces,
                Kind::Item => 1,
                Kind::Quote | Kind::Note => spaces.min(1),
            };
        let outer = self.innermost().map_or(Prefix::default(), |c| c.prefix);
        let prefix = match kind {
            Kind::Quote if outer.quote_depth == 0 => {
                Prefix { quote_depth: 1, pre_quote_indent: outer.post_quote_indent, ..Prefix::default() }
            }
            Kind::Quote => Prefix { quote_depth: outer.quote_depth + 1, post_quote_indent: 0, ..outer },
            // The spaces before the marker of an item are part of its indent.
            Kind::Item => {
                let padding = text_col.saturating_sub(self.text_col(line_start, start));
                Prefix { post_quote_indent: outer.post_quote_indent + padding, ..outer }
            }
            Kind::Note => Prefix { post_quote_indent: outer.post_quote_indent + 4, ..outer },
        };
        let depth = self.innermost().map_or(0, |c| c.depth) + 1;
        self.all.push(Container { parent: self.inner, kind, range, depth, prefix, text_col });
        self.inner = Some(self.all.len() - 1);
    }

    fn close(&mut self) {
        self.inner = self.innermost().and_then(|c| c.parent);
    }

    fn in_item(&self) -> bool {
        self.innermost().is_some_and(|c| c.kind == Kind::Item)
    }

    /// The column where the text of the innermost container starts on the line of `pos`.
    fn text_col(&self, line_start: usize, pos: usize) -> usize {
        let Some(c) = self.innermost() else { return 0 };
        if c.range.start >= line_start {
            return c.text_col;
        }
        // Only `>` markers and spaces come before `pos`.
        let quote = self.src[line_start..pos].rfind('>').map_or(0, |i| {
            let end = line_start + i + 1;
            column(self.src, line_start, end) + usize::from(self.src[end..].starts_with([' ', '\t']))
        });
        quote + c.prefix.post_quote_indent
    }

    /// Computes the prefix for continuation lines of the block at `pos`. If the first line
    /// has extra indentation, strip it from equations in list items but keep it in footnotes.
    fn prefix(&self, pos: usize) -> Prefix {
        let Some(c) = self.innermost() else { return Prefix::default() };
        if c.prefix.quote_depth == c.depth {
            return c.prefix;
        }
        let line_start = line_start_of(self.src, pos);
        let needed = c.prefix.post_quote_indent;
        let indent = (needed + column(self.src, line_start, pos)).saturating_sub(self.text_col(line_start, pos));
        match c.kind {
            // The spaces between a label and its text do not count.
            Kind::Note if c.range.start >= line_start => c.prefix,
            Kind::Note => Prefix { extra: indent.saturating_sub(needed), ..c.prefix },
            _ => Prefix { post_quote_indent: indent, ..c.prefix },
        }
    }

    /// Limits an equation to the innermost container that includes its opening line.
    /// A line with fewer than four columns of footnote indentation can continue a paragraph
    /// in the footnote, but an equation starting there can extend beyond the footnote.
    fn limit(&self, mut holder: Option<usize>, indent: usize) -> usize {
        while let Some(i) = holder {
            let c = &self.all[i];
            if c.kind != Kind::Note || indent >= c.prefix.post_quote_indent {
                return c.range.end;
            }
            holder = c.parent;
        }
        self.src.len()
    }
}

enum Cand {
    BlockStart { pos: usize, prefix: Prefix },
    AfterBreak { line_start: usize, prefix: Prefix },
}

impl Cand {
    fn start_pos(&self) -> usize {
        match *self {
            Self::BlockStart { pos, .. } | Self::AfterBreak { line_start: pos, .. } => pos,
        }
    }
}

/// A display-math opener already matched on its opening line, ready to scan for its closer.
struct OpenedCand {
    start_pos: usize,
    line_start: usize,
    line_end: usize,
    next_line: usize,
    limit: usize,
    /// The innermost container at the opening line, an index in [`Containers::all`].
    holder: Option<usize>,
    prefix: Prefix,
    opener: Range<usize>,
    closer: &'static str,
    closer_idx: usize,
}

/// Mutable scan state shared across candidate chains in document order.
#[derive(Default)]
struct MaskState {
    claimed_until: usize,
    // Per closer (`$$`, `$`, `\]`): `(quote_depth, stop, limit)` where no closer exists before
    // `stop`, for an equation that must end by `limit`.
    no_close: [(usize, usize, usize); 3],
    blocks: Vec<DisplayBlock>,
    open_display_from: Option<usize>,
}

enum ScanBlock {
    Closed { opener: Range<usize>, blanks: Vec<Range<usize>>, body: Vec<Range<usize>>, end: usize },
    Unclosed { stop: usize, at_eof: bool },
    Empty,
}

/// Finds closed multi-line display equations (`$$`, `$`, or `\[` alone on a line through their
/// matching closer) outside code and HTML blocks—including `$$` and `\[` opening immediately after
/// a line break inside a paragraph, Setext heading, or tight list item—for [`mask`]. An equation
/// ends with the quote, list item, or footnote definition that holds it. Also returns the start of
/// an equation that is still open at the end of `src`.
pub(super) fn find_display_blocks(src: &str, opts: Options) -> (Vec<DisplayBlock>, Option<usize>) {
    if !src.contains(['\n', '\r']) || !(src.contains('$') || src.contains("\\[")) {
        return (Vec::new(), None);
    }
    // Single `parser_ext` walk: when `<` is present, gather `HtmlBlock` ranges alongside matched
    // openers and scan them right after the loop so forward lookahead sees upcoming HTML blocks
    // without parsing `src` a second time.
    let has_lt = src.contains('<');
    let mut html_blocks: Vec<Range<usize>> = Vec::new();
    let mut pending: Vec<OpenedCand> = Vec::new();
    let (mut code, mut item_first, mut link_depth) = (0usize, false, 0usize);
    let mut containers = Containers { src, all: Vec::new(), inner: None };
    let mut block_prefix: Option<Prefix> = None;
    let mut state = MaskState::default();

    for (ev, r) in super::super::parser_ext(src, opts).into_offset_iter() {
        match &ev {
            Event::Start(tag @ (Tag::CodeBlock(_) | Tag::HtmlBlock)) => {
                if has_lt && matches!(tag, Tag::HtmlBlock) {
                    html_blocks.push(r);
                }
                code += 1;
                item_first = false;
                block_prefix = None;
                continue;
            }
            Event::End(TagEnd::CodeBlock | TagEnd::HtmlBlock) => {
                code = code.saturating_sub(1);
                item_first = containers.in_item();
                continue;
            }
            _ if code > 0 => continue,
            // A list item's first text may open an equation. A tight item has no paragraph events,
            // so the text after another block in it may open one too.
            Event::Start(tag @ (Tag::BlockQuote(_) | Tag::Item | Tag::FootnoteDefinition(_))) => {
                let kind = match tag {
                    Tag::Item => Kind::Item,
                    Tag::BlockQuote(_) => Kind::Quote,
                    _ => Kind::Note,
                };
                containers.open(kind, r);
                item_first = kind == Kind::Item;
                block_prefix = None;
                continue;
            }
            Event::End(TagEnd::BlockQuote(_) | TagEnd::Item | TagEnd::FootnoteDefinition) => {
                containers.close();
                item_first = containers.in_item();
                block_prefix = None;
                continue;
            }
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => {
                if item_first {
                    item_first = false;
                    block_prefix = Some(containers.prefix(r.start));
                }
                link_depth += 1;
                continue;
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                link_depth = link_depth.saturating_sub(1);
                continue;
            }
            Event::End(TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::List(_) | TagEnd::Table) | Event::Rule => {
                item_first = containers.in_item();
                block_prefix = None;
                continue;
            }
            _ => {}
        }
        let cand = match &ev {
            Event::Start(Tag::Paragraph | Tag::Heading { .. }) => {
                item_first = false;
                let prefix = containers.prefix(r.start);
                block_prefix = Some(prefix);
                Some(Cand::BlockStart { pos: r.start, prefix })
            }
            Event::Text(_) if item_first => {
                item_first = false;
                let pos = if src[..r.start].ends_with('\\') { r.start - 1 } else { r.start };
                let prefix = containers.prefix(pos);
                block_prefix = Some(prefix);
                Some(Cand::BlockStart { pos, prefix })
            }
            Event::Start(Tag::Emphasis | Tag::Strong | Tag::Strikethrough)
            | Event::Code(_)
            | Event::InlineHtml(_)
            | Event::TaskListMarker(_)
                if item_first =>
            {
                item_first = false;
                block_prefix = Some(containers.prefix(r.start));
                None
            }
            Event::SoftBreak | Event::HardBreak if link_depth == 0 => {
                block_prefix.map(|prefix| Cand::AfterBreak { line_start: r.end, prefix })
            }
            Event::Start(Tag::List(_) | Tag::Table(_) | Tag::TableHead | Tag::TableRow | Tag::TableCell) => {
                item_first = false;
                block_prefix = None;
                None
            }
            _ => None,
        };
        let Some(cand) = cand else { continue };
        if !has_lt && cand.start_pos() < state.claimed_until {
            continue;
        }
        let Some(first) = open_first_cand(&containers, cand) else { continue };
        if has_lt {
            pending.push(first);
        } else {
            scan_candidate_chain(&containers, first, &[], &mut state);
        }
    }
    for first in pending {
        scan_candidate_chain(&containers, first, &html_blocks, &mut state);
    }

    (state.blocks, state.open_display_from)
}

/// Masks each equation in-place (same byte length: opener bytes replaced with `a`, body and closer
/// bytes replaced with spaces, keeping container prefixes and line breaks intact) so CommonMark
/// block rules (`=`, `---`, `- `, `> `, `# `) cannot break an equation apart.
pub(super) fn mask<'a>(src: &'a str, blocks: &[DisplayBlock]) -> Cow<'a, str> {
    if blocks.is_empty() {
        return Cow::Borrowed(src);
    }
    let mut bytes = src.as_bytes().to_vec();
    for block in blocks {
        bytes[block.opener.clone()].fill(b'a');
        block.blanks.iter().for_each(|blank| bytes[blank.clone()].fill(b' '));
    }
    Cow::Owned(String::from_utf8(bytes).expect("masks cover whole characters"))
}

/// Matches a candidate's opening line as a display-math opener, returning its resolved bounds.
fn open_first_cand(containers: &Containers<'_>, cand: Cand) -> Option<OpenedCand> {
    let (src, holder) = (containers.src, containers.inner);
    match cand {
        Cand::BlockStart { pos, prefix } => {
            let line_start = line_start_of(src, pos);
            // A block starts with the indent of its container.
            let limit = containers.limit(holder, usize::MAX);
            let (line_end, next_line) = next_line_bounds(src, line_start, limit);
            let (opener, closer, closer_idx) = match_opener(src, pos, line_end, true)?;
            Some(OpenedCand {
                start_pos: pos,
                line_start,
                line_end,
                next_line,
                limit,
                holder,
                prefix,
                opener,
                closer,
                closer_idx,
            })
        }
        // Preserve the container prefix captured at block entry for mid-paragraph openers so
        // optional 1–3 space extra indentation cannot accumulate across chained equations.
        Cand::AfterBreak { line_start, prefix } => {
            open_continuation_line(containers, holder, line_start, prefix, false)
        }
    }
}

/// Matches a continuation or chained-equation opener starting at `line_start` in `holder`.
fn open_continuation_line(
    containers: &Containers<'_>,
    holder: Option<usize>,
    line_start: usize,
    prefix: Prefix,
    allow_single_dollar: bool,
) -> Option<OpenedCand> {
    let src = containers.src;
    let (line_end, next_line) = next_line_bounds(src, line_start, src.len());
    let margin = strip_quotes(src, line_start, line_end, prefix)?;
    let indent = margin.indent(src, line_end);
    if indent >= prefix.post_quote_indent + prefix.extra + 4 {
        return None;
    }
    let limit = containers.limit(holder, indent);
    if line_start >= limit {
        return None;
    }
    let (line_end, next_line) = (line_end.min(limit), next_line.min(limit));
    let body_start = margin.strip_indent(src, line_end, prefix.post_quote_indent);
    let (opener, closer, closer_idx) = match_opener(src, body_start, line_end, allow_single_dollar)?;
    Some(OpenedCand {
        start_pos: line_start,
        line_start,
        line_end,
        next_line,
        limit,
        holder,
        prefix,
        opener,
        closer,
        closer_idx,
    })
}

/// Scans `first` and any back-to-back display equations immediately following its closer.
#[inline(never)]
fn scan_candidate_chain(
    containers: &Containers<'_>,
    first: OpenedCand,
    html_blocks: &[Range<usize>],
    state: &mut MaskState,
) {
    if first.start_pos < state.claimed_until {
        return;
    }
    let src = containers.src;
    let mut cur = first;
    loop {
        if cur.line_end >= cur.limit {
            if cur.limit == src.len() {
                state.open_display_from.get_or_insert(cur.line_start);
            }
            break;
        }
        // A scan that ended at its limit says nothing about an equation that may end later.
        let (cached_qd, cached_stop, cached_limit) = state.no_close[cur.closer_idx];
        if cur.prefix.quote_depth == cached_qd
            && cur.line_start < cached_stop
            && (cached_stop < cached_limit || cur.limit <= cached_limit)
        {
            break;
        }
        match scan_display_block(src, cur.opener, cur.next_line, cur.limit, cur.prefix, cur.closer, html_blocks) {
            ScanBlock::Closed { opener, blanks, body, end } => {
                state.blocks.push(DisplayBlock { opener, masked: true, lines: body, blanks, end });
                state.claimed_until = end;
                if end >= cur.limit {
                    break;
                }
                let Some(next) = open_continuation_line(containers, cur.holder, end, cur.prefix, true) else {
                    break;
                };
                cur = next;
            }
            ScanBlock::Unclosed { stop, at_eof } => {
                state.no_close[cur.closer_idx] = (cur.prefix.quote_depth, stop, cur.limit);
                if at_eof {
                    state.open_display_from.get_or_insert(cur.line_start);
                }
                break;
            }
            ScanBlock::Empty => break,
        }
    }
}

/// Byte offset of the first byte of the line containing `pos` (after `\n`, `\r\n`, or `\r`).
pub(super) fn line_start_of(src: &str, pos: usize) -> usize {
    src.as_bytes()[..pos]
        .iter()
        .rposition(|&b| b == b'\n' || b == b'\r')
        .map_or(0, |i| i + 1)
}

/// Matches a display equation opener (`$$`, optional `$`, or `\[`) alone on `src[start..end]`.
fn match_opener(
    src: &str,
    start: usize,
    end: usize,
    allow_single_dollar: bool,
) -> Option<(Range<usize>, &'static str, usize)> {
    let raw = &src[start..end];
    let lead = raw.len() - raw.trim_start_matches([' ', '\t']).len();
    let trimmed = raw[lead..].trim_end_matches([' ', '\t']);
    let (closer, idx) = match trimmed {
        "$$" => ("$$", 0),
        "$" if allow_single_dollar => ("$", 1),
        "\\[" => ("\\]", 2),
        _ => return None,
    };
    let a = start + lead;
    Some((a..a + trimmed.len(), closer, idx))
}

/// Scans body lines starting at `from` for a matching `closer` line before `limit`.
fn scan_display_block(
    src: &str,
    opener: Range<usize>,
    from: usize,
    limit: usize,
    prefix: Prefix,
    closer: &str,
    html_blocks: &[Range<usize>],
) -> ScanBlock {
    let (mut body, mut blanks, mut cur) = (Vec::new(), Vec::new(), from);
    while cur < limit {
        let (line_end, next_line) = next_line_bounds(src, cur, limit);
        // A line outside the quote, or a blank one, ends the equation unclosed.
        let margin = strip_quotes(src, cur, line_end, prefix)
            .filter(|m| !src[m.pos..line_end].bytes().all(|b| b.is_ascii_whitespace()));
        let Some(margin) = margin else {
            return ScanBlock::Unclosed { stop: cur, at_eof: false };
        };
        let after_q = margin.pos;
        if hits_html_block(html_blocks, after_q, line_end) {
            return ScanBlock::Unclosed { stop: cur, at_eof: false };
        }
        let body_start = margin.strip_indent(src, line_end, prefix.post_quote_indent);
        let content = &src[body_start..line_end];
        if content.trim_matches([' ', '\t']) == closer {
            if body.is_empty() {
                return ScanBlock::Empty;
            }
            blanks.push(after_q..line_end);
            return ScanBlock::Closed { opener, blanks, body, end: next_line };
        }
        if opens_code_fence(content) {
            return ScanBlock::Unclosed { stop: cur, at_eof: false };
        }
        blanks.push(after_q..line_end);
        body.push(body_start..line_end);
        cur = next_line;
    }
    ScanBlock::Unclosed { stop: limit, at_eof: limit == src.len() }
}

fn hits_html_block(html_blocks: &[Range<usize>], start: usize, end: usize) -> bool {
    let i = html_blocks.partition_point(|hb| hb.end <= start);
    html_blocks.get(i).is_some_and(|hb| hb.start < end)
}

/// Returns `(line_end, next_line_start)` for the line starting at `start` within `limit`,
/// treating `\r\n`, `\n`, and standalone `\r` as line endings (CommonMark §2.1).
fn next_line_bounds(src: &str, start: usize, limit: usize) -> (usize, usize) {
    let bytes = src.as_bytes();
    let mut j = start;
    while j < limit && bytes[j] != b'\n' && bytes[j] != b'\r' {
        j += 1;
    }
    let next = if j < limit {
        if bytes[j] == b'\r' && j + 1 < limit && bytes[j + 1] == b'\n' { j + 2 } else { j + 1 }
    } else {
        limit
    };
    (j, next)
}

/// The place after the `>` markers of a line. Tab stops count from the start of the line.
#[derive(Clone, Copy)]
struct Margin {
    pos: usize,
    col: usize,
    /// A `>` consumes one column of a following tab. If the tab spans more columns,
    /// `pos` still points at the tab and indentation starts at `col + 1`.
    indent_col: usize,
}

impl Margin {
    /// The columns of the spaces and tabs before the text of the line, which ends at `end`.
    fn indent(self, src: &str, end: usize) -> usize {
        let mut col = self.col;
        for &b in &src.as_bytes()[self.pos..end] {
            let Some(next) = after_blank(b, col) else { break };
            col = next;
        }
        col.saturating_sub(self.indent_col)
    }

    /// Strips up to `max_cols` columns of leading spaces/tabs. A tab that overshoots stays.
    fn strip_indent(self, src: &str, end: usize, max_cols: usize) -> usize {
        let (mut i, mut col) = (self.pos, self.col);
        while i < end
            && let Some(next) = after_blank(src.as_bytes()[i], col)
            && next <= self.indent_col + max_cols
        {
            (i, col) = (i + 1, next);
        }
        i
    }
}

/// Strips the leading `>` markers of `prefix` (each with optional single space), allowing up to
/// `pre_quote_indent + 3` leading columns before the first `>` and 3 before the others.
fn strip_quotes(src: &str, start: usize, end: usize, prefix: Prefix) -> Option<Margin> {
    let bytes = src.as_bytes();
    let (mut i, mut col, mut indent_col) = (start, 0usize, 0usize);
    for q in 0..prefix.quote_depth {
        let max_col = indent_col + 3 + if q == 0 { prefix.pre_quote_indent } else { 0 };
        while i < end
            && let Some(next) = after_blank(bytes[i], col)
            && next <= max_col
        {
            (i, col) = (i + 1, next);
        }
        if i >= end || bytes[i] != b'>' {
            return None;
        }
        (i, col) = (i + 1, col + 1);
        indent_col = col;
        if i < end
            && let Some(next) = after_blank(bytes[i], col)
        {
            indent_col += 1;
            if next == indent_col {
                (i, col) = (i + 1, next);
            }
        }
    }
    Some(Margin { pos: i, col, indent_col })
}

/// The column after `b` at column `col`, when `b` is a space or a tab (tab stops every 4 columns).
fn after_blank(b: u8, col: usize) -> Option<usize> {
    match b {
        b' ' => Some(col + 1),
        b'\t' => Some((col / 4 + 1) * 4),
        _ => None,
    }
}

/// The column of `pos` in the line that starts at `line_start`.
fn column(src: &str, line_start: usize, pos: usize) -> usize {
    src[line_start..pos].chars().fold(0, |col, c| if c == '\t' { (col / 4 + 1) * 4 } else { col + 1 })
}

/// Whether `line` opens a CommonMark fenced code block (0–3 spaces, then `>= 3` backticks with
/// no backticks in the info string, or `>= 3` tildes).
fn opens_code_fence(line: &str) -> bool {
    let bytes = line.as_bytes();
    let i = bytes.iter().take(3).take_while(|&&b| b == b' ').count();
    let Some(&ch @ (b'`' | b'~')) = bytes.get(i) else { return false };
    let n = bytes[i..].iter().take_while(|&&b| b == ch).count();
    n >= 3 && (ch == b'~' || !bytes[i + n..].contains(&b'`'))
}

#[cfg(test)]
#[path = "display_tests.rs"]
mod tests;
