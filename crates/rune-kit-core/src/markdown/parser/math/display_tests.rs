use crate::markdown::parser::{BlockMap, parse_doc, parse_doc_with};
use crate::markdown::{Block, Dialect, Style};

fn para_text(block: &Block) -> &str {
    match block {
        Block::Para(inl) => &inl.text,
        other => panic!("expected Block::Para, got {other:?}"),
    }
}

fn math_langs(src: &str) -> Vec<Option<String>> {
    parse_doc(src, true).1.into_iter().map(|s| s.lang.as_deref().map(str::to_owned)).collect()
}

fn collect_code_with_lang(src: &str) -> Vec<(String, Option<String>)> {
    let (blocks, sources, ..) = parse_doc(src, true);
    let mut out = Vec::new();
    let mut idx = 0;
    fn go(bs: &[Block], langs: &[Option<&str>], idx: &mut usize, out: &mut Vec<(String, Option<String>)>) {
        for b in bs {
            match b {
                Block::Code(c) => {
                    out.push((c.clone(), langs.get(*idx).and_then(|l| l.map(str::to_owned))));
                    *idx += 1;
                }
                Block::Mermaid(_) => *idx += 1,
                Block::Quote(inner) => go(inner, langs, idx, out),
                Block::List { items, .. } => items.iter().for_each(|it| go(it, langs, idx, out)),
                _ => {}
            }
        }
    }
    let langs: Vec<Option<&str>> = sources.iter().map(|s| s.lang.as_deref()).collect();
    go(&blocks, &langs, &mut idx, &mut out);
    out
}

#[test]
fn multiline_dollar_and_bracket_math_immediately_after_prose() {
    let tex = r"\frac{\alpha_i^2}{1+\beta}";
    for (open, close) in [("$$", "$$"), (r"\[", r"\]")] {
        let src = format!("Estimate:\n{open}\n{tex}\n{close}");
        for hard_breaks in [false, true] {
            let dialect = Dialect { hard_breaks, ..Dialect::default() };
            let (blocks, sources, _, _, starts, maps) = parse_doc_with(&src, dialect);
            assert_eq!(blocks.len(), 2, "{src:?} hard_breaks={hard_breaks}: {blocks:?}");
            assert_eq!(para_text(&blocks[0]), "Estimate:");
            assert_eq!(blocks[1], Block::Code(tex.into()));
            assert_eq!(sources.len(), 1);
            assert_eq!(sources[0].lang.as_deref(), Some("math"));
            assert_eq!(starts, vec![0, 10]);
            let BlockMap::Inline(pm) = &maps[0] else { panic!("{maps:?}") };
            let BlockMap::Code(cm) = &maps[1] else { panic!("{maps:?}") };
            assert!(!pm.0.is_empty() && !cm.0.is_empty());
            assert!(pm.0.last().unwrap().src().end <= cm.0.first().unwrap().src().start);
        }
    }
}

#[test]
fn tight_display_math_preserves_trailing_prose_and_multiple_blocks() {
    let src = "Estimate:\n$$\nx = 1\n$$\nDone.";
    let (blocks, sources, _, _, starts, maps) = parse_doc(src, true);
    assert_eq!(blocks.len(), 3, "{blocks:?}");
    assert_eq!(para_text(&blocks[0]), "Estimate:");
    assert_eq!(blocks[1], Block::Code("x = 1".into()));
    assert_eq!(para_text(&blocks[2]), "Done.");
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].lang.as_deref(), Some("math"));
    assert_eq!(starts, vec![0, 10, 22]);
    assert_eq!(src[starts[0]..starts[1]].trim_end(), "Estimate:");
    assert_eq!(src[starts[1]..starts[2]].trim_end(), "$$\nx = 1\n$$");
    assert_eq!(src[starts[2]..].trim_end(), "Done.");
    let BlockMap::Inline(m0) = &maps[0] else { panic!() };
    let BlockMap::Code(m1) = &maps[1] else { panic!() };
    let BlockMap::Inline(m2) = &maps[2] else { panic!() };
    assert!(m0.0.last().unwrap().src().end <= m1.0.first().unwrap().src().start);
    assert!(m1.0.last().unwrap().src().end <= m2.0.first().unwrap().src().start);

    // Inline math in trailing prose stays parsed as inline math.
    let trailing_math = "Estimate:\n$$\nx\n$$\nwhere $x > 0$.";
    let (blocks, ..) = parse_doc(trailing_math, true);
    assert_eq!(blocks.len(), 3, "{blocks:?}");
    let Block::Para(tail) = &blocks[2] else { panic!() };
    assert!(tail.spans.iter().any(|&(a, b, st)| st == Style::Math && &tail.text[a as usize..b as usize] == "$x > 0$"));

    // Multiple tight display blocks in one paragraph.
    let multi = "A:\n$$\nx\n$$\nB:\n$$\ny\n$$";
    let (blocks, _, _, _, starts, _) = parse_doc(multi, true);
    assert_eq!(blocks.len(), 4, "{blocks:?}");
    assert_eq!(para_text(&blocks[0]), "A:");
    assert_eq!(blocks[1], Block::Code("x".into()));
    assert_eq!(para_text(&blocks[2]), "B:");
    assert_eq!(blocks[3], Block::Code("y".into()));
    assert_eq!(starts, vec![0, 3, 11, 14]);
    assert_eq!(math_langs(multi), vec![Some("math".into()), Some("math".into())]);

    // Back-to-back display block and CRLF.
    assert_eq!(
        collect_code_with_lang("Estimate:\r\n$$\r\nx\r\n$$\r\n$$\r\ny\r\n$$\r\n"),
        vec![("x".into(), Some("math".into())), ("y".into(), Some("math".into()))],
    );
}

