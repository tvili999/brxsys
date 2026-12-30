//! Sending one Web Push message (RFC 8030) to a device's push service: the payload encrypted for
//! the device (RFC 8291, `aes128gcm` of RFC 8188) and signed for the push service with the
//! system's VAPID key (RFC 8292).

use std::time::Duration;

use aes_gcm::{Aes128Gcm, KeyInit, Nonce, aead::Aead};
use hkdf::Hkdf;
use p256::{PublicKey, SecretKey, ecdh, elliptic_curve::sec1::ToEncodedPoint};
use sha2::Sha256;

use super::Vapid;

/// How long the push service keeps a message for a device that's offline: a day, then it's
/// dropped.
const TTL: &str = "86400";

/// The record size in the header. The whole message is one record, so it only has to be larger
/// than it.
const RECORD_SIZE: u32 = 4096;

/// The header before the ciphertext: salt (16), record size (4), key id length (1) and the key id,
/// the uncompressed sender public key (65).
const HEADER_LEN: usize = 16 + 4 + 1 + 65;

/// Push services take bodies up to 4096 bytes.
const MAX_BODY_LEN: usize = 4096;

/// The largest payload that fits: the body less the header, the record's padding delimiter and
/// AES-GCM's tag.
pub const MAX_PAYLOAD_LEN: usize = MAX_BODY_LEN - HEADER_LEN - 1 - 16;

/// A device's subscription, as registered: its push service URL and keys.
pub struct Subscription {
    pub endpoint: String,
    /// The browser's P-256 public key, an uncompressed point.
    pub p256dh: Vec<u8>,
    /// The browser's auth secret.
    pub auth: Vec<u8>,
}

/// How a push went.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The push service accepted it.
    Delivered,
    /// The subscription is gone (404/410): the device should be deleted.
    Gone,
    /// Anything else: an error answer, a timeout, a connection failure, bad stored keys.
    Failed(String),
}

/// Encrypts `payload` for `subscription` and posts it to its push service, waiting at most
/// `timeout` for the answer.
pub async fn send(
    client: &reqwest::Client,
    vapid: &Vapid,
    subscription: &Subscription,
    payload: &[u8],
    timeout: Duration,
) -> Outcome {
    let url = match reqwest::Url::parse(&subscription.endpoint) {
        Ok(url) => url,
        Err(err) => return Outcome::Failed(format!("bad endpoint: {err}")),
    };
    let body = match encrypt(payload, &subscription.p256dh, &subscription.auth) {
        Ok(body) => body,
        Err(err) => return Outcome::Failed(err),
    };
    let response = client
        .post(url.clone())
        .timeout(timeout)
        .header("TTL", TTL)
        .header("Urgency", "high")
        .header("Content-Encoding", "aes128gcm")
        .header("Content-Type", "application/octet-stream")
        .header("Authorization", vapid.authorization(&url))
        .body(body)
        .send()
        .await;
    match response {
        Ok(response) if response.status().is_success() => Outcome::Delivered,
        Ok(response) if matches!(response.status().as_u16(), 404 | 410) => Outcome::Gone,
        Ok(response) => {
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            let text: String = text.chars().take(200).collect();
            Outcome::Failed(format!("the push service answered {status}: {text}"))
        }
        Err(err) if err.is_timeout() => Outcome::Failed("the push service timed out".into()),
        Err(err) => Outcome::Failed(format!("sending failed: {err}")),
    }
}

