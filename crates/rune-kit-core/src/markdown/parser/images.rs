//! Reads `<img>` and `<picture>` as images for [`super::super::Dialect::html_images`].
//!
//! Once `rune-markdown` sets block boundaries, emit the same events for HTML and Markdown
//! images. Both then use the same code for layout, search and source mapping. Keep the start
//! and end events even when the HTML block has no visible content.

use std::borrow::Cow;
use std::fmt;
use std::ops::Range;

use rune_markdown::{Event, LinkType, Tag, TagEnd};

use super::super::{Block, Dialect};
use super::builder::Builder;
use super::comments::{BLANK, html_comments, is_literal, part};
use super::details::contains_details_or_summary_tag;

type Ev<'a> = (Event<'a>, Range<usize>);

/// Prefix for the address of a `<picture>`.
const PREFIX: &str = "rune-picture:";

/// Omit these pairs of tags when they enclose an HTML image.
const AROUND: [&str; 12] = ["a", "center", "div", "figure", "h1", "h2", "h3", "h4", "h5", "h6", "p", "span"];

/// Image sources in a `<picture>` element parsed with [`Dialect::html_images`].
///
/// Use [`Self::parse`] to read the address passed to [`Markdown::images`](crate::Markdown::images)
/// or stored in [`Block::Image`]. The app chooses which source to load. When HTML images are
/// enabled, Rune escapes URLs in the document that match its internal address format.
///
/// ```
/// # use rune_kit_core::markdown::{Block, Dialect, HtmlPicture, parse_with};
/// let html = "<picture>\n<source media=\"(prefers-color-scheme: dark)\" srcset=\"dark.png\">\n<img src=\"base.png\" alt=\"logo\">\n</picture>";
/// let blocks = parse_with(html, Dialect::new().html_images(true));
/// let [Block::Image { src, alt, .. }] = blocks.as_slice() else { panic!() };
/// assert_eq!(alt, "logo");
/// let picture = HtmlPicture::parse(src).unwrap();
/// assert_eq!(picture.sources[0].media, "(prefers-color-scheme: dark)");
/// assert_eq!(picture.sources[0].srcset, "dark.png");
/// assert_eq!(picture.src, "base.png");
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct HtmlPicture {
    /// The `<source>` elements that have a `srcset`, in document order.
    pub sources: Vec<HtmlSource>,
    /// The `src` of the `<img>`, used when no source matches.
    pub src: String,
}

/// The original attribute values of a `<source>` element in an [`HtmlPicture`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct HtmlSource {
    /// The media query, or an empty string if the element has none.
    pub media: String,
    /// The full `srcset` value. The app decides which candidates it supports.
    pub srcset: String,
}

impl HtmlPicture {
    /// Reads a generated address. Returns `None` for any other image source.
    pub fn parse(address: &str) -> Option<Self> {
        let mut fields = address.strip_prefix(PREFIX)?.split('|').map(|field| {
            let value = field.replace("%7C", "|").replace("%25", "%");
            (escaped(&value) == field).then_some(value)
        });
        let src = fields.next()??;
        let mut sources = Vec::new();
        while let Some(media) = fields.next() {
            sources.push(HtmlSource { media: media?, srcset: fields.next()?? });
        }
        (!sources.is_empty()).then_some(Self { sources, src })
    }
}

/// Writes the address that [`HtmlPicture::parse`] reads.
impl fmt::Display for HtmlPicture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{PREFIX}{}", escaped(&self.src))?;
        for source in &self.sources {
            write!(f, "|{}|{}", escaped(&source.media), escaped(&source.srcset))?;
        }
        Ok(())
    }
}

fn escaped(field: &str) -> String {
    field.replace('%', "%25").replace('|', "%7C")
}

