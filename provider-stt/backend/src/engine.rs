//! What runs the models: sherpa-onnx, on the CPU.

use sherpa_onnx::{
    OfflineRecognizer, OfflineRecognizerConfig, OfflineTransducerModelConfig, SileroVadModelConfig,
    VadModelConfig, VoiceActivityDetector,
};

use brxsys_stt_provider_api::SAMPLE_RATE;

use crate::{
    catalog::{File, Spec},
    cutter::{Detector, MIN_SILENCE, MIN_SPEECH, WINDOW, seconds},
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
        let path = |file: &File| Some(store.file(spec, file.name).to_string_lossy().into_owned());
        let mut config = OfflineRecognizerConfig::default();
        config.feat_config.sample_rate = SAMPLE_RATE as i32;
        let model = &mut config.model_config;
        model.transducer = OfflineTransducerModelConfig {
            encoder: path(&spec.files.encoder),
            decoder: path(&spec.files.decoder),
            joiner: path(&spec.files.joiner),
        };
        model.tokens = path(&spec.files.tokens);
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
        let model = store.file(spec, spec.detector.name);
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
