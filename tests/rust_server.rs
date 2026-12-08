use std::{
    io::{self, Read},
    sync::Arc,
    time::Duration,
};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
};
use marketplace::{CONNECTION_INSTRUCTIONS, Config, MAX_REQUEST_BYTES, catalogue::Catalogue};
use rmcp::{
    ServiceExt,
    model::CallToolRequestParams,
    transport::{
        StreamableHttpClientTransport, streamable_http_client::StreamableHttpClientTransportConfig,
    },
};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt as _;

const FIXTURE: &str = r#"{"example":{"name":"example","description":"An evidence-led workflow","version":"1.0.0","instructions":"Inspect the evidence first.","licence":{"identifier":"MIT","text":"This is the complete test-only licence notice supplied for this fixture. It permits test reproduction and preserves this notice."}}}"#;

struct TestVerifier;
impl marketplace::auth::TokenVerifier for TestVerifier {
    fn verify(&self, token: &str) -> Option<marketplace::auth::Principal> {
        (token == "a".repeat(48)).then(|| marketplace::auth::Principal {
            subject: "test-subject".into(),
            username: "test-reader".into(),
            client_id: "test-client".into(),
        })
    }
}
struct DiscardAudit;
impl marketplace::audit::AuditSink for DiscardAudit {
    fn record(&self, _: &marketplace::audit::AuditEvent) -> bool {
        true
    }
}

struct FailedAudit;
impl marketplace::audit::AuditSink for FailedAudit {
    fn record(&self, _: &marketplace::audit::AuditEvent) -> bool {
        false
    }
}

#[tokio::test]
async fn audit_storage_failure_blocks_processing() {
    let mut configuration = config();
    configuration.audit = Arc::new(FailedAudit);
    let app = marketplace::router(configuration, CancellationToken::new()).unwrap();
    let response = app
        .oneshot(request("GET", "/health", Body::empty(), false))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(response.headers()[header::RETRY_AFTER], "60");
}
fn identity() -> marketplace::auth::AuthSettings {
    marketplace::auth::AuthSettings {
        issuer: "https://cognito-idp.eu-north-1.amazonaws.com/eu-north-1_test".into(),
        client_ids: ["test-client".into()].into(),
        scope: "https://mcp.example.test/mcp/read".into(),
        resource: "https://mcp.example.test/mcp".into(),
    }
}
fn config() -> Config {
    Config {
        catalogue: Arc::new(Catalogue::from_reader(FIXTURE.as_bytes()).unwrap()),
        hostname: "mcp.example.test".into(),
        enrolment_uri: "https://login.example.test/passkeys/add".into(),
        proposals: None,
        verifier: Arc::new(TestVerifier),
        identity: identity(),
        audit: Arc::new(DiscardAudit),
    }
}
fn load_config(path: &std::path::Path) -> anyhow::Result<Config> {
    Config::load(
        path,
        config().hostname,
        Arc::new(TestVerifier),
        identity(),
        "https://login.example.test/passkeys/add".into(),
    )
}

fn router() -> Router {
    marketplace::router(config(), CancellationToken::new()).unwrap()
}

fn request(method: &str, path: &str, body: Body, authenticated: bool) -> Request<Body> {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, "127.0.0.1:8000")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "application/json, text/event-stream");
    if authenticated {
        request = request.header(header::AUTHORIZATION, format!("Bearer {}", "a".repeat(48)));
    }
    request.body(body).unwrap()
}

async fn json_body(response: axum::response::Response) -> Value {
    serde_json::from_slice(&to_bytes(response.into_body(), 1 << 20).await.unwrap()).unwrap()
}

async fn rpc(method: &str, params: Value) -> Value {
    let request = request(
        "POST",
        "/mcp",
        Body::from(json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}).to_string()),
        true,
    );
    let response = router().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    json_body(response).await
}

