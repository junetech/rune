//! Tests for `Dialect::hide_html_comments`, `Dialect::single_tilde` and
//! `Dialect::commonmark_list_interrupts`: defaults, each switch alone, all combinations, cache
//! separation, growing documents, search, source ranges, list numbers and source copying.

use rune::{Cx, El, Env, Key, KeyEvent, Mods, Runtime};

use super::cache::{doc_cached_with_meta, stream_cached_with_meta};
use super::parser::{BlockMap, parse_doc_tail, probe_doc_tail, written_list_numbers};
use super::stream::parse_streaming_with;
use super::*;

/// Start with raw HTML, collapsible sections and footnotes enabled.
fn base() -> Dialect {
    Dialect::new().html_as_text(true).html_breaks(true).alerts(true).details(true).footnotes(true)
}

fn hiding() -> Dialect {
    base().hide_html_comments(true)
}

/// Each visible Hangul syllable and tilde must map to the same character in `src`.
#[track_caller]
fn leads_back(src: &str, dialect: Dialect) {
    let rendered = Rendered::new_with(src, dialect);
    for (n, text) in rendered.texts().enumerate() {
        for (at, c) in text.char_indices().filter(|(_, c)| ('가'..='힣').contains(c) || *c == '~') {
            let ranges = rendered.source_ranges(src, n, at..at + c.len_utf8());
            let found: Vec<&str> = ranges.iter().map(|r| &src[r.clone()]).collect();
            assert_eq!(found, [c.to_string()], "{c} at {at} of {text:?} in {src:?} {dialect:?}");
        }
    }
}

/// Every combination of the three switches on top of `from`.
fn combinations(from: Dialect) -> impl Iterator<Item = Dialect> {
    (0..8).map(move |bits| {
        from.hide_html_comments(bits & 1 != 0).single_tilde(bits & 2 != 0).commonmark_list_interrupts(bits & 4 != 0)
    })
}

fn inline(i: &Inline) -> String {
    let mut out = unpadded(&i.text);
    // Mark the words with strikethrough. Ignore other styles.
    for s in i.spans.iter().filter(|s| s.2 == Style::Strike) {
        let word = unpadded(&i.text[s.0 as usize..s.1 as usize]);
        out = out.replacen(&word, &format!("<s>{word}</s>"), 1);
    }
    out
}