/// Escape the colon if an image source in the document matches a generated address.
/// The decoded path stays the same.
fn written_source(src: Cow<'_, str>) -> Cow<'_, str> {
    match HtmlPicture::parse(&src) {
        Some(_) => Cow::Owned(src.replacen(':', "%3A", 1)),
        None => src,
    }
}

/// Adapt the event stream only when the app enables HTML images.
pub(in crate::markdown) enum HtmlImages<'a, I> {
    Off(I),
    /// The document has no `<img>`.
    Markdown(I),
    Both(std::vec::IntoIter<Ev<'a>>),
}

pub(in crate::markdown) fn html_images<'a, I: Iterator<Item = Ev<'a>>>(
    src: &str,
    inner: I,
    dialect: Dialect,
) -> HtmlImages<'a, I> {
    if !dialect.html_images {
        HtmlImages::Off(inner)
    } else if tag_names(src).any(|(_, name)| name.eq_ignore_ascii_case("img")) {
        HtmlImages::Both(Document::read(inner, dialect).events().into_iter())
    } else {
        HtmlImages::Markdown(inner)
    }
}

impl<'a, I: Iterator<Item = Ev<'a>>> Iterator for HtmlImages<'a, I> {
    type Item = Ev<'a>;

    fn next(&mut self) -> Option<Ev<'a>> {
        match self {
            Self::Off(inner) => inner.next(),
            Self::Markdown(inner) => inner.next().map(written),
            Self::Both(events) => events.next(),
        }
    }
}

/// Escape Markdown image URLs that match the internal picture address format.
fn written((mut ev, range): Ev<'_>) -> Ev<'_> {
    if let Event::Start(Tag::Image { dest_url, .. }) = &mut ev {
        *dest_url = written_source(std::mem::take(dest_url));
    }
    (ev, range)
}

/// Text that can start a tag: its offset and its name without the slash.
fn tag_names(src: &str) -> impl Iterator<Item = (usize, &str)> {
    src.match_indices('<').map(|(at, _)| {
        let name = src[at + 1..].trim_start_matches('/');
        let end = name.bytes().position(|b| !b.is_ascii_alphanumeric()).unwrap_or(name.len());
        (at, &name[..end])
    })
}

/// Reparse from before the first tag that might pair with a tag in a later block.
/// Appending a closing tag can hide the opening tag.
pub(super) fn drop_cuts_after_open_tag(b: &mut Builder, src: &str, dialect: Dialect) {
    let pairs = |name: &str| around(name).is_some() || name.eq_ignore_ascii_case("picture");
    if dialect.html_images
        && let Some((open, _)) = tag_names(src).find(|(_, name)| pairs(name))
    {
        b.cuts.retain(|cut| cut.at <= open);
    }
}

/// Whether an image splits the last paragraph into several blocks. A provisional table would
/// replace only the last of them.
pub(super) fn splits_last_block(b: &Builder, dialect: Dialect) -> bool {
    let blocks = b.stack[0].1.iter().zip(&b.block_starts).rev();
    let mut last = blocks.take_while(|(_, start)| b.block_starts.last() == Some(*start));
    dialect.html_images && last.any(|(block, _)| matches!(block, Block::Image { .. }))
}

fn around(name: &str) -> Option<usize> {
    AROUND.iter().position(|a| a.eq_ignore_ascii_case(name))
}

/// Tags that affect image parsing.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Img,
    Picture,
    PictureEnd,
    Source,
    /// An element of [`AROUND`], by index.
    Around(usize),
    AroundEnd(usize),
    Other,
}

/// Attributes that [`HtmlTag::values`] holds, in this order.
const ATTRIBUTES: [&str; 4] = ["src", "alt", "media", "srcset"];
const SRC: usize = 0;
const ALT: usize = 1;
const MEDIA: usize = 2;
const SRCSET: usize = 3;

/// Remember failed searches so unfinished tags do not trigger repeated scans.
#[derive(Default)]
struct Lacks {
    /// No matching single or double quote remains.
    quotes: [bool; 2],
    /// The last tag runs to the end of the block.
    end: bool,
}

