//! Lets the environments reach the brxsys system. Each gets `BRX_URL` and `BRX_API_KEY`: this
//! package's own address for the system and its package token. Anything in it can then call the
//! system and its packages, e.g. the vault, as this package.
//!
//! - Docker's names don't resolve in a VM, and the system's container IP changes when it restarts,
//!   so this package relays TCP from the bridge's gateway to the system. `BRX_URL` is the relay,
//!   whose address stays the same.
//! - The variables are in the VM's `environment.*` config, which `incus exec` sets (the agent's
//!   shells), and in `/etc/profile.d/brx.sh` for login shells (the terminal's `su -l` drops the
//!   exec environment). A loop keeps them up to date: it writes the file once per boot, as soon as
//!   Incus' agent in the VM answers, however the VM was started.

use std::{
    collections::{HashMap, HashSet},
    net::IpAddr,
    time::Duration,
};

use bytes::Bytes;
use hyper::Method;
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};

use crate::{
    incus::{Incus, Owner},
    system::non_empty,
};

/// The bridge the VMs are on (the preseed makes it): not Incus' usual `incusbr0`.
const BRIDGE: &str = "envbr0";
/// Where the relay listens on the bridge's gateway. Not 8080, where the app may listen on every
/// address, and above 1024, as the app doesn't run as root in dev.
const RELAY_PORT: u16 = 8081;
const PROFILE: &str = "/etc/profile.d/brx.sh";
const URL_KEY: &str = "environment.BRX_URL";
const API_KEY_KEY: &str = "environment.BRX_API_KEY";
const TICK: Duration = Duration::from_secs(5);

/// Starts the relay and the loop, once Incus has its bridge. Without the system's address and a
/// token there's nothing to give the VMs.
pub fn start(incus: Incus) {
    let (Some(url), Some(key)) = (non_empty("BRXSYS_URL"), non_empty("BRXSYS_TOKEN")) else {
        tracing::warn!("BRXSYS_URL or BRXSYS_TOKEN isn't set; VMs won't reach the system");
        return;
    };
    let Some(system) = authority(&url) else {
        tracing::warn!(
            url,
            "BRXSYS_URL isn't an http:// URL; VMs won't reach the system"
        );
        return;
    };
    tokio::spawn(async move {
        let gateway = gateway(&incus).await;
        let listener = loop {
            match TcpListener::bind((gateway, RELAY_PORT)).await {
                Ok(listener) => break listener,
                Err(err) => {
                    tracing::warn!(%gateway, %err, "couldn't listen on the bridge; retrying");
                    tokio::time::sleep(TICK * 6).await;
                }
            }
        };
        let access = Access {
            url: format!("http://{gateway}:{RELAY_PORT}"),
            key,
        };
        tracing::info!(url = access.url, system, "relaying VMs to the system");
        tokio::spawn(relay(listener, system));
        keep_up(&incus, &access).await;
    });
}

/// What a VM is given.
struct Access {
    url: String,
    key: String,
}

impl Access {
    fn profile(&self) -> Bytes {
        let quote = |value: &str| format!("'{}'", value.replace('\'', r"'\''"));
        Bytes::from(format!(
            "# Written by environment-incus each time the VM starts: where the brxsys system is, and the\n\
             # key to call it and its packages with.\n\
             export BRX_URL={}\n\
             export BRX_API_KEY={}\n",
            quote(&self.url),
            quote(&self.key),
        ))
    }
}

/// `host:port` of an `http://` URL.
fn authority(url: &str) -> Option<String> {
    let rest = url.strip_prefix("http://")?;
    let authority = rest
        .split('/')
        .next()
        .filter(|authority| !authority.is_empty())?;
    Some(if authority.contains(':') {
        authority.to_owned()
    } else {
        format!("{authority}:80")
    })
}

/// The bridge's address, as the VMs see the host; waits until Incus has it.
async fn gateway(incus: &Incus) -> IpAddr {
    let mut logged = false;
    loop {
        let address = incus
            .get(&format!("/1.0/networks/{BRIDGE}"))
            .await
            .map_err(|err| err.message)
            .and_then(|network| {
                network["config"]["ipv4.address"]
                    .as_str()
                    .and_then(|cidr| cidr.split('/').next()?.parse().ok())
                    .ok_or_else(|| format!("{BRIDGE} has no IPv4 address"))
            });
        match address {
            Ok(address) => return address,
            Err(err) if !logged => {
                tracing::warn!(err, "no bridge to relay from yet; waiting");
                logged = true;
            }
            Err(_) => {}
        }
        tokio::time::sleep(TICK).await;
    }
}

