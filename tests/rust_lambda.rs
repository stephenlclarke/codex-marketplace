use axum::{
    Router,
    extract::Extension,
    http::{HeaderMap, StatusCode},
    routing::get,
};
use marketplace::{
    audit::TransportIdentity,
    lambda::{self, Origin},
};
use serde_json::json;
use std::{
    sync::Arc,
    time::{Duration, SystemTime},
};

fn origin() -> Origin {
    Origin::new(
        "a".repeat(48),
        "mcp.example.test".into(),
        "api123".into(),
        "426770175389".into(),
        "b".repeat(64),
    )
    .unwrap()
}
fn event(secret: Option<&str>) -> lambda_http::Request {
    let mut value = json!({"version":"2.0","routeKey":"GET /health","rawPath":"/health","rawQueryString":"","headers":{"host":"origin.example.test","x-forwarded-for":"192.0.2.99, 203.0.113.8, 198.51.100.2","authorization":"Bearer test-client-credential"},"requestContext":{"accountId":"426770175389","apiId":"api123","domainName":"origin.example.test","domainPrefix":"origin","http":{"method":"GET","path":"/health","protocol":"HTTP/1.1","sourceIp":"198.51.100.2","userAgent":"test"},"requestId":"gateway-test-123","routeKey":"GET /health","stage":"$default","time":"08/Dec/2026:00:00:00 +0000","timeEpoch":0},"isBase64Encoded":false});
    if let Some(secret) = secret {
        value["headers"]["x-marketplace-origin"] = json!(secret);
    }
    lambda_http::request::from_reader(serde_json::to_vec(&value).unwrap().as_slice()).unwrap()
}
#[tokio::test]
async fn unsigned_direct_api_requests_and_manufactured_context_are_rejected() {
    for secret in [None, Some("wrong-secret")] {
        let response = lambda::dispatch(Router::new(), &origin(), event(secret))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }
    let mut request = event(Some(&"a".repeat(48)));
    request.extensions_mut().clear();
    let response = lambda::dispatch(Router::new(), &origin(), request)
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}
#[tokio::test]
async fn origin_adaptation_preserves_bearer_and_uses_last_verified_viewer() {
    let app = Router::new().route(
        "/health",
        get(
            |Extension(identity): Extension<TransportIdentity>, headers: HeaderMap| async move {
                assert_eq!(identity.request_id, "gateway-test-123");
                assert_eq!(identity.source_ip.to_string(), "203.0.113.8");
                assert_eq!(headers["host"], "mcp.example.test");
                assert_eq!(headers["authorization"], "Bearer test-client-credential");
                assert!(!headers.contains_key("x-marketplace-origin"));
                assert!(!headers.contains_key("x-forwarded-for"));
                "ok"
            },
        ),
    );
    let response = lambda::dispatch(app, &origin(), event(Some(&"a".repeat(48))))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["x-marketplace-release"], "b".repeat(64));
}
#[test]
fn origin_configuration_fails_closed_and_ssm_uses_role_signing() {
    assert!(
        Origin::new(
            "short".into(),
            "mcp.example.test".into(),
            "api123".into(),
            "426770175389".into(),
            "b".repeat(64)
        )
        .is_err()
    );
    assert!(
        Origin::new(
            "a".repeat(48),
            "mcp.example.test".into(),
            "bad/api".into(),
            "426770175389".into(),
            "b".repeat(64)
        )
        .is_err()
    );
    let credentials = aws_credential_types::Credentials::new(
        "test-access-id",
        "example-secret-value",
        Some("example-session-value".into()),
        None,
        "test-fixture",
    );
    let request = lambda::sign_parameter_request(
        credentials.clone(),
        "eu-north-1",
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000),
    )
    .unwrap();
    assert_eq!(request.uri(), "https://ssm.eu-north-1.amazonaws.com/");
    assert!(
        request.headers()["authorization"]
            .to_str()
            .unwrap()
            .starts_with("AWS4-HMAC-SHA256 ")
    );
    assert_eq!(
        request.headers()["x-amz-security-token"],
        "example-session-value"
    );
    assert_eq!(request.headers()["x-amz-target"], "AmazonSSM.GetParameter");
    let body: serde_json::Value = serde_json::from_slice(request.body()).unwrap();
    assert_eq!(
        body,
        json!({"Name":"/personal-marketplace/github-app","WithDecryption":true})
    );
    assert!(!request.uri().to_string().contains("example-secret-value"));
    assert!(
        lambda::sign_parameter_request(credentials, "other-region", SystemTime::now()).is_err()
    );
}
#[tokio::test]
async fn real_mcp_router_works_statelessly_through_gateway_events() {
    struct Verifier;
    impl marketplace::auth::TokenVerifier for Verifier {
        fn verify(&self, token: &str) -> Option<marketplace::auth::Principal> {
            (token == "test-client-credential").then(|| marketplace::auth::Principal {
                subject: "test-subject".into(),
                username: "test-reader".into(),
                client_id: "test-client".into(),
            })
        }
    }
    struct Audit;
    impl marketplace::audit::AuditSink for Audit {
        fn record(&self, event: &marketplace::audit::AuditEvent) -> bool {
            assert_eq!(event.source_ip.unwrap().to_string(), "203.0.113.8");
            assert_eq!(event.request_id, "gateway-test-123");
            true
        }
    }
    let catalogue = marketplace::catalogue::Catalogue::from_reader(b"{}".as_slice()).unwrap();
    let config = marketplace::Config {
        catalogue: Arc::new(catalogue),
        hostname: "mcp.example.test".into(),
        enrolment_uri: "https://login.example.test/passkeys/add".into(),
        proposals: None,
        verifier: Arc::new(Verifier),
        audit: Arc::new(Audit),
        identity: marketplace::auth::AuthSettings {
            issuer: "https://cognito-idp.eu-north-1.amazonaws.com/eu-north-1_test".into(),
            client_ids: ["test-client".into()].into(),
            scope: "https://mcp.example.test/mcp/read".into(),
            resource: "https://mcp.example.test/mcp".into(),
        },
    };
    let router = marketplace::router(config, tokio_util::sync::CancellationToken::new()).unwrap();
    let mut request = event(Some(&"a".repeat(48)));
    *request.method_mut() = axum::http::Method::POST;
    *request.uri_mut() = "/mcp".parse().unwrap();
    request
        .headers_mut()
        .insert("content-type", "application/json".parse().unwrap());
    request.headers_mut().insert(
        "accept",
        "application/json, text/event-stream".parse().unwrap(),
    );
    *request.body_mut()=lambda_http::Body::Text(json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"gateway-regression","version":"1"}}}).to_string());
    let response = lambda::dispatch(router, &origin(), request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(!response.headers().contains_key("mcp-session-id"));
}