#[test]
fn tight_display_math_in_blockquotes_and_tight_list_items() {
    let quoted = "> Estimate:\n> $$\n> x\n> $$\n> Done.\n";
    let (blocks, sources, _, _, starts, _) = parse_doc(quoted, true);
    assert_eq!(blocks.len(), 1, "{blocks:?}");
    assert_eq!(starts, vec![0]);
    let Block::Quote(inner) = &blocks[0] else { panic!("{blocks:?}") };
    assert_eq!(inner.len(), 3, "{inner:?}");
    assert_eq!(para_text(&inner[0]), "Estimate:");
    assert_eq!(inner[1], Block::Code("x".into()));
    assert_eq!(para_text(&inner[2]), "Done.");
    assert_eq!(sources[0].lang.as_deref(), Some("math"));

    let item = "- Estimate:\n  $$\n  x\n  $$\n";
    let (blocks, sources, _, _, starts, _) = parse_doc(item, true);
    assert_eq!(blocks.len(), 1, "{blocks:?}");
    assert_eq!(starts, vec![0]);
    let Block::List { items, .. } = &blocks[0] else { panic!("{blocks:?}") };
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].len(), 2, "{items:?}");
    assert_eq!(para_text(&items[0][0]), "Estimate:");
    assert_eq!(items[0][1], Block::Code("x".into()));
    assert_eq!(sources[0].lang.as_deref(), Some("math"));
}

#[test]
fn tight_display_math_negative_cases_and_streaming() {
    // Fenced code blocks, escaped delimiters, unclosed blocks, and bare single `$` after prose stay untouched.
    assert_eq!(
        collect_code_with_lang("```\nEstimate:\n$$\nx\n$$\n```\n"),
        vec![("Estimate:\n$$\nx\n$$".into(), None)],
    );
    assert!(collect_code_with_lang("Estimate:\n\\$$\nx\n\\$$\n").is_empty());
    assert!(collect_code_with_lang("Estimate:\n\\\\[\nx\n\\]\n").is_empty());
    assert!(collect_code_with_lang("Estimate:\n$$\nx").is_empty());
    assert!(collect_code_with_lang("Estimate:\n$\nx\n$\n").is_empty());
    assert!(collect_code_with_lang("Estimate:\n    $$\n    x\n    $$\n").is_empty());

    // Streaming unclosed `$$` with a Setext-like `=` line resolves once the closer arrives.
    for step in [
        "Estimate:\n",
        "Estimate:\n$$\n",
        "Estimate:\n$$\na\n=\n",
        "Estimate:\n$$\na\n=\nb\n",
    ] {
        let _ = crate::markdown::cache::stream_cached(step);
    }
    let (blocks, sources, ..) = crate::markdown::cache::stream_cached("Estimate:\n$$\na\n=\nb\n$$\nDone.\n");
    assert_eq!(blocks.len(), 3, "{blocks:?}");
    assert_eq!(para_text(&blocks[0]), "Estimate:");
    assert_eq!(blocks[1], Block::Code("a\n=\nb".into()));
    assert_eq!(para_text(&blocks[2]), "Done.");
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].lang.as_deref(), Some("math"));
}

