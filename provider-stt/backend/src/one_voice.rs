//! Cuts what one voice says into phrases, while others may talk too, without a pause even: a model that
//! was given a sample of the voice takes the others out of the sound, and another one compares what's
//! left with the sample, a window at a time. Where enough of those match, it's the voice.
//!
//! What the others say makes nothing but [`Cut::Ignored`].

use crate::cutter::{Cut, Detector, MARGIN, MIN_SILENCE, Sound, Speech, WINDOW, ms, started, time};

/// What's compared with the sample at once. Shorter ones are told apart much worse.
const COMPARED: usize = ms(1500);
/// How far the compared windows are apart.
const STEP: usize = ms(250);

// How much a window must be like the sample. As measured with people reading, it's at most 0.41 for
// somebody else, and at least 0.4 for nearly all windows of the same one.
/// A window like this starts a stretch,
const SURE: f32 = 0.5;
/// or two in a row like this.
const LIKELY: f32 = 0.4;
/// While it goes on, and right before, less does.
const STILL: f32 = 0.25;
/// Speech that's over before it could start a stretch is compared as a whole.
const WHOLE_LONG: f32 = 0.45;
/// Less than [`COMPARED`] is less like the sample, whoever says it,
const WHOLE: f32 = 0.36;
/// a word or two even less,
const SHORT: usize = ms(800);
const WHOLE_SHORT: f32 = 0.25;
/// and are let through more easily where they're expected.
const WHOLE_EXPECTED: f32 = 0.2;
/// For at most this long at once.
const LONGEST_EXPECTED: usize = ms(60_000);
/// Longer speech could have started a stretch.
const LONGEST_WHOLE: usize = ms(6000);
/// What's compared with it of the sound around it.
const EDGE: usize = ms(100);
/// The isolator takes out the voice itself at times, so speech that's taken for the others' is compared as it
/// came, too. For whole sentences that tells best: 96% of the voice's are more alike than this, and none of
/// the others'.
const WHOLE_RAW: f32 = 0.6;
/// Speech this short right before the voice is its own, unless it goes on from more.
const FIRST_SOUNDS: usize = ms(1000);
/// Cleaned sound this much quieter than it was is what's left of the others.
const LEFT_OVER: f32 = 0.08;

/// How much of the first window that matches is surely the others'.
const LEAD: usize = ms(500);
/// How long nothing may match before the stretch is over.
const GAP: usize = ms(600);
/// How many windows before the ones that started a stretch may belong to it.
const BACK: usize = 10;
/// How much of the sound all that may need.
const KEPT: usize = LONGEST_WHOLE + UNDECIDED + 2 * MARGIN;
const _: () = assert!(KEPT >= COMPARED + BACK * STEP + MARGIN && TELL < LONGEST_WHOLE);

/// How much sound is cleaned at once: with less it takes much more work, and with more it's told late.
const CLEANED: usize = 4 * WINDOW;
/// Once nobody spoke for this long, the sound isn't cleaned: that takes most of the work.
const AWAKE: usize = ms(1000);
/// What's cleaned of the sound before speech, which is noticed late.
const BEFORE: usize = ms(500);

/// The others' speech is told of this often while it goes on,
const TELL: usize = ms(5000);
/// except the last part, which may still turn out to be the voice's.
const UNDECIDED: usize = ms(2500);
/// Less than this right before or after what the voice said is most likely its own.
const LEAST: usize = ms(700);

/// Takes the other voices out of the sound.
pub trait Isolator: Send {
    /// The cleaned sound. It may lag behind a little: what's missing comes with the next ones.
    fn clean(&mut self, samples: &[f32]) -> Vec<f32>;
    /// The rest of it, as no more comes.
    fn finish(&mut self) -> Vec<f32>;
}

/// Compares sound with the sample.
pub trait Matcher: Send {
    /// How much it's like the sample's voice: 1 is the same, and about 0 another. An error is a message
    /// for people.
    fn score(&mut self, samples: &[f32]) -> Result<f32, String>;
}

