use std::{collections::BTreeSet, env, path::Path, sync::Arc};

use anyhow::{Context, Result};
use marketplace::Config;
use tokio::signal;
use tokio_util::sync::CancellationToken;

#[tokio::main]
async fn main() -> Result<()> {
    let cancellation = CancellationToken::new();
    let hostname =
        env::var("MARKETPLACE_PUBLIC_HOST").context("MARKETPLACE_PUBLIC_HOST is required")?;
    let resource = format!("https://{hostname}/mcp");
    let identity = marketplace::auth::AuthSettings {
        issuer: env::var("MARKETPLACE_ISSUER").context("MARKETPLACE_ISSUER is required")?,
        client_ids: env::var("MARKETPLACE_CLIENT_IDS")
            .context("MARKETPLACE_CLIENT_IDS is required")?
            .split(',')
            .map(str::to_owned)
            .collect::<BTreeSet<_>>(),
        scope: format!("{resource}/read"),
        resource,
    };
    let verifier = Arc::new(
        marketplace::auth::CognitoVerifier::discover(identity.clone(), cancellation.child_token())
            .await?,
    );
    let mut enrolment = reqwest::Url::parse(&format!(
        "{}/passkeys/add",
        env::var("MARKETPLACE_LOGIN_DOMAIN").context("MARKETPLACE_LOGIN_DOMAIN is required")?
    ))?;
    enrolment
        .query_pairs_mut()
        .append_pair(
            "client_id",
            identity.client_ids.first().context("missing client ID")?,
        )
        .append_pair("redirect_uri", &format!("https://{hostname}/connect.codex"));
    let mut config = Config::load(
        Path::new(&env::var("MARKETPLACE_CATALOGUE").context("MARKETPLACE_CATALOGUE is required")?),
        hostname,
        verifier.clone(),
        identity,
        enrolment.to_string(),
    )?;
    if let Ok(path) = env::var("MARKETPLACE_SUBMISSION_APP") {
        config.proposals = Some(marketplace::submissions::Proposals::load(Path::new(&path))?);
    }
    if env::var("MARKETPLACE_SUBMISSION_APP_ENABLED").as_deref() == Ok("true") {
        config.proposals = Some(marketplace::lambda::proposals_from_ssm().await?);
    }
    let lambda_origin = if env::var_os("AWS_LAMBDA_RUNTIME_API").is_some() {
        Some(marketplace::lambda::Origin::from_environment(
            config.hostname.clone(),
        )?)
    } else {
        None
    };
    let router = marketplace::router(config, cancellation.child_token())?;
    if let Some(origin) = lambda_origin {
        return marketplace::lambda::serve(router, origin, verifier).await;
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:8000")
        .await
        .context("bind loopback listener")?;
    let shutdown = cancellation.clone();
    tokio::spawn(async move {
        let mut terminate = match signal::unix::signal(signal::unix::SignalKind::terminate()) {
            Ok(signal) => signal,
            Err(_) => {
                shutdown.cancel();
                return;
            }
        };
        tokio::select! {_ = signal::ctrl_c()=>{},_ = terminate.recv()=>{}}
        shutdown.cancel();
    });
    marketplace::serve(listener, router, cancellation).await
}
