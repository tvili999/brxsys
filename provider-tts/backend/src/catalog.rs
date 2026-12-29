//! The voices on offer: a fixed list, each pinned to a revision on Hugging Face, with its files'
//! sizes and hashes. All are Piper's, and their recordings are free of restrictions, as their model
//! cards say. That isn't so for every Piper voice, so check a new one's card.

pub struct Spec {
    /// Callers choose it by this, and keep it.
    pub id: &'static str,
    pub name: &'static str,
    /// An ISO 639-1 code.
    pub language: &'static str,
    /// On the settings page: its language, and its recordings' licence.
    pub hint: &'static str,
    /// What the settings page has it say.
    pub sample: &'static str,
    /// The most memory the package takes with it loaded, as measured, in bytes.
    pub memory: u64,
    /// On Hugging Face.
    pub repo: &'static str,
    pub revision: &'static str,
    pub model: File,
    pub config: File,
}

/// A file of the repo.
pub struct File {
    pub path: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

impl File {
    /// What it's called in the voice's folder here.
    pub fn name(&self) -> &'static str {
        self.path.rsplit('/').next().unwrap_or(self.path)
    }
}

impl Spec {
    pub fn files(&self) -> [&File; 2] {
        [&self.config, &self.model]
    }

    pub fn download_size(&self) -> u64 {
        self.files().iter().map(|file| file.size).sum()
    }
}

const MB: u64 = 1024 * 1024;

const REPO: &str = "rhasspy/piper-voices";
const REVISION: &str = "6992629d6fdfcf57cbf19cae34e747a532a390f6";

const HUNGARIAN: &str =
    "Szia! Így szól a hangom, amikor felolvasok egy hosszabb, ékezetes mondatot.";
const ENGLISH: &str = "Hello! This is how my voice sounds when I read a longer sentence to you.";

pub static VOICES: [Spec; 5] = [
    Spec {
        id: "hu_HU-anna-medium",
        name: "Anna",
        language: "hu",
        hint: "Hungarian. Its recordings are CC0.",
        sample: HUNGARIAN,
        memory: 450 * MB,
        repo: REPO,
        revision: REVISION,
        model: File {
            path: "hu/hu_HU/anna/medium/hu_HU-anna-medium.onnx",
            size: 63_221_984,
            sha256: "134086669d0c0565672a4d9db812d8a8578d8dfc8f675a3f730456cf535bd1f2",
        },
        config: File {
            path: "hu/hu_HU/anna/medium/hu_HU-anna-medium.onnx.json",
            size: 6_106,
            sha256: "29471452aad97f5d6143c2fe346bf205cb0e42acdb7b6595413695d792efe5e5",
        },
    },
    Spec {
        id: "hu_HU-berta-medium",
        name: "Berta",
        language: "hu",
        hint: "Hungarian. Its recordings are CC0.",
        sample: HUNGARIAN,
        memory: 450 * MB,
        repo: REPO,
        revision: REVISION,
        model: File {
            path: "hu/hu_HU/berta/medium/hu_HU-berta-medium.onnx",
            size: 63_221_984,
            sha256: "dfab34c778ca19b3c8aa9a87dc1f542def96810419920f51330567093068478b",
        },
        config: File {
            path: "hu/hu_HU/berta/medium/hu_HU-berta-medium.onnx.json",
            size: 6_109,
            sha256: "82683edde9a71a9779660bfa5b06e277236d8c196dc75141d363a00c8aac8efa",
        },
    },
    Spec {
        id: "hu_HU-imre-medium",
        name: "Imre",
        language: "hu",
        hint: "Hungarian. Its recordings are CC0.",
        sample: HUNGARIAN,
        memory: 450 * MB,
        repo: REPO,
        revision: REVISION,
        model: File {
            path: "hu/hu_HU/imre/medium/hu_HU-imre-medium.onnx",
            size: 63_221_984,
            sha256: "bcec8e6e5404baca0fcaf2895da4d02d414d3340b9f80bd94a2112b5c67061ae",
        },
        config: File {
            path: "hu/hu_HU/imre/medium/hu_HU-imre-medium.onnx.json",
            size: 6_106,
            sha256: "76255f7f3e37ef4f8c10a3685ba1b6727647a002e902fcafa2a0e2ee233a05f1",
        },
    },
    Spec {
        id: "en_US-kristin-medium",
        name: "Kristin",
        language: "en",
        hint: "English (US). Its recordings are in the public domain.",
        sample: ENGLISH,
        memory: 450 * MB,
        repo: REPO,
        revision: REVISION,
        model: File {
            path: "en/en_US/kristin/medium/en_US-kristin-medium.onnx",
            size: 63_531_379,
            sha256: "5849957f929cbf720c258f8458692d6103fff2f0e3d3b19c8259474bb06a18d4",
        },
        config: File {
            path: "en/en_US/kristin/medium/en_US-kristin-medium.onnx.json",
            size: 4_968,
            sha256: "5681426d4aead22195de70531eeeeddb46493cfaffc5764b2ea3db73428b651c",
        },
    },
    Spec {
        id: "en_US-norman-medium",
        name: "Norman",
        language: "en",
        hint: "English (US). Its recordings are in the public domain.",
        sample: ENGLISH,
        memory: 450 * MB,
        repo: REPO,
        revision: REVISION,
        model: File {
            path: "en/en_US/norman/medium/en_US-norman-medium.onnx",
            size: 63_531_379,
            sha256: "b9739443232a80a59c7d18810dd856899bf16a7964725f5ab81ea49b1351cb71",
        },
        config: File {
            path: "en/en_US/norman/medium/en_US-norman-medium.onnx.json",
            size: 4_968,
            sha256: "6c2db7f558a4a8deb9fe822583c1c5105f6c4e834dd0f9de8ad17a888ee9fe1d",
        },
    },
];
