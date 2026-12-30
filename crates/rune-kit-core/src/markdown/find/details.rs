//! Locate collapsible sections in a parsed Markdown document.

use std::ops::Range;

use super::super::parser::QuoteMeta;
use super::super::{Block, BlockMap, Dialect, doc_cached_for_render};
use super::TextStep;

/// A `<details>` section in the rendered document, returned by [`details_sections`].
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetailsSection {
    /// The index passed to the [`Markdown::details`](super::Markdown::details) callbacks.
    /// Indices can have gaps and are valid only for this source and dialect.
    pub index: usize,
    /// Path from the root to this section's [`Block::Quote`], using the same steps as
    /// [`Rendered::place`](super::Rendered::place).
    pub place: Vec<TextStep>,
    /// Summary text without formatting or generated footnote numbers. `None` if the parser
    /// found no summary paragraph.
    pub summary: Option<String>,
    /// The UTF-8 byte range in the source, from `<details>` to the end of `</details>`.
    /// Without a closing tag, the range ends with the last element in the section.
    /// When the parser cannot locate a tag precisely, the range includes its entire HTML chunk.
    pub source: Range<usize>,
}

/// Lists the `<details>` sections of `src` in document order. Footnotes come last.
///
/// Quotes, alerts and collapsible sections all use [`Block::Quote`]. This function reads
/// section metadata from the same parser cache as [`Markdown`](super::Markdown). It returns
/// an empty list when [`Dialect::details`] is off.
///
/// ```
/// # use rune_kit_core::markdown::{Dialect, TextStep, details_sections};
/// let src = "> quote\n\n<details>\n<summary>More</summary>\n\ntext\n\n</details>\n";
/// let sections = details_sections(src, Dialect::new().details(true));
/// assert_eq!(sections.len(), 1);
/// assert_eq!(sections[0].index, 0);
/// assert_eq!(sections[0].place, [TextStep::Block(1)]);
/// assert_eq!(sections[0].summary.as_deref(), Some("More"));
/// assert_eq!(&src[sections[0].source.clone()], &src[9..src.len() - 1]);
/// ```
pub fn details_sections(src: &str, dialect: Dialect) -> Vec<DetailsSection> {
    let mut out = Vec::new();
    if dialect.details {
        let ((blocks, _, _, _, maps), _) = doc_cached_for_render(src, dialect, None, false);
        collect(src, &blocks, &maps, &mut Vec::new(), &mut out);
    }
    out
}

fn collect(
    src: &str,
    blocks: &[Block],
    maps: &[BlockMap],
    place: &mut Vec<TextStep>,
    out: &mut Vec<DetailsSection>,
) {
    for (n, (block, map)) in blocks.iter().zip(maps).enumerate() {
        place.push(TextStep::Block(n));
        match (block, map) {
            (Block::Quote(inner), BlockMap::Quote(inner_maps, meta)) => {
                if let QuoteMeta::Details(d) = meta {
                    out.push(DetailsSection {
                        index: d.index,
                        place: place.clone(),
                        summary: d.has_summary.then(|| summary_text(src, inner, inner_maps)),
                        source: d.source.clone(),
                    });
                }
                collect(src, inner, inner_maps, place, out);
            }
            (Block::List { items, .. }, BlockMap::List(item_maps)) => {
                for (i, (item, item_map)) in items.iter().zip(item_maps).enumerate() {
                    place.push(TextStep::Item(i));
                    collect(src, item, item_map, place, out);
                    place.pop();
                }
            }
            _ => {}
        }
        place.pop();
    }
}

/// Keep text mapped to the source. This skips padding around inline code. Also omit generated
/// footnote numbers so renumbering a note does not change the summary used for matching.
fn summary_text(src: &str, inner: &[Block], maps: &[BlockMap]) -> String {
    let (Some(Block::Para(summary)), Some(BlockMap::Inline(map))) = (inner.first(), maps.first()) else {
        return String::new();
    };
    let parts = map.0.iter().filter_map(|e| {
        let (written, shown) = (src.get(e.src())?, summary.text.get(e.out())?);
        let is_number = written.starts_with("[^") && !shown.starts_with('[');
        (!is_number).then_some(shown)
    });
    parts.collect()
}
