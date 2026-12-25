//! The package from the outside: its routes, with a stand-in for Hugging Face and one for the
//! models. `real_models` runs the real ones.

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
};

use axum::{
    Router,
    body::{Body, Bytes, to_bytes},
    extract::Request,
    http::{Method, StatusCode},
    response::IntoResponse,
};
use brxsys_embedding_provider_api::{EMBED_PATH, Kind, LABEL, MAX_TEXT_BYTES, MAX_TEXTS, VERSION};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::Notify;
use tower::ServiceExt;

use crate::{
    AppState, app,
    catalog::{File, MODELS, Pooling, Spec},
    engine::Engine,
    loader,
    store::Store,
    worker::{Failure, Load, Worker},
};

const LONG: Duration = Duration::from_secs(600);
const MODEL: &[u8] = b"the model's weights";
const TOKENIZER: &[u8] = b"{}";

/// A folder of the test's own, deleted when dropped.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "embeddings-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// What's under `downloads/` and `models/`.
    fn entries(&self) -> Vec<String> {
        ["downloads", "models"]
            .iter()
            .flat_map(|name| std::fs::read_dir(self.0.join(name)).unwrap())
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn sha256(bytes: &[u8]) -> &'static str {
    let hash = Sha256::digest(bytes);
    let hex: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    hex.leak()
}

fn spec(id: &'static str, model_size: u64) -> Spec {
    Spec {
        id,
        name: id,
        hint: "For tests.",
        memory: 1,
        dimensions: 2,
        max_tokens: 8,
        pooling: Pooling::Mean,
        query_prefix: "",
        passage_prefix: "",
        repo: "someone/tiny",
        revision: "abc",
        model: File {
            path: "onnx/model.onnx",
            size: model_size,
            sha256: sha256(MODEL),
        },
        tokenizer: File {
            path: "tokenizer.json",
            size: TOKENIZER.len() as u64,
            sha256: sha256(TOKENIZER),
        },
    }
}

/// Two tiny models, and one no disk has room for.
fn specs() -> &'static [Spec] {
    Box::leak(Box::new([
        spec("tiny", MODEL.len() as u64),
        spec("other", MODEL.len() as u64),
        spec("huge", 1 << 60),
    ]))
}

