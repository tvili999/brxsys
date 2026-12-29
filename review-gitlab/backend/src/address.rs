//! Servers' addresses, as they're typed in the settings.

use std::net::IpAddr;

use reqwest::Url;

/// A server's address in the one form it's stored in and compared by, with a slash at its end.
/// `http` allows that for this machine and private networks, for development.
pub fn server(text: &str, http: bool) -> Result<String, &'static str> {
    const FORM: &str = "Give the server’s whole address, such as https://gitlab.example.com.";
    let mut url = Url::parse(text.trim()).map_err(|_| FORM)?;
    match url.scheme() {
        "https" => {}
        "http" if http && is_private(&url) => {}
        "http" => return Err("The address has to start with https://, as tokens are sent to it."),
        _ => return Err(FORM),
    }
    if url.port() == Some(0) {
        return Err(FORM);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Leave the user name and the password out of the address.");
    }
    if url.query().is_some()
        || url.fragment().is_some()
        || format!("{}/", url.path()).contains("/-/")
    {
        return Err("Give only the server’s address, not that of a page on it.");
    }
    let path = format!("{}/", url.path().trim_end_matches('/'));
    url.set_path(&path);
    Ok(url.into())
}

/// Whether the host is this machine or in a private network: by its number, or by a name without a
/// dot, which is a container's or a machine's in the local network.
fn is_private(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    match host.trim_matches(['[', ']']).parse() {
        Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private(),
        Ok(IpAddr::V6(ip)) => ip.is_loopback() || ip.is_unique_local(),
        Err(_) => !host.contains('.') || host.ends_with(".localhost"),
    }
}

/// A server's address as it's said in sentences, e.g. `gitlab.example.com`.
pub fn short(address: &str) -> &str {
    let (_, rest) = address.split_once("://").unwrap_or(("", address));
    rest.trim_end_matches('/')
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERVER: &str = "https://gitlab.example.com/";

    #[test]
    fn a_servers_address_has_one_form() {
        for (typed, stored) in [
            ("https://gitlab.example.com", SERVER),
            (" https://GitLab.example.com:443// ", SERVER),
            ("https://example.com/gitlab", "https://example.com/gitlab/"),
            ("https://example.com:8443", "https://example.com:8443/"),
        ] {
            assert_eq!(server(typed, false).as_deref(), Ok(stored), "{typed}");
        }
        for wrong in [
            "",
            "gitlab.example.com",
            "ftp://gitlab.example.com",
            "https://",
            "https://gitlab.example.com:0",
            "https://anna:secret@gitlab.example.com",
            "https://gitlab.example.com/?a=1",
            "https://gitlab.example.com/#a",
            "https://gitlab.example.com/group/project/-/merge_requests/1",
        ] {
            assert!(server(wrong, true).is_err(), "{wrong}");
        }
    }

    #[test]
    fn http_is_only_for_private_addresses_in_development() {
        for private in [
            "http://localhost:8929",
            "http://127.0.0.1",
            "http://10.0.0.5",
            "http://[::1]:80",
            "http://mock-gitlab:8929",
        ] {
            assert!(server(private, true).is_ok(), "{private}");
            assert!(server(private, false).is_err(), "{private}");
        }
        for public in ["http://gitlab.example.com", "http://192.0.2.1"] {
            assert!(server(public, true).is_err(), "{public}");
        }
    }
}
