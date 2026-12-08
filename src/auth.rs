use std::{
    collections::BTreeSet,
    sync::{Arc, RwLock},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header, jwk::JwkSet};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Serialize)]
pub struct Principal {
    pub subject: String,
    pub username: String,
    pub client_id: String,
}

/// Only verified identity enters the request and audit context.
pub trait TokenVerifier: Send + Sync {
    fn verify(&self, token: &str) -> Option<Principal>;
}

#[derive(Clone)]
pub struct AuthSettings {
    pub issuer: String,
    pub client_ids: BTreeSet<String>,
    pub scope: String,
    pub resource: String,
}

#[derive(Clone)]
pub struct CognitoVerifier {
    settings: AuthSettings,
    keys: Arc<RwLock<KeyCache>>,
}

struct KeyCache {
    jwks: JwkSet,
    refreshed: Instant,
}

#[derive(Clone, Deserialize)]
struct Claims {
    sub: String,
    username: String,
    client_id: String,
    token_use: String,
    scope: String,
    aud: String,
    iat: u64,
    exp: u64,
    #[serde(rename = "cognito:groups", default)]
    groups: Vec<String>,
}

impl CognitoVerifier {
    /// Construct from a trusted key set; production obtains it over verified HTTPS.
    pub fn from_jwks(settings: AuthSettings, jwks: JwkSet) -> Result<Self> {
        validate_settings(&settings)?;
        if jwks.keys.is_empty() {
            bail!("identity provider returned no signing keys");
        }
        Ok(Self {
            settings,
            keys: Arc::new(RwLock::new(KeyCache {
                jwks,
                refreshed: Instant::now(),
            })),
        })
    }

    pub async fn discover(settings: AuthSettings, cancellation: CancellationToken) -> Result<Self> {
        validate_settings(&settings)?;
        let client = key_client()?;
        let keys = fetch_keys(&client, &settings.issuer).await?;
        let verifier = Self::from_jwks(settings, keys)?;
        tokio::spawn(
            verifier
                .clone()
                .refresh_until_cancelled(client, cancellation),
        );
        Ok(verifier)
    }
    /// Lambda execution environments can freeze background tasks between invokes.
    pub async fn refresh_for_request(&self) -> Result<()> {
        let due = self
            .keys
            .read()
            .map_err(|_| anyhow::anyhow!("identity key cache unavailable"))?
            .refreshed
            .elapsed()
            >= Duration::from_secs(300);
        if due {
            self.refresh_once(&key_client()?).await?;
        }
        Ok(())
    }
    async fn refresh_until_cancelled(
        self,
        client: reqwest::Client,
        cancellation: CancellationToken,
    ) {
        loop {
            tokio::select! {
                _ = cancellation.cancelled() => break,
                _ = tokio::time::sleep(Duration::from_secs(300)) => {
                    if self.refresh_once(&client).await.is_err() {eprintln!("identity signing-key refresh failed");}
                }
            }
        }
    }
    async fn refresh_once(&self, client: &reqwest::Client) -> Result<()> {
        let jwks = fetch_keys(client, &self.settings.issuer).await?;
        let mut cache = self
            .keys
            .write()
            .map_err(|_| anyhow::anyhow!("identity key cache unavailable"))?;
        *cache = KeyCache {
            jwks,
            refreshed: Instant::now(),
        };
        Ok(())
    }
}

impl TokenVerifier for CognitoVerifier {
    fn verify(&self, token: &str) -> Option<Principal> {
        if token.len() > 16_384 {
            return None;
        }
        let header = decode_header(token).ok()?;
        if header.alg != Algorithm::RS256 {
            return None;
        }
        let cache = self.keys.read().ok()?;
        if cache.refreshed.elapsed() > Duration::from_secs(900) {
            return None;
        }
        let key = DecodingKey::from_jwk(cache.jwks.find(header.kid.as_deref()?)?).ok()?;
        drop(cache);
        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_issuer(&[&self.settings.issuer]);
        // Cognito access tokens bind to client_id; ID tokens use aud and are rejected.
        validation.set_audience(&[&self.settings.resource]);
        validation.validate_nbf = true;
        validation.leeway = 30;
        validation.set_required_spec_claims(&["exp", "iat", "sub", "iss"]);
        let claims = decode::<Claims>(token, &key, &validation).ok()?.claims;
        if !allowed_claims(&claims, &self.settings) {
            return None;
        }
        Some(Principal {
            subject: claims.sub,
            username: claims.username,
            client_id: claims.client_id,
        })
    }
}

