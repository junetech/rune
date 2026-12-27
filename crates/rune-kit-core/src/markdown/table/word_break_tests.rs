//! Columns are sized with the word break mode that their cells are laid out with.

use std::rc::Rc;

use rune::runtime::ElementInfo;
use rune::{Cx, Env, Runtime, ScrollSpec, WordBreak, col};

use super::super::*;

const WORDS: [&str; 5] = ["제약조건", "작업순서", "선행관계", "기계할당", "확인필요"];

/// Short Korean columns beside one that is much too long for the table. The first column is plain,
/// the second has spans, and the third is a link.
fn korean_table() -> String {
    let long = "실행가능해집합의 경계조건들을 한꺼번에 계산하였습니다 ".repeat(6);
    let [head, plain, bold, link, last] = WORDS;
    format!(
        "| {head} | 이름 | 주소 | 설명 | 비고 |\n|---|---|---|---|---|\n\
         | {plain} | **{bold}** | [{link}](https://example.com) | {long} | {last} |\n"
    )
}

#[test]
fn whole_hangul_words_set_the_smallest_width_of_a_column() {
    let src = korean_table();
    let (blocks, ..) = parser::parse_doc_with(&src, Dialect::default());
    let [Block::Table(t)] = blocks.as_slice() else { panic!("expected a table") };
    let s = MarkdownStyle::neutral(true).link_icons(12.0, 4.0);
    let fits = |mode, direct: bool| {
        let md = Markdown::new("").word_break(mode);
        let mut r = render::test_renderer(&md, &s, Rc::new(Vec::new()), Rc::new(Vec::new()));
        r.allow_inner_memo = !direct;
        r.columns(t, None, None, &[], &[], 5).fit.clone()
    };
    let word = rune::text::measure(WORDS[1], &[], MarkdownStyle::neutral(true).body_text_style(), None).0;
    for direct in [true, false] {
        // The second mode must not get the widths cached for the first one.
        let [normal, whole] = [WordBreak::Normal, WordBreak::KeepHangul].map(|mode| fits(mode, direct));
        for j in [0, 1, 2, 4] {
            // The icon before a link stays on the line of the link's first word.
            let need = if j == 2 { word + 16.0 } else { word };
            assert!(whole[j] >= need, "column {j}, direct {direct}: {} < {need}", whole[j]);
            assert!(normal[j] < whole[j] - word * 0.4, "column {j}, direct {direct}: {} vs {}", normal[j], whole[j]);
        }
    }
}

#[test]
fn changing_the_word_break_mode_resizes_columns_already_on_screen() {
    #[derive(Clone, Copy, Debug)]
    enum Way {
        Static,
        TextWidth,
        Streaming,
        Windowed,
    }
    type State = (WordBreak, Way, String);
    fn view(s: &State, _: &mut Cx<State>) -> El {
        let (mode, way, src) = s;
        let md = Markdown::new(src.as_str()).wrap_anywhere(true).word_break(*mode);
        let style = MarkdownStyle::neutral(true);
        let child = match way {
            Way::Static => md.render(&style),
            Way::TextWidth => md.render(&style.text_width(600.0)),
            Way::Streaming => md.streaming(true).render(&style),
            Way::Windowed => md.windowed(true).render(&style),
        };
        col().key("vp").size(600.0, 600.0).scroll(ScrollSpec { stick_bottom: false }).child(child.key("md"))
    }
    let height = |rt: &Runtime<State>, word: &str| -> f32 {
        let has = |e: &ElementInfo| e.text.as_deref().is_some_and(|t| t.contains(word));
        rt.elements().iter().find(|e| has(e)).unwrap_or_else(|| panic!("missing {word}")).rect[3]
    };
    let line = MarkdownStyle::neutral(true).body_text_style().line_px();
    for way in [Way::Static, Way::TextWidth, Way::Streaming, Way::Windowed] {
        let mut rt = Runtime::new((WordBreak::Normal, way, korean_table()), view, (600.0, 600.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let mut time = 0.0;
        let mut heights = |mode| {
            rt.update(|s, tx| {
                tx.instant();
                s.0 = mode;
            });
            for _ in 0..3 {
                time += 1.0 / 60.0;
                rt.frame(time);
            }
            WORDS.map(|word| height(&rt, word))
        };
        let before = heights(WordBreak::Normal);
        assert!(before.iter().any(|h| *h > line * 1.5), "{way:?}: the columns are not tight: {before:?}");
        let whole = heights(WordBreak::KeepHangul);
        assert!(whole.iter().all(|h| *h < line * 1.5), "{way:?}: a word is split: {whole:?}");
        assert_eq!(heights(WordBreak::Normal), before, "{way:?}");
    }
}
