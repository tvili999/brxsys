//! The package from the outside: its routes, with a stand-in for the releases' server and ones for
//! the models. `the_real_model` runs the real one.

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
use base64::{Engine as _, prelude::BASE64_STANDARD};
use brxsys_stt_provider_api::{
    ErrorCode, Event, LABEL, LISTEN_PATH, MAX_AUDIO_BYTES, MAX_START_BYTES, MODELS_PATH, SAMPLE_RATE, SILENT_SECONDS, VERSION,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::{Notify, Semaphore};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{Error, Message, client::IntoClientRequest},
};
use tower::ServiceExt;

use crate::{
    AppState, app,
    catalog::{Download, File, Files, Kind, MODELS, Spec},
    cutter::{Detector, MIN_SILENCE, MIN_SPEECH, WINDOW},
    detector,
    engine::Engine,
    loader, one_voice,
    store::{RELEASES, Status, Store},
    worker::{Failure, Load, Worker},
};

const LONG: Duration = Duration::from_secs(600);
const READY: Event = Event::Ready { one_voice: false };
const DETECTOR: &[u8] = b"the detector";
const FILES: [(&str, &[u8]); 5] = [
    ("encoder.onnx", b"graph"),
    ("encoder.weights", b"the weights"),
    ("decoder.onnx", b"decoder"),
    ("joiner.onnx", b"joiner"),
    ("tokens.txt", b"a 1"),
];

/// A folder of the test's own, deleted when dropped.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "stt-test-{}-{}",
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

/// An archive of these files in a folder, with one more that nobody needs.
fn archive(files: &[(&str, &[u8])]) -> &'static [u8] {
    let encoder = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::fast());
    let mut archive = tar::Builder::new(encoder);
    for (name, bytes) in files.iter().chain(&[("README.md", &b"read me"[..])]) {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o600);
        archive
            .append_data(&mut header, format!("model/{name}"), *bytes)
            .unwrap();
    }
    archive.into_inner().unwrap().finish().unwrap().leak()
}

fn sha256(bytes: &[u8]) -> &'static str {
    let hash = Sha256::digest(bytes);
    let hex: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    hex.leak()
}

fn spec(id: &'static str, archive_name: &'static str, archive: &[u8]) -> Spec {
    let file = |at: usize| File {
        name: FILES[at].0,
        size: FILES[at].1.len() as u64,
    };
    Spec {
        id,
        name: id,
        hint: "For tests.",
        memory: 1,
        archive: Download {
            release: "asr-models",
            name: archive_name,
            size: archive.len() as u64,
            sha256: sha256(archive),
        },
        kind: Kind::Recognizer {
            languages: &["en", "hu"],
            files: Files {
                encoder: file(0),
                encoder_weights: file(1),
                decoder: file(2),
                joiner: file(3),
                tokens: file(4),
            },
        },
        single: Download {
            release: "asr-models",
            name: "detector.onnx",
            size: DETECTOR.len() as u64,
            sha256: sha256(DETECTOR),
        },
    }
}

/// Two tiny models, one whose archive lacks a file, one no disk has room for, and one to listen to one
/// voice with.
fn specs() -> &'static [Spec] {
    let mut huge = spec("huge", "model.tar.bz2", archive(&FILES));
    huge.archive.size = 1 << 60;
    let voice = Spec {
        kind: Kind::Voice {
            enroll: File { name: FILES[0].0, size: FILES[0].1.len() as u64 },
            chunk: File { name: FILES[1].0, size: FILES[1].1.len() as u64 },
        },
        ..spec("voice", "model.tar.bz2", archive(&FILES))
    };
    Box::leak(Box::new([
        spec("tiny", "model.tar.bz2", archive(&FILES)),
        spec("other", "model.tar.bz2", archive(&FILES)),
        spec("lacking", "lacking.tar.bz2", archive(&FILES[1..])),
        huge,
        voice,
    ]))
}

/// What the stand-in for the releases' server does with the archive.
#[derive(Clone)]
enum Releases {
    Serves(&'static [u8]),
    Answers(StatusCode),
    /// Sends half of it, and the rest when told.
    Stalls(Arc<Notify>),
}

async fn serve(router: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    address
}

async fn releases(state: Arc<Mutex<Releases>>) -> String {
    let router = Router::new().fallback(move |request: Request| {
        let releases = state.lock().unwrap().clone();
        async move {
            match (request.uri().path(), releases) {
                ("/files/asr-models/detector.onnx", _) => DETECTOR.into_response(),
                ("/files/asr-models/lacking.tar.bz2", _) => archive(&FILES[1..]).into_response(),
                ("/files/asr-models/model.tar.bz2", releases) => match releases {
                    Releases::Serves(bytes) => bytes.into_response(),
                    Releases::Answers(status) => status.into_response(),
                    Releases::Stalls(go_on) => {
                        let bytes = archive(&FILES);
                        let (first, rest) = bytes.split_at(bytes.len() / 2);
                        let rest = futures_util::stream::once(async move {
                            go_on.notified().await;
                            Ok(Bytes::from_static(rest))
                        });
                        let first = Ok::<_, std::io::Error>(Bytes::from_static(first));
                        let stream = futures_util::stream::iter([first]).chain(rest);
                        Body::from_stream(stream).into_response()
                    }
                },
                _ => StatusCode::NOT_FOUND.into_response(),
            }
        }
    });
    format!("http://{}/files", serve(router).await)
}

/// Its texts are how long the phrases are, in tenths of a second. A phrase as loud as [`WAIT`] waits
/// for the test, and one as loud as [`FAIL`] or [`PANIC`] does that.
struct FakeEngine(Log);

const LOUD: f32 = 0.9;
const WAIT: f32 = 0.8;
const FAIL: f32 = 0.7;
const PANIC: f32 = 0.6;
/// It finds nothing in one as loud as this, unless there's half a second of silence before it.
const MISSED: f32 = 0.5;

/// What the fake models did, and how the test lets one that waits go on.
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
            Ok(Box::new(FakeEngine(log.clone())))
        })
    }
}

