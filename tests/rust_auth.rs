use jsonwebtoken::{
    Algorithm, EncodingKey, Header, encode,
    jwk::{Jwk, JwkSet},
};
use marketplace::auth::{AuthSettings, CognitoVerifier, TokenVerifier};
use serde_json::{Value, json};
use std::{
    process::Command,
    sync::OnceLock,
    time::{SystemTime, UNIX_EPOCH},
};

fn signing_key() -> &'static EncodingKey {
    static KEY: OnceLock<EncodingKey> = OnceLock::new();
    KEY.get_or_init(|| {
        // Generate ephemeral test-only keys; no private fixture is committed.
        let directory = tempfile::tempdir().unwrap();
        let private = directory.path().join("key.pem");
        let generated = Command::new("openssl")
            .args(["genrsa", "-traditional", "-out"])
            .arg(&private)
            .arg("2048")
            .output()
            .unwrap();
        assert!(generated.status.success());
        let result = Command::new("openssl")
            .args(["rsa", "-traditional", "-outform", "DER", "-in"])
            .arg(&private)
            .output()
            .unwrap();
        assert!(result.status.success());
        EncodingKey::from_rsa_der(&result.stdout)
    })
}
fn settings() -> AuthSettings {
    AuthSettings {
        issuer: "https://cognito-idp.eu-north-1.amazonaws.com/eu-north-1_test".into(),
        client_ids: ["test-client".into()].into(),
        scope: "https://mcp.example.test/mcp/read".into(),
        resource: "https://mcp.example.test/mcp".into(),
    }
}
fn verifier() -> CognitoVerifier {
    let mut jwk = Jwk::from_encoding_key(signing_key(), Algorithm::RS256).unwrap();
    jwk.common.key_id = Some("test-key".into());
    CognitoVerifier::from_jwks(settings(), JwkSet { keys: vec![jwk] }).unwrap()
}
fn claims() -> Value {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    json!({"sub":"owner-subject","username":"owner","client_id":"test-client","token_use":"access","iss":settings().issuer,"aud":settings().resource,"scope":settings().scope,"iat":now,"exp":now+300,"cognito:groups":["marketplace-readers"]})
}
fn token(claims: &Value) -> String {
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some("test-key".into());
    encode(&header, claims, signing_key()).unwrap()
}
#[test]
fn valid_signed_resource_bound_access_token_identifies_the_user() {
    let principal = verifier().verify(&token(&claims())).unwrap();
    assert_eq!(principal.subject, "owner-subject");
    assert_eq!(principal.username, "owner");
    assert_eq!(principal.client_id, "test-client");
}
#[test]
fn rejects_tampering_wrong_issuer_audience_client_scope_and_user_permissions() {
    let verifier = verifier();
    for (field, value) in [
        ("iss", json!("https://evil.test")),
        ("aud", json!("https://other.example/mcp")),
        ("client_id", json!("unregistered")),
        ("scope", json!("openid")),
        ("token_use", json!("id")),
        ("sub", json!("")),
        ("username", json!("")),
        ("cognito:groups", json!([])),
        ("iat", json!(u64::MAX)),
        ("exp", json!(1)),
    ] {
        let mut claims = claims();
        claims[field] = value;
        assert!(
            verifier.verify(&token(&claims)).is_none(),
            "accepted {field}"
        );
    }
    for field in ["exp", "iat", "aud", "iss", "sub", "scope"] {
        let mut claims = claims();
        claims.as_object_mut().unwrap().remove(field);
        assert!(
            verifier.verify(&token(&claims)).is_none(),
            "accepted missing {field}"
        );
    }
    let mut claims = claims();
    claims["exp"] = json!(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
            + 3600
    );
    assert!(verifier.verify(&token(&claims)).is_none());
    let signed = token(&claims);
    let mut bytes = signed.into_bytes();
    let n = bytes.len();
    bytes[n - 10] = if bytes[n - 10] == b'a' { b'b' } else { b'a' };
    assert!(
        verifier
            .verify(&String::from_utf8(bytes).unwrap())
            .is_none()
    );
}
#[test]
fn rejects_algorithm_confusion_unknown_keys_and_malformed_tokens() {
    let verifier = verifier();
    for token in ["invalid".to_owned(), "a".repeat(16385)] {
        assert!(verifier.verify(&token).is_none());
    }
    let header = Header::new(Algorithm::HS256);
    let key = EncodingKey::from_secret(&[42; 64]).unwrap();
    assert!(
        verifier
            .verify(&encode(&header, &claims(), &key).unwrap())
            .is_none()
    );
    for kid in [None, Some("unknown".into())] {
        let mut header = Header::new(Algorithm::RS256);
        header.kid = kid;
        assert!(
            verifier
                .verify(&encode(&header, &claims(), signing_key()).unwrap())
                .is_none()
        );
    }
}
#[test]
fn invalid_identity_configuration_fails_closed() {
    let empty = JwkSet { keys: vec![] };
    assert!(CognitoVerifier::from_jwks(settings(), empty).is_err());
    for issuer in [
        "http://cognito-idp.eu-north-1.amazonaws.com/pool",
        "https://cognito-idp.eu-north-1.amazonaws.com.evil.test/pool",
        "https://evil.test/pool",
        "https://user@cognito-idp.eu-north-1.amazonaws.com/pool",
        "https://cognito-idp.eu-north-1.amazonaws.com/pool?query=1",
        "not a URL",
    ] {
        let mut settings = settings();
        settings.issuer = issuer.into();
        assert!(CognitoVerifier::from_jwks(settings, JwkSet { keys: vec![] }).is_err());
    }
    let mut settings = settings();
    settings.client_ids.clear();
    assert!(CognitoVerifier::from_jwks(settings, JwkSet { keys: vec![] }).is_err());
}