/// A complete start or end tag (CommonMark §6.6). Ranges are bytes of its HTML.
struct HtmlTag {
    kind: Kind,
    at: Range<usize>,
    values: [Option<Range<usize>>; 4],
}

impl HtmlTag {
    /// Reads the tag that starts at `from`.
    fn read(html: &str, from: usize, lacks: &mut Lacks) -> Option<Self> {
        let bytes = html.as_bytes();
        let skip = |from: usize, is_part: fn(&u8) -> bool| {
            from + bytes[from..].iter().position(|b| !is_part(b)).unwrap_or(bytes.len() - from)
        };
        let is_end = bytes.get(from + 1) == Some(&b'/');
        let name = from + 1 + usize::from(is_end);
        if !bytes.get(name).is_some_and(u8::is_ascii_alphabetic) {
            return None;
        }
        let mut at = skip(name, |b| b.is_ascii_alphanumeric() || *b == b'-');
        let name = &html[name..at];
        let kind = match (around(name), is_end) {
            (Some(n), false) => Kind::Around(n),
            (Some(n), true) => Kind::AroundEnd(n),
            (None, false) if name.eq_ignore_ascii_case("img") => Kind::Img,
            (None, false) if name.eq_ignore_ascii_case("source") => Kind::Source,
            (None, false) if name.eq_ignore_ascii_case("picture") => Kind::Picture,
            (None, true) if name.eq_ignore_ascii_case("picture") => Kind::PictureEnd,
            _ => Kind::Other,
        };
        let mut values = [const { None }; 4];
        loop {
            let start = skip(at, u8::is_ascii_whitespace);
            lacks.end = start == bytes.len();
            match bytes.get(start)? {
                b'>' => return Some(Self { kind, at: from..start + 1, values }),
                b'/' if !is_end && bytes.get(start + 1) == Some(&b'>') => {
                    return Some(Self { kind, at: from..start + 2, values });
                }
                b if is_end || start == at || !(b.is_ascii_alphabetic() || matches!(b, b'_' | b':')) => return None,
                _ => {}
            }
            at = skip(start, |b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b':' | b'.' | b'-'));
            let name = &html[start..at];
            let equals = skip(at, u8::is_ascii_whitespace);
            if bytes.get(equals) != Some(&b'=') {
                continue;
            }
            let start = skip(equals + 1, u8::is_ascii_whitespace);
            let value = match *bytes.get(start)? {
                quote @ (b'"' | b'\'') => {
                    let lacks = &mut lacks.quotes[usize::from(quote == b'"')];
                    let len = if *lacks { None } else { html[start + 1..].find(char::from(quote)) };
                    *lacks = len.is_none();
                    start + 1..start + 1 + len?
                }
                _ => {
                    let is_bare = |b: &u8| !b.is_ascii_whitespace() && !matches!(b, b'"' | b'\'' | b'=' | b'<' | b'>' | b'`');
                    start..skip(start, is_bare)
                }
            };
            let is_quoted = value.start > start;
            if value.is_empty() && !is_quoted {
                return None;
            }
            at = value.end + usize::from(is_quoted);
            // HTML keeps the first of two attributes with the same name.
            if let Some(n) = ATTRIBUTES.iter().position(|a| a.eq_ignore_ascii_case(name)) {
                values[n].get_or_insert(value);
            }
        }
    }
}

/// A line's offset in [`Html::text`], its text without quote and list markers, and its source range.
type HtmlLine<'a> = (usize, Cow<'a, str>, Range<usize>);

/// An HTML block, or a single tag or comment in a line of text.
struct Html<'a> {
    text: Cow<'a, str>,
    lines: Vec<HtmlLine<'a>>,
    /// The source ranges of the block's boundary events, or `None` in a line of text.
    block: Option<[Range<usize>; 2]>,
    edits: Vec<Edit<'a>>,
}

