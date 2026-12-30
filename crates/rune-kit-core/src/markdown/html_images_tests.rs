//! Test HTML image parsing, block boundaries and source ranges in complete and growing documents.

use std::collections::BTreeMap;

use super::cache::{doc_cached_with_meta, stream_cached_with_meta};
use super::parser::{BlockMap, parse_doc_tail, probe_doc_tail};
use super::stream::parse_streaming_with;
use super::*;

/// Use the same settings for both runs except for `html_images`.
fn plain() -> Dialect {
    let all = Dialect::new().html_as_text(true).html_breaks(true).alerts(true).details(true).footnotes(true);
    all.hide_html_comments(true).single_tilde(true).commonmark_list_interrupts(true).footnote_links(true)
}

fn images() -> Dialect {
    plain().html_images(true)
}

/// List the image sources as `media=srcset, …, src`, with the fallback last.
fn files(src: &str) -> String {
    let Some(picture) = HtmlPicture::parse(src) else { return src.to_owned() };
    let sources = picture.sources.iter().map(|s| format!("{}={}", s.media, s.srcset));
    sources.chain([picture.src.clone()]).collect::<Vec<_>>().join(", ")
}

/// Summarize the blocks on one line. Keep the starting number of each ordered list.
fn show(blocks: &[Block]) -> String {
    let all = blocks.iter().map(|b| match b {
        Block::Para(i) => unpadded(&i.text),
        Block::Heading(n, i) => format!("h{n}({})", unpadded(&i.text)),
        Block::Code(c) => format!("code({})", c.trim_end()),
        Block::Quote(inner) => format!("quote({})", show(inner)),
        Block::List { start, items } => {
            let items: Vec<String> = items.iter().map(|i| show(i)).collect();
            format!("{}({})", start.map_or("list".to_owned(), |n| n.to_string()), items.join("; "))
        }
        Block::Table(t) => {
            let rows = std::iter::once(&t.head).chain(&t.rows);
            let rows: Vec<String> =
                rows.map(|r| r.iter().map(|i| unpadded(&i.text)).collect::<Vec<_>>().join(" | ")).collect();
            format!("table({})", rows.join("; "))
        }
        Block::Image { src, alt, .. } => format!("[{alt}]({})", files(src)),
        Block::Rule => "---".to_owned(),
        other => format!("{other:?}"),
    });
    all.collect::<Vec<_>>().join(" / ")
}

