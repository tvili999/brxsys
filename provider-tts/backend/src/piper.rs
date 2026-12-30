//! From a text's phonemes to what a Piper voice takes, and from its answer to samples.
//!
//! Ported from Piper 1.9.2 (<https://github.com/OHF-Voice/piper1-gpl>: `voice.py`, `config.py`,
//! `phonemize_espeak.py` and `phoneme_ids.py`), by the Home Assistant Authors and licensed under
//! GPL-3.0-or-later, whose text is in `LICENSE.piper`. Only what the voices in the catalog need is
//! here, and `[[phonemes]]` in a text aren't followed.

use std::collections::HashMap;

use serde::Deserialize;
use unicode_normalization::UnicodeNormalization;

use crate::espeak::Clause;

/// Between the others.
const PAD: &str = "_";
const START: &str = "^";
const END: &str = "$";

/// The most characters of phonemes spoken in one go, some 12 seconds. The memory it takes grows with
/// them: a text of the longest kind would need gigabytes. Piper itself has no limit.
const LONGEST: usize = 200;

/// A voice's `.onnx.json`.
#[derive(Deserialize, Debug)]
pub struct Config {
    pub audio: Audio,
    pub espeak: Voice,
    pub inference: Inference,
    /// The ids of each phoneme, which is mostly one character.
    pub phoneme_id_map: HashMap<String, Vec<i64>>,
    /// Vowels that make one phoneme when they follow each other, e.g. `a` and `ɪ`. Voices that need
    /// Piper 1.5 have them.
    #[serde(default)]
    pub vowel_clusters: Vec<Vec<String>>,
}

#[derive(Deserialize, Debug)]
pub struct Audio {
    pub sample_rate: u32,
}

#[derive(Deserialize, Debug)]
pub struct Voice {
    pub voice: String,
}

#[derive(Deserialize, Debug)]
pub struct Inference {
    pub noise_scale: f32,
    pub length_scale: f32,
    pub noise_w: f32,
}

impl Config {
    /// The phonemes of each sentence, as ids. A very long sentence comes in pieces.
    pub fn sentences(&self, clauses: &[Clause]) -> Vec<Vec<i64>> {
        let mut sentences = Vec::new();
        let mut sentence = String::new();
        for clause in clauses {
            sentence.push_str(&without_language_switches(&clause.phonemes));
            sentence.push_str(clause.mark);
            if clause.ends_sentence {
                sentences.push(std::mem::take(&mut sentence));
            } else {
                sentence.push(' ');
            }
        }
        sentences.push(sentence);
        sentences
            .iter()
            .flat_map(|sentence| pieces(sentence))
            .map(|sentence| self.ids(sentence))
            .collect()
    }

    fn ids(&self, sentence: &str) -> Vec<i64> {
        // Accents are phonemes of their own.
        let characters = sentence.nfd().map(String::from).collect();
        let phonemes = self.merge_vowels(characters);
        let ids = |phoneme: &str| {
            self.phoneme_id_map
                .get(phoneme)
                .into_iter()
                .flatten()
                .copied()
        };
        let mut all: Vec<i64> = ids(START).chain(ids(PAD)).collect();
        for phoneme in &phonemes {
            // One it never learned is left out.
            if self.phoneme_id_map.contains_key(phoneme) {
                all.extend(ids(phoneme).chain(ids(PAD)));
            }
        }
        all.extend(ids(END));
        all
    }

    /// Makes one of the vowels of each cluster, the longest first.
    fn merge_vowels(&self, phonemes: Vec<String>) -> Vec<String> {
        let mut merged = Vec::with_capacity(phonemes.len());
        let mut rest = &phonemes[..];
        while !rest.is_empty() {
            let length = self
                .vowel_clusters
                .iter()
                .filter(|cluster| rest.starts_with(cluster))
                .map(Vec::len)
                .max()
                .unwrap_or(1)
                .max(1);
            merged.push(rest[..length].concat());
            rest = &rest[length..];
        }
        merged
    }
}

/// A sentence in pieces of at most [`LONGEST`] characters: cut after a punctuation mark, or else
/// between words.
fn pieces(sentence: &str) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut rest = sentence;
    while let Some((end, _)) = rest.char_indices().nth(LONGEST) {
        let start = &rest[..end];
        let cut = start
            .rfind([',', ':', ';'])
            .map(|mark| mark + 1)
            // Not a tiny piece, for a mark near the start.
            .filter(|&cut| cut > end / 3)
            .or_else(|| start.rfind(' ').filter(|&space| space > 0))
            .unwrap_or(end);
        pieces.push(&rest[..cut]);
        rest = rest[cut..].trim_start();
    }
    if !rest.is_empty() {
        pieces.push(rest);
    }
    pieces
}

