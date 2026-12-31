//! Test the section numbers, places and source ranges that [`details_sections`] reports.

use std::cell::RefCell;
use std::rc::Rc;

use super::parser::{BlockMap, QuoteMeta};
use super::*;

fn all() -> Dialect {
    let blocks = Dialect::new().html_as_text(true).html_breaks(true).alerts(true).details(true);
    let blocks = blocks.html_images(true).hide_html_comments(true).commonmark_list_interrupts(true);
    blocks.footnotes(true).footnote_links(true).single_tilde(true)
}

/// Describe each section as `index place (summary) source`.
fn describe(src: &str, dialect: Dialect) -> Vec<String> {
    let sections = details_sections(src, dialect);
    let place = |steps: &[TextStep]| {
        let steps = steps.iter().map(|step| match step {
            TextStep::Block(n) => format!("b{n}"),
            TextStep::Item(n) => format!("i{n}"),
            other => format!("{other:?}"),
        });
        steps.collect::<Vec<_>>().join("/")
    };
    let sections = sections.iter().map(|s| {
        let summary = s.summary.as_ref().map_or("-".to_owned(), |s| format!("({s})"));
        format!("{} {} {summary} {}", s.index, place(&s.place), &src[s.source.clone()])
    });
    sections.collect()
}

/// Check the same document with both kinds of line endings.
#[track_caller]
fn check(cases: &[(&str, &[&str])]) {
    for (src, want) in cases {
        assert_eq!(describe(src, all()), *want, "{src}");
        let want: Vec<_> = want.iter().map(|w| w.replace('\n', "\r\n")).collect();
        assert_eq!(describe(&src.replace('\n', "\r\n"), all()), want, "CRLF: {src}");
    }
}

#[test]
fn tells_sections_from_quotes_and_alerts() {
    check(&[
        ("> a\n\n> [!NOTE]\n> b\n\n`<details>`\n\n    <details>\n", &[]),
        (
            "> a\n\n> [!NOTE]\n> b\n\n<details>\n<summary>c</summary>\n\n> d\n\n</details>\n\ne",
            &["0 b2 (c) <details>\n<summary>c</summary>\n\n> d\n\n</details>"],
        ),
        // Nested sections, in a quote and in a list item.
        (
            "<details open>\n\n> a\n>\n> <details>\n> <summary>b</summary>\n>\n> c\n>\n> </details>\n\n\
             - d\n- e\n\n  <DETAILS>f</DETAILS>\n\n</details>\n",
            &[
                "0 b0 - <details open>\n\n> a\n>\n> <details>\n> <summary>b</summary>\n>\n> c\n>\n> </details>\n\n\
                 - d\n- e\n\n  <DETAILS>f</DETAILS>\n\n</details>",
                "1 b0/b0/b1 (b) <details>\n> <summary>b</summary>\n>\n> c\n>\n> </details>",
                "2 b0/b1/i1/b1 - <DETAILS>f</DETAILS>",
            ],
        ),
        // Tags in a comment, an attribute or a summary that shows nothing.
        ("<!--\n<details>\n-->\n\n<b a='<details>'>a</b>", &[]),
        (
            "a <!-- <details> --> <details><summary> </summary>b</details> c",
            &["0 b1 - <details><summary> </summary>b</details>"],
        ),
    ]);
}

#[test]
fn a_range_ends_at_the_closing_tag_or_the_last_element() {
    check(&[
        // Several tags on one line.
        (
            "<details><summary>a</summary>b</details><details>c</details>\nd",
            &["0 b0 (a) <details><summary>a</summary>b</details>", "1 b1 - <details>c</details>"],
        ),
        ("a <details\nopen>b</details > c", &["0 b1 - <details\nopen>b</details >"]),
        // The parser leaves out the quote marker inside the tag.
        ("> a <details\n> open>b</details> c", &["0 b0/b1 - <details\n> open>b</details>"]),
        ("<details>\n\na\n\n- b\n- c", &["0 b0 - <details>\n\na\n\n- b\n- c"]),
        // The quote ends before its section has a closing tag.
        (
            "> <details>\n>\n> a\n\n</details>\n\nb",
            &["0 b0/b0 - <details>\n>\n> a"],
        ),
        ("- <details>\n\n  a\n- b", &["0 b0/i0/b0 - <details>\n\n  a"]),
        // A comment before the tag does not move its start.
        ("<!-- a --><details>b</details>", &["0 b0 - <details>b</details>"]),
    ]);
}

