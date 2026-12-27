//! Cuts speech into phrases, as the model recognizes whole ones, and longer ones take longer: at
//! short pauses, which a voice activity detector finds, and in speech that has none for long, where
//! it's quietest.

use brxsys_stt_provider_api::SAMPLE_RATE;

/// How many samples the detector takes at once: 32 ms.
pub const WINDOW: usize = 512;
/// Shorter pauses don't end a phrase. The detector tells of one only after this long.
pub const MIN_SILENCE: usize = ms(500);
/// Shorter sounds aren't speech. The detector tells of longer ones only after this long.
pub const MIN_SPEECH: usize = ms(200);

/// What a phrase gets of the sound around it: the detector may miss a soft first or last sound.
pub const MARGIN: usize = ms(250);
/// The longest phrase; speech that goes on is cut somewhere in the last part of it.
const MAX_PHRASE: usize = ms(15_000);
const CUT_WITHIN: usize = ms(5_000);
/// How long it must be quiet for a good cut, in windows.
const QUIET_WINDOWS: usize = 4;

pub const fn ms(ms: usize) -> usize {
    ms * SAMPLE_RATE as usize / 1000
}

pub fn seconds(samples: usize) -> f32 {
    samples as f32 / SAMPLE_RATE as f32
}

/// A place in the audio, in samples from its start, as the API's ms.
pub fn time(sample: usize) -> u64 {
    sample as u64 * 1000 / u64::from(SAMPLE_RATE)
}

pub fn from_16_bit(sample: i16) -> f32 {
    f32::from(sample) / 32_768.0
}

pub trait Detector: Send {
    /// Whether somebody speaks, after the next [`WINDOW`] samples.
    fn hears(&mut self, window: &[f32]) -> bool;
}

/// What came of the audio, with times in ms from its start.
#[cfg_attr(test, derive(Debug, PartialEq))]
pub enum Cut {
    Started { at: u64 },
    Ended { at: u64 },
    Phrase(Phrase),
    /// Somebody else spoke, with how much like the voice that's listened to at most (see `one_voice.rs`).
    Ignored { start: u64, end: u64, score: Option<f32> },
}

#[cfg_attr(test, derive(Debug, PartialEq))]
pub struct Phrase {
    pub samples: Vec<f32>,
    pub start: u64,
    pub end: u64,
    /// The speech stopped after it.
    pub last: bool,
}

/// The audio that may still be needed. Places in it are in samples from the audio's start.
#[derive(Default)]
pub struct Sound {
    kept: Vec<f32>,
    /// How many samples came before those.
    dropped: usize,
}

impl Sound {
    pub fn push(&mut self, samples: &[f32]) {
        self.kept.extend_from_slice(samples);
    }

    /// Where it ends so far.
    pub fn end(&self) -> usize {
        self.dropped + self.kept.len()
    }

    /// What's between two places, or what's still there of it.
    pub fn between(&self, from: usize, to: usize) -> &[f32] {
        let place = |at: usize| at.clamp(self.dropped, self.end()) - self.dropped;
        &self.kept[place(from)..place(to.max(from))]
    }

    /// Puts other samples in place of the ones from there on, as far as they're still there.
    pub fn replace(&mut self, from: usize, samples: &[f32]) {
        let gone = self.dropped.saturating_sub(from).min(samples.len());
        let from = from.max(self.dropped) - self.dropped;
        for (kept, sample) in self.kept.iter_mut().skip(from).zip(&samples[gone..]) {
            *kept = *sample;
        }
    }

    /// Drops what's before a place.
    pub fn forget(&mut self, before: usize) {
        if before > self.dropped {
            self.kept.drain(..before - self.dropped);
            self.dropped = before;
        }
    }
}

/// The audio with the stretch of speech that's being said in it, which it cuts into phrases.
#[derive(Default)]
pub struct Speech {
    pub sound: Sound,
    /// Where the phrase that's being said starts.
    phrase: Option<usize>,
}

impl Speech {

    pub fn goes_on(&self) -> bool {
        self.phrase.is_some()
    }

    /// A stretch of speech starts there, or as near to it as there's still audio.
    pub fn start(&mut self, at: usize, cuts: &mut Vec<Cut>) {
        let start = at.max(self.sound.dropped);
        cuts.push(Cut::Started { at: time(start) });
        self.phrase = Some(start);
    }

