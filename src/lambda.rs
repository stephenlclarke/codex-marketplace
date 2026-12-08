//! API Gateway event adaptation. Origin trust is separate from end-user OAuth.
use crate::{
    audit::{AuditContext, StdoutAudit, TransportIdentity},
    auth::CognitoVerifier,
    submissions::Proposals,
};
use anyhow::{Context, Result, ensure};
use axum::{
    Router,
    body::Body,
    http::{HeaderValue, Request, Response, StatusCode, header},
};
use lambda_http::{RequestExt, request::RequestContext};
use sha2::{Digest, Sha256};
use std::{
    net::IpAddr,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};
use subtle::ConstantTimeEq;
use tower::ServiceExt;

pub struct Origin {
    secret: String,
    pub hostname: String,
    api_id: String,
    account_id: String,
    artifact: String,
}
impl Origin {
    pub fn new(
        secret: String,
        hostname: String,
        api_id: String,
        account_id: String,
        artifact: String,
    ) -> Result<Self> {
        ensure!(
            secret.len() == 48 && secret.bytes().all(|c| c.is_ascii_alphanumeric()),
            "Invalid origin secret"
        );
        ensure!(
            !api_id.is_empty() && api_id.bytes().all(|c| c.is_ascii_alphanumeric()),
            "Invalid API ID"
        );
        ensure!(
            account_id.len() == 12 && account_id.bytes().all(|c| c.is_ascii_digit()),
            "Invalid account ID"
        );
        ensure!(
            artifact.len() == 64 && artifact.bytes().all(|c| c.is_ascii_hexdigit()),
            "Invalid release digest"
        );
        Ok(Self {
            secret,
            hostname,
            api_id,
            account_id,
            artifact,
        })
    }
    pub fn from_environment(hostname: String) -> Result<Self> {
        let read =
            |name| std::env::var(name).with_context(|| format!("{name} is required for Lambda"));
        Self::new(
            read("MARKETPLACE_ORIGIN_SECRET")?,
            hostname,
            read("MARKETPLACE_API_ID")?,
            read("MARKETPLACE_ACCOUNT_ID")?,
            read("MARKETPLACE_ARTIFACT_SHA256")?,
        )
    }
    fn accepts(&self, request: &lambda_http::Request) -> bool {
        let mut values = request.headers().get_all("x-marketplace-origin").iter();
        let Some(value) = values.next() else {
            return false;
        };
        if values.next().is_some() {
            return false;
        }
        let actual = Sha256::digest(value.as_bytes());
        let expected = Sha256::digest(self.secret.as_bytes());
        bool::from(actual.ct_eq(&expected))
    }
    fn identity(&self, request: &lambda_http::Request) -> Result<TransportIdentity> {
        let Some(RequestContext::ApiGatewayV2(context)) = request.request_context_ref() else {
            anyhow::bail!("Only API Gateway HTTP API events are accepted");
        };
        ensure!(
            context.apiid.as_deref() == Some(&self.api_id)
                && context.account_id.as_deref() == Some(&self.account_id),
            "Unexpected API event source"
        );
        let peer = context
            .http
            .source_ip
            .as_deref()
            .context("API source address missing")?
            .parse::<IpAddr>()?;
        // CloudFront appends the real viewer address. API Gateway can append the
        // edge address; discard only that independently verified final peer.
        // A rejected direct-origin request must not supply its own audit address.
        let forwarded = if self.accepts(request) {
            request.headers().get("x-forwarded-for")
        } else {
            None
        };
        let viewer = forwarded
            .and_then(|h| h.to_str().ok())
            .and_then(|value| {
                value
                    .rsplit(',')
                    .map(str::trim)
                    .map(str::parse::<IpAddr>)
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .ok()
            })
            .and_then(|ips| ips.into_iter().find(|ip| *ip != peer))
            .unwrap_or(peer);
        let request_id = context
            .request_id
            .clone()
            .context("Missing gateway request ID")?;
        ensure!(
            request_id.len() <= 128
                && request_id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._=-".contains(&c)),
            "Invalid gateway request ID"
        );
        Ok(TransportIdentity {
            request_id,
            source_ip: viewer,
        })
    }
}
fn denied(identity: Option<&TransportIdentity>) -> Result<Response<lambda_http::Body>> {
    let audit = AuditContext {
        request_id: identity.map_or_else(
            || uuid::Uuid::new_v4().to_string(),
            |i| i.request_id.clone(),
        ),
        route: "origin",
        source_ip: identity.map(|i| i.source_ip),
        principal: None,
        sink: Arc::new(StdoutAudit),
        started: Instant::now(),
    };
    ensure!(
        audit.record("http_request", "other", None, "origin_rejected", Some(403)),
        "Audit sink unavailable"
    );
    Ok(Response::builder()
        .status(StatusCode::FORBIDDEN)
        .header(header::CACHE_CONTROL, "no-store")
        .body(lambda_http::Body::Text("Forbidden".into()))?)
}
/// Testable request boundary; no direct HTTP request can manufacture AWS context.
pub async fn dispatch(
    router: Router,
    origin: &Origin,
    request: lambda_http::Request,
) -> Result<Response<lambda_http::Body>> {
    let identity = origin.identity(&request).ok();
    if identity.is_none() || !origin.accepts(&request) {
        return denied(identity.as_ref());
    }
    let identity = identity.context("Missing verified transport identity")?;
    let (mut parts, body) = request.into_parts();
    parts.headers.remove("x-marketplace-origin");
    parts.headers.remove("x-forwarded-for");
    parts
        .headers
        .insert(header::HOST, HeaderValue::from_str(&origin.hostname)?);
    parts.extensions.insert(identity);
    let body = match body {
        lambda_http::Body::Empty => Body::empty(),
        lambda_http::Body::Text(text) => Body::from(text),
        lambda_http::Body::Binary(bytes) => Body::from(bytes),
        _ => anyhow::bail!("Unsupported request body"),
    };
    let response = router.oneshot(Request::from_parts(parts, body)).await?;
    let (mut parts, body) = response.into_parts();
    parts.headers.insert(
        "x-marketplace-release",
        HeaderValue::from_str(&origin.artifact)?,
    );
    let bytes = axum::body::to_bytes(body, 6 * 1024 * 1024).await?;
    Ok(Response::from_parts(
        parts,
        lambda_http::Body::Binary(bytes.to_vec()),
    ))
}
pub async fn serve(router: Router, origin: Origin, verifier: Arc<CognitoVerifier>) -> Result<()> {
    let origin = Arc::new(origin);
    lambda_http::run(lambda_http::service_fn(move |request| {
        let router = router.clone();
        let origin = origin.clone();
        let verifier = verifier.clone();
        async move {
            // A warm environment may have spent hours frozen since its last invoke.
            if origin.accepts(&request) {
                verifier.refresh_for_request().await?;
            }
            dispatch(router, &origin, request).await.map_err(|_| {
                lambda_http::Error::from("MCP request failed; sensitive diagnostics suppressed")
            })
        }
    }))
    .await
    .map_err(|_| anyhow::anyhow!("Lambda runtime stopped"))
}

