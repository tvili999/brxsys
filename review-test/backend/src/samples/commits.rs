use std::hash::{DefaultHasher, Hash, Hasher};

use brxsys_review_provider_api::{Commit, File};

use super::{automation, every_kind, large};
use crate::diff::added;

pub struct SampleCommit {
    author: &'static str,
    message: String,
    pub files: Vec<File>,
}

pub const ANNA: &str = "Anna Example";
pub const BEN: &str = "Ben Example";

pub fn commit(author: &'static str, message: &str, files: Vec<File>) -> SampleCommit {
    SampleCommit {
        author,
        message: message.into(),
        files,
    }
}

impl SampleCommit {
    pub fn describe(&self, id: String, position: usize) -> Commit {
        let count = |lines: fn(&File) -> Option<u32>| self.files.iter().filter_map(lines).sum();
        let (day, hour) = (1 + position / 8, 8 + position % 8);
        Commit {
            id,
            author: self.author.into(),
            created_at: format!("2026-05-{day:02}T{hour:02}:30:00.000Z"),
            message: self.message.clone(),
            added: Some(count(|file| file.added)),
            removed: Some(count(|file| file.removed)),
        }
    }
}

pub fn id_of(names: impl Hash) -> String {
    let mut hasher = DefaultHasher::new();
    names.hash(&mut hasher);
    let hash = hasher.finish();
    format!("{hash:016x}{hash:016x}{:08x}", hash >> 32)
}

pub fn none() -> Vec<SampleCommit> {
    vec![]
}

pub fn of_automation() -> Vec<SampleCommit> {
    let mut files = automation::files().into_iter();
    let mut next = |count| files.by_ref().take(count).collect();
    vec![
        commit(ANNA, "Keep what a card's stage started", next(1)),
        commit(BEN, WRAPPED_WITH_TRAILERS, next(1)),
        commit(ANNA, "Merge branch 'main' into 34-run-on-card", vec![]),
        commit(ANNA, MARKDOWN, next(3)),
        commit(BEN, "Test the pipeline in the browser", next(1)),
    ]
}

pub fn of_every_kind() -> Vec<SampleCommit> {
    vec![commit(ANNA, HTML, every_kind::files())]
}

pub fn of_large() -> Vec<SampleCommit> {
    let mut modules = large::files();
    let registry = modules.split_off(modules.len() - 1);
    vec![
        commit(ANNA, "Move every module to the new format", modules),
        commit(BEN, "Move the registry too", registry),
    ]
}

const MANY: usize = 120;

pub fn many() -> Vec<SampleCommit> {
    let messages = [MARKDOWN, WRAPPED_WITH_TRAILERS, HTML, "", "Only a title"];
    let one = |at: usize| {
        let author = if at.is_multiple_of(3) { BEN } else { ANNA };
        let file = added(&format!("docs/note-{at:03}.md"), &format!("Note {at}\n"));
        commit(author, messages[at % messages.len()], vec![file])
    };
    (1..=MANY).map(one).collect()
}

pub fn files_of_many() -> Vec<File> {
    many().into_iter().flat_map(|commit| commit.files).collect()
}

pub const WRAPPED_WITH_TRAILERS: &str = "\
Stop a run from the API

Whoever opened the board can stop what a card's stage started. The lines
of this message were wrapped by hand, so they belong to one paragraph and
not to three.

Reviewed-by: Anna Example <anna@example.com>
Co-authored-by: Cara Example <cara@example.com>
";

pub const MARKDOWN: &str = "\
Start a stage's pipeline when a card enters it

**Scope:**

 - Moving a card to a stage should start what the stage says, without a click
 - What the card's last stage started has to stop first

**Development:**

 - A column has a `Pipeline`, whose first steps are those that wait for no other one
 - The runner queues the steps, so moving many cards at once doesn't start everything at the same time
 - Moving a card twice stops the first run before it starts the second one
 - See [the guide](https://example.com/guide) for how a stage is set up
";

const HTML: &str = "\
Escape <script>alert(\"title\")</script> & <b>friends</b>

<h1>Not a heading</h1>
<img src=x onerror=\"alert('an image')\">

![A picture](https://example.com/picture.png) and [a bad link](javascript:alert(1))
";