/// Leaves out a range of [`Html::text`], or shows an image there.
struct Edit<'a> {
    at: Range<usize>,
    image: Option<Image<'a>>,
}

struct Image<'a> {
    src: Cow<'a, str>,
    alt: Vec<(Cow<'a, str>, Range<usize>)>,
    range: Range<usize>,
}

impl<'a> Html<'a> {
    /// The lines of `range`, with their source ranges.
    fn parts(&self, range: Range<usize>) -> impl Iterator<Item = (Cow<'a, str>, Range<usize>)> {
        let first = self.lines.partition_point(|(at, text, _)| at + text.len() <= range.start);
        let lines = self.lines[first..].iter().take_while(move |(at, ..)| *at < range.end);
        lines.map(move |(at, text, source)| {
            let from = range.start.max(*at) - at;
            let to = range.end.min(at + text.len()) - at;
            part(text.clone(), source, from..to)
        })
    }

    fn source(&self, range: Range<usize>) -> Range<usize> {
        let mut all = self.parts(range).map(|(_, source)| source);
        let first = all.next().unwrap_or_default();
        first.start..all.last().unwrap_or(first).end
    }
}

enum Piece<'a> {
    Event(Ev<'a>),
    Html(Html<'a>),
    /// Space inside a `<picture>`.
    Nothing,
}

/// A tag and where it is.
struct Found {
    piece: usize,
    tag: HtmlTag,
    /// Only space, comments and block boundaries separate the tag from the one before it.
    follows: bool,
    /// The quote, list item, table cell or footnote around the tag. Later ones have higher numbers.
    container: usize,
}

#[derive(Default)]
struct Document<'a> {
    reads_details: bool,
    pieces: Vec<Piece<'a>>,
    tags: Vec<Found>,
}

impl<'a> Document<'a> {
    fn read(mut events: impl Iterator<Item = Ev<'a>>, dialect: Dialect) -> Self {
        let mut all = Self { reads_details: dialect.details, ..Self::default() };
        let (mut containers, mut last_container) = (vec![0], 0);
        let mut follows = false;
        while let Some((ev, range)) = events.next() {
            match &ev {
                Event::Start(Tag::HtmlBlock) => {
                    all.read_block(&mut events, range, &mut follows, containers.last().copied().unwrap_or(0));
                    continue;
                }
                Event::InlineHtml(t) => {
                    let text = t.clone();
                    if !text.starts_with("<!--") {
                        let tag = HtmlTag::read(&text, 0, &mut Lacks::default());
                        let container = containers.last().copied().unwrap_or(0);
                        let is_tag = tag.is_some();
                        all.tags.extend(tag.map(|tag| Found { piece: all.pieces.len(), tag, follows, container }));
                        follows = is_tag;
                    }
                    let lines = vec![(0, text.clone(), range)];
                    all.pieces.push(Piece::Html(Html { text, lines, block: None, edits: Vec::new() }));
                    continue;
                }
                Event::Text(t) => follows &= t.trim_ascii().is_empty(),
                Event::SoftBreak | Event::HardBreak | Event::Start(Tag::Paragraph) | Event::End(TagEnd::Paragraph) => {}
                Event::Start(Tag::BlockQuote(_) | Tag::Item | Tag::TableCell | Tag::FootnoteDefinition(_)) => {
                    last_container += 1;
                    containers.push(last_container);
                    follows = false;
                }
                Event::End(TagEnd::BlockQuote(_) | TagEnd::Item | TagEnd::TableCell | TagEnd::FootnoteDefinition) => {
                    containers.pop();
                    follows = false;
                }
                _ => follows = false,
            }
            all.pieces.push(Piece::Event(written((ev, range))));
        }
        all
    }

