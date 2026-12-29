//! Running a voice: espeak-ng makes phonemes of the text, and ONNX Runtime speech of them, on the
//! CPU.

use std::{path::Path, sync::OnceLock};

use ort::{environment::Environment, ep, inputs, session::Session, value::Tensor};

use crate::{
    espeak,
    piper::{self, Config},
};

/// What was said: 16-bit samples, one channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Speech {
    pub sample_rate: u32,
    pub samples: Vec<i16>,
}

/// A loaded voice.
pub trait Engine {
    /// Speaks the text, `speed` times as fast as usual. It asks `wanted` before each sentence, and
    /// stops when nobody waits for it any more. An error is a message for people.
    fn speak(
        &mut self,
        text: &str,
        speed: f32,
        wanted: &dyn Fn() -> bool,
    ) -> Result<Speech, String>;
}

pub struct PiperEngine {
    config: Config,
    session: Session,
}

impl PiperEngine {
    pub fn load(model: &Path, config: &Path, threads: usize) -> Result<Self, String> {
        let config = std::fs::read(config).map_err(|err| format!("couldn't read it: {err}"))?;
        let config = serde_json::from_slice(&config)
            .map_err(|err| format!("couldn't read its settings: {err}"))?;
        let session = session(model, threads).map_err(|err| format!("couldn't load it: {err}"))?;
        Ok(Self { config, session })
    }

    fn run(&mut self, ids: Vec<i64>, speed: f32, samples: &mut Vec<i16>) -> ort::Result<()> {
        let length = ids.len();
        let how = &self.config.inference;
        let scales = vec![how.noise_scale, how.length_scale / speed, how.noise_w];
        let outputs = self.session.run(inputs![
            "input" => Tensor::from_array(([1, length], ids))?,
            "input_lengths" => Tensor::from_array(([1], vec![length as i64]))?,
            "scales" => Tensor::from_array(([3], scales))?,
        ])?;
        let (_, audio) = outputs[0].try_extract_tensor::<f32>()?;
        piper::add_samples(audio, samples);
        Ok(())
    }
}

impl Engine for PiperEngine {
    fn speak(
        &mut self,
        text: &str,
        speed: f32,
        wanted: &dyn Fn() -> bool,
    ) -> Result<Speech, String> {
        let clauses = espeak::clauses(&self.config.espeak.voice, text)?;
        let mut samples = Vec::new();
        for ids in self.config.sentences(&clauses) {
            if !wanted() {
                break;
            }
            self.run(ids, speed, &mut samples)
                .map_err(|err| err.to_string())?;
        }
        Ok(Speech {
            sample_rate: self.config.audio.sample_rate,
            samples,
        })
    }
}

fn session(model: &Path, threads: usize) -> ort::Result<Session> {
    Session::builder(environment()?)?
        .with_intra_threads(threads)?
        // Its threads would otherwise keep the CPU busy for a while after each sentence.
        .with_intra_op_spinning(false)?
        // The arena keeps the most memory it ever needed until the model is unloaded.
        .with_execution_providers([ep::CPU::default().with_arena_allocator(false).build()])?
        .commit_from_file(model)
}

/// ONNX Runtime, loaded from `ORT_DYLIB_PATH` the first time it's needed.
fn environment() -> ort::Result<&'static Environment> {
    static ENVIRONMENT: OnceLock<Environment> = OnceLock::new();
    if let Some(environment) = ENVIRONMENT.get() {
        return Ok(environment);
    }
    let library = std::env::var("ORT_DYLIB_PATH").unwrap_or_else(|_| "libonnxruntime.so".into());
    let environment = ort::init_from(library)
        .map_err(|err| ort::Error::new(err.to_string()))?
        .with_telemetry(false)
        .build()?;
    Ok(ENVIRONMENT.get_or_init(|| environment))
}
