use serde_json::Value;

use super::Client;

const SHOP: &str = "/api/v4/projects/101/merge_requests/1/discussions";

#[tokio::test]
async fn discussions_come_in_pages() {
    let client = Client::new();
    let path = "/api/v4/projects/101/merge_requests/3/discussions?per_page=100&page=2";
    let page = client.get(path, "mock-anna-read").await;
    assert_eq!(page.header("x-total"), "130");
    assert_eq!(page.json.as_array().unwrap().len(), 30);
    assert_eq!(page.json[0]["notes"][0]["type"], "DiscussionNote");
}

#[tokio::test]
async fn every_kind_of_discussion_is_there() {
    let client = Client::new();
    let all = client.get(SHOP, "mock-ben").await.json;
    let [system, comment, thread] = [&all[0], &all[1], &all[2]];
    assert_eq!(system["notes"][0]["system"], true);
    assert_eq!(comment["individual_note"], true);
    assert_eq!(comment["notes"][0]["type"], Value::Null);
    assert_eq!(thread["notes"][1]["type"], "DiscussionNote");

    let id = thread["id"].as_str().unwrap();
    let one = client.get(&format!("{SHOP}/{id}"), "mock-ben").await;
    assert_eq!(one.json, *thread);
    let missing = client.get(&format!("{SHOP}/none"), "mock-ben").await;
    assert_eq!(missing.status, 404);
    assert_eq!(missing.json["message"], "404 Discussion Not Found");
}
