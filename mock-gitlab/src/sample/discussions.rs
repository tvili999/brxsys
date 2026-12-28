//! The discussions of the sample merge requests.

use super::{ANNA, BEN, days_ago};
use crate::{
    discussions::{Discussion, Kind},
    model::Gitlab,
};

/// Starts a discussion in the merge request at an index, with its notes' authors and texts.
fn discuss(gitlab: &mut Gitlab, merge_request: usize, kind: Kind, notes: &[(u64, &str)]) {
    let mut discussion: Option<Discussion> = None;
    for (author, body) in notes {
        let note = gitlab.new_note(kind, *author, body, days_ago(2));
        match &mut discussion {
            Some(discussion) => discussion.notes.push(note),
            None => discussion = Some(Discussion::new(note)),
        }
    }
    gitlab.merge_requests[merge_request]
        .discussions
        .extend(discussion);
}

pub fn add(gitlab: &mut Gitlab) {
    discuss(gitlab, 0, Kind::System, &[(ANNA, "assigned to @anna")]);
    discuss(gitlab, 0, Kind::Comment, &[(BEN, "Nice, I missed this.")]);
    let thread = [
        (BEN, "What do we show for orders **abroad**?"),
        (ANNA, "The same for now, see `delivery.ts`."),
    ];
    discuss(gitlab, 0, Kind::Thread, &thread);

    // Several pages of them.
    for item in 1..=130 {
        let note = gitlab.new_note(Kind::Thread, ANNA, &format!("Comment {item}"), days_ago(1));
        gitlab.merge_requests[2]
            .discussions
            .push(Discussion::new(note));
    }
}