/// Passes each connection on to the system. The name is looked up for each, so a new address of
/// the system's container is picked up.
async fn relay(listener: TcpListener, system: String) {
    loop {
        let (mut vm, peer) = match listener.accept().await {
            Ok(connection) => connection,
            Err(err) => {
                tracing::warn!(%err, "couldn't accept a VM's connection");
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
        };
        let system = system.clone();
        tokio::spawn(async move {
            match TcpStream::connect(&system).await {
                Ok(mut upstream) => {
                    let _ = tokio::io::copy_bidirectional(&mut vm, &mut upstream).await;
                }
                Err(err) => tracing::warn!(%peer, system, %err, "couldn't reach the system"),
            }
        });
    }
}

/// Every few seconds: sets the variables in each VM's config where they differ, and writes the
/// profile into each running VM once per boot.
async fn keep_up(incus: &Incus, access: &Access) {
    // When each running VM that has the file was started (Incus' `last_used_at`). A restart can be
    // quicker than a look, so the start time tells a new boot, not having seen the VM stopped.
    let mut written: HashMap<String, String> = HashMap::new();
    // The last error per VM, so a VM that keeps failing is logged once.
    let mut failing: HashMap<String, String> = HashMap::new();
    loop {
        if let Ok(instances) = incus.get("/1.0/instances?recursion=1").await {
            let instances = instances.as_array().map(Vec::as_slice).unwrap_or_default();
            let names: HashSet<&str> = instances
                .iter()
                .filter_map(|instance| instance["name"].as_str())
                .collect();
            written.retain(|name, _| names.contains(name.as_str()));
            failing.retain(|name, _| names.contains(name.as_str()));
            for instance in instances {
                let Some(name) = instance["name"].as_str() else {
                    continue;
                };
                let running = instance["status"] == "Running";
                let started = instance["last_used_at"].as_str().unwrap_or_default();
                if running
                    && written.get(name).is_some_and(|boot| boot == started)
                    && configured(instance, access)
                {
                    continue;
                }
                match update(incus, instance, name, running, access).await {
                    Ok(true) => {
                        tracing::info!(name, "gave the VM the system's address and key");
                        written.insert(name.to_owned(), started.to_owned());
                        failing.remove(name);
                    }
                    Ok(false) => {}
                    Err(err) => {
                        if failing.get(name) != Some(&err) {
                            tracing::debug!(name, err, "couldn't update the VM yet");
                            failing.insert(name.to_owned(), err);
                        }
                    }
                }
            }
        }
        tokio::time::sleep(TICK).await;
    }
}

fn configured(instance: &Value, access: &Access) -> bool {
    instance["config"][URL_KEY] == access.url.as_str()
        && instance["config"][API_KEY_KEY] == access.key.as_str()
}

/// Sets the config if it differs and, when it runs, writes the profile. `Ok(true)` once the file
/// is written.
async fn update(
    incus: &Incus,
    instance: &Value,
    name: &str,
    running: bool,
    access: &Access,
) -> Result<bool, String> {
    if !configured(instance, access) {
        let body = json!({ "config": { URL_KEY: access.url, API_KEY_KEY: access.key } });
        incus
            .run(
                Method::PATCH,
                &format!("/1.0/instances/{name}"),
                Some(&body),
            )
            .await
            .map_err(|err| err.message)?;
    }
    if !running {
        return Ok(false);
    }
    // Fails until the VM's agent is up.
    incus
        .write_file(name, PROFILE, access.profile(), Owner::ROOT)
        .await
        .map_err(|err| err.message)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authorities() {
        assert_eq!(
            authority("http://brxsys-system:8080").as_deref(),
            Some("brxsys-system:8080")
        );
        assert_eq!(authority("http://system/").as_deref(), Some("system:80"));
        assert_eq!(authority("https://system"), None);
        assert_eq!(authority("http://"), None);
    }

    #[test]
    fn profile_quotes_values() {
        let access = Access {
            url: "http://10.0.0.1:8081".into(),
            key: "it's".into(),
        };
        let profile = String::from_utf8(access.profile().to_vec()).unwrap();
        assert!(profile.contains("export BRX_URL='http://10.0.0.1:8081'\n"));
        assert!(profile.contains(r"export BRX_API_KEY='it'\''s'"));
    }
}
