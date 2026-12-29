//! The models on offer: a fixed list, each pinned to files of the sherpa-onnx releases by their sizes
//! and hashes. Most recognize speech; [`Kind::Voice`] lets those listen to one voice only.

pub struct Spec {
    /// Callers choose it by this, and keep it.
    pub id: &'static str,
    pub name: &'static str,
    /// On the settings page: what it's good for, and whose it is.
    pub hint: &'static str,
    /// The most memory the package takes with it loaded, as measured, in bytes.
    pub memory: u64,
    /// A `.tar.bz2` with the model's files in a folder.
    pub archive: Download,
    /// One more file, which isn't in an archive.
    pub single: Download,
    pub kind: Kind,
}

/// What a model does. The files are the ones kept of the archive.
pub enum Kind {
    /// Turns speech into text.
    Recognizer {
        /// ISO 639-1 codes.
        languages: &'static [&'static str],
        /// `single` is the voice activity detector that cuts the speech into phrases for it.
        files: Files,
    },
    /// Takes other voices out of the sound. `single` tells voices apart.
    Voice {
        /// Reads the sample of the voice to keep.
        enroll: File,
        /// Runs on the sound.
        chunk: File,
    },
}

/// A file of a release.
pub struct Download {
    /// The release's tag.
    pub release: &'static str,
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

impl Spec {
    pub fn download_size(&self) -> u64 {
        self.archive.size + self.single.size
    }

    /// The files that are kept of the archive.
    pub fn files(&self) -> Vec<&File> {
        match &self.kind {
            Kind::Recognizer { files, .. } => vec![
                &files.encoder,
                &files.encoder_weights,
                &files.decoder,
                &files.joiner,
                &files.tokens,
            ],
            Kind::Voice { enroll, chunk } => vec![enroll, chunk],
        }
    }

    pub fn is_recognizer(&self) -> bool {
        matches!(self.kind, Kind::Recognizer { .. })
    }

    /// What a ready model takes on the disk.
    pub fn unpacked_size(&self) -> u64 {
        self.files().iter().map(|file| file.size).sum::<u64>() + self.single.size
    }
}

const MB: u64 = 1024 * 1024;

pub static MODELS: [Spec; 2] = [
    Spec {
        id: "parakeet-tdt-0.6b-v3-int8",
        name: "Parakeet TDT 0.6B v3",
        hint: "25 European languages, also mixed. By NVIDIA, licensed under CC BY 4.0.",
        memory: 1200 * MB,
        archive: Download {
            release: "asr-models",
            name: "sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8.tar.bz2",
            size: 488_140_948,
            sha256: "45894326b0394a80b928be7f80dad937e94275acd0ebbd8de356c95f4d539f9d",
        },
        single: Download {
            release: "asr-models",
            name: "silero_vad.onnx",
            size: 643_854,
            sha256: "9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6",
        },
        kind: Kind::Recognizer {
            languages: &[
                "bg", "hr", "cs", "da", "nl", "en", "et", "fi", "fr", "de", "el", "hu", "it", "lv",
                "lt", "mt", "pl", "pt", "ro", "sk", "sl", "es", "sv", "ru", "uk",
            ],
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
        },
    },
    Spec {
        id: "voxlock-campplus",
        name: "One voice only",
        hint: "For listening to one person while others talk, as the voice panel can. It keeps a processor \
               core or two busy while there's sound. VoxLock by Arbaz Siddiqui and CAM++ by 3D-Speaker, \
               licensed under Apache 2.0.",
        memory: 300 * MB,
        archive: Download {
            release: "speech-enhancement-models",
            name: "sherpa-onnx-voxlock-int8.tar.bz2",
            size: 72_508_647,
            sha256: "bcb947f9e8676d3e963f6048b0088505c84f0843bfdc88cb26dde3264d81570b",
        },
        single: Download {
            // As it's spelled there.
            release: "speaker-recongition-models",
            name: "3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx",
            size: 28_281_165,
            sha256: "53cab20ba8f2eb2f6e2d89ecc18e88ef3222169b61b4419cbc13666744a4574b",
        },
        kind: Kind::Voice {
            enroll: File {
                name: "enroll.onnx",
                size: 12_476_014,
            },
            chunk: File {
                name: "chunk_int8.onnx",
                size: 66_608_910,
            },
        },
    },
];
