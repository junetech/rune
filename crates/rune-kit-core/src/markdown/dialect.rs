//! Parse-time Markdown dialect options ([`Dialect`]) and their [`Markdown`] builder switches.

use super::Markdown;

/// Parse-time dialect options for [`Markdown`], [`parse_with`](super::parse_with),
/// [`parse_cached_with`](super::parse_cached_with), [`find_with`](super::find_with) and
/// [`Rendered::new_with`](super::Rendered::new_with).
///
/// Defaults match [`Markdown::new`]: bare URL autolinking on (`autolink(true)`), CommonMark soft
/// breaks (`hard_breaks(false)`), raw HTML dropped (`html_as_text(false)`), and inline `$…$`
/// math rejecting any following ASCII word character, `(`, or `{` (`math_allow_suffix(false)`).
///
/// ```
/// # use rune_kit_core::markdown::{Case, Dialect, find_with};
/// let dialect = Dialect::new().html_as_text(true);
/// let matches = find_with("Replace <name> with **it**.", "<name>", Case::Sensitive, dialect);
/// assert_eq!(matches, vec![vec![8..14]]);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Dialect {
    pub(super) autolink: bool,
    pub(super) autolink_code: bool,
    pub(super) hard_breaks: bool,
    pub(super) html_as_text: bool,
    pub(super) html_breaks: bool,
    pub(super) math_allow_suffix: bool,
    pub(super) alerts: bool,
    pub(super) details: bool,
    pub(super) footnotes: bool,
    pub(super) hide_html_comments: bool,
    pub(super) single_tilde: bool,
    pub(super) commonmark_list_interrupts: bool,
    pub(super) footnote_links: bool,
    pub(super) html_images: bool,
}

impl Default for Dialect {
    fn default() -> Self {
        Self::new()
    }
}

impl Dialect {
    /// Default Markdown dialect: `autolink(true)`, `autolink_code(false)`, `hard_breaks(false)`,
    /// `html_as_text(false)`, `math_allow_suffix(false)`.
    pub const fn new() -> Self {
        Self {
            autolink: true,
            autolink_code: false,
            hard_breaks: false,
            html_as_text: false,
            html_breaks: false,
            math_allow_suffix: false,
            alerts: false,
            details: false,
            footnotes: false,
            hide_html_comments: false,
            single_tilde: false,
            commonmark_list_interrupts: false,
            footnote_links: false,
            html_images: false,
        }
    }

    /// Whether bare `https://…`, `http://…` and `www.…` URLs are autolinked (`true` by default;
    /// see [`Markdown::autolink`]).
    pub const fn autolink(mut self, on: bool) -> Self {
        self.autolink = on;
        self
    }

    /// Whether `https://…` and `http://…` URLs inside inline code spans are autolinked (`false`
    /// by default; see [`Markdown::autolink_code`]).
    pub const fn autolink_code(mut self, on: bool) -> Self {
        self.autolink_code = on;
        self
    }

    /// Whether CommonMark soft line breaks render as line breaks (`false` by default; see
    /// [`Markdown::hard_breaks`]).
    pub const fn hard_breaks(mut self, on: bool) -> Self {
        self.hard_breaks = on;
        self
    }

    /// Whether raw HTML draws as literal text instead of being dropped (`false` by default; see
    /// [`Markdown::html_as_text`]).
    pub const fn html_as_text(mut self, on: bool) -> Self {
        self.html_as_text = on;
        self
    }

    /// Whether inline `$…$` math allows an immediately following non-digit ASCII suffix such as
    /// `$(2+1)$D` or `$n$th` (`false` by default; see [`Markdown::math_allow_suffix`]).
    pub const fn math_allow_suffix(mut self, on: bool) -> Self {
        self.math_allow_suffix = on;
        self
    }

    /// Whether GitHub-style block-quote alerts (`> [!NOTE]`, `> [!TIP]`, `> [!IMPORTANT]`,
    /// `> [!WARNING]`, `> [!CAUTION]`) are parsed and drawn with a title and per-kind colour
    /// (`false` by default; see [`Markdown::alerts`]).
    pub const fn alerts(mut self, on: bool) -> Self {
        self.alerts = on;
        self
    }

    /// Whether HTML `<details>`/`<summary>` blocks are parsed as collapsible Markdown sections
    /// (`false` by default; see [`Markdown::details`]). Other raw HTML stays dropped unless
    /// [`Self::html_as_text`] is also enabled.
    pub const fn details(mut self, on: bool) -> Self {
        self.details = on;
        self
    }

