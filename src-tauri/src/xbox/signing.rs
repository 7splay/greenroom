//! Xbox Live request signing (`Signature` header) and PKCE.
//!
//! Matches OpenXbox xbox-webapi-python `common/request_signer.py` and unknownskl/xal-node `xal.ts`.

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use url::Url;

pub const POLICY_VERSION: u32 = 1;
pub const MAX_BODY_BYTES: usize = 8192;

/// Seconds between 1601-01-01 (FILETIME epoch) and 1970-01-01.
const FILETIME_EPOCH_OFFSET: f64 = 11_644_473_600.0;

pub struct RequestSigner {
    key: SigningKey,
}

impl RequestSigner {
    /// Fresh random P-256 key.
    pub fn generate() -> Self {
        loop {
            let mut bytes = [0u8; 32];
            getrandom::fill(&mut bytes).expect("OS random source unavailable");
            if let Ok(key) = SigningKey::from_slice(&bytes) {
                return Self { key };
            }
        }
    }

    /// Key from its raw 32-byte private scalar.
    pub fn from_scalar(bytes: &[u8]) -> Result<Self, String> {
        SigningKey::from_slice(bytes)
            .map(|key| Self { key })
            .map_err(|_| "Saved device key is invalid.".to_string())
    }

    pub fn scalar(&self) -> Vec<u8> {
        self.key.to_bytes().to_vec()
    }

    /// JWK proof key sent with device-token and SISU authorize requests.
    pub fn proof_key(&self) -> Value {
        let point = self.key.verifying_key().to_sec1_bytes(); // 0x04 || x || y
        json!({
            "use": "sig", "alg": "ES256", "kty": "EC", "crv": "P-256",
            "x": URL_SAFE_NO_PAD.encode(&point[1..33]),
            "y": URL_SAFE_NO_PAD.encode(&point[33..65]),
        })
    }

    /// Base64 of version (4) + FILETIME (8) + raw ECDSA P-256 r||s (64).
    pub fn signature(
        &self,
        method: &str,
        url: &Url,
        authorization: &str,
        body: &[u8],
        unix_seconds: f64,
    ) -> String {
        let mut path_and_query = url.path().to_string();
        if path_and_query.is_empty() {
            path_and_query.push('/');
        }
        if let Some(query) = url.query().filter(|q| !q.is_empty()) {
            path_and_query.push('?');
            path_and_query.push_str(query);
        }
        let timestamp = filetime(unix_seconds);
        let message = data_to_sign(method, &path_and_query, authorization, body, timestamp);
        let signature: Signature = self.key.sign(&message);
        let mut header = Vec::with_capacity(76);
        header.extend_from_slice(&POLICY_VERSION.to_be_bytes());
        header.extend_from_slice(&timestamp.to_be_bytes());
        header.extend_from_slice(&signature.to_bytes());
        STANDARD.encode(header)
    }
}

/// Windows FILETIME: 100 ns intervals since 1601-01-01 UTC.
pub fn filetime(unix_seconds: f64) -> u64 {
    ((unix_seconds + FILETIME_EPOCH_OFFSET) * 10_000_000.0) as u64
}

pub fn data_to_sign(
    method: &str,
    path_and_query: &str,
    authorization: &str,
    body: &[u8],
    timestamp: u64,
) -> Vec<u8> {
    let mut data = Vec::with_capacity(64 + body.len().min(MAX_BODY_BYTES));
    data.extend_from_slice(&POLICY_VERSION.to_be_bytes());
    data.push(0);
    data.extend_from_slice(&timestamp.to_be_bytes());
    data.push(0);
    data.extend_from_slice(method.to_uppercase().as_bytes());
    data.push(0);
    data.extend_from_slice(path_and_query.as_bytes());
    data.push(0);
    data.extend_from_slice(authorization.as_bytes());
    data.push(0);
    data.extend_from_slice(&body[..body.len().min(MAX_BODY_BYTES)]);
    data.push(0);
    data
}

/// PKCE verifier and S256 challenge.
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

impl Pkce {
    pub fn new() -> Self {
        Self::from_verifier(random_token(32))
    }
    pub fn from_verifier(verifier: String) -> Self {
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        Self { verifier, challenge }
    }
}

impl Default for Pkce {
    fn default() -> Self {
        Self::new()
    }
}

/// URL-safe random string from `bytes` random bytes.
pub fn random_token(bytes: usize) -> String {
    let mut buffer = vec![0u8; bytes];
    getrandom::fill(&mut buffer).expect("OS random source unavailable");
    URL_SAFE_NO_PAD.encode(buffer)
}

