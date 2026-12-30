//! Filters HTML comments out of the event stream for [`super::super::Dialect::hide_html_comments`].
//!
//! `rune-markdown` sets block boundaries first. Keep both boundary events even when a comment
//! fills an entire block. This preserves separate lists and keeps later text out of footnotes.
//! Comments in code arrive as text events. See [`html_comments`] for the rules inside HTML blocks.

use std::borrow::Cow;
use std::collections::VecDeque;
use std::iter::Peekable;
use std::ops::Range;

use rune_markdown::{Event, Tag};

use super::super::Dialect;
use super::super::task::active_box;
use super::details::find_tag_end;

type Ev<'a> = (Event<'a>, Range<usize>);

pub(super) const BLANK: [char; 2] = [' ', '\t'];

pub(in crate::markdown) struct HideComments<'a, I: Iterator<Item = Ev<'a>>> {
    src: &'a str,
    inner: Peekable<I>,
    /// Remaining events in the current HTML block.
    queue: VecDeque<Ev<'a>>,
    on: bool,
    /// True until the first visible text on a line.
    line_start: bool,
    /// Byte offset of the text after the current item's `[~]` marker.
    box_end: usize,
}

/// `src` holds the original bytes, even where the parser reads a masked copy.
pub(in crate::markdown) fn hide_comments<'a, I: Iterator<Item = Ev<'a>>>(
    src: &'a str,
    inner: I,
    dialect: Dialect,
) -> HideComments<'a, I> {
    HideComments {
        src,
        inner: inner.peekable(),
        queue: VecDeque::new(),
        on: dialect.hide_html_comments,
        line_start: false,
        box_end: 0,
    }
}

impl<'a, I: Iterator<Item = Ev<'a>>> Iterator for HideComments<'a, I> {
    type Item = Ev<'a>;

    fn next(&mut self) -> Option<Ev<'a>> {
        if !self.on {
            return self.inner.next();
        }
        if let Some(ev) = self.queue.pop_front() {
            return Some(ev);
        }
        // A comment was left out just before the event being read.
        let mut hidden = false;
        loop {
            let (ev, range) = self.inner.next()?;
            match ev {
                _ if is_comment(&ev) => hidden = true,
                Event::Start(Tag::HtmlBlock) => {
                    self.read_block();
                    return Some((ev, range));
                }
                Event::Text(_) if range.end <= self.box_end => return Some((ev, range)),
                Event::Text(t) => {
                    // Trim spaces that a comment kept at the start or end of a line.
                    let start = if hidden && self.line_start { t.len() - t.trim_start_matches(BLANK).len() } else { 0 };
                    let mut end = t.len();
                    if t.ends_with(BLANK) {
                        let mut before_comment = false;
                        while self.inner.next_if(|(ev, _)| is_comment(ev)).is_some() {
                            before_comment = true;
                        }
                        if before_comment && matches!(self.inner.peek(), Some((Event::SoftBreak | Event::HardBreak, _)))
                        {
                            end = t.trim_end_matches(BLANK).len();
                        }
                    }
                    if start >= end && !t.is_empty() {
                        hidden = true;
                        continue;
                    }
                    self.line_start = false;
                    let (t, range) = part(t, &range, start..end);
                    return Some((Event::Text(t), range));
                }
                ev => {
                    if matches!(ev, Event::Start(Tag::Item)) {
                        self.box_end = active_box(self.src, range.start).map_or(0, |(_, text_at)| text_at);
                    }
                    self.line_start = matches!(
                        ev,
                        Event::Start(Tag::Paragraph | Tag::Heading { .. } | Tag::TableCell | Tag::Item)
                            | Event::TaskListMarker(_)
                            | Event::SoftBreak
                            | Event::HardBreak
                    );
                    return Some((ev, range));
                }
            }
        }
    }
}

