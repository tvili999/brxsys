//! What runs the models: sherpa-onnx, on the CPU.

use std::{
    fs::File as OpenFile,
    io::{self, Write},
    os::fd::{AsRawFd, FromRawFd},
};

use sherpa_onnx::{
    OfflineRecognizer, OfflineRecognizerConfig, OfflineSpeechDenoiserModelConfig,
    OfflineSpeechDenoiserVoxLockModelConfig, OfflineTransducerModelConfig, OnlineSpeechDenoiser,
    OnlineSpeechDenoiserConfig, SileroVadModelConfig, SpeakerEmbeddingExtractor,
    SpeakerEmbeddingExtractorConfig, VadModelConfig, VoiceActivityDetector,
};

use brxsys_stt_provider_api::SAMPLE_RATE;

use crate::{
    catalog::{File, Kind, Spec},
    cutter::{Detector, MIN_SILENCE, MIN_SPEECH, WINDOW, seconds},
    one_voice::{Isolator, Matcher},
    store::Store,
};

/// A loaded model.
pub trait Engine {
    /// The text of a phrase, empty when nothing was understood. An error is a message for people.
    fn recognize(&mut self, samples: &[f32]) -> Result<String, String>;
}

pub struct Transducer(OfflineRecognizer);

impl Transducer {
    pub fn load(store: &Store, spec: &'static Spec, threads: usize) -> Result<Self, String> {
        let Kind::Recognizer { files, .. } = &spec.kind else {
            return Err("it doesn't recognize speech".into());
        };
        let path = |file: &File| Some(store.file(spec, file.name).to_string_lossy().into_owned());
        let mut config = OfflineRecognizerConfig::default();
        config.feat_config.sample_rate = SAMPLE_RATE as i32;
        let model = &mut config.model_config;
        model.transducer = OfflineTransducerModelConfig {
            encoder: path(&files.encoder),
            decoder: path(&files.decoder),
            joiner: path(&files.joiner),
        };
        model.tokens = path(&files.tokens);
        model.model_type = Some("nemo_transducer".into());
        model.num_threads = threads as i32;
        model.debug = false;
        OfflineRecognizer::create(&config)
            .map(Self)
            .ok_or_else(|| "sherpa-onnx refused its files".into())
    }
}

impl Engine for Transducer {
    fn recognize(&mut self, samples: &[f32]) -> Result<String, String> {
        let stream = self.0.create_stream();
        stream.accept_waveform(SAMPLE_RATE as i32, samples);
        self.0.decode(&stream);
        let result = stream.get_result().ok_or("sherpa-onnx gave no result")?;
        Ok(result.text.trim().to_owned())
    }
}

/// Silero's voice activity detector. It also collects what was said, which the cutter does instead.
///
/// It misses quiet voices, so it gets the sound louder: as if the loudest of the last moments were as
/// loud as [`LOUD`].
pub struct Silero {
    detector: VoiceActivityDetector,
    /// How loud the loudest was, less with time.
    loudest: f32,
}

const LOUD: f32 = 0.5;
/// Quieter sound isn't made any louder than this would be.
const QUIETEST: f32 = 0.005;
/// How much is left of the loudest after each window: half of it after half a second. Much slower, and
/// a cough or a slammed door would hide the quiet speech of the next seconds.
const FADING: f32 = 0.957;

impl Silero {
    pub fn load(store: &Store, spec: &'static Spec) -> Result<Self, String> {
        let model = store.file(spec, spec.single.name);
        let config = VadModelConfig {
            silero_vad: SileroVadModelConfig {
                model: Some(model.to_string_lossy().into_owned()),
                threshold: 0.5,
                min_silence_duration: seconds(MIN_SILENCE),
                min_speech_duration: seconds(MIN_SPEECH),
                window_size: WINDOW as i32,
                // Long speech is cut by the cutter. Not much more, as it keeps the samples until a
                // pause; and not without an end, as their number must fit in an i32: else it takes all
                // speech for too long, and hardly listens to the settings above.
                max_speech_duration: 600.0,
            },
            sample_rate: SAMPLE_RATE as i32,
            num_threads: 1,
            ..VadModelConfig::default()
        };
        VoiceActivityDetector::create(&config, 60.0)
            .map(|detector| Self {
                detector,
                loudest: QUIETEST,
            })
            .ok_or_else(|| "sherpa-onnx refused the voice detector".into())
    }
}

impl Detector for Silero {
    fn hears(&mut self, window: &[f32]) -> bool {
        let loudest = window.iter().fold(0.0, |max: f32, sample| max.max(sample.abs()));
        self.loudest = loudest.max(self.loudest * FADING).max(QUIETEST);
        let gain = LOUD / self.loudest;
        let louder: Vec<f32> = window.iter().map(|sample| sample * gain).collect();
        self.detector.accept_waveform(&louder);
        self.detector.clear();
        self.detector.detected()
    }
}

