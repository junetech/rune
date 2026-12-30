//! Test footnote links, their destinations and source ranges, and how they behave
//! when the document grows or the parser reuses cached blocks.

use std::collections::HashSet;

use rune::{Cx, El, Env, Runtime, col};

use super::cache::stream_cached_with_meta;
use super::parser::{BlockMap, parse_doc_tail, probe_doc_tail};
use super::stream::parse_streaming_with;
use super::*;

/// Parse footnotes without generating links.
fn plain() -> Dialect {
    let all = Dialect::new().html_as_text(true).html_breaks(true).alerts(true).details(true).footnotes(true);
    all.hide_html_comments(true).single_tilde(true).commonmark_list_interrupts(true)
}

fn linked() -> Dialect {
    plain().footnote_links(true)
}

/// Format links as `<name|text>`. Use `1.2` for the second reference to footnote 1
/// and `^1.2` for its return link. Keep other addresses intact.
fn inline(i: &Inline) -> String {
    let mut out = String::new();
    let mut from = 0;
    for (start, end, address) in &i.links {
        let name = match FootnoteLink::parse(address) {
            Some(FootnoteLink::Note { note, reference }) => format!("{note}.{reference}"),
            Some(FootnoteLink::Reference { note, reference }) => format!("^{note}.{reference}"),
            None => address.clone(),
        };
        out += &i.text[from..*start];
        out += &format!("<{name}|{}>", &i.text[*start..*end]);
        from = *end;
    }
    unpadded(&(out + &i.text[from..]))
}

fn show(blocks: &[Block]) -> String {
    let all = blocks.iter().map(|b| match b {
        Block::Para(i) => inline(i),
        Block::Heading(n, i) => format!("h{n}({})", inline(i)),
        Block::Code(c) => format!("code({})", c.trim_end()),
        Block::Quote(inner) => format!("quote({})", show(inner)),
        Block::List { items, .. } => {
            let items: Vec<String> = items.iter().map(|i| show(i)).collect();
            format!("list({})", items.join("; "))
        }
        Block::Table(t) => {
            let rows = std::iter::once(&t.head).chain(&t.rows);
            let rows: Vec<String> = rows.map(|r| r.iter().map(inline).collect::<Vec<_>>().join(" | ")).collect();
            format!("table({})", rows.join("; "))
        }
        Block::Image { alt, .. } => format!("image({alt})"),
        Block::Rule => "---".to_owned(),
        other => format!("{other:?}"),
    });
    all.collect::<Vec<_>>().join(" / ")
}

#[track_caller]
fn check(cases: &[(&str, &str)]) {
    for (src, want) in cases {
        // The same document saved with CRLF.
        for src in [src.to_string(), src.replace('\n', "\r\n")] {
            assert_eq!(show(&parse_with(&src, linked())).replace("\r\n", "\n"), *want, "{src:?}");
            consistent(&src, linked());
        }
    }
}

fn inlines<'a>(blocks: &'a [Block], maps: &'a [BlockMap], out: &mut Vec<(&'a Inline, Option<&'a parser::SpanMap>)>) {
    for (b, m) in blocks.iter().zip(maps) {
        match (b, m) {
            (Block::Para(i) | Block::Heading(_, i), BlockMap::Inline(m)) => out.push((i, Some(m))),
            (Block::Para(i), _) => out.push((i, None)),
            (Block::Quote(b), BlockMap::Quote(m, _)) => inlines(b, m, out),
            (Block::List { items, .. }, BlockMap::List(maps)) => {
                assert_eq!(items.len(), maps.len());
                items.iter().zip(maps).for_each(|(b, m)| inlines(b, m, out));
            }
            (Block::Table(t), BlockMap::Table(m)) => {
                out.extend(t.head.iter().zip(m.head.iter().map(Some)));
                for (row, maps) in t.rows.iter().zip(&m.rows) {
                    out.extend(row.iter().zip(maps.iter().map(Some)));
                }
            }
            _ => {}
        }
    }
}

