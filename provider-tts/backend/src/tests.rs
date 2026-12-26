//! The package from the outside: its routes, with a stand-in for Hugging Face and one for the
//! voices. `real_voices` runs the real ones.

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
use brxsys_tts_provider_api::{AUDIO_TYPE, LABEL, MAX_TEXT_CHARS, SPEAK_PATH, VERSION};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::Notify;
use tower::ServiceExt;

use crate::{
    AppState, app,
    catalog::{File, Spec, VOICES},
    engine::{Engine, Speech},
    espeak, loader,
    store::Store,
    worker::{Failure, Load, Worker},
};

const LONG: Duration = Duration::from_secs(600);
const MODEL: &[u8] = b"the voice's weights";
const CONFIG: &[u8] = b"{}";

/// A folder of the test's own, deleted when dropped.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "tts-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// What's under `downloads/` and `voices/`.
    fn entries(&self) -> Vec<String> {
        ["downloads", "voices"]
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
        language: "hu",
        hint: "For tests.",
        sample: "Szia!",
        memory: 1,
        repo: "someone/tiny",
        revision: "abc",
        model: File {
            path: "medium/voice.onnx",
            size: model_size,
            sha256: sha256(MODEL),
        },
        config: File {
            path: "medium/voice.onnx.json",
            size: CONFIG.len() as u64,
            sha256: sha256(CONFIG),
        },
    }
}

/// Two tiny voices, and one no disk has room for.
fn specs() -> &'static [Spec] {
    Box::leak(Box::new([
        spec("tiny", MODEL.len() as u64),
        spec("other", MODEL.len() as u64),
        spec("huge", 1 << 60),
    ]))
}

/// What the stand-in for Hugging Face does with the voice's file.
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
                ("/someone/tiny/resolve/abc/medium/voice.onnx.json", _) => CONFIG.into_response(),
                ("/someone/tiny/resolve/abc/medium/voice.onnx", hub) => match hub {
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

/// Says how many letters a text has and how fast it was spoken, in two samples. The text "wait"
/// waits for the test, "panic" panics and "fail" fails.
struct FakeEngine {
    log: Log,
}

/// What the fake voices did, and how the test lets "wait" go on.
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
            Ok(Box::new(FakeEngine { log: log.clone() }))
        })
    }
}

impl Engine for FakeEngine {
    fn speak(
        &mut self,
        text: &str,
        speed: f32,
        wanted: &dyn Fn() -> bool,
    ) -> Result<Speech, String> {
        // Its sentences are its words.
        for word in text.split(' ') {
            if !wanted() {
                self.log.add("stopped");
                break;
            }
            self.log.add(word);
            match word {
                "wait" => {
                    let go_on = self.log.go_on.lock().unwrap();
                    go_on.recv_timeout(Duration::from_secs(10)).unwrap();
                }
                "panic" => panic!("as the test asked"),
                "fail" => return Err("as the test asked".into()),
                _ => {}
            }
        }
        Ok(said(text, speed))
    }
}

