use serde_json::{Value, json};

use super::{Answer, Client};

const SHOP: &str = "/api/v4/projects/101/merge_requests/1";
const SUMMARY: &str = "src/basket/summary.ts";
const NO_LINE: &str =
    "400 Bad request - Note {:line_code=>[\"can't be blank\", \"must be a valid line code\"]}";

/// A position on `summary.ts` in the newest version, with the given fields put in or replaced.
/// Its first lines: 1 is replaced, 2 too, 3 is unchanged, and 9 (`shipping`) is replaced again.
async fn position(client: &Client, fields: Value) -> Value {
    let merge_request = client.get(SHOP, "mock-anna").await.json;
    let mut position = merge_request["diff_refs"].clone();
    position["position_type"] = "text".into();
    position["old_path"] = SUMMARY.into();
    position["new_path"] = SUMMARY.into();
    for (key, value) in fields.as_object().unwrap() {
        position[key] = value.clone();
    }
    position
}

async fn comment(client: &Client, fields: Value) -> Answer {
    let position = position(client, fields).await;
    let body = json!({ "body": "Here", "position": position });
    let path = format!("{SHOP}/discussions");
    client.call("POST", &path, "mock-ben", body).await
}

#[tokio::test]
async fn every_kind_of_line_takes_a_comment() {
    let client = Client::new();
    for (what, fields) in [
        ("added", json!({ "new_line": 9 })),
        ("removed", json!({ "old_line": 9 })),
        ("unchanged", json!({ "old_line": 3, "new_line": 3 })),
        ("not in the diff", json!({ "old_line": 16, "new_line": 16 })),
        ("as text", json!({ "new_line": "9", "old_line": "" })),
    ] {
        let answer = comment(&client, fields.clone()).await;
        assert_eq!(answer.status, 201, "{what}");
        let note = &answer.json["notes"][0];
        assert_eq!(note["type"], "DiffNote");
        assert_eq!(note["position"]["new_path"], SUMMARY);
        assert_eq!(note["position"]["line_range"], Value::Null);
        if what != "as text" {
            assert_eq!(note["position"]["new_line"], fields["new_line"], "{what}");
            assert_eq!(note["position"]["old_line"], fields["old_line"], "{what}");
        }
    }
    let file = json!({ "position_type": "file" });
    let file = comment(&client, file).await;
    assert_eq!(file.json["notes"][0]["position"]["position_type"], "file");
}

#[tokio::test]
async fn wrong_places_are_refused_as_gitlab_does() {
    let client = Client::new();
    let incomplete = "400 Bad request - Note {:position=>[\"is incomplete\"]}";
    for (fields, expected) in [
        (json!({ "new_line": 3 }), NO_LINE),
        (json!({ "old_line": 3 }), NO_LINE),
        (json!({ "old_line": 3, "new_line": 4 }), NO_LINE),
        (json!({ "old_line": 9, "new_line": 9 }), NO_LINE),
        (json!({ "new_line": 999 }), NO_LINE),
        (json!({ "new_line": 0 }), NO_LINE),
        (
            json!({ "new_line": 9, "new_path": "src/other.ts" }),
            NO_LINE,
        ),
        (json!({ "new_line": 9, "head_sha": "0123" }), NO_LINE),
        (json!({}), incomplete),
        (json!({ "new_line": 9, "old_path": null }), incomplete),
        (json!({ "new_line": -1 }), "position[new_line] is invalid"),
        (
            json!({ "new_line": 9, "base_sha": null, "start_sha": null }),
            "position[base_sha] is missing, position[start_sha] is missing",
        ),
        (
            json!({ "new_line": 9, "position_type": "line" }),
            "position[position_type] does not have a valid value",
        ),
    ] {
        let answer = comment(&client, fields.clone()).await;
        assert_eq!(answer.status, 400, "{fields}");
        let text = answer.json["message"].as_str();
        assert_eq!(
            text.or(answer.json["error"].as_str()),
            Some(expected),
            "{fields}"
        );
    }
}

#[tokio::test]
async fn an_older_version_takes_comments_too() {
    let client = Client::new();
    let version = client
        .get(&format!("{SHOP}/versions/101"), "mock-anna")
        .await
        .json;
    let fields = json!({ "new_line": 9, "head_sha": version["head_commit_sha"] });
    let answer = comment(&client, fields).await;
    assert_eq!(answer.status, 201);
    let head = &answer.json["notes"][0]["position"]["head_sha"];
    assert_eq!(*head, version["head_commit_sha"]);
}

#[tokio::test]
async fn a_range_goes_from_one_line_of_the_diff_to_another() {
    let client = Client::new();
    let range = |start, end| json!({ "new_line": 9, "line_range": { "start": start, "end": end } });
    let unchanged = json!({ "old_line": 7, "new_line": 7 });
    let added = json!({ "new_line": 9, "type": "new" });
    let answer = comment(&client, range(unchanged.clone(), added.clone())).await;
    assert_eq!(answer.status, 201);
    let stored = &answer.json["notes"][0]["position"]["line_range"];
    assert_eq!(stored["start"]["type"], Value::Null);
    assert_eq!(stored["start"]["old_line"], 7);
    assert_eq!(stored["end"]["type"], "new");

    // The same by their codes.
    let code = |end: &Value| json!({ "line_code": end["line_code"], "type": end["type"] });
    let by_code = range(code(&stored["start"]), code(&stored["end"]));
    let by_code = comment(&client, by_code).await;
    assert_eq!(by_code.json["notes"][0]["position"]["line_range"], *stored);

    for (start, end) in [
        (added.clone(), unchanged),
        (json!({ "new_line": 7 }), added.clone()),
        (json!({ "line_code": "abc_7_7" }), added.clone()),
        (
            json!({ "line_code": "abc", "old_line": 7, "new_line": 7 }),
            added,
        ),
    ] {
        let answer = comment(&client, range(start, end)).await;
        assert_eq!(answer.status, 400);
        let message = answer.json["message"].as_str().unwrap();
        assert!(message.contains("line_range"), "{message}");
    }
}

#[tokio::test]
async fn a_form_can_have_a_position() {
    let client = Client::new();
    let position = position(&client, json!({ "new_line": 9 })).await;
    let mut query = vec![("body".to_owned(), "Here".to_owned())];
    for (key, value) in position.as_object().unwrap() {
        let value = value.as_str().map_or(value.to_string(), str::to_owned);
        query.push((format!("position[{key}]"), value));
    }
    query.push(("position[line_range][start][new_line]".into(), "7".into()));
    query.push(("position[line_range][start][old_line]".into(), "7".into()));
    query.push(("position[line_range][end][new_line]".into(), "9".into()));
    let query = serde_urlencoded::to_string(query).unwrap();
    let path = format!("{SHOP}/discussions?{query}");
    let answer = client.call("POST", &path, "mock-ben", Value::Null).await;
    assert_eq!(answer.status, 201);
    let range = &answer.json["notes"][0]["position"]["line_range"];
    assert_eq!(range["start"]["new_line"], 7);
}