/// What it takes to listen to one voice.
pub struct Parts {
    /// For the sound as it comes.
    pub anybody: Box<dyn Detector>,
    /// For the cleaned one.
    pub cleaned: Box<dyn Detector>,
    pub isolator: Box<dyn Isolator>,
    pub matcher: Box<dyn Matcher>,
}

/// All places are in samples from the start of the audio.
pub struct OneVoice {
    parts: Parts,
    /// The sound as it came.
    raw: Sound,
    /// Until where the first detector had it, and what it says.
    heard: usize,
    anybody: bool,
    /// Until where it heard somebody.
    last_heard: usize,
    /// Until where the isolator had it, or it was left out.
    given: usize,
    /// How much of what the isolator gives next had its place taken by silence.
    skip: usize,

    /// The cleaned sound, with what the voice says in it.
    speech: Speech,
    /// Until where the second detector had it, and what it says.
    listened: usize,
    speaks: bool,
    /// Until where it heard something.
    last_spoken: usize,
    /// Where that started, while none of it was the voice's.
    since: Option<usize>,
    /// The last windows in a row that may be the voice: their ends, and how much they're like it.
    alike: Vec<(usize, f32)>,
    /// The end of the last one in the stretch.
    matched: usize,
    /// The end of the last stretch.
    closed: usize,
    /// Until where a short answer is likely.
    expected: usize,
    others: Others,
}

/// The speech that isn't the voice's, or not known to be yet.
#[derive(Default)]
struct Others {
    since: Option<usize>,
    /// It comes right after something that was told already.
    more: bool,
    /// The most any of it was like the voice.
    score: Option<f32>,
}

impl Others {
    fn start(&mut self, at: usize, more: bool) {
        *self = Self {
            since: Some(at),
            more,
            score: None,
        };
    }

    fn compared(&mut self, score: f32) {
        self.score = Some(self.score.map_or(score, |most| most.max(score)));
    }
}

impl OneVoice {
    pub fn new(parts: Parts) -> Self {
        Self {
            parts,
            raw: Sound::default(),
            heard: 0,
            anybody: false,
            last_heard: 0,
            given: 0,
            skip: 0,
            speech: Speech::default(),
            listened: 0,
            speaks: false,
            last_spoken: 0,
            since: None,
            alike: Vec::new(),
            matched: 0,
            closed: 0,
            expected: 0,
            others: Others::default(),
        }
    }

    /// A short answer is likely in the next so many ms.
    pub fn expect(&mut self, within: u32) {
        self.expected = self.raw.end() + ms(within as usize).min(LONGEST_EXPECTED);
    }

    /// Takes more audio, of any length.
    pub fn add(&mut self, samples: &[f32]) -> Result<Vec<Cut>, String> {
        let mut cuts = Vec::new();
        self.raw.push(samples);
        while self.raw.end() - self.heard >= WINDOW {
            self.next_window(&mut cuts)?;
        }
        Ok(cuts)
    }

    /// Ends what's being said, as no more audio comes.
    pub fn finish(&mut self) -> Result<Vec<Cut>, String> {
        let end = self.raw.end();
        let mut cuts = self.add(&vec![0.0; (self.heard + WINDOW - end) % WINDOW])?;
        self.clean();
        let rest = self.parts.isolator.finish();
        self.take(&rest);
        let missing = self.given - self.speech.sound.end();
        self.speech.sound.push(&vec![0.0; missing]);
        self.listen(&mut cuts)?;
        if self.speaks || self.speech.goes_on() {
            self.pause(end, &mut cuts)?;
        }
        self.end_others(end, 0, &mut cuts)?;
        Ok(cuts)
    }