impl Engine for FakeEngine {
    fn recognize(&mut self, samples: &[f32]) -> Result<String, String> {
        let loudest = samples.iter().copied().fold(0.0, f32::max);
        let is = |loud: f32| (loudest - loud).abs() < 0.01;
        if is(WAIT) {
            self.0.add("wait");
            let go_on = self.0.go_on.lock().unwrap();
            go_on.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        assert!(!is(PANIC), "as the test asked");
        if is(FAIL) {
            return Err("as the test asked".into());
        }
        if is(MISSED) && samples.iter().take_while(|sample| **sample == 0.0).count() < 8_000 {
            return Ok(String::new());
        }
        let spoken = samples.iter().filter(|sample| **sample > 0.0).count();
        Ok((spoken * 10 / SAMPLE_RATE as usize).to_string())
    }
}

impl Drop for FakeEngine {
    fn drop(&mut self) {
        self.0.add("unload");
    }
}

/// Hears what's loud, as late as the real one.
#[derive(Default)]
struct FakeDetector {
    speaks: bool,
    other: usize,
}

impl Detector for FakeDetector {
    fn hears(&mut self, window: &[f32]) -> bool {
        self.other = match window.iter().any(|sample| *sample > 0.1) == self.speaks {
            true => 0,
            false => self.other + WINDOW,
        };
        if self.other >= if self.speaks { MIN_SILENCE } else { MIN_SPEECH } {
            self.speaks = !self.speaks;
            self.other = 0;
        }
        self.speaks
    }
}

/// The voice that's listened to, in the tests, and another.
const OWN: f32 = 0.9;
const STRANGER: f32 = 0.4;
/// A recording with this in it can't be used.
const BROKEN: f32 = 0.2;

/// Keeps all of the sound, and matches it by its loudness.
struct FakeVoice(f32);

impl one_voice::Isolator for FakeVoice {
    fn clean(&mut self, samples: &[f32]) -> Vec<f32> {
        assert!(!samples.iter().any(|sample| (sample - PANIC).abs() < 0.01), "as the test asked");
        // Slower than the audio comes in the tests.
        std::thread::sleep(Duration::from_millis(1));
        samples.to_vec()
    }

    fn finish(&mut self) -> Vec<f32> {
        Vec::new()
    }
}

impl one_voice::Matcher for FakeVoice {
    fn score(&mut self, samples: &[f32]) -> Result<f32, String> {
        let own = samples.iter().filter(|sample| (**sample - self.0).abs() < 0.01).count();
        Ok(own as f32 / samples.len() as f32)
    }
}

fn fake_one_voice() -> Arc<crate::LoadOneVoice> {
    Arc::new(|recognizer, spec, voice| {
        assert_eq!((recognizer.id, spec.id), ("tiny", "voice"));
        let voice = f32::from(voice[0]) / 32_768.0;
        if (voice - BROKEN).abs() < 0.01 {
            return Err("as the test asked".into());
        }
        Ok(one_voice::Parts {
            anybody: Box::new(FakeDetector::default()),
            cleaned: Box::new(FakeDetector::default()),
            isolator: Box::new(FakeVoice(voice)),
            matcher: Box::new(FakeVoice(voice)),
        })
    })
}

/// So many ms of a loudness, as the sample in a start.
fn sample(ms: usize, loud: f32) -> String {
    let sample = ((loud * 32_767.0) as i16).to_le_bytes();
    BASE64_STANDARD.encode(sample.repeat(ms * 16))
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
    state: AppState,
    router: Router,
    store: Arc<Store>,
    log: Log,
    go_on: mpsc::Sender<()>,
}

impl Package {
    fn new(dir: &Dir, releases_url: &str) -> Self {
        Self::with_idle(dir, releases_url, LONG)
    }

    fn with_idle(dir: &Dir, releases_url: &str, idle: Duration) -> Self {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let store = Store::open(&dir.0, releases_url, specs()).unwrap();
        let (log, go_on) = Log::new();
        let state = AppState {
            worker: Worker::start(idle, log.load()),
            detector: Arc::new(|_| Ok(Box::new(FakeDetector::default()))),
            one_voice: fake_one_voice(),
            places: Arc::new(Semaphore::new(2)),
            voice_places: Arc::new(Semaphore::new(1)),
            patience: Duration::from_millis(100),
            silent: Duration::from_secs(SILENT_SECONDS),
            store: Arc::clone(&store),
        };
        Self {
            router: app(state.clone(), None),
            state,
            store,
            log,
            go_on,
        }
    }

