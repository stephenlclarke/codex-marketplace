use crate::{
    MAX_REQUEST_BYTES,
    audit::{AuditContext, AuditSink},
    auth::TokenVerifier,
    rate_limit::RateLimit,
};
use anyhow::{Result, bail};
use axum::{
    Json,
    body::{Body, to_bytes},
    extract::{ConnectInfo, Request, State},
    http::{HeaderMap, StatusCode, header, uri::Authority},
    middleware::Next,
    response::{IntoResponse, Response},
};
use std::{
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

pub struct Guard {
    verifier: Arc<dyn TokenVerifier>,
    hostname: String,
    active: Semaphore,
    ip_limit: RateLimit,
    user_limit: RateLimit,
    audit: Arc<dyn AuditSink>,
    challenge: String,
}

impl Guard {
    pub fn new(
        verifier: Arc<dyn TokenVerifier>,
        hostname: String,
        audit: Arc<dyn AuditSink>,
        scope: &str,
    ) -> Result<Self> {
        if !valid_hostname(&hostname) {
            bail!("invalid public hostname");
        }
        let challenge = format!(
            "Bearer resource_metadata=\"https://{hostname}/.well-known/oauth-protected-resource\", scope=\"{scope}\""
        );
        Ok(Self {
            verifier,
            hostname,
            active: Semaphore::new(16),
            ip_limit: RateLimit::new(600, 4096),
            user_limit: RateLimit::new(120, 1024),
            audit,
            challenge,
        })
    }
    fn validate_headers(&self, request: &Request) -> Result<(), StatusCode> {
        let host = unique_header(request.headers(), header::HOST)
            .ok_or(StatusCode::MISDIRECTED_REQUEST)?;
        if !allowed_host(host, &self.hostname) {
            return Err(StatusCode::MISDIRECTED_REQUEST);
        }
        if !allowed_origin(request.headers(), &self.hostname) {
            return Err(StatusCode::FORBIDDEN);
        }
        Ok(())
    }
    fn authorise(&self, request: &Request, audit: &mut AuditContext) -> Result<(), StatusCode> {
        if !self.ip_limit.allow(
            &audit
                .source_ip
                .map_or_else(|| "unknown".into(), |ip| ip.to_string()),
        ) {
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
        if matches!(
            request.uri().path(),
            "/health"
                | "/connect.codex"
                | "/.well-known/oauth-protected-resource"
                | "/.well-known/oauth-protected-resource/mcp"
        ) {
            return Ok(());
        }
        let token = unique_header(request.headers(), header::AUTHORIZATION)
            .and_then(|value| value.strip_prefix("Bearer "))
            .ok_or(StatusCode::UNAUTHORIZED)?;
        let principal = self
            .verifier
            .verify(token)
            .ok_or(StatusCode::UNAUTHORIZED)?;
        let allowed = self.user_limit.allow(&principal.subject);
        audit.principal = Some(principal);
        if !allowed {
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
        Ok(())
    }
}

pub async fn protect(
    State(guard): State<Arc<Guard>>,
    mut request: Request,
    next: Next,
) -> Response {
    let mut audit = AuditContext {
        request_id: request
            .extensions()
            .get::<crate::audit::TransportIdentity>()
            .map_or_else(
                || uuid::Uuid::new_v4().to_string(),
                |identity| identity.request_id.clone(),
            ),
        route: match request.uri().path() {
            "/mcp" => "mcp",
            "/health" => "health",
            "/connect.codex" => "bootstrap",
            "/.well-known/oauth-protected-resource"
            | "/.well-known/oauth-protected-resource/mcp" => "oauth_metadata",
            _ => "unknown",
        },
        source_ip: source_ip(&request),
        principal: None,
        sink: guard.audit.clone(),
        started: Instant::now(),
    };
    let method = match request.method().as_str() {
        "GET" => "GET",
        "POST" => "POST",
        "HEAD" => "HEAD",
        "DELETE" => "DELETE",
        _ => "other",
    };
    let response = match guard.validate_headers(&request) {
        Err(status) => reject(status),
        Ok(()) => match guard.active.try_acquire() {
            Err(_) => reject(StatusCode::SERVICE_UNAVAILABLE),
            Ok(_permit) => match guard.authorise(&request, &mut audit) {
                Err(status) => reject(status),
                Ok(()) => {
                    if !audit.record("request_accepted", method, None, "accepted", None) {
                        return finish_response(
                            reject(StatusCode::SERVICE_UNAVAILABLE),
                            &guard,
                            &audit,
                            method,
                        );
                    }
                    request.extensions_mut().insert(audit.clone());
                    dispatch(request, next).await
                }
            },
        },
    };
    finish_response(response, &guard, &audit, method)
}

fn finish_response(
    mut response: Response,
    guard: &Guard,
    audit: &AuditContext,
    method: &'static str,
) -> Response {
    let status = response.status();
    audit.record(
        "http_request",
        method,
        None,
        if status.is_success() {
            "processed"
        } else {
            "rejected"
        },
        Some(status.as_u16()),
    );
    let headers = response.headers_mut();
    headers.insert(
        header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        axum::http::HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        axum::http::HeaderValue::from_static("no-referrer"),
    );
    if let Ok(value) = audit.request_id.parse() {
        headers.insert("X-Request-Id", value);
    }
    if status == StatusCode::UNAUTHORIZED
        && let Ok(value) = guard.challenge.parse()
    {
        headers.insert(header::WWW_AUTHENTICATE, value);
    }
    if matches!(
        status,
        StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE
    ) {
        headers.insert(
            header::RETRY_AFTER,
            axum::http::HeaderValue::from_static("60"),
        );
    }
    response
}

async fn dispatch(request: Request, next: Next) -> Response {
    let (parts, body) = request.into_parts();
    let bytes = match tokio::time::timeout(
        Duration::from_secs(15),
        to_bytes(body, MAX_REQUEST_BYTES),
    )
    .await
    {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(_)) => return reject(StatusCode::PAYLOAD_TOO_LARGE),
        Err(_) => return reject(StatusCode::REQUEST_TIMEOUT),
    };
    if let Some(audit) = parts.extensions.get::<AuditContext>() {
        record_rpc_summary(audit, &bytes);
    }
    match tokio::time::timeout(
        Duration::from_secs(30),
        next.run(Request::from_parts(parts, Body::from(bytes))),
    )
    .await
    {
        Ok(response) => response,
        Err(_) => reject(StatusCode::REQUEST_TIMEOUT),
    }
}

fn record_rpc_summary(audit: &AuditContext, bytes: &[u8]) {
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return;
    };
    let method = match value.get("method").and_then(serde_json::Value::as_str) {
        Some("tools/call") => "tools/call",
        Some("tools/list") => "tools/list",
        Some("initialize") => "initialize",
        Some("server/discover") => "server/discover",
        Some("ping") => "ping",
        Some("notifications/initialized") => "notifications/initialized",
        _ => "other",
    };
    let tool = if method == "tools/call" {
        Some(
            match value
                .pointer("/params/name")
                .and_then(serde_json::Value::as_str)
            {
                Some("help") => "help",
                Some("list_skills") => "list_skills",
                Some("get_skill") => "get_skill",
                Some("submit_skill") => "submit_skill",
                _ => "unknown",
            },
        )
    } else {
        None
    };
    audit.record("rpc_request", method, tool, "received", None);
}

fn source_ip(request: &Request) -> Option<IpAddr> {
    if let Some(identity) = request
        .extensions()
        .get::<crate::audit::TransportIdentity>()
    {
        return Some(identity.source_ip);
    }
    let peer = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()?
        .0
        .ip();
    // The application only listens on loopback. Caddy overwrites this header
    // with its verified client_ip after checking the trusted edge proxy.
    if peer.is_loopback() {
        unique_header(
            request.headers(),
            header::HeaderName::from_static("x-forwarded-for"),
        )
        .and_then(|value| value.parse().ok())
        .or(Some(peer))
    } else {
        Some(peer)
    }
}

fn reject(status: StatusCode) -> Response {
    (
        status,
        Json(serde_json::json!({"error":"request rejected"})),
    )
        .into_response()
}

fn unique_header(headers: &HeaderMap, name: header::HeaderName) -> Option<&str> {
    let mut values = headers.get_all(name).iter();
    let first = values.next()?.to_str().ok()?;
    if values.next().is_some() {
        return None;
    }
    Some(first)
}

fn valid_hostname(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

fn allowed_host(value: &str, hostname: &str) -> bool {
    let Ok(authority) = value.parse::<Authority>() else {
        return false;
    };
    if authority.as_str() != authority.host() && authority.port_u16().is_none_or(|p| p == 0) {
        return false;
    }
    let host = authority.host();
    host == hostname || matches!(host, "localhost" | "127.0.0.1" | "[::1]")
}

fn allowed_origin(headers: &HeaderMap, hostname: &str) -> bool {
    if !headers.contains_key(header::ORIGIN) {
        return true;
    }
    let Some(origin) = unique_header(headers, header::ORIGIN) else {
        return false;
    };
    origin == format!("https://{hostname}")
        || origin
            .strip_prefix("http://")
            .is_some_and(|authority| allowed_host(authority, "localhost"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, routing::get};
    use tower::ServiceExt;

    struct NoIdentity;
    impl TokenVerifier for NoIdentity {
        fn verify(&self, _: &str) -> Option<crate::auth::Principal> {
            None
        }
    }

    fn request() -> Request {
        Request::builder()
            .uri("/health")
            .header(header::HOST, "localhost")
            .body(Body::empty())
            .unwrap()
    }

    #[tokio::test]
    async fn concurrency_limit_rejects_overload_and_recovers() {
        let guard = Arc::new(
            Guard::new(
                Arc::new(NoIdentity),
                "mcp.example.test".into(),
                Arc::new(crate::audit::StdoutAudit),
                "read",
            )
            .unwrap(),
        );
        let permits = guard.active.acquire_many(16).await.unwrap();
        let router = Router::new()
            .route("/health", get(|| async { "ok" }))
            .layer(axum::middleware::from_fn_with_state(guard.clone(), protect));
        assert_eq!(
            router.clone().oneshot(request()).await.unwrap().status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        drop(permits);
        assert_eq!(
            router.oneshot(request()).await.unwrap().status(),
            StatusCode::OK
        );
    }

    #[tokio::test(start_paused = true)]
    async fn slow_request_body_times_out() {
        let guard = Arc::new(
            Guard::new(
                Arc::new(NoIdentity),
                "mcp.example.test".into(),
                Arc::new(crate::audit::StdoutAudit),
                "read",
            )
            .unwrap(),
        );
        let router = Router::new()
            .route("/health", get(|| async { "ok" }))
            .layer(axum::middleware::from_fn_with_state(guard, protect));
        let mut req = request();
        *req.body_mut() = Body::from_stream(futures_util::stream::pending::<
            Result<axum::body::Bytes, std::io::Error>,
        >());
        assert_eq!(
            router.oneshot(req).await.unwrap().status(),
            StatusCode::REQUEST_TIMEOUT
        );
    }

    #[tokio::test(start_paused = true)]
    async fn slow_handler_times_out() {
        let guard = Arc::new(
            Guard::new(
                Arc::new(NoIdentity),
                "mcp.example.test".into(),
                Arc::new(crate::audit::StdoutAudit),
                "read",
            )
            .unwrap(),
        );
        let router = Router::new()
            .route(
                "/health",
                get(|| async {
                    tokio::time::sleep(Duration::from_secs(31)).await;
                    "late"
                }),
            )
            .layer(axum::middleware::from_fn_with_state(guard, protect));
        assert_eq!(
            router.oneshot(request()).await.unwrap().status(),
            StatusCode::REQUEST_TIMEOUT
        );
    }
}
