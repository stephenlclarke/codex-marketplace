use std::process::Command;

#[test]
fn startup_rejects_missing_and_insecure_identity_configuration_without_opening_a_port() {
    for (variables, expected) in [
        (vec![], "MARKETPLACE_PUBLIC_HOST"),
        (
            vec![("MARKETPLACE_PUBLIC_HOST", "mcp.example.test")],
            "MARKETPLACE_ISSUER",
        ),
        (
            vec![
                ("MARKETPLACE_PUBLIC_HOST", "mcp.example.test"),
                ("MARKETPLACE_ISSUER", "http://insecure.example"),
            ],
            "MARKETPLACE_CLIENT_IDS",
        ),
        (
            vec![
                ("MARKETPLACE_PUBLIC_HOST", "mcp.example.test"),
                ("MARKETPLACE_ISSUER", "http://insecure.example"),
                ("MARKETPLACE_CLIENT_IDS", "test-client"),
            ],
            "invalid Cognito",
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_marketplace"))
            .env_remove("MARKETPLACE_PUBLIC_HOST")
            .env_remove("MARKETPLACE_ISSUER")
            .env_remove("MARKETPLACE_CLIENT_IDS")
            .envs(variables)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains(expected));
    }
}

#[test]
fn startup_binds_passkey_enrolment_to_secure_login_origin_and_current_client() {
    use std::sync::Arc;
    struct Verifier;
    impl marketplace::auth::TokenVerifier for Verifier {
        fn verify(&self, _: &str) -> Option<marketplace::auth::Principal> {
            None
        }
    }
    let temporary = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(temporary.path(), "{}").unwrap();
    let identity = || marketplace::auth::AuthSettings {
        issuer: "https://cognito-idp.eu-north-1.amazonaws.com/pool".into(),
        resource: "https://mcp.example.test/mcp".into(),
        scope: "read".into(),
        client_ids: ["current-client".into()].into(),
    };
    for login in [
        "http://login.example.test",
        "https://user:password@login.example.test",
        "https://login.example.test:8443",
        "https://login.example.test/wrong-path",
        "https://login.example.test/?redirect=elsewhere",
        "https://login.example.test/#fragment",
    ] {
        assert!(
            marketplace::Config::load_with_login(
                temporary.path(),
                "mcp.example.test".into(),
                Arc::new(Verifier),
                identity(),
                login
            )
            .is_err()
        );
    }
    let config = marketplace::Config::load_with_login(
        temporary.path(),
        "mcp.example.test".into(),
        Arc::new(Verifier),
        identity(),
        "https://login.example.test",
    )
    .unwrap();
    let url = reqwest::Url::parse(&config.enrolment_uri).unwrap();
    assert_eq!(url.path(), "/passkeys/add");
    let parameters = url
        .query_pairs()
        .collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(parameters["client_id"], "current-client");
    assert_eq!(
        parameters["redirect_uri"],
        "https://mcp.example.test/connect.codex"
    );
    let mut missing = identity();
    missing.client_ids.clear();
    assert!(
        marketplace::Config::load_with_login(
            temporary.path(),
            "mcp.example.test".into(),
            Arc::new(Verifier),
            missing,
            "https://login.example.test"
        )
        .is_err()
    );
}
