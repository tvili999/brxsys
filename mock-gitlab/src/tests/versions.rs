use super::Client;

const SHOP: &str = "/api/v4/projects/101/merge_requests";

#[tokio::test]
async fn a_version_has_its_files() {
    let client = Client::new();
    let merge_request = client.get(&format!("{SHOP}/4"), "mock-anna").await.json;
    let versions = client.get(&format!("{SHOP}/4/versions"), "mock-anna").await;
    assert_eq!(versions.json[0]["head_commit_sha"], merge_request["sha"]);

    let version = format!("{SHOP}/4/versions/{}", versions.json[0]["id"]);
    let file = client.get(&version, "mock-anna").await.json["diffs"][0].take();
    assert_eq!(file["deleted_file"], true);
    assert!(file["diff"].as_str().unwrap().starts_with("@@ -1 +0,0 @@"));
    let unidiff = client
        .get(&format!("{version}?unidiff=true"), "mock-anna")
        .await;
    let diff = unidiff.json["diffs"][0]["diff"].as_str().unwrap();
    assert!(diff.starts_with("--- a/src/Banner.tsx\n+++ /dev/null\n@@"));

    let missing = client
        .get(&format!("{SHOP}/4/versions/1"), "mock-anna")
        .await;
    assert_eq!(missing.status, 404);
}

#[tokio::test]
async fn an_empty_merge_request_has_an_empty_version() {
    let client = Client::new();
    let versions = client.get(&format!("{SHOP}/2/versions"), "mock-anna").await;
    assert_eq!(versions.json[0]["state"], "empty");
}
