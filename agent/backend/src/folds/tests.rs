use serde_json::{Value, json};

use super::*;

fn message(id: i64, role: &str, content: Value) -> Message {
    serde_json::from_value(json!({ "id": id, "role": role, "content": content, "created_at": "" }))
        .unwrap()
}

fn text(id: i64, role: &str, text: &str) -> Message {
    message(id, role, json!([{ "type": "text", "text": text }]))
}

fn call(id: i64, said: &str) -> Message {
    message(id, "assistant", json!([
        { "type": "thinking", "thinking": "hm" },
        { "type": "text", "text": said },
        { "type": "tool_use", "id": "t", "name": "look", "input": { "at": "x" } },
    ]))
}

fn result(id: i64, text: &str) -> Message {
    let content = json!([{ "type": "text", "text": text }]);
    message(id, "user", json!([{ "type": "tool_result", "tool_use_id": "t", "content": content }]))
}

fn fold(first: i64, last: i64) -> Fold {
    Fold {
        number: 3,
        first_message: first,
        last_message: last,
        note: "it was x\n".into(),
        uis: "- brx-ui:5 (showy/form)".into(),
        tokens_before: 0,
        tokens_after: 0,
    }
}

fn seen(messages: Vec<Message>, folds: &[Fold]) -> Vec<(i64, String, String)> {
    view(messages, folds)
        .iter()
        .map(|message| {
            let texts: Vec<_> =
                blocks(message).iter().map(|b| b["text"].as_str().unwrap_or("-")).collect();
            (message.id, message.role.clone(), texts.join("|"))
        })
        .collect()
}

#[test]
fn keeps_requests_answers_and_the_note() {
    let file = json!({
        "type": "file", "file_id": "f1", "filename": "a.png", "content_type": "image/png", "size": 10,
    });
    let messages = vec![
        text(1, "user", "before"),
        call(2, "looking"),
        text(4, "assistant", "ok"),
        message(5, "user", json!([{ "type": "text", "text": "find x" }, file])),
        call(6, "let me look"),
        result(7, "a lot"),
        text(8, "assistant", "found"),
        text(9, "user", "and y"),
        call(10, "again"),
        // Stopped, so it has no answer but what it said until then.
        result(11, "stopped"),
        text(12, "user", "after"),
    ];
    let whole = seen(messages.clone(), &[]);
    let folded = seen(messages, &[fold(5, 11)]);
    assert_eq!(folded[..3], whole[..3]);
    let row = |id: i64, role: &str, text: &str| (id, role.to_owned(), text.to_owned());
    let line = "find x|[Attached file: a.png (image/png, 10 B), file id f1]";
    assert_eq!(
        folded[3..7],
        [row(5, "user", line), row(8, "assistant", "found"), row(9, "user", "and y"), row(10, "assistant", "again")]
    );
    let (id, role, note) = &folded[7];
    assert_eq!((*id, role.as_str()), (11, "user"));
    assert!(note.starts_with("[Note 3, of folded work.") && note.contains("(note 3)"), "{note}");
    assert!(note.ends_with("\n\nit was x\n\nThe package UIs made in it:\n- brx-ui:5 (showy/form)"));
    assert_eq!(folded[8..], [row(12, "user", "after")]);
}

#[test]
fn counts_the_work() {
    let long = "x".repeat(4_000);
    let messages = [text(1, "user", &long), call(2, &long), result(3, &long)];
    let (all, work) = (tokens(&messages), work_tokens(&messages));
    assert!((3_000..3_020).contains(&all), "{all}");
    assert!((1_000..1_020).contains(&work), "{work}");
}

async fn read_text(db: &sqlx::SqlitePool, session: i64, input: Value) -> (String, bool) {
    let output = read::call(db, session, "read", input).await;
    let text = json!(output.content)[0]["text"].as_str().unwrap().to_owned();
    (text, output.is_error)
}

/// `work_read` gives all of it, in pages and by a search, but not another session's.
#[tokio::test]
async fn reads_folded_work_back() {
    let dir = tempfile::tempdir().unwrap();
    let db = crate::db::open(&dir.path().join("state.db")).await.unwrap();
    for id in [1, 2] {
        sqlx::query("INSERT INTO sessions (id, title, user_id) VALUES (?, 's', 1)")
            .bind(id)
            .execute(&db)
            .await
            .unwrap();
    }
    let lines: Vec<_> = (0..2_000).map(|line| format!("line {line} é of the file")).collect();
    let long = format!("{}Needle{}", "é".repeat(1_000), "é".repeat(1_000));
    let given = format!("{}\n{long}", lines.join("\n"));
    for message in [text(1, "user", "find it"), call(2, "let me look"), result(3, &given)] {
        sqlx::query("INSERT INTO messages (id, session_id, role, content) VALUES (?, 1, ?, ?)")
            .bind(message.id)
            .bind(&message.role)
            .bind(message.content.to_string())
            .execute(&db)
            .await
            .unwrap();
    }
    sqlx::query(
        "INSERT INTO folds (session_id, number, first_message, last_message, folded_before, note, uis,
                            tokens_before, tokens_after) VALUES (1, 1, 1, 3, 4, 'n', '', 1, 1)",
    )
    .execute(&db)
    .await
    .unwrap();

    let (first, _) = read_text(&db, 1, json!({ "note": 1 })).await;
    let start = "[Folded work 1, page 1 of 3]\n\nThe user: find it\n\nYou thought: hm\n\n\
                 You: let me look\n\nYou called look: {\"at\":\"x\"}\n\nIt gave: line 0 é of the file\n";
    assert!(first.starts_with(start), "{}", &first[..300]);
    let mut all = String::new();
    for page in 1..=3 {
        let (text, failed) = read_text(&db, 1, json!({ "note": 1, "page": page })).await;
        assert!(!failed);
        all.push_str(text.split_once("\n\n").unwrap().1);
    }
    assert!(all.contains(&given));
    for wrong in [json!({ "note": 1, "page": 4 }), json!({ "note": 1, "page": 0 }), json!({ "note": 2 })] {
        assert!(read_text(&db, 1, wrong).await.1);
    }
    assert!(read_text(&db, 2, json!({ "note": 1 })).await.1);

    let (found, _) = read_text(&db, 1, json!({ "note": 1, "search": "LINE 1999" })).await;
    assert_eq!(found, "page 3: line 1999 é of the file");
    let (found, _) = read_text(&db, 1, json!({ "note": 1, "search": "line" })).await;
    assert!(found.ends_with("more lines]") && found.lines().count() == 61, "{found}");
    let (found, _) = read_text(&db, 1, json!({ "note": 1, "search": "needle" })).await;
    assert!(found.contains("Needle") && found.chars().count() < 450, "{found}");
    let (found, _) = read_text(&db, 1, json!({ "note": 1, "search": "nowhere" })).await;
    assert!(found.starts_with("nothing in it has"), "{found}");
}