    fn next_window(&mut self, cuts: &mut Vec<Cut>) -> Result<(), String> {
        let window = self.raw.between(self.heard, self.heard + WINDOW);
        let anybody = self.parts.anybody.hears(window);
        self.heard += WINDOW;
        if anybody {
            self.last_heard = self.heard;
            if !self.anybody && self.others.since.is_none() && !self.speech.goes_on() {
                self.others.start(started(self.heard).max(self.closed), false);
            }
        }
        self.anybody = anybody;

        let asleep = self.heard - self.last_heard >= AWAKE && !self.speaks && !self.speech.goes_on();
        if asleep {
            self.leave_out(self.heard.saturating_sub(BEFORE));
        } else if self.heard - self.given >= CLEANED {
            self.clean();
        }
        self.listen(cuts)?;

        let undecided = self.speaks || self.speech.goes_on();
        if let Some(since) = self.others.since {
            let known = self.heard.saturating_sub(UNDECIDED);
            if !anybody && !undecided {
                let end = (self.last_heard + WINDOW).saturating_sub(MIN_SILENCE);
                if self.is_missed(since, end)? {
                    self.open(since, cuts)?;
                    self.close(end, cuts);
                } else {
                    self.end_others(end, 0, cuts)?;
                }
            } else if known >= since + TELL {
                if self.is_missed(since, known)? {
                    self.open(since, cuts)?;
                    self.matched = known;
                } else {
                    self.end_others(known, 0, cuts)?;
                    self.others.start(known, true);
                }
            }
        }
        self.raw.forget(self.given.min(self.listened.saturating_sub(KEPT)));
        Ok(())
    }

    /// Has all the sound cleaned that the first detector had.
    fn clean(&mut self) {
        let sound = self.raw.between(self.given, self.heard);
        let cleaned = self.parts.isolator.clean(sound);
        self.given = self.heard;
        self.take(&cleaned);
    }

    fn take(&mut self, cleaned: &[f32]) {
        let skipped = self.skip.min(cleaned.len());
        self.skip -= skipped;
        // Its end may be filled up to a whole frame.
        let missing = self.given - self.speech.sound.end();
        let cleaned = &cleaned[skipped..];
        self.speech.sound.push(&cleaned[..cleaned.len().min(missing)]);
    }

    /// Has silence in place of the sound up to there.
    fn leave_out(&mut self, to: usize) {
        if to > self.given {
            // The isolator still gives the end of what it had.
            self.skip += self.given - self.speech.sound.end();
            self.given = to;
            let missing = to - self.speech.sound.end();
            self.speech.sound.push(&vec![0.0; missing]);
        }
    }

    /// Looks for the voice in the sound that was cleaned.
    fn listen(&mut self, cuts: &mut Vec<Cut>) -> Result<(), String> {
        while self.speech.sound.end() - self.listened >= WINDOW {
            let window = self.speech.sound.between(self.listened, self.listened + WINDOW);
            let speaks = self.parts.cleaned.hears(window);
            let spoke = std::mem::replace(&mut self.speaks, speaks);
            let step = self.listened / STEP;
            self.listened += WINDOW;
            if speaks {
                self.last_spoken = self.listened;
                if !spoke && !self.speech.goes_on() {
                    self.since = Some(started(self.listened).max(self.closed));
                }
            }
            if self.listened / STEP > step {
                self.compare(self.listened / STEP * STEP, cuts)?;
            }
            if spoke && !speaks {
                self.pause(self.listened.saturating_sub(MIN_SILENCE), cuts)?;
            }
            // Not too near to the end, which is still to be compared.
            self.speech.limit(self.listened.saturating_sub(COMPARED), cuts);
            if !self.speech.goes_on() {
                self.speech.sound.forget(self.listened.saturating_sub(KEPT));
            }
        }
        Ok(())
    }