    /// Whether inline HTML `<br>`, `<br/>`, and `<br />` tags (in any ASCII case) break the line
    /// (`false` by default; see [`Markdown::html_breaks`]). Other raw HTML stays dropped unless
    /// [`Self::html_as_text`] is also enabled.
    pub const fn html_breaks(mut self, on: bool) -> Self {
        self.html_breaks = on;
        self
    }

    /// Whether footnote references (`[^label]`) and definitions (`[^label]: …`) are parsed,
    /// numbered in superscript in order of first use, and listed under a trailing rule (`false` by
    /// default; see [`Markdown::footnotes`]).
    pub const fn footnotes(mut self, on: bool) -> Self {
        self.footnotes = on;
        self
    }

    /// Hides HTML comments even when [`Self::html_as_text`] shows other HTML.
    /// Off by default. See [`Markdown::hide_html_comments`].
    pub const fn hide_html_comments(mut self, on: bool) -> Self {
        self.hide_html_comments = on;
        self
    }

    /// Enables strikethrough with a single tilde on each side. Off by default.
    /// See [`Markdown::single_tilde`].
    pub const fn single_tilde(mut self, on: bool) -> Self {
        self.single_tilde = on;
        self
    }

    /// Applies the CommonMark rule for ordered lists that interrupt a paragraph.
    /// Off by default. See [`Markdown::commonmark_list_interrupts`].
    pub const fn commonmark_list_interrupts(mut self, on: bool) -> Self {
        self.commonmark_list_interrupts = on;
        self
    }

    /// Links footnotes and their references in both directions. Off by default.
    /// Requires [`Self::footnotes`]. See [`Markdown::footnote_links`].
    pub const fn footnote_links(mut self, on: bool) -> Self {
        self.footnote_links = on;
        self
    }

    /// Shows HTML `<img>` and `<picture>` elements as images. Off by default.
    /// See [`Markdown::html_images`].
    pub const fn html_images(mut self, on: bool) -> Self {
        self.html_images = on;
        self
    }
}

impl Markdown {
    /// Replaces every parse-time dialect option at once (see [`Dialect`]).
    pub fn dialect(mut self, dialect: Dialect) -> Self {
        self.dialect = dialect;
        self
    }

    /// Whether bare `https://…`, `http://…` and `www.…` URLs in plain text are autolinked
    /// (`true` by default).
    /// Bare email addresses remain plain text. With either setting, `<name@example.org>`
    /// links to `mailto:name@example.org`.
    pub fn autolink(mut self, on: bool) -> Self {
        self.dialect.autolink = on;
        self
    }

    /// Whether `https://…` and `http://…` URLs inside inline code spans are autolinked (`false`
    /// by default).
    ///
    /// Matches both whole-span URLs (`` `https://example.com` ``) and URLs embedded inside inline
    /// code commands or snippets (`` `curl -fsSL https://example.com/install | bash` ``). Matched
    /// URLs keep the calm inline-code monospace pill look at rest and underline in the link hover
    /// colour under the pointer without injecting leading link icons. Explicit outer links
    /// (`` [`https://foo.com`](https://bar.com) ``), fenced and indented code blocks, bare
    /// `www.` domains, non-HTTP(S) schemes, and placeholder URLs (`<id>`, `{id}`, `${id}`,
    /// `$id`, `...`) stay plain.
    pub fn autolink_code(mut self, on: bool) -> Self {
        self.dialect.autolink_code = on;
        self
    }

    /// Renders CommonMark soft line breaks (single newlines inside paragraphs, list items,
    /// block quotes, headings and table cells) as line breaks (`'\n'`) instead of spaces
    /// (`false` by default, following CommonMark).
    ///
    /// Useful for user-typed chat messages where Shift+Return inserts a single newline. Inline
    /// code spans and code blocks are unaffected, a line break immediately after a lifted block
    /// image is still skipped, and [`Self::copy_source`]`(true)` keeps copying the original
    /// source unmodified.
    ///
    /// ```
    /// # use rune_kit_core::{Kit, Markdown};
    /// # let kit = Kit::neutral(true);
    /// let view = Markdown::new("First line\nSecond line")
    ///     .hard_breaks(true)
    ///     .build(&kit);
    /// ```
    pub fn hard_breaks(mut self, on: bool) -> Self {
        self.dialect.hard_breaks = on;
        self
    }

