//! Splitting a page into passages: at its headings, and long sections further, to fit a model.

use std::collections::HashSet;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

/// How much of a model's length is used, in tokens: a longer passage is about too many things to be
/// found by one of them.
const MAX_TOKENS: usize = 512;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Passage {
    /// The heading in the page's link (see [`Anchors`]); none for what's before the first one.
    pub anchor: Option<String>,
    /// Its heading, after those it's under, one per line.
    pub headings: String,
    /// The text without its Markdown.
    pub body: String,
}

/// The room in a text for a model that reads `max_tokens`: for what the passage is under (its page
/// and headings), and for the passage itself. They're apart, so that a page's new name or place
/// doesn't split it differently. A tenth stays free, as the tokens are only estimated.
fn room(max_tokens: usize) -> (usize, usize) {
    let all = max_tokens.min(MAX_TOKENS) * 9 / 10;
    (all / 4, all - all / 4)
}

/// About how many tokens a model makes of a text, rather too many than too few: it's the
/// provider's own business how it does.
fn tokens(text: &str) -> usize {
    // In quarters of a token.
    let quarters: usize = text
        .chars()
        .map(|char| match char {
            'a'..='z' | ' ' => 1,
            'A'..='Z' | '0'..='9' | '\n' | '\t' => 2,
            char if char.is_ascii() => 3,
            char if char.is_alphabetic() && char < '\u{2e80}' => 2,
            _ => 5,
        })
        .sum();
    quarters.div_ceil(4)
}

/// Cuts a text into parts of at most `limit` tokens: at paragraphs, else at lines, else at words.
fn fit(text: &str, limit: usize) -> Vec<String> {
    fit_at(text, limit, &["\n\n", "\n", " "])
}

fn fit_at(text: &str, limit: usize, separators: &[&str]) -> Vec<String> {
    if tokens(text) <= limit {
        return vec![text.to_owned()];
    }
    let mut parts: Vec<String> = Vec::new();
    let Some((separator, finer)) = separators.split_first() else {
        let mut part = String::new();
        let mut used = 0;
        for char in text.chars() {
            let size = tokens(char.encode_utf8(&mut [0; 4]));
            if used + size > limit && !part.is_empty() {
                parts.push(std::mem::take(&mut part));
                used = 0;
            }
            part.push(char);
            used += size;
        }
        parts.push(part);
        return parts;
    };
    let gap = tokens(separator);
    // Added up rather than counted again for every piece: a page can be one long line.
    let mut used = 0;
    for piece in text.split(separator).filter(|piece| !piece.trim().is_empty()) {
        for piece in fit_at(piece, limit, finer) {
            let size = tokens(&piece);
            match parts.last_mut() {
                Some(part) if used + gap + size <= limit => {
                    part.push_str(separator);
                    part.push_str(&piece);
                    used += gap + size;
                }
                _ => {
                    parts.push(piece);
                    used = size;
                }
            }
        }
    }
    parts
}

/// What a model gets to read of a passage: its page's place and title, its headings and its text.
/// When the first ones are too long, the pages at the top are left out.
pub fn text_for_model(
    path: &str,
    title: &str,
    headings: &str,
    body: &str,
    max_tokens: usize,
) -> String {
    let (limit, _) = room(max_tokens);
    let headings = headings.replace('\n', " / ");
    let mut above: Vec<&str> = path.split(" / ").filter(|title| !title.is_empty()).collect();
    above.push(title);
    let mut first = 0;
    let under = loop {
        let under = format!("{}\n{headings}", above[first..].join(" / "));
        if tokens(&under) <= limit {
            break under;
        }
        if first + 1 == above.len() {
            break fit(&under, limit).swap_remove(0);
        }
        first += 1;
    };
    format!("{}\n{body}", under.trim_end()).trim_end().to_owned()
}

/// The names of a page's headings in its link: the heading in lowercase, with a `-` for the spaces
/// and without punctuation, and numbered when there's another one alike. The page finds its
/// headings by the same rules (`frontend/src/anchors.ts`): keep them alike.
#[derive(Default)]
struct Anchors(HashSet<String>);

impl Anchors {
    fn next(&mut self, heading: &str) -> String {
        let words: String = heading
            .to_lowercase()
            .chars()
            .filter(|&char| char.is_alphanumeric() || char.is_whitespace() || "-_".contains(char))
            .collect();
        let mut name = words.split_whitespace().collect::<Vec<_>>().join("-");
        if name.is_empty() {
            name = "section".into();
        }
        let mut anchor = name.clone();
        let mut number = 1;
        while !self.0.insert(anchor.clone()) {
            number += 1;
            anchor = format!("{name}-{number}");
        }
        anchor
    }
}