    /// Compares the window that ends there.
    fn compare(&mut self, end: usize, cuts: &mut Vec<Cut>) -> Result<(), String> {
        let goes_on = self.speech.goes_on();
        // One with something of the last stretch in it would match for that.
        if !goes_on && (!self.speaks || end < self.closed + COMPARED) {
            self.alike.clear();
            return Ok(());
        }
        let score = self.score(end.saturating_sub(COMPARED), end)?;
        if goes_on {
            if score >= STILL {
                self.matched = end;
            } else if end >= self.matched + GAP {
                self.close(self.matched, cuts);
            }
            return Ok(());
        }
        self.others.compared(score);
        if score < STILL {
            self.alike.clear();
            return Ok(());
        }
        if self.alike.len() > BACK {
            self.alike.remove(0);
        }
        self.alike.push((end, score));
        let likely = self.alike.iter().rev().take(2).filter(|(_, score)| *score >= LIKELY);
        if score >= SURE || likely.count() == 2 {
            let first = self.alike[0].0.saturating_sub(COMPARED);
            // Where others spoke before, the first window that matches has the voice only in its end.
            let since = self.since.filter(|&since| since >= first);
            let at = since.unwrap_or(first + LEAD);
            // What came right before may be the voice's as well.
            let before = self.others.since;
            let at = match before {
                Some(since) if self.is_missed(since, at)? => since,
                // It takes out the first sounds more often than the rest.
                Some(since) if !self.others.more && at <= since + FIRST_SOUNDS => {
                    self.put_back(since, at);
                    since
                }
                _ => at,
            };
            self.open(at, cuts)?;
            self.matched = end;
        }
        Ok(())
    }

    /// Nobody speaks any more in the cleaned sound, from there on.
    fn pause(&mut self, end: usize, cuts: &mut Vec<Cut>) -> Result<(), String> {
        if self.speech.goes_on() {
            self.close(end.min(self.matched + GAP), cuts);
            return Ok(());
        }
        let Some(since) = self.since.take() else {
            return Ok(());
        };
        let length = end.saturating_sub(since);
        if length > LONGEST_WHOLE {
            return Ok(());
        }
        let score = self.score(since.saturating_sub(EDGE), end + EDGE)?;
        let enough = match length {
            COMPARED.. => WHOLE_LONG,
            SHORT.. => WHOLE,
            _ if since <= self.expected => WHOLE_EXPECTED,
            _ => WHOLE_SHORT,
        };
        if score >= enough {
            self.open(since, cuts)?;
            self.close(end, cuts);
        } else {
            self.others.compared(score);
        }
        Ok(())
    }

    /// Whether speech that was taken for the others' is the voice's after all. Then it's put in the cleaned
    /// sound as it came.
    fn is_missed(&mut self, since: usize, end: usize) -> Result<bool, String> {
        if !(since + COMPARED..=since + LONGEST_WHOLE).contains(&end) {
            return Ok(false);
        }
        let score = self.parts.matcher.score(self.raw.between(since, end))?.clamp(0.0, 1.0);
        self.others.compared(score);
        if score >= WHOLE_RAW {
            self.put_back(since, end);
        }
        Ok(score >= WHOLE_RAW)
    }

    /// Has the sound as it came in the cleaned one, and a little around it, as places are only that exact.
    fn put_back(&mut self, from: usize, to: usize) {
        let from = from.saturating_sub(MARGIN);
        self.speech.sound.replace(from, self.raw.between(from, to + WINDOW));
    }

    /// The others' speech ends there. It's told of when it's longer than `least`.
    fn end_others(&mut self, end: usize, least: usize, cuts: &mut Vec<Cut>) -> Result<(), String> {
        let Others { since, more, score } = std::mem::take(&mut self.others);
        let least = if more { LEAST } else { least };
        let Some(start) = since.filter(|start| end > start + least) else {
            return Ok(());
        };
        let score = match score {
            Some(score) => score,
            // All of it was taken out, and it was too short to look at it as it came.
            None => self.parts.matcher.score(self.raw.between(start, end))?.clamp(0.0, 1.0),
        };
        cuts.push(Cut::Ignored {
            start: time(start),
            end: time(end),
            score,
        });
        Ok(())
    }