/// Encrypts a payload for a browser (RFC 8291): an ECDH secret between a fresh key pair and the
/// browser's key, mixed with its auth secret, keys AES-128-GCM over the payload as a single
/// `aes128gcm` record.
pub fn encrypt(payload: &[u8], p256dh: &[u8], auth: &[u8]) -> Result<Vec<u8>, String> {
    if payload.len() > MAX_PAYLOAD_LEN {
        return Err(format!(
            "the payload is {} bytes, more than {MAX_PAYLOAD_LEN}",
            payload.len()
        ));
    }
    let browser_key =
        PublicKey::from_sec1_bytes(p256dh).map_err(|_| "the device's p256dh is not a key")?;
    let browser_point = browser_key.to_encoded_point(false);

    let server_key = random_secret_key();
    let server_point = server_key.public_key().to_encoded_point(false);
    let shared = ecdh::diffie_hellman(server_key.to_nonzero_scalar(), browser_key.as_affine());

    // IKM = HKDF(auth, ecdh_secret, "WebPush: info" || 0x00 || ua_public || as_public)
    let mut key_info = b"WebPush: info\0".to_vec();
    key_info.extend_from_slice(browser_point.as_bytes());
    key_info.extend_from_slice(server_point.as_bytes());
    let mut ikm = [0u8; 32];
    Hkdf::<Sha256>::new(Some(auth), shared.raw_secret_bytes())
        .expand(&key_info, &mut ikm)
        .map_err(|err| err.to_string())?;

    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).map_err(|err| err.to_string())?;
    let prk = Hkdf::<Sha256>::new(Some(&salt), &ikm);
    let mut cek = [0u8; 16];
    prk.expand(b"Content-Encoding: aes128gcm\0", &mut cek)
        .map_err(|err| err.to_string())?;
    let mut nonce = [0u8; 12];
    prk.expand(b"Content-Encoding: nonce\0", &mut nonce)
        .map_err(|err| err.to_string())?;

    // The last (and only) record ends with the delimiter 0x02, and no padding.
    let mut record = payload.to_vec();
    record.push(2);
    let ciphertext = Aes128Gcm::new_from_slice(&cek)
        .map_err(|err| err.to_string())?
        .encrypt(&Nonce::from(nonce), record.as_slice())
        .map_err(|err| err.to_string())?;

    let mut body = Vec::with_capacity(HEADER_LEN + ciphertext.len());
    body.extend_from_slice(&salt);
    body.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    body.push(server_point.len() as u8);
    body.extend_from_slice(server_point.as_bytes());
    body.extend_from_slice(&ciphertext);
    Ok(body)
}

fn random_secret_key() -> SecretKey {
    loop {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).expect("failed to read OS randomness");
        // Zero and values at or above the curve's order aren't keys; that's about 1 in 2^32.
        if let Ok(key) = SecretKey::from_slice(&bytes) {
            return key;
        }
    }
}