#[track_caller]
fn check(dialect: Dialect, cases: &[(&str, &str)]) {
    let mut wrong = Vec::new();
    for (src, want) in cases {
        // The same document saved with CRLF.
        for src in [src.to_string(), src.replace('\n', "\r\n")] {
            let shown = show(&parse_with(&src, dialect)).replace("\r\n", "\n");
            if shown != *want {
                wrong.push(format!("{src:?}\n  shown: {shown:?}\n  want:  {want:?}"));
            }
            leads_back(&src, dialect);
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Each visible Hangul syllable must map to the same character in `src`. `갸` and `냐` stand for
/// descriptions that the parser joins from several pieces. They map to a range around them.
#[track_caller]
fn leads_back(src: &str, dialect: Dialect) {
    let rendered = Rendered::new_with(src, dialect);
    for (n, text) in rendered.texts().enumerate() {
        for (at, c) in text.char_indices().filter(|(_, c)| ('가'..='힣').contains(c)) {
            let ranges = rendered.source_ranges(src, n, at..at + c.len_utf8());
            let found: Vec<&str> = ranges.iter().map(|r| &src[r.clone()]).collect();
            let is_right = match c {
                '갸' | '냐' => found.len() == 1 && found[0].contains(c),
                _ => found == [c.to_string()],
            };
            assert!(is_right, "{c} at {at} of {text:?} leads to {found:?} in {src:?} {dialect:?}");
        }
    }
}

#[test]
fn html_images_is_off_by_default() {
    let src = "<img src=a>\n\n가 <img src=b> 나";
    assert_eq!(Dialect::new(), Dialect::new().html_images(false));
    check(Dialect::new(), &[(src, "가  나")]);
    check(plain(), &[(src, "<img src=a> / 가 <img src=b> 나")]);
    check(images(), &[(src, "[](a) / 가 / [](b) /  나")]);
    // Other HTML stays hidden if the app does not show it as text.
    let only = Dialect::new().html_images(true);
    check(only, &[(src, "[](a) / 가 / [](b) /  나"), ("- 가\n  <p>나 <img src=a> 다</p>\n  라", "list(가 / [](a))")]);
    for src in ["# 가\n\n<b>나</b> ![다](a.png \"라\")\n\n- 마\n<!-- -->\n- 바", "<p>가</p>\n\n<picture>나", "| <a> |\n| - |\n| 가 |"] {
        assert_eq!(parse_doc_with(src, images()).0, parse_doc_with(src, plain()).0, "{src:?}");
    }
}

/// The parser reads the blocks first, so an image never moves the text around it.
#[test]
fn an_image_stays_in_its_block() {
    check(images(), &[
        ("> - <img src=\"a.png\">\n2. 가", "quote(list([](a.png))) / 2(가)"),
        ("1. <img src=\"a.png\">\n2. 가", "1([](a.png); 가)"),
        (
            "가[^x]\n\n[^x]: 나\n\n[^x]: - <img src=\"a.png\">\n2. 다\n\n라",
            "가¹ / 2(다) / 라 / --- / 1(나 ↩)",
        ),
        ("가[^x]\n\n[^x]: <img src=a>\n나", "가¹ / 나 / --- / 1([](a) / ↩)"),
        ("> <img src=a>\n나", "quote([](a)) / 나"),
        ("> > <img src=a>\n> 나", "quote(quote([](a)) / 나)"),
        ("- 가\n\n  <p>\n  <img src=a>\n  </p>\n- 나", "list(가 / [](a); 나)"),
        // An HTML block can follow a paragraph directly.
        ("가\n<p><img src=a></p>\n나", "가 / [](a) / 나"),
        ("> 가\n> <p>\n> <img src=a>\n> </p>\n", "quote(가 / [](a))"),
        ("<div><img src=a>\n\n**가**\n\n</div>", "[](a) / 가"),
        // Headings, links and emphasis show the alt text, just as they do for Markdown images.
        ("# <img src=a alt=가> 나", "h1(가 나)"),
        ("[<img src=a alt=가>](b) *<img src=c alt=나>*", "가 나"),
        // The last line can become the head of a table, but only if no image splits it.
        ("| 가 <img src=a> 나 | 다 |", "| 가 / [](a) /  나 | 다 |"),
        ("라\n\n| 가 | 나 |", "라 / table(가 | 나)"),
        ("| *가 | <img src=a> 나* |", "table(*가 | <img src=a> 나*)"),
        ("| <img src=a alt='갸\\|냐'> |\n| --- |\n| <a href=b><img src=a alt=다></a> 라 |", "table(갸|냐; 다 라)"),
    ]);
}

#[test]
fn text_beside_an_image_stays_in_order() {
    check(images(), &[
        ("<div>가 <img src=\"a.png\"> 나</div>", "가 / [](a.png) / 나"),
        ("<div>가<img src=a>나</div>", "가 / [](a) / 나"),
        ("<h1><img src=a>\n  가\n  <b>나</b>\n</h1>", "[](a) / 가\n<b>나</b>"),
        ("가 <!-- b --> <img src=a>\n나", "가 / [](a) / 나"),
        ("<img src=a><img src=b>\n<img src=c>", "[](a) / [](b) / [](c)"),
        ("<img src=a><br>\n가", "[](a) / \n 가"),
        ("<p><img src=a><br>\n  가</p>", "[](a) / <br>\n가"),
        // Text in an HTML block is not Markdown.
        ("<!-- c --><img src=a># 가 *나* `다` [라](b) $x$ \\*", "[](a) / # 가 *나* `다` [라](b) $x$ \\*"),
        ("<section>\n    *가*\n1. 나\n<img src=a></section>\n\n*다*", "<section>\n*가*\n1. 나 / [](a) / </section> / 다"),
        // Without a source, an image is its description.
        ("<img src='' alt=가> 나", "가 나"),
        ("<img alt=가> 나", "<img alt=가> 나"),
    ]);
}

#[test]
fn the_tags_around_an_image_are_left_out_in_pairs() {
    check(images(), &[
        ("<p align=\"center\">\n    <img src=a width=200>\n</p>\n\n가", "[](a) / 가"),
        ("<div><a href=\"b\">\n<picture>\n<img src=a>\n</picture>\n</a></div>", "[](a)"),
        ("<H1><img src=a> 가</H1>", "[](a) / 가"),
        ("가 <a href=x><img src=a></a> 나", "가 / [](a) /  나"),
        ("<span> 가 <img src=a></span>", "가 / [](a)"),
        ("<div>\n\n<img src=a>\n\n# 가\n\n</div>", "[](a) / h1(가)"),
        ("<div>\n\n- 가 <img src=a>\n\n</div>", "list(가 / [](a))"),
        // Not a pair around an image, or in different containers.
        ("<p>가</p> <img src=a>", "<p>가</p> / [](a)"),
        ("가 <p>. <img src=a>", "가 <p>. / [](a)"),
        ("<img src=a></p>", "[](a) / </p>"),
        ("- <div>\n- <img src=a>\n- </div>", "list(<div>; [](a); </div>)"),
        ("> <div>\n\n<img src=a>\n\n</div>", "quote(<div>) / [](a) / </div>"),
        ("<section><img src=a></section>", "<section> / [](a) / </section>"),
        ("| <a> | <img src=a alt=가></a> |\n| - | - |", "table(<a> | 가</a>)"),
    ]);
}

#[test]
fn a_picture_needs_only_sources_and_an_image() {
    let dark = "(prefers-color-scheme: dark)";
    let both = format!("<picture>\n  <source media=\"{dark}\" srcset=\"dark.png\">\n  <source media=\"{dark}\" srcset=\"later.png\">\n  <img src=\"base.png\" alt=\"그림\">\n</picture>");
    let shown = format!("[그림]({dark}=dark.png, {dark}=later.png, base.png)");
    let quoted: String = both.lines().map(|l| format!("> {l}\n")).collect();
    let inline = both.replace('\n', " ");
    check(images(), &[
        (&both, &shown),
        (&format!("{quoted}가"), &format!("quote({shown}) / 가")),
        (&format!("가 {inline} 나"), &format!("가 / {shown} /  나")),
        (&format!("가 {both}\n나"), &format!("가 / {shown} / 나")),
        // Comments and blank lines between the tags.
        ("<picture><!-- <img src=a> -->\n<source srcset=b><!--\n--> <img src=c></picture>", "[](=b, c)"),
        ("<picture>\n\n<source srcset=b>\n\n<img src=c>\n\n</picture>\n\n가", "[](=b, c) / 가"),
        // Without a source to choose from, the image is an ordinary one.
        ("<picture><source media=x><img src=c></picture>", "[](c)"),
        // An incomplete picture hides nothing.
        ("<picture>\n<source srcset=b>\n<img src=c>\n\n가\n\n나", "<picture>\n<source srcset=b> / [](c) / 가 / 나"),
        ("<picture>\n\n가\n\n<img src=c>\n</picture>", "<picture> / 가 / [](c) / </picture>"),
        ("<picture><source srcset=b></picture>\n가", "<picture><source srcset=b></picture> 가"),
        ("<picture><img src=a><img src=b></picture>", "<picture> / [](a) / [](b) / </picture>"),
        ("<picture><img src=a><source srcset=b></picture>", "<picture> / [](a) / <source srcset=b></picture>"),
        ("<picture>가<img src=a></picture>", "<picture>가 / [](a) / </picture>"),
        ("<picture>`가`<img src=a></picture>", "<picture>가 / [](a) / </picture>"),
        ("<picture><picture><img src=a></picture>", "<picture> / [](a)"),
        // A picture never leaves its quote or list.
        ("> <picture>\n<img src=a>\n</picture>", "quote(<picture>) / [](a) / </picture>"),
        ("- <picture>\n- <img src=a>\n- </picture>", "list(<picture>; [](a); </picture>)"),
    ]);
}

#[test]
fn only_complete_tags_outside_code_are_images() {
    check(images(), &[
        ("<IMG\n  ALT='갸 > \"냐\"'\n  src = \"a b.png\" hidden />", "[갸 > \"냐\"](a b.png)"),
        ("<img alt=\"가\n나\" src=a>", "[가 나](a)"),
        ("다 <img alt=\"가\n나\" src=a>", "다 / [가 나](a)"),
        ("> <img alt=\"갸\n> 냐\" src=a>", "quote([갸 냐](a))"),
        ("<img src=a src=b alt=가 alt=나>", "[가](a)"),
        ("<img src=a", "<img src=a"),
        ("<div><img src=\"a></div>\n<img src=b>", "<div><img src=\"a></div> / [](b)"),
        ("<div><img src=a\"b> <img src=c alt=\">\">", "<div><img src=a\"b> / [>](c)"),
        ("<div><image src=a> <img-b src=a> <img src>", "<div><image src=a> <img-b src=a> <img src>"),
        (r"\<img src=a> &lt;img src=a>", "<img src=a> <img src=a>"),
        ("`<img src=a>` 가", "<img src=a> 가"),
        ("```html\n<img src=a>\n```", "code(<img src=a>)"),
        ("    <img src=a>", "code(<img src=a>)"),
        ("<pre>\n<img src=a>\n</pre>", "<pre>\n<img src=a>\n</pre>"),
        ("<pre>가\n\n나</pre>", "<pre>가\n\n나</pre>"),
        ("<script>const s = '<img src=a>';</script>", "<script>const s = '<img src=a>';</script>"),
        ("<style>\n<img src=a>\n\n</style>\n<img src=b>", "<style>\n<img src=a>\n\n</style> / [](b)"),
        ("<!-- <img src=a> -->\n가", "가"),
        // CommonMark reads no Markdown in an HTML block, not even code or an escape.
        ("<div>\n`<img src=a>` \\<img src=b>\n</div>", "` / [](a) / ` \\ / [](b)"),
    ]);
}

#[test]
fn a_section_keeps_its_image() {
    let sections = |src: &str| {
        let maps = parse_doc_with(src, images()).5;
        let is_details = |m: &&BlockMap| matches!(m, BlockMap::Quote(_, parser::QuoteMeta::Details(_)));
        maps.iter().filter(is_details).count()
    };
    for (src, want) in [
        ("<details>\n<img src=a>\n</details>\n\n가", "quote([](a)) / 가"),
        ("<details><summary>가</summary><img src=a> 나</details>", "quote(가 / [](a) / 나)"),
        ("<details>\n<summary>가</summary>\n\n<p><img src=a></p>\n\n나\n\n</details>\n\n다", "quote(가 / [](a) / 나) / 다"),
        // The description of an image is not Markdown, even in a summary.
        ("<details>\n<summary>\n <a href=b><img src=a alt='*가*'></a> *나*\n</summary>\n\n다\n\n</details>", "quote(*가* 나 / 다)"),
        ("<details><summary><img src=a alt='<b>라\n*마*'>나</summary>\n\n다\n\n</details>", "quote(<b>라 *마*나 / 다)"),
        ("<details><summary>가<img src=a alt='나\n라'>\n<b>마</b>\n<img src=b></summary>\n\n다\n\n</details>", "quote(가나 라 <b>마</b> / 다)"),
        // A summary with a block of its own is shown as written.
        ("<details><summary>가\n<div>\n<img src=a alt='나 *b*'>\n<b>다</b>\n</summary>\n\n라\n\n</details>", "quote(가\n<div>\n나 *b* <b>다</b> / 라)"),
        ("<details open>\n<summary>가</summary>\n<img src=a alt='</details>'>\n나\n</details>", "quote(가 / [</details>](a) / 나)"),
        ("<details>\n<summary>가</summary>\n\n<picture>\n<img src=a>\n\n</details>\n\n나", "quote(가 / <picture> / [](a)) / 나"),
    ] {
        check(images(), &[(src, want)]);
        assert_eq!(sections(src), 1, "{src:?}");
    }
    // Rune reads sections line by line, so an attribute can hold the end of one.
    let src = "<details>\n<summary>가</summary>\n<p><img src=a alt='\n</details>\n'></p>\n\n나";
    check(images(), &[(src, "quote(가 / <p><img src=a alt=') / '></p> / 나")]);
    assert_eq!(parse_doc_with(src, images()).0, parse_doc_with(src, plain()).0);
    assert_eq!(sections(src), 1);
}

/// Rune reads the tags of sections line by line. Text on such a line stays, with or without a
/// matching tag and on either side of an image.
#[test]
fn text_beside_a_section_tag_stays_with_its_lines() {
    check(images(), &[
        // Without a section around them, the tags are left out as in a line of text.
        ("<div>가<img src=a>나</details>다</div>\n\n라", "가 / [](a) / 나 / 다 / 라"),
        ("<div>가</details>나<img src=a>다</div>\n\n라", "가 / 나 / [](a) / 다 / 라"),
        ("<div>가<img src=a>나</summary>다</div>\n\n라", "가 / [](a) / 나다 / 라"),
        ("<div>가</summary>나<img src=a>다</div>\n\n라", "가나 / [](a) / 다 / 라"),
        ("<div>가<summary>나<img src=a>다</div>\n\n라", "가나 / [](a) / 다 / 라"),
        ("<div>가<img src=a>나<summary>다</summary>라</div>\n\n마", "가 / [](a) / 나다라 / 마"),
        ("<div>가<summary>나<img src=a>다</summary>라</div>\n\n마", "가나 / [](a) / 다라 / 마"),
        ("가 <img src=a> 나</details>다</summary>라", "가 / [](a) /  나 / 다라"),
        ("<div>\n가\n<img src=a>\n나</details> 다\n라\n</div>\n\n마", "가 / [](a) / 나 / 다\n라 / 마"),
        ("<div>\n가\n<img src=a>\n</details>\n나\n</div>\n\n다", "가 / [](a) / 나 / 다"),
        ("<img src=a></details>\n가", "[](a) / 가"),
        ("<img src=a></summary>\n가", "[](a) / 가"),
        ("> <div>가<img src=a>나</details>다</div>\n\n라", "quote(가 / [](a) / 나 / 다) / 라"),
        ("- <div>가<img src=a>나</summary>다</div>\n- 라", "list(가 / [](a) / 나다; 라)"),
        ("가[^x]\n\n[^x]: <img src=a>나</details>다\n\n라", "가¹ / 라 / --- / 1([](a) / 나 / 다 ↩)"),
        // Other tags on the line are text, as on any line outside a section.
        ("<div><img src=a><b>가</b></summary> &amp; *나*</div>", "[](a) / <b>가</b> &amp; *나*"),
        // The text before a section, in it and after it.
        ("<div>가<details open><summary>나</summary>다<img src=a>라</details>마</div>\n\n바", "가 / quote(나 / 다 / [](a) / 라) / 마 / 바"),
        ("가<img src=a>나<details open>다", "가 / [](a) / 나 / quote(다)"),
        (
            "<details open><summary>가</summary>나<summary>다</summary>라<img src=a>마</details>바</details>사",
            "quote(가 / 나 다 라 / [](a) / 마) / 바 / 사",
        ),
        ("<details open>\n<summary>가</summary><b>나</b>\n다<img src=a>라</summary>마\n</details>\n바", "quote(가 / 나\n다 / [](a) / 라 마) / 바"),
        ("<details open>\n<summary>가</summary>\n\n- <img src=a>나</summary><b>다</b>\n\n</details>", "quote(가 / list([](a) / 나<b>다</b>))"),
        // The same without an image.
        ("<div>가</details>나</div>\n\n다", "<div>가 / 나</div> / 다"),
        ("<div>가</summary>나</div>\n\n다", "<div>가나</div> / 다"),
        ("<div>가\n</summary>\n나<img src=a></div>", "가\n나 / [](a)"),
        ("<div>가\n  </summary>  \n나</div>", "<div>가\n나</div>"),
        ("<details open><summary>가</summary>나\n  다\n</details>\n라", "quote(가 / 나\n  다) / 라"),
    ]);
    // Without HTML as text, only the text of a section is shown.
    let sections = Dialect::new().details(true).html_images(true);
    check(sections, &[
        ("<div>가<img src=a>나</details>다</div>\n\n라", "[](a) / 라"),
        ("<details open><summary>가</summary>나<img src=a><b>다</b> 라</details>마", "quote(가 / 나 / [](a) / 다 라)"),
    ]);
    let src = "<div>가 <img src=a>나 다</details>나 다</div>\n\n<details open><summary>라</summary>나 <b>다</b><img src=a></details>";
    let found = find_with(src, "나 다", Case::Sensitive, images());
    let found: Vec<Vec<&str>> = found.iter().map(|r| r.iter().map(|r| &src[r.clone()]).collect()).collect();
    assert_eq!(found, [vec!["나 다"], vec!["나 다"], vec!["나 ", "다"]]);
}

/// Preserve the original handling of section tags when HTML images are disabled.
#[test]
fn sections_do_not_change_without_the_switch() {
    let sections = Dialect::new().details(true);
    let text = sections.html_as_text(true);
    let src = "<div>가</details>나</div>\n\n다\n\n<details open><summary>라 &amp; *마*</summary>바 <b>사</b>아</details>자";
    check(sections, &[(src, "다 / quote(라 & 마 / 바 사 아)")]);
    check(text, &[(src, "다 / quote(라 & 마 / 바 사 아)")]);
    check(Dialect::new(), &[(src, "다")]);
}

#[test]
fn an_address_names_the_files_of_one_picture() {
    let picture = HtmlPicture {
        sources: vec![
            HtmlSource { media: "a|b%7C".into(), srcset: "c 2x, d%20e".into() },
            HtmlSource { media: String::new(), srcset: "한글.png".into() },
        ],
        src: "x|y%25|".into(),
    };
    let address = picture.to_string();
    assert_eq!(HtmlPicture::parse(&address), Some(picture));
    for other in ["", "a.png", "rune-picture:", "rune-picture:a", "rune-picture:a|b", "rune-picture:a|b|c|d", "rune-picture:a|%|c", "rune-picture:a|%7c|c", "Rune-picture:a|b|c"] {
        assert_eq!(HtmlPicture::parse(other), None, "{other:?}");
    }
    // Text in the document that reads like an address stays a path.
    let written = "rune-picture:a|b|c";
    assert!(HtmlPicture::parse(written).is_some());
    for src in [
        format!("![가]({written})"),
        format!("![가][b]\n\n[b]: {written}"),
        format!("<img alt=가 src={written}>"),
        format!("<picture><img alt=가 src={written}></picture>"),
        format!("<b> ![가]({written}) <img src=d>"),
    ] {
        let shown = show(&parse_with(&src, images()));
        assert!(shown.contains("[가](rune-picture%3Aa|b|c)"), "{src:?}: {shown}");
    }
    let blocks = parse_with(&format!("![가]({written})"), plain());
    assert!(matches!(blocks.as_slice(), [Block::Image { src, .. }] if src == written));
}

#[test]
fn descriptions_and_text_lead_back_to_the_source() {
    let src = "> <p>가 <img alt=\"나\n> 다\" src=a> 라\n> <b>마</b></p>\n\n바 <img src=b alt=사>";
    for src in [src.to_owned(), src.replace('\n', "\r\n")] {
        leads_back(&src, images());
        let rendered = Rendered::new_with(&src, images());
        let texts: Vec<_> = rendered.texts().map(|t| t.replace("\r\n", "\n")).collect();
        assert_eq!(texts, ["가", "나 다", "라\n<b>마</b>", "바", "사"]);
        for (query, count) in [("나 다", 1), ("img", 0), ("<b>", 1), ("사", 1), ("<p>", 0)] {
            assert_eq!(find_with(&src, query, Case::Sensitive, images()).len(), count, "{query}");
        }
    }
    // `\0` changes length in the parser, so the parts of its line keep the whole line's range.
    let nul = "<div>a\0<img src=b> c</div>";
    let rendered = Rendered::new_with(nul, images());
    assert_eq!(rendered.texts().collect::<Vec<_>>(), ["a\u{fffd}", "c"]);
    assert_eq!(rendered.source_ranges(nul, 1, 0..1), [0..nul.len()]);
}

const DOCUMENTS: [&str; 5] = [
    "가\n\n<div>\n\n나 <a>다</a>\n\n<img src=a alt=라>\n\n마\n</div>\n\n바",
    "- 가\n- <picture>\n  <source srcset=b>\n  <img src=c>\n  </picture>\n- 나 <span>다 <img src=d></span>\n1. 라\n\n> <p><img src=e\n>  alt='바'> 사</p>\n아",
    "| 가 | <img src=a alt=나> |\n| - | - |\n| <a><img src=b alt=다></a> | 라 |\n| 마 | <a>바</a> |\n\n<p>사\n\n```html\n<img src=c>\n",
    "<details>\n<summary><img src=a alt=가> *나*</summary>\n\n다[^x] <img src=b>\n</details>\n\n[^x]: <picture>\n    <img src=c>\n    </picture>\n\n라",
    "<div>가<img src=a>나</details>다</div>\n\n<details open><summary>라</summary>마\n<b>바</b><img src=b>사</summary>아</details>자\n</summary>\n차\n\n- 카</details>타",
];

/// Append one character at a time, with the option on and off by turns.
#[test]
fn a_growing_document_reads_like_a_whole_one() {
    let dialects = [images(), plain(), Dialect::new().html_images(true), Dialect::new(), Dialect::new().html_as_text(true).html_images(true)];
    for doc in DOCUMENTS.iter().flat_map(|d| [d.to_string(), d.replace('\n', "\r\n")]) {
        for src in (0..=doc.len()).filter(|&i| doc.is_char_boundary(i)).map(|i| &doc[..i]) {
            for d in dialects {
                let (blocks, sources, tasks, starts, maps) = doc_cached_with_meta(src, d).0;
                let (want, want_sources, want_tasks, _, want_starts, want_maps) = parse_doc_with(src, d);
                assert_eq!(*blocks, want, "{src:?} {d:?}");
                assert_eq!((&*sources, &*tasks, &*starts, &*maps), (&want_sources, &want_tasks, &want_starts, &want_maps), "{src:?} {d:?}");
                let (blocks, _, _, starts, maps) = stream_cached_with_meta(src, d).0;
                let (want, _, _, _, want_starts, want_maps) = parse_streaming_with(src, d);
                assert_eq!((&*blocks, &*starts, &*maps), (&want, &want_starts, &want_maps), "streaming {src:?} {d:?}");
                let (doc, tail, refs) = parse_doc_tail(src, d);
                let (probed_tail, probed_refs, _, fallback) = probe_doc_tail(src, d);
                assert_eq!((probed_tail, probed_refs), (tail, refs), "{src:?} {d:?}");
                assert!(fallback.is_none_or(|d| d == doc), "{src:?} {d:?}");
            }
            leads_back(src, images());
        }
    }
}

/// The quotes, items and sections around each Hangul syllable, from the outside in.
fn places(blocks: &[Block], maps: &[BlockMap], at: &str, out: &mut BTreeMap<char, String>) {
    assert_eq!(blocks.len(), maps.len());
    let mut add = |text: &str, kind: &str| {
        for c in text.chars().filter(|c| ('가'..='힣').contains(c)) {
            // A formula with HTML shows its text twice.
            *out.entry(c).or_default() += &format!("{at}{kind};");
        }
    };
    for (block, map) in blocks.iter().zip(maps) {
        match (block, map) {
            (Block::Para(i), _) => add(&i.text, ""),
            (Block::Heading(_, i), _) => add(&i.text, "heading"),
            (Block::Code(t), _) => add(t, "code"),
            (Block::Table(t), _) => {
                for (r, row) in std::iter::once(&t.head).chain(&t.rows).enumerate() {
                    row.iter().enumerate().for_each(|(c, i)| add(&i.text, &format!("cell {r} {c}")));
                }
            }
            _ => {}
        }
    }
    for (block, map) in blocks.iter().zip(maps) {
        match (block, map) {
            (Block::Quote(b), BlockMap::Quote(m, meta)) => places(b, m, &format!("{at}{meta:?}/"), out),
            (Block::List { start, items }, BlockMap::List(m)) => {
                for (n, (b, m)) in items.iter().zip(m).enumerate() {
                    places(b, m, &format!("{at}{start:?} {n}/"), out);
                }
            }
            _ => {}
        }
    }
}

/// Check that each syllable stays in the same container in randomly generated documents.
#[test]
fn images_do_not_move_text_between_blocks() {
    const PARTS: [&str; 42] = [
        "\n", "\n", "\n\n", "\n\n", " ", "> ", "> ", "- ", "1. ", "2. ", "  ", "    ", "[^x]: ", "[^x]", "| ", " |", "\n| - |\n", "`", "```\n",
        "*", "\\", "$", "# ", "<img src=a>", "<img src=a>", "<img src=\"b\" alt=\"x > y\">", "<img", "<picture>", "<picture>", "</picture>",
        "<source srcset=c>", "<div>", "</div>", "<a href=d>", "</a>", "<p>", "</p>", "<!-- ", " -->", "<pre>", "<b>", "\"",
    ];
    let mut seed = 7u64;
    let mut next = |most: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize % most
    };
    let mut shown = 0;
    for _ in 0..6000 {
        let mut src = String::new();
        let mut syllable = '가'..='힣';
        for _ in 0..4 + next(20) {
            src += PARTS[next(PARTS.len())];
            if next(3) == 0 {
                src.push(syllable.next().unwrap());
            }
        }
        // End with a plain paragraph. Rune can show a last line with cells as a table, but not if
        // the line has an image.
        let ended = format!("{src}\n\nend");
        let place = |dialect| {
            let doc = parse_doc_with(&ended, dialect);
            let mut out = BTreeMap::new();
            places(&doc.0, &doc.5, "", &mut out);
            (doc, out)
        };
        let ((doc, on), (_, off)) = (place(images()), place(plain()));
        assert_eq!(on, off, "{src:?}");
        shown += usize::from(show(&doc.0).contains("]("));
        leads_back(&src, images());
        // The same document, one block at a time.
        for end in src.match_indices('\n').map(|(at, _)| at + 1).chain([src.len()]) {
            assert_eq!(*doc_cached_with_meta(&src[..end], images()).0.0, parse_with(&src[..end], images()), "{:?}", &src[..end]);
        }
    }
    assert!(shown > 1500, "{shown}");
}

/// Substitute tags that start the same kind of HTML block but have no special meaning to Rune.
/// The same syllables should remain visible.
#[test]
fn section_tags_hide_no_text() {
    const PARTS: [&str; 24] = [
        "\n", "\n", "\n\n", " ", "> ", "- ", "  ", "[^x]: ", "[^x]", "<details>", "<details open>", "</details>", "</details>", "<summary>", "<summary>",
        "</summary>", "</summary>", "<img src=a>", "<img src=a>", "<div>", "</div>", "<b>", "`", "<!-- b -->",
    ];
    let mut seed = 11u64;
    let mut next = |most: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize % most
    };
    let shown = |src: &str| {
        let doc = parse_doc_with(src, images());
        let mut out = BTreeMap::new();
        places(&doc.0, &doc.5, "", &mut out);
        out.into_keys().collect::<String>()
    };
    let mut sections = 0;
    for _ in 0..6000 {
        let mut src = String::new();
        let mut syllable = '가'..='힣';
        for _ in 0..3 + next(14) {
            src += PARTS[next(PARTS.len())];
            if next(2) == 0 {
                src.push(syllable.next().unwrap());
            }
        }
        for src in [src.clone(), src.replace('\n', "\r\n")] {
            let known = src.replace("details", "article").replace("summary", "section");
            assert_eq!(shown(&src), shown(&known), "{src:?}");
            leads_back(&src, images());
            sections += usize::from(src != known && src.contains("<img"));
        }
    }
    assert!(sections > 3000, "{sections}");
}