    /// The stretch ended there.
    pub fn stop(&mut self, at: usize, cuts: &mut Vec<Cut>) {
        let Some(start) = self.phrase.take() else {
            return;
        };
        let end = at.max(start);
        cuts.push(Cut::Ended { at: time(end) });
        cuts.push(Cut::Phrase(self.cut(start, end, true)));
        // The next one may have started already.
        self.sound.forget(end);
    }

    /// Cuts a phrase off the stretch once it's too long, of the audio before a place.
    pub fn limit(&mut self, heard: usize, cuts: &mut Vec<Cut>) {
        if let Some(start) = self.phrase
            && heard.saturating_sub(start) >= MAX_PHRASE
        {
            let cut = self.quietest(heard - CUT_WITHIN, heard);
            cuts.push(Cut::Phrase(self.cut(start, cut, false)));
            self.phrase = Some(cut);
            self.sound.forget(cut);
        }
    }

    /// The speech between two places, with the margins where it isn't cut from more speech.
    fn cut(&self, start: usize, end: usize, last: bool) -> Phrase {
        // After a cut nothing from before it is kept.
        let from = start.saturating_sub(MARGIN);
        let to = if last { end + MARGIN } else { end };
        Phrase {
            samples: self.sound.between(from, to).to_vec(),
            start: time(start),
            end: time(end),
            last,
        }
    }

    /// The middle of the quietest moment between two places.
    fn quietest(&self, from: usize, to: usize) -> usize {
        let last = to - QUIET_WINDOWS * WINDOW;
        let loudness = |at: usize| -> f32 {
            let moment = self.sound.between(at, at + QUIET_WINDOWS * WINDOW);
            moment.iter().map(|sample| sample * sample).sum()
        };
        let quietest = (from..=last)
            .step_by(WINDOW)
            .map(|at| (at, loudness(at)))
            .min_by(|(_, a), (_, b)| a.total_cmp(b));
        quietest.map_or(from, |(at, _)| at + QUIET_WINDOWS * WINDOW / 2)
    }
}

/// Where speech started that a detector only tells of now, having had this much of the audio.
pub fn started(heard: usize) -> usize {
    heard.saturating_sub(MIN_SPEECH + WINDOW)
}

/// Everybody's speech.
pub struct Cutter {
    detector: Box<dyn Detector>,
    /// What the detector hasn't had is at its end.
    speech: Speech,
    /// How many samples the detector had, from the start.
    heard: usize,
}

impl Cutter {
    pub fn new(detector: Box<dyn Detector>) -> Self {
        Self {
            detector,
            speech: Speech::default(),
            heard: 0,
        }
    }

    /// Takes more audio, of any length.
    pub fn add(&mut self, samples: &[f32]) -> Vec<Cut> {
        let mut cuts = Vec::new();
        self.speech.sound.push(samples);
        while self.speech.sound.end() - self.heard >= WINDOW {
            self.next_window(&mut cuts);
        }
        cuts
    }

    /// Ends the phrase that's being said, as no more audio comes.
    pub fn finish(&mut self) -> Vec<Cut> {
        let mut cuts = Vec::new();
        let end = self.speech.sound.end();
        let left = end - self.heard;
        if left > 0 {
            self.speech.sound.push(&vec![0.0; WINDOW - left]);
            self.next_window(&mut cuts);
        }
        self.speech.stop(end, &mut cuts);
        cuts
    }