#[test]
fn tight_display_math_preserves_container_indent_and_blocks_drift() {
    // Top-level: 2 spaces is allowed, chained 4 spaces stays indented code (no masked `aa` leak).
    let top_four = "Intro\n  $$\n  x\n  $$\n    $$\n    y\n    $$";
    assert_eq!(
        collect_code_with_lang(top_four),
        vec![("  x".into(), Some("math".into())), ("$$\ny\n$$".into(), None)],
    );
    // Top-level: 2 spaces followed by 3 spaces stays under the 4-column limit.
    let top_three = "Intro\n  $$\n  x\n  $$\n   $$\n   y\n   $$";
    assert_eq!(
        collect_code_with_lang(top_three),
        vec![("  x".into(), Some("math".into())), ("   y".into(), Some("math".into()))],
    );
    // List item (2-col prefix): +2 extra spaces must not accumulate so +4 stays indented code.
    let list_four = "- Intro\n    $$\n    x\n    $$\n      $$\n      y\n      $$";
    assert_eq!(
        collect_code_with_lang(list_four),
        vec![("  x".into(), Some("math".into())), ("$$\ny\n$$".into(), None)],
    );
    // List item (2-col prefix): +2 followed by +3 stays under the 4-column limit.
    let list_three = "- Intro\n    $$\n    x\n    $$\n     $$\n     y\n     $$";
    assert_eq!(
        collect_code_with_lang(list_three),
        vec![("  x".into(), Some("math".into())), ("   y".into(), Some("math".into()))],
    );
}

#[test]
fn tight_display_math_stops_at_html_blocks_and_keeps_inequalities() {
    // HTML comment / block terminates the scan instead of consuming HTML as math.
    assert!(collect_code_with_lang("Intro\n$$\n<!--\nhidden\n$$\n-->").is_empty());
    assert!(collect_code_with_lang("$$\n<!--\nhidden\n$$\n-->").is_empty());
    assert!(collect_code_with_lang("Intro\n$$\n<div>\n$$\n</div>").is_empty());
    // Following display math after the HTML block still parses normally.
    assert_eq!(
        collect_code_with_lang("Intro\n$$\n<!--\nhidden\n$$\n-->\n$$\ny\n$$"),
        vec![("y".into(), Some("math".into()))],
    );
    // Raw inequalities inside math do not trigger HTML block boundaries.
    assert_eq!(
        collect_code_with_lang("Intro\n$$\na < b\n$$"),
        vec![("a < b".into(), Some("math".into()))],
    );
}

#[test]
fn tight_display_math_handles_standalone_cr_line_breaks() {
    let mixed = "Intro\r$$\nx\n$$";
    let (blocks, sources, _, _, starts, _) = parse_doc(mixed, true);
    assert_eq!(blocks.len(), 2, "{blocks:?}");
    assert_eq!(para_text(&blocks[0]), "Intro");
    assert_eq!(blocks[1], Block::Code("x".into()));
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].lang.as_deref(), Some("math"));
    assert_eq!(starts, vec![0, 6]);
    assert_eq!(mixed[starts[0]..starts[1]].trim_end(), "Intro");
    assert_eq!(mixed[starts[1]..].trim_end(), "$$\nx\n$$");

    let all_cr = "Intro\r$$\rx\r$$\rDone.";
    let (blocks, sources, _, _, starts, _) = parse_doc(all_cr, true);
    assert_eq!(blocks.len(), 3, "{blocks:?}");
    assert_eq!(para_text(&blocks[0]), "Intro");
    assert_eq!(blocks[1], Block::Code("x".into()));
    assert_eq!(para_text(&blocks[2]), "Done.");
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].lang.as_deref(), Some("math"));
    assert_eq!(starts, vec![0, 6, 14]);
}

#[test]
fn single_pass_with_angle_brackets_handles_html_and_claimed_lines() {
    // `<` before a display block containing a Setext-like `=` or `#` heading exercises deferred
    // draining so closer lines claimed by the outer block are skipped.
    assert_eq!(
        collect_code_with_lang("Intro <x>\n$$\na\n=\nb\n$$\nDone.\n"),
        vec![("a\n=\nb".into(), Some("math".into()))],
    );
    assert_eq!(
        collect_code_with_lang("$$\n# heading\n$$\n<p>after</p>\n"),
        vec![("# heading".into(), Some("math".into()))],
    );
    // HTML block before display math and back-to-back display blocks with `<` in the document.
    assert_eq!(
        collect_code_with_lang("<div>hi</div>\n\n$$\nx < y\n$$\n$$\nz\n$$\n"),
        vec![("x < y".into(), Some("math".into())), ("z".into(), Some("math".into()))],
    );
    // Display math containing an inequality still ends unclosed at a later HTML block.
    assert!(collect_code_with_lang("$$\na < b\n<div>\n$$\n</div>\n").is_empty());
}