    /// Draws raw HTML as literal text instead of dropping it (`false` by default).
    ///
    /// Inline HTML (`<name>`, `<span>`) draws in its line with the surrounding styles, as if
    /// escaped (any line break inside multi-line inline HTML follows [`Self::hard_breaks`]); an
    /// HTML block (`<div>…</div>`) draws as a paragraph of its lines with its line breaks kept.
    /// Code spans, code blocks and `<…>` autolinks are unaffected, and
    /// [`Self::copy_source`]`(true)` keeps copying the original source verbatim.
    ///
    /// ```
    /// # use rune_kit_core::{Kit, Markdown};
    /// # let kit = Kit::neutral(true);
    /// let view = Markdown::new("Replace <name> with **it**.")
    ///     .html_as_text(true)
    ///     .build(&kit);
    /// ```
    pub fn html_as_text(mut self, on: bool) -> Self {
        self.dialect.html_as_text = on;
        self
    }

    /// Uses Pandoc's `tex_math_dollars` closing-delimiter rule for inline `$…$` math (`false` by
    /// default; applies with the `math` feature).
    ///
    /// Off (the default), a closing `$` rejects any immediately following ASCII word character,
    /// `(`, or `{` (`[A-Za-z0-9_({]`), keeping shell variables and expansions like `$HOME/$USER`,
    /// `$PATH:$HOME`, `$(…)`, `$((…))`, and `${…}` literal.
    /// On, only a following ASCII digit (`[0-9]`) blocks the closing `$`, so ASCII suffixes such
    /// as `$(2+1)$D`, `$n$th`, and `$x$s` parse as inline math with the suffix immediately
    /// adjacent (and stay rendered while streaming), while currency (`$5 and $6`, `$5.00/$6.00`),
    /// opening-delimiter, whitespace, escaping, code-span, and unclosed-math rules stay unchanged.
    /// When enabled, literal shell expressions such as `$HOME/$USER` need backticks or `\$`.
    ///
    /// ```
    /// # use rune_kit_core::{Kit, Markdown};
    /// # let kit = Kit::neutral(true);
    /// let view = Markdown::new("Implement a $(2+1)$D UPPE solver.")
    ///     .math_allow_suffix(true)
    ///     .build(&kit);
    /// ```
    pub fn math_allow_suffix(mut self, on: bool) -> Self {
        self.dialect.math_allow_suffix = on;
        self
    }

    /// Parses and draws GitHub-style block-quote alerts (`> [!NOTE]`, `> [!TIP]`,
    /// `> [!IMPORTANT]`, `> [!WARNING]`, `> [!CAUTION]`) with a title and per-kind rule/title
    /// colour (`false` by default; see [`MarkdownStyle::alert_colors`](super::MarkdownStyle::alert_colors)).
    pub fn alerts(mut self, on: bool) -> Self {
        self.dialect.alerts = on;
        self
    }

    /// Renders inline HTML `<br>`, `<br/>`, and `<br />` tags (in any ASCII case) as line breaks
    /// (`'\n'`) in paragraphs, headings, list items, and table cells (`false` by default).
    ///
    /// Code spans and code blocks stay literal. When [`Self::html_as_text`] is also enabled,
    /// `<br>` breaks the line while other raw HTML tags draw as literal text.
    pub fn html_breaks(mut self, on: bool) -> Self {
        self.dialect.html_breaks = on;
        self
    }

    /// Parses and draws footnote references (`[^label]`) and definitions (`[^label]: …`)
    /// (`false` by default).
    ///
    /// References with a matching definition are numbered from 1 in order of first use as Unicode
    /// superscript digits (repeated references keep their number; undefined references stay as
    /// written). Definitions are collected under a trailing rule as an ordered list in that order,
    /// followed by any unreferenced definitions in source order.
    pub fn footnotes(mut self, on: bool) -> Self {
        self.dialect.footnotes = on;
        self
    }

    /// Links each footnote number to its definition. Off by default.
    /// Enable [`Self::footnotes`] to use this option.
    ///
    /// Each footnote has one return link per linked reference (`↩`, `↩²`, …). Rune appends
    /// these links to the last paragraph. If the footnote ends with another kind of block,
    /// the links get their own paragraph. They have no source range and do not appear in
    /// search results.
    ///
    /// References inside links, image descriptions and formulas do not get links.
    /// If no image matches, `![^label]` shows an exclamation mark followed by the reference.
    /// A table header with a linked reference stays in a paragraph until the delimiter row
    /// is complete.
    ///
    /// Use [`FootnoteLink::parse`](super::FootnoteLink::parse) in [`Self::on_link`] to
    /// identify the destination. The app handles scrolling.
    pub fn footnote_links(mut self, on: bool) -> Self {
        self.dialect.footnote_links = on;
        self
    }

