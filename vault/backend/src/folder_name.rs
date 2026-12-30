use std::sync::LazyLock;

use regex::Regex;

use crate::error::ApiError;

const MAX_LENGTH: usize = 64;
const LINE_SEPARATORS: [char; 2] = ['\u{2028}', '\u{2029}'];

static INVISIBLE: LazyLock<Regex> = LazyLock::new(|| {
    const ANNOTATION_MARKS: &str = r"\x{FFF9}-\x{FFFB}";
    const BLANK_SYMBOLS: &str = r"\x{2800}\x{1D159}";
    let invisible =
        format!(r"[\p{{Default_Ignorable_Code_Point}}{ANNOTATION_MARKS}{BLANK_SYMBOLS}]");
    Regex::new(&invisible).expect("the pattern of invisible characters is valid")
});

static REGION_FLAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\x{1F3F4}[\x{E0030}-\x{E0039}\x{E0061}-\x{E007A}]{3,6}\x{E007F}")
        .expect("the pattern of a region's flag is valid")
});

pub fn checked(name: &str) -> Result<String, ApiError> {
    let name = name.trim();
    let refused = |why: &str| Err(ApiError::BadRequest(format!("a folder's name {why}")));
    if name.is_empty() {
        return refused("can't be empty");
    }
    if name.chars().count() > MAX_LENGTH {
        return refused(&format!("can be at most {MAX_LENGTH} characters"));
    }
    if name.contains('/') {
        return refused("can't have a / in it");
    }
    if name.contains(|c: char| c.is_control() || LINE_SEPARATORS.contains(&c)) {
        return refused("has to be on one line");
    }
    if has_invisible(name) || as_seen(name).is_empty() {
        return refused("can't have invisible characters in it");
    }
    Ok(name.to_owned())
}

pub fn look_the_same(a: &str, b: &str) -> bool {
    as_seen(a) == as_seen(b)
}

fn as_seen(name: &str) -> String {
    let visible: String = name.chars().filter(|c| !only_shapes_others(*c)).collect();
    visible.trim().to_lowercase()
}

fn only_shapes_others(c: char) -> bool {
    let is_joiner = matches!(c, '\u{200c}' | '\u{200d}');
    let is_variation_selector = matches!(c, '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}');
    is_joiner || is_variation_selector
}

fn has_invisible(name: &str) -> bool {
    let without_flags = REGION_FLAG.replace_all(name, "");
    without_flags.contains(|c: char| {
        !only_shapes_others(c) && INVISIBLE.is_match(c.encode_utf8(&mut [0; 4]))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_with_invisible_characters_is_refused() {
        for name in [
            "\u{200b}",
            "\u{200d}",
            "\u{fe0f}",
            "\u{3164}",
            "\u{2800}",
            "Wo\u{200b}rk",
            "\u{feff}Work",
            "Work\u{2060}",
            "Work\u{200e}",
            "Work\u{202e}gnigatS",
            "Wo\u{ad}rk",
            "\u{e0001}",
            "\u{e0067}\u{e007f}",
            "Wo\u{e0067}rk",
            "🏴\u{e0067}\u{e0062}",
            "\u{fff9}",
            "\u{1d159}",
            "\u{1d173}",
            "\u{e0fff}",
        ] {
            let Err(ApiError::BadRequest(why)) = checked(name) else {
                panic!("{name:?} was accepted");
            };
            assert!(why.contains("invisible"), "{name:?}: {why}");
        }
    }

    #[test]
    fn emoji_and_scripts_that_need_joiners_are_accepted() {
        for name in [
            "👩\u{200d}💻 Work",
            "❤\u{fe0f}",
            "می\u{200c}خواهم",
            "🏴\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}",
            "ügyek",
            "仕事",
        ] {
            assert_eq!(checked(name).unwrap(), name);
        }
    }

    #[test]
    fn joiners_and_case_make_no_difference_between_names() {
        assert!(look_the_same("Work", "wO\u{200d}RK"));
        assert!(look_the_same("Work", "\u{200c} Work"));
        assert!(look_the_same("❤", "❤\u{fe0f}"));
        assert!(!look_the_same("Work", "Works"));
    }

    #[test]
    fn flags_of_different_regions_look_different() {
        let england = "🏴\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}";
        let scotland = "🏴\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}";
        assert!(!look_the_same(england, scotland));
    }
}
