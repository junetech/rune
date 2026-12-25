use std::ops::Range;

use crate::fonts::hangul_words::{set_whole_hangul_words, whole_hangul_words};
use crate::layout::rich::RichLayoutOptions;
use crate::{BrokenParagraph, TextStyle, TextSystem};

/// Puts the default back, so a test that shares this thread starts from it.
struct Reset;

impl Drop for Reset {
    fn drop(&mut self) {
        set_whole_hangul_words(false);
    }
}

fn lines(l: &BrokenParagraph) -> Vec<Range<usize>> {
    l.lines().map(|line| line.text_range()).collect()
}

/// Whether every line but the first starts after a space.
fn at_spaces(text: &str, lines: &[Range<usize>]) -> bool {
    lines.iter().skip(1).all(|line| text[..line.start].ends_with(' '))
}

/// Text already laid out breaks the new way at its next layout, and the old way again after the
/// choice is undone.
#[test]
fn layouts_follow_the_choice() {
    const TEXT: &str = "긴문장을 좁은칸에 배치하면 단어가 줄끝에서 나뉘는지 확인한다";
    let _reset = Reset;
    let style = TextStyle::new(14.0, 400.0);
    let mut ts = TextSystem::default();
    let split = lines(&ts.layout_rich(TEXT, &[], style, 1.0, Some(100.0)));
    assert!(split.len() > 2 && !at_spaces(TEXT, &split), "{split:?}");
    let epoch = crate::measure::font_epoch();

    set_whole_hangul_words(true);
    assert!(whole_hangul_words());
    assert!(ts.font_state.families_behind());
    assert_ne!(crate::measure::font_epoch(), epoch, "sizes measured before no longer hold");
    let whole = lines(&ts.layout_rich(TEXT, &[], style, 1.0, Some(100.0)));
    assert!(whole.len() > 2 && at_spaces(TEXT, &whole), "{whole:?}");
    assert!(!ts.font_state.families_behind());

    set_whole_hangul_words(false);
    assert_eq!(lines(&ts.layout_rich(TEXT, &[], style, 1.0, Some(100.0))), split);
}

/// A Hangul word wider than its line breaks only where the text wraps anywhere, as a Latin word
/// does.
#[test]
fn a_word_wider_than_its_line_wraps_anywhere_only_when_asked() {
    const WORD: &str = "띄어쓰기없이길게이어진한글단어하나";
    let _reset = Reset;
    set_whole_hangul_words(true);
    let style = TextStyle::new(14.0, 400.0);
    let mut ts = TextSystem::default();
    assert_eq!(ts.layout_rich(WORD, &[], style, 1.0, Some(80.0)).len(), 1);
    let anywhere = RichLayoutOptions::new().wrap_anywhere();
    let wrapped = ts.layout_rich_with(WORD, &[], style, 1.0, Some(80.0), anywhere);
    assert!(wrapped.len() > 2);
    assert!(wrapped.lines().all(|line| line.metrics().advance <= 80.5));
}