    /// The voice speaks, from there on.
    fn open(&mut self, at: usize, cuts: &mut Vec<Cut>) -> Result<(), String> {
        let at = at.max(self.closed);
        self.end_others(at, LEAST, cuts)?;
        self.speech.start(at, cuts);
        self.alike.clear();
        self.since = None;
        Ok(())
    }

    /// It spoke until there.
    fn close(&mut self, at: usize, cuts: &mut Vec<Cut>) {
        self.speech.stop(at, cuts);
        self.closed = self.closed.max(at);
        if self.anybody {
            self.others.start(at, true);
        }
    }

    /// How much the cleaned sound between two places is like the voice.
    fn score(&mut self, from: usize, to: usize) -> Result<f32, String> {
        let cleaned = self.speech.sound.between(from, to);
        let level = |sound: &[f32]| sound.iter().map(|sample| sample * sample).sum::<f32>().sqrt();
        if level(cleaned) <= LEFT_OVER * level(self.raw.between(from, to)) {
            return Ok(0.0);
        }
        Ok(self.parts.matcher.score(cleaned)?.clamp(0.0, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cutter::{MIN_SPEECH, Phrase};

    /// Tells as Silero does: after enough of loud or quiet windows.
    #[derive(Default)]
    struct Loudness {
        speaks: bool,
        other: usize,
    }

    impl Detector for Loudness {
        fn hears(&mut self, window: &[f32]) -> bool {
            assert_eq!(window.len(), WINDOW);
            self.other = match window.iter().any(|sample| sample.abs() > 0.05) == self.speaks {
                true => 0,
                false => self.other + WINDOW,
            };
            if self.other >= if self.speaks { MIN_SILENCE } else { MIN_SPEECH } {
                self.speaks = !self.speaks;
                self.other = 0;
            }
            self.speaks
        }
    }

    /// The voice.
    const OWN: f32 = 0.5;
    /// Another one that the isolator takes out, one that it leaves in, and one a little like the voice.
    const FAR: f32 = 0.2;
    const OTHER: f32 = 0.3;
    const SIMILAR: f32 = 0.4;

    /// The voice, where the isolator takes it out.
    const MISSED: f32 = 0.6;

    /// Lags behind by this much, and says how much it was given.
    struct Without(Vec<f32>, std::sync::Arc<std::sync::atomic::AtomicUsize>);
    const LAG: usize = 384;

    impl Isolator for Without {
        fn clean(&mut self, samples: &[f32]) -> Vec<f32> {
            self.1.fetch_add(samples.len(), std::sync::atomic::Ordering::Relaxed);
            self.0.extend(samples.iter().map(|&sample| if [FAR, MISSED].contains(&sample) { 0.0 } else { sample }));
            self.0.drain(..self.0.len().saturating_sub(LAG)).collect()
        }

        fn finish(&mut self) -> Vec<f32> {
            let mut rest = std::mem::take(&mut self.0);
            rest.resize(rest.len() + 100, 0.0);
            rest
        }
    }

    /// Alike as much of the sound as is the voice's.
    struct Share;

    impl Matcher for Share {
        fn score(&mut self, samples: &[f32]) -> Result<f32, String> {
            let share = |voice: f32| {
                samples.iter().filter(|sample| **sample == voice).count() as f32 / samples.len() as f32
            };
            Ok((share(OWN) + share(MISSED)) * 0.7 + share(SIMILAR) * 0.35)
        }
    }

    struct Heard {
        cuts: Vec<Cut>,
        /// How many ms were cleaned.
        cleaned: usize,
    }

    impl Heard {
        fn phrases(&self) -> Vec<&Phrase> {
            fn phrase(cut: &Cut) -> Option<&Phrase> {
                match cut {
                    Cut::Phrase(phrase) => Some(phrase),
                    _ => None,
                }
            }
            self.cuts.iter().filter_map(phrase).collect()
        }

        fn ignored(&self) -> Vec<(u64, u64, f32)> {
            let ignored = |cut: &Cut| match cut {
                &Cut::Ignored { start, end, score } => Some((start, end, score)),
                _ => None,
            };
            self.cuts.iter().filter_map(ignored).collect()
        }
    }

    /// Audio of parts that are each so many ms long and a voice, added in pieces as they'd come. An answer
    /// is expected for so many ms.
    fn hear(expected: u32, parts: &[(usize, f32)]) -> Heard {
        let cleaned = std::sync::Arc::default();
        let mut voice = OneVoice::new(Parts {
            anybody: Box::new(Loudness::default()),
            cleaned: Box::new(Loudness::default()),
            isolator: Box::new(Without(Vec::new(), std::sync::Arc::clone(&cleaned))),
            matcher: Box::new(Share),
        });
        voice.expect(expected);
        let audio: Vec<f32> = parts.iter().flat_map(|&(length, loud)| vec![loud; ms(length)]).collect();
        let mut cuts = Vec::new();
        for chunk in audio.chunks(700) {
            cuts.extend(voice.add(chunk).unwrap());
            assert!(voice.raw.end() - voice.raw.between(0, usize::MAX).len() + ms(20_000) > voice.raw.end());
        }
        cuts.extend(voice.finish().unwrap());
        let cleaned = cleaned.load(std::sync::atomic::Ordering::Relaxed) / ms(1);
        Heard { cuts, cleaned }
    }

    fn close(a: u64, b: u64, by: u64) -> bool {
        a.abs_diff(b) <= by
    }

    #[test]
    fn the_voice_is_cut_as_without_others() {
        let heard = hear(0, &[(3000, 0.0), (4000, OWN), (1500, 0.0), (2000, OWN), (3000, 0.0)]);
        let phrases = heard.phrases();
        assert_eq!(phrases.len(), 2, "{:?}", heard.ignored());
        for (phrase, start, end) in [(phrases[0], 3000, 7000), (phrases[1], 8500, 10_500)] {
            assert!(close(phrase.start, start, 100) && close(phrase.end, end, 100), "{} {}", phrase.start, phrase.end);
            assert!(phrase.last);
            let own = phrase.samples.iter().filter(|sample| **sample == OWN).count();
            assert_eq!(own as u64, (end - start) * 16);
        }
        assert_eq!(heard.cuts.len(), 6);
    }

    #[test]
    fn others_make_nothing() {
        for other in [FAR, OTHER, SIMILAR] {
            let heard = hear(600_000, &[(500, 0.0), (60_000, other), (2000, 0.0)]);
            let ignored = heard.ignored();
            assert_eq!(ignored.len(), heard.cuts.len());
            // It's told of from time to time, without a hole.
            assert!((10..=13).contains(&ignored.len()), "{ignored:?}");
            assert!(ignored.windows(2).all(|pair| pair[0].1 == pair[1].0));
            assert!(close(ignored[0].0, 500, 70) && close(ignored.last().unwrap().1, 60_500, 70));
        }
    }

    #[test]
    fn the_voice_is_found_in_speech_that_never_pauses() {
        for other in [FAR, OTHER] {
            let heard = hear(0, &[(10_000, other), (5000, OWN), (10_000, other)]);
            let phrases = heard.phrases();
            assert_eq!(phrases.len(), 1, "{other}");
            let (start, end) = (phrases[0].start, phrases[0].end);
            // A little too much rather than too little.
            assert!((8_500..=10_100).contains(&start) && (14_900..=16_400).contains(&end), "{start} {end}");
            let ignored = heard.ignored();
            assert!(ignored.iter().all(|(from, to, _)| *to <= start || *from >= end), "{ignored:?}");
            assert!(ignored.len() >= 2);
        }
    }

    #[test]
    fn a_word_gets_through() {
        let word = |expected: u32, voice: f32| hear(expected, &[(3000, 0.0), (400, voice), (2000, 0.0)]);
        let heard = word(0, OWN);
        assert_eq!(heard.phrases().len(), 1);
        assert_eq!(heard.cuts.len(), 3);
        // Less like the voice, it does only as an answer.
        let ignored = word(0, SIMILAR).ignored();
        assert!(matches!(ignored[..], [(_, _, score)] if score > 0.1), "{ignored:?}");
        assert_eq!(word(10_000, SIMILAR).phrases().len(), 1);
        assert_eq!(word(1_000, SIMILAR).phrases().len(), 0);
        assert_eq!(word(10_000, OTHER).phrases().len(), 0);
        // One that the isolator takes out was compared, too.
        let ignored = word(0, MISSED).ignored();
        assert!(matches!(ignored[..], [(_, _, score)] if score > 0.5), "{ignored:?}");
    }

    #[test]
    fn what_the_isolator_takes_out_by_mistake_is_found() {
        let heard = hear(0, &[(3000, 0.0), (3000, MISSED), (2000, 0.0), (3000, FAR), (1000, 0.0)]);
        let phrases = heard.phrases();
        assert_eq!(phrases.len(), 1);
        assert!(close(phrases[0].start, 3000, 70) && close(phrases[0].end, 6000, 70));
        let own = phrases[0].samples.iter().filter(|sample| **sample == MISSED).count();
        assert_eq!(own, ms(3000));
        assert_eq!(heard.ignored().len(), 1);
        // Also where it takes out only the beginning.
        let heard = hear(0, &[(3000, 0.0), (3000, MISSED), (3000, OWN), (2000, 0.0)]);
        assert_eq!((heard.phrases().len(), heard.ignored().len()), (1, 0));
        assert!(close(heard.phrases()[0].start, 3000, 70));
        let heard = hear(0, &[(3000, 0.0), (700, MISSED), (3000, OWN), (2000, 0.0)]);
        assert_eq!((heard.phrases().len(), heard.ignored().len()), (1, 0));
        assert_eq!(heard.phrases()[0].samples.iter().filter(|sample| **sample == MISSED).count(), ms(700));
        // And of long speech.
        let heard = hear(0, &[(3000, 0.0), (20_000, MISSED), (2000, 0.0)]);
        let said: u64 = heard.phrases().iter().map(|phrase| phrase.end - phrase.start).sum();
        assert!(close(said, 20_000, 1500), "{said}");
        // Among others there's no telling.
        assert_eq!(hear(0, &[(5000, FAR), (3000, MISSED), (5000, FAR)]).phrases().len(), 0);
    }

    #[test]
    fn long_speech_is_cut_as_without_others() {
        let heard = hear(0, &[(40_000, OWN)]);
        let phrases = heard.phrases();
        assert!(phrases.len() > 2);
        assert_eq!((phrases[0].start, phrases.last().unwrap().end), (0, 40_000));
        for pair in phrases.windows(2) {
            assert_eq!(pair[0].end, pair[1].start);
            assert!(!pair[0].last && pair[0].end - pair[0].start <= 16_600);
        }
        assert!(phrases.last().unwrap().last);
        assert_eq!(heard.ignored(), []);
    }

    #[test]
    fn silence_costs_nothing_and_keeps_the_time() {
        let heard = hear(0, &[(60_000, 0.0), (2000, OWN), (60_000, 0.0), (2000, OWN), (1000, 0.0)]);
        let phrases = heard.phrases();
        let starts: Vec<u64> = phrases.iter().map(|phrase| phrase.start).collect();
        assert!(matches!(starts[..], [a, b] if close(a, 60_000, 70) && close(b, 122_000, 70)), "{starts:?}");
        for phrase in phrases {
            assert_eq!(phrase.samples.iter().filter(|sample| **sample == OWN).count(), ms(2000));
        }
        assert!(heard.cleaned < 12_000, "{}", heard.cleaned);
    }
}
