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
