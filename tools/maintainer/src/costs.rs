//! Bounded AWS-only pricing runs, trusted report reuse and PR annotations.
use crate::{env, git, source};
use anyhow::{Context, Result, ensure};
use reqwest::{blocking::Client, redirect::Policy};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};
const REPOSITORY: &str = "stephenlclarke/codex-marketplace";
const VERSION: &str = "2.1.12";
const MARKER: &str = "<!-- marketplace-infracost -->";

pub fn github_path(path: &str) -> bool {
    regex::Regex::new(r"^(?:issues/[1-9][0-9]*/comments(?:\?per_page=100&page=[1-9][0-9]*)?|issues/comments/[1-9][0-9]*|pulls/[1-9][0-9]*/files\?per_page=100&page=[1-9][0-9]*)$").is_ok_and(|r|r.is_match(path))
}
pub trait Github {
    fn request(&self, path: &str, method: &str, body: Option<&Value>) -> Result<Value>;
}
pub struct Api {
    client: Client,
    token: String,
}
impl Api {
    pub fn from_environment() -> Result<Self> {
        Ok(Self {
            client: Client::builder()
                .timeout(Duration::from_secs(30))
                .redirect(Policy::none())
                .build()?,
            token: env("GITHUB_TOKEN")?,
        })
    }
}
impl Github for Api {
    fn request(&self, path: &str, method: &str, body: Option<&Value>) -> Result<Value> {
        let request = repository_request(&self.client, &self.token, path, method, body)?;
        let response = self
            .client
            .execute(request)
            .context("Repository API unavailable")?;
        ensure!(
            response.status().is_success(),
            "Repository API rejected the operation"
        );
        Ok(response.json()?)
    }
}
/// Build only fixed-repository requests after strict relative-path validation.
pub fn repository_request(
    client: &Client,
    token: &str,
    path: &str,
    method: &str,
    body: Option<&Value>,
) -> Result<reqwest::blocking::Request> {
    ensure!(github_path(path), "Unsupported repository API path");
    let url = format!("https://api.github.com/repos/{REPOSITORY}/{path}");
    let mut request = client
        .request(method.parse()?, url)
        .bearer_auth(token)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .header("User-Agent", "marketplace-maintainer");
    if let Some(body) = body {
        request = request.json(body);
    }
    Ok(request.build()?)
}
pub fn archive_target(os: &str, architecture: &str) -> Result<(&'static str, &'static str)> {
    // Public SHA-256 values from the pinned official Infracost CI release.
    match (os, architecture) {
        ("linux", "x86_64") => Ok((
            "linux_amd64",
            "e86707e1e9bb6d3a7d1cf18aa5aa0e3d97779b0fc7281f32c4b4c07976a14d5f",
        )),
        ("linux", "aarch64") => Ok((
            "linux_arm64",
            "ee403afa72060fccd8ab533bb296bc94ae899460f9b2d68be9155e7944f233ea",
        )),
        ("macos", "aarch64") => Ok((
            "darwin_arm64",
            "1f867629852648768d52219cf5fd93c2432db46f5f6840665f6113f5e0d54aa5",
        )),
        ("macos", "x86_64") => Ok((
            "darwin_amd64",
            "939d59d320a898799b4acf6301c26b2a247c63601d64537de83629317ce4c3d4",
        )),
        _ => anyhow::bail!("Unsupported pricing CLI platform"),
    }
}
pub fn extract_archive(bytes: &[u8], checksum: &str, destination: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    ensure!(
        bytes.len() <= 64 * 1024 * 1024 && format!("{:x}", Sha256::digest(bytes)) == checksum,
        "Pricing CLI checksum mismatch"
    );
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
    let mut found = false;
    for entry in archive.entries()? {
        let mut entry = entry?;
        if entry.path()?.as_ref() != Path::new("infracost-ci") {
            continue;
        }
        ensure!(
            !found && entry.header().entry_type().is_file() && entry.size() <= 256 * 1024 * 1024,
            "Invalid pricing executable archive"
        );
        source::safe_directories(
            destination
                .parent()
                .context("Invalid executable location")?,
        )?;
        fs::create_dir_all(destination.parent().context("Missing executable parent")?)?;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(destination)?;
        std::io::copy(&mut entry, &mut file)?;
        file.flush()?;
        fs::set_permissions(destination, fs::Permissions::from_mode(0o700))?;
        found = true;
    }
    ensure!(found, "Pricing CLI executable missing");
    Ok(())
}
pub fn ensure_binary(root: &Path) -> Result<PathBuf> {
    let binary = root.join(format!("build/tools/infracost-ci-{VERSION}/infracost-ci"));
    ensure!(!binary.is_symlink(), "Redirected pricing executable");
    if binary.is_file() {
        return Ok(binary);
    }
    let (name, checksum) = archive_target(std::env::consts::OS, std::env::consts::ARCH)?;
    let url = format!(
        "https://github.com/infracost/ci/releases/download/v{VERSION}/infracost-ci_{name}.tar.gz"
    );
    let bytes = crate::install::verified_download(&url, checksum, 64 * 1024 * 1024, 5)?;
    extract_archive(&bytes, checksum, &binary)?;
    Ok(binary)
}
pub fn vendor_environment(
    values: impl IntoIterator<Item = (String, String)>,
) -> Vec<(String, String)> {
    const ALLOWED: &[&str] = &[
        "PATH",
        "HOME",
        "LANG",
        "TMPDIR",
        "SSL_CERT_FILE",
        "REQUESTS_CA_BUNDLE",
        "GITHUB_ACTIONS",
        "GITHUB_REPOSITORY",
        "GITHUB_SERVER_URL",
        "GITHUB_RUN_ID",
        "GITHUB_EVENT_NAME",
        "GITHUB_EVENT_PATH",
        "GITHUB_HEAD_REF",
        "GITHUB_BASE_REF",
        "GITHUB_REF_NAME",
        "GITHUB_REF_TYPE",
        "INFRACOST_CLI_AUTHENTICATION_TOKEN",
    ];
    values
        .into_iter()
        .filter(|(key, _)| ALLOWED.contains(&key.as_str()))
        .collect()
}
pub fn run_vendor(root: &Path, args: &[String]) -> Result<()> {
    let binary = ensure_binary(root)?;
    let status = Command::new(binary)
        .args(args)
        .env_clear()
        .envs(vendor_environment(std::env::vars()))
        .output()?;
    ensure!(
        status.status.success(),
        "Pricing estimate failed; credentials, quota and vendor diagnostics were not printed"
    );
    Ok(())
}
pub fn annotation_text(message: &str, path: &str, line: u64, warning: bool) -> Result<String> {
    ensure!(
        regex::Regex::new(r"^infra/[A-Za-z0-9_./-]+\.tf$")?.is_match(path),
        "Invalid annotation path"
    );
    let visible = if message.len() > 3000 {
        if let Some((_, cost)) = message.split_once("**Monthly estimate") {
            format!(
                "**Monthly estimate{}\n\nBefore credits, tax and unmodelled usage. See the PR comment for the full report.",
                cost.split("\nThere are also")
                    .next()
                    .unwrap_or_default()
                    .split("\nThis comment")
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take(2300)
                    .collect::<String>()
            )
        } else {
            message.chars().take(3000).collect()
        }
    } else {
        message.into()
    };
    let escaped = visible
        .replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A");
    let level = if warning { "warning" } else { "notice" };
    Ok(format!(
        "::{level} file={path},line={},title=Infracost AWS cost estimate::{escaped}",
        line.max(1)
    ))
}
pub fn annotate(message: &str, location: &(String, u64), warning: bool) -> Result<()> {
    println!(
        "{}",
        annotation_text(message, &location.0, location.1, warning)?
    );
    crate::append_output(
        "GITHUB_STEP_SUMMARY",
        &format!("\n### Infracost\n\n{message}\n"),
    )
}
fn page(value: Value) -> Result<Vec<Value>> {
    let values = value.as_array().context("Invalid repository page")?;
    ensure!(
        values.iter().all(Value::is_object),
        "Invalid repository page record"
    );
    Ok(values.clone())
}
pub fn changed_location(api: &impl Github, number: u64) -> Result<Option<(String, u64)>> {
    let valid_path = regex::Regex::new(r"^infra/[A-Za-z0-9_./-]+\.tf$")?;
    for index in 1..=30 {
        let files = page(api.request(
            &format!("pulls/{number}/files?per_page=100&page={index}"),
            "GET",
            None,
        )?)?;
        let aws = files
            .iter()
            .filter(|v| {
                v["filename"]
                    .as_str()
                    .is_some_and(|v| v.starts_with("infra/"))
            })
            .collect::<Vec<_>>();
        for item in &aws {
            let name = item["filename"].as_str().context("Invalid changed file")?;
            if item["status"] == "removed" || !valid_path.is_match(name) {
                continue;
            }
            let patch = item["patch"].as_str().unwrap_or_default();
            let re = regex::Regex::new(r"@@ -\d+(?:,\d+)? \+(\d+)")?;
            let line = re
                .captures(patch)
                .and_then(|c| c[1].parse::<u64>().ok())
                .unwrap_or(1)
                .max(1);
            return Ok(Some((name.into(), line)));
        }
        if !aws.is_empty() {
            return Ok(Some(("infra/main.tf".into(), 1)));
        }
        if files.len() < 100 {
            break;
        }
    }
    Ok(None)
}
pub fn existing_comment(api: &impl Github, number: u64) -> Result<Option<Value>> {
    for index in 1..=10 {
        let comments = page(api.request(
            &format!("issues/{number}/comments?per_page=100&page={index}"),
            "GET",
            None,
        )?)?;
        for comment in &comments {
            if ["github-actions[bot]", "stephenlclarke"]
                .contains(&comment["user"]["login"].as_str().unwrap_or_default())
                && comment["body"]
                    .as_str()
                    .is_some_and(|b| b.starts_with(MARKER))
            {
                return Ok(Some(comment.clone()));
            }
        }
        if comments.len() < 100 {
            break;
        }
    }
    Ok(None)
}
pub fn trusted(event: &Value, actor: &str) -> bool {
    actor == "22142777" && event["pull_request"]["head"]["repo"]["id"] == 1488444792_u64
}
pub fn redact(mut report: String, secrets: &[String]) -> String {
    for secret in secrets.iter().filter(|v| !v.is_empty()) {
        report = report.replace(secret, "[redacted]");
    }
    report
}
pub fn report_body(report: &str, fingerprint: &str) -> String {
    format!("{MARKER}\n{fingerprint}\n\n{report}\n\nEstimates are before account credits, tax and unmodelled usage.").chars().take(65_000).collect()
}
pub fn pr(root: &Path) -> Result<()> {
    let event = source::load(Path::new(&env("GITHUB_EVENT_PATH")?))?;
    let actor = std::env::var("GITHUB_ACTOR_ID").unwrap_or_default();
    let token_ready =
        std::env::var("INFRACOST_CLI_AUTHENTICATION_TOKEN").is_ok_and(|v| !v.is_empty());
    let secrets = [
        "INFRACOST_CLI_AUTHENTICATION_TOKEN",
        "GITHUB_TOKEN",
        "GH_TOKEN",
        "GITLAB_TOKEN",
    ]
    .iter()
    .filter_map(|key| std::env::var(key).ok())
    .collect::<Vec<_>>();
    price_pr(
        PrContext {
            root,
            event: &event,
            actor: &actor,
            token_ready,
            secrets: &secrets,
        },
        &Api::from_environment()?,
        || {
            pricing_inputs(
                root,
                Path::new(&env("COST_BASE_PATH")?),
                Path::new(&env("COST_HEAD_PATH")?),
            )
        },
        |args| run_vendor(root, args),
    )
}
pub fn pricing_inputs(root: &Path, base: &Path, head: &Path) -> Result<(PathBuf, PathBuf, String)> {
    let base = base.canonicalize()?;
    let head = head.canonicalize()?;
    let month = crate::run(root, "date", &["-u", "+%Y-%m"])?;
    let fingerprint = format!(
        "<!-- infracost-inputs:{}:{}:{} -->",
        month.trim(),
        git(&base, &["rev-parse", "HEAD:infra"])?.trim(),
        git(&head, &["rev-parse", "HEAD:infra"])?.trim()
    );
    Ok((base, head, fingerprint))
}
/// All quota, trust, cache and publication decisions are testable without a vendor run.
pub struct PrContext<'a> {
    pub root: &'a Path,
    pub event: &'a Value,
    pub actor: &'a str,
    pub token_ready: bool,
    pub secrets: &'a [String],
}
pub fn price_pr(
    context: PrContext<'_>,
    api: &impl Github,
    inputs: impl FnOnce() -> Result<(PathBuf, PathBuf, String)>,
    vendor: impl FnOnce(&[String]) -> Result<()>,
) -> Result<()> {
    let PrContext {
        root,
        event,
        actor,
        token_ready,
        secrets,
    } = context;
    let number = event["pull_request"]["number"]
        .as_u64()
        .context("Missing PR number")?;
    let Some(location) = changed_location(api, number)? else {
        println!("No AWS changes; no pricing run used");
        return Ok(());
    };
    if !trusted(event, actor) {
        return annotate(
            "Pricing requires a trusted owner run. No credential used.",
            &location,
            true,
        );
    }
    if !token_ready {
        return annotate(
            "Configure the dedicated Infracost CLI token. No pricing run used; no zero-cost estimate is implied.",
            &location,
            true,
        );
    }
    let (base, head, fingerprint) = inputs()?;
    let previous = existing_comment(api, number)?;
    if let Some(body) = previous
        .as_ref()
        .and_then(|p| p["body"].as_str())
        .filter(|body| body.contains(&fingerprint))
    {
        return annotate(
            &format!("{body}\n\nReused: AWS inputs unchanged; no additional pricing run used."),
            &location,
            false,
        );
    }
    let report = root.join("build/infracost-comment.md");
    fs::create_dir_all(root.join("build"))?;
    let pr = &event["pull_request"];
    let args = vec![
        "diff".into(),
        format!("--base-path={}", base.display()),
        format!("--head-path={}", head.display()),
        format!("--repo-url=https://github.com/{REPOSITORY}"),
        format!("--pr-number={number}"),
        format!(
            "--pr-url={}",
            pr["html_url"].as_str().context("Missing PR URL")?
        ),
        format!(
            "--pr-author={}",
            pr["user"]["login"].as_str().context("Missing PR author")?
        ),
        format!(
            "--pr-title={}",
            pr["title"].as_str().context("Missing PR title")?
        ),
        format!("--comment-out-file={}", report.display()),
    ];
    vendor(&args)?;
    let text = redact(fs::read_to_string(report)?, secrets);
    let body = report_body(&text, &fingerprint);
    let path = if let Some(comment) = previous {
        format!(
            "issues/comments/{}",
            comment["id"].as_u64().context("Invalid existing comment")?
        )
    } else {
        format!("issues/{number}/comments")
    };
    let method = if path.starts_with("issues/comments/") {
        "PATCH"
    } else {
        "POST"
    };
    api.request(&path, method, Some(&json!({"body":body})))?;
    annotate(&body, &location, false)
}
pub fn baseline(root: &Path) -> Result<()> {
    if std::env::var("AWS_DEPLOYMENT_CHANGED").unwrap_or_default() != "true" {
        println!("No deployed AWS changes; no pricing run used");
        return Ok(());
    }
    let location = ("infra/main.tf".into(), 1);
    if std::env::var("INFRACOST_CLI_AUTHENTICATION_TOKEN")
        .unwrap_or_default()
        .is_empty()
    {
        return annotate(
            "Deployment pricing token missing; no run used",
            &location,
            true,
        );
    }
    run_vendor(root, &["scan".into(), format!("--path={}", root.display())])?;
    annotate(
        "Updated deployed AWS cost baseline (one pricing run)",
        &location,
        false,
    )
}
pub fn managed_changes(plan: &Value) -> bool {
    plan["resource_changes"].as_array().is_some_and(|changes| {
        changes.iter().any(|c| {
            c["mode"] == "managed"
                && c["change"]["actions"] != json!(["no-op"])
                && c["change"]["actions"] != json!(["read"])
        })
    })
}
pub fn plan_summary(root: &Path, plan: &Path) -> Result<()> {
    let plan = plan.canonicalize()?;
    let data = crate::run(
        root,
        "terraform",
        &[
            "-chdir=infra",
            "show",
            "-json",
            plan.to_str().context("Invalid plan path")?,
        ],
    )?;
    summarize_plan(&source::parse_json(&data)?)
}
pub fn summarize_plan(plan: &Value) -> Result<()> {
    let changed = managed_changes(plan);
    crate::append_output("GITHUB_OUTPUT", &format!("aws_changes={changed}\n"))?;
    println!("AWS deployment contains managed-resource changes: {changed}");
    Ok(())
}