#[test]
fn inline_bracket_numeric_citations_stay_text() {
    for dialect in [Dialect::default(), Dialect::new().math_allow_suffix(true)] {
        let src = r"The lamp stays on for 30 seconds \[1\]. Two tests cover it \[1, 2\].";
        let (blocks, ..) = parse_doc_with(src, dialect);
        let [Block::Para(p)] = blocks.as_slice() else { panic!("{blocks:?}") };
        assert_eq!(p.text, "The lamp stays on for 30 seconds [1]. Two tests cover it [1, 2].");
        assert!(p.spans.iter().all(|s| s.2 != Style::Math), "{:?}", p.spans);
    }
    for (src, expected) in [
        (r"See \[x\].", r"\[x\]"),
        (r"See \[1.5\].", r"\[1.5\]"),
        (r"See \[x^2 + 1\].", r"\[x^2 + 1\]"),
        (r"See \[1\] and \[x^2\].", r"\[x^2\]"),
        (r"See \[1\,2\].", r"\[1\,2\]"),
    ] {
        let (blocks, ..) = parse_doc(src, true);
        let [Block::Para(p)] = blocks.as_slice() else { panic!("{blocks:?}") };
        let got: Vec<&str> = p
            .spans
            .iter()
            .filter(|s| s.2 == Style::Math)
            .map(|&(a, b, _)| &p.text[a as usize..b as usize])
            .collect();
        assert_eq!(got, [expected], "{src:?}");
    }
    // Standalone numeric citation stays text, while multi-line display blocks remain math.
    assert!(collect_code_with_lang(r"\[1\]").is_empty());
    assert_eq!(collect_code_with_lang("\\[\n1\n\\]\n"), vec![("1".into(), Some("math".into()))]);
}

fn github() -> Dialect {
    let all = Dialect::new().footnotes(true).footnote_links(true).alerts(true).details(true).html_as_text(true);
    all.hide_html_comments(true).commonmark_list_interrupts(true)
}

/// Write the blocks on one line. A display equation is `math(…)` and other code is `code(…)`.
fn outline(src: &str, dialect: Dialect) -> String {
    fn go<'a>(blocks: &[Block], langs: &mut impl Iterator<Item = Option<&'a str>>) -> String {
        let all = blocks.iter().map(|b| match b {
            Block::Para(i) => i.text.clone(),
            Block::Heading(_, i) => format!("h({})", i.text),
            Block::Code(c) => format!("{}({c})", langs.next().unwrap().map_or("code", |l| if l == "math" { l } else { "code" })),
            Block::Quote(inner) => format!("quote({})", go(inner, langs)),
            Block::List { items, .. } => {
                format!("list({})", items.iter().map(|i| go(i, langs)).collect::<Vec<_>>().join("; "))
            }
            Block::Rule => "---".to_owned(),
            other => format!("{other:?}"),
        });
        all.collect::<Vec<_>>().join(" / ")
    }
    let (blocks, sources, ..) = parse_doc_with(src, dialect);
    let mut langs = sources.iter().map(|s| s.lang.as_deref());
    let out = go(&blocks, &mut langs);
    assert_eq!(langs.next(), None, "{src:?}");
    out.replace("\r\n", "\n")
}

/// Compare the outline of each document with both pairs of delimiters, and with LF and CRLF.
#[track_caller]
fn outlines(cases: &[(&str, &str)]) {
    for (src, want) in cases {
        for (open, close) in [("$$", "$$"), ("\\[", "\\]")] {
            // `<<` and `>>` stand for the delimiters. In text, `\[` shows as `[`.
            let src = src.replace("<<", open).replace(">>", close);
            let shown = |s: &str| s.trim_start_matches('\\').to_owned();
            let want = want.replace("<<", open).replace(">>", close).replace('«', &shown(open)).replace('»', &shown(close));
            assert_eq!(outline(&src, github()), want, "{src:?}");
            assert_eq!(outline(&src.replace('\n', "\r\n"), github()), want, "CRLF {src:?}");
        }
    }
}