    /// Hides HTML comments (`<!-- … -->`) after the parser splits the document into blocks.
    /// Off by default. [`Self::html_as_text`] and [`Self::details`] still control other HTML.
    ///
    /// A hidden comment can separate two lists or end a footnote. A `<details>` tag inside
    /// the comment cannot open a section. This option leaves unclosed comments and comments
    /// in code intact. It also skips HTML blocks that start with `<pre>`, `<script>`, `<style>`
    /// or `<textarea>`.
    ///
    /// ```
    /// # use rune_kit_core::markdown::{Block, Dialect, parse_with};
    /// let dialect = Dialect::new().html_as_text(true).hide_html_comments(true);
    /// let blocks = parse_with("- a\n<!-- -->\n- b", dialect);
    /// assert!(matches!(blocks.as_slice(), [Block::List { .. }, Block::List { .. }]));
    /// ```
    pub fn hide_html_comments(mut self, on: bool) -> Self {
        self.dialect.hide_html_comments = on;
        self
    }

    /// Enables strikethrough for both `~text~` and `~~text~~`. By default, only `~~text~~` works.
    ///
    /// With this option on, `10~20, 30~40` strikes out `20, 30`. Use `\~` for a literal tilde.
    /// Three or more consecutive tildes do not mark strikethrough. Tildes in code, math and
    /// the `[~]` task marker keep their original meaning. During [streaming](Self::streaming),
    /// strikethrough starts when the closing tilde arrives.
    pub fn single_tilde(mut self, on: bool) -> Self {
        self.dialect.single_tilde = on;
        self
    }

    /// Allows an ordered list to interrupt a paragraph only if it starts at 1, as in CommonMark.
    /// By default, Rune also accepts other starting numbers.
    ///
    /// With this option on, `Total\n14. more` stays in one paragraph. In `Total\n1. more`,
    /// the second line starts a list. Lists after a blank line can start at any number.
    /// This rule does not affect later items in the same list.
    ///
    /// A list can start at any number immediately after a blockquote or footnote definition,
    /// as in cmark-gfm. For example, `> Total\n14. more` starts a list outside the blockquote.
    /// By default, Rune puts the list inside the blockquote.
    pub fn commonmark_list_interrupts(mut self, on: bool) -> Self {
        self.dialect.commonmark_list_interrupts = on;
        self
    }

    /// Shows HTML `<img>` and `<picture>` elements as images after the parser splits the
    /// document into blocks. Off by default. Other HTML still follows [`Self::html_as_text`]
    /// and [`Self::details`].
    ///
    /// An image in a paragraph or HTML block gets its own block. A heading, table cell, link
    /// or `<summary>` shows the alt text. [`Self::images`] receives the `src` of the `<img>`
    /// unless a `<picture>` supplies a `<source>` with a `srcset`. In that case, use
    /// [`HtmlPicture::parse`](super::HtmlPicture::parse) to read the sources and fallback URL.
    /// Rune escapes URLs in the document that match its internal picture address format.
    ///
    /// An `<img>` needs a `src`. A `<picture>` accepts zero or more `<source>` elements followed
    /// by one `<img>`. Rune can still display the `<img>` in an incomplete `<picture>`. It ignores
    /// image tags in code and in HTML blocks that start with `<pre>`, `<script>`, `<style>` or
    /// `<textarea>`.
    ///
    /// Rune hides matching `<a>`, `<center>`, `<div>`, `<figure>`, `<h1>` to `<h6>`, `<p>` and `<span>`
    /// tags around an HTML image. Tags in different quotes, list items, table cells or footnotes
    /// cannot form a pair. Rune strips indentation in HTML blocks with images or hidden tags.
    ///
    /// With [`Self::details`] enabled, text next to a `<details>` or `<summary>` tag keeps its
    /// line breaks and source ranges. If [`Self::html_as_text`] is also enabled, Rune preserves
    /// text next to unmatched `</details>`, `<summary>` and `</summary>` tags outside a section.
    /// This applies even to HTML blocks without images.
    ///
    /// ```
    /// # use rune_kit_core::markdown::{Block, Dialect, parse_with};
    /// let dialect = Dialect::new().html_as_text(true).html_images(true);
    /// let blocks = parse_with("> <p><img src=\"a.png\" alt=\"logo\"></p>\nnext", dialect);
    /// let [Block::Quote(quote), Block::Para(next)] = blocks.as_slice() else { panic!() };
    /// assert!(matches!(quote.as_slice(), [Block::Image { src, .. }] if src == "a.png"));
    /// assert_eq!(next.text, "next");
    /// ```
    pub fn html_images(mut self, on: bool) -> Self {
        self.dialect.html_images = on;
        self
    }
}
