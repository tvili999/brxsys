//! The models on offer: a fixed list, each pinned to files of the sherpa-onnx releases by their sizes
//! and hashes.

pub struct Spec {
    /// Callers choose it by this, and keep it.
    pub id: &'static str,
    pub name: &'static str,
    /// On the settings page: what it's good for, and whose it is.
    pub hint: &'static str,
    /// The most memory the package takes with it loaded, as measured, in bytes.
    pub memory: u64,
    /// ISO 639-1 codes.
    pub languages: &'static [&'static str],
    /// A `.tar.bz2` with the model's files in a folder.
    pub archive: Download,
    /// What's kept of the archive, with the files' sizes.
    pub files: Files,
    /// The voice activity detector that cuts the speech into phrases for it.
    pub detector: Download,
}

/// A file of the release.
pub struct Download {
    pub name: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

/// The files of a transducer model.
pub struct Files {
    pub encoder: File,
    /// Beside the encoder, which finds it by its name.
    pub encoder_weights: File,
    pub decoder: File,
    pub joiner: File,
    pub tokens: File,
}

pub struct File {
    pub name: &'static str,
    pub size: u64,
}

impl Files {
    pub fn all(&self) -> [&File; 5] {
        [
            &self.encoder,
            &self.encoder_weights,
            &self.decoder,
            &self.joiner,
            &self.tokens,
        ]
    }
}

impl Spec {
    pub fn download_size(&self) -> u64 {
        self.archive.size + self.detector.size
    }

    /// What a ready model takes on the disk.
    pub fn unpacked_size(&self) -> u64 {
        let files = self.files.all();
        files.iter().map(|file| file.size).sum::<u64>() + self.detector.size
    }
}

const MB: u64 = 1024 * 1024;

pub static MODELS: [Spec; 1] = [Spec {
    id: "parakeet-tdt-0.6b-v3-int8",
    name: "Parakeet TDT 0.6B v3",
    hint: "25 European languages, also mixed. By NVIDIA, licensed under CC BY 4.0.",
    memory: 1200 * MB,
    languages: &[
        "bg", "hr", "cs", "da", "nl", "en", "et", "fi", "fr", "de", "el", "hu", "it", "lv", "lt",
        "mt", "pl", "pt", "ro", "sk", "sl", "es", "sv", "ru", "uk",
    ],
    archive: Download {
        name: "sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8.tar.bz2",
        size: 488_140_948,
        sha256: "45894326b0394a80b928be7f80dad937e94275acd0ebbd8de356c95f4d539f9d",
    },
    files: Files {
        encoder: File {
            name: "encoder.int8.onnx",
            size: 42_455_691,
        },
        encoder_weights: File {
            name: "encoder.int8.weights",
            size: 610_897_920,
        },
        decoder: File {
            name: "decoder.int8.onnx",
            size: 11_845_274,
        },
        joiner: File {
            name: "joiner.int8.onnx",
            size: 6_355_277,
        },
        tokens: File {
            name: "tokens.txt",
            size: 93_939,
        },
    },
    detector: Download {
        name: "silero_vad.onnx",
        size: 643_854,
        sha256: "9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6",
    },
}];