    /// With the model `tiny` downloaded.
    async fn ready(dir: &Dir, idle: Duration) -> Self {
        let url = releases(Arc::new(Mutex::new(Releases::Serves(archive(&FILES))))).await;
        let package = Self::with_idle(dir, &url, idle);
        assert_eq!(package.download("tiny").await["status"], "ready");
        package
    }

    /// Gives up on callers that send no audio for this long.
    fn silent(&mut self, silent: Duration) {
        self.state.silent = silent;
        self.router = app(self.state.clone(), None);
    }

    /// Has callers wait for a place for this long.
    fn patient(&mut self, patience: Duration) {
        self.state.patience = patience;
        self.router = app(self.state.clone(), None);
    }

    async fn call(&self, method: Method, path: &str) -> (StatusCode, Value) {
        call(&self.router, method, path).await
    }

    /// The model as the settings page sees it.
    async fn model(&self, id: &str) -> Value {
        let (status, models) = self.call(Method::GET, "/api/models").await;
        assert_eq!(status, StatusCode::OK);
        let models = models.as_array().unwrap();
        models.iter().find(|m| m["id"] == id).unwrap().clone()
    }

    /// Downloads it, and says how that ended.
    async fn download(&self, id: &str) -> Value {
        let path = format!("/api/models/{id}/download");
        let (status, _) = self.call(Method::POST, &path).await;
        assert_eq!(status, StatusCode::ACCEPTED);
        for _ in 0..500 {
            let model = self.model(id).await;
            if model["status"] == "ready" || model["status"] == "absent" {
                return model;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the download didn't end");
    }

    /// Starts to listen with the model `tiny`.
    async fn listen(&self) -> Speaker {
        let address = serve(self.router.clone()).await;
        let mut speaker = Speaker::connect(&address).await;
        speaker.ask(json!({"type": "start", "model": "tiny"})).await;
        speaker
    }

    /// Starts to listen to one voice with it.
    async fn listen_to(&self, voice: String) -> Speaker {
        let address = serve(self.router.clone()).await;
        let mut speaker = Speaker::connect(&address).await;
        speaker.ask(json!({"type": "start", "model": "tiny", "voice": voice})).await;
        speaker
    }
}

async fn call(router: &Router, method: Method, path: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("x-brxsys-user", "1")
        .body(Body::empty())
        .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// The caller's end of a connection.
struct Speaker(WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>);

impl Speaker {
    async fn connect(address: &str) -> Self {
        let mut request = format!("ws://{address}{LISTEN_PATH}")
            .into_client_request()
            .unwrap();
        request
            .headers_mut()
            .insert("x-brxsys-source-pkg", "agent".parse().unwrap());
        Self(connect_async(request).await.unwrap().0)
    }

    async fn ask(&mut self, request: Value) {
        let text = Message::Text(request.to_string().into());
        self.0.send(text).await.unwrap();
    }

    async fn send(&mut self, samples: &[f32]) {
        for chunk in samples.chunks(1600) {
            let bytes: Vec<u8> = chunk
                .iter()
                .flat_map(|sample| ((sample * 32_767.0) as i16).to_le_bytes())
                .collect();
            // Refused halfway, the rest can't be sent.
            if self.0.send(Message::Binary(bytes.into())).await.is_err() {
                return;
            }
        }
    }

    /// So many ms of a loudness.
    async fn sound(&mut self, ms: usize, loud: f32) {
        self.send(&vec![loud; ms * 16]).await;
    }

    /// The next event, or none when the connection was closed.
    async fn event(&mut self) -> Option<Event> {
        let next = tokio::time::timeout(Duration::from_secs(20), self.0.next());
        match next.await.expect("nothing came") {
            Some(Ok(Message::Text(text))) => Some(serde_json::from_str(&text).unwrap()),
            Some(Ok(Message::Close(_))) | None => None,
            other => panic!("{other:?}"),
        }
    }

    /// All events until the connection is closed.
    async fn rest(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        while let Some(event) = self.event().await {
            events.push(event);
        }
        events
    }

    /// The error it ends with.
    async fn error(&mut self) -> (ErrorCode, String) {
        match self.rest().await.pop() {
            Some(Event::Error { code, message }) => (code, message),
            other => panic!("{other:?}"),
        }
    }
}

fn texts(events: &[Event]) -> Vec<&str> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Phrase { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_model_is_downloaded_and_removed() {
    let dir = Dir::new();
    let package = Package::ready(&dir, LONG).await;
    assert_eq!(dir.entries(), ["tiny"]);
    // The archive and what nobody needs of it are gone.
    let mut files: Vec<_> = std::fs::read_dir(dir.0.join("models/tiny"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    files.sort();
    let mut expected: Vec<&str> = FILES.iter().map(|(name, _)| *name).collect();
    expected.push("detector.onnx");
    expected.sort();
    assert_eq!(files, expected);
    let (_, list) = package.call(Method::GET, MODELS_PATH).await;
    assert_eq!(
        list["models"],
        json!([{"id": "tiny", "name": "tiny", "languages": ["en", "hu"], "interim": false}])
    );

    // It's still there after a restart.
    let package = Package::new(&dir, "http://127.0.0.1:9");
    assert_eq!(package.model("tiny").await["status"], "ready");

    let (status, _) = package.call(Method::DELETE, "/api/models/tiny").await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(package.model("tiny").await["status"], "absent");
    assert!(dir.entries().is_empty());
    let (_, list) = package.call(Method::GET, MODELS_PATH).await;
    assert_eq!(list["models"], json!([]));
    assert_eq!(
        package.listen().await.error().await.0,
        ErrorCode::NotReady
    );
}

#[tokio::test]
async fn a_failed_download_says_why_and_leaves_nothing() {
    let dir = Dir::new();
    let state = Arc::new(Mutex::new(Releases::Answers(StatusCode::NOT_FOUND)));
    let package = Package::new(&dir, &releases(Arc::clone(&state)).await);
    let whole = archive(&FILES);
    let mut changed = whole.to_vec();
    changed[whole.len() / 2] ^= 1;
    let cases = [
        (Releases::Answers(StatusCode::NOT_FOUND), "answered 404"),
        (Releases::Serves(changed.leak()), "isn't the expected file"),
        (Releases::Serves(&whole[1..]), "isn't the expected file"),
        (
            Releases::Serves([whole, whole].concat().leak()),
            "isn't the expected file",
        ),
    ];
    for (releases, expected) in cases {
        *state.lock().unwrap() = releases;
        let model = package.download("tiny").await;
        assert_eq!(model["status"], "absent");
        let error = model["error"].as_str().unwrap();
        assert!(error.contains(expected), "{error}");
        assert!(dir.entries().is_empty());
    }
    for (id, expected) in [
        ("huge", "enough disk space"),
        ("lacking", "encoder.onnx isn't in the archive"),
    ] {
        let model = package.download(id).await;
        let error = model["error"].as_str().unwrap();
        assert!(error.contains(expected), "{error}");
        assert!(dir.entries().is_empty());
    }

    // The package goes on, and the next try works.
    *state.lock().unwrap() = Releases::Serves(whole);
    let model = package.download("tiny").await;
    assert_eq!(model["status"], "ready");
    assert!(model.get("error").is_none());
}

#[tokio::test]
async fn without_a_network_a_download_says_so() {
    let dir = Dir::new();
    // A port nobody listens on any more.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/files", listener.local_addr().unwrap());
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
    let state = Arc::new(Mutex::new(Releases::Stalls(Arc::clone(&go_on))));
    let package = Package::new(&dir, &releases(state).await);
    let half = (DETECTOR.len() + archive(&FILES).len() / 2) as u64;
    let start = async || {
        package
            .call(Method::POST, "/api/models/tiny/download")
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
    let (status, body) = package.call(Method::DELETE, "/api/models/tiny").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(body["error"].as_str().unwrap().contains("cancel"));
    package
        .call(Method::POST, "/api/models/tiny/download")
        .await;
    assert_eq!(dir.entries().len(), 1);

    let (status, _) = package
        .call(Method::DELETE, "/api/models/tiny/download")
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let model = package.model("tiny").await;
    assert_eq!(model["status"], "absent");
    assert!(model.get("error").is_none());
    eventually(|| dir.entries().is_empty()).await;

    start().await;
    go_on.notify_waiters();
    eventually(|| package.store.is_ready(package.store.find("tiny").unwrap())).await;
}

#[tokio::test]
async fn a_restart_clears_what_was_cut_off() {
    let dir = Dir::new();
    let partial = dir.0.join("downloads/tiny.3");
    std::fs::create_dir_all(&partial).unwrap();
    std::fs::write(partial.join("model.tar.bz2"), "half").unwrap();
    // Removed only halfway.
    let removed = dir.0.join("models/other");
    std::fs::create_dir_all(&removed).unwrap();
    std::fs::write(removed.join("detector.onnx"), DETECTOR).unwrap();

    let package = Package::new(&dir, "http://127.0.0.1:9");
    assert!(dir.entries().is_empty());
    let model = package.model("tiny").await;
    assert_eq!(model["status"], "absent");
    assert!(model["error"].as_str().unwrap().contains("interrupted"));
    assert!(package.model("other").await.get("error").is_none());
}

#[tokio::test]
async fn speech_comes_back_as_phrases() {
    let dir = Dir::new();
    let package = Package::ready(&dir, LONG).await;
    let mut speaker = package.listen().await;
    assert_eq!(speaker.event().await, Some(READY));
    speaker.sound(1000, 0.0).await;
    speaker.sound(1550, LOUD).await;
    speaker.sound(1000, 0.0).await;
    // It comes while more is said.
    let Some(Event::SpeechStarted { at: started }) = speaker.event().await else {
        panic!("no start");
    };
    let Some(Event::SpeechEnded { at: ended }) = speaker.event().await else {
        panic!("no end");
    };
    assert!(started.abs_diff(1000) < 70 && ended.abs_diff(2550) < 70);
    let Some(Event::Phrase { text, start, end, last, .. }) = speaker.event().await else {
        panic!("no phrase");
    };
    assert_eq!((text.as_str(), last), ("15", true));
    assert_eq!((start, end), (started, ended));

    // What it still has when it's told to stop comes too, then it closes.
    speaker.sound(750, LOUD).await;
    speaker.ask(json!({"type": "stop"})).await;
    let events = speaker.rest().await;
    assert_eq!(texts(&events), ["7"]);
    assert_eq!(events.len(), 3, "{events:?}");
}

#[tokio::test]
async fn long_speech_comes_in_parts() {
    let dir = Dir::new();
    let package = Package::ready(&dir, LONG).await;
    let mut speaker = package.listen().await;
    speaker.sound(40_000, LOUD).await;
    speaker.ask(json!({"type": "stop"})).await;
    let events = speaker.rest().await;
    let phrases: Vec<(u64, u64, bool)> = events
        .iter()
        .filter_map(|event| match event {
            Event::Phrase { start, end, last, .. } => Some((*start, *end, *last)),
            _ => None,
        })
        .collect();
    assert!(phrases.len() > 2);
    assert_eq!((phrases[0].0, phrases.last().unwrap().1), (0, 40_000));
    for pair in phrases.windows(2) {
        assert_eq!(pair[0].1, pair[1].0);
        assert!(!pair[0].2 && pair[0].1 - pair[0].0 <= 15_100);
    }
    assert!(phrases.last().unwrap().2);
    let stretches = events
        .iter()
        .filter(|event| matches!(event, Event::SpeechStarted { .. }));
    assert_eq!(stretches.count(), 1);
}

#[tokio::test]
async fn it_listens_to_one_voice() {
    let dir = Dir::new();
    let package = Package::ready(&dir, LONG).await;
    let voice = sample(15_000, OWN);
    // Not before what it takes is here.
    let (code, message) = package.listen_to(voice.clone()).await.error().await;
    assert_eq!(code, ErrorCode::NotReady);
    assert!(message.contains("one voice isn't downloaded"), "{message}");
    assert_eq!(package.download("voice").await["status"], "ready");
    assert_eq!(package.model("voice").await["recognizes"], false);
    assert_eq!(package.model("tiny").await["recognizes"], true);
    let (_, list) = package.call(Method::GET, MODELS_PATH).await;
    let tiny = json!({"id": "tiny", "name": "tiny", "languages": ["en", "hu"], "interim": false, "one_voice": true});
    assert_eq!(list["models"], json!([tiny]));

    let mut speaker = package.listen_to(voice.clone()).await;
    speaker.sound(4000, STRANGER).await;
    // More than may wait at once, and nothing is told of it meanwhile.
    speaker.sound(12_000, OWN).await;
    speaker.sound(4000, STRANGER).await;
    speaker.sound(1000, 0.0).await;
    speaker.ask(json!({"type": "expect", "ms": 5000})).await;
    speaker.ask(json!({"type": "stop"})).await;
    let events = speaker.rest().await;
    // Each phrase and stretch is told of as without a voice, and only the voice's.
    let [
        Event::Ready { one_voice: true },
        Event::Ignored { start: 0, .. },
        Event::SpeechStarted { at },
        Event::SpeechEnded { .. },
        rest @ ..,
    ] = &events[..]
    else {
        panic!("{events:?}");
    };
    assert!((2500..=4100).contains(at), "{at}");
    assert_eq!(rest.len(), 2, "{rest:?}");
    assert_eq!(texts(rest).len(), 1);
    assert!(rest.iter().any(|event| matches!(event, Event::Ignored { score: Some(_), .. })));

    // It has words in any case, so it's looked at twice.
    let mut speaker = package.listen_to(sample(5_000, MISSED)).await;
    assert_eq!(speaker.event().await, Some(Event::Ready { one_voice: true }));
    speaker.sound(2050, MISSED).await;
    speaker.ask(json!({"type": "stop"})).await;
    assert_eq!(texts(&speaker.rest().await), ["20"]);

    // Without a sample everybody is listened to, as before.
    let mut speaker = package.listen().await;
    assert_eq!(speaker.event().await, Some(READY));
    speaker.sound(1050, STRANGER).await;
    speaker.ask(json!({"type": "stop"})).await;
    assert_eq!(texts(&speaker.rest().await), ["10"]);
}

#[tokio::test]
async fn one_voice_has_its_own_ends() {
    let dir = Dir::new();
    let package = Package::ready(&dir, LONG).await;
    package.download("voice").await;
    // It's more than an audio message may have.
    assert!((MAX_AUDIO_BYTES..MAX_START_BYTES).contains(&sample(20_000, OWN).len()));
    for (voice, code, why) in [
        (sample(4_900, OWN), ErrorCode::BadRequest, "5 to 20 seconds"),
        (sample(20_100, OWN), ErrorCode::BadRequest, "5 to 20 seconds"),
        ("AAA=".into(), ErrorCode::BadRequest, "5 to 20 seconds"),
        ("AA==".into(), ErrorCode::BadRequest, "whole 16-bit samples"),
        ("?".into(), ErrorCode::BadRequest, "Base64"),
        ("A".repeat(MAX_START_BYTES), ErrorCode::BadRequest, "at most 900000 bytes"),
        (sample(15_000, 0.0), ErrorCode::BadRequest, "nothing can be heard"),
        (sample(15_000, 0.001), ErrorCode::BadRequest, "nothing can be heard"),
        (sample(5_000, BROKEN), ErrorCode::Failed, "voice couldn't run: as the test asked"),
    ] {
        let (got, message) = package.listen_to(voice).await.error().await;
        assert_eq!(got, code, "{message}");
        assert!(message.contains(why), "{message}");
    }

    let start = async || {
        for _ in 0..200 {
            let mut speaker = package.listen_to(sample(20_000, OWN)).await;
            match speaker.event().await {
                Some(Event::Ready { one_voice: true }) => return speaker,
                Some(Event::Error { code: ErrorCode::Busy, .. }) => {}
                other => panic!("{other:?}"),
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("no room was made");
    };
    let mut first = start().await;
    // There's room for one of these, and still for others.
    assert_eq!(package.listen_to(sample(5_000, OWN)).await.error().await.0, ErrorCode::Busy);
    assert_eq!(package.listen().await.event().await, Some(READY));
    first.sound(1000, PANIC).await;
    let (code, message) = first.error().await;
    assert_eq!((code, message.as_str()), (ErrorCode::Failed, "voice couldn't run: it crashed"));

    // One that's gone makes room, and removing the model ends it.
    drop(start().await);
    let mut speaker = start().await;
    package.call(Method::DELETE, "/api/models/voice").await;
    let (code, message) = speaker.error().await;
    assert_eq!((code, message.as_str()), (ErrorCode::NotReady, "voice was removed"));
}

/// Who comes back right after the connection broke isn't told that it's their own place that's taken.
#[tokio::test]
async fn a_place_that_was_just_left_is_waited_for() {
    let dir = Dir::new();
    let mut package = Package::ready(&dir, LONG).await;
    package.patient(LONG);
    package.download("voice").await;
    for _ in 0..5 {
        let mut speaker = package.listen_to(sample(5_000, OWN)).await;
        assert_eq!(speaker.event().await, Some(Event::Ready { one_voice: true }));
        speaker.sound(2_000, OWN).await;
    }
}

#[tokio::test]
async fn removing_the_model_ends_the_listening() {
    let dir = Dir::new();
    let package = Package::ready(&dir, LONG).await;
    // One is silent, and the other's phrase is being recognized.
    let mut silent = package.listen().await;
    assert_eq!(silent.event().await, Some(READY));
    let mut speaker = package.listen().await;
    speaker.sound(1000, WAIT).await;
    speaker.sound(1000, 0.0).await;
    package.log.wait_for("wait").await;
    let (status, _) = package.call(Method::DELETE, "/api/models/tiny").await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    for speaker in [&mut silent, &mut speaker] {
        let (code, message) = speaker.error().await;
        assert_eq!((code, message.as_str()), (ErrorCode::NotReady, "tiny was removed"));
    }
    package.go_on.send(()).unwrap();
    package.log.wait_for("unload").await;
}

#[tokio::test]
async fn only_so_many_are_listened_to() {
    let dir = Dir::new();
    let package = Package::ready(&dir, LONG).await;
    let mut first = package.listen().await;
    let mut second = package.listen().await;
    for speaker in [&mut first, &mut second] {
        assert_eq!(speaker.event().await, Some(READY));
    }
    let mut third = package.listen().await;
    // The error comes also while it goes on speaking.
    third.sound(60_000, LOUD).await;
    assert_eq!(third.error().await.0, ErrorCode::Busy);

    // One that goes away makes room, without a word too.
    drop(first);
    for _ in 0..100 {
        let mut speaker = package.listen().await;
        if speaker.event().await == Some(READY) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("no room was made");
}

#[tokio::test]
async fn an_idle_model_is_unloaded_and_loaded_again() {
    let dir = Dir::new();
    let package = Package::ready(&dir, Duration::from_millis(200)).await;
    let mut speaker = package.listen().await;
    // Also while somebody listens, but is silent.
    package.log.wait_for("unload").await;
    speaker.sound(1050, LOUD).await;
    speaker.ask(json!({"type": "stop"})).await;
    assert_eq!(texts(&speaker.rest().await), ["10"]);
    assert_eq!(package.log.lines()[..3], ["load tiny", "unload", "load tiny"]);
}

#[tokio::test]
async fn a_model_that_fails_says_so() {
    let dir = Dir::new();
    let package = Package::ready(&dir, LONG).await;
    for (loud, why) in [(FAIL, "as the test asked"), (PANIC, "it crashed")] {
        let mut speaker = package.listen().await;
        speaker.sound(1000, loud).await;
        speaker.sound(1000, 0.0).await;
        let (code, message) = speaker.error().await;
        assert_eq!(code, ErrorCode::Failed);
        assert_eq!(message, format!("tiny couldn't run: {why}"));
    }
    let mut speaker = package.listen().await;
    speaker.sound(1050, LOUD).await;
    speaker.ask(json!({"type": "stop"})).await;
    assert_eq!(texts(&speaker.rest().await), ["10"]);
}

#[tokio::test]
async fn bad_messages_are_refused_with_an_error() {
    let dir = Dir::new();
    let package = Package::ready(&dir, LONG).await;
    let address = serve(package.router.clone()).await;
    let start = |model: &str| json!({"type": "start", "model": model}).to_string();
    let cases = [
        (vec![Message::text("hello")], ErrorCode::BadRequest),
        (vec![Message::text(r#"{"type":"stop"}"#)], ErrorCode::BadRequest),
        (vec![Message::binary(vec![0; 2])], ErrorCode::BadRequest),
        (vec![Message::text(start("nope"))], ErrorCode::UnknownModel),
        (vec![Message::text(start("voice"))], ErrorCode::UnknownModel),
        (vec![Message::text(start("other"))], ErrorCode::NotReady),
        (
            vec![Message::text(start("tiny")), Message::binary(vec![0; 3])],
            ErrorCode::BadRequest,
        ),
        (
            vec![Message::text(start("tiny")), Message::text(start("tiny"))],
            ErrorCode::BadRequest,
        ),
    ];
    for (messages, expected) in cases {
        let mut speaker = Speaker::connect(&address).await;
        for message in messages {
            speaker.0.send(message).await.unwrap();
        }
        let (code, message) = speaker.error().await;
        assert_eq!(code, expected, "{message}");
        assert!(!message.is_empty());
    }
    // The largest message is taken, and a larger one is refused with an error too.
    let mut speaker = package.listen().await;
    speaker.0.send(Message::binary(vec![0; MAX_AUDIO_BYTES])).await.unwrap();
    speaker.ask(json!({"type": "stop"})).await;
    assert!(matches!(speaker.rest().await[..], [] | [Event::Ready { .. }]));
    let mut speaker = package.listen().await;
    speaker.0.send(Message::binary(vec![0; MAX_AUDIO_BYTES + 2])).await.unwrap();
    // Also while it goes on speaking.
    speaker.sound(10_000, LOUD).await;
    let (code, message) = speaker.error().await;
    assert_eq!(code, ErrorCode::BadRequest);
    assert!(message.contains("at most 64000 bytes"), "{message}");
    let mut speaker = Speaker::connect(&address).await;
    speaker.0.send(Message::text(start(&"a".repeat(MAX_START_BYTES)))).await.unwrap();
    assert_eq!(speaker.error().await.0, ErrorCode::BadRequest);
    // Also one that's too large to be read, while it's still being sent.
    let (mut sending, mut events) = Speaker::connect(&address).await.0.split();
    let huge = Message::text(start(&"a".repeat(6_000_000)));
    let sent = tokio::spawn(async move { sending.send(huge).await });
    let error = tokio::time::timeout(Duration::from_secs(4), events.next()).await;
    let Ok(Some(Ok(Message::Text(error)))) = error else {
        panic!("{error:?}");
    };
    assert!(error.contains("bad_request"), "{error}");
    sent.abort();
    // The model is looked at before the voice.
    let mut speaker = Speaker::connect(&address).await;
    speaker.ask(json!({"type": "start", "model": "nope", "voice": "AAA="})).await;
    assert_eq!(speaker.error().await.0, ErrorCode::UnknownModel);

    // Nobody who isn't known.
    let url = format!("ws://{address}{LISTEN_PATH}");
    match connect_async(url).await {
        Err(Error::Http(response)) => assert_eq!(response.status(), StatusCode::UNAUTHORIZED),
        _ => panic!("it was let in"),
    }
}

#[tokio::test]
async fn pings_and_empty_messages_keep_no_place() {
    let dir = Dir::new();
    let mut package = Package::ready(&dir, LONG).await;
    package.silent(Duration::from_millis(500));
    let mut speaker = package.listen().await;
    assert_eq!(speaker.event().await, Some(READY));
    for _ in 0..50 {
        // Once it's told the end, they may not be taken any more.
        let _ = speaker.0.send(Message::Ping(Bytes::new())).await;
        let _ = speaker.0.send(Message::binary(Bytes::new())).await;
        let next = tokio::time::timeout(Duration::from_millis(100), speaker.0.next());
        if let Ok(Some(Ok(Message::Text(error)))) = next.await {
            assert!(error.contains("no audio came"), "{error}");
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("it still waits");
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
    let (code, _) = package.call(Method::DELETE, "/api/models/nope").await;
    assert_eq!(code, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn phrases_of_callers_that_went_away_are_skipped() {
    let (log, go_on) = Log::new();
    let worker = Worker::start(LONG, log.load());
    let spec = &specs()[0];
    let recognize = |loud: f32, tenths: usize| {
        let worker = Arc::clone(&worker);
        tokio::spawn(async move { worker.recognize(spec, vec![loud; tenths * 1600]).await })
    };
    let first = recognize(WAIT, 1);
    log.wait_for("wait").await;
    let gone = recognize(PANIC, 1);
    let last = recognize(LOUD, 3);
    tokio::time::sleep(Duration::from_millis(50)).await;
    gone.abort();
    let _ = gone.await;
    go_on.send(()).unwrap();
    assert_eq!(first.await.unwrap().unwrap().0, "1");
    assert_eq!(last.await.unwrap().unwrap().0, "3");
    assert_eq!(log.lines(), ["load tiny", "wait"]);

    worker.forget(spec);
    log.wait_for("unload").await;
    let failing: Load = Box::new(|_| Err(Failure::NotReady));
    let worker = Worker::start(LONG, failing);
    assert_eq!(worker.load(spec).await, Err(Failure::NotReady));
}

#[test]
fn the_manifest_offers_recognition_only() {
    let manifest: Value = serde_json::from_str(include_str!("../../manifest.json")).unwrap();
    assert_eq!(manifest["labels"], json!({LABEL: VERSION}));
    assert!(manifest.get("permissions").is_none());
}

#[test]
fn the_catalog_is_pinned() {
    for spec in &MODELS {
        for file in [&spec.archive, &spec.single] {
            assert_eq!(file.sha256.len(), 64, "{}", spec.id);
        }
    }
}

/// How many words differ: the least that are changed, left out or added.
fn errors(expected: &[String], got: &[String]) -> usize {
    let mut row: Vec<usize> = (0..=got.len()).collect();
    for (i, word) in expected.iter().enumerate() {
        let mut next = vec![i + 1];
        for (j, other) in got.iter().enumerate() {
            let changed = row[j] + usize::from(word != other);
            next.push(changed.min(row[j + 1] + 1).min(next[j] + 1));
        }
        row = next;
    }
    row[got.len()]
}

fn words(text: &str) -> Vec<String> {
    let plain = text.to_lowercase().replace(|c: char| !c.is_alphanumeric(), " ");
    plain.split_whitespace().map(Into::into).collect()
}

/// Downloads the real model and speaks clips to it, so it isn't run by default:
/// `STT_CLIPS=<folder> cargo test --release the_real_model -- --ignored --nocapture`.
/// The folder has WAV files of 16-bit mono audio at 16 kHz and lists of them, `en.json` and
/// `hu.json`, each `[["<file>", "<what's said>"], ...]`. `STT_DATA` may name a folder that has the
/// model already, or is to keep it, and `STT_MODELS_URL` a mirror.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "downloads 465 MB and needs clips"]
async fn the_real_model_understands_clips() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let clips = PathBuf::from(std::env::var("STT_CLIPS").expect("STT_CLIPS is a folder of clips"));
    let own = Dir::new();
    let data = std::env::var("STT_DATA").map_or_else(|_| own.0.clone(), PathBuf::from);
    let url = std::env::var("STT_MODELS_URL").unwrap_or_else(|_| RELEASES.into());
    let store = Store::open(&data, &url, &MODELS).unwrap();
    let spec = &MODELS[0];
    store.download(spec);
    while matches!(store.status(spec), Status::Downloading { .. } | Status::Unpacking) {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(store.status(spec), Status::Ready);
    let state = AppState {
        worker: Worker::start(LONG, loader(Arc::clone(&store), 4)),
        detector: detector(Arc::clone(&store)),
        one_voice: crate::one_voice(Arc::clone(&store)),
        places: Arc::new(Semaphore::new(1)),
        voice_places: Arc::new(Semaphore::new(1)),
        patience: Duration::ZERO,
        silent: Duration::from_secs(SILENT_SECONDS),
        store,
    };
    let address = serve(app(state, None)).await;

    // As much as was measured of whole clips, and a little for the cutting.
    for (language, most) in [("en", 0.08), ("hu", 0.19)] {
        let list = std::fs::read(clips.join(format!("{language}.json"))).unwrap();
        let list: Vec<(String, String)> = serde_json::from_slice(&list).unwrap();
        let (mut wrong, mut all, mut phrases) = (0, 0, 0);
        let mut took = Vec::new();
        for (file, said) in &list {
            let wav = std::fs::read(clips.join(file)).unwrap();
            let data = wav.windows(4).position(|name| name == b"data").unwrap() + 8;
            let samples: Vec<f32> = wav[data..]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&sample| f32::from(i16::from_le_bytes(sample)) / 32_768.0)
                .collect();
            let mut speaker = Speaker::connect(&address).await;
            speaker.ask(json!({"type": "start", "model": spec.id})).await;
            speaker.send(&samples).await;
            speaker.ask(json!({"type": "stop"})).await;
            let events = speaker.rest().await;
            let got = texts(&events).join(" ");
            for event in &events {
                if let Event::Phrase { took: ms, .. } = event {
                    took.push(*ms);
                    phrases += 1;
                }
            }
            let said = words(said);
            wrong += errors(&said, &words(&got));
            all += said.len();
        }
        took.sort_unstable();
        let rate = wrong as f64 / all as f64;
        println!(
            "{language}: {:.1}% of {all} words wrong, {phrases} phrases of {} clips, recognized in {} ms (median) to {} ms",
            rate * 100.0,
            list.len(),
            took[took.len() / 2],
            took[took.len() - 1],
        );
        assert!(rate < most, "{language}: {rate}");
    }
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let memory = status.lines().filter(|line| line.starts_with("VmHWM") || line.starts_with("Rss"));
    println!("{}", memory.collect::<Vec<_>>().join(", "));
}
