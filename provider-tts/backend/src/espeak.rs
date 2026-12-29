//! espeak-ng, which turns text into phonemes. It's a C library with one global state, loaded at run
//! time like ONNX Runtime, so building and testing need neither it nor a C compiler.
//!
//! It must be the version Piper builds in (see the Dockerfiles): the voices learned its phonemes, and
//! Debian's doesn't say how a clause ended.

use std::{
    env,
    ffi::{CStr, CString, c_char, c_int, c_void},
    ptr,
    sync::{Mutex, PoisonError},
};

use libloading::Library;

type Initialize = unsafe extern "C" fn(c_int, c_int, *const c_char, c_int) -> c_int;
type SetVoiceByName = unsafe extern "C" fn(*const c_char) -> c_int;
type TextToPhonemes =
    unsafe extern "C" fn(*mut *const c_void, c_int, c_int, *mut c_int) -> *const c_char;

const AUDIO_OUTPUT_SYNCHRONOUS: c_int = 2;
/// Otherwise it ends the process when its data isn't there.
const INITIALIZE_DONT_EXIT: c_int = 0x8000;
const CHARS_UTF8: c_int = 1;
const PHONEMES_IPA: c_int = 2;

// How a clause ended: `CLAUSE_*` in espeak-ng's translate.h.
const TYPE_SENTENCE: c_int = 0x0008_0000;
const TERMINATOR: c_int = 0x000F_FFFF;
const PERIOD: c_int = 40 | TYPE_SENTENCE;
const QUESTION: c_int = 40 | 0x2000 | TYPE_SENTENCE;
const EXCLAMATION: c_int = 45 | 0x3000 | TYPE_SENTENCE;
const COMMA: c_int = 20 | 0x1000 | 0x0004_0000;
const COLON: c_int = 30 | 0x0004_0000;
const SEMICOLON: c_int = 30 | 0x1000 | 0x0004_0000;

/// A part of a text up to a punctuation mark.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clause {
    /// In the International Phonetic Alphabet.
    pub phonemes: String,
    /// The mark it ended with, or an empty string.
    pub mark: &'static str,
    pub ends_sentence: bool,
}

struct Espeak {
    set_voice: SetVoiceByName,
    to_phonemes: TextToPhonemes,
    _library: Library,
}

/// The text's clauses in `voice`, one of espeak-ng's own, e.g. `hu`. An error is a message for
/// people.
pub fn clauses(voice: &str, text: &str) -> Result<Vec<Clause>, String> {
    static ESPEAK: Mutex<Option<Espeak>> = Mutex::new(None);
    // It's whole also after a panic: nothing in here changes it but the load.
    let mut espeak = ESPEAK.lock().unwrap_or_else(PoisonError::into_inner);
    let espeak = match &mut *espeak {
        Some(espeak) => espeak,
        none => none.insert(Espeak::load()?),
    };
    espeak.clauses(voice, text)
}

impl Espeak {
    /// From `ESPEAK_DYLIB_PATH`, with its data in `ESPEAK_DATA_DIR`.
    fn load() -> Result<Self, String> {
        let path = env::var("ESPEAK_DYLIB_PATH").unwrap_or_else(|_| "libespeak-ng.so.1".into());
        let data = env::var("ESPEAK_DATA_DIR")
            .ok()
            .map(CString::new)
            .transpose()
            .map_err(|err| format!("ESPEAK_DATA_DIR isn't a path: {err}"))?;
        let failed = |err: libloading::Error| format!("couldn't load espeak-ng: {err}");
        // SAFETY: the types are those in its speak_lib.h, and the functions are only called while
        // the library is loaded, by one thread at a time.
        unsafe {
            let library = Library::new(path).map_err(failed)?;
            let initialize = *library
                .get::<Initialize>(b"espeak_Initialize\0")
                .map_err(failed)?;
            let espeak = Self {
                set_voice: *library.get(b"espeak_SetVoiceByName\0").map_err(failed)?,
                to_phonemes: *library
                    .get(b"espeak_TextToPhonemesWithTerminator\0")
                    .map_err(failed)?,
                _library: library,
            };
            let data = data.as_ref().map_or(ptr::null(), |data| data.as_ptr());
            if initialize(AUDIO_OUTPUT_SYNCHRONOUS, 0, data, INITIALIZE_DONT_EXIT) < 0 {
                return Err("espeak-ng couldn't read its data".into());
            }
            Ok(espeak)
        }
    }

    fn clauses(&mut self, voice: &str, text: &str) -> Result<Vec<Clause>, String> {
        let name = CString::new(voice).map_err(|err| err.to_string())?;
        // A NUL would end the text for it.
        let text = CString::new(text.replace('\0', " ")).map_err(|err| err.to_string())?;
        // SAFETY: both strings end with a NUL and live until the end. It moves `next` through the
        // text, to null after the last clause, and what it returns is valid until its next call.
        unsafe {
            if (self.set_voice)(name.as_ptr()) != 0 {
                return Err(format!("espeak-ng doesn't know the language {voice:?}"));
            }
            let mut clauses = Vec::new();
            let mut next: *const c_void = text.as_ptr().cast();
            while !next.is_null() {
                let mut terminator = 0;
                let phonemes =
                    (self.to_phonemes)(&mut next, CHARS_UTF8, PHONEMES_IPA, &mut terminator);
                if phonemes.is_null() {
                    return Err("espeak-ng couldn't read the text".into());
                }
                clauses.push(Clause {
                    phonemes: CStr::from_ptr(phonemes).to_string_lossy().into_owned(),
                    mark: match terminator & TERMINATOR {
                        PERIOD => ".",
                        QUESTION => "?",
                        EXCLAMATION => "!",
                        COMMA => ",",
                        COLON => ":",
                        SEMICOLON => ";",
                        _ => "",
                    },
                    ends_sentence: terminator & TYPE_SENTENCE != 0,
                });
            }
            Ok(clauses)
        }
    }
}
