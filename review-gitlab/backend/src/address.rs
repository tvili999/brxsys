//! Addresses: a server's, as it's typed in the settings, and a merge request's, as people copy it.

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

/// A merge request on a server.
#[derive(Debug, PartialEq)]
pub struct MergeRequest {
    /// The project's path with its groups, e.g. `group/project`.
    pub project: String,
    pub iid: u64,
}

impl MergeRequest {
    /// Its page on the server, for people.
    pub fn page(&self, server: &str) -> String {
        format!("{server}{}/-/merge_requests/{}", self.project, self.iid)
    }
}

/// Which of the servers' addresses the merge request's address belongs to: the longest one, as a
/// server can be under a path of another.
pub fn server_of<'a>(url: &str, servers: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let url = Url::parse(url.trim()).ok()?;
    servers
        .into_iter()
        .filter(|server| path_on(&url, server).is_some())
        .max_by_key(|server| server.len())
}

/// The path of the address on the server, without a slash in front.
fn path_on<'a>(url: &'a Url, server: &str) -> Option<&'a str> {
    let server = Url::parse(server).ok()?;
    if url.origin() != server.origin() {
        return None;
    }
    url.path().strip_prefix(server.path())
}

/// The merge request at an address on the server. The address can go on after it.
pub fn merge_request(url: &str, server: &str) -> Option<MergeRequest> {
    let url = Url::parse(url.trim()).ok()?;
    let path: Vec<&str> = path_on(&url, server)?.split('/').collect();
    let at = path.iter().position(|part| *part == "merge_requests")?;
    let iid = path.get(at + 1)?;
    if !iid.bytes().all(|letter| letter.is_ascii_digit()) {
        return None;
    }
    // Addresses from before GitLab 16 can be without the `-`.
    let project = &path[..at];
    let project = project.strip_suffix(&["-"]).unwrap_or(project);
    (project.len() >= 2 && project.iter().all(|part| is_name(part))).then_some(MergeRequest {
        project: project.join("/"),
        iid: iid.parse().ok()?,
    })
}

pub fn project(url: &str, server: &str) -> Option<String> {
    let url = Url::parse(url.trim()).ok()?;
    let path = path_on(&url, server)?;
    let path = path.split_once("/-/").map_or(path, |(project, _)| project);
    let path = path.trim_end_matches('/');
    let parts = path.split('/');
    (parts.clone().count() >= 2 && parts.clone().all(is_name)).then(|| path.to_owned())
}

/// Whether it can be a group's or a project's name in an address, which have only these letters.
fn is_name(part: &str) -> bool {
    let allowed = |letter: char| letter.is_ascii_alphanumeric() || "_-.".contains(letter);
    !part.is_empty() && part != "-" && part.chars().all(allowed)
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

    #[test]
    fn finds_the_project_and_the_number() {
        let found = |path: &str| {
            let found = merge_request(&format!("{SERVER}{path}"), SERVER)?;
            Some((found.project, found.iid))
        };
        let is = |project: &str, iid| Some((project.to_owned(), iid));
        assert_eq!(found("a/b/-/merge_requests/41"), is("a/b", 41));
        assert_eq!(
            found("a/b/c.d/e_f/-/merge_requests/1"),
            is("a/b/c.d/e_f", 1)
        );
        assert_eq!(found("a/b/merge_requests/2"), is("a/b", 2));
        for rest in ["/", "/diffs?view=inline#note_7", "?x=1", "#note_7"] {
            assert_eq!(
                found(&format!("a/b/-/merge_requests/41{rest}")),
                is("a/b", 41)
            );
        }
        for wrong in [
            "",
            "a/b",
            "a/b/-/issues/1",
            "a/b/-/merge_requests",
            "a/b/-/merge_requests/new",
            "a/b/-/merge_requests/41x",
            "a/b/-/merge_requests/99999999999999999999",
            "a/-/merge_requests/1",
            "a/b%2Fc/-/merge_requests/1",
            "a/b/../-/merge_requests/1",
            "a//-/merge_requests/1",
        ] {
            assert_eq!(found(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn finds_a_project_by_its_address() {
        let found = |path: &str| project(&format!("{SERVER}{path}"), SERVER);
        for same in ["a/b", "a/b/", "a/b?x=1#y", "a/b/-/merge_requests/4"] {
            assert_eq!(found(same).as_deref(), Some("a/b"), "{same}");
        }
        assert_eq!(found("a/b.c/d_e").as_deref(), Some("a/b.c/d_e"));
        for wrong in ["", "a", "a//b", "a/b%2Fc", "a/-/b"] {
            assert_eq!(found(wrong), None, "{wrong}");
        }
        assert_eq!(project("https://git.example.org/a/b", SERVER), None);
    }

    #[test]
    fn a_server_can_be_under_a_path() {
        let servers = [SERVER, "https://gitlab.example.com/inner/"];
        let of = |url| server_of(url, servers);
        assert_eq!(of("https://gitlab.example.com/a/b"), Some(servers[0]));
        assert_eq!(of("https://gitlab.example.com/inner/a/b"), Some(servers[1]));
        assert_eq!(
            of("https://gitlab.example.com/innermost/b"),
            Some(servers[0])
        );
        for elsewhere in [
            "http://gitlab.example.com/a/b",
            "https://gitlab.example.com:8443/a/b",
            "https://gitlab.example.com.example.org/a/b",
            "https://gitlab.example.com@example.org/a/b",
            "nonsense",
        ] {
            assert_eq!(of(elsewhere), None, "{elsewhere}");
        }
        let url = "https://gitlab.example.com/inner/a/b/-/merge_requests/3";
        assert_eq!(merge_request(url, servers[1]).unwrap().project, "a/b");
    }
}