    fn next_window(&mut self, cuts: &mut Vec<Cut>) {
        let window = self.speech.sound.between(self.heard, self.heard + WINDOW);
        let speaks = self.detector.hears(window);
        self.heard += WINDOW;
        match (self.speech.goes_on(), speaks) {
            (false, true) => self.speech.start(started(self.heard), cuts),
            (false, false) => self.speech.sound.forget(started(self.heard).saturating_sub(MARGIN)),
            (true, false) => self.speech.stop(self.heard.saturating_sub(MIN_SILENCE), cuts),
            (true, true) => self.speech.limit(self.heard, cuts),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tells as Silero does: after enough of loud or quiet windows.
    #[derive(Default)]
    struct Loudness {
        speaks: bool,
        other: usize,
    }

    impl Detector for Loudness {
        fn hears(&mut self, window: &[f32]) -> bool {
            assert_eq!(window.len(), WINDOW);
            if window.iter().any(|sample| sample.abs() > 0.1) == self.speaks {
                self.other = 0;
            } else {
                self.other += WINDOW;
                if self.other >= if self.speaks { MIN_SILENCE } else { MIN_SPEECH } {
                    self.speaks = !self.speaks;
                    self.other = 0;
                }
            }
            self.speaks
        }
    }

    /// Audio of parts that are each so many ms long and so loud, added in pieces as they'd come.
    fn cut(parts: &[(usize, f32)]) -> Vec<Cut> {
        let audio: Vec<f32> = parts
            .iter()
            .flat_map(|&(length, loud)| vec![loud; ms(length)])
            .collect();
        let mut cutter = Cutter::new(Box::new(Loudness::default()));
        let mut cuts: Vec<Cut> = audio
            .chunks(700)
            .flat_map(|chunk| cutter.add(chunk))
            .collect();
        cuts.extend(cutter.finish());
        cuts
    }

    fn close(a: u64, b: u64) -> bool {
        a.abs_diff(b) <= 70
    }

    #[test]
    fn a_pause_ends_a_phrase() {
        let cuts = cut(&[(1000, 0.0), (1500, 0.5), (800, 0.0), (1000, 0.5), (900, 0.0)]);
        let [
            Cut::Started { at: first },
            Cut::Ended { at: pause },
            Cut::Phrase(one),
            Cut::Started { at: second },
            Cut::Ended { .. },
            Cut::Phrase(two),
        ] = &cuts[..]
        else {
            panic!("{cuts:?}");
        };
        assert!(close(*first, 1000) && close(*pause, 2500) && close(*second, 3300));
        assert_eq!((one.start, one.end, one.last), (*first, *pause, true));
        assert!(close(two.end, 4300));
        // All of the speech, and a little around it.
        for (phrase, length) in [(one, 1500), (two, 1000)] {
            let spoken = phrase.samples.iter().filter(|sample| **sample > 0.0).count();
            assert_eq!(spoken, ms(length));
            assert!(phrase.samples.len() > spoken + MARGIN);
        }
    }

    #[test]
    fn silence_and_short_sounds_are_nothing() {
        assert_eq!(cut(&[(5000, 0.0), (100, 0.5), (3000, 0.0)]), []);
        assert_eq!(cut(&[]), []);
    }

    #[test]
    fn long_speech_is_cut_where_its_quietest() {
        // A moment too short to be a pause, at 11 s.
        let cuts = cut(&[(11_000, 0.5), (150, 0.05), (8000, 0.5), (1000, 0.0)]);
        let phrases: Vec<&Phrase> = cuts
            .iter()
            .filter_map(|cut| match cut {
                Cut::Phrase(phrase) => Some(phrase),
                _ => None,
            })
            .collect();
        let [one, two] = phrases[..] else {
            panic!("{} phrases", phrases.len());
        };
        assert!(close(one.end, 11_075), "{}", one.end);
        assert_eq!((one.last, two.last), (false, true));
        assert_eq!(two.start, one.end);
        assert!(close(two.end, 19_150));
        let length = |phrase: &Phrase| phrase.samples.len();
        assert!((length(one) + length(two)).abs_diff(ms(19_150) + MARGIN) <= WINDOW);
        // The speech is one stretch.
        assert_eq!(cuts.len(), 4);

        // Without such a moment too, and what's kept stays short.
        let mut cutter = Cutter::new(Box::new(Loudness::default()));
        for _ in 0..600 {
            cutter.add(&[0.5; 1600]);
            assert!(cutter.speech.sound.kept.len() <= MAX_PHRASE + WINDOW + 1600);
        }
    }

    #[test]
    fn the_end_of_the_audio_ends_a_phrase() {
        let cuts = cut(&[(500, 0.0), (1010, 0.5)]);
        let Some(Cut::Phrase(phrase)) = cuts.last() else {
            panic!("{cuts:?}");
        };
        assert_eq!((phrase.end, phrase.last), (1510, true));
        assert_eq!(cuts.len(), 3);
    }
}
