//! Keeps the `~` of `- [~] text` boxes out of strikethrough for
//! [`super::super::Dialect::single_tilde`].

use std::borrow::Cow;

use rune_markdown::{Event, Options, Tag};

use super::super::task::active_box;
use super::parser_ext;

/// Replace `[~]` with `[]]` before parsing so the marker cannot start a strikethrough span.
/// Both strings have the same byte length. The parser reads `[]]` as plain text.
/// The renderer uses the original source to identify the task and skips the marker.
pub(super) fn mask_boxes(src: Cow<'_, str>, opts: Options) -> Cow<'_, str> {
    if opts.contains(Options::STRIKETHROUGH_DOUBLE_TILDE) || !src.contains("[~]") {
        return src;
    }
    let items = parser_ext(&src, opts).into_offset_iter().filter(|(ev, _)| matches!(ev, Event::Start(Tag::Item)));
    let boxes: Vec<usize> = items.filter_map(|(_, r)| active_box(&src, r.start)).map(|(at, _)| at).collect();
    if boxes.is_empty() {
        return src;
    }
    let mut src = src.into_owned();
    for at in boxes {
        src.replace_range(at + 1..at + 2, "]");
    }
    Cow::Owned(src)
}