/// Remove generated links and any paragraphs that contain only those links.
fn without_links(blocks: &mut Vec<Block>, maps: &mut Vec<BlockMap>) {
    let clean = |inl: &mut Inline| {
        let is_back = |l: &(usize, usize, String)| matches!(FootnoteLink::parse(&l.2), Some(FootnoteLink::Reference { .. }));
        if let Some(first) = inl.links.iter().find(|l| is_back(l)).map(|l| l.0) {
            inl.text.truncate(first.saturating_sub(1));
        }
        inl.links.retain(|(start, end, address)| {
            let is_kept = FootnoteLink::parse(address).is_none();
            if !is_kept {
                let link = (*start as u32, *end as u32, Style::Link);
                let at = inl.spans.iter().position(|s| *s == link).unwrap();
                inl.spans.remove(at);
            }
            is_kept
        });
    };
    let mut n = 0;
    while n < blocks.len() {
        match (&mut blocks[n], &mut maps[n]) {
            (Block::Para(i), _) => {
                clean(i);
                if i.text.is_empty() {
                    blocks.remove(n);
                    maps.remove(n);
                    continue;
                }
            }
            (Block::Heading(_, i), _) => clean(i),
            (Block::Quote(b), BlockMap::Quote(m, _)) => without_links(b, m),
            (Block::List { items, .. }, BlockMap::List(maps)) => {
                items.iter_mut().zip(maps).for_each(|(b, m)| without_links(b, m));
            }
            (Block::Table(t), _) => t.head.iter_mut().chain(t.rows.iter_mut().flatten()).for_each(clean),
            _ => {}
        }
        n += 1;
    }
}

/// Match each linked reference to one return link. Only the reference maps to the source.
/// Compare the rest of the document with the result when links are off.
#[track_caller]
fn consistent(src: &str, dialect: Dialect) {
    let (doc, tail, refs) = parse_doc_tail(src, dialect);
    // The option also changes how the parser interprets these two patterns.
    if !src.contains("![^") && !src.contains("#rune-footnote-") {
        let (mut off, off_tail, off_refs) = parse_doc_tail(src, dialect.footnote_links(false));
        let mut same = doc.clone();
        without_links(&mut same.0, &mut same.5);
        // An unfinished table with links stays a paragraph.
        let is_open = |b: &Block| matches!(b, Block::Table(t) if t.open);
        if let Some(n) = off.0.iter().position(is_open)
            && matches!(&doc.0[n], Block::Para(i) if i.links.iter().any(|l| FootnoteLink::parse(&l.2).is_some()))
        {
            for d in [&mut same, &mut off] {
                d.0.remove(n);
                d.5.remove(n);
            }
        }
        assert_eq!((same, tail, refs), (off, off_tail, off_refs), "{src:?}");
    }
    let (blocks, _, _, _, _, maps) = doc;
    assert_eq!(blocks.len(), maps.len(), "{src:?}");
    let mut texts = Vec::new();
    inlines(&blocks, &maps, &mut texts);
    let (mut there, mut back) = (HashSet::new(), HashSet::new());
    for (inl, map) in texts {
        let mut last = 0;
        for (start, end, address) in &inl.links {
            assert!(last <= *start && start < end, "links overlap in {src:?}");
            last = *end;
            let sources = || map.unwrap().0.iter().filter(|e| e.out().start < *end && *start < e.out().end);
            match FootnoteLink::parse(address) {
                Some(FootnoteLink::Note { note, reference }) => {
                    assert!(there.insert((note, reference)), "{address} twice in {src:?}");
                    let label: Vec<&str> = sources().map(|e| &src[e.src()]).collect();
                    assert!(matches!(label[..], [l] if l.starts_with("[^") && l.ends_with(']')), "{label:?} {src:?}");
                }
                Some(FootnoteLink::Reference { note, reference }) => {
                    assert!(back.insert((note, reference)), "{address} twice in {src:?}");
                    assert_eq!(sources().count(), 0, "{src:?}");
                }
                None => {}
            }
        }
    }
    assert_eq!(there, back, "{src:?}");
}

#[test]
fn the_links_are_off_by_default_and_need_footnotes() {
    assert_eq!(Dialect::new(), Dialect::new().footnote_links(false));
    let src = "a[^x] ![^x]\n\n[^x]: b";
    assert_eq!(show(&parse_with(src, plain())), "a¹ ![^x] / --- / list(b)");
    assert_eq!(show(&parse_with(src, linked())), "a<1.1|¹> !<1.2|¹> / --- / list(b <^1.1|↩> <^1.2|↩²>)");
    // Without footnotes the switch changes nothing.
    let off = Dialect::new().footnote_links(true);
    assert_eq!(parse_with(src, off), parse_with(src, Dialect::new()));
    for written in ["[destination](#rune-footnote-note:1:1)", "| [go](#rune-footnote-note:1:1) | b |"] {
        assert_eq!(parse_with(written, off), parse_with(written, Dialect::new()));
    }
    // The same switch on the view.
    assert_eq!(Markdown::new(src).footnotes(true).footnote_links(true).dialect, Dialect::new().footnotes(true).footnote_links(true));
}

