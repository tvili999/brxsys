use reqwest::Url;

const MAX_ADDRESS: usize = 2000;

pub fn plain(address: &str) -> Option<String> {
    let mut url = Url::parse(address.trim()).ok()?;
    let path = url.path().trim_end_matches('/').to_owned();
    let is_web = matches!(url.scheme(), "http" | "https");
    let has_login = !url.username().is_empty() || url.password().is_some();
    if !is_web || has_login || path.is_empty() || url.as_str().len() > MAX_ADDRESS {
        return None;
    }
    url.set_path(&path);
    url.set_query(None);
    url.set_fragment(None);
    Some(url.into())
}

#[cfg(test)]
mod tests {
    use super::plain;

    #[test]
    fn a_project_has_one_address() {
        for same in [
            "https://git.example.com/a/b",
            " https://GIT.example.com:443/a/b/ ",
            "https://git.example.com/a/b?x=1#y",
        ] {
            assert_eq!(
                plain(same).as_deref(),
                Some("https://git.example.com/a/b"),
                "{same}"
            );
        }
    }

    #[test]
    fn what_isnt_a_projects_address_is_refused() {
        let long = format!("https://git.example.com/{}", "a".repeat(2000));
        for wrong in [
            "",
            "a/b",
            "https://git.example.com/",
            "javascript:alert(1)",
            "ftp://git.example.com/a/b",
            "https://anna:secret@git.example.com/a/b",
            &long,
        ] {
            assert_eq!(plain(wrong), None, "{wrong}");
        }
    }
}
