use std::time::{SystemTime, UNIX_EPOCH};

use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Sha256, Sha512};

const BASE32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
const LENGTHS_NO_BYTES_ENCODE_TO: [usize; 3] = [1, 3, 6];

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Totp {
    pub key: SetupKey,
    pub algorithm: Algorithm,
    pub digits: u32,
    pub period: u64,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Algorithm {
    Sha1,
    Sha256,
    Sha512,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SetupKey(String);

#[derive(Debug, PartialEq, Serialize)]
pub struct IssuedCode {
    pub code: String,
    pub expires_in: u64,
    pub period: u64,
}

impl Totp {
    pub fn current_code(&self) -> IssuedCode {
        let since_epoch = SystemTime::now().duration_since(UNIX_EPOCH);
        self.code_at(since_epoch.unwrap_or_default().as_secs())
    }

    pub fn code_at(&self, unix_seconds: u64) -> IssuedCode {
        let counter = (unix_seconds / self.period).to_be_bytes();
        let key = self.key.bytes();
        let hash = match self.algorithm {
            Algorithm::Sha1 => hash::<Hmac<Sha1>>(&key, &counter),
            Algorithm::Sha256 => hash::<Hmac<Sha256>>(&key, &counter),
            Algorithm::Sha512 => hash::<Hmac<Sha512>>(&key, &counter),
        };
        let number = truncated(&hash) % 10_u32.pow(self.digits);
        IssuedCode {
            code: format!("{number:0width$}", width = self.digits as usize),
            expires_in: self.period - unix_seconds % self.period,
            period: self.period,
        }
    }
}

fn hash<M: Mac + KeyInit>(key: &[u8], message: &[u8]) -> Vec<u8> {
    <M as KeyInit>::new_from_slice(key)
        .expect("HMAC takes keys of any length")
        .chain_update(message)
        .finalize()
        .into_bytes()
        .to_vec()
}

fn truncated(hash: &[u8]) -> u32 {
    let offset = usize::from(hash[hash.len() - 1] & 0xf);
    let four_bytes = hash[offset..offset + 4].iter();
    four_bytes.fold(0, |number, byte| number << 8 | u32::from(*byte)) & 0x7fff_ffff
}

impl SetupKey {
    pub fn parse(entered: &str) -> Option<Self> {
        let written: String = entered
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .collect();
        let key = written.trim_end_matches('=').to_ascii_uppercase();
        let is_base32 = !key.is_empty()
            && key.bytes().all(|letter| BASE32.contains(&letter))
            && !LENGTHS_NO_BYTES_ENCODE_TO.contains(&(key.len() % 8));
        is_base32.then_some(Self(key))
    }

    fn bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.0.len() * 5 / 8);
        let mut pending = 0_u32;
        let mut pending_bits = 0;
        for letter in self.0.bytes() {
            let Some(five_bits) = BASE32.iter().position(|known| *known == letter) else {
                continue;
            };
            pending = pending << 5 | five_bits as u32;
            pending_bits += 5;
            if pending_bits >= 8 {
                pending_bits -= 8;
                bytes.push((pending >> pending_bits) as u8);
                pending &= (1 << pending_bits) - 1;
            }
        }
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RFC_6238_KEY: &str = "GEZDGNBVGY3TQOJQ";

    fn rfc_6238(algorithm: Algorithm, key_bytes: usize) -> Totp {
        let letters = (key_bytes * 8).div_ceil(5);
        let key: String = RFC_6238_KEY.chars().cycle().take(letters).collect();
        let key = SetupKey::parse(&key).unwrap();
        let digits_repeated: Vec<u8> = b"1234567890"
            .iter()
            .copied()
            .cycle()
            .take(key_bytes)
            .collect();
        assert!(key.bytes() == digits_repeated);
        Totp {
            key,
            algorithm,
            digits: 8,
            period: 30,
        }
    }

    #[test]
    fn makes_the_codes_of_rfc_6238() {
        let sha1 = rfc_6238(Algorithm::Sha1, 20);
        let sha256 = rfc_6238(Algorithm::Sha256, 32);
        let sha512 = rfc_6238(Algorithm::Sha512, 64);
        for (time, codes) in [
            (59, ["94287082", "46119246", "90693936"]),
            (1_111_111_109, ["07081804", "68084774", "25091201"]),
            (1_111_111_111, ["14050471", "67062674", "99943326"]),
            (1_234_567_890, ["89005924", "91819424", "93441116"]),
            (2_000_000_000, ["69279037", "90698825", "38618901"]),
            (20_000_000_000, ["65353130", "77737706", "47863826"]),
        ] {
            let made = [&sha1, &sha256, &sha512].map(|totp| totp.code_at(time).code);
            assert_eq!(made, codes, "at {time}");
        }
    }

    #[test]
    fn a_shorter_code_is_the_end_of_a_longer_one_and_keeps_its_zeros() {
        let mut totp = rfc_6238(Algorithm::Sha1, 20);
        for (digits, code) in [(6, "081804"), (7, "7081804"), (8, "07081804")] {
            totp.digits = digits;
            assert_eq!(totp.code_at(1_111_111_109).code, code);
        }
    }

    #[test]
    fn a_code_lasts_until_the_end_of_its_period() {
        let mut totp = rfc_6238(Algorithm::Sha1, 20);
        assert_eq!(totp.code_at(60).expires_in, 30);
        assert_eq!(totp.code_at(89).expires_in, 1);
        assert_eq!(totp.code_at(60).code, totp.code_at(89).code);
        assert_ne!(totp.code_at(89).code, totp.code_at(90).code);
        totp.period = 300;
        let issued = totp.code_at(310);
        assert_eq!((issued.expires_in, issued.period), (290, 300));
    }

    #[test]
    fn the_same_key_can_be_written_in_several_ways() {
        for written in [
            "MZXW6YTB",
            "mzxw6ytb",
            " mzxw 6ytb\n",
            "MZXW-6YTB",
            "MZXW6YTB========",
        ] {
            assert!(SetupKey::parse(written).unwrap().bytes() == b"fooba");
        }
        assert!(SetupKey::parse("MZXW6===").unwrap().bytes() == b"foo");
    }

    #[test]
    fn refuses_what_is_no_base32() {
        for written in [
            "",
            "===",
            " - ",
            "A",
            "ABC",
            "ABCDEF",
            "MZXW0YTB",
            "MZXW=6YTB",
            "mzxẃ6ytb",
        ] {
            assert!(SetupKey::parse(written).is_none(), "{written:?}");
        }
    }
}