#[test]
fn display_math_follows_another_block_in_a_tight_item() {
    outlines(&[
        ("- <!-- 숨김 -->\n  <<\n  x^2\n  >>", "list(math(x^2))"),
        ("- <!-- 숨김\n  <<\n  y\n  >>\n  끝 -->\n  <<\n  x^2\n  >>\n- 나", "list(math(x^2); 나)"),
        ("10. <!-- 숨김 -->\n    <<\n    x^2\n    >>\n    뒤", "list(math(x^2) / 뒤)"),
        ("- <!-- 숨김 -->\n  앞\n  <<\n  x^2\n  >>", "list(앞 / math(x^2))"),
        ("- - <!-- 숨김 -->\n    <<\n    x^2\n    >>", "list(list(math(x^2)))"),
        ("> - <!-- 숨김 -->\n>   <<\n>   x^2\n>   >>", "quote(list(math(x^2)))"),
        ("- <!-- 숨김 -->\n  <<\n  = 1\n  ---\n  >>\n  <<\n  y\n  >>", "list(math(= 1\n---) / math(y))"),
        ("가[^a]\n\n- <!-- 숨김 -->\n  <<\n  x^2\n  >>\n\n[^a]: 나", "가¹ / list(math(x^2)) / --- / list(나 ↩)"),
        // The other blocks that can come before the text of an item.
        ("- ```\n  <<\n  y\n  >>\n  ```\n  <<\n  x\n  >>", "list(code(<<\ny\n>>) / math(x))"),
        ("- # 가\n  <<\n  x\n  >>", "list(h(가) / math(x))"),
        ("- ***\n  <<\n  x\n  >>", "list(--- / math(x))"),
        ("- > # 가\n  <<\n  x\n  >>", "list(quote(h(가)) / math(x))"),
        ("- - # 가\n  <<\n  x\n  >>", "list(list(h(가)) / math(x))"),
    ]);
    // Text without a closed equation stays as it is.
    outlines(&[
        ("- <!-- 숨김 -->\n  <<\n  x^2", "list(« x^2)"),
        ("- <!-- 숨김 -->\n  <<\n  >>", "list(« »)"),
        ("- <!-- 숨김 -->\n  가 <<\n  x\n  >>", "list(가 « x »)"),
        ("- <!-- 숨김\n  <<\n  x\n  >>\n  -->", "list()"),
        ("- <!-- 숨김 -->\n  ```\n  <<\n  x\n  >>\n  ```", "list(code(<<\nx\n>>))"),
    ]);
    assert_eq!(outline("- <!-- 숨김 -->\n  \\$$\n  x\n  \\$$", github()), "list($$ x $$)");
    assert_eq!(outline("- <!-- 숨김 -->\n  $5\n  x\n  $6", github()), "list($5 x $6)");
}

#[test]
fn display_math_stays_in_its_footnote() {
    outlines(&[
        ("가[^a]\n\n[^a]: 나\n    <<\n    x^2\n    >>\n\n다", "가¹ / 다 / --- / list(나 / math(x^2) / ↩)"),
        ("가[^a]\n\n[^a]: 나\n    <<\n    x^2\n    >>\n    라\n\n다", "가¹ / 다 / --- / list(나 / math(x^2) / 라 ↩)"),
        ("가[^a]\n\n[^a]: 나\n\n    <<\n      x\n    + y\n    >>\n\n다", "가¹ / 다 / --- / list(나 / math(  x\n+ y) / ↩)"),
        ("가[^a]\n\n[^a]: <<\n    x\n    >>", "가¹ / --- / list(math(x) / ↩)"),
        ("가[^a]\n\n[^a]:\n    <<\n    x\n    >>", "가¹ / --- / list(math(x) / ↩)"),
        ("가[^가나]\n\n[^가나]: 나\n    <<\n    x\n    >>\n    <<\n    y\n    >>", "가¹ / --- / list(나 / math(x) / math(y) / ↩)"),
        ("가[^a]\n\n[^a]: <!-- 숨김 -->\n    <<\n    x\n    >>", "가¹ / --- / list(math(x) / ↩)"),
        // Lists and quotes inside footnotes, and footnotes inside lists and quotes.
        ("가[^a]\n\n[^a]: - 나\n      <<\n        x\n      >>", "가¹ / --- / list(list(나 / math(  x)) / ↩)"),
        ("가[^a]\n\n[^a]: > 나\n    > <<\n    > x\n    > >>", "가¹ / --- / list(quote(나 / math(x)) / ↩)"),
        ("가[^a]\n\n> [^a]: 나\n>     <<\n>     x\n>     >>\n>\n> 다", "가¹ / quote(다) / --- / list(나 / math(x) / ↩)"),
        ("가[^a]\n\n- [^a]: 나\n      <<\n        x\n      >>\n- 다", "가¹ / list(; 다) / --- / list(나 / math(  x) / ↩)"),
        ("가[^a] 나[^b]\n\n[^a]: [^b]: 다\n        <<\n        x\n        >>", "가¹ 나² / --- / list(↩; 다 / math(x) / ↩)"),
        // The equation ends with its footnote.
        ("[^a]: 나\n    <<\n    x\n# 다\n<<\ny\n>>", "h(다) / math(y) / --- / list(나 « x)"),
        ("[^a]: 나\n    <<\n    x\n[^b]: 다\n    >>", "--- / list(나 « x; 다 »)"),
        // Less indentation than the footnote requires retains the previous behavior.
        ("[^a]: 나\n<<\nx\n- y\n>>\n\n다", "다 / --- / list(나 / math(x\n- y))"),
        ("[^a]: 나\n    <<\n    x\n    >>\n<<\ny\n- z\n>>", "math(y\n- z) / --- / list(나 / math(x))"),
        // A footnote and a list in the body do not share an equation.
        ("[^a]: <<\n- b\n>>", "list(b ») / --- / list(«)"),
        ("[^a]: 나\n    <<\n    x\n- b\n  >>", "list(b ») / --- / list(나 « x)"),
        ("[^a]: 나\n    <<\n    - x\n    >>\n- b\n  <<\n  y\n  >>", "list(b / math(y)) / --- / list(나 / math(- x))"),
        // The equation closes the paragraph, so text without the indent is no longer in the footnote.
        ("[^a]: 나\n    <<\n    x\n    >>\n다", "다 / --- / list(나 / math(x))"),
        ("[^a]: 나\n    <<\n    x\n    >>\n다\n\n    <<\n    y\n    >>", "다 / code(<<\ny\n>>) / --- / list(나 / math(x))"),
        // Text without a closed equation stays as it is.
        ("[^a]: 나\n    <<\n    x\n\n다", "다 / --- / list(나 « x)"),
        ("[^a]: 나\n    <<\n    >>\n\n다", "다 / --- / list(나 « »)"),
        ("[^a]: 나\n        <<\n        x\n        >>", "--- / list(나 « x »)"),
        ("[^a]: 나\n\n        <<\n        x\n        >>", "--- / list(나 / code(<<\nx\n>>))"),
        ("[^a]: 나\n    ```\n    <<\n    x\n    >>\n    ```", "--- / list(나 / code(<<\nx\n>>))"),
    ]);
    // Only the second opener is far enough left to match a closer outside the footnote.
    assert_eq!(outline("[^a]: 나\n    \\[\n    x\n\\[\ny\n- z\n\\]", github()), "--- / list(나 [ x / math(y\n- z))");
    assert_eq!(outline("[^a]: 나 $5\n    \\$$\n    x\n    \\$$ 다 $6", github()), "--- / list(나 $5 $$ x $$ 다 $6)");
}