#[cfg(test)]
mod tests {
    //! Golden values from OpenXbox xbox-webapi-python `tests/test_request_signer.py`
    //! (public fixture key `tests/data/test_signing_key.pem`, timestamp 1586999965).
    use super::*;
    use p256::ecdsa::signature::Verifier;

    const FIXTURE_KEY: &str = "e6ebe4856d07e0d0727db9f91f67e0afc4c945126d5bf120963b5a155e10b52e";
    const FIXTURE_TIME: f64 = 1_586_999_965.0;
    const AUTH: &str = "XBL3.0 x=userid;jsonwebtoken";

    fn fixture() -> RequestSigner {
        RequestSigner::from_scalar(&hex::decode(FIXTURE_KEY).unwrap()).unwrap()
    }

    fn reference_message() -> Vec<u8> {
        data_to_sign(
            "POST",
            "/path?query=1",
            AUTH,
            b"thebodygoeshere",
            filetime(FIXTURE_TIME),
        )
    }

    #[test]
    fn proof_key_matches_reference() {
        assert_eq!(
            fixture().proof_key(),
            json!({
                "crv": "P-256", "alg": "ES256", "use": "sig", "kty": "EC",
                "x": "OKyCQ9qH5U4lZcS0c5_LxIyKvOpKe0l3x4Eg5OgDbzc",
                "y": "syjS0YE9vH3eBat61P9TkCpseo0qtL0weQKP-PJtIho"
            })
        );
    }

    #[test]
    fn data_to_sign_matches_reference() {
        let data = reference_message();
        assert_eq!(
            hex::encode(&data),
            "000000010001d6138d10f7cc8000504f5354002f706174683f71756572793d310058424c332e3020783d7573657269643b6a736f6e776562746f6b656e00746865626f6479676f65736865726500"
        );
        assert_eq!(
            hex::encode(Sha256::digest(&data)),
            "f7d61b6f8d4dcd86da1aa8553f0ee7c15450811e7cd2759364e22f67d853ff50"
        );
    }

    #[test]
    fn reference_signature_verifies_with_fixture_key() {
        let header = STANDARD
            .decode("AAAAAQHWE40Q98yAFe3R7GuZfvGA350cH7hWgg4HIHjaD9lGYiwxki6bNyGnB8dMEIfEmBiuNuGUfWjY5lL2h44X/VMGOkPIezVb7Q==")
            .unwrap();
        assert_eq!(header.len(), 76);
        let signature = Signature::from_slice(&header[12..]).unwrap();
        fixture()
            .key
            .verifying_key()
            .verify(&reference_message(), &signature)
            .unwrap();
    }

    #[test]
    fn our_signature_header_layout_and_validity() {
        let signer = fixture();
        let url = Url::parse("https://example.invalid/path?query=1").unwrap();
        let header = STANDARD
            .decode(signer.signature("post", &url, AUTH, b"thebodygoeshere", FIXTURE_TIME))
            .unwrap();
        assert_eq!(header.len(), 76);
        assert_eq!(
            &header[..12],
            &[0, 0, 0, 1, 0x01, 0xd6, 0x13, 0x8d, 0x10, 0xf7, 0xcc, 0x80]
        );
        let signature = Signature::from_slice(&header[12..]).unwrap();
        signer
            .key
            .verifying_key()
            .verify(&reference_message(), &signature)
            .unwrap();
    }

    #[test]
    fn body_is_capped_at_policy_limit() {
        let data = data_to_sign("POST", "/", "", &vec![0x41; 9000], 0);
        assert_eq!(data.len(), 4 + 1 + 8 + 1 + 4 + 1 + 1 + 1 + 1 + MAX_BODY_BYTES + 1);
    }

    #[test]
    fn scalar_round_trip() {
        let signer = RequestSigner::generate();
        let again = RequestSigner::from_scalar(&signer.scalar()).unwrap();
        assert_eq!(signer.proof_key(), again.proof_key());
        assert!(RequestSigner::from_scalar(&[0u8; 32]).is_err());
    }

    #[test]
    fn pkce_uses_s256_base64url() {
        let pkce = Pkce::from_verifier("dBjftJeZ4CVP-mJ92BVKY-qJ3y8DW8tXV2wS34bFwww".into());
        assert_eq!(pkce.challenge, "pnOtIYl53nuvrI4OdqyiBiTvLe7ViG6HrMEEUOYYfoA");
        let random = Pkce::new();
        assert!(random.verifier.len() >= 43);
        assert!(!random.verifier.contains(['=', '+', '/']));
    }
}
