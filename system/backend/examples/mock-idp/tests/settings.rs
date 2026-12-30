use super::super::settings::Settings;

fn read(name: &str, value: &str) -> Result<Settings, String> {
    Settings::read(|asked| (asked == name).then(|| value.to_owned()))
}

#[test]
fn a_wrong_setting_is_named() {
    for (name, value) in [
        ("LISTEN_ADDR", "8930"),
        ("EXTERNAL_URL", "localhost:8930"),
        ("EXTERNAL_URL", "https://auth.example.com/idp"),
        ("RETURN_ADDRESSES", "/login/callback"),
        (
            "RETURN_ADDRESSES",
            "https://brx.example.com/login/callback,",
        ),
    ] {
        let problem = read(name, value).err().unwrap();
        assert!(problem.starts_with(name), "{problem}");
    }
}

#[test]
fn the_issuer_is_under_the_external_address() {
    let settings = read("EXTERNAL_URL", "https://auth.example.com/").unwrap();
    assert_eq!(
        settings.issuer(),
        "https://auth.example.com/application/o/brxsys/"
    );
}
