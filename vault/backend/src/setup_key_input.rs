use std::fmt;

use url::Url;

use crate::totp::{Algorithm, SetupKey, Totp};

const DEFAULT_DIGITS: u32 = 6;
const DEFAULT_PERIOD: u64 = 30;

#[derive(Debug, PartialEq)]
pub enum Refused {
    NotAKey,
    CounterBased,
    GoogleExport,
    Steam,
    UnsupportedCode,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotAKey => {
                "isn't a valid setup key: it's a key of the letters A to Z and the digits 2 to 7, \
                 or an otpauth://totp/ link with one"
            }
            Self::CounterBased => "is for counter-based codes, and only time-based ones are supported",
            Self::GoogleExport => {
                "is an export of Google Authenticator, which isn't supported: use the setup key the \
                 service gave"
            }
            Self::Steam => "is for Steam's codes, which aren't supported",
            Self::UnsupportedCode => {
                "asks for codes that aren't supported: they can have 6 to 8 digits, a period of 5 \
                 to 300 seconds, and the algorithm SHA1, SHA256 or SHA512"
            }
        })
    }
}

pub fn parse(entered: &str) -> Result<Totp, Refused> {
    let text = entered.trim();
    let scheme = text
        .split_once(':')
        .map(|(scheme, _)| scheme.to_ascii_lowercase());
    match scheme.as_deref() {
        None => Ok(Totp {
            key: SetupKey::parse(text).ok_or(Refused::NotAKey)?,
            algorithm: Algorithm::Sha1,
            digits: DEFAULT_DIGITS,
            period: DEFAULT_PERIOD,
        }),
        Some("otpauth") => from_link(&Url::parse(text).map_err(|_| Refused::NotAKey)?),
        Some("otpauth-migration") => Err(Refused::GoogleExport),
        Some("steam") => Err(Refused::Steam),
        Some(_) => Err(Refused::NotAKey),
    }
}

fn from_link(link: &Url) -> Result<Totp, Refused> {
    match link.host_str().map(str::to_ascii_lowercase).as_deref() {
        Some("totp") => {}
        Some("hotp") => return Err(Refused::CounterBased),
        _ => return Err(Refused::NotAKey),
    }
    let param = |wanted: &str| {
        let mut params = link.query_pairs();
        params
            .find(|(name, _)| name == wanted)
            .map(|(_, value)| value)
    };
    if is_from_steam(link.path(), param("issuer").as_deref()) {
        return Err(Refused::Steam);
    }
    Ok(Totp {
        key: param("secret")
            .and_then(|secret| SetupKey::parse(&secret))
            .ok_or(Refused::NotAKey)?,
        algorithm: match param("algorithm")
            .map(|name| name.to_ascii_uppercase())
            .as_deref()
        {
            None | Some("SHA1") => Algorithm::Sha1,
            Some("SHA256") => Algorithm::Sha256,
            Some("SHA512") => Algorithm::Sha512,
            Some(_) => return Err(Refused::UnsupportedCode),
        },
        digits: param("digits")
            .map_or(Ok(DEFAULT_DIGITS), |digits| digits.parse())
            .ok()
            .filter(|digits| (6..=8).contains(digits))
            .ok_or(Refused::UnsupportedCode)?,
        period: param("period")
            .map_or(Ok(DEFAULT_PERIOD), |period| period.parse())
            .ok()
            .filter(|period| (5..=300).contains(period))
            .ok_or(Refused::UnsupportedCode)?,
    })
}

fn is_from_steam(path: &str, issuer: Option<&str>) -> bool {
    let label = path.trim_start_matches('/').to_ascii_lowercase();
    label.starts_with("steam:")
        || label.starts_with("steam%3a")
        || issuer.is_some_and(|issuer| issuer.eq_ignore_ascii_case("steam"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "JBSWY3DPEHPK3PXP";

    fn link(query: &str) -> String {
        format!("otpauth://totp/Example:bot?{query}")
    }

    fn is_read_as(entered: &str, algorithm: Algorithm, digits: u32, period: u64) -> bool {
        let expected = Totp {
            key: SetupKey::parse(KEY).unwrap(),
            algorithm,
            digits,
            period,
        };
        parse(entered).is_ok_and(|totp| totp == expected)
    }

    #[test]
    fn a_key_alone_means_the_usual_code() {
        for key in [
            KEY,
            "jbsw y3dp ehpk 3pxp",
            "JBSW-Y3DP-EHPK-3PXP",
            " JBSWY3DPEHPK3PXP======\n",
        ] {
            assert!(is_read_as(key, Algorithm::Sha1, 6, 30), "{key}");
        }
    }

    #[test]
    fn a_link_says_which_code_it_is_for() {
        for (entered, algorithm, digits, period) in [
            (link(&format!("secret={KEY}")), Algorithm::Sha1, 6, 30),
            (
                link(&format!(
                    "secret={KEY}&issuer=Example&algorithm=sha256&digits=8&period=60"
                )),
                Algorithm::Sha256,
                8,
                60,
            ),
            (
                "OTPAUTH://TOTP/My%20Example?digits=7&period=300&algorithm=SHA512&secret=jbsw%20y3dp+ehpk-3pxp".to_owned(),
                Algorithm::Sha512,
                7,
                300,
            ),
            (
                link(&format!("secret={KEY}&period=5")),
                Algorithm::Sha1,
                6,
                5,
            ),
            (
                format!("otpauth://totp?secret={KEY}"),
                Algorithm::Sha1,
                6,
                30,
            ),
        ] {
            assert!(is_read_as(&entered, algorithm, digits, period), "{entered}");
        }
    }

    #[test]
    fn says_what_is_not_supported() {
        let secret = format!("secret={KEY}");
        let cases = [
            ("not a key!".to_owned(), Refused::NotAKey),
            (String::new(), Refused::NotAKey),
            ("https://example.com".into(), Refused::NotAKey),
            ("otpauth:".into(), Refused::NotAKey),
            (link("issuer=Example"), Refused::NotAKey),
            (link("secret="), Refused::NotAKey),
            (
                format!("otpauth://other/Example?{secret}"),
                Refused::NotAKey,
            ),
            (
                format!("otpauth://hotp/Example?{secret}&counter=0"),
                Refused::CounterBased,
            ),
            (
                "otpauth-migration://offline?data=CjEKCg".into(),
                Refused::GoogleExport,
            ),
            (format!("steam://{KEY}"), Refused::Steam),
            (link(&format!("{secret}&issuer=Steam")), Refused::Steam),
            (format!("otpauth://totp/Steam:bot?{secret}"), Refused::Steam),
            (
                format!("otpauth://totp/Steam%3Abot?{secret}"),
                Refused::Steam,
            ),
        ];
        for (entered, refused) in cases {
            assert_eq!(parse(&entered).err(), Some(refused), "{entered}");
        }
        for query in [
            "algorithm=MD5",
            "digits=5",
            "digits=9",
            "digits=x",
            "period=4",
            "period=301",
            "period=",
        ] {
            let entered = link(&format!("{secret}&{query}"));
            assert_eq!(
                parse(&entered).err(),
                Some(Refused::UnsupportedCode),
                "{query}"
            );
        }
    }
}