fn allowed_claims(claims: &Claims, settings: &AuthSettings) -> bool {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_secs());
    claims.iat <= now.saturating_add(30)
        && claims.exp.saturating_sub(claims.iat) <= 330
        && claims
            .groups
            .iter()
            .any(|group| group == "marketplace-readers")
        && claims.token_use == "access"
        && !claims.sub.is_empty()
        && !claims.username.is_empty()
        && settings.client_ids.contains(&claims.client_id)
        && claims
            .scope
            .split_ascii_whitespace()
            .any(|scope| scope == settings.scope)
        && claims.aud == settings.resource
}

fn validate_settings(settings: &AuthSettings) -> Result<()> {
    let url = reqwest::Url::parse(&settings.issuer)?;
    let host = url.host_str().context("missing identity issuer hostname")?;
    if url.scheme() != "https"
        || !host.starts_with("cognito-idp.")
        || !host.ends_with(".amazonaws.com")
        || url.username() != ""
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || settings.client_ids.is_empty()
        || settings.client_ids.iter().any(String::is_empty)
        || settings.scope.is_empty()
    {
        bail!("invalid Cognito identity settings");
    }
    Ok(())
}

async fn fetch_keys(client: &reqwest::Client, issuer: &str) -> Result<JwkSet> {
    let mut response = client
        .get(format!("{issuer}/.well-known/jwks.json"))
        .send()
        .await?
        .error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if bytes.len() + chunk.len() > 256 * 1024 {
            bail!("identity key response is too large");
        }
        bytes.extend_from_slice(&chunk);
    }
    let jwks: JwkSet = serde_json::from_slice(&bytes)?;
    if jwks.keys.is_empty() {
        bail!("identity provider returned no signing keys");
    }
    Ok(jwks)
}

fn key_client() -> Result<reqwest::Client> {
    let client = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(5))
        .build()?;
    Ok(client)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, http::StatusCode, routing::get};
    use serde_json::json;

    #[tokio::test]
    async fn fetch_refresh_and_expiry_behaviour_is_bounded_and_fail_closed() {
        let keys=json!({"keys":[{"kty":"RSA","n":"AQAB","e":"AQAB","kid":"first","alg":"RS256","use":"sig"}]}).to_string();
        let body = Arc::new(std::sync::Mutex::new(keys.clone()));
        let state = body.clone();
        let app = Router::new().route(
            "/.well-known/jwks.json",
            get(move || {
                let value = state.lock().unwrap().clone();
                async move { value }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let issuer = format!("http://{address}");
        let client = reqwest::Client::new();
        assert!(key_client().unwrap().get(&issuer).send().await.is_err());
        let jwks = fetch_keys(&client, &issuer).await.unwrap();
        assert_eq!(jwks.keys.len(), 1);
        let verifier = CognitoVerifier {
            settings: AuthSettings {
                issuer: issuer.clone(),
                client_ids: ["test".into()].into(),
                scope: "read".into(),
                resource: "https://mcp.example.test/mcp".into(),
            },
            keys: Arc::new(RwLock::new(KeyCache {
                jwks,
                refreshed: Instant::now() - Duration::from_secs(901),
            })),
        };
        verifier.refresh_once(&client).await.unwrap();
        verifier.refresh_for_request().await.unwrap();
        verifier.keys.write().unwrap().refreshed = Instant::now() - Duration::from_secs(301);
        // The production HTTPS-only client rejects the local HTTP fixture before I/O.
        assert!(verifier.refresh_for_request().await.is_err());
        verifier.refresh_once(&client).await.unwrap();
        assert!(verifier.keys.read().unwrap().refreshed.elapsed() < Duration::from_secs(1));
        for invalid in [
            "invalid".to_owned(),
            json!({"keys":[]}).to_string(),
            " ".repeat(256 * 1024 + 1),
        ] {
            *body.lock().unwrap() = invalid;
            assert!(fetch_keys(&client, &issuer).await.is_err());
            assert!(verifier.refresh_once(&client).await.is_err());
            assert_eq!(
                verifier.keys.read().unwrap().jwks.keys[0]
                    .common
                    .key_id
                    .as_deref(),
                Some("first")
            );
        }
        let cancellation = CancellationToken::new();
        cancellation.cancel();
        verifier.refresh_until_cancelled(client, cancellation).await;
        server.abort();
        let app = Router::new().route(
            "/.well-known/jwks.json",
            get(|| async { StatusCode::SERVICE_UNAVAILABLE }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        assert!(
            fetch_keys(&reqwest::Client::new(), &format!("http://{address}"))
                .await
                .is_err()
        );
        server.abort();
    }
}