#[test]
fn display_math_ignores_the_spaces_before_a_footnote_label() {
    // Each case gives the preceding text, the line prefix and two expected outlines.
    // In the second outline, a heading ends the footnote before the equation closes.
    for (head, start, body, ended) in [
        ("", "", "", "h(다) / code(>>)"),
        ("", "> ", "quote()", "quote(h(다) / code(>>))"),
        ("- 라\n\n", "  ", "list(라)", "list(라 / h(다) / code(>>))"),
        ("10. 라\n\n", "    ", "list(라)", "list(라 / h(다) / code(>>))"),
        ("> - 라\n>\n", ">   ", "quote(list(라))", "quote(list(라 / h(다) / code(>>)))"),
    ] {
        for label in ["[^a]", "[^가나]"] {
            for spaces in ["", " ", "  ", "   "] {
                let case = |lines: &str, body: &str, note: &str| {
                    let lines = lines.replace('\n', &format!("\n{start}"));
                    let body = if body.is_empty() { String::new() } else { format!(" / {body}") };
                    let src = format!("{label}\n\n{head}{start}{spaces}{label}:{lines}");
                    (src, format!("¹{body} / --- / list({note} ↩)"))
                };
                let cases = [
                    case(" 나\n    <<\n      x\n    + y\n    >>", body, "나 / math(  x\n+ y) /"),
                    case(" <<\n      x\n    + y\n    >>", body, "math(  x\n+ y) /"),
                    case("\t<<\n      x\n    + y\n    >>", body, "math(  x\n+ y) /"),
                    case("   나\n    <<\n      x\n    >>\n    <<\n    y\n    >>", body, "나 / math(  x) / math(y) /"),
                    case(" 나\n\n      <<\n      x\n      >>", body, "나 / math(  x) /"),
                    case(" - 나\n      <<\n        x\n      >>", body, "list(나 / math(  x)) /"),
                    case(" 나\n    <<\n    x\n# 다\n    >>", ended, "나 « x"),
                    // Four more columns than the footnote needs are too many.
                    case("\t나\n        <<\n        x\n        >>", body, "나 « x »"),
                    case("   나\n       <<\n       x\n       >>", body, "나 / math(   x) /"),
                ];
                outlines(&cases.each_ref().map(|(src, want)| (src.as_str(), want.as_str())));
            }
        }
    }
}