/// Decrypts what [`encrypt`] made, as the browser does: for the tests.
#[cfg(test)]
pub fn decrypt(body: &[u8], browser_key: &SecretKey, auth: &[u8]) -> Vec<u8> {
    let salt = &body[..16];
    assert_eq!(&body[16..20], &RECORD_SIZE.to_be_bytes());
    assert_eq!(body[20], 65);
    let server_point = &body[21..HEADER_LEN];
    let server_key = PublicKey::from_sec1_bytes(server_point).unwrap();
    let shared = ecdh::diffie_hellman(browser_key.to_nonzero_scalar(), server_key.as_affine());

    let mut key_info = b"WebPush: info\0".to_vec();
    key_info.extend_from_slice(browser_key.public_key().to_encoded_point(false).as_bytes());
    key_info.extend_from_slice(server_point);
    let mut ikm = [0u8; 32];
    Hkdf::<Sha256>::new(Some(auth), shared.raw_secret_bytes())
        .expand(&key_info, &mut ikm)
        .unwrap();
    let prk = Hkdf::<Sha256>::new(Some(salt), &ikm);
    let mut cek = [0u8; 16];
    prk.expand(b"Content-Encoding: aes128gcm\0", &mut cek)
        .unwrap();
    let mut nonce = [0u8; 12];
    prk.expand(b"Content-Encoding: nonce\0", &mut nonce)
        .unwrap();
    let mut record = Aes128Gcm::new_from_slice(&cek)
        .unwrap()
        .decrypt(&Nonce::from(nonce), &body[HEADER_LEN..])
        .unwrap();
    assert_eq!(record.pop(), Some(2), "the last record's delimiter");
    record
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rustls::{
        NamedGroup, ProtocolVersion, SupportedProtocolVersion,
        crypto::{SupportedKxGroup, aws_lc_rs},
        version::{TLS12, TLS13},
    };
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    use super::*;
    use crate::db;

    /// Sends a push to a TLS server that accepts only `group` and `version`, and returns how it
    /// went with what the server negotiated.
    async fn push_over_tls(
        group: &'static dyn SupportedKxGroup,
        version: &'static SupportedProtocolVersion,
    ) -> (Outcome, Option<(NamedGroup, ProtocolVersion)>) {
        let cert = rcgen::generate_simple_self_signed(["localhost".to_owned()]).unwrap();
        let provider = rustls::crypto::CryptoProvider {
            kx_groups: vec![group],
            ..aws_lc_rs::default_provider()
        };
        let key = rustls::pki_types::PrivateKeyDer::try_from(cert.signing_key.serialize_der());
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(provider))
            .with_protocol_versions(&[version])
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert.cert.der().clone()], key.unwrap())
            .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
            let mut tls = acceptor.accept(tcp).await.ok()?;
            let session = tls.get_ref().1;
            let negotiated = (
                session.negotiated_key_exchange_group().unwrap().name(),
                session.protocol_version().unwrap(),
            );
            let mut request = Vec::new();
            while !request.windows(4).any(|end| end == b"\r\n\r\n") {
                assert_ne!(tls.read_buf(&mut request).await.unwrap(), 0);
            }
            tls.write_all(b"HTTP/1.1 201 Created\r\nContent-Length: 0\r\n\r\n")
                .await
                .unwrap();
            // The rest of the request, until the client is done.
            let _ = tls.read_to_end(&mut request).await;
            Some(negotiated)
        });

        let root = reqwest::Certificate::from_der(cert.cert.der()).unwrap();
        let client = super::super::http_client()
            .tls_certs_only([root])
            .build()
            .unwrap();
        let browser_key = SecretKey::from_slice(&[7; 32]).unwrap();
        let subscription = Subscription {
            endpoint: format!("https://localhost:{port}/push"),
            p256dh: browser_key
                .public_key()
                .to_encoded_point(false)
                .as_bytes()
                .to_vec(),
            auth: vec![9; 16],
        };
        let temp = tempfile::tempdir().unwrap();
        let db = db::connect(&temp.path().join("db.sqlite")).await.unwrap();
        db::migrate(&db).await.unwrap();
        let vapid = Vapid::load(&db).await.unwrap();
        let timeout = Duration::from_secs(10);
        let outcome = send(&client, &vapid, &subscription, b"hello", timeout).await;
        drop(client);
        (outcome, server.await.unwrap())
    }

    #[tokio::test]
    async fn reaches_a_server_with_only_post_quantum_key_exchange() {
        let (outcome, negotiated) =
            push_over_tls(aws_lc_rs::kx_group::X25519MLKEM768, &TLS13).await;
        assert_eq!(outcome, Outcome::Delivered);
        let expected = (NamedGroup::X25519MLKEM768, ProtocolVersion::TLSv1_3);
        assert_eq!(negotiated, Some(expected));
    }

    #[tokio::test]
    async fn reaches_servers_with_only_classical_key_exchange() {
        for (group, version) in [
            (aws_lc_rs::kx_group::X25519, &TLS13),
            (aws_lc_rs::kx_group::SECP256R1, &TLS13),
            (aws_lc_rs::kx_group::SECP256R1, &TLS12),
        ] {
            let (outcome, negotiated) = push_over_tls(group, version).await;
            assert_eq!(outcome, Outcome::Delivered, "{group:?} {version:?}");
            assert_eq!(negotiated, Some((group.name(), version.version)));
        }
    }

    /// RFC 8291's example (section 5), with its fixed sender key and salt put in.
    #[test]
    fn decrypts_rfc_8291s_example() {
        use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
        let decode = |text: &str| URL_SAFE_NO_PAD.decode(text).unwrap();
        let body = decode(
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN",
        );
        let browser_key =
            SecretKey::from_slice(&decode("q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94")).unwrap();
        let auth = decode("BTBZMqHH6r4Tts7J_aSIgg");
        assert_eq!(
            decrypt(&body, &browser_key, &auth),
            b"When I grow up, I want to be a watermelon"
        );
    }

    #[test]
    fn encrypts_for_the_browser_key_only() {
        let browser_key = SecretKey::from_slice(&[7; 32]).unwrap();
        let point = browser_key.public_key().to_encoded_point(false);
        let auth = [9u8; 16];
        let body = encrypt(b"hello", point.as_bytes(), &auth).unwrap();
        assert_eq!(body.len(), HEADER_LEN + 5 + 1 + 16);
        assert_eq!(decrypt(&body, &browser_key, &auth), b"hello");
        // Each message has its own key and salt.
        assert_ne!(encrypt(b"hello", point.as_bytes(), &auth).unwrap(), body);

        let full = vec![b'x'; MAX_PAYLOAD_LEN];
        assert_eq!(
            encrypt(&full, point.as_bytes(), &auth).unwrap().len(),
            MAX_BODY_LEN
        );
        assert!(encrypt(&[b'x'; MAX_PAYLOAD_LEN + 1], point.as_bytes(), &auth).is_err());
        assert!(encrypt(b"hello", &[4; 65], &auth).is_err());
    }
}