impl<'a, I: Iterator<Item = Ev<'a>>> HideComments<'a, I> {
    /// Read the whole block so we can hide comments that span lines.
    /// Skip lines that contain only comments and whitespace.
    fn read_block(&mut self) {
        self.line_start = false;
        while let Some(line) = self.inner.next_if(|(ev, _)| matches!(ev, Event::Html(_))) {
            self.queue.push_back(line);
        }
        let has_comment = self.queue.iter().any(|(ev, _)| matches!(ev, Event::Html(t) if t.contains("<!--")));
        if !has_comment {
            return;
        }
        let lines: Vec<(Cow<'a, str>, Range<usize>)> = self
            .queue
            .drain(..)
            .filter_map(|(ev, range)| if let Event::Html(t) = ev { Some((t, range)) } else { None })
            .collect();
        let html: String = lines.iter().map(|(t, _)| &**t).collect();
        let found = html_comments(&html);
        let mut next = 0;
        // Track whether the line is still empty and whether we hid a comment on it.
        let (mut fresh, mut cut) = (true, false);
        let mut line_at = 0;
        for (t, range) in lines {
            let line = line_at..line_at + t.len();
            line_at = line.end;
            let mut at = line.start;
            while at < line.end {
                while found.get(next).is_some_and(|c| c.end <= at) {
                    next += 1;
                }
                let end = match found.get(next) {
                    Some(c) if c.start <= at => {
                        cut = true;
                        at = c.end.min(line.end);
                        continue;
                    }
                    Some(c) => c.start.min(line.end),
                    None => line.end,
                };
                let shown = &html[at..end];
                let kept = shown.trim_start_matches(BLANK);
                let start = if fresh && (cut || (end < line.end && kept.is_empty())) { end - kept.len() } else { at };
                let is_rest_of_line = matches!(&html[start..end], "" | "\n");
                if !(fresh && is_rest_of_line && (cut || start == end)) {
                    let (t, range) = part(t.clone(), &range, start - line.start..end - line.start);
                    self.queue.push_back((Event::Html(t), range));
                    fresh = false;
                }
                if shown.ends_with('\n') {
                    (fresh, cut) = (true, false);
                }
                at = end;
            }
        }
    }
}

/// The parser emits only whole comments as inline HTML.
fn is_comment(ev: &Event<'_>) -> bool {
    matches!(ev, Event::InlineHtml(t) if t.starts_with("<!--"))
}

/// Return part of an event and its source range. If the parser changed the byte count
/// (for example, by replacing `\0`), keep the full range for each part.
pub(super) fn part<'a>(t: Cow<'a, str>, range: &Range<usize>, at: Range<usize>) -> (Cow<'a, str>, Range<usize>) {
    if at == (0..t.len()) {
        return (t, range.clone());
    }
    let source = if range.len() == t.len() { range.start + at.start..range.start + at.end } else { range.clone() };
    let t = match t {
        Cow::Borrowed(t) => Cow::Borrowed(&t[at]),
        Cow::Owned(t) => Cow::Owned(t[at].to_owned()),
    };
    (t, source)
}

/// Whether the HTML block that starts `html` holds literal text (CommonMark §4.6, start condition 1).
pub(super) fn is_literal(html: &str) -> bool {
    let html = html.trim_start();
    ["<pre", "<script", "<style", "<textarea"].iter().any(|tag| {
        html.get(..tag.len()).is_some_and(|t| t.eq_ignore_ascii_case(tag))
            && html[tag.len()..].chars().next().is_none_or(|c| c == '>' || c.is_ascii_whitespace())
    })
}

/// Returns the UTF-8 byte ranges of comments that [`Dialect::hide_html_comments`] hides.
/// Pass the text of one HTML block without the surrounding quote or list markers.
/// Each range refers to that input. Skip these ranges to find the same tags as
/// [`Markdown::details`](crate::Markdown::details).
///
/// The scanner ignores unclosed comments and comment markers inside quoted attributes.
/// It skips blocks that start with `<pre>`, `<script>`, `<style>` or `<textarea>`.
///
/// ```
/// # use rune_kit_core::markdown::html_comments;
/// assert_eq!(html_comments("<div>a<!-- b --></div>"), [6..16]);
/// assert_eq!(html_comments("<pre><!-- b --></pre>"), []);
/// ```
pub fn html_comments(html: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    if is_literal(html) {
        return found;
    }
    let mut from = 0;
    // A tag without an end is looked for once, so malformed HTML is read in one pass.
    let mut tags_end = true;
    while let Some(rel) = html[from..].find('<') {
        let at = from + rel;
        let rest = &html[at..];
        if let Some(text) = rest.strip_prefix("<!--") {
            let len = if text.starts_with('>') {
                5
            } else if text.starts_with("->") {
                6
            } else {
                match text.find("-->") {
                    Some(end) => 4 + end + 3,
                    None => break,
                }
            };
            found.push(at..at + len);
            from = at + len;
            continue;
        }
        from = at + 1;
        let is_tag = rest[1..].trim_start_matches('/').starts_with(|c: char| c.is_ascii_alphabetic());
        if is_tag && tags_end {
            match find_tag_end(html, from) {
                Some(end) => from = end + 1,
                None => tags_end = false,
            }
        }
    }
    found
}