#[test]
fn display_math_counts_tabs_like_the_parser() {
    outlines(&[
        ("[^a]:\t나\n\t<<\n\t  x\n\t>>", "--- / list(나 / math(  x))"),
        ("[^가]:\t<<\n\tx\n\t>>\n\t나", "--- / list(math(x) / 나)"),
        ("- 가\n\n\t[^a]: 나\n\t    <<\n\t    x\n\t    >>", "list(가) / --- / list(나 / math(  x))"),
        // A `>` takes one column of the tab after it. The other two are optional spaces.
        (">\t[^a]: 나\n>\t    <<\n>\t    x\n>\t    >>", "quote() / --- / list(나 / math(  x))"),
        // After `> `, a tab spans two columns. A footnote needs four.
        ("> - 나\n> \t<<\n> \tx\n> \t>>", "quote(list(나 / math(x)))"),
        ("> [^a]: 나\n> \t<<\n> \tx\n> \t>>\n> \t<<\n> \t# y\n> \t>>", "quote(math(# y)) / --- / list(나 / math(x))"),
        // A tab that goes past the indent of the item stays in the equation.
        ("- 나\n\t<<\n\tx\n\t>>", "list(나 / math(\tx))"),
    ]);
}

#[test]
fn display_math_after_a_line_with_only_a_tag() {
    // After an equation, a standalone tag starts an HTML block. The next opener ends it.
    let src = "<<\nx\n>>\n<img src=\"p.png\">\n<<\n- y\n>>\n다\n<<\nz\n>>";
    let want = "math(x) / <img src=\"p.png\"> / math(- y) / 다 / math(z)";
    outlines(&[
        (src, want),
        // A list elsewhere changes nothing.
        (&format!("{src}\n\n- 끝"), &format!("{want} / list(끝)")),
        (&format!("- 끝\n\n{src}"), &format!("list(끝) / {want}")),
        ("<<\nx\n>>\n<b>\n<<\ny\n>>\n</b>\n<<\nz\n>>", "math(x) / <b> / math(y) / </b> / math(z)"),
        ("> <<\n> x\n> >>\n> <b>\n> <<\n> y\n> >>", "quote(math(x) / <b> / math(y))"),
        ("- <<\n  x\n  >>\n  <b>\n  <<\n  y\n  >>\n- 다", "list(math(x) / <b> / math(y); 다)"),
        ("[^a]: <<\n    x\n    >>\n    <b>\n    <<\n    y\n    >>", "--- / list(math(x) / <b> / math(y))"),
        // This tag starts an HTML block before any equation is found.
        ("<b>\n<<\ny\n>>", "<b>\n<<\ny\n>>"),
    ]);
    let src = src.replace("<<", "$$").replace(">>", "$$");
    assert_eq!(outline(&src, Dialect::new()), "math(x) / math(- y) / 다 / math(z)");
    let (blocks, ..) = parse_doc_with(&src, github().html_images(true));
    assert!(matches!(&blocks[1], Block::Image { src, .. } if src == "p.png"), "{blocks:?}");
    assert_eq!((&blocks[0], &blocks[2]), (&Block::Code("x".into()), &Block::Code("- y".into())), "{blocks:?}");
    // The text after the image is the text after the equation.
    assert_eq!((blocks.len(), para_text(&blocks[3])), (5, "다"), "{blocks:?}");
}

#[test]
fn display_math_in_items_and_footnotes_keeps_its_source() {
    for src in [
        "- <!-- 숨김 -->\n  $$\n  x^2\n  $$\n  뒤\n",
        "앞[^a]\n\n[^a]: 나\n    $$\n    x^2\n    $$\n    뒤\n\n끝\n",
        "앞[^a]\n\n> [^a]: 나\n>     \\[\n>     x^2\n>     \\]\n>     뒤\n\n끝\n",
    ] {
        for src in [src.to_owned(), src.replace('\n', "\r\n")] {
            let (_, sources, _, _, _, maps) = parse_doc_with(&src, github());
            assert_eq!(sources[0].lang.as_deref(), Some("math"), "{src:?}");
            fn codes<'a>(maps: &'a [BlockMap], out: &mut (Vec<&'a str>, Vec<&'a str>), src: &'a str) {
                for map in maps {
                    match map {
                        BlockMap::Inline(m) => out.0.extend(m.0.iter().map(|e| &src[e.src()])),
                        BlockMap::Code(m) => out.1.extend(m.0.iter().map(|e| &src[e.src()])),
                        BlockMap::Quote(m, _) => codes(m, out, src),
                        BlockMap::List(items) => items.iter().for_each(|m| codes(m, out, src)),
                        _ => {}
                    }
                }
            }
            let mut out = (Vec::new(), Vec::new());
            codes(&maps, &mut out, &src);
            assert_eq!(out.1.concat(), "x^2", "{src:?}");
            assert_eq!(out.0.iter().filter(|t| **t == "뒤").count(), 1, "{src:?} {:?}", out.0);
        }
    }
}