/// A heading with the text up to the next one.
#[derive(Default)]
struct Section {
    anchor: Option<String>,
    headings: String,
    body: String,
}

/// A page's passages, in order. The first one is what's before any heading, also when that's
/// nothing: it's the page itself, to be found by its title.
pub fn split(content: &str, max_tokens: usize) -> Vec<Passage> {
    let (_, limit) = room(max_tokens);
    sections(content)
        .into_iter()
        .flat_map(|Section { anchor, headings, body }| {
            fit(&body, limit).into_iter().map(move |body| Passage {
                anchor: anchor.clone(),
                headings: headings.clone(),
                body: body.trim_matches('\n').trim_end().to_owned(),
            })
        })
        .collect()
}

fn sections(content: &str) -> Vec<Section> {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS;
    let mut sections = vec![Section::default()];
    let mut anchors = Anchors::default();
    // The headings the text is under now, with their levels.
    let mut above: Vec<(u8, String)> = Vec::new();
    // The heading being read: its text, and its text as the page's anchor is made of it, without
    // what the images in it are called.
    let mut heading: Option<(u8, String, String)> = None;
    let mut images = 0;
    let mut links: Vec<(String, usize)> = Vec::new();
    let mut lists = 0;

    for event in Parser::new_ext(content, options) {
        if let Some((level, text, name)) = &mut heading {
            match event {
                Event::Text(part) | Event::Code(part) | Event::InlineHtml(part) => {
                    text.push_str(&part);
                    if images == 0 {
                        name.push_str(&part);
                    }
                }
                Event::FootnoteReference(label) => name.push_str(&label),
                Event::SoftBreak | Event::HardBreak => {
                    text.push(' ');
                    name.push(' ');
                }
                Event::Start(Tag::Image { .. }) => images += 1,
                Event::End(TagEnd::Image) => images -= 1,
                Event::End(TagEnd::Heading(_)) => {
                    let level = *level;
                    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                    let anchor = anchors.next(name);
                    above.retain(|(other, _)| *other < level);
                    above.push((level, text));
                    sections.push(Section {
                        anchor: Some(anchor),
                        headings: above
                            .iter()
                            .map(|(_, text)| text.as_str())
                            .collect::<Vec<_>>()
                            .join("\n"),
                        body: String::new(),
                    });
                    heading = None;
                }
                _ => {}
            }
            continue;
        }
        let body = &mut sections.last_mut().expect("there's always one").body;
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                heading = Some((level as u8, String::new(), String::new()));
            }
            Event::Text(text)
            | Event::Code(text)
            | Event::InlineHtml(text)
            | Event::Html(text) => body.push_str(&text),
            Event::SoftBreak => body.push(' '),
            Event::HardBreak => body.push('\n'),
            Event::Start(Tag::Link { dest_url, .. }) => {
                links.push((dest_url.into_string(), body.len()));
            }
            // An address is something to search for too, unless it's what the text already says.
            Event::End(TagEnd::Link) => {
                if let Some((address, from)) = links.pop()
                    && address.contains("://")
                    && !body.get(from..).is_some_and(|text| address.contains(text))
                {
                    body.push_str(&format!(" ({address})"));
                }
            }
            Event::End(TagEnd::TableCell) => body.push_str("  "),
            Event::Start(Tag::List(_)) => {
                lists += 1;
                end(body, "\n");
            }
            Event::End(TagEnd::List(_)) => {
                lists -= 1;
                end(body, if lists == 0 { "\n\n" } else { "\n" });
            }
            Event::End(TagEnd::Item | TagEnd::TableRow | TagEnd::TableHead) => end(body, "\n"),
            Event::End(
                TagEnd::Paragraph
                | TagEnd::CodeBlock
                | TagEnd::HtmlBlock
                | TagEnd::Table
                | TagEnd::BlockQuote(_)
                | TagEnd::FootnoteDefinition,
            ) => end(body, "\n\n"),
            _ => {}
        }
    }
    sections
}

