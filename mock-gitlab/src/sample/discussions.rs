//! The discussions of the sample merge requests.

use super::{ANNA, BEN, days_ago};
use crate::{
    discussions::{Discussion, Kind},
    model::Gitlab,
    positions::Position,
};

/// The place of a comment: lines of a file in one of the versions, found by their texts.
struct Place {
    version: usize,
    path: &'static str,
    first: &'static str,
    last: &'static str,
}

/// Starts a discussion in the merge request at an index, with its notes' authors and texts.
fn discuss(
    gitlab: &mut Gitlab,
    merge_request: usize,
    kind: Kind,
    place: Option<Place>,
    notes: &[(u64, &str)],
) {
    let position = place.map(|place| {
        let version = &gitlab.merge_requests[merge_request].versions[place.version - 1];
        let mut files = version.files.iter();
        let file = files
            .find(|file| file.new_path == place.path)
            .expect("the file is in the sample");
        let line = |text| {
            let mut lines = file.lines.iter();
            lines
                .position(|line| line.text.contains(text))
                .expect("the line is in the sample")
        };
        Position::on_lines(version, file, line(place.first), line(place.last))
    });
    let mut discussion: Option<Discussion> = None;
    for (author, body) in notes {
        let mut note = gitlab.new_note(kind, *author, body, days_ago(2));
        note.position = position.clone();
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
    const SUMMARY: &str = "src/basket/summary.ts";
    let place = |version, path, first, last| {
        Some(Place {
            version,
            path,
            first,
            last,
        })
    };
    discuss(
        gitlab,
        0,
        Kind::System,
        None,
        &[(ANNA, "assigned to @anna")],
    );
    discuss(
        gitlab,
        0,
        Kind::Comment,
        None,
        &[(BEN, "Nice, I missed this.")],
    );
    let thread = [
        (BEN, "What do we show for orders **abroad**?"),
        (ANNA, "The same for now, see `delivery.ts`."),
    ];
    discuss(gitlab, 0, Kind::Thread, None, &thread);
    // Outdated: the second version changed this line.
    let days = place(1, SUMMARY, "shippedAt, 2)", "shippedAt, 2)");
    discuss(
        gitlab,
        0,
        Kind::Diff,
        days,
        &[(BEN, "Give this number a name.")],
    );
    let import = place(2, SUMMARY, "'./oldDates'", "'./oldDates'");
    discuss(
        gitlab,
        0,
        Kind::Diff,
        import,
        &[(BEN, "Is it used elsewhere?"), (ANNA, "No.")],
    );
    let resolved = gitlab.merge_requests[0].discussions.last_mut();
    resolved.expect("it was just added").set_resolved(Some(BEN));
    let weekend = place(2, "src/basket/delivery.ts", "while (left", "if (!isWeekend");
    discuss(
        gitlab,
        0,
        Kind::Diff,
        weekend,
        &[(BEN, "Holidays are missing here.")],
    );
    // Far from any change, so the diff doesn't show it.
    let unchanged = place(
        2,
        SUMMARY,
        "countItems(basket) ===",
        "countItems(basket) ===",
    );
    discuss(
        gitlab,
        0,
        Kind::Diff,
        unchanged,
        &[(ANNA, "This stays as it was.")],
    );

    // Several pages of them.
    for item in 1..=130 {
        let mut files = gitlab.merge_requests[2].versions[0].files.iter();
        let file = files.nth(item + 1).expect("it has more files");
        let line = file
            .lines
            .iter()
            .position(|line| line.text.contains("price"));
        let position = Position::on_lines(
            &gitlab.merge_requests[2].versions[0],
            file,
            line.unwrap_or(0),
            line.unwrap_or(0),
        );
        let mut note = gitlab.new_note(Kind::Diff, ANNA, &format!("Comment {item}"), days_ago(1));
        note.position = Some(position);
        gitlab.merge_requests[2]
            .discussions
            .push(Discussion::new(note));
    }
}
