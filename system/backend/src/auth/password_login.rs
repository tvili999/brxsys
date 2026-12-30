const NAME: &str = "PASSWORD_LOGIN";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordLogin {
    On,
    Off,
}

impl PasswordLogin {
    pub fn read(
        variable: impl Fn(&str) -> Option<String>,
        has_provider: bool,
    ) -> Result<Self, String> {
        let value = variable(NAME).unwrap_or_default();
        match value.trim() {
            "" | "on" => Ok(Self::On),
            "off" if has_provider => Ok(Self::Off),
            "off" => Err(format!(
                "{NAME} can only be off with an identity provider: set the OIDC_ variables too, or nobody could log in"
            )),
            other => Err(format!("{NAME} must be on or off, not {other:?}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(value: &str, has_provider: bool) -> Result<PasswordLogin, String> {
        PasswordLogin::read(|name| (name == NAME).then(|| value.into()), has_provider)
    }

    #[test]
    fn is_on_unless_it_is_turned_off() {
        assert_eq!(PasswordLogin::read(|_| None, true), Ok(PasswordLogin::On));
        for value in ["", " ", "on", " on "] {
            assert_eq!(read(value, false), Ok(PasswordLogin::On), "{value:?}");
        }
        assert_eq!(read("off", true), Ok(PasswordLogin::Off));
    }

    #[test]
    fn refuses_any_other_value() {
        for value in ["OFF", "false", "0", "of"] {
            let problem = read(value, true).unwrap_err();
            assert_eq!(
                problem,
                format!("PASSWORD_LOGIN must be on or off, not {value:?}")
            );
        }
    }

    #[test]
    fn is_not_turned_off_without_a_provider() {
        let problem = read("off", false).unwrap_err();
        assert!(problem.starts_with("PASSWORD_LOGIN can only be off with an identity provider"));
    }
}