/// VoxLock, which keeps the voice of a sample. Its output lags some 24 ms behind.
pub struct VoxLock(OnlineSpeechDenoiser);

impl VoxLock {
    /// On more threads it isn't faster.
    const THREADS: i32 = 2;

    pub fn load(store: &Store, spec: &'static Spec, voice: &[i16]) -> Result<Self, String> {
        let Kind::Voice { enroll, chunk } = &spec.kind else {
            return Err("it doesn't keep to a voice".into());
        };
        let path = |file: &File| Some(store.file(spec, file.name).to_string_lossy().into_owned());
        // It takes the sample only as a file, which it reads while it's made: one in memory, so the voice
        // never gets on the disk.
        let sample = in_memory(&wav(voice)).map_err(|err| format!("no memory for the voice: {err}"))?;
        let config = OnlineSpeechDenoiserConfig {
            model: OfflineSpeechDenoiserModelConfig {
                voxlock: OfflineSpeechDenoiserVoxLockModelConfig {
                    enroll_model: path(enroll),
                    chunk_model: path(chunk),
                    voice_sample: Some(format!("/proc/self/fd/{}", sample.as_raw_fd())),
                },
                num_threads: Self::THREADS,
                debug: false,
                ..OfflineSpeechDenoiserModelConfig::default()
            },
        };
        OnlineSpeechDenoiser::create(&config)
            .filter(|denoiser| denoiser.sample_rate() == SAMPLE_RATE as i32)
            .map(Self)
            .ok_or_else(|| "sherpa-onnx refused its files".into())
    }
}

impl Isolator for VoxLock {
    fn clean(&mut self, samples: &[f32]) -> Vec<f32> {
        self.0.run(samples, SAMPLE_RATE as i32).samples
    }

    fn finish(&mut self) -> Vec<f32> {
        self.0.flush().samples
    }
}

/// A file that's only in memory, and gone once it's closed.
fn in_memory(bytes: &[u8]) -> io::Result<OpenFile> {
    // SAFETY: the name is a C string, and the descriptor is nobody else's.
    let mut file = unsafe {
        let fd = libc::memfd_create(c"voice".as_ptr(), libc::MFD_CLOEXEC);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        OpenFile::from_raw_fd(fd)
    };
    file.write_all(bytes)?;
    Ok(file)
}

fn wav(samples: &[i16]) -> Vec<u8> {
    let size = samples.len() as u32 * 2;
    let mut wav = Vec::with_capacity(44 + size as usize);
    wav.extend(b"RIFF");
    wav.extend((36 + size).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    // Whole samples, one channel.
    wav.extend([1, 0, 1, 0]);
    wav.extend(SAMPLE_RATE.to_le_bytes());
    wav.extend((SAMPLE_RATE * 2).to_le_bytes());
    wav.extend([2, 0, 16, 0]);
    wav.extend(b"data");
    wav.extend(size.to_le_bytes());
    wav.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
    wav
}

/// Tells voices apart by what a model makes of them.
pub struct Speaker {
    extractor: SpeakerEmbeddingExtractor,
    /// What it made of the sample, of length 1.
    voice: Vec<f32>,
}

impl Speaker {
    pub fn load(store: &Store, spec: &'static Spec, voice: &[f32]) -> Result<Self, String> {
        let config = SpeakerEmbeddingExtractorConfig {
            model: Some(store.file(spec, spec.single.name).to_string_lossy().into_owned()),
            num_threads: 1,
            ..SpeakerEmbeddingExtractorConfig::default()
        };
        let extractor = SpeakerEmbeddingExtractor::create(&config)
            .ok_or("sherpa-onnx refused the model that compares voices")?;
        let mut speaker = Self {
            extractor,
            voice: Vec::new(),
        };
        speaker.voice = speaker.describe(voice)?.ok_or("the voice is too short")?;
        Ok(speaker)
    }

    /// Nothing when it's too short.
    fn describe(&self, samples: &[f32]) -> Result<Option<Vec<f32>>, String> {
        let stream = self.extractor.create_stream().ok_or("sherpa-onnx took no sound")?;
        stream.accept_waveform(SAMPLE_RATE as i32, samples);
        stream.input_finished();
        if !self.extractor.is_ready(&stream) {
            return Ok(None);
        }
        let mut described = self.extractor.compute(&stream).ok_or("sherpa-onnx gave no result")?;
        let length = described.iter().map(|value| value * value).sum::<f32>().sqrt();
        described.iter_mut().for_each(|value| *value /= length.max(f32::EPSILON));
        Ok(Some(described))
    }
}

impl Matcher for Speaker {
    fn score(&mut self, samples: &[f32]) -> Result<f32, String> {
        let Some(described) = self.describe(samples)? else {
            return Ok(0.0);
        };
        Ok(described.iter().zip(&self.voice).map(|(a, b)| a * b).sum())
    }
}