#[test]
fn an_address_names_one_reference() {
    for (note, reference) in [(1, 1), (12, 345), (usize::MAX, usize::MAX)] {
        for link in [FootnoteLink::Note { note, reference }, FootnoteLink::Reference { note, reference }] {
            assert_eq!(FootnoteLink::parse(&link.to_string()), Some(link));
        }
    }
    for other in ["", "#", "#a", "https://a.example/#rune-footnote-note:1:1", "#rune-footnote-note:1", "#rune-footnote-note:1:",
        "#rune-footnote-note::1", "#rune-footnote-note:1:+1", "#rune-footnote-note:1:1 ", "#rune-footnote-other:1:1",
        "#rune-footnote-note%3A1:1", "#rune-footnote-note:1:99999999999999999999999", "#rune-footnote-note:0:1",
        "#rune-footnote-reference:1:0", "#rune-footnote-note:01:1"]
    {
        assert_eq!(FootnoteLink::parse(other), None, "{other:?}");
    }
    check(&[
        // The second reference to `a` must not collide with `a-2`. A literal `¹` stays plain text.
        (
            "가[^a] 글자 ¹\n\n나[^a]\n\n다[^a-2]\n\n[^a]: 라\n[^a-2]: 마",
            "가<1.1|¹> 글자 ¹ / 나<1.2|¹> / 다<2.1|²> / --- / list(라 <^1.1|↩> <^1.2|↩²>; 마 <^2.1|↩>)",
        ),
        // An address in the source can look like a generated address.
        (
            "가[^a] [나](#rune-footnote-note:1:1) [다][b] [라](<#rune-footnote-reference&colon;1:1>)\n\n[^a]: 마\n\n[b]: #rune-footnote-reference:1:1",
            "가<1.1|¹> <#rune-footnote-note%3A1:1|나> <#rune-footnote-reference%3A1:1|다> <#rune-footnote-reference%3A1:1|라> / --- / list(마 <^1.1|↩>)",
        ),
    ]);
    // Without the switch, a written address is left as it is.
    let src = "[나](#rune-footnote-note:1:1)";
    assert!(matches!(&parse_with(src, plain())[0], Block::Para(i) if i.links[0].2 == "#rune-footnote-note:1:1"));
}

#[test]
fn numbers_follow_the_order_on_screen() {
    let many: String = (1..=12).map(|n| format!("[^{n}] ")).collect();
    let notes: String = (1..=12).rev().map(|n| format!("[^{n}]: 글{n}\n")).collect();
    let blocks = parse_with(&format!("{many}\n\n{notes}"), linked());
    let shown = show(&blocks);
    assert!(shown.contains("<10.1|¹⁰> <11.1|¹¹> <12.1|¹²>"), "{shown}");
    assert!(shown.ends_with("글11 <^11.1|↩>; 글12 <^12.1|↩>)"), "{shown}");
    // Links back to a footnote with many references.
    let shown = show(&parse_with(&format!("{}\n\n[^a]: 글", "[^a] ".repeat(12)), linked()));
    assert!(shown.ends_with("<^1.10|↩¹⁰> <^1.11|↩¹¹> <^1.12|↩¹²>)"), "{shown}");
    check(&[
        (
            "가[^b] 나[^a] 다[^B]\n\n[^a]: 하나\n[^b]: 둘\n[^c]: 셋",
            "가<1.1|¹> 나<2.1|²> 다<1.2|¹> / --- / list(둘 <^1.1|↩> <^1.2|↩²>; 하나 <^2.1|↩>; 셋)",
        ),
        // Footnotes that refer to each other and to themselves.
        (
            "[^a]: 가[^b][^a]\n[^b]: 나[^a]\n\n다[^a]",
            "다<1.1|¹> / --- / list(가<2.1|²><1.2|¹> <^1.1|↩> <^1.2|↩²> <^1.3|↩³>; 나<1.3|¹> <^2.1|↩>)",
        ),
        // The body has no references, but one footnote refers to another.
        ("[^a]: 가[^b]\n[^b]: 나", "--- / list(가<2.1|²>; 나 <^2.1|↩>)"),
        // A repeated definition and the references in it are not drawn.
        (
            "가[^a]\n\n[^a]: 하나[^b]\n[^a]: 둘[^b]\n[^b]: 셋",
            "가<1.1|¹> / --- / list(하나<2.1|²> <^1.1|↩>; 셋 <^2.1|↩>)",
        ),
        // A nested definition is a footnote of its own.
        ("가[^a] 나[^b]\n\n[^a]: [^b]: 다", "가<1.1|¹> 나<2.1|²> / --- / list(<^1.1|↩>; 다 <^2.1|↩>)"),
    ]);
}