/// What the stand-in for Hugging Face does with the model's file.
#[derive(Clone)]
enum Hub {
    Serves(&'static [u8]),
    Answers(StatusCode),
    /// Sends half of it, and the rest when told.
    Stalls(Arc<Notify>),
}

async fn hub(state: Arc<Mutex<Hub>>) -> String {
    let router = Router::new().fallback(move |request: Request| {
        let hub = state.lock().unwrap().clone();
        async move {
            match (request.uri().path(), hub) {
                ("/someone/tiny/resolve/abc/tokenizer.json", _) => TOKENIZER.into_response(),
                ("/someone/tiny/resolve/abc/onnx/model.onnx", hub) => match hub {
                    Hub::Serves(bytes) => bytes.into_response(),
                    Hub::Answers(status) => status.into_response(),
                    Hub::Stalls(go_on) => {
                        let (first, rest) = MODEL.split_at(MODEL.len() / 2);
                        let chunks = futures(first, rest, go_on);
                        Body::from_stream(chunks).into_response()
                    }
                },
                _ => StatusCode::NOT_FOUND.into_response(),
            }
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    url
}

fn futures(
    first: &'static [u8],
    rest: &'static [u8],
    go_on: Arc<Notify>,
) -> impl futures_util::Stream<Item = Result<Bytes, std::io::Error>> {
    futures_util::stream::unfold(0, move |step| {
        let go_on = Arc::clone(&go_on);
        async move {
            match step {
                0 => Some((Ok(Bytes::from_static(first)), 1)),
                1 => {
                    go_on.notified().await;
                    Some((Ok(Bytes::from_static(rest)), 2))
                }
                _ => None,
            }
        }
    })
}

/// Its vectors are a text's length and which text it was, so tests see the order. The text
/// "wait" waits for the test, "panic" panics and "fail" fails.
struct FakeEngine {
    count: usize,
    log: Log,
}

/// What the fake models did, and how the test lets "wait" go on.
#[derive(Clone)]
struct Log {
    lines: Arc<Mutex<Vec<String>>>,
    go_on: Arc<Mutex<mpsc::Receiver<()>>>,
}

impl Log {
    fn new() -> (Self, mpsc::Sender<()>) {
        let (tx, rx) = mpsc::channel();
        let log = Self {
            lines: Arc::default(),
            go_on: Arc::new(Mutex::new(rx)),
        };
        (log, tx)
    }

    fn add(&self, line: impl Into<String>) {
        self.lines.lock().unwrap().push(line.into());
    }

    fn lines(&self) -> Vec<String> {
        self.lines.lock().unwrap().clone()
    }

    async fn wait_for(&self, line: &str) {
        eventually(|| self.lines().iter().any(|l| l == line)).await;
    }

    fn load(&self) -> Load {
        let log = self.clone();
        Box::new(move |spec| {
            log.add(format!("load {}", spec.id));
            Ok(Box::new(FakeEngine {
                count: 0,
                log: log.clone(),
            }))
        })
    }
}

impl Engine for FakeEngine {
    fn embed(&mut self, _kind: Kind, text: &str) -> Result<Vec<f32>, String> {
        self.log.add(text);
        match text {
            "wait" => {
                let go_on = self.log.go_on.lock().unwrap();
                go_on.recv_timeout(Duration::from_secs(10)).unwrap();
            }
            "panic" => panic!("as the test asked"),
            "fail" => return Err("as the test asked".into()),
            _ => {}
        }
        self.count += 1;
        Ok(vec![text.len() as f32, self.count as f32])
    }
}

impl Drop for FakeEngine {
    fn drop(&mut self) {
        self.log.add("unload");
    }
}

async fn eventually(condition: impl Fn() -> bool) {
    for _ in 0..500 {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("it didn't happen");
}

struct Package {
    router: Router,
    store: Arc<Store>,
    log: Log,
    go_on: mpsc::Sender<()>,
}

impl Package {
    fn new(dir: &Dir, hub_url: &str) -> Self {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let store = Store::open(&dir.0, hub_url, specs()).unwrap();
        let (log, go_on) = Log::new();
        let state = AppState {
            worker: Worker::start(LONG, log.load()),
            store: Arc::clone(&store),
        };
        Self {
            router: app(state, None),
            store,
            log,
            go_on,
        }
    }

    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        call(&self.router, method, path, body).await
    }

    async fn embed(&self, model: &str, kind: &str, texts: &[&str]) -> (StatusCode, Value) {
        let body = json!({"model": model, "kind": kind, "texts": texts});
        self.call(Method::POST, EMBED_PATH, Some(body)).await
    }

    /// The model as the settings page sees it.
    async fn model(&self, id: &str) -> Value {
        let (status, models) = self.call(Method::GET, "/api/models", None).await;
        assert_eq!(status, StatusCode::OK);
        let models = models.as_array().unwrap();
        models.iter().find(|m| m["id"] == id).unwrap().clone()
    }

    /// Downloads it, and says how that ended.
    async fn download(&self, id: &str) -> Value {
        let path = format!("/api/models/{id}/download");
        let (status, _) = self.call(Method::POST, &path, None).await;
        assert_eq!(status, StatusCode::ACCEPTED);
        for _ in 0..500 {
            let model = self.model(id).await;
            if model["status"] != "downloading" {
                return model;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the download didn't end");
    }
}

async fn call(
    router: &Router,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("x-brxsys-user", "1")
        .header("content-type", "application/json")
        .body(body.map_or_else(Body::empty, |body| Body::from(body.to_string())))
        .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn a_model_is_downloaded_used_and_removed() {
    let dir = Dir::new();
    let url = hub(Arc::new(Mutex::new(Hub::Serves(MODEL)))).await;
    let package = Package::new(&dir, &url);
    let models = |package: &Package| {
        let router = package.router.clone();
        async move {
            call(&router, Method::GET, "/embeddings/v1/models", None)
                .await
                .1
        }
    };
    assert_eq!(models(&package).await["models"], json!([]));
    let (status, body) = package.embed("tiny", "query", &["a"]).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(body["error"].as_str().unwrap().contains("isn't downloaded"));

    assert_eq!(package.download("tiny").await["status"], "ready");
    assert_eq!(dir.entries(), ["tiny"]);
    assert_eq!(
        models(&package).await["models"],
        json!([{"id": "tiny", "name": "tiny", "dimensions": 2, "max_tokens": 8}])
    );
    let (status, body) = package.embed("tiny", "passage", &["a", "", "ccc"]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({"model": "tiny", "vectors": [[1.0, 1.0], [0.0, 2.0], [3.0, 3.0]]})
    );

    // It's still there after a restart.
    let package = Package::new(&dir, &url);
    assert_eq!(package.model("tiny").await["status"], "ready");

    let (status, _) = package.call(Method::DELETE, "/api/models/tiny", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(package.model("tiny").await["status"], "absent");
    assert!(dir.entries().is_empty());
}

#[tokio::test]
async fn a_failed_download_says_why_and_leaves_nothing() {
    let dir = Dir::new();
    let state = Arc::new(Mutex::new(Hub::Answers(StatusCode::NOT_FOUND)));
    let package = Package::new(&dir, &hub(Arc::clone(&state)).await);
    let cases = [
        (Hub::Answers(StatusCode::NOT_FOUND), "answered 404"),
        (
            Hub::Serves(b"the model's weightz"),
            "isn't the expected file",
        ),
        (Hub::Serves(b"short"), "isn't the expected file"),
        (
            Hub::Serves(b"much more than was promised"),
            "isn't the expected file",
        ),
    ];
    for (hub, expected) in cases {
        *state.lock().unwrap() = hub;
        let model = package.download("tiny").await;
        assert_eq!(model["status"], "absent");
        let error = model["error"].as_str().unwrap();
        assert!(error.contains(expected), "{error}");
        assert!(dir.entries().is_empty());
    }

    let model = package.download("huge").await;
    let error = model["error"].as_str().unwrap();
    assert!(error.contains("enough disk space"), "{error}");

    // The package goes on, and the next try works.
    *state.lock().unwrap() = Hub::Serves(MODEL);
    let model = package.download("tiny").await;
    assert_eq!(model["status"], "ready");
    assert!(model.get("error").is_none());
}

#[tokio::test]
async fn without_a_network_a_download_says_so() {
    let dir = Dir::new();
    // A port nobody listens on any more.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let model = Package::new(&dir, &url).download("tiny").await;
    let error = model["error"].as_str().unwrap();
    assert!(error.contains("Couldn't connect to 127.0.0.1"), "{error}");
    assert!(dir.entries().is_empty());
}

#[tokio::test]
async fn a_cancelled_download_leaves_nothing() {
    let dir = Dir::new();
    let go_on = Arc::new(Notify::new());
    let state = Arc::new(Mutex::new(Hub::Stalls(Arc::clone(&go_on))));
    let package = Package::new(&dir, &hub(Arc::clone(&state)).await);
    let half = (TOKENIZER.len() + MODEL.len() / 2) as u64;
    let start = async || {
        package
            .call(Method::POST, "/api/models/tiny/download", None)
            .await;
        for _ in 0..500 {
            if package.model("tiny").await["downloaded"] == half {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("it didn't get halfway");
    };

    start().await;
    // It can't be removed before it's here, nor started twice.
    let (status, body) = package.call(Method::DELETE, "/api/models/tiny", None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(body["error"].as_str().unwrap().contains("cancel"));
    package
        .call(Method::POST, "/api/models/tiny/download", None)
        .await;
    assert_eq!(package.model("tiny").await["downloaded"], half);
    assert_eq!(dir.entries().len(), 1);

    let (status, _) = package
        .call(Method::DELETE, "/api/models/tiny/download", None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let model = package.model("tiny").await;
    assert_eq!(model["status"], "absent");
    assert!(model.get("error").is_none());
    eventually(|| dir.entries().is_empty()).await;

    start().await;
    go_on.notify_waiters();
    eventually(|| package.store.is_ready(package.store.find("tiny").unwrap())).await;
    // Too late to cancel.
    package
        .call(Method::DELETE, "/api/models/tiny/download", None)
        .await;
    assert_eq!(package.model("tiny").await["status"], "ready");
}

#[tokio::test]
async fn a_restart_clears_what_was_cut_off() {
    let dir = Dir::new();
    let partial = dir.0.join("downloads/tiny.3");
    std::fs::create_dir_all(&partial).unwrap();
    std::fs::write(partial.join("model.onnx"), "half").unwrap();
    // Removed only halfway.
    let removed = dir.0.join("models/other");
    std::fs::create_dir_all(&removed).unwrap();
    std::fs::write(removed.join("tokenizer.json"), TOKENIZER).unwrap();

    let package = Package::new(&dir, "http://127.0.0.1:9");
    assert!(dir.entries().is_empty());
    let model = package.model("tiny").await;
    assert_eq!(model["status"], "absent");
    assert!(model["error"].as_str().unwrap().contains("interrupted"));
    assert!(package.model("other").await.get("error").is_none());
}

#[tokio::test]
async fn removing_a_model_in_use_refuses_its_requests() {
    let dir = Dir::new();
    let url = hub(Arc::new(Mutex::new(Hub::Serves(MODEL)))).await;
    let package = Package::new(&dir, &url);
    package.download("tiny").await;
    package.download("other").await;

    let remove = async {
        package.log.wait_for("wait").await;
        // One is computed; these two wait.
        tokio::time::sleep(Duration::from_millis(50)).await;
        let (status, _) = package.call(Method::DELETE, "/api/models/tiny", None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        package.go_on.send(()).unwrap();
    };
    let (running, waiting, other, ()) = tokio::join!(
        package.embed("tiny", "passage", &["wait", "never"]),
        package.embed("tiny", "passage", &["never"]),
        package.embed("other", "passage", &["other"]),
        remove
    );
    for (status, body) in [running, waiting] {
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(body["error"].as_str().unwrap().contains("isn't downloaded"));
    }
    assert_eq!(other.0, StatusCode::OK);
    let lines = package.log.lines();
    assert!(lines.contains(&"unload".into()));
    assert!(!lines.contains(&"never".into()));
}

#[tokio::test]
async fn bad_requests_are_refused_with_an_error() {
    let dir = Dir::new();
    let url = hub(Arc::new(Mutex::new(Hub::Serves(MODEL)))).await;
    let package = Package::new(&dir, &url);
    package.download("tiny").await;

    let long = "x".repeat(MAX_TEXT_BYTES + 1);
    let request = |texts: Value| json!({"model": "tiny", "kind": "query", "texts": texts});
    let cases = [
        (request(json!([])), StatusCode::BAD_REQUEST),
        (
            request(json!(vec!["x"; MAX_TEXTS + 1])),
            StatusCode::BAD_REQUEST,
        ),
        (request(json!(["ok", long])), StatusCode::BAD_REQUEST),
        (request(json!("x")), StatusCode::BAD_REQUEST),
        (request(json!([1])), StatusCode::BAD_REQUEST),
        (
            request(json!(vec!["x".repeat(MAX_TEXT_BYTES); 200])),
            StatusCode::PAYLOAD_TOO_LARGE,
        ),
        (
            json!({"model": "tiny", "kind": "document", "texts": ["x"]}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"model": "nope", "kind": "query", "texts": ["x"]}),
            StatusCode::NOT_FOUND,
        ),
    ];
    for (body, expected) in cases {
        let (status, answer) = package.call(Method::POST, EMBED_PATH, Some(body)).await;
        assert_eq!(status, expected, "{answer}");
        assert!(!answer["error"].as_str().unwrap().is_empty());
    }
    // The most and longest texts fit, also with every character escaped once.
    let most = request(json!(vec!["\n".repeat(MAX_TEXT_BYTES); MAX_TEXTS]));
    let (status, answer) = package.call(Method::POST, EMBED_PATH, Some(most)).await;
    assert_eq!(status, StatusCode::OK, "{answer}");

    // One that fails or crashes costs only itself.
    for text in ["fail", "panic"] {
        let (status, answer) = package.embed("tiny", "query", &["a", text]).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(answer["error"].as_str().unwrap().contains("couldn't run"));
        assert_eq!(
            package.embed("tiny", "query", &["a"]).await.0,
            StatusCode::OK
        );
    }
}

#[tokio::test]
async fn only_people_manage_models() {
    let dir = Dir::new();
    let package = Package::new(&dir, "http://127.0.0.1:9");
    let status = async |method: Method, path: &str, headers: &[&str]| {
        let mut request = Request::builder().method(method).uri(path);
        for name in headers {
            request = request.header(*name, "1");
        }
        let request = request.body(Body::empty()).unwrap();
        package
            .router
            .clone()
            .oneshot(request)
            .await
            .unwrap()
            .status()
    };
    let calls = [
        (Method::GET, "/api/models"),
        (Method::DELETE, "/api/models/tiny"),
        (Method::POST, "/api/models/tiny/download"),
        (Method::DELETE, "/api/models/tiny/download"),
    ];
    for (method, path) in calls {
        assert_eq!(
            status(method.clone(), path, &[]).await,
            StatusCode::UNAUTHORIZED
        );
        let for_user = ["x-brxsys-user", "x-brxsys-for-user"];
        assert_eq!(status(method, path, &for_user).await, StatusCode::FORBIDDEN);
    }
    assert_eq!(package.model("tiny").await["status"], "absent");
    let (code, _) = package.call(Method::DELETE, "/api/models/nope", None).await;
    assert_eq!(code, StatusCode::NOT_FOUND);
    // Embedding is for packages, which need no user.
    assert_eq!(
        status(Method::GET, "/embeddings/v1/models", &[]).await,
        StatusCode::OK
    );
}

#[tokio::test]
async fn queries_go_before_waiting_passages() {
    let (log, go_on) = Log::new();
    let worker = Worker::start(LONG, log.load());
    let spec = &specs()[0];
    let embed = |kind, texts: &[&str]| {
        let texts = texts.iter().map(|&text| text.into()).collect();
        let worker = Arc::clone(&worker);
        async move { worker.embed(spec, kind, texts).await }
    };
    let long = tokio::spawn(embed(Kind::Passage, &["wait", "p1", "p2"]));
    log.wait_for("wait").await;
    let second = tokio::spawn(embed(Kind::Passage, &["p3"]));
    let gone = tokio::spawn(embed(Kind::Passage, &["gone"]));
    let query = tokio::spawn(embed(Kind::Query, &["q1", "q2"]));
    tokio::time::sleep(Duration::from_millis(50)).await;
    gone.abort();
    let _ = gone.await;
    go_on.send(()).unwrap();

    assert_eq!(query.await.unwrap().unwrap(), [[2.0, 2.0], [2.0, 3.0]]);
    assert_eq!(
        long.await.unwrap().unwrap(),
        [[4.0, 1.0], [2.0, 4.0], [2.0, 5.0]]
    );
    second.await.unwrap().unwrap();
    assert_eq!(
        log.lines(),
        ["load tiny", "wait", "q1", "q2", "p1", "p2", "p3"]
    );
}

#[tokio::test]
async fn too_many_waiting_passages_are_refused_but_queries_are_not() {
    let (log, go_on) = Log::new();
    let worker = Worker::start(LONG, log.load());
    let spec = &specs()[0];
    let embed = |kind, text: &str| {
        let texts = vec![text.to_owned()];
        let worker = Arc::clone(&worker);
        tokio::spawn(async move { worker.embed(spec, kind, texts).await })
    };
    let first = embed(Kind::Passage, "wait");
    log.wait_for("wait").await;
    let waiting: Vec<_> = (0..40).map(|_| embed(Kind::Passage, "p")).collect();
    let query = embed(Kind::Query, "q");
    tokio::time::sleep(Duration::from_millis(50)).await;
    go_on.send(()).unwrap();

    first.await.unwrap().unwrap();
    query.await.unwrap().unwrap();
    let mut refused = 0;
    for request in waiting {
        match request.await.unwrap() {
            Ok(_) => {}
            Err(failure) => {
                assert_eq!(failure, Failure::Busy);
                refused += 1;
            }
        }
    }
    assert_eq!(refused, 8);
}

#[tokio::test]
async fn an_idle_model_is_unloaded_and_loaded_again() {
    let (log, _go_on) = Log::new();
    let worker = Worker::start(Duration::from_millis(100), log.load());
    let spec = &specs()[0];
    let embed = async |text: &str| {
        let texts = vec![text.to_owned()];
        worker.embed(spec, Kind::Query, texts).await.unwrap()
    };
    embed("a").await;
    log.wait_for("unload").await;
    embed("b").await;
    assert_eq!(log.lines(), ["load tiny", "a", "unload", "load tiny", "b"]);
}

#[test]
fn the_manifest_offers_embeddings_only() {
    let manifest: Value = serde_json::from_str(include_str!("../../manifest.json")).unwrap();
    assert_eq!(manifest["labels"], json!({LABEL: VERSION}));
    assert!(manifest.get("permissions").is_none());
}

#[test]
fn the_catalog_is_pinned() {
    let ids: std::collections::HashSet<_> = MODELS.iter().map(|spec| spec.id).collect();
    assert_eq!(ids.len(), MODELS.len());
    for spec in &MODELS {
        // A commit, not a branch.
        assert_eq!(spec.revision.len(), 40, "{}", spec.id);
        for file in spec.files() {
            assert_eq!(file.sha256.len(), 64, "{}", spec.id);
        }
    }
}

/// Downloads the real models and searches with them, so it isn't run by default:
/// `ORT_DYLIB_PATH=.../libonnxruntime.so cargo test --release real_models -- --ignored --nocapture`.
/// `HF_ENDPOINT` may point to a mirror.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "downloads 700 MB and needs ONNX Runtime"]
async fn real_models_find_the_right_passage() {
    const PASSAGES: [&str; 3] = [
        "The dev client reads the manifest's labels only when it starts, so a new label doesn't \
         show up by itself. After changing one, recreate the container.",
        "A nightly backup of the database is encrypted and copied to another machine.",
        "Kanban columns can have their own colour, chosen in the board's settings.",
    ];
    // With the passage that answers each. The last two are Hungarian: "the new label doesn't
    // appear on my package" and "where does the backup go?".
    const QUESTIONS: [(&str, usize); 3] = [
        ("my new tool isn't showing up in the agent", 0),
        ("nem jelenik meg az új címke a csomagomon", 0),
        ("hova kerül a biztonsági mentés?", 1),
    ];

    let _ = rustls::crypto::ring::default_provider().install_default();
    let dir = Dir::new();
    let url = std::env::var("HF_ENDPOINT").unwrap_or_else(|_| crate::store::HUGGING_FACE.into());
    let store = Store::open(&dir.0, &url, &MODELS).unwrap();
    let worker = Worker::start(LONG, loader(Arc::clone(&store), 4));
    for spec in &MODELS {
        store.download(spec);
        while matches!(store.status(spec), crate::store::Status::Downloading { .. }) {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(store.status(spec), crate::store::Status::Ready);

        let embed = async |kind, texts: Vec<String>| worker.embed(spec, kind, texts).await.unwrap();
        let passages = embed(Kind::Passage, PASSAGES.map(String::from).to_vec()).await;
        let english_only = spec.name == "all-MiniLM-L6-v2";
        for (question, answer) in &QUESTIONS[..if english_only { 1 } else { 3 }] {
            let query = &embed(Kind::Query, vec![(*question).into()]).await[0];
            assert_eq!(query.len(), spec.dimensions);
            let scores: Vec<f32> = passages
                .iter()
                .map(|passage| passage.iter().zip(query).map(|(a, b)| a * b).sum())
                .collect();
            println!("{} {question:?}: {scores:.3?}", spec.id);
            let best = (0..3).max_by(|&a, &b| scores[a].total_cmp(&scores[b]));
            assert_eq!(best, Some(*answer), "{question}");
        }
        // Longer than any model reads.
        embed(Kind::Passage, vec![PASSAGES.join(" ").repeat(50)]).await;
    }
}