fn said(text: &str, speed: f32) -> Speech {
    Speech {
        sample_rate: 22050,
        samples: vec![text.chars().count() as i16, (speed * 100.0) as i16],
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

    async fn speak(&self, voice: &str, text: &str) -> (StatusCode, Value) {
        let body = json!({"voice": voice, "text": text});
        self.call(Method::POST, SPEAK_PATH, Some(body)).await
    }

    /// The voice as the settings page sees it.
    async fn voice(&self, id: &str) -> Value {
        let (status, voices) = self.call(Method::GET, "/api/voices", None).await;
        assert_eq!(status, StatusCode::OK);
        let voices = voices.as_array().unwrap();
        voices.iter().find(|v| v["id"] == id).unwrap().clone()
    }

    /// Downloads it, and says how that ended.
    async fn download(&self, id: &str) -> Value {
        let path = format!("/api/voices/{id}/download");
        let (status, _) = self.call(Method::POST, &path, None).await;
        assert_eq!(status, StatusCode::ACCEPTED);
        for _ in 0..500 {
            let voice = self.voice(id).await;
            if voice["status"] != "downloading" {
                return voice;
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
async fn a_voice_is_downloaded_used_and_removed() {
    let dir = Dir::new();
    let url = hub(Arc::new(Mutex::new(Hub::Serves(MODEL)))).await;
    let package = Package::new(&dir, &url);
    let ready = async |package: &Package| {
        let (_, list) = package.call(Method::GET, "/tts/v1/voices", None).await;
        list["voices"].clone()
    };
    assert_eq!(ready(&package).await, json!([]));
    let (status, body) = package.speak("tiny", "a").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(body["error"].as_str().unwrap().contains("isn't downloaded"));

    assert_eq!(package.download("tiny").await["status"], "ready");
    assert_eq!(dir.entries(), ["tiny"]);
    assert_eq!(
        ready(&package).await,
        json!([{"id": "tiny", "name": "tiny", "languages": ["hu"]}])
    );
    let (status, _) = package.speak("tiny", "őű").await;
    assert_eq!(status, StatusCode::OK);

    // It's still there after a restart.
    let package = Package::new(&dir, &url);
    assert_eq!(package.voice("tiny").await["status"], "ready");

    let (status, _) = package.call(Method::DELETE, "/api/voices/tiny", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(package.voice("tiny").await["status"], "absent");
    assert!(dir.entries().is_empty());
}

#[tokio::test]
async fn speech_is_a_wav_file() {
    let dir = Dir::new();
    let url = hub(Arc::new(Mutex::new(Hub::Serves(MODEL)))).await;
    let package = Package::new(&dir, &url);
    package.download("tiny").await;
    let speak = async |body: Value| {
        let request = Request::post(SPEAK_PATH)
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let response = package.router.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["content-type"], AUDIO_TYPE);
        to_bytes(response.into_body(), usize::MAX).await.unwrap()
    };

    let file = speak(json!({"voice": "tiny", "text": "Jó!", "speed": 1.5})).await;
    let mut expected = b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    // 22,050 samples a second, of 2 bytes.
    expected.extend(b"\x22\x56\0\0\x44\xac\0\0\x02\0\x10\0data\x04\0\0\0");
    // What `said` says: three letters, at 1.5 times the speed.
    expected.extend(b"\x03\0\x96\0");
    assert_eq!(file, expected);

    let file = speak(json!({"voice": "tiny", "text": "Jó!"})).await;
    assert_eq!(file[44..], *b"\x03\0\x64\0");
}

#[tokio::test]
async fn a_failed_download_says_why_and_leaves_nothing() {
    let dir = Dir::new();
    let state = Arc::new(Mutex::new(Hub::Answers(StatusCode::NOT_FOUND)));
    let package = Package::new(&dir, &hub(Arc::clone(&state)).await);
    let cases = [
        (Hub::Answers(StatusCode::NOT_FOUND), "answered 404"),
        (
            Hub::Serves(b"the voice's weightz"),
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
        let voice = package.download("tiny").await;
        assert_eq!(voice["status"], "absent");
        let error = voice["error"].as_str().unwrap();
        assert!(error.contains(expected), "{error}");
        assert!(dir.entries().is_empty());
    }

    let voice = package.download("huge").await;
    let error = voice["error"].as_str().unwrap();
    assert!(error.contains("enough disk space"), "{error}");

    // The package goes on, and the next try works.
    *state.lock().unwrap() = Hub::Serves(MODEL);
    let voice = package.download("tiny").await;
    assert_eq!(voice["status"], "ready");
    assert!(voice.get("error").is_none());
}

#[tokio::test]
async fn without_a_network_a_download_says_so() {
    let dir = Dir::new();
    // A port nobody listens on any more.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let voice = Package::new(&dir, &url).download("tiny").await;
    let error = voice["error"].as_str().unwrap();
    assert!(error.contains("Couldn't connect to 127.0.0.1"), "{error}");
    assert!(dir.entries().is_empty());
}

#[tokio::test]
async fn a_cancelled_download_leaves_nothing() {
    let dir = Dir::new();
    let go_on = Arc::new(Notify::new());
    let state = Arc::new(Mutex::new(Hub::Stalls(Arc::clone(&go_on))));
    let package = Package::new(&dir, &hub(Arc::clone(&state)).await);
    let half = (CONFIG.len() + MODEL.len() / 2) as u64;
    let start = async || {
        package
            .call(Method::POST, "/api/voices/tiny/download", None)
            .await;
        for _ in 0..500 {
            if package.voice("tiny").await["downloaded"] == half {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("it didn't get halfway");
    };

    start().await;
    // It can't be removed before it's here, nor started twice.
    let (status, body) = package.call(Method::DELETE, "/api/voices/tiny", None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(body["error"].as_str().unwrap().contains("cancel"));
    package
        .call(Method::POST, "/api/voices/tiny/download", None)
        .await;
    assert_eq!(package.voice("tiny").await["downloaded"], half);
    assert_eq!(dir.entries().len(), 1);

    let (status, _) = package
        .call(Method::DELETE, "/api/voices/tiny/download", None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let voice = package.voice("tiny").await;
    assert_eq!(voice["status"], "absent");
    assert!(voice.get("error").is_none());
    eventually(|| dir.entries().is_empty()).await;

    start().await;
    go_on.notify_waiters();
    eventually(|| package.store.is_ready(package.store.find("tiny").unwrap())).await;
    // Too late to cancel.
    package
        .call(Method::DELETE, "/api/voices/tiny/download", None)
        .await;
    assert_eq!(package.voice("tiny").await["status"], "ready");
}

#[tokio::test]
async fn a_restart_clears_what_was_cut_off() {
    let dir = Dir::new();
    let partial = dir.0.join("downloads/tiny.3");
    std::fs::create_dir_all(&partial).unwrap();
    std::fs::write(partial.join("voice.onnx"), "half").unwrap();
    // Removed only halfway.
    let removed = dir.0.join("voices/other");
    std::fs::create_dir_all(&removed).unwrap();
    std::fs::write(removed.join("config.json"), CONFIG).unwrap();

    let package = Package::new(&dir, "http://127.0.0.1:9");
    assert!(dir.entries().is_empty());
    let voice = package.voice("tiny").await;
    assert_eq!(voice["status"], "absent");
    assert!(voice["error"].as_str().unwrap().contains("interrupted"));
    assert!(package.voice("other").await.get("error").is_none());
}

#[tokio::test]
async fn removing_a_voice_in_use_refuses_its_requests() {
    let dir = Dir::new();
    let url = hub(Arc::new(Mutex::new(Hub::Serves(MODEL)))).await;
    let package = Package::new(&dir, &url);
    package.download("tiny").await;
    package.download("other").await;

    let remove = async {
        package.log.wait_for("wait").await;
        // One is spoken; these two wait.
        tokio::time::sleep(Duration::from_millis(50)).await;
        let (status, _) = package.call(Method::DELETE, "/api/voices/tiny", None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        package.go_on.send(()).unwrap();
    };
    let (running, waiting, other, ()) = tokio::join!(
        package.speak("tiny", "wait never"),
        package.speak("tiny", "never"),
        package.speak("other", "other"),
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

    // Downloaded again, it speaks again.
    package.download("tiny").await;
    assert_eq!(package.speak("tiny", "a").await.0, StatusCode::OK);
}

#[tokio::test]
async fn bad_requests_are_refused_with_an_error() {
    let dir = Dir::new();
    let url = hub(Arc::new(Mutex::new(Hub::Serves(MODEL)))).await;
    let package = Package::new(&dir, &url);
    package.download("tiny").await;

    let text = |text: &str| json!({"voice": "tiny", "text": text});
    let speed = |speed: Value| json!({"voice": "tiny", "text": "a", "speed": speed});
    let cases = [
        (text(""), StatusCode::BAD_REQUEST),
        (text(" \n\t"), StatusCode::BAD_REQUEST),
        (
            text(&"ő".repeat(MAX_TEXT_CHARS + 1)),
            StatusCode::BAD_REQUEST,
        ),
        (text(&"x".repeat(100_000)), StatusCode::PAYLOAD_TOO_LARGE),
        (speed(json!(0)), StatusCode::BAD_REQUEST),
        (speed(json!(-1)), StatusCode::BAD_REQUEST),
        (speed(json!(2.1)), StatusCode::BAD_REQUEST),
        (speed(json!(1e300)), StatusCode::BAD_REQUEST),
        (speed(json!("fast")), StatusCode::BAD_REQUEST),
        (json!({"voice": "tiny"}), StatusCode::BAD_REQUEST),
        (json!({"voice": "nope", "text": "a"}), StatusCode::NOT_FOUND),
    ];
    for (body, expected) in cases {
        let (status, answer) = package.call(Method::POST, SPEAK_PATH, Some(body)).await;
        assert_eq!(status, expected, "{answer}");
        assert!(!answer["error"].as_str().unwrap().is_empty());
    }
    // The longest text fits.
    let longest = "🙂".repeat(MAX_TEXT_CHARS);
    assert_eq!(package.speak("tiny", &longest).await.0, StatusCode::OK);

    // One that fails or crashes costs only itself.
    for text in ["fail", "panic"] {
        let (status, answer) = package.speak("tiny", text).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(answer["error"].as_str().unwrap().contains("couldn't speak"));
        assert_eq!(package.speak("tiny", "a").await.0, StatusCode::OK);
    }
}

#[tokio::test]
async fn only_people_manage_voices() {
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
        (Method::GET, "/api/voices"),
        (Method::DELETE, "/api/voices/tiny"),
        (Method::POST, "/api/voices/tiny/download"),
        (Method::DELETE, "/api/voices/tiny/download"),
    ];
    for (method, path) in calls {
        assert_eq!(
            status(method.clone(), path, &[]).await,
            StatusCode::UNAUTHORIZED
        );
        let for_user = ["x-brxsys-user", "x-brxsys-for-user"];
        assert_eq!(status(method, path, &for_user).await, StatusCode::FORBIDDEN);
    }
    assert_eq!(package.voice("tiny").await["status"], "absent");
    let (code, _) = package.call(Method::DELETE, "/api/voices/nope", None).await;
    assert_eq!(code, StatusCode::NOT_FOUND);
    // Speaking is for packages, which need no user.
    assert_eq!(
        status(Method::GET, "/tts/v1/voices", &[]).await,
        StatusCode::OK
    );
}

#[tokio::test]
async fn a_request_whose_caller_left_is_dropped() {
    let (log, go_on) = Log::new();
    let worker = Worker::start(LONG, log.load());
    let spec = &specs()[0];
    let speak = |text: &str| {
        let text = text.to_owned();
        let worker = Arc::clone(&worker);
        tokio::spawn(async move { worker.speak(spec, text, 1.0).await })
    };
    let running = speak("wait never");
    log.wait_for("wait").await;
    let waiting = speak("gone");
    let last = speak("last");
    tokio::time::sleep(Duration::from_millis(50)).await;
    for request in [running, waiting] {
        request.abort();
        let _ = request.await;
    }
    go_on.send(()).unwrap();

    assert_eq!(last.await.unwrap().unwrap(), said("last", 1.0));
    assert_eq!(log.lines(), ["load tiny", "wait", "stopped", "last"]);
}

#[tokio::test]
async fn too_many_waiting_requests_are_refused() {
    let (log, go_on) = Log::new();
    let worker = Worker::start(LONG, log.load());
    let spec = &specs()[0];
    let speak = |text: &str| {
        let text = text.to_owned();
        let worker = Arc::clone(&worker);
        tokio::spawn(async move { worker.speak(spec, text, 1.0).await })
    };
    let first = speak("wait");
    log.wait_for("wait").await;
    let waiting: Vec<_> = (0..40).map(|_| speak("a")).collect();
    tokio::time::sleep(Duration::from_millis(50)).await;
    go_on.send(()).unwrap();

    first.await.unwrap().unwrap();
    let mut refused = 0;
    for request in waiting {
        if let Err(failure) = request.await.unwrap() {
            assert_eq!(failure, Failure::Busy);
            refused += 1;
        }
    }
    assert_eq!(refused, 8);
}

#[tokio::test]
async fn an_idle_voice_is_unloaded_and_loaded_again() {
    let (log, _go_on) = Log::new();
    let worker = Worker::start(Duration::from_millis(100), log.load());
    let spec = &specs()[0];
    worker.speak(spec, "a".into(), 1.0).await.unwrap();
    log.wait_for("unload").await;
    worker.speak(spec, "b".into(), 1.0).await.unwrap();
    assert_eq!(log.lines(), ["load tiny", "a", "unload", "load tiny", "b"]);
}

#[test]
fn the_manifest_offers_speech_only() {
    let manifest: Value = serde_json::from_str(include_str!("../../manifest.json")).unwrap();
    assert_eq!(manifest["labels"], json!({LABEL: VERSION}));
    assert!(manifest.get("permissions").is_none());
}

#[test]
fn the_catalog_is_pinned() {
    let ids: std::collections::HashSet<_> = VOICES.iter().map(|spec| spec.id).collect();
    assert_eq!(ids.len(), VOICES.len());
    for spec in &VOICES {
        // A commit, not a branch.
        assert_eq!(spec.revision.len(), 40, "{}", spec.id);
        for file in spec.files() {
            assert_eq!(file.sha256.len(), 64, "{}", spec.id);
        }
    }
}

/// Downloads the real voices and speaks with them, so it isn't run by default:
/// `ORT_DYLIB_PATH=.../libonnxruntime.so ESPEAK_DYLIB_PATH=.../libespeak-ng.so.1
/// ESPEAK_DATA_DIR=.../espeak-ng-data cargo test --release real_voices -- --ignored --nocapture`.
/// `HF_ENDPOINT` may point to a mirror, and `SPEECH_DIR` to a folder to keep the speech in.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "downloads 300 MB and needs ONNX Runtime and espeak-ng"]
async fn real_voices_speak() {
    // As Piper 1.9.2 reads them.
    let phonemes = |language: &str, text: &str| {
        let clauses = espeak::clauses(language, text).unwrap();
        let clauses = clauses.iter().map(|clause| {
            let end = if clause.ends_sentence { "|" } else { " " };
            format!("{}{}{end}", clause.phonemes, clause.mark)
        });
        clauses.collect::<String>()
    };
    assert_eq!(
        phonemes(
            "hu",
            "Árvíztűrő tükörfúrógép, öt hűtőházból kértünk színhúst! Kész?"
        ),
        "ˈaːrviːztyːrøː tˈykørfuːroːɡeːp, ˈøt hˈyːtøːhaːzboːl kˈeːrtynk sˈiːnhuːʃt!|kˌeːs?|"
    );
    assert_eq!(
        phonemes(
            "en",
            "Should folders become nested pages: yes? Dr. Smith says it's 42."
        ),
        "ʃˌʊd fˈəʊldəz bɪkˌʌm nˈɛstɪd pˈeɪdʒɪz: jˈɛs?|dˈɒktə.|smˈɪθ sˈɛz ɪts fˈɔːti tˈuː.|"
    );

    let _ = rustls::crypto::ring::default_provider().install_default();
    let dir = Dir::new();
    let url = std::env::var("HF_ENDPOINT").unwrap_or_else(|_| crate::store::HUGGING_FACE.into());
    let store = Store::open(&dir.0, &url, &VOICES).unwrap();
    let worker = Worker::start(LONG, loader(Arc::clone(&store), 4));
    for spec in &VOICES {
        store.download(spec);
        while matches!(store.status(spec), crate::store::Status::Downloading { .. }) {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(store.status(spec), crate::store::Status::Ready);

        let speak = async |text: &str, speed| {
            let start = std::time::Instant::now();
            let speech = worker.speak(spec, text.into(), speed).await.unwrap();
            let seconds = speech.samples.len() as f32 / speech.sample_rate as f32;
            println!(
                "{} x{speed}: {seconds:.1} s in {:?}",
                spec.id,
                start.elapsed()
            );
            (speech, seconds)
        };
        speak("Ok.", 1.0).await;
        let (speech, seconds) = speak(spec.sample, 1.0).await;
        assert_eq!(speech.sample_rate, 22050);
        assert!((2.0..10.0).contains(&seconds), "{seconds}");
        if let Ok(dir) = std::env::var("SPEECH_DIR") {
            let file = format!("{dir}/{}.wav", spec.id);
            std::fs::write(file, crate::speech::wav(&speech)).unwrap();
        }
        let (_, fast) = speak(spec.sample, 2.0).await;
        assert!(fast < 0.7 * seconds, "{fast} of {seconds}");
        // The longest text, without a sentence's end, and one with nothing to say.
        speak(&"mama ".repeat(200), 1.0).await;
        speak("🙂 \u{1}\0 ((", 1.0).await;
    }
}