#[test]
fn footnotes_come_last_in_the_order_of_their_references() {
    let note = |label: &str, text: &str| format!("[^{label}]: {label}\n\n    <details>\n\n    {text}\n\n    </details>\n\n");
    let part = |text: &str| format!("<details>\n\n    {text}\n\n    </details>");
    let src = format!(
        "{}{}{}<details>\n\na[^y] b[^x]\n\n</details>\n\n[^z]: </details>\n\n> c\n",
        note("x", "1"),
        note("y", "2"),
        note("x", "dropped"),
    );
    let want = [
        "0 b0 - <details>\n\na[^y] b[^x]\n\n</details>".to_owned(),
        format!("1 b3/i0/b1 - {}", part("2")),
        format!("2 b3/i1/b1 - {}", part("1")),
    ];
    check(&[(&src, &want.each_ref().map(String::as_str))]);
    // A section without a closing tag does not reach into a footnote, and the reverse.
    check(&[
        (
            "[^x]: a\n\n    <details>b</details>\n\n<details>\n\nc[^x]\n\n[^x]: </details>\n",
            &["0 b0 - <details>\n\nc[^x]", "1 b2/i0/b1 - <details>b</details>"],
        ),
        (
            "a[^x]\n\n[^x]: <details>\n\n    b\n\n</details>\n\nc",
            &["0 b3/i0/b0 - <details>\n\n    b"],
        ),
    ]);
}

#[test]
fn a_summary_leaves_out_markup_and_footnote_numbers() {
    let text = "**a** `b`<!-- c -->[^10] <i>d</i>² [^e]";
    // A summary in an HTML block shows a footnote reference as it is written.
    let want = "a b[^10] <i>d</i>² [^e]";
    for (src, want) in [
        (format!("<details><summary>{text}</summary>"), Some(want.to_owned())),
        (format!("f <details><summary>{text}</summary>"), Some(want.replace("[^10]", ""))),
        (format!("> <details>\n> <summary>\n> {text}\n> g\n> </summary>"), Some(format!("{want} g"))),
        ("<details><summary><!-- a --></summary>".to_owned(), None),
        ("<details>a".to_owned(), None),
    ] {
        let src = src + "\n\n[^10]: 1";
        let sections = details_sections(&src, all());
        assert_eq!(sections.len(), 1, "{src}");
        assert_eq!(sections[0].summary, want, "{src}");
    }
}

fn indices(src: &str) -> Vec<usize> {
    details_sections(src, all()).iter().map(|s| s.index).collect()
}

/// The numbers must be those that the handlers of [`Markdown::details`] receive.
#[test]
fn the_numbers_are_those_of_the_view() {
    let filler = "a\n\n".repeat(40);
    for src in [
        "> a\n\n<details open>\n\n<details>\n\n</details>\n\n</details>\n\n<details>b".to_owned(),
        format!("{filler}[^x]: <details>c</details>\n\n<details>\n\nb[^x]\n\n</details>\n"),
        AROUND_TABLES.to_owned(),
    ] {
        let drawn = Rc::new(RefCell::new(Vec::new()));
        let seen = drawn.clone();
        let view = Markdown::new(src.clone()).dialect(all()).details(
            move |n, _| {
                seen.borrow_mut().push(n);
                true
            },
            |_: &mut (), _, _, _| {},
        );
        drop(view.build(&Kit::neutral(true)));
        let mut drawn = drawn.take();
        drawn.dedup();
        assert_eq!(indices(&src), drawn, "{src}");
    }
}

/// Sections before, after and around tables, with unpaired section tags in the cells.
const AROUND_TABLES: &str = "<details>\n<summary>a</summary>\n\n| b |\n| --- |\n| c </details> |\n| d |\n\ne\n\n</details>\n\n\
     | f <details> |\n| --- |\n| <summary>g |\n\n<details>h</details>\n\nn[^x]\n\n\
     [^x]: <details>i\n\n    | j |\n    | --- |\n    | </details> k |\n\n    l</details> m\n";

