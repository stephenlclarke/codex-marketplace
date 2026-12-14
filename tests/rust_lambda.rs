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
    let mut value = json!({"version":"2.0","routeKey":"GET /health","rawPath":"/health","rawQueryString":"","headers":{"host":"origin.example.test","x-forwarded-for":"192.0.2.99, 203.0.113.8, 198.51.100.2","authorization":"Bearer test-client-credential"},"requestContext":{"accountId":"426770175389","apiId":"api123","domainName":"origin.example.test","domainPrefix":"origin","http":{"method":"GET","path":"/health","protocol":"HTTP/1.1","sourceIp":"203.0.113.8","userAgent":"test"},"requestId":"gateway-test-123","routeKey":"GET /health","stage":"$default","time":"08/Dec/2026:00:00:00 +0000","timeEpoch":0},"isBase64Encoded":false});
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
async fn origin_adaptation_preserves_bearer_and_uses_gateway_client_address() {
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

#[tokio::test]
async fn parameter_intake_is_signed_bounded_and_rejects_invalid_configuration() {
    use axum::{extract::State, response::IntoResponse, routing::post};
    let contents = Arc::new(std::sync::Mutex::new((StatusCode::OK, "{}".to_string())));
    async fn handler(
        State(state): State<Arc<std::sync::Mutex<(StatusCode, String)>>>,
        headers: HeaderMap,
    ) -> axum::response::Response {
        assert!(
            headers["authorization"]
                .to_str()
                .unwrap()
                .starts_with("AWS4-HMAC-SHA256 ")
        );
        assert_eq!(headers["x-amz-target"], "AmazonSSM.GetParameter");
        let (status, body) = state.lock().unwrap().clone();
        (status, body).into_response()
    }
    let app = Router::new()
        .route("/", post(handler))
        .with_state(contents.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let request = || {
        let credentials = aws_credential_types::Credentials::new(
            "fixture",
            "fixture",
            Some("fixture".into()),
            None,
            "fixture",
        );
        let mut request =
            lambda::sign_parameter_request(credentials, "eu-north-1", SystemTime::now()).unwrap();
        *request.uri_mut() = format!("http://{address}/").parse().unwrap();
        request
    };
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    for (status, body) in [
        (StatusCode::FORBIDDEN, "denied".into()),
        (StatusCode::OK, "x".repeat(32769)),
        (StatusCode::OK, "invalid-json".into()),
        (StatusCode::OK, "{}".into()),
        (
            StatusCode::OK,
            json!({"Parameter":{"Value":"invalid-app"}}).to_string(),
        ),
    ] {
        *contents.lock().unwrap() = (status, body);
        assert!(lambda::fetch_parameter(&client, request()).await.is_err());
    }
    let pem = tokio::task::spawn_blocking(|| {
        std::process::Command::new("openssl")
            .args(["genrsa", "2048"])
            .output()
    })
    .await
    .unwrap()
    .unwrap();
    assert!(pem.status.success());
    let app = json!({"app_id":1,"installation_id":2,"private_key":String::from_utf8(pem.stdout).unwrap()});
    *contents.lock().unwrap() = (
        StatusCode::OK,
        json!({"Parameter":{"Value":app.to_string()}}).to_string(),
    );
    assert!(lambda::fetch_parameter(&client, request()).await.is_ok());
    task.abort();
}

#[tokio::test]
async fn icon_http_boundary_rejects_redirects_and_oversize_and_reencodes_valid_images() {
    use axum::{extract::State, response::IntoResponse};
    type Reply = Arc<std::sync::Mutex<(StatusCode, Vec<u8>)>>;
    async fn handler(State(state): State<Reply>) -> axum::response::Response {
        let (status, body) = state.lock().unwrap().clone();
        (status, body).into_response()
    }
    let reply: Reply = Arc::new(std::sync::Mutex::new((StatusCode::OK, Vec::new())));
    let app = Router::new()
        .route("/", get(handler))
        .with_state(reply.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    for (status, body) in [
        (StatusCode::FOUND, b"redirect".to_vec()),
        (StatusCode::NOT_FOUND, Vec::new()),
        (
            StatusCode::OK,
            vec![0; marketplace::icons::MAX_ICON_BYTES + 1],
        ),
    ] {
        *reply.lock().unwrap() = (status, body);
        let response = client
            .get(format!("http://{address}/"))
            .send()
            .await
            .unwrap();
        assert!(
            marketplace::icons::normalise_response(response)
                .await
                .is_err()
        );
    }
    let image = image::DynamicImage::new_rgb8(4, 4);
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png).unwrap();
    *reply.lock().unwrap() = (StatusCode::OK, png.into_inner());
    let response = client
        .get(format!("http://{address}/"))
        .send()
        .await
        .unwrap();
    let bytes = marketplace::icons::normalise_response(response)
        .await
        .unwrap();
    assert_eq!(image::load_from_memory(&bytes).unwrap().width(), 256);
    task.abort();
}

#[test]
fn origin_environment_is_checked_in_an_isolated_process() {
    const MARKER: &str = "MARKETPLACE_TEST_ORIGIN_CONFIG";
    if let Ok(expected) = std::env::var(MARKER) {
        assert_eq!(
            Origin::from_environment("mcp.example.test".into()).is_ok(),
            expected == "valid"
        );
        return;
    }
    let values = [
        ("MARKETPLACE_ORIGIN_SECRET", "a".repeat(48)),
        ("MARKETPLACE_API_ID", "api123".into()),
        ("MARKETPLACE_ACCOUNT_ID", "426770175389".into()),
        ("MARKETPLACE_ARTIFACT_SHA256", "b".repeat(64)),
    ];
    for missing in 0..=values.len() {
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "origin_environment_is_checked_in_an_isolated_process",
                "--nocapture",
            ])
            .env(
                MARKER,
                if missing == values.len() {
                    "valid"
                } else {
                    "invalid"
                },
            );
        for (index, (name, value)) in values.iter().enumerate() {
            command.env_remove(name);
            if index != missing {
                command.env(name, value);
            }
        }
        let result = command.output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
}

#[tokio::test]
async fn gateway_boundary_rejects_duplicate_origin_wrong_account_and_missing_identity() {
    use lambda_http::{RequestExt, request::RequestContext};
    let secret = "a".repeat(48);
    let mut request = event(Some(&secret));
    request
        .headers_mut()
        .append("x-marketplace-origin", secret.parse().unwrap());
    assert_eq!(
        lambda::dispatch(Router::new(), &origin(), request)
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    for broken in ["account", "api", "request-id", "source-ip"] {
        let request = event(Some(&secret));
        let RequestContext::ApiGatewayV2(mut context) = request.request_context() else {
            panic!("Wrong fixture")
        };
        match broken {
            "account" => context.account_id = Some("000000000000".into()),
            "api" => context.apiid = Some("wrong".into()),
            "request-id" => context.request_id = None,
            _ => context.http.source_ip = None,
        };
        assert_eq!(
            lambda::dispatch(
                Router::new(),
                &origin(),
                request.with_request_context(RequestContext::ApiGatewayV2(context))
            )
            .await
            .unwrap()
            .status(),
            StatusCode::FORBIDDEN
        );
    }
    for (account, artifact) in [
        ("invalid", "b".repeat(64)),
        ("426770175389", "invalid".into()),
    ] {
        assert!(
            Origin::new(
                secret.clone(),
                "mcp.example.test".into(),
                "api123".into(),
                account.into(),
                artifact
            )
            .is_err()
        );
    }
    let app = Router::new().route(
        "/health",
        get(|body: axum::body::Bytes| async move { body }),
    );
    let mut request = event(Some(&secret));
    *request.body_mut() = lambda_http::Body::Binary(vec![1, 2, 3]);
    let response = lambda::dispatch(app, &origin(), request).await.unwrap();
    assert_eq!(response.body(), &lambda_http::Body::Binary(vec![1, 2, 3]));
}

#[test]
fn rejected_origin_cannot_spoof_its_audit_address_or_log_credentials() {
    const MARKER: &str = "MARKETPLACE_TEST_REJECTED_ORIGIN";
    if std::env::var_os(MARKER).is_some() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let response = runtime
            .block_on(lambda::dispatch(
                Router::new(),
                &origin(),
                event(Some("wrong-secret")),
            ))
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        return;
    }
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "rejected_origin_cannot_spoof_its_audit_address_or_log_credentials",
            "--nocapture",
        ])
        .env(MARKER, "1")
        .output()
        .unwrap();
    assert!(result.status.success());
    let output = String::from_utf8(result.stdout).unwrap();
    assert!(output.contains("\"source_ip\":\"203.0.113.8\""));
    assert!(!output.contains("\"source_ip\":\"192.0.2.99\""));
    assert!(!output.contains("test-client-credential"));
}

