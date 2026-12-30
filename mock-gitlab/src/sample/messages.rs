const ONLY_A_TITLE: &str = "Start the text about the shop";

const MARKDOWN: &str = "\
Describe the basket

## What's in it

- The **lines**, with their `quantity`
- The total
  - with the delivery
  - without it

### Next

1. The checkout
2. [The catalog](https://example.com/catalog)
";

const WRAPPED_BY_HAND: &str = "\
Describe the checkout

The checkout asks for the address first, because the price of the
delivery depends on it. Whoever wrote this message broke its lines at 72
characters, as Git's own documentation asks for, so they're one paragraph
and not five short lines.

A second paragraph follows after an empty line.
";

const WITH_TRAILERS: &str = "\
Describe the catalog

The two of us wrote it together.

Co-authored-by: Ben Example <ben@example.com>
Co-authored-by: Dóra Outsider <dora@example.net>
Signed-off-by: Anna Example <anna@example.com>
";

const HTML: &str = "\
Escape <b>bold</b> & <script>alert('title')</script>

<h1>Not a heading</h1>
<img src=\"x\" onerror=\"alert('body')\">
<!-- a comment --> &amp; &lt;already escaped&gt;
";

const NO_MESSAGE: &str = "";

const NO_TITLE: &str = "\n\nThe first line of this message is empty, so it has no title.\n";

fn very_long() -> String {
    let title = "Describe everything else that anyone could ever want to know ".repeat(5);
    let paragraph = "This sentence is here to make the message long. ".repeat(12);
    let word = "unbreakable".repeat(40);
    let body: Vec<String> = (1..=40)
        .map(|number| format!("{number}. {paragraph}\n"))
        .collect();
    format!("{}\n\n{word}\n\n{}", title.trim_end(), body.join("\n"))
}

pub fn of_every_kind() -> Vec<String> {
    let mut messages: Vec<String> = [
        ONLY_A_TITLE,
        MARKDOWN,
        WRAPPED_BY_HAND,
        WITH_TRAILERS,
        HTML,
        NO_MESSAGE,
        NO_TITLE,
    ]
    .map(str::to_owned)
    .to_vec();
    messages.push(very_long());
    messages
}
