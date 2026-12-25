//! Running a model: ONNX Runtime on the CPU, with the model's tokenizer in front and its pooling
//! behind.

use std::{path::Path, sync::OnceLock};

use brxsys_embedding_provider_api::Kind;
use ort::{
    environment::Environment,
    ep,
    session::{Session, SessionInputValue},
    value::Tensor,
};
use tokenizers::{EncodeOptions, Override, Tokenizer, TruncationParams};

use crate::catalog::{Pooling, Spec};

/// A loaded model.
pub trait Engine {
    /// The text's normalized vector. An error is a message for people.
    fn embed(&mut self, kind: Kind, text: &str) -> Result<Vec<f32>, String>;
}

pub struct OnnxEngine {
    spec: &'static Spec,
    tokenizer: Tokenizer,
    options: EncodeOptions,
    session: Session,
}

impl OnnxEngine {
    pub fn load(
        spec: &'static Spec,
        model: &Path,
        tokenizer: &Path,
        threads: usize,
    ) -> Result<Self, String> {
        let tokenizer = tokenizers::from_file(tokenizer)
            .map_err(|err| format!("couldn't read the tokenizer: {err}"))?;
        let options = EncodeOptions::default()
            .with_padding(Override::Off)
            .with_truncation(TruncationParams::default().with_max_length(spec.max_tokens));
        let session = session(model, threads).map_err(|err| format!("couldn't load it: {err}"))?;
        Ok(Self {
            spec,
            tokenizer,
            options,
            session,
        })
    }

    fn run(&mut self, tokens: &[u32]) -> ort::Result<Result<Vec<f32>, String>> {
        let shape = [1, tokens.len()];
        let ids: Vec<i64> = tokens.iter().map(|&id| id.into()).collect();
        let mut inputs: Vec<(String, SessionInputValue)> = Vec::new();
        for input in self.session.inputs() {
            let values = match input.name() {
                "input_ids" => ids.clone(),
                // One text at a time, so there's no padding to mask.
                "attention_mask" => vec![1; ids.len()],
                "token_type_ids" => vec![0; ids.len()],
                other => return Ok(Err(format!("the model has an unknown input, {other}"))),
            };
            inputs.push((
                input.name().to_owned(),
                Tensor::from_array((shape, values))?.into(),
            ));
        }
        let outputs = self.session.run(inputs)?;
        let (shape, values) = outputs[0].try_extract_tensor::<f32>()?;
        let expected = [1, tokens.len() as i64, self.spec.dimensions as i64];
        if **shape != expected {
            return Ok(Err(format!("the model's output has the shape {shape:?}")));
        }
        Ok(pool(values, self.spec.dimensions, self.spec.pooling))
    }
}

impl Engine for OnnxEngine {
    fn embed(&mut self, kind: Kind, text: &str) -> Result<Vec<f32>, String> {
        let prefix = match kind {
            Kind::Query => self.spec.query_prefix,
            Kind::Passage => self.spec.passage_prefix,
        };
        let encodings = self
            .tokenizer
            .encode(format!("{prefix}{text}").as_str(), &self.options)
            .wait()
            .map_err(|err| format!("couldn't split the text into tokens: {err}"))?;
        let tokens = encodings.first().ok_or("the text has no tokens")?.ids();
        self.run(tokens).map_err(|err| err.to_string())?
    }
}

fn session(model: &Path, threads: usize) -> ort::Result<Session> {
    Session::builder(environment()?)?
        .with_intra_threads(threads)?
        // Its threads would otherwise keep the CPU busy for a while after each text.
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

/// One normalized vector from the tokens' vectors, which follow each other in `values`.
fn pool(values: &[f32], dimensions: usize, pooling: Pooling) -> Result<Vec<f32>, String> {
    let mut vector = values[..dimensions].to_vec();
    if pooling == Pooling::Mean {
        for token in values[dimensions..].chunks_exact(dimensions) {
            for (sum, value) in vector.iter_mut().zip(token) {
                *sum += value;
            }
        }
    }
    // Its length doesn't matter before this, so the sum does for the average.
    let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
    if !norm.is_finite() || norm == 0.0 {
        return Err("the model's answer isn't a vector".into());
    }
    vector.iter_mut().for_each(|value| *value /= norm);
    Ok(vector)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pools_and_normalizes() {
        let tokens = [3.0, 0.0, 0.0, 4.0];
        assert_eq!(pool(&tokens, 2, Pooling::Cls).unwrap(), [1.0, 0.0]);
        assert_eq!(pool(&tokens, 2, Pooling::Mean).unwrap(), [0.6, 0.8]);
        assert!(pool(&[0.0, 0.0], 2, Pooling::Cls).is_err());
        assert!(pool(&[f32::NAN, 1.0], 2, Pooling::Cls).is_err());
    }
}