#[test]
fn only_references_on_screen_become_links() {
    check(&[
        ("가[^없음] `[^a]` \\[^a] [^a](/b)\n\n[^a]: 나", "가[^없음] [^a] [^a] </b|^a> / --- / list(나)"),
        ("    [^a]\n\n```\n![^a]\n```\n\n[^a]: 나", "code([^a]) / code(![^a]) / --- / list(나)"),
        ("가![^a] 나\\![^a] 다!![^a]\n\n[^A]: 라", "가!<1.1|¹> 나!<1.2|¹> 다!!<1.3|¹> / --- / list(라 <^1.1|↩> <^1.2|↩²> <^1.3|↩³>)"),
        // Do not nest links.
        ("[가[^a]](/b) [![다[^a]](c)](/d)\n\n[^a]: 라", "</b|가¹> </d|다¹> / --- / list(라)"),
        ("![가[^a]](/b) *나[^a]*\n\n[^a]: 다", "image(가¹) /  나<1.1|¹> / --- / list(다 <^1.1|↩>)"),
        ("# 가[^a]\n\n> 나[^a]\n> - 다[^a]\n\n[^a]: 라", "h1(가<1.1|¹>) / quote(나<1.2|¹> / list(다<1.3|¹>)) / --- / list(라 <^1.1|↩> <^1.2|↩²> <^1.3|↩³>)"),
        ("| 가[^a] | 나 |\n| --- | --- |\n| 다 | 라[^a] |\n\n[^a]: 마", "table(가<1.1|¹> | 나; 다 | 라<1.2|¹>) / --- / list(마 <^1.1|↩> <^1.2|↩²>)"),
        // Rune retains the formula source and displays an unlinked number after it.
        ("$가[^a]$ 나[^a] $x$[^a]\n\n[^a]: $y[^a]$", "$가[^a]$¹ 나<1.1|¹> $x$<1.2|¹> / --- / list($y[^a]$¹ <^1.1|↩> <^1.2|↩²>)"),
        ("<details>\n<summary>가[^a]</summary>\n\n나[^a]\n\n</details>\n\n[^a]: 다", "quote(가[^a] / 나<1.1|¹>) / --- / list(다 <^1.1|↩>)"),
    ]);
    // Cells past the last column are not drawn.
    let wide = |cell: &str| format!("|{}\n", format!("{cell}|").repeat(130));
    let src = format!("{}{}{}\n[^a]: 가", wide("나"), wide("-"), wide("[^a]"));
    consistent(&src, linked());
    assert!(show(&parse_with(&src, linked())).ends_with("<^1.128|↩¹²⁸>)"));
}

#[test]
fn an_unfinished_table_keeps_its_links() {
    let text = |row: &str, end: &str| format!("[^a]: 가\n\n나[^a]\n\n{row}{end}");
    let row = "| 다[^a] | 라 |";
    let table = "table(다<1.2|¹> | 라)";
    let notes = "list(가 <^1.1|↩> <^1.2|↩²>)";
    // The delimiter row is missing, unfinished, complete, deleted again and complete again.
    for (end, shown) in [
        ("", "| 다<1.2|¹> | 라 |"),
        ("\n", "| 다<1.2|¹> | 라 |"),
        ("\n|", "| 다<1.2|¹> | 라 | |"),
        ("\n| --", "| 다<1.2|¹> | 라 | | --"),
        ("\n| --- |", "| 다<1.2|¹> | 라 | | --- |"),
        ("\n| --- | ---", table),
        ("\n| --- | --- |\n", table),
        ("\n| --- |\n", "| 다<1.2|¹> | 라 | | --- |"),
        ("", "| 다<1.2|¹> | 라 |"),
        ("\n| --- | --- |", table),
        ("\n| --- | --- |\n| 마[^a]", "table(다<1.2|¹> | 라; 마<1.3|¹>)"),
    ] {
        let notes = if end.contains('마') { "list(가 <^1.1|↩> <^1.2|↩²> <^1.3|↩³>)" } else { notes };
        check(&[(&text(row, end), &format!("나<1.1|¹> / {shown} / --- / {notes}"))]);
    }
    let open = |src: &str, dialect| match &parse_with(src, dialect)[1] {
        Block::Table(t) => t.open,
        other => panic!("{other:?} in {src:?}"),
    };
    for end in ["", "\n", "\n| --"] {
        // With links off, even a literal address that resembles a footnote link keeps the table open.
        for row in [row, "| 다[^a] | [라](#rune-footnote-note:1:1) |"] {
            assert!(open(&text(row, end), plain()));
        }
        // Unlinked references do not prevent the table preview.
        for row in ["| 다 | 라 |", "| 다[^없음] | `[^a]` |", "| [다[^a]](/b) | $[^a]$ |", "| 다 | [라](#rune-footnote-note:1:1) |"] {
            assert!(open(&text(row, end), linked()));
            consistent(&text(row, end), linked());
        }
        let row = "| 다 | 라 |";
        assert_eq!(parse_with(&text(row, end), linked())[1], parse_with(&text(row, end), plain())[1]);
    }
}