/// espeak-ng puts `(en)` and the like around words it reads in another language.
fn without_language_switches(phonemes: &str) -> String {
    let mut kept = String::with_capacity(phonemes.len());
    let mut rest = phonemes;
    while let Some(start) = rest.find('(') {
        let Some(length) = rest[start..].find(')') else {
            break;
        };
        kept.push_str(&rest[..start]);
        rest = &rest[start + length + 1..];
    }
    kept.push_str(rest);
    kept
}

/// Adds a sentence as 16-bit samples, as loud as they can be.
pub fn add_samples(audio: &[f32], samples: &mut Vec<i16>) {
    let loudest = audio
        .iter()
        .fold(0.0, |max: f32, sample| max.max(sample.abs()));
    let gain = if loudest < 1e-8 {
        0.0
    } else {
        f32::from(i16::MAX) / loudest
    };
    samples.extend(audio.iter().map(|sample| (sample * gain) as i16));
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn config() -> Config {
        serde_json::from_value(json!({
            "audio": {"sample_rate": 22050},
            "espeak": {"voice": "hu"},
            "inference": {"noise_scale": 0.5, "length_scale": 1, "noise_w": 0.333},
            "phoneme_id_map": {
                "_": [0], "^": [1], "$": [2], " ": [3], ",": [4], ".": [5], "a": [6], "ɪ": [7],
                "aɪ": [8], "n": [9], "\u{303}": [10], "?": [11], "ts": [12, 13]
            },
            "vowel_clusters": [["a", "ɪ"], ["t", "s"]]
        }))
        .unwrap()
    }

    fn clause(phonemes: &str, mark: &'static str) -> Clause {
        Clause {
            phonemes: phonemes.into(),
            mark,
            ends_sentence: mark != "," && !mark.is_empty(),
        }
    }

    #[test]
    fn makes_ids_of_sentences() {
        let config = config();
        let ids = |clauses: &[Clause]| config.sentences(clauses);
        assert_eq!(
            ids(&[clause("a", ","), clause("n", "."), clause("ɪ", "?")]),
            [
                vec![1, 0, 6, 0, 4, 0, 3, 0, 9, 0, 5, 0, 2],
                vec![1, 0, 7, 0, 11, 0, 2]
            ]
        );
        // One without an end, a vowel cluster, and a phoneme with two ids.
        assert_eq!(
            ids(&[clause("aɪa ts", "")]),
            [[1, 0, 8, 0, 6, 0, 3, 0, 12, 13, 0, 3, 0, 2]]
        );
        // An accent is a phoneme of its own, and an unknown one is left out.
        assert_eq!(ids(&[clause("ñx", ".")]), [[1, 0, 9, 0, 10, 0, 5, 0, 2]]);
        assert_eq!(ids(&[clause("(en)a(hu)n", ".")]), ids(&[clause("an", ".")]));
        assert!(ids(&[]).is_empty());
    }

    #[test]
    fn cuts_long_sentences() {
        assert_eq!(pieces("a b."), ["a b."]);
        assert!(pieces("").is_empty());
        let words = "ɟaː ".repeat(120);
        let cut = pieces(&words);
        assert_eq!(cut.concat().replace(' ', ""), words.replace(' ', ""));
        assert!(cut.iter().all(|piece| piece.chars().count() <= LONGEST));
        assert!(cut[0].ends_with("ɟaː"));
        // After a mark, unless that's too early.
        let marked = format!("{}, {}", "a ".repeat(60), "b ".repeat(90));
        assert!(pieces(&marked)[0].ends_with("a ,"));
        let marked = format!("a, {}", "b ".repeat(150));
        assert!(pieces(&marked)[0].len() > 190);
        // One endless word.
        assert_eq!(pieces(&"ø".repeat(2 * LONGEST + 1)).len(), 3);
    }

    #[test]
    fn leaves_an_open_bracket_alone() {
        assert_eq!(without_language_switches("a(b"), "a(b");
        assert_eq!(without_language_switches("(en)a(hu)"), "a");
    }

    #[test]
    fn makes_samples_as_loud_as_they_can_be() {
        let mut samples = vec![7];
        add_samples(&[0.0, 0.25, -0.5], &mut samples);
        assert_eq!(samples, [7, 0, 16383, -32767]);
        add_samples(&[0.0, 0.0], &mut samples);
        assert_eq!(samples[4..], [0, 0]);
    }
}