    fn read_block(
        &mut self,
        events: &mut impl Iterator<Item = Ev<'a>>,
        start: Range<usize>,
        follows: &mut bool,
        container: usize,
    ) {
        let mut text = String::new();
        let mut lines = Vec::new();
        let mut end = start.end..start.end;
        for (ev, range) in events {
            let Event::Html(line) = ev else {
                end = range;
                break;
            };
            lines.push((text.len(), line.clone(), range));
            text.push_str(&line);
        }
        let mut lacks = Lacks::default();
        let mut comments = html_comments(&text).into_iter().peekable();
        let is_blank = |range: Range<usize>| text[range].trim_ascii().is_empty();
        // `from` marks the end of the last tag or comment. Resume the search at `at`.
        let (mut from, mut at) = (0, 0);
        // Leave literal blocks such as `<pre>` intact.
        lacks.end = is_literal(&text);
        while !lacks.end
            && let Some(next) = text[at..].find('<').map(|n| at + n)
        {
            if let Some(comment) = comments.next_if(|c| c.start <= next) {
                *follows &= is_blank(from..comment.start.max(from));
                from = comment.end.max(from);
                at = comment.end.max(at);
            } else if let Some(mut tag) = HtmlTag::read(&text, next, &mut lacks) {
                // Sections are read line by line, even in an attribute that spans lines.
                let is_section = |line| contains_details_or_summary_tag(line);
                if self.reads_details && text[tag.at.clone()].lines().skip(1).any(is_section) {
                    tag.kind = Kind::Other;
                }
                *follows &= is_blank(from..next);
                from = tag.at.end;
                at = from;
                self.tags.push(Found { piece: self.pieces.len(), tag, follows: *follows, container });
                *follows = true;
            } else {
                at = next + 1;
            }
        }
        *follows &= is_blank(from..text.len());
        let text = Cow::Owned(text);
        self.pieces.push(Piece::Html(Html { text, lines, block: Some([start, end]), edits: Vec::new() }));
    }