/// Sign a single fixed SSM request with Lambda's temporary execution-role credentials.
pub fn sign_parameter_request(
    credentials: aws_credential_types::Credentials,
    region: &str,
    time: SystemTime,
) -> Result<Request<Vec<u8>>> {
    use aws_sigv4::{
        http_request::{SignableBody, SignableRequest, SigningSettings, sign},
        sign::v4,
    };
    ensure!(region == "eu-north-1", "Unexpected SSM region");
    let url = format!("https://ssm.{region}.amazonaws.com/");
    let body = serde_json::to_vec(
        &serde_json::json!({"Name":"/personal-marketplace/github-app","WithDecryption":true}),
    )?;
    let identity = credentials.into();
    let params = v4::SigningParams::builder()
        .identity(&identity)
        .region(region)
        .name("ssm")
        .time(time)
        .settings(SigningSettings::default())
        .build()?
        .into();
    let headers = [
        ("content-type", "application/x-amz-json-1.1"),
        ("x-amz-target", "AmazonSSM.GetParameter"),
    ];
    let signable = SignableRequest::new(
        "POST",
        &url,
        headers.into_iter(),
        SignableBody::Bytes(&body),
    )?;
    let (instructions, _) = sign(signable, &params)?.into_parts();
    let mut request = Request::builder()
        .method("POST")
        .uri(url)
        .header("content-type", "application/x-amz-json-1.1")
        .header("x-amz-target", "AmazonSSM.GetParameter")
        .body(body)?;
    instructions.apply_to_request_http1x(&mut request);
    Ok(request)
}
pub async fn proposals_from_ssm() -> Result<Arc<Proposals>> {
    let get = |name| std::env::var(name).with_context(|| format!("Lambda role is missing {name}"));
    let credentials = aws_credential_types::Credentials::new(
        get("AWS_ACCESS_KEY_ID")?,
        get("AWS_SECRET_ACCESS_KEY")?,
        Some(get("AWS_SESSION_TOKEN")?),
        None,
        "lambda-execution-role",
    );
    let request = sign_parameter_request(credentials, &get("AWS_REGION")?, SystemTime::now())?;
    let client = reqwest::Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(8))
        .build()?;
    fetch_parameter(&client, request).await
}
/// Shared bounded response boundary; the caller fixes the signed AWS endpoint.
pub async fn fetch_parameter(
    client: &reqwest::Client,
    request: Request<Vec<u8>>,
) -> Result<Arc<Proposals>> {
    let (parts, body) = request.into_parts();
    let mut response = client
        .post(parts.uri.to_string())
        .headers(parts.headers)
        .body(body)
        .send()
        .await?;
    ensure!(
        response.status().is_success(),
        "SSM rejected submission App access"
    );
    ensure!(
        response.content_length().is_none_or(|size| size <= 32768),
        "SSM response too large"
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(bytes.len() + chunk.len() <= 32768, "SSM response too large");
        bytes.extend_from_slice(&chunk);
    }
    let value: serde_json::Value = serde_json::from_slice(&bytes)?;
    let secret = value["Parameter"]["Value"]
        .as_str()
        .context("SSM returned no App configuration")?;
    Proposals::from_bytes(secret.as_bytes())
}