/// Ends a line or a paragraph, once.
fn end(body: &mut String, with: &str) {
    if body.is_empty() || body.ends_with(with) {
        return;
    }
    if with == "\n\n" && body.ends_with('\n') {
        body.push('\n');
    } else {
        body.push_str(with);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn passage(anchor: Option<&str>, headings: &str, body: &str) -> Passage {
        Passage {
            anchor: anchor.map(str::to_owned),
            headings: headings.into(),
            body: body.into(),
        }
    }

    #[test]
    fn splits_at_headings() {
        let page = "Before *any* heading.\n\n# Setup\n\n## On `Linux`\nRun\nit.\n\n```sh\n# not a heading\n\nmake\n```\n\n## Elsewhere\n\n# More\nEnd";
        assert_eq!(
            split(page, 512),
            [
                passage(None, "", "Before any heading."),
                passage(Some("setup"), "Setup", ""),
                passage(
                    Some("on-linux"),
                    "Setup\nOn Linux",
                    "Run it.\n\n# not a heading\n\nmake"
                ),
                passage(Some("elsewhere"), "Setup\nElsewhere", ""),
                passage(Some("more"), "More", "End"),
            ]
        );
        assert_eq!(split("", 512), [passage(None, "", "")]);
        assert_eq!(split("Underlined\n===\nx", 512)[1].headings, "Underlined");
    }

    #[test]
    fn keeps_the_text_of_lists_tables_and_links() {
        let page = "- one\n- two\n  - deep\n- [ ] three\n\n| a | b |\n|---|---|\n| c | d |\n\n[The registry](https://registry.example.com/v2), <https://a.example> and [a page](#/page/3).";
        assert_eq!(
            split(page, 512)[0].body,
            "one\ntwo\ndeep\nthree\n\na  b  \nc  d  \n\nThe registry (https://registry.example.com/v2), https://a.example and a page."
        );
    }

    /// The same as in `frontend/src/anchors.test.ts`.
    #[test]
    fn names_headings_as_the_page_does() {
        let page = "# When labels *change*\n# Árvíztűrő `tükör_fúró`!\n# Setup\n# Setup\n# Setup 2\n# ???\n# a - b\n# ![logo](x.png) Shop & [co](https://a.example)\n# <b>Bold</b>";
        let anchors: Vec<_> = split(page, 512)
            .into_iter()
            .filter_map(|passage| passage.anchor)
            .collect();
        assert_eq!(
            anchors,
            [
                "when-labels-change",
                "árvíztűrő-tükör_fúró",
                "setup",
                "setup-2",
                "setup-2-2",
                "section",
                "a---b",
                "shop-co",
                "bboldb",
            ]
        );
    }

    #[test]
    fn long_sections_are_split_to_fit() {
        let paragraph = "Some words that say something about a thing. ".repeat(8);
        let page = format!("# Long\n\n{}", [paragraph.trim(); 12].join("\n\n"));
        for max in [128, 256, 512, 8192] {
            let (_, limit) = room(max);
            let passages = split(&page, max);
            assert!(passages.len() > 2, "{max}");
            for passage in &passages[1..] {
                assert_eq!(passage.anchor.as_deref(), Some("long"));
                assert!(tokens(&passage.body) <= limit, "{max}");
                if max >= 256 {
                    // Whole paragraphs.
                    assert!(passage.body.starts_with("Some") && passage.body.ends_with("thing."));
                }
            }
        }
    }

    #[test]
    fn nothing_is_lost_in_what_has_no_place_to_split() {
        for text in ["x".repeat(9000), "漢字".repeat(3000), "word ".repeat(4000)] {
            let parts = fit(&text, 100);
            assert!(parts.iter().all(|part| tokens(part) <= 100));
            let squeeze = |text: &str| text.replace(' ', "");
            assert_eq!(squeeze(&parts.concat()), squeeze(&text));
        }
        // Quickly, too.
        assert!(split(&"a b\u{301} ".repeat(250_000), 256).len() > 1000);
    }

    #[test]
    fn models_read_where_a_passage_is() {
        assert_eq!(
            text_for_model("A / B", "Page", "One\nTwo", "Text", 512),
            "A / B / Page\nOne / Two\nText"
        );
        assert_eq!(text_for_model("", "Page", "", "", 512), "Page");
        let path = vec!["A page with quite a long title"; 60].join(" / ");
        let text = text_for_model(&path, "Page", "Heading", "Text", 256);
        assert!(text.ends_with(" / Page\nHeading\nText") && tokens(&text) < 70, "{text}");
    }
}