#[tokio::test]
async fn public_routes_expose_only_bootstrap_content() {
    for (path, expected) in [
        ("/health", r#"{"status":"ok"}"#),
        ("/connect.codex", CONNECTION_INSTRUCTIONS),
    ] {
        let response = router()
            .oneshot(request("GET", path, Body::empty(), false))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(
            response.headers()[header::X_CONTENT_TYPE_OPTIONS],
            "nosniff"
        );
        assert_eq!(response.headers()[header::REFERRER_POLICY], "no-referrer");
        let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
        assert_eq!(bytes.as_ref(), expected.as_bytes());
        assert!(!String::from_utf8_lossy(&bytes).contains(&"a".repeat(48)));
    }
    for path in ["/health", "/connect.codex"] {
        let response = router()
            .oneshot(request("POST", path, Body::empty(), false))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    }
    for path in ["/mcp", "/unknown"] {
        let response = router()
            .oneshot(request("GET", path, Body::empty(), false))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert!(
            response.headers()[header::WWW_AUTHENTICATE]
                .to_str()
                .unwrap()
                .contains("oauth-protected-resource")
        );
    }
    assert_eq!(
        router()
            .oneshot(request("GET", "/unknown", Body::empty(), true))
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn authentication_rejects_missing_wrong_query_and_duplicate_credentials() {
    for value in [None, Some("Bearer wrong"), Some("Basic invalid")] {
        let mut req = request(
            "POST",
            &format!("/mcp?token={}", "a".repeat(48)),
            Body::from("{}"),
            false,
        );
        if let Some(value) = value {
            req.headers_mut()
                .insert(header::AUTHORIZATION, value.parse().unwrap());
        }
        let response = router().oneshot(req).await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert!(
            !json_body(response)
                .await
                .to_string()
                .contains(&"a".repeat(48))
        );
    }
    let mut req = request("POST", "/mcp", Body::from("{}"), true);
    req.headers_mut().append(
        header::AUTHORIZATION,
        format!("Bearer {}", "a".repeat(48)).parse().unwrap(),
    );
    assert_eq!(
        router().oneshot(req).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    let mut req = request("POST", "/mcp", Body::from("{}"), false);
    req.headers_mut().insert(
        header::AUTHORIZATION,
        axum::http::HeaderValue::from_bytes(&[255]).unwrap(),
    );
    assert_eq!(
        router().oneshot(req).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn rejects_dns_rebinding_and_cross_origin_requests() {
    for host in [
        "evil.test",
        "mcp.example.test.evil.test",
        "localhost:bad",
        "localhost:0",
        "localhost:65536",
        "localhost@evil.test",
    ] {
        let mut req = request("POST", "/mcp", Body::from("{}"), true);
        req.headers_mut()
            .insert(header::HOST, host.parse().unwrap());
        req.headers_mut()
            .insert("x-forwarded-host", "mcp.example.test".parse().unwrap());
        assert_eq!(
            router().oneshot(req).await.unwrap().status(),
            StatusCode::MISDIRECTED_REQUEST,
            "{host}"
        );
    }
    for origin in [
        "null",
        "https://evil.test",
        "https://mcp.example.test/",
        "http://mcp.example.test",
        "https://mcp.example.test?x=1",
        "https://user@mcp.example.test",
    ] {
        let mut req = request("POST", "/mcp", Body::from("{}"), true);
        req.headers_mut()
            .insert(header::ORIGIN, origin.parse().unwrap());
        assert_eq!(
            router().oneshot(req).await.unwrap().status(),
            StatusCode::FORBIDDEN,
            "{origin}"
        );
    }
    let mut req = request("GET", "/health", Body::empty(), false);
    req.headers_mut().remove(header::HOST);
    assert_eq!(
        router().oneshot(req).await.unwrap().status(),
        StatusCode::MISDIRECTED_REQUEST
    );
    let mut req = request("GET", "/health", Body::empty(), false);
    req.headers_mut()
        .append(header::HOST, "localhost".parse().unwrap());
    assert_eq!(
        router().oneshot(req).await.unwrap().status(),
        StatusCode::MISDIRECTED_REQUEST
    );
    let mut req = request("POST", "/mcp", Body::from("{}"), true);
    req.headers_mut()
        .append(header::ORIGIN, "https://mcp.example.test".parse().unwrap());
    req.headers_mut()
        .append(header::ORIGIN, "https://mcp.example.test".parse().unwrap());
    assert_eq!(
        router().oneshot(req).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn accepts_approved_hosts_and_origins_behind_the_loopback_proxy() {
    for host in [
        "mcp.example.test",
        "mcp.example.test:443",
        "localhost:8000",
        "127.0.0.1:8000",
        "[::1]:8000",
    ] {
        let mut req = request(
            "POST",
            "/mcp",
            Body::from(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#),
            true,
        );
        req.headers_mut()
            .insert(header::HOST, host.parse().unwrap());
        req.headers_mut()
            .insert(header::ORIGIN, "https://mcp.example.test".parse().unwrap());
        let response = router().oneshot(req).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{host}");
    }
    for origin in [
        "http://localhost:8000",
        "http://127.0.0.1:8000",
        "http://[::1]:8000",
    ] {
        let mut req = request("GET", "/health", Body::empty(), false);
        req.headers_mut()
            .insert(header::ORIGIN, origin.parse().unwrap());
        assert_eq!(
            router().oneshot(req).await.unwrap().status(),
            StatusCode::OK
        );
    }
}

#[tokio::test]
async fn body_limits_reject_known_and_streamed_payloads() {
    for declared in [false, true] {
        let mut req = request(
            "POST",
            "/mcp",
            Body::from(" ".repeat(MAX_REQUEST_BYTES + 1)),
            true,
        );
        if declared {
            req.headers_mut()
                .insert(header::CONTENT_LENGTH, (MAX_REQUEST_BYTES + 1).into());
        }
        assert_eq!(
            router().oneshot(req).await.unwrap().status(),
            StatusCode::PAYLOAD_TOO_LARGE
        );
    }
}

#[tokio::test]
async fn protocol_tools_separate_read_access_from_submission() {
    let result = rpc("tools/list", json!({})).await;
    let tools = result["result"]["tools"].as_array().unwrap();
    let mut names = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect::<Vec<_>>();
    names.sort_unstable();
    assert_eq!(names, ["get_skill", "help", "list_skills", "submit_skill"]);
    for tool in tools {
        let writes = tool["name"] == "submit_skill";
        assert_eq!(tool["annotations"]["readOnlyHint"], !writes);
        assert_eq!(tool["annotations"]["openWorldHint"], writes);
        assert_eq!(tool["annotations"]["destructiveHint"], false);
    }
    for name in ["help", "list_skills", "get_skill"] {
        let arguments = if name == "get_skill" {
            json!({"name":"example"})
        } else {
            json!({})
        };
        let result = rpc("tools/call", json!({"name":name,"arguments":arguments})).await;
        assert_ne!(result["result"]["isError"], true, "{result}");
        let expected = if name == "help" {
            "public repository"
        } else {
            "example"
        };
        assert!(result.to_string().contains(expected), "{result}");
        assert!(!result.to_string().contains(&"a".repeat(48)));
    }
}

#[tokio::test]
async fn input_cannot_trigger_file_reads_network_calls_or_writes() {
    for name in [
        "../example",
        "../../etc/passwd",
        "/etc/passwd",
        "https://evil.test",
        "missing",
    ] {
        let result = rpc(
            "tools/call",
            json!({"name":"get_skill","arguments":{"name":name}}),
        )
        .await;
        assert!(
            result.get("error").is_some() || result["result"]["isError"] == true,
            "{result}"
        );
    }
    for name in ["add_skill", "submit_skill", "publish_skill", "delete_skill"] {
        let result = rpc("tools/call", json!({"name":name,"arguments":{}})).await;
        assert!(
            result.get("error").is_some() || result["result"]["isError"] == true,
            "{result}"
        );
    }
    let result = rpc(
        "tools/call",
        json!({"name":"get_skill","arguments":{"name":1}}),
    )
    .await;
    assert!(result.get("error").is_some() || result["result"]["isError"] == true);
    let result = rpc(
        "tools/call",
        json!({"name":"get_skill","arguments":{"name":"example","path":"/etc/passwd"}}),
    )
    .await;
    assert!(result.get("error").is_some() || result["result"]["isError"] == true);
}

#[test]
fn invalid_configuration_fails_before_serving() {
    for hostname in [
        "".to_owned(),
        "https://example.test".into(),
        "x".repeat(254),
        "UPPER.test".into(),
        "bad..test".into(),
        "-bad.test".into(),
        "bad-.test".into(),
    ] {
        let mut c = config();
        c.hostname = hostname;
        assert!(marketplace::router(c, CancellationToken::new()).is_err());
    }
}

struct FailedReader;
impl Read for FailedReader {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::other("unreadable catalogue"))
    }
}

#[test]
fn invalid_catalogue_snapshots_are_rejected() {
    for source in [
        "{".to_owned(),
        "[]".into(),
        "null".into(),
        FIXTURE.to_owned() + "{}",
        FIXTURE.replace("\"example\":", "\"wrong\":"),
        FIXTURE.replace("An evidence-led workflow", ""),
        FIXTURE.replace("1.0.0", ""),
        FIXTURE.replace("Inspect the evidence first.", ""),
        FIXTURE.replace("\"name\":", "\"unexpected\":true,\"name\":"),
        FIXTURE.replace("example", "bad/name"),
        " ".repeat((32 << 20) + 1),
    ] {
        assert!(
            Catalogue::from_reader(source.as_bytes()).is_err(),
            "invalid catalogue accepted"
        );
    }
    assert!(Catalogue::from_reader(FailedReader).is_err());
    let empty = Catalogue::from_reader("{}".as_bytes()).unwrap();
    assert_eq!(empty.list().len(), 0);
}

#[test]
fn catalogue_metadata_is_sorted_and_cannot_mutate_the_snapshot() {
    let mut data: Value = serde_json::from_str(FIXTURE).unwrap();
    data["another"] = json!({"name":"another","description":"Another workflow","version":"1.0.0","instructions":"Review input.","licence":{"identifier":"MIT","text":"This is the complete test-only licence notice supplied for this fixture. It permits test reproduction and preserves this notice."}});
    let text = data.to_string();
    let catalogue = Catalogue::from_reader(text.as_bytes()).unwrap();
    let mut summaries = catalogue.list();
    assert_eq!(summaries[0].name, "another");
    summaries[0].name = "changed".into();
    assert_eq!(catalogue.list()[0].name, "another");
    assert_eq!(catalogue.get("example").unwrap().name, "example");
    assert!(catalogue.get("missing").is_err());
}

#[test]
fn startup_reads_only_the_configured_snapshot() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("catalogue.json");
    assert!(load_config(&path).is_err());
    std::fs::write(&path, "null").unwrap();
    assert!(load_config(&path).is_err());
    std::fs::write(&path, FIXTURE).unwrap();
    assert_eq!(load_config(&path).unwrap().catalogue.list().len(), 1);
}

#[tokio::test]
async fn official_mcp_client_connects_and_calls_tools_over_http() {
    let cancellation = CancellationToken::new();
    let app = marketplace::router(config(), cancellation.child_token()).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let shutdown = cancellation.clone();
    let server =
        tokio::spawn(async move { marketplace::serve(listener, app, shutdown).await.unwrap() });
    let transport = StreamableHttpClientTransport::from_config(
        StreamableHttpClientTransportConfig::with_uri(format!("http://{address}/mcp"))
            .auth_header("a".repeat(48)),
    );
    let client = ().serve(transport).await.unwrap();
    let tools = client.list_all_tools().await.unwrap();
    assert_eq!(tools.len(), 4);
    let result = client
        .call_tool(CallToolRequestParams::new("help"))
        .await
        .unwrap();
    assert_ne!(result.is_error, Some(true));
    client.cancel().await.unwrap();
    cancellation.cancel();
    tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn stateless_transport_gallery_and_disabled_submissions_are_explicit() {
    let app = router();
    let initialise = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"stateless-test","version":"1"}}});
    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/mcp",
            Body::from(initialise.to_string()),
            true,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(response.headers().get("mcp-session-id").is_none());
    // A separate request without a session ID can discover and use the catalogue.
    let resources = rpc("resources/list", json!({})).await;
    assert_eq!(
        resources["result"]["resources"][0]["uri"],
        "ui://marketplace/gallery.html"
    );
    let result = rpc(
        "resources/read",
        json!({"uri":"ui://marketplace/gallery.html"}),
    )
    .await;
    let contents = &result["result"]["contents"][0];
    assert_eq!(contents["mimeType"], "text/html;profile=mcp-app");
    assert!(
        contents["text"]
            .as_str()
            .unwrap()
            .contains("Skill submissions and reviews are public")
    );
    assert_eq!(contents["_meta"]["ui"]["csp"]["connectDomains"], json!([]));
    let unknown = rpc("resources/read", json!({"uri":"file:///etc/passwd"})).await;
    assert!(unknown.get("error").is_some());
    let tools = rpc("tools/list", json!({})).await;
    let gallery = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "list_skills")
        .unwrap();
    assert_eq!(
        gallery["_meta"]["ui"]["resourceUri"],
        "ui://marketplace/gallery.html"
    );
    let result=rpc("tools/call",json!({"name":"submit_skill","arguments":{"name":"example","instructions":"A user proposal"}})).await;
    assert!(result.to_string().contains("unavailable"));
    let skills = rpc("tools/call", json!({"name":"list_skills","arguments":{}})).await;
    assert!(skills.to_string().contains("MIT"));
}

#[derive(Default)]
struct CapturedAudit(std::sync::Mutex<Vec<Value>>);
impl marketplace::audit::AuditSink for CapturedAudit {
    fn record(&self, event: &marketplace::audit::AuditEvent) -> bool {
        self.0
            .lock()
            .unwrap()
            .push(serde_json::to_value(event).unwrap());
        true
    }
}

#[tokio::test]
async fn audit_attributes_verified_users_and_redacts_credentials_and_payloads() {
    let audit = Arc::new(CapturedAudit::default());
    let mut c = config();
    c.audit = audit.clone();
    let app = marketplace::router(c, CancellationToken::new()).unwrap();
    let mut req=request("POST","/mcp?token=do-not-log-query",Body::from(json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"get_skill","arguments":{"name":"example"}}}).to_string()),true);
    req.extensions_mut().insert(axum::extract::ConnectInfo(
        "127.0.0.1:1234".parse::<std::net::SocketAddr>().unwrap(),
    ));
    req.headers_mut()
        .insert("x-forwarded-for", "203.0.113.8".parse().unwrap());
    req.headers_mut()
        .insert("x-request-id", "untrusted-request-id".parse().unwrap());
    let response = app.clone().oneshot(req).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let request_id = response.headers()["x-request-id"]
        .to_str()
        .unwrap()
        .to_owned();
    assert!(uuid::Uuid::parse_str(&request_id).is_ok());
    {
        let records = audit.0.lock().unwrap();
        assert!(records.iter().any(|r| r["event"] == "tool_call"
            && r["tool"] == "get_skill"
            && r["outcome"] == "success"));
        assert!(
            records
                .iter()
                .all(|r| r["principal"]["subject"] == "test-subject"
                    && r["source_ip"] == "203.0.113.8"
                    && r["request_id"] == request_id
                    && r["route"] == "mcp")
        );
        let text = serde_json::to_string(&*records).unwrap();
        assert!(!text.contains(&"a".repeat(48)));
        assert!(!text.contains("Inspect the evidence"));
        assert!(!text.contains("do-not-log-query"));
        assert!(!text.contains("untrusted-request-id"));
    }
    let response = app
        .oneshot(request(
            "POST",
            "/mcp",
            Body::from("secret rejected body"),
            false,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let records = audit.0.lock().unwrap();
    let denied = records.last().unwrap();
    assert!(denied["principal"].is_null());
    assert_eq!(denied["outcome"], "rejected");
    assert!(!denied.to_string().contains("secret rejected body"));
}

#[tokio::test]
async fn forwarded_identity_and_addresses_are_not_trusted_from_a_remote_peer() {
    let audit = Arc::new(CapturedAudit::default());
    let mut c = config();
    c.audit = audit.clone();
    let app = marketplace::router(c, CancellationToken::new()).unwrap();
    let mut req = request("GET", "/health", Body::empty(), false);
    req.extensions_mut().insert(axum::extract::ConnectInfo(
        "198.51.100.7:1234".parse::<std::net::SocketAddr>().unwrap(),
    ));
    req.headers_mut()
        .insert("x-forwarded-for", "203.0.113.99".parse().unwrap());
    req.headers_mut()
        .insert("x-user", "intruder".parse().unwrap());
    assert_eq!(app.oneshot(req).await.unwrap().status(), StatusCode::OK);
    let records = audit.0.lock().unwrap();
    assert_eq!(records[0]["source_ip"], "198.51.100.7");
    assert!(records[0]["principal"].is_null());
}

#[tokio::test]
async fn per_user_and_ip_limits_return_retry_after() {
    let app = router();
    for _ in 0..120 {
        assert_eq!(
            app.clone()
                .oneshot(request("GET", "/unknown", Body::empty(), true))
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
    }
    let response = app
        .oneshot(request("GET", "/unknown", Body::empty(), true))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(response.headers()[header::RETRY_AFTER], "60");
    let app = router();
    for _ in 0..600 {
        assert_eq!(
            app.clone()
                .oneshot(request("GET", "/health", Body::empty(), false))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
    }
    assert_eq!(
        app.oneshot(request("GET", "/health", Body::empty(), false))
            .await
            .unwrap()
            .status(),
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
async fn oauth_discovery_is_public_and_bound_to_this_resource() {
    for path in [
        "/.well-known/oauth-protected-resource",
        "/.well-known/oauth-protected-resource/mcp",
    ] {
        let response = router()
            .oneshot(request("GET", path, Body::empty(), false))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let metadata = json_body(response).await;
        assert_eq!(metadata["resource"], identity().resource);
        assert_eq!(metadata["authorization_servers"][0], identity().issuer);
        assert_eq!(metadata["scopes_supported"][0], identity().scope);
    }
}
