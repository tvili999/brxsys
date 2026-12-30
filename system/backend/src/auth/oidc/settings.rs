use reqwest::Url;

const REQUIRED: [&str; 4] = [
    "OIDC_ISSUER",
    "OIDC_CLIENT_ID",
    "OIDC_CLIENT_SECRET",
    "OIDC_NAME",
];
const GROUP: &str = "OIDC_GROUP";

pub struct Settings {
    pub issuer: String,
    pub client_id: String,
    pub client_secret: String,
    pub name: String,
    pub group: Option<String>,
}

impl Settings {
    pub fn read(variable: impl Fn(&str) -> Option<String>) -> Result<Option<Self>, String> {
        let value = |name: &str| {
            variable(name)
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        };
        let group = value(GROUP);
        if group.is_none() && REQUIRED.iter().all(|name| value(name).is_none()) {
            return Ok(None);
        }
        let [issuer, client_id, client_secret, name] = REQUIRED.map(|name| {
            value(name).ok_or_else(|| {
                format!(
                    "{name} must be set too: an identity provider needs {}",
                    REQUIRED.join(", ")
                )
            })
        });
        let issuer = issuer?;
        if !is_issuer(&issuer) {
            return Err(
                "OIDC_ISSUER must be the provider's address, such as https://auth.example.com/"
                    .into(),
            );
        }
        Ok(Some(Self {
            issuer,
            client_id: client_id?,
            client_secret: client_secret?,
            name: name?,
            group,
        }))
    }
}

fn is_issuer(address: &str) -> bool {
    Url::parse(address).is_ok_and(|url| {
        matches!(url.scheme(), "http" | "https")
            && url.query().is_none()
            && url.fragment().is_none()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [(&str, &str); 5] = [
        ("OIDC_ISSUER", "https://auth.example.com/application/o/brx/"),
        ("OIDC_CLIENT_ID", "brxsys"),
        ("OIDC_CLIENT_SECRET", "a-secret"),
        ("OIDC_NAME", " Authentik "),
        ("OIDC_GROUP", "brx"),
    ];

    fn read(changed: &[(&str, &str)]) -> Result<Option<Settings>, String> {
        Settings::read(|name| {
            let found = changed.iter().chain(&ALL).find(|(key, _)| *key == name);
            found.map(|(_, value)| (*value).to_owned())
        })
    }

    #[test]
    fn without_any_setting_there_is_no_provider() {
        assert!(Settings::read(|_| None).unwrap().is_none());
        assert!(Settings::read(|_| Some(String::new())).unwrap().is_none());
    }

    #[test]
    fn reads_every_setting() {
        let settings = read(&[]).unwrap().unwrap();
        assert_eq!(
            settings.issuer,
            "https://auth.example.com/application/o/brx/"
        );
        assert_eq!(settings.client_id, "brxsys");
        assert_eq!(settings.client_secret, "a-secret");
        assert_eq!(settings.name, "Authentik");
        assert_eq!(settings.group.as_deref(), Some("brx"));
    }

    #[test]
    fn the_group_can_be_left_out() {
        let settings = read(&[("OIDC_GROUP", "")]).unwrap().unwrap();
        assert_eq!(settings.group, None);
    }

    #[test]
    fn names_the_setting_that_is_missing() {
        for name in REQUIRED {
            let problem = read(&[(name, " ")]).err().unwrap();
            assert!(problem.starts_with(&format!("{name} must be set")));
        }
        let only_group = Settings::read(|name| (name == GROUP).then(|| "brx".into()));
        assert!(only_group.is_err());
    }

    #[test]
    fn refuses_an_issuer_that_is_no_address() {
        for issuer in [
            "auth.example.com",
            "ftp://auth.example.com/",
            "https://auth.example.com/?a=b",
        ] {
            let problem = read(&[("OIDC_ISSUER", issuer)]).err().unwrap();
            assert!(problem.starts_with("OIDC_ISSUER must be"), "{problem}");
        }
    }
}