/// Summarize the blocks on one line. Keep the starting number of each ordered list.
fn show(blocks: &[Block]) -> String {
    let all = blocks.iter().map(|b| match b {
        Block::Para(i) => inline(i),
        Block::Heading(n, i) => format!("h{n}({})", inline(i)),
        Block::Code(c) => format!("code({})", c.trim_end()),
        Block::Quote(inner) => format!("quote({})", show(inner)),
        Block::List { start, items } => {
            let items: Vec<String> = items.iter().map(|i| show(i)).collect();
            format!("{}({})", start.map_or("list".to_owned(), |n| n.to_string()), items.join("; "))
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
fn check(dialect: Dialect, cases: &[(&str, &str)]) {
    for (src, want) in cases {
        assert_eq!(show(&parse_with(src, dialect)), *want, "{src:?}");
        // The same document saved with CRLF.
        let crlf = src.replace('\n', "\r\n");
        assert_eq!(show(&parse_with(&crlf, dialect)).replace("\r\n", "\n"), *want, "{crlf:?}");
    }
}

#[test]
fn the_switches_are_off_by_default_and_change_only_their_own_syntax() {
    let off = Dialect::new().hide_html_comments(false).single_tilde(false).commonmark_list_interrupts(false);
    assert_eq!(Dialect::new(), off);
    let src = "a<!-- b -->c ~d~ ~~e~~\n14. f";
    check(base(), &[(src, "a<!-- b -->c ~d~ <s>e</s> / 14(f)")]);
    check(hiding(), &[(src, "ac ~d~ <s>e</s> / 14(f)")]);
    check(base().single_tilde(true), &[(src, "a<!-- b -->c <s>d</s> <s>e</s> / 14(f)")]);
    check(base().commonmark_list_interrupts(true), &[(src, "a<!-- b -->c ~d~ <s>e</s> 14. f")]);
    // The Markdown builder exposes the same options as Dialect.
    let view = Markdown::new(src).hide_html_comments(true).single_tilde(true).commonmark_list_interrupts(true);
    assert_eq!(view.dialect, combinations(Dialect::new()).last().unwrap());
}

#[test]
fn a_hidden_comment_still_ends_the_block_before_it() {
    check(
        hiding(),
        &[
            ("- a\n<!-- -->\n- b", "list(a) / list(b)"),
            ("1. a\n\n<!-- c\n\nd -->\n1. b", "1(a) / 1(b)"),
            ("> a\n<!-- c -->\nb", "quote(a) / b"),
            ("> <!-- c -->\nb", "quote() / b"),
            ("a\n<!-- c -->\nb", "a / b"),
            ("a[^x]\n\n- b\n<!-- -->\n- c\n\n[^x]: d", "a¹ / list(b) / list(c) / --- / 1(d)"),
            // The indented code belongs to the body, not to the footnote above the comment.
            ("a[^x]\n\n[^x]: b\n<!-- -->\n    c\n\nd", "a¹ / code(c) / d / --- / 1(b)"),
            ("a[^x]\n\n[^x]: b\n\n[^x]: e\n<!-- -->\n    c\n\nd", "a¹ / code(c) / d / --- / 1(b)"),
            // A tight item keeps the text on either side of the comment apart.
            ("- a\n  <!-- c -->\n  b", "list(a / b)"),
            ("- <!-- c -->\n- b", "list(; b)"),
        ],
    );
    // The boundary also matters when the renderer hides all raw HTML.
    check(Dialect::new().hide_html_comments(true), &[("- a\n  <!-- c -->\n  b", "list(a / b)")]);
}

#[test]
fn only_comments_are_hidden() {
    check(
        hiding(),
        &[
            ("<div>Visible text</div>", "<div>Visible text</div>"),
            ("<div>\n<!-- a\nb -->\nc <b>d</b>\n</div>", "<div>\nc <b>d</b>\n</div>"),
            ("<div>\n  a <!-- b\nc -->\n  <!-- d --> e\n</div>", "<div>\n  a \ne\n</div>"),
            ("<!-- a --># b", "# b"),
            ("<!-- a -->    b", "b"),
            ("<div title=\"<!-- a -->\">b</div>", "<div title=\"<!-- a -->\">b</div>"),
            ("<div>`<!-- a -->` it's <!-- b -->c</div>", "<div>`` it's c</div>"),
            ("<!-->a\n\n<!--->b", "a / b"),
            // An unclosed comment and comments in code are text.
            ("<!-- a\n\nb", "<!-- a\n\nb"),
            ("<div>\n<!-- a\n</div>", "<div>\n<!-- a\n</div>"),
            ("a `<!-- b -->`\n\n    <!-- c -->\n\n```\n<!-- d -->\n```", "a <!-- b --> / code(<!-- c -->) / code(<!-- d -->)"),
            ("<pre>\n<!-- a -->\n</pre>", "<pre>\n<!-- a -->\n</pre>"),
            ("<SCRIPT>x = '<!-- a -->'</SCRIPT>", "<SCRIPT>x = '<!-- a -->'</SCRIPT>"),
            ("\\<!-- a -->", "<!-- a -->"),
            // In a line of text, the blanks next to a comment at either end of the line go with it.
            ("a<!-- b -->c <!-- d\ne --> f", "ac  f"),
            ("a <!-- b -->\nc", "a c"),
            ("# <!-- a --> <!-- b --> c <!-- d -->", "h1(c)"),
            ("| <!-- a --> b | c <!-- d --> |\n| --- | --- |\n| <!-- e --> | f |", "table(b | c;  | f)"),
            ("- [x] <!-- a --> b", "list(b)"),
            ("- [~] <!-- a --> <!-- b --> c\n- [~] d <!-- e --> f\n- <!-- g --> [~] h", "list(c; d  f; [~] h)"),
        ],
    );
}

#[test]
fn comments_in_sections_neither_show_nor_open_one() {
    check(
        hiding(),
        &[
            ("<details>\n<summary>Hello</summary>\n<!-- comment -->\n\nInside\n\n</details>", "quote(Hello / Inside)"),
            ("<details><!-- a --><summary>b<!-- > c --> d</summary>\n\ne\n\n</details>\n\nf", "quote(b d / e) / f"),
            ("<!-- a > <details> -->\n\nb", "b"),
            ("<!--\n<details>\n<summary>a</summary>\n-->\n\nb", "b"),
            ("a <!-- > <details> --> b\n\nc", "a  b / c"),
            ("> <details>\n> <!-- a\n> </details>\n> -->\n>\n> b\n\nc", "quote(quote(b)) / c"),
        ],
    );
}

/// The byte ranges exclude quote and list markers for both LF and CRLF input.
#[test]
fn comment_ranges_are_bytes_of_the_block() {
    let block = "<div title=\"<!-- 속성 -->\" data-a='<!-- 둘 -->'>가<!-- 나\n다 --><b>라</b>\n  <!---->마<!-- 바 --> `<!-- 사 -->`\n</div>\n";
    for block in [block.to_owned(), block.replace('\n', "\r\n")] {
        let shown: String = {
            let mut from = 0;
            let mut out = String::new();
            for r in html_comments(&block) {
                assert!(block[r.clone()].starts_with("<!--") && block[r.clone()].ends_with("-->"), "{r:?}");
                out.push_str(&block[from..r.start]);
                from = r.end;
            }
            out + &block[from..]
        };
        let want = "<div title=\"<!-- 속성 -->\" data-a='<!-- 둘 -->'>가<b>라</b>\n  마 ``\n</div>\n";
        assert_eq!(shown.replace("\r\n", "\n"), want);
        // Nesting the block in a quote, list or footnote must not change which comments are hidden.
        for (first, rest) in [("", ""), ("> ", "> "), ("- ", "  "), ("> 1. ", ">    "), ("[^a]\n\n[^a]: ", "    ")] {
            let mut doc = String::new();
            for (n, line) in block.split_inclusive('\n').enumerate() {
                doc.push_str(if n == 0 { first } else { rest });
                doc.push_str(line);
            }
            for d in combinations(base()).filter(|d| d.hide_html_comments) {
                let rendered = Rendered::new_with(&doc, d);
                let text = rendered.texts().find(|t| t.contains("<div")).expect("the block is drawn").replace("\r\n", "\n");
                assert_eq!(text.lines().map(str::trim_start).collect::<Vec<_>>(), want.lines().map(str::trim_start).collect::<Vec<_>>(), "{doc:?}");
                leads_back(&doc, d);
            }
        }
    }
}

#[test]
fn one_tilde_or_two_strike_a_word() {
    check(
        base().single_tilde(true),
        &[
            ("~a~ ~~b~~ c~~~d~~~", "<s>a</s> <s>b</s> c~~~d~~~"),
            ("가~나~다, ~라", "가<s>나</s>다, ~라"),
            ("10~20, 30~40", "10<s>20, 30</s>40"),
            ("10\\~20, 30\\~40 `~a~`", "10~20, 30~40 ~a~"),
            ("~~~\n~a~\n~~~\n\n    ~b~", "code(~a~) / code(~b~)"),
            // Runs of different lengths do not pair.
            ("~a~~ b", "~a~~ b"),
            ("~~a~ b", "~~a~ b"),
            ("<details><summary>~a~</summary>\n\n~b~\n\n</details>", "quote(<s>a</s> / <s>b</s>)"),
            ("| ~a~ |\n| --- |\n| ~b~ |", "table(<s>a</s>; <s>b</s>)"),
            // The tilde in the task marker cannot pair with the one in the range.
            ("- [~] 10~20 min", "list(10~20 min)"),
            ("- [~] a ~b~", "list(a <s>b</s>)"),
        ],
    );
    check(base(), &[("~a~ ~~b~~", "~a~ <s>b</s>"), ("- [~] 10~20 min", "list(10~20 min)")]);
}

/// A `[~]` marker must leave the formatting of the item and the following blocks intact.
#[test]
fn the_box_of_a_task_in_progress_pairs_with_no_tilde() {
    let texts = [
        "10~20 ~정상~",
        "~~강조~~ 10~20",
        "~~가 ~나~ 다~~ 라~마",
        "**가~나** 다",
        "*가~나* ~다~ **라**",
        "가~나 다~라",
        "~가~",
        "가~",
        "`~가~` 나~다",
        "[가~나](b) ~다~",
        "![가~나](c.png) 다~",
        // At the start of the line, a comment without a box opens an HTML block.
        "다 <!-- ~ --> 가~나",
        "\\~가~나",
        "가~나\n  다~라 **마**",
        "가~나\n\n  다~라~",
        "가~나\n  - [~] 다~라 ~마~\n  - 바~사~",
        "가 [~] 나~",
        "가~나 | 다~라\n  --- | ---\n  ~마~ | 바~",
    ];
    // The next item, and the next block, start afresh.
    let around = [("", ""), ("", "\n- 아~자~차 ~카~"), ("- [~] 아~자\n", "\n\n아~자~차 ~카~"), ("> ", "")];
    for d in combinations(base()).chain(combinations(Dialect::new())) {
        for text in texts {
            for (front, back) in around {
                for eol in ["\n", "\r\n"] {
                    let doc = |mark: &str| {
                        let text = text.replace("- [~] ", &format!("- {mark}"));
                        let front = front.replace("- [~] ", &format!("- {mark}"));
                        let quoted = if front == "> " { text.replace('\n', "\n> ") } else { text };
                        format!("{front}- {mark}{quoted}{back}").replace('\n', eol)
                    };
                    let (boxed, plain) = (doc("[~] "), doc(""));
                    let (got, want) = (parse_with(&boxed, d), parse_with(&plain, d));
                    assert_eq!(got, want, "{boxed:?} {d:?}");
                    assert_eq!(*parse_cached_with(&boxed, d), want, "{boxed:?} {d:?}");
                    leads_back(&boxed, d);
                }
            }
        }
    }
}

/// Beyond the nesting limit, the renderer can show an item as source text.
#[test]
fn a_box_is_never_drawn_as_the_parser_reads_it() {
    for depth in [1, 100, 200, 300, 600] {
        for text in ["[~] 가~나 다~라", "[~] 가\n[~] 나 ~다~ 라", "[~] ```\n[~] 가나다라\n```"] {
            let src = format!("{}{text}", "- ".repeat(depth));
            for d in combinations(base()) {
                let shown = Rendered::new_with(&src, d).texts().collect::<Vec<_>>().join("\n");
                assert!(!shown.contains("[]]"), "{depth} {text:?} {d:?}");
                let letters: String = shown.chars().filter(|c| "가나다라".contains(*c)).collect();
                assert_eq!(letters, "가나다라", "{depth} {text:?} {d:?}");
            }
        }
    }
}

/// A formula immediately after the marker keeps one leading space with all eight settings.
#[cfg(feature = "math")]
#[test]
fn the_box_of_a_task_in_progress_leaves_formulas_whole() {
    let texts = ["$x~y$ 가~나 $z~w$", "가~나 $x~y$ 다~라", "~가~ $x~y$ ~~나~~ 다~", "가~나\n\n  $$\n  - [~] a ~ b\n  $$\n\n  다~라 ~마~"];
    for d in combinations(base()) {
        for text in texts {
            let got = show(&parse_with(&format!("- [~] {text}\n- 바~사~아 ~자"), d)).replacen("( ", "(", 1);
            assert_eq!(got, show(&parse_with(&format!("- {text}\n- 바~사~아 ~자"), d)), "{text:?} {d:?}");
        }
    }
}

#[cfg(feature = "math")]
#[test]
fn a_tilde_in_a_formula_strikes_nothing() {
    for dialect in combinations(base()) {
        for src in ["$x~y~z$", "$x~y$ and $z~w$", "$$\na ~ b ~ c\n$$"] {
            assert!(!show(&parse_with(src, dialect)).contains("<s>"), "{src:?} {dialect:?}");
        }
    }
}

#[test]
fn only_a_list_from_one_interrupts_a_paragraph() {
    check(
        base().commonmark_list_interrupts(true),
        &[
            ("a\n14. b\n15. c", "a 14. b 15. c"),
            ("a\n1. b\n2. c", "a / 1(b; c)"),
            ("a\n\n14. b\n15. c", "a / 14(b; c)"),
            ("14. a\n15. b\n16. c", "14(a; b; c)"),
            ("> a\n> 2. b", "quote(a 2. b)"),
            ("- a\n  2. b\n- c", "list(a 2. b; c)"),
            ("- a\n\n  2. b\n- c", "list(a / 2(b); c)"),
            ("1. a\n   1. b\n   2. c\n2. d", "1(a / 1(b; c); d)"),
            ("a\n- b", "a / list(b)"),
            ("a[^x]\n\n[^x]: b\n    3. c", "a¹ / --- / 1(b 3. c)"),
        ],
    );
}

#[test]
fn a_list_after_a_quote_or_a_footnote_starts_at_any_number() {
    let cases = [
        ("> a\n2. b\n3. c", "quote(a) / 2(b; c)"),
        ("> a\nb\n2. c", "quote(a b) / 2(c)"),
        ("> - a\n2. b", "quote(list(a)) / 2(b)"),
        ("- > a\n  2. b", "list(quote(a) / 2(b))"),
        ("> a\n-\nb", "quote(a) / list() / b"),
        ("a[^x]\n\n[^x]: b\n2. c", "a¹ / 2(c) / --- / 1(b)"),
        ("a[^x]\n\n[^x]: b\n[^x]: d\n2. c", "a¹ / 2(c) / --- / 1(b)"),
        // The quote marker or indentation keeps these lines in the same paragraph.
        ("> a\n> 2. b", "quote(a 2. b)"),
        ("> a\n    2. b", "quote(a 2. b)"),
        ("- > a\n  > 2. b", "list(quote(a 2. b))"),
        ("a[^x]\n\n[^x]: b\n    2. c", "a¹ / --- / 1(b 2. c)"),
    ];
    check(base().commonmark_list_interrupts(true), &cases);
    // By default, Rune starts the list inside the blockquote.
    check(base(), &[("> a\n2. b\n3. c", "quote(a / 2(b; c))")]);
}

#[test]
fn a_table_ends_where_the_next_block_starts() {
    let table = "| a |\n| --- |\n| b |\n";
    let after = |rest: &str| format!("{table}{rest}");
    let quoted = |rest: &str| format!("{}{rest}", table.replace("| a", "> | a").replace("\n| ", "\n> | "));
    let nested = |rest: &str| format!("- {}{rest}", table.replace("\n| ", "\n  | "));
    let cases = [
        (after("<img src=c.png alt=d>"), "table(a; b) / <img src=c.png alt=d>"),
        (after("</span>\nc\n\nd"), "table(a; b) / </span>\nc / d"),
        (after("    c"), "table(a; b) / code(c)"),
        (after("\tc\nd"), "table(a; b) / code(c) / d"),
        (after("    | c |"), "table(a; b) / code(| c |)"),
        ("| a |\n| --- |\n    c".to_owned(), "table(a) / code(c)"),
        (quoted(">     c"), "quote(table(a; b) / code(c))"),
        (quoted("> <img src=c.png>"), "quote(table(a; b) / <img src=c.png>)"),
        (quoted("    c"), "quote(table(a; b)) / code(c)"),
        (nested("      c"), "list(table(a; b) / code(c))"),
        (nested("  <img src=c.png>"), "list(table(a; b) / <img src=c.png>)"),
        // These lines are still rows.
        (after("c"), "table(a; b; c)"),
        (after("   c"), "table(a; b; c)"),
        (after("||\n| c |"), "table(a; b; ; c)"),
        (after("| <img src=c.png alt=d> |"), "table(a; b; <img src=c.png alt=d>)"),
        (after("<img src=c.png alt=d> |"), "table(a; b; <img src=c.png alt=d>)"),
        (after("<b>c</b>"), "table(a; b; <b>c</b>)"),
        (quoted("> c"), "quote(table(a; b; c))"),
        (nested("  c"), "list(table(a; b; c))"),
    ];
    for (src, want) in &cases {
        for d in [base(), base().commonmark_list_interrupts(true)] {
            check(d, &[(src, want)]);
        }
    }
}

/// Documents in which every switch matters, next to syntax that the switches must leave alone.
fn documents() -> Vec<String> {
    let mixed = "가 ~나~ <!-- 다 --> 라\n14. 마\n\n- a ~~b~~\n<!-- c\nd -->\n- e\n  2. f\n\n> <!-- g -->\nh `~i~ <!-- j -->`\n\n<div>\nk<!-- l --> m\n</div>\n\n1. n\n2. o <!-- p -->\n   3. q\n";
    let table = "| ~a~ | b |\n| --- | --- |\n| <!-- c --> | d |\n| e | f<!--\n<!-- g -->\nh\n7. i";
    let section = "<details>\n<summary>~a~<!-- b --></summary>\n<!-- c -->\n\nd\n4. e\n\n</details>\n\nf[^x]\n\n[^x]: g\n<!-- -->\n    h\n\n- [~] ~~i~~ 1~2 ~j~\n- [~] <!-- k --> **l~m** n~";
    let edges = "> ~a~\n2. b<!-- c -->\n\n> | d |\n> | - |\n> | e |\n    f\n\n| g |\n| - |\n| h |\n<img src=i alt=j>\n\n| k |\n| - |\n    l\n\nm[^x]\n\n[^x]: n\n3. o";
    [mixed, table, section, edges].iter().flat_map(|d| [d.to_string(), d.replace('\n', "\r\n")]).collect()
}

fn prefixes(doc: &str) -> impl DoubleEndedIterator<Item = &str> {
    (0..=doc.len()).filter(|&i| doc.is_char_boundary(i)).map(|i| &doc[..i])
}

#[test]
fn the_caches_keep_every_combination_apart() {
    for doc in documents() {
        let want: Vec<Vec<Block>> = combinations(base()).map(|d| parse_with(&doc, d)).collect();
        // At least one option must change each document to exercise the cache.
        assert!((0..3).any(|bit| want[0] != want[1 << bit]), "{doc:?}");
        for round in 0..3 {
            for (d, want) in combinations(base()).zip(&want) {
                assert_eq!(*parse_cached_with(&doc, d), *want, "round {round} {d:?}");
                assert_eq!(*stream_cached_with_meta(&doc, d).0.0, parse_streaming_with(&doc, d).0, "round {round} {d:?}");
            }
        }
    }
}

/// Append one character at a time and alternate between all eight settings.
#[test]
fn a_growing_document_reads_like_a_whole_one() {
    for doc in documents() {
        for src in prefixes(&doc) {
            for d in combinations(base()).chain(combinations(Dialect::new())) {
                let (blocks, sources, tasks, starts, maps) = doc_cached_with_meta(src, d).0;
                let (want, want_sources, want_tasks, _, want_starts, want_maps) = parse_doc_with(src, d);
                assert_eq!(*blocks, want, "{src:?} {d:?}");
                assert_eq!((&*sources, &*tasks, &*starts, &*maps), (&want_sources, &want_tasks, &want_starts, &want_maps), "{src:?} {d:?}");
                let (blocks, _, _, starts, maps) = stream_cached_with_meta(src, d).0;
                let (want, _, _, _, want_starts, want_maps) = parse_streaming_with(src, d);
                assert_eq!((&*blocks, &*starts, &*maps), (&want, &want_starts, &want_maps), "streaming {src:?} {d:?}");
            }
        }
    }
}

#[test]
fn the_tail_probe_agrees_with_the_parser() {
    let columns = |blocks: &[Block]| match blocks.last() {
        Some(Block::Table(t)) => t.align.len().max(t.head.len()),
        _ => 0,
    };
    for doc in documents() {
        // Without sections or footnotes, the probe reads the events directly.
        for d in combinations(Dialect::new()).chain(combinations(Dialect::new().html_as_text(true))) {
            for src in prefixes(&doc) {
                let (raw, tail, refs) = parse_doc_tail(src, d);
                let (p_tail, p_refs, p_columns, _) = probe_doc_tail(src, d);
                assert_eq!((p_tail, p_refs, p_columns), (tail, refs, columns(&raw.0)), "{src:?} {d:?}");
            }
        }
    }
}

#[test]
fn search_and_source_ranges_see_what_is_drawn() {
    let src = "a <!-- secret --> ~b~\n14. c\n\n<div>\n<!-- secret\nsecret -->\n  d<!-- secret -->e\n</div>\n";
    let all = combinations(base()).last().unwrap();
    assert!(find_with(src, "secret", Case::Sensitive, all).is_empty());
    assert_eq!(find_with(src, "secret", Case::Sensitive, base()).len(), 4);
    assert_eq!(find_with(src, "b 14. c", Case::Sensitive, all).len(), 1);
    assert!(find_with(src, "~b~", Case::Sensitive, all).is_empty());
    for d in combinations(base()) {
        let rendered = Rendered::new_with(src, d);
        for (n, text) in rendered.texts().enumerate() {
            for (at, c) in text.char_indices().filter(|(_, c)| c.is_ascii_alphabetic()) {
                let ranges = rendered.source_ranges(src, n, at..at + 1);
                let found: Vec<&str> = ranges.iter().map(|r| &src[r.clone()]).collect();
                assert_eq!(found, [c.to_string()], "{c} at {at} of {text:?} {d:?}");
            }
        }
    }
    // `\0` changes length in the parser, so the parts of its line keep the whole line's range.
    let nul = "<div>a\0<!-- b -->c</div>";
    let rendered = Rendered::new_with(nul, all);
    assert_eq!(rendered.texts().collect::<Vec<_>>(), ["<div>a\u{fffd}c</div>"]);
    assert_eq!(rendered.source_ranges(nul, 0, 0..5), [0..nul.len()]);
}

#[test]
fn written_numbers_follow_the_items_that_are_drawn() {
    let src = "a\n14. b\n15. c\n\n3. d\n3. e\n";
    assert_eq!(written_list_numbers(src, base()), [Some(14), Some(15), Some(3), Some(3)]);
    assert_eq!(written_list_numbers(src, base().commonmark_list_interrupts(true)), [Some(3), Some(3)]);
}

struct Doc(&'static str, Dialect);

fn view(s: &Doc, _: &mut Cx<Doc>) -> El {
    let md = Markdown::new(s.0).dialect(s.1).selectable(true).copy_source(true);
    md.build(&Kit::neutral(true)).key("md").w(400.0)
}

/// Copy the block or item at `path` and return the clipboard text.
fn copied(src: &'static str, dialect: Dialect, path: &str) -> String {
    let mut rt = Runtime::new(Doc(src, dialect), view, (480.0, 800.0), Env::new(true, 2.0));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    rt.frame(0.0);
    let found = rt.elements().into_iter().find(|e| e.path.ends_with(path)).map(|e| e.path);
    let at = found.unwrap_or_else(|| panic!("{path} of {src:?}"));
    rt.update(|_, tx| tx.select_all_text(at));
    rt.frame(1.0 / 60.0);
    rt.key(KeyEvent { key: Key::Command('c'), mods: Mods { cmd: true, ..Mods::default() } });
    rt.frame(1.0 / 60.0);
    clipboard.text().map(|t| t.to_string()).unwrap_or_default()
}

/// Copying a list item returns its original Markdown, including the list marker.
#[test]
fn copying_a_list_item_takes_its_source() {
    let all = combinations(base()).last().unwrap();
    let src = "- a\n  2. ~b~\n- c\n\nend";
    assert_eq!(copied(src, all, "md/b0/i0/#1/b0"), "- a\n  2. ~b~");
    assert_eq!(copied(src, all, "md/b0/i1/#1/b0"), "- c");
    let src = "- [~] ~~a~~ 1~2 ~b~\n- [~] <!-- c --> d~e\n- f~g\n\nend";
    assert_eq!(copied(src, all, "md/b0/i0/#1/b0"), "- [~] ~~a~~ 1~2 ~b~");
    assert_eq!(copied(src, all, "md/b0/i1/#1/b0"), "- [~] <!-- c --> d~e");
    assert_eq!(copied(src, all, "md/b0/i2/#1/b0"), "- f~g");
    // The hidden comment must not change the index of the nested list.
    let src = "- a\n\n  <!-- c -->\n\n  - b\n  - d\n\nend";
    assert_eq!(copied(src, all, "md/b0/i0/#1/b1/i0/#1/b0"), "  - b");
}

/// The item maps keep one entry per drawn block.
#[test]
fn maps_stay_beside_their_blocks() {
    fn walk(blocks: &[Block], maps: &[BlockMap]) {
        assert_eq!(blocks.len(), maps.len());
        for (b, m) in blocks.iter().zip(maps) {
            match (b, m) {
                (Block::Quote(b), BlockMap::Quote(m, _)) => walk(b, m),
                (Block::List { items, .. }, BlockMap::List(m)) => {
                    assert_eq!(items.len(), m.len());
                    items.iter().zip(m).for_each(|(b, m)| walk(b, m));
                }
                _ => {}
            }
        }
    }
    for (doc, d) in documents().iter().flat_map(|doc| combinations(base()).map(move |d| (doc, d))) {
        let parsed = parse_doc_with(doc, d);
        walk(&parsed.0, &parsed.5);
    }
}
