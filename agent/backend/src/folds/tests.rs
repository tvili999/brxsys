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
    assert!(note.starts_with("[Note 3, of folded work."), "{note}");
    assert!(note.ends_with("\n\nit was x\n\nThe package UIs made in it:\n- brx-ui:5 (showy/form)"));
    assert_eq!(folded[8..], [row(12, "user", "after")]);
}