/// Parse `src` as it grows by one character, and compare each step with a parse of the whole text.
#[track_caller]
fn grows_like_a_whole_document(src: &str, dialect: Dialect) {
    for end in (0..=src.len()).filter(|&i| src.is_char_boundary(i)) {
        let part = &src[..end];
        let ((got, sources, _, starts, maps), _) = crate::markdown::cache::stream_cached_with_meta(part, dialect);
        let (want, want_sources, _, _, want_starts, want_maps) =
            crate::markdown::stream::parse_streaming_with(part, dialect);
        assert_eq!(*got, want, "{part:?}");
        let want = (&want_sources[..], &want_starts[..], &want_maps[..]);
        assert_eq!((&sources[..], &starts[..], &maps[..]), want, "{part:?}");
    }
}

#[test]
fn display_math_in_items_and_footnotes_grows_like_a_whole_document() {
    let src = "가[^a] 나[^b]\n\n- <!-- 숨김 -->\n  $$\n  x\n  - y\n  $$\n  다\n\n[^a]: 라\n    \\[\n    x\n    = y\n    \\]\n    마\n[^b]: $$\n    z\n    $$\n\n바\n";
    for src in [src.to_owned(), src.replace('\n', "\r\n")] {
        grows_like_a_whole_document(&src, github());
        let shown = outline(&src, github());
        assert_eq!(shown, "가¹ 나² / list(math(x\n- y) / 다) / 바 / --- / list(라 / math(x\n= y) / 마 ↩; math(z) / ↩)");
        // Delete each closing delimiter and write it again.
        let mut starts = Vec::new();
        for (closer, without) in [
            ("  $$", "가¹ 나² / list($$ x / list(y 다)) / 바 / --- / list(라 / math(x\n= y) / 마 ↩; math(z) / ↩)"),
            ("    \\]", "가¹ 나² / list(math(x\n- y) / 다) / 바 / --- / list(라 [ x = y 마 ↩; math(z) / ↩)"),
            ("    $$", "가¹ 나² / list(math(x\n- y) / 다) / 바 / --- / list(라 / math(x\n= y) / 마 ↩; $$ z ↩)"),
        ] {
            let line = src.split_inclusive('\n').rfind(|line| line.trim_end() == closer).unwrap();
            let at = line.as_ptr() as usize - src.as_ptr() as usize;
            starts.push(at);
            let part = format!("{}{}", &src[..at], &src[at + line.len()..]);
            assert_eq!(outline(&part, github()), without);
            for part in [&src, &part, &src] {
                let got = crate::markdown::cache::stream_cached_with_meta(part, github()).0.0;
                assert_eq!(*got, crate::markdown::stream::parse_streaming_with(part, github()).0, "{part:?}");
            }
        }
        assert!(starts.is_sorted_by(|a, b| a < b), "three different lines: {starts:?}");
    }
}

#[test]
fn display_math_after_a_tag_grows_like_a_whole_document() {
    let src =
        "$$\nx\n$$\n<img src=\"p.png\">\n$$\ny\n$$\n<b>\n$$\nz\n$$\n다\n\n- $$\n  x\n  $$\n  </b>\n  $$\n  y\n  $$\n";
    for dialect in [github(), github().html_images(true), Dialect::new()] {
        grows_like_a_whole_document(src, dialect);
        grows_like_a_whole_document(&src.replace('\n', "\r\n"), dialect);
    }
}

#[test]
fn display_math_that_becomes_indented_code_stays_as_written() {
    outlines(&[
        // The first equation hides the marker of the item that holds the second one.
        ("<<\n- x\n>>\n나\n\n    <<\n    y\n    >>", "math(- x) / 나 / code(<<\ny\n>>)"),
        ("<<\n- x\n>>\n나\n<<\ny\n>>", "math(- x) / 나 / math(y)"),
        // The line after the first equation has no indent, so it ends the item.
        ("1. <<\n   x\n   >>\n나\n\n    <<\n    y\n    >>\n\n<<\nz\n>>", "list(math(x)) / 나 / code(<<\ny\n>>) / math(z)"),
    ]);
    // Restoring one equation can hide the next. Earlier equations must still render.
    let src = "$$\n- x\n$$\n     - - x\n      $$\n나\n$$\n10) x\n\n     $$\nx\n$$\n\n$$\nz\n$$";
    assert_eq!(outline(src, github()), "math(- x) / code( - - x\n  $$) / 나 $$ 10) x / code( $$) / x $$ / math(z)");
    let step = "10) x\n\n    $$\nx\n$$\n";
    let src = src.replace("10) x\n", &format!("{}10) x\n", step.repeat(9)));
    let shown = outline(&src, github());
    assert!(shown.starts_with("math(- x) / code( - - x\n  $$) / 나 $$ 10) x / code($$) / x $$ 10) x"), "{shown}");
    assert!(!shown.contains("aa"), "{shown}");
}