fn viewer_event(address: &str, forwarded: Option<&str>) -> lambda_http::Request {
    use lambda_http::{RequestExt, request::RequestContext};
    let mut request = event(Some(&"a".repeat(48)));
    let RequestContext::ApiGatewayV2(mut context) = request.request_context() else {
        panic!("expected HTTP API context");
    };
    context.http.source_ip = Some(address.into());
    request = request.with_request_context(RequestContext::ApiGatewayV2(context));
    request.headers_mut().remove("x-forwarded-for");
    if let Some(value) = forwarded {
        request
            .headers_mut()
            .insert("x-forwarded-for", value.parse().unwrap());
    }
    request
        .headers_mut()
        .insert("x-real-ip", "192.0.2.99".parse().unwrap());
    request
        .headers_mut()
        .insert("forwarded", "for=192.0.2.99".parse().unwrap());
    request
}

#[tokio::test]
async fn gateway_client_address_ignores_absent_malformed_and_forged_forwarding_headers() {
    for address in ["203.0.113.8", "2001:db8::8"] {
        for forwarded in [
            None,
            Some("invalid"),
            Some("192.0.2.99"),
            Some("192.0.2.99, 198.51.100.2"),
        ] {
            let app = Router::new().route(
                "/health",
                get(
                    move |Extension(identity): Extension<TransportIdentity>| async move {
                        assert_eq!(identity.source_ip.to_string(), address);
                        "ok"
                    },
                ),
            );
            let response = lambda::dispatch(app, &origin(), viewer_event(address, forwarded))
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
        }
    }
    for address in ["", "invalid"] {
        let response = lambda::dispatch(
            Router::new(),
            &origin(),
            viewer_event(address, Some("203.0.113.8")),
        )
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }
}