    fn html(&self, tag: &Found) -> &Html<'a> {
        match &self.pieces[tag.piece] {
            Piece::Html(html) => html,
            _ => unreachable!("a tag is in HTML"),
        }
    }

    fn value(&self, tag: &Found, attribute: usize) -> Option<&str> {
        let range = tag.tag.values[attribute].clone()?;
        Some(&self.html(tag).text[range])
    }

    /// Return the image starting at `first` and the index of its last tag. Accept an `<img>`
    /// with a `src` or a `<picture>` with zero or more `<source>` elements followed by one `<img>`.
    fn image(&self, first: usize) -> Option<(Image<'a>, usize)> {
        let mut sources = Vec::new();
        let mut img = None;
        let mut last = first;
        loop {
            let tag = self.tags.get(last)?;
            match tag.tag.kind {
                _ if last > first && !tag.follows => return None,
                Kind::Picture if last == first => {}
                Kind::Source if last > first && img.is_none() => {
                    if let Some(srcset) = self.value(tag, SRCSET) {
                        let media = self.value(tag, MEDIA).unwrap_or_default();
                        sources.push(HtmlSource { media: media.to_owned(), srcset: srcset.to_owned() });
                    }
                }
                Kind::Img if img.is_none() => {
                    img = Some((tag, self.value(tag, SRC)?.trim_ascii()));
                    if last == first {
                        break;
                    }
                }
                Kind::PictureEnd if img.is_some() => break,
                _ => return None,
            }
            last += 1;
        }
        let (img, src) = img?;
        let src = Cow::Owned(src.to_owned());
        let src = match sources.is_empty() {
            true => written_source(src),
            false => Cow::Owned(HtmlPicture { sources, src: src.into_owned() }.to_string()),
        };
        let mut alt = Vec::new();
        for (text, source) in self.html(img).parts(img.tag.values[ALT].clone().unwrap_or_default()) {
            push_without_breaks(&mut alt, &text, &source);
        }
        let ends = [&self.tags[first], &self.tags[last]].map(|t| self.html(t).source(t.tag.at.clone()));
        Some((Image { src, alt, range: ends[0].start..ends[1].end }, last))
    }

    /// Find images and their enclosing tags, then emit the document events.
    fn events(mut self) -> Vec<Ev<'a>> {
        // Open tags of each element: the tag and how many images came before it.
        let mut open: [Vec<(usize, usize)>; AROUND.len()] = Default::default();
        let mut images = 0;
        let mut next = 0;
        while let Some(found) = self.tags.get(next) {
            let first = next;
            next += 1;
            if let Some((image, last)) = self.image(first) {
                images += 1;
                next = last + 1;
                self.show(image, first, last);
                continue;
            }
            match found.tag.kind {
                Kind::Around(n) => open[n].push((first, images)),
                Kind::AroundEnd(n) => {
                    let container = found.container;
                    // A tag inside a container cannot pair with one outside.
                    while open[n].pop_if(|(tag, _)| self.tags[*tag].container > container).is_some() {}
                    let pair = open[n].pop_if(|(tag, _)| self.tags[*tag].container == container);
                    if let Some((start, before)) = pair
                        && before < images
                    {
                        self.hide(start);
                        self.hide(first);
                    }
                }
                _ => {}
            }
        }
        self.write()
    }

    fn edit(&mut self, piece: usize, at: Range<usize>, image: Option<Image<'a>>) {
        if let Piece::Html(html) = &mut self.pieces[piece] {
            html.edits.push(Edit { at, image });
        }
    }

    fn hide(&mut self, tag: usize) {
        let (piece, at) = (self.tags[tag].piece, self.tags[tag].tag.at.clone());
        self.edit(piece, at, None);
    }

    /// Replaces the tags from `first` to `last` and the space between them with an image.
    fn show(&mut self, image: Image<'a>, first: usize, last: usize) {
        let [(from, start), (to, end)] =
            [first, last].map(|n| &self.tags[n]).map(|t| (t.piece, t.tag.at.clone()));
        let mut image = Some(image);
        for piece in from..=to {
            match &self.pieces[piece] {
                Piece::Html(html) => {
                    let start = if piece == from { start.start } else { 0 };
                    let end = if piece == to { end.end } else { html.text.len() };
                    self.edit(piece, start..end, image.take());
                }
                Piece::Event((Event::Text(_) | Event::SoftBreak | Event::HardBreak, _)) => {
                    self.pieces[piece] = Piece::Nothing;
                }
                _ => {}
            }
        }
    }

    fn write(self) -> Vec<Ev<'a>> {
        let mut out = Vec::new();
        // Trim whitespace left by a hidden tag at the start of a line.
        let (mut line_start, mut cut) = (false, false);
        for piece in self.pieces {
            match piece {
                Piece::Nothing => {}
                Piece::Html(html) if html.block.is_some() => {
                    html.write_block(&mut out);
                    (line_start, cut) = (false, false);
                }
                Piece::Html(mut html) => match html.edits.pop() {
                    Some(Edit { image: Some(image), .. }) => {
                        image.write(&mut out);
                        (line_start, cut) = (false, false);
                    }
                    Some(_) => cut = line_start,
                    None => {
                        out.extend(html.lines.pop().map(|(_, t, range)| (Event::InlineHtml(t), range)));
                        (line_start, cut) = (false, false);
                    }
                },
                Piece::Event((Event::Text(t), range)) if cut => {
                    let start = t.len() - t.trim_start_matches(BLANK).len();
                    if start < t.len() {
                        let end = t.len();
                        let (t, range) = part(t, &range, start..end);
                        out.push((Event::Text(t), range));
                        (line_start, cut) = (false, false);
                    }
                }
                Piece::Event(ev) => {
                    line_start = matches!(
                        ev.0,
                        Event::Start(Tag::Paragraph | Tag::Heading { .. } | Tag::TableCell | Tag::Item)
                            | Event::TaskListMarker(_)
                            | Event::SoftBreak
                            | Event::HardBreak
                    );
                    cut = false;
                    out.push(ev);
                }
            }
        }
        out
    }
}

