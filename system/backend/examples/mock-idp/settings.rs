use std::net::SocketAddr;

use reqwest::Url;

pub const CLIENT_ID: &str = "brxsys";
pub const CLIENT_SECRET: &str = "mock-secret";

const DEFAULT_LISTEN_ADDR: &str = "127.0.0.1:8930";
const DEFAULT_EXTERNAL_URL: &str = "http://localhost:8930";
const DEFAULT_RETURN_ADDRESSES: &str = "http://localhost:8080/login/callback";

pub struct Settings {
    pub listen_addr: SocketAddr,
    pub external_url: String,
    pub return_addresses: Vec<String>,
}

impl Settings {
    pub fn read(variable: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let value = |name, default: &str| {
            variable(name)
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| default.into())
        };
        let listen_addr = value("LISTEN_ADDR", DEFAULT_LISTEN_ADDR)
            .parse()
            .map_err(|_| "LISTEN_ADDR must be a socket address, such as 127.0.0.1:8930")?;
        let external_url = Url::parse(&value("EXTERNAL_URL", DEFAULT_EXTERNAL_URL))
            .ok()
            .filter(|url| url.has_host() && url.path() == "/" && url.query().is_none())
            .ok_or("EXTERNAL_URL must be an address without a path")?;
        let return_addresses: Vec<String> = value("RETURN_ADDRESSES", DEFAULT_RETURN_ADDRESSES)
            .split(',')
            .map(|address| address.trim().to_owned())
            .collect();
        if return_addresses.iter().any(|it| Url::parse(it).is_err()) {
            return Err("RETURN_ADDRESSES must be whole addresses with commas between them".into());
        }
        Ok(Self {
            listen_addr,
            external_url: external_url.as_str().trim_end_matches('/').to_owned(),
            return_addresses,
        })
    }

    pub fn issuer(&self) -> String {
        format!("{}/application/o/{CLIENT_ID}/", self.external_url)
    }
}
