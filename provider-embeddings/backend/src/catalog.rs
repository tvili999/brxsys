//! The models on offer: a fixed list, each pinned to a revision on Hugging Face, with its files'
//! sizes and hashes.

/// How a text's vector is made of its tokens' vectors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pooling {
    /// Their average.
    Mean,
    /// The first one, of the special token that stands for the whole text.
    Cls,
}

pub struct Spec {
    /// Callers store vectors by it. Anything here that changes the vectors (the file, the pooling,
    /// a prefix, `max_tokens`) needs another id.
    pub id: &'static str,
    pub name: &'static str,
    /// On the settings page: what it's good for.
    pub hint: &'static str,
    /// The most memory the package takes with it loaded, as measured, in bytes.
    pub memory: u64,
    pub dimensions: usize,
    /// How much of a text it reads. Memory grows with the length, so it's 512 also for bge-m3,
    /// which could read 8192.
    pub max_tokens: usize,
    pub pooling: Pooling,
    pub query_prefix: &'static str,
    pub passage_prefix: &'static str,
    /// On Hugging Face.
    pub repo: &'static str,
    pub revision: &'static str,
    pub model: File,
    pub tokenizer: File,
}

/// A file of the repo.
pub struct File {
    pub path: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

impl File {
    /// What it's called in the model's folder here.
    pub fn name(&self) -> &'static str {
        self.path.rsplit('/').next().unwrap_or(self.path)
    }
}

impl Spec {
    pub fn files(&self) -> [&File; 2] {
        [&self.tokenizer, &self.model]
    }

    pub fn download_size(&self) -> u64 {
        self.files().iter().map(|file| file.size).sum()
    }
}

const MB: u64 = 1024 * 1024;

pub static MODELS: [Spec; 3] = [
    Spec {
        id: "multilingual-e5-small-q8-mean",
        name: "multilingual-e5-small",
        hint: "Many languages, light and quick.",
        memory: 600 * MB,
        dimensions: 384,
        max_tokens: 512,
        pooling: Pooling::Mean,
        query_prefix: "query: ",
        passage_prefix: "passage: ",
        repo: "Xenova/multilingual-e5-small",
        revision: "761b726dd34fb83930e26aab4e9ac3899aa1fa78",
        model: File {
            path: "onnx/model_quantized.onnx",
            size: 118_308_185,
            sha256: "f80102d3f2a1229f387d3c81909990d8945513e347b0eab049f7de3c6f98c193",
        },
        tokenizer: File {
            path: "tokenizer.json",
            size: 17_082_730,
            sha256: "0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39",
        },
    },
    Spec {
        id: "bge-m3-q8-cls",
        name: "bge-m3",
        hint: "Many languages, finds better matches.",
        memory: 1200 * MB,
        dimensions: 1024,
        max_tokens: 512,
        pooling: Pooling::Cls,
        query_prefix: "",
        passage_prefix: "",
        repo: "Xenova/bge-m3",
        revision: "4de13258303883538bd53b696b452bf8099f0858",
        model: File {
            path: "onnx/model_quantized.onnx",
            size: 569_694_530,
            sha256: "0826f8c1ab9edf1801db86c61919d4d108e8bfc0b809ec823ad366882ff0b77d",
        },
        tokenizer: File {
            path: "tokenizer.json",
            size: 17_082_821,
            sha256: "6710678b12670bc442b99edc952c4d996ae309a7020c1fa0096dd245c2faf790",
        },
    },
    Spec {
        id: "all-minilm-l6-v2-q8-mean",
        name: "all-MiniLM-L6-v2",
        hint: "English only, the smallest.",
        memory: 100 * MB,
        dimensions: 384,
        max_tokens: 256,
        pooling: Pooling::Mean,
        query_prefix: "",
        passage_prefix: "",
        repo: "Xenova/all-MiniLM-L6-v2",
        revision: "751bff37182d3f1213fa05d7196b954e230abad9",
        model: File {
            path: "onnx/model_quantized.onnx",
            size: 22_972_370,
            sha256: "afdb6f1a0e45b715d0bb9b11772f032c399babd23bfc31fed1c170afc848bdb1",
        },
        tokenizer: File {
            path: "tokenizer.json",
            size: 711_661,
            sha256: "da0e79933b9ed51798a3ae27893d3c5fa4a201126cef75586296df9b4d2c62a0",
        },
    },
];
