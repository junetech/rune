//! Check block boundaries and source ranges with each parser option on and off.

use rune_markdown::{Event, Options, Parser, Tag};

const LISTS: Options = Options::LISTS_INTERRUPT_LAZY_CONTINUATION;
const TABLES: Options = Options::ENABLE_TABLES;
const TABLES_END: Options = TABLES.union(Options::BLOCKS_INTERRUPT_TABLE);

/// List the start tags in order, each with its source text. Leave out paragraphs, items and cells.
fn blocks(src: &str, opts: Options) -> Vec<(&'static str, &str)> {
    let events = Parser::new_ext(src, opts).into_offset_iter();
    let named = events.filter_map(|(ev, range)| {
        let name = match ev {
            Event::Start(Tag::BlockQuote(_)) => "quote",
            Event::Start(Tag::List(None)) => "bullets",
            Event::Start(Tag::List(Some(1))) => "from 1",
            Event::Start(Tag::List(Some(2))) => "from 2",
            Event::Start(Tag::List(Some(14))) => "from 14",
            Event::Start(Tag::FootnoteDefinition(_)) => "note",
            Event::Start(Tag::Table(_)) => "table",
            Event::Start(Tag::HtmlBlock) => "html",
            Event::Start(Tag::CodeBlock(_)) => "code",
            _ => return None,
        };
        Some((name, src[range].trim_end()))
    });
    named.collect()
}

#[track_caller]
fn check(src: &str, opts: Options, want: &[(&str, &str)]) {
    assert_eq!(blocks(src, opts), want, "{src:?}");
    let crlf = src.replace('\n', "\r\n");
    let got: Vec<_> = blocks(&crlf, opts)
        .into_iter()
        .map(|(name, text)| (name, text.replace("\r\n", "\n")))
        .collect();
    let want: Vec<_> = want
        .iter()
        .map(|(name, text)| (*name, (*text).to_owned()))
        .collect();
    assert_eq!(got, want, "{crlf:?}");
}

#[test]
fn a_list_outside_the_container_ends_the_paragraph_inside() {
    // Each list starts on a line outside the quote or footnote that holds the paragraph.
    check("> a\n2. b\n", Options::empty(), &[("quote", "> a\n2. b")]);
    check(
        "> a\n2. b\n",
        LISTS,
        &[("quote", "> a"), ("from 2", "2. b")],
    );
    check(
        "> a\nb\n14. c\n",
        LISTS,
        &[("quote", "> a\nb"), ("from 14", "14. c")],
    );
    check(
        "> - a\n2. b\n",
        LISTS,
        &[("quote", "> - a"), ("bullets", "- a"), ("from 2", "2. b")],
    );
    check(
        "- > a\n  2. b\n",
        LISTS,
        &[
            ("bullets", "- > a\n  2. b"),
            ("quote", "> a"),
            ("from 2", "2. b"),
        ],
    );
    check("> a\n-\n", LISTS, &[("quote", "> a"), ("bullets", "-")]);
    let notes = Options::ENABLE_FOOTNOTES;
    check("[^x]: a\n2. b\n", notes, &[("note", "[^x]: a\n2. b")]);
    check(
        "[^x]: a\n2. b\n",
        notes | LISTS,
        &[("note", "[^x]: a"), ("from 2", "2. b")],
    );

    // The option changes none of these.
    for src in [
        "a\n2. b\n",
        "a\n14. b\n",
        "a\n-\n",
        "> a\n> 2. b\n",
        "> a\n    2. b\n",
        "- a\n  2. b\n",
        "- a\n2. b\n",
        "1. a\n2. b\n",
        "1. a\n   2. b\n",
        "> 1. a\n> 2. b\n",
        "> a\n1. b\n",
        "> a\n- b\n",
        "> a\n\n2. b\n",
    ] {
        check(src, LISTS, &blocks(src, Options::empty()));
    }
}

#[test]
fn html_and_indented_code_can_end_a_table() {
    let table = "| a |\n| - |\n| b |";
    for (line, name, text) in [
        ("<img src=c>", "html", "<img src=c>"),
        ("  </i> ", "html", "</i>"),
        ("    c", "code", "c"),
        ("\tc", "code", "c"),
        ("    | c |", "code", "| c |"),
    ] {
        let src = format!("{table}\n{line}\n");
        check(&src, TABLES, &[("table", src.trim_end())]);
        let got = blocks(&src, TABLES_END);
        assert_eq!(got.len(), 2, "{src:?}: {got:?}");
        assert_eq!(got[0], ("table", table), "{src:?}");
        assert_eq!((got[1].0, got[1].1.trim_start()), (name, text), "{src:?}");
    }
    check(
        "| a |\n| - |\n<br>\n",
        TABLES_END,
        &[("table", "| a |\n| - |"), ("html", "<br>")],
    );
    check(
        "> | a |\n> | - |\n<br>\n",
        TABLES_END,
        &[
            ("quote", "> | a |\n> | - |"),
            ("table", "| a |\n> | - |"),
            ("html", "<br>"),
        ],
    );

    // The option changes none of these.
    for line in [
        "c", "   c", "||", "| <br> |", "<br> |", "<i>c</i>", "<br", "2. c", "- c", "<div>", "# c",
        "> c", "", "\n    c",
    ] {
        for src in [format!("{table}\n{line}\n"), format!("a\n{line}\n")] {
            check(&src, TABLES_END, &blocks(&src, TABLES));
        }
    }
    // Neither line can end a paragraph.
    for src in ["a\n<br>\n", "a\n    c\n", "a\n| b |\n<br>\n"] {
        check(src, TABLES_END, &blocks(src, TABLES));
    }
}
