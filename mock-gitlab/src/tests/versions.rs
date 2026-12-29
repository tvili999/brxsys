use serde_json::Value;

use super::Client;

const SHOP: &str = "/api/v4/projects/101/merge_requests";

fn named<'a>(files: &'a Value, path: &str) -> &'a Value {
    let mut files = files.as_array().unwrap().iter();
    files.find(|file| file["new_path"] == path).unwrap()
}

#[tokio::test]
async fn versions_are_newest_first_with_their_files() {
    let client = Client::new();
    let versions = client.get(&format!("{SHOP}/1/versions"), "mock-anna").await;
    let versions = versions.json.as_array().unwrap();
    assert_eq!(versions.len(), 2);
    let merge_request = client.get(&format!("{SHOP}/1"), "mock-anna").await.json;
    assert_eq!(versions[0]["head_commit_sha"], merge_request["sha"]);

    let first = format!("{SHOP}/1/versions/{}", versions[1]["id"]);
    let first = client.get(&first, "mock-anna").await.json;
    assert_eq!(first["diffs"].as_array().unwrap().len(), 6);
    let summary = named(&first["diffs"], "src/basket/summary.ts");
    assert!(summary["diff"].as_str().unwrap().contains("shippedAt, 2)"));

    let missing = client
        .get(&format!("{SHOP}/1/versions/1"), "mock-anna")
        .await;
    assert_eq!(missing.status, 404);
}

#[tokio::test]
async fn every_kind_of_change_is_marked() {
    let client = Client::new();
    let files = client
        .get(&format!("{SHOP}/1/diffs"), "mock-anna")
        .await
        .json;
    assert_eq!(named(&files, "src/basket/delivery.ts")["new_file"], true);
    assert_eq!(named(&files, "src/basket/delivery.ts")["a_mode"], "0");
    assert_eq!(
        named(&files, "src/basket/oldDates.ts")["deleted_file"],
        true
    );
    assert_eq!(named(&files, "pnpm-lock.yaml")["generated_file"], true);
    let renamed = named(&files, "src/shared/money.ts");
    assert_eq!(renamed["renamed_file"], true);
    assert_eq!(renamed["old_path"], "src/format/money.ts");
    let image = named(&files, "public/truck.png")["diff"].as_str().unwrap();
    assert!(image.starts_with("Binary files /dev/null and b/public"));

    let unidiff = format!("{SHOP}/1/diffs?unidiff=true");
    let files = client.get(&unidiff, "mock-anna").await.json;
    let money = named(&files, "src/shared/money.ts")["diff"]
        .as_str()
        .unwrap();
    assert!(money.starts_with("--- a/src/format/money.ts\n+++ b/src/shared/money.ts\n@@"));
}

#[tokio::test]
async fn files_come_in_pages() {
    let client = Client::new();
    let mut path = format!("{SHOP}/3/diffs?per_page=1000&unidiff=true");
    let (mut files, mut pages) = (Vec::new(), 0);
    loop {
        let page = client.get(&path, "mock-anna").await;
        files.extend(page.json.as_array().unwrap().clone());
        pages += 1;
        assert_eq!(page.header("x-total"), "320");
        assert_eq!(page.header("x-total-pages"), "4");
        assert_eq!(page.header("x-per-page"), "100");
        let links = page.header("link");
        let next = links.split(", ").find(|link| link.contains("rel=\"next\""));
        let Some(next) = next else {
            assert_eq!(page.header("x-next-page"), "");
            break;
        };
        assert_eq!(page.header("x-next-page"), (pages + 1).to_string());
        assert!(next.contains("unidiff=true"));
        let url = next[1..].split('>').next().unwrap();
        path = url
            .strip_prefix("http://localhost:8929")
            .unwrap()
            .to_owned();
    }
    assert_eq!((files.len(), pages), (320, 4));
    assert_eq!(files[0]["too_large"], true);
    assert_eq!(files[0]["diff"], "");
    assert_eq!(files[319]["collapsed"], true);
}

#[tokio::test]
async fn pages_have_gitlabs_limits() {
    let client = Client::new();
    let diffs = format!("{SHOP}/3/diffs");
    let default = client.get(&diffs, "mock-anna").await;
    assert_eq!(default.json.as_array().unwrap().len(), 20);
    let after = client.get(&format!("{diffs}?page=99"), "mock-anna").await;
    assert_eq!(
        (after.status.as_u16(), after.json.to_string()),
        (200, "[]".into())
    );
    for bad in ["page=x", "per_page=0", "per_page=-1"] {
        let answer = client.get(&format!("{diffs}?{bad}"), "mock-anna").await;
        assert_eq!(answer.status, 400, "{bad}");
    }
}

#[tokio::test]
async fn an_empty_merge_request_has_an_empty_version() {
    let client = Client::new();
    let diffs = client.get(&format!("{SHOP}/2/diffs"), "mock-anna").await;
    assert_eq!(diffs.json.to_string(), "[]");
    assert_eq!(diffs.header("x-total"), "0");
    let versions = client.get(&format!("{SHOP}/2/versions"), "mock-anna").await;
    assert_eq!(versions.json[0]["state"], "empty");
}