#[tokio::test]
async fn gateway_audit_and_ip_limit_share_the_client_address_and_separate_edge_neighbours() {
    struct Verifier;
    impl marketplace::auth::TokenVerifier for Verifier {
        fn verify(&self, _: &str) -> Option<marketplace::auth::Principal> {
            None
        }
    }
    #[derive(Default)]
    struct Audit(std::sync::Mutex<Vec<serde_json::Value>>);
    impl marketplace::audit::AuditSink for Audit {
        fn record(&self, event: &marketplace::audit::AuditEvent) -> bool {
            self.0
                .lock()
                .unwrap()
                .push(serde_json::to_value(event).unwrap());
            true
        }
    }
    let audit = Arc::new(Audit::default());
    let config = marketplace::Config {
        catalogue: Arc::new(
            marketplace::catalogue::Catalogue::from_reader(b"{}".as_slice()).unwrap(),
        ),
        hostname: "mcp.example.test".into(),
        enrolment_uri: "https://login.example.test/passkeys/add".into(),
        proposals: None,
        verifier: Arc::new(Verifier),
        audit: audit.clone(),
        identity: marketplace::auth::AuthSettings {
            issuer: "https://cognito-idp.eu-north-1.amazonaws.com/eu-north-1_test".into(),
            client_ids: ["test-client".into()].into(),
            scope: "https://mcp.example.test/mcp/read".into(),
            resource: "https://mcp.example.test/mcp".into(),
        },
    };
    let app = marketplace::router(config, tokio_util::sync::CancellationToken::new()).unwrap();
    let origin = origin();
    for count in 0..600 {
        let forwarding = format!("192.0.2.{}, 198.51.100.2", count % 250 + 1);
        let response = lambda::dispatch(
            app.clone(),
            &origin,
            viewer_event("2001:db8::8", Some(&forwarding)),
        )
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }
    let blocked = lambda::dispatch(app.clone(), &origin, viewer_event("2001:db8::8", None))
        .await
        .unwrap();
    assert_eq!(blocked.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(blocked.headers()["retry-after"], "60");
    let neighbour = lambda::dispatch(
        app,
        &origin,
        viewer_event("203.0.113.9", Some("192.0.2.99, 198.51.100.2")),
    )
    .await
    .unwrap();
    assert_eq!(neighbour.status(), StatusCode::OK);
    let events = audit.0.lock().unwrap();
    assert!(
        events
            .iter()
            .any(|event| event["source_ip"] == "2001:db8::8" && event["http_status"] == 429)
    );
    assert!(
        events
            .iter()
            .any(|event| event["source_ip"] == "203.0.113.9" && event["http_status"] == 200)
    );
    assert!(events.iter().all(|event| [json!("2001:db8::8"), json!("203.0.113.9")].contains(&event["source_ip"])));
}