#[test]
fn the_links_back_leave_the_last_block_whole() {
    for (note, shown) in [
        ("둘", "둘 "),
        ("하나\n\n    둘", "하나 / 둘 "),
        ("둘 *셋*", "둘 셋 "),
        ("둘 `셋`", "둘 셋 "),
        ("둘 $x$", "둘 $x$ "),
        ("나\n    2)", "나 2) "),
        ("둘\n\n    <!-- 셋 -->", "둘 "),
        ("[![둘](a)](/b)", "</b|둘> "),
        ("```\n둘\n```", "code(둘) / "),
        ("~~~~ a\n둘\n~~~\n~~~~~", "code(둘\n~~~) / "),
        ("```\n둘", "code(둘) / "),
        ("~~~\n    둘\n    >", "code(둘\n>) / "),
        ("\n        >>> 2 + 2\n        4\n        >>>", "code(>>> 2 + 2\n4\n>>>) / "),
        ("- 둘\n- 셋", "list(둘; 셋) / "),
        ("- 둘\n\n  셋", "list(둘 / 셋) / "),
        ("> 둘", "quote(둘) / "),
        ("> ```\n> 둘", "quote(code(둘)) / "),
        ("| 둘 |\n| --- |\n| 셋 |", "table(둘; 셋) / "),
        ("## 둘", "h2(둘) / "),
        ("하나\n\n---", "하나 / --- / "),
        ("![둘](a.png)", "image(둘) / "),
        ("![둘](a.png) 셋", "image(둘) /  셋 "),
        ("$$a$$", "code(a) / "),
        ("둘 $$a$$", "둘 $$a$$ / "),
        ("<div>둘</div>", "<div>둘</div> / "),
        ("<pre>\n    둘", "<pre>\n둘 / "),
        ("<details>\n\n    둘\n\n    </details>", "quote(둘) / "),
        ("<details>\n\n    둘", "quote(둘) / "),
        ("<details>\n\n    둘\n\n    </details>\n\n    셋", "quote(둘) / 셋 "),
        ("", ""),
    ] {
        for (first, mark) in [("", ""), ("", "> "), ("- ", "  "), ("> - ", ">   ")] {
            let mut lines = note.lines();
            let head = lines.next().unwrap_or_default();
            let rest: String = lines.map(|l| if l.starts_with("    ") || l.is_empty() { format!("\n{mark}{l}") } else { format!("\n{mark}    {l}") }).collect();
            let start = if first.is_empty() { mark } else { first };
            let src = format!("{start}[^1]: {head}{rest}\n\n가[^1] 나[^1]\n");
            for src in [src.replace('\n', "\r\n"), src] {
                let got = show(&parse_with(&src, linked())).replace("\r\n", "\n");
                let want = format!("--- / list({shown}<^1.1|↩> <^1.2|↩²>)");
                assert!(got.ends_with(&want), "{src:?}\n{got}\n{want}");
                consistent(&src, linked());
            }
        }
    }
}