impl<'a> Html<'a> {
    fn write_block(mut self, out: &mut Vec<Ev<'a>>) {
        let Some([start, end]) = self.block.take() else { return };
        out.push((Event::Start(Tag::HtmlBlock), start));
        if self.edits.is_empty() {
            out.extend(self.lines.into_iter().map(|(_, line, range)| (Event::Html(line), range)));
        } else {
            let mut edits = std::mem::take(&mut self.edits);
            edits.sort_by_key(|edit| edit.at.start);
            let mut line = Line { is_empty: true, ..Line::default() };
            let mut from = 0;
            for Edit { at, image } in edits {
                self.write_text(from..at.start, &mut line, out);
                from = at.end;
                line.is_cut = true;
                if let Some(image) = image {
                    image.write(out);
                    line = Line { is_empty: true, is_cut: true, is_after_image: true, gap: None };
                }
            }
            self.write_text(from..self.text.len(), &mut line, out);
        }
        out.push((Event::End(TagEnd::HtmlBlock), end));
    }

    /// Write the text between two edits. Drop indentation and lines containing only hidden tags.
    fn write_text(&self, range: Range<usize>, line: &mut Line, out: &mut Vec<Ev<'a>>) {
        for (text, source) in self.parts(range) {
            let start = if line.is_empty { text.len() - text.trim_start_matches(BLANK).len() } else { 0 };
            let is_break = matches!(&text[start..], "\n" | "\r\n" | "\r");
            if line.is_empty && (start == text.len() || (is_break && line.is_cut)) {
                if line.is_after_image {
                    line.gap.get_or_insert(source);
                } else if is_break {
                    line.is_cut = false;
                }
                continue;
            }
            // Preserve a gap after an image as a soft break.
            if let Some(gap) = line.gap.take() {
                out.push((Event::SoftBreak, gap));
            } else if line.is_after_image && start > 0 {
                out.push((Event::SoftBreak, part(text.clone(), &source, 0..start).1));
            }
            let end = text.len();
            let (text, source) = part(text, &source, start..end);
            let is_ended = text.ends_with(['\n', '\r']);
            out.push((Event::Html(text), source));
            *line = Line { is_empty: is_ended, is_cut: line.is_cut && !is_ended, ..Line::default() };
        }
    }
}

/// How far [`Html::write_text`] has written a line.
#[derive(Default)]
struct Line {
    is_empty: bool,
    /// A tag or image of this line was left out of its text.
    is_cut: bool,
    is_after_image: bool,
    /// The first space after an image.
    gap: Option<Range<usize>>,
}

impl<'a> Image<'a> {
    fn write(self, out: &mut Vec<Ev<'a>>) {
        let Self { src, alt, range } = self;
        let empty = Cow::Borrowed("");
        let tag = Tag::Image { link_type: LinkType::Inline, dest_url: src, title: empty.clone(), id: empty };
        out.push((Event::Start(tag), range.clone()));
        out.extend(alt.into_iter().map(|(text, range)| (Event::Text(text), range)));
        out.push((Event::End(TagEnd::Image), range));
    }
}

/// Add part of a description. A line break in an attribute becomes a space.
fn push_without_breaks<'a>(out: &mut Vec<(Cow<'a, str>, Range<usize>)>, text: &Cow<'a, str>, source: &Range<usize>) {
    let mut from = 0;
    while from < text.len() {
        let end = text[from..].find(['\n', '\r']).map_or(text.len(), |n| from + n);
        if from < end {
            out.push(part(text.clone(), source, from..end));
        }
        from = end;
        if from < text.len() {
            from += if text[end..].starts_with("\r\n") { 2 } else { 1 };
            out.push((Cow::Borrowed(" "), part(text.clone(), source, end..from).1));
        }
    }
}
