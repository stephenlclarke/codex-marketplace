pub mod audit;
pub mod auth;
pub mod catalogue;
pub mod icons;
pub mod lambda;
mod rate_limit;
mod security;
pub mod submissions;
mod tools;

use std::{fs::File, path::Path, sync::Arc};

use anyhow::{Context, Result, ensure};
use axum::{Router, middleware, routing::get};
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use tokio_util::sync::CancellationToken;

use catalogue::Catalogue;
use security::Guard;
use tools::Marketplace;

pub const CONNECTION_INSTRUCTIONS: &str = include_str!("../connect.codex");
pub const MAX_REQUEST_BYTES: usize = 3 << 20;

/// Trusted startup configuration, never populated from MCP input.
pub struct Config {
    pub catalogue: Arc<Catalogue>,
    pub verifier: Arc<dyn auth::TokenVerifier>,
    pub identity: auth::AuthSettings,
    pub audit: Arc<dyn audit::AuditSink>,
    pub hostname: String,
    pub enrolment_uri: String,
    pub proposals: Option<Arc<submissions::Proposals>>,
}

impl Config {
    /// Build passkey enrolment from a trusted HTTPS login origin.
    pub fn load_with_login(
        path: &Path,
        hostname: String,
        verifier: Arc<dyn auth::TokenVerifier>,
        identity: auth::AuthSettings,
        login_domain: &str,
    ) -> Result<Self> {
        let mut enrolment = reqwest::Url::parse(login_domain)?;
        ensure!(
            enrolment.scheme() == "https"
                && enrolment.host_str().is_some()
                && enrolment.username().is_empty()
                && enrolment.password().is_none()
                && enrolment.port_or_known_default() == Some(443)
                && enrolment.path() == "/"
                && enrolment.query().is_none()
                && enrolment.fragment().is_none(),
            "Use an HTTPS login origin without credentials, a path or query"
        );
        enrolment.set_path("/passkeys/add");
        enrolment
            .query_pairs_mut()
            .append_pair(
                "client_id",
                identity.client_ids.first().context("missing client ID")?,
            )
            .append_pair("redirect_uri", &format!("https://{hostname}/connect.codex"));
        Self::load(path, hostname, verifier, identity, enrolment.to_string())
    }
    pub fn load(
        path: &Path,
        hostname: String,
        verifier: Arc<dyn auth::TokenVerifier>,
        identity: auth::AuthSettings,
        enrolment_uri: String,
    ) -> Result<Self> {
        let source = File::open(path).context("open catalogue")?;
        let catalogue = Arc::new(Catalogue::from_reader(source).context("load catalogue")?);
        Ok(Self {
            catalogue,
            hostname,
            verifier,
            identity,
            enrolment_uri,
            proposals: None,
            audit: Arc::new(audit::StdoutAudit),
        })
    }
}

/// Authenticate and bound requests before passing them to the official MCP SDK.
pub fn router(config: Config, cancellation: CancellationToken) -> Result<Router> {
    let guard = Guard::new(
        config.verifier,
        config.hostname.clone(),
        config.audit,
        &config.identity.scope,
    )?;
    let service_config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_sse_keep_alive(None)
        .with_cancellation_token(cancellation)
        .with_allowed_hosts([
            config.hostname.clone(),
            "localhost".into(),
            "127.0.0.1".into(),
            "::1".into(),
        ])
        .with_allowed_origins([
            format!("https://{}:443", config.hostname),
            "http://localhost:*".into(),
            "http://127.0.0.1:*".into(),
            "http://[::1]:*".into(),
        ]);
    let metadata = serde_json::json!({"resource":config.identity.resource,"authorization_servers":[config.identity.issuer],"scopes_supported":[config.identity.scope],"bearer_methods_supported":["header"],"oauth_client_ids":config.identity.client_ids});
    let metadata_alias = metadata.clone();
    let enrolment_uri = config.enrolment_uri;
    let catalogue = config.catalogue;
    let proposals = config.proposals;
    let service: StreamableHttpService<Marketplace, LocalSessionManager> =
        StreamableHttpService::new(
            move || {
                Ok(Marketplace::new(
                    catalogue.clone(),
                    enrolment_uri.clone(),
                    proposals.clone(),
                ))
            },
            Default::default(),
            service_config,
        );
    Ok(Router::new()
        .route(
            "/health",
            get(|| async { axum::Json(serde_json::json!({"status":"ok"})) }),
        )
        .route("/connect.codex", get(|| async { CONNECTION_INSTRUCTIONS }))
        .route(
            "/.well-known/oauth-protected-resource",
            get(move || {
                let value = metadata.clone();
                async move { axum::Json(value) }
            }),
        )
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            get(move || {
                let value = metadata_alias.clone();
                async move { axum::Json(value) }
            }),
        )
        .route_service("/mcp", service)
        .layer(middleware::from_fn_with_state(
            Arc::new(guard),
            security::protect,
        )))
}

/// Run the loopback development transport with graceful shutdown.
pub async fn serve(
    listener: tokio::net::TcpListener,
    router: Router,
    cancellation: CancellationToken,
) -> Result<()> {
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(cancellation.cancelled_owned())
    .await
    .context("serve MCP")
}