#[test]
fn return_links_leave_search_results_and_source_ranges_unchanged() {
    for src in [
        "가[^a] 나\n\n[^a]: 다 `라`\n\n마 ↩ ¹ 바\n",
        "가[^a]\n\n[^a]:\n        다\n        라\n\n마",
        "[^a]: 다[^b]\n[^b]: 라\n\n가[^a]\r\n나[^b]",
    ] {
        let (off, on) = (Rendered::new_with(src, plain()), Rendered::new_with(src, linked()));
        assert_eq!(on.texts().collect::<Vec<_>>(), off.texts().collect::<Vec<_>>(), "{src:?}");
        for (n, text) in on.texts().enumerate() {
            for (at, c) in text.char_indices() {
                let range = at..at + c.len_utf8();
                assert_eq!(on.source_ranges(src, n, range.clone()), off.source_ranges(src, n, range), "{src:?}");
            }
        }
        for query in ["↩", "가", "라", "¹", "² ↩"] {
            let found = find_with(src, query, Case::Sensitive, linked());
            assert_eq!(found, find_with(src, query, Case::Sensitive, plain()), "{query} in {src:?}");
        }
    }
    // Only the arrow written in the document is found.
    let src = "가[^a] ↩\n\n[^a]: 나";
    let at = src.find('↩').unwrap();
    assert_eq!(find_with(src, "↩", Case::Sensitive, linked()), [[at..at + '↩'.len_utf8()]]);
}

const GROWING: &str = "가[^a] 나![^b] [다](#rune-footnote-note:1:1)\n\n[^a]: 라[^b]\n\n    ```\n    마\n    ```\n[^b]: <details>\n\n    바[^a]\n\n    </details>\n\n| 사[^a] | 아 |\n| --- | --- |\n| 자[^b] | 차 |\n\n[^a]: 카[^b]\n<!-- -->\n    타\n\n- [~] 파[^a]\n";

#[test]
fn a_growing_document_reads_the_same_each_way() {
    for src in [GROWING.to_owned(), GROWING.replace('\n', "\r\n")] {
        for end in (0..=src.len()).filter(|&i| src.is_char_boundary(i)) {
            let part = &src[..end];
            consistent(part, linked());
            let ((got, gs, gt, gst, gm), _) = stream_cached_with_meta(part, linked());
            let (want, ws, wt, _, wst, wm) = parse_streaming_with(part, linked());
            assert_eq!(*got, want, "{part:?}");
            assert_eq!((&gs[..], &gt[..], &gst[..], &gm[..]), (&ws[..], &wt[..], &wst[..], &wm[..]), "{part:?}");
            let (doc, tail, refs) = parse_doc_tail(part, linked());
            let (probed_tail, probed_refs, _, fallback) = probe_doc_tail(part, linked());
            assert_eq!((probed_tail, probed_refs), (tail, refs), "{part:?}");
            assert!(fallback.is_none_or(|d| d == doc), "{part:?}");
        }
    }
}

#[test]
fn cache_entries_distinguish_linked_and_plain_footnotes() {
    let src = "가[^a]\n\n[^a]: 나";
    for _ in 0..3 {
        for dialect in [plain(), linked(), Dialect::new(), Dialect::new().footnotes(true)] {
            assert_eq!(*parse_cached_with(src, dialect), parse_with(src, dialect), "{dialect:?}");
            assert_eq!(*stream_cached_with_meta(src, dialect).0.0, parse_streaming_with(src, dialect).0, "{dialect:?}");
        }
    }
}

struct Pressed(Vec<String>);

#[test]
fn a_press_reports_the_address_of_its_own_reference() {
    const SRC: &str = "가[^a]\n\n나[^a]\n\n[^a]: 다";
    fn view(_: &Pressed, _: &mut Cx<Pressed>) -> El {
        let document = Markdown::new(SRC).footnotes(true).footnote_links(true);
        let document = document.on_link(|s: &mut Pressed, address| s.0.push(address.to_owned()));
        col().w(480.0).child(document.build(&crate::Kit::neutral(true)).key("md"))
    }
    let mut rt = Runtime::new(Pressed(Vec::new()), view, (480.0, 600.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let mut links: Vec<_> = rt.elements().into_iter().filter(|e| e.role == "link").collect();
    links.sort_by(|a, b| (a.rect[1], a.rect[0]).partial_cmp(&(b.rect[1], b.rect[0])).unwrap());
    assert_eq!(links.len(), 4);
    for link in links {
        let at = (link.rect[0] + link.rect[2] / 2.0, link.rect[1] + link.rect[3] / 2.0);
        rt.pointer_move(at.0, at.1);
        rt.pointer_down(at.0, at.1);
        rt.pointer_up(at.0, at.1);
        rt.frame(1.0 / 60.0);
    }
    let pressed: Vec<_> = rt.state.0.iter().map(|a| FootnoteLink::parse(a).unwrap()).collect();
    let note = |reference| FootnoteLink::Note { note: 1, reference };
    let back = |reference| FootnoteLink::Reference { note: 1, reference };
    assert_eq!(pressed, [note(1), note(2), back(1), back(2)]);
}