/// Tags in a cell cannot open, close or renumber surrounding sections.
#[test]
fn tags_in_a_table_leave_the_sections_around_it_alone() {
    check(&[
        (
            AROUND_TABLES,
            &[
                "0 b0 (a) <details>\n<summary>a</summary>\n\n| b |\n| --- |\n| c </details> |\n| d |\n\ne\n\n</details>",
                "1 b2 - <details>h</details>",
                "2 b5/i0/b0 - <details>i\n\n    | j |\n    | --- |\n    | </details> k |\n\n    l</details>",
            ],
        ),
        ("| a |\n| --- |\n| <details>b</details> |\n\n<details>c</details>", &["0 b1 - <details>c</details>"]),
    ]);
    let shown = ["a", "b", "c </details>", "d", "e", "f <details>", "<summary>g", "h", "n¹", "i", "j", "</details> k", "l", " m"];
    assert_eq!(texts(AROUND_TABLES, all()), shown);
}

/// Clicking a summary after a table reports the index returned by [`details_sections`].
#[test]
fn a_press_after_a_table_names_the_section() {
    const SRC: &str = "| <details> |\n| --- |\n| <summary>a</summary></details> |\n\n<details><summary>b</summary>c</details>\n";
    type Presses = Vec<(usize, bool)>;
    fn view(_: &Presses, _: &mut rune::Cx<Presses>) -> El {
        let toggle = |s: &mut Presses, n, open, _: &mut Tx| s.push((n, open));
        col().size(400.0, 300.0).child(Markdown::new(SRC).dialect(all()).details(|_, _| false, toggle).build(&Kit::neutral(true)))
    }
    let mut rt = rune::Runtime::new(Vec::new(), view, (400.0, 300.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    let found: Vec<_> = rt.elements().into_iter().filter(|e| e.key.as_deref() == Some("details-summary")).collect();
    assert_eq!(found.len(), 1);
    let [x, y, w, h] = found[0].rect;
    rt.pointer_down(x + w / 2.0, y + h / 2.0);
    rt.pointer_up(x + w / 2.0, y + h / 2.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state, [(indices(SRC)[0], true)]);
}

fn texts(src: &str, dialect: Dialect) -> Vec<String> {
    Rendered::new_with(src, dialect).texts().map(str::to_owned).collect()
}

#[test]
fn a_table_cell_keeps_its_section_tags_and_text() {
    // Cell source and expected text with `html_as_text` on and off.
    for (cell, shown, without_tags) in [
        ("나 <details>다</details> 라", "나 <details>다</details> 라", "나 다 라"),
        ("앞 <details open><summary>제목</summary>본문</details> 뒤", "앞 <details open><summary>제목</summary>본문</details> 뒤", "앞 제목본문 뒤"),
        ("가 </summary> 나", "가 </summary> 나", "가  나"),
        ("<DETAILS title=\"a > b\">가</Details>", "<DETAILS title=\"a > b\">가</Details>", "가"),
        ("</details>가<summary>", "</details>가<summary>", "가"),
        ("**가 <details>나** <br> `</details>`", "가 <details>나 \n </details>", "가 나 \n </details>"),
        ("가 <!-- <details> -->나 \\<details>", "가 나 <details>", "가 나 <details>"),
    ] {
        // In the body, a quote, a list item, a footnote and a section.
        for (before, mark, after) in [
            ("", "", ""),
            ("> 1\n>\n", "> ", ""),
            ("- 1\n\n", "  ", ""),
            ("[^x]\n\n[^x]: 1\n\n", "    ", ""),
            ("<details>\n\n1\n\n", "", "\n</details>\n"),
        ] {
            let rows = [format!("| {cell} | 2 |"), "| --- | --- |".into(), format!("| {cell} | 3 |"), "| 4 |".into()];
            let rows: String = rows.iter().map(|row| format!("{mark}{row}\n")).collect();
            for src in [format!("{before}{rows}{after}"), format!("{before}{rows}{after}").replace('\n', "\r\n")] {
                for (dialect, shown) in [(all(), shown), (all().html_as_text(false), without_tags)] {
                    let found = Rendered::new_with(&src, dialect);
                    let found_texts: Vec<_> = found.texts().collect();
                    let first = found_texts.iter().position(|t| *t == shown).unwrap_or_else(|| panic!("{src}\n{found_texts:?}"));
                    assert_eq!(found_texts[first..first + 5], [shown, "2", shown, "3", "4"], "{src}");
                    assert_eq!(details_sections(&src, dialect).len(), usize::from(!after.is_empty()), "{src}");
                    // The body cell must map to its own source line, even if it repeats the header.
                    let line = src.lines().nth(src[..src.rfind(cell).unwrap()].matches('\n').count()).unwrap();
                    let ranges = found.source_ranges(&src, first + 2, 0..shown.len());
                    let from = src.rfind(line).unwrap();
                    assert!(ranges.iter().all(|r| from <= r.start && r.end <= from + line.len()), "{src}\n{ranges:?}");
                    if cell == shown {
                        assert_eq!(ranges.iter().map(|r| &src[r.clone()]).collect::<String>(), cell);
                    }
                }
            }
        }
        // The option for sections has no effect on a table.
        let src = format!("| {cell} | 2 |\n| --- | --- |\n| {cell} |\n");
        for dialect in [all(), all().html_as_text(false), all().html_images(false), Dialect::new(), Dialect::new().html_as_text(true)] {
            assert_eq!(parser::parse_doc_with(&src, dialect.details(true)), parser::parse_doc_with(&src, dialect.details(false)), "{src}");
        }
    }
}

/// Before its delimiter row, a header is a paragraph and its tags can open a section. A table
/// must not replace only the end of that paragraph.
#[test]
fn a_header_split_by_a_section_stays_a_paragraph_until_its_delimiter_row() {
    for (header, parts) in [
        ("| a <details>b</details> **c** | d |", ["| a", "b", " c | d |"].as_slice()),
        ("| a </details> b | c |", &["| a", " b | c |"]),
    ] {
        for dialect in [all(), Dialect::new().details(true)] {
            assert_eq!(texts(header, dialect), parts);
            let blocks = parse_with(&format!("{header}\n| ---"), dialect);
            assert!(blocks.iter().all(|b| !matches!(b, Block::Table(_))), "{blocks:?}");
            let whole = parse_with(&format!("{header}\n| --- | --- |"), dialect);
            assert!(matches!(whole.as_slice(), [Block::Table(_)]), "{whole:?}");
        }
    }
    // These tags do not split a paragraph, so the table appears at once.
    for header in ["| a <summary> b | c |", "| a </summary> b | c |"] {
        let whole = parse_with(&format!("{header}\n| --- | --- |"), all());
        let ([Block::Table(shown)], [Block::Table(whole)]) = (&*parse_with(header, all()), &*whole) else { panic!("{header}") };
        assert_eq!(shown.head, whole.head);
        assert_eq!(shown.head[0].text, header[2..header.len() - 6]);
    }
}

#[test]
fn a_growing_table_with_section_tags_reads_like_a_whole_one() {
    let table = "a\n\n| b <details>c</details> | </summary> |\n| - | - |\n| <details><summary>d | e</details> |\n| f |\n";
    for src in [table.to_owned() + "\n<details>g</details>\n", table.to_owned() + "<details>\n\n| h |\n| - |\n| </details> |\n\ni"] {
        for src in [src.clone(), src.replace('\n', "\r\n")] {
            for dialect in [all(), Dialect::new().details(true)] {
                for part in (0..=src.len()).filter(|&i| src.is_char_boundary(i)).map(|i| &src[..i]) {
                    let (blocks, _, _, _, maps) = doc_cached_with_meta(part, dialect).0;
                    let (want, _, _, _, _, want_maps) = parser::parse_doc_with(part, dialect);
                    assert_eq!((&*blocks, &*maps), (&want, &want_maps), "{part:?}");
                    let (blocks, _, _, _, maps) = stream_cached_with_meta(part, dialect).0;
                    let (want, _, _, _, _, want_maps) = stream::parse_streaming_with(part, dialect);
                    assert_eq!((&*blocks, &*maps), (&want, &want_maps), "streaming {part:?}");
                }
            }
        }
    }
}

#[test]
fn the_dialect_decides_and_the_view_shares_the_parse() {
    let src = "<details>\n<summary>a</summary>\n\nb[^x]\n\n</details>\n\n[^x]: <details>c</details>\n";
    let without_notes = Dialect::new().details(true);
    for _ in 0..3 {
        assert_eq!(details_sections(src, Dialect::new()), []);
        assert_eq!(details_sections(src, without_notes)[0].place, [TextStep::Block(0)]);
        let in_note = [TextStep::Block(2), TextStep::Item(0), TextStep::Block(0)];
        assert_eq!(details_sections(src, all())[1].place, in_note);
    }
    let parses = PARSES.get();
    for is_open in [false, true, false] {
        let view = Markdown::new(src).dialect(all()).details(move |_, _| is_open, |_: &mut (), _, _, _| {});
        drop(view.build(&Kit::neutral(true)));
        assert_eq!(details_sections(src, all()).len(), 2);
    }
    assert_eq!(PARSES.get(), parses, "the view and the list read the cached parse");
}

/// The source ranges in the metadata of a document, in document order.
fn ranges(maps: &[BlockMap], found: &mut Vec<Range<usize>>) {
    for map in maps {
        match map {
            BlockMap::Quote(inner, meta) => {
                if let QuoteMeta::Details(d) = meta {
                    found.push(d.source.clone());
                }
                ranges(inner, found);
            }
            BlockMap::List(items) => items.iter().for_each(|item| ranges(item, found)),
            _ => {}
        }
    }
}

/// The cache extends the parse of a shorter document and moves the new ranges.
#[test]
fn a_growing_document_keeps_the_source_ranges() {
    let section = "> <details>\n> <summary>b</summary>\n>\n> c\n>\n> </details>\n";
    for start in ["# a\n\ntext\n\n", "text\n\n| a |\n| --- |\n| b |\n| c |\n", "- a\n- b\n\n"] {
        let src = format!("{start}| d |\n\n{section}");
        for streaming in [false, true] {
            // Leave each length in the cache for the next one.
            for end in (start.len()..=src.len()).filter(|&i| src.is_char_boundary(i)) {
                let part = &src[..end];
                let doc = match streaming {
                    true => stream_cached_with_meta(part, all()).0,
                    false => doc_cached_with_meta(part, all()).0,
                };
                let (mut grown, mut fresh) = (Vec::new(), Vec::new());
                ranges(&doc.4, &mut grown);
                ranges(&parser::parse_doc_tail(part, all()).0.5, &mut fresh);
                assert_eq!(grown, fresh, "{part:?}");
            }
        }
        let found = details_sections(&src, all());
        assert_eq!(&src[found[0].source.clone()], section["> ".len()..].trim_end());
    }
}

/// An input transform changes offsets. The metadata must refer to the original source.
#[test]
fn a_transformed_document_keeps_the_original_ranges() {
    let transform = InputTransform::new(|s| {
        let all = s.match_indices("SECRET").map(|(at, m)| InputEdit::new(at..at + m.len(), "X"));
        all.collect()
    });
    let src = "SECRET\n\n<details>\n\nSECRET\n\n</details>\n\n> <details>SECRET</details> a";
    let ((_, _, _, _, maps), _) = cache::doc_cached_for_render(src, all(), Some(&transform), false);
    let mut found = Vec::new();
    ranges(&maps, &mut found);
    let found: Vec<_> = found.into_iter().map(|r| &src[r]).collect();
    assert_eq!(found, ["<details>\n\nSECRET\n\n</details>", "<details>SECRET</details>"]);
}

/// A section that only moved in the source draws the same, so its memo key stays the same.
#[test]
fn the_source_range_is_not_in_the_memo_key() {
    let digest = |src: &str| {
        let (doc, meta) = doc_cached_with_meta(src, all());
        assert_eq!(doc.0.len(), 2);
        meta[1].digest
    };
    let section = "<details>\n<summary>a</summary>\n\nb\n\n</details>\n";
    assert_eq!(digest(&format!("c\n\n{section}")), digest(&format!("longer\n\n{section}")));
}
