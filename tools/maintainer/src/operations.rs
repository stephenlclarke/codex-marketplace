//! Local owner operations. Sensitive values never enter tool arguments or logs.
use crate::{env, git, release, source};
use anyhow::{Context, Result, ensure};
use regex::Regex;
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::Path,
    time::{Duration, Instant},
};

pub fn store_app(root: &Path, app_id: u64, installation_id: u64, key: &Path) -> Result<()> {
    ensure!(
        app_id > 0 && installation_id > 0,
        "App and installation IDs must be positive"
    );
    let meta = key.symlink_metadata()?;
    ensure!(
        meta.is_file()
            && meta.permissions().mode() & 0o077 == 0
            && (100..=8192).contains(&meta.len()),
        "Use an owner-only regular private-key file"
    );
    crate::run(
        root,
        "openssl",
        &[
            "pkey",
            "-in",
            key.to_str().context("Invalid key path")?,
            "-check",
            "-noout",
        ],
    )?;
    ensure!(
        crate::run(
            root,
            "aws",
            &[
                "sts",
                "get-caller-identity",
                "--query",
                "Account",
                "--output",
                "text"
            ]
        )?
        .trim()
            == "426770175389",
        "Select the authorised AWS account"
    );
    let value = serde_json::to_vec(
        &json!({"app_id":app_id,"installation_id":installation_id,"private_key":fs::read_to_string(key)?}),
    )?;
    ensure!(value.len() <= 4096, "App exceeds standard parameter size");
    let mut temporary = tempfile::NamedTempFile::new()?;
    temporary.write_all(&value)?;
    temporary.flush()?;
    crate::run(
        root,
        "aws",
        &[
            "ssm",
            "put-parameter",
            "--name",
            "/personal-marketplace/github-app",
            "--type",
            "SecureString",
            "--tier",
            "Standard",
            "--overwrite",
            "--value",
            &format!("file://{}", temporary.path().display()),
            "--region",
            "eu-north-1",
        ],
    )?;
    println!("Stored owner App in the authorised account's SecureString parameter");
    Ok(())
}
pub fn prepare_release(root: &Path) -> Result<()> {
    git(
        root,
        &[
            "fetch",
            "origin",
            "+refs/heads/*:refs/remotes/origin/*",
            "--tags",
        ],
    )?;
    let head = git(root, &["rev-parse", "origin/main"])?.trim().to_string();
    crate::append_output("GITHUB_OUTPUT", &format!("source_head={head}\n"))?;
    let has_release = crate::output(
        root,
        "git",
        &[
            "show-ref",
            "--verify",
            "--quiet",
            "refs/remotes/origin/release",
        ],
    )?
    .status
    .success();
    let plan = if has_release {
        let previous = release::marker_source(root, "origin/release")?
            .context("Release branch has no valid protected source marker")?;
        git(root, &["checkout", "--detach", "origin/release"])?;
        git(root, &["read-tree", "--reset", "-u", &head])?;
        release::check(root, &previous, &head, None, false, true)?;
        release::prepare(root, Some((&previous, &head)), true, true)?
    } else {
        git(root, &["checkout", "--detach", &head])?;
        release::prepare(root, None, true, false)?
    };
    source::write(
        &root.join("build/release-plan.json"),
        &serde_json::to_value(&plan)?,
    )?;
    let changed = plan.bootstrap
        || !crate::output(root, "git", &["diff", "--cached", "--quiet"])?
            .status
            .success()
        || !crate::output(root, "git", &["diff", "--quiet"])?
            .status
            .success();
    crate::append_output("GITHUB_OUTPUT", &format!("release_prepared={changed}\n"))?;
    Ok(())
}
pub fn publish_release(root: &Path) -> Result<()> {
    let plan: release::Plan =
        serde_json::from_value(source::load(&root.join("build/release-plan.json"))?)?;
    git(root, &["config", "user.name", "github-actions[bot]"])?;
    git(
        root,
        &[
            "config",
            "user.email",
            "41898282+github-actions[bot]@users.noreply.github.com",
        ],
    )?;
    git(root, &["add", "-A"])?;
    if !crate::output(root, "git", &["diff", "--cached", "--quiet"])?
        .status
        .success()
    {
        git(
            root,
            &["commit", "-m", "chore(release): publish generated plugins"],
        )?;
    } else if plan.bootstrap {
        git(
            root,
            &[
                "commit",
                "--allow-empty",
                "-m",
                "chore(release): publish generated plugins",
            ],
        )?;
    }
    release::create_tags(root, &plan, &env("SOURCE_HEAD")?)?;
    git(
        root,
        &[
            "push",
            "--atomic",
            "origin",
            "HEAD:refs/heads/release",
            "--follow-tags",
        ],
    )?;
    Ok(())
}
pub fn rollback(root: &Path, tag: &str, reason: &str) -> Result<()> {
    ensure!(Regex::new(r"^skill/[a-z0-9]+(?:-[a-z0-9]+)*/v(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)$")?.is_match(tag),"Invalid immutable skill tag");
    git(root, &["fetch", "--tags"])?;
    let name = tag
        .strip_prefix("skill/")
        .and_then(|v| v.split_once("/v"))
        .context("Invalid rollback reference")?
        .0;
    let commit = git(
        root,
        &[
            "rev-parse",
            "--verify",
            &format!("refs/tags/{tag}^{{commit}}"),
        ],
    )?;
    git(
        root,
        &[
            "cat-file",
            "-e",
            &format!("{tag}:plugins/{name}/skills/{name}/SKILL.md"),
        ],
    )?;
    crate::append_output(
        "GITHUB_STEP_SUMMARY",
        &format!(
            "## Skill rollback reference\n\n- Tag: `{tag}`\n- Commit: `{}`\n- Reason: {reason}\n",
            commit.trim()
        ),
    )
}

pub fn entropy(value: &str) -> f64 {
    let mut counts = std::collections::BTreeMap::new();
    for byte in value.bytes() {
        *counts.entry(byte).or_insert(0_u32) += 1;
    }
    let len = value.len() as f64;
    counts
        .values()
        .map(|n| {
            let p = f64::from(*n) / len;
            -p * p.log2()
        })
        .sum()
}
pub fn secret_line(line: &str) -> Result<bool> {
    if line.contains("pragma: allowlist secret") {
        return Ok(false);
    }
    static PATTERNS: std::sync::LazyLock<regex::RegexSet> = std::sync::LazyLock::new(|| {
        // These constant patterns are part of the scanner, never caller input.
        regex::RegexSet::new([
            r"-----BEGIN (?:RSA |EC |OPENSSH )?PRIVATE KEY-----",
            r"\b(?:AKIA|ASIA)[A-Z0-9]{16}\b",
            r"\b(?:gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{40,})\b",
            r"\b(?:xox[baprs]-[A-Za-z0-9-]{20,}|sk-(?:proj-)?[A-Za-z0-9_-]{24,})\b",
            r#"(?i)(?:password|api[_-]?key|secret|token)\s*[=:]\s*["']?([A-Za-z0-9_+/=-]{24,})"#,
        ])
        .expect("valid constant secret patterns")
    });
    static TOKENS: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(r"[A-Za-z0-9+/=_-]{32,}").expect("valid constant token pattern")
    });
    if PATTERNS.is_match(line) {
        return Ok(true);
    }
    for token in TOKENS.find_iter(line) {
        let v = token.as_str();
        let checksum = v.len() == 64 && v.bytes().all(|c| c.is_ascii_hexdigit());
        if !checksum && v.len() <= 256 && entropy(v) > 4.7 && v.bytes().any(|c| c.is_ascii_digit())
        {
            return Ok(true);
        }
    }
    Ok(false)
}
pub fn ignored_scan(path: &str) -> bool {
    path.split('/').any(|part| {
        [
            ".git",
            ".venv",
            ".terraform",
            "node_modules",
            "build",
            "target",
            "__pycache__",
        ]
        .contains(&part)
    }) || ["Cargo.lock", "package-lock.json"].contains(&path)
        || path.ends_with(".terraform.lock.hcl")
        || path.contains(".tfstate")
        || path.ends_with(".tfplan")
        || path.starts_with(".coverage")
}
pub fn scan_secrets(root: &Path) -> Result<()> {
    let paths = git(
        root,
        &[
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "-z",
        ],
    )?;
    let mut findings = Vec::new();
    for path in paths
        .split('\0')
        .filter(|p| !p.is_empty() && !ignored_scan(p))
    {
        let file = root.join(path);
        if !file.exists() {
            continue;
        }
        ensure!(
            !file.is_symlink(),
            "Secret scan refuses redirected repository content"
        );
        let bytes = fs::read(file)?;
        let Ok(text) = std::str::from_utf8(&bytes) else {
            continue;
        };
        for (number, line) in text.lines().enumerate() {
            if secret_line(line)? {
                findings.push(format!("{path}:{}", number + 1));
            }
        }
    }
    ensure!(
        findings.is_empty(),
        "Possible secrets at {} (values suppressed)",
        findings.join(", ")
    );
    let scanner = root.join("build/tools/ripsecrets-0.1.11/bin/ripsecrets");
    ensure!(
        scanner.is_file(),
        "Install the pinned Rust secret scanner with make security"
    );
    let result = std::process::Command::new(scanner)
        .arg("--strict-ignore")
        .arg("--")
        .args(
            paths
                .split('\0')
                .filter(|p| !p.is_empty() && !ignored_scan(p) && root.join(p).is_file()),
        )
        .current_dir(root)
        .output()?;
    ensure!(
        result.status.success(),
        "Rust secret scanner reported findings or failed; secret values suppressed"
    );
    println!("Secret scan passed");
    Ok(())
}

pub fn verify_public_metadata(metadata: &Value, endpoint: &str) -> Result<()> {
    ensure!(
        metadata["resource"] == endpoint
            && metadata["authorization_servers"]
                .as_array()
                .is_some_and(|v| v.len() == 1)
            && metadata["oauth_client_ids"]
                .as_array()
                .is_some_and(|v| !v.is_empty()),
        "OAuth metadata is incomplete"
    );
    Ok(())
}
#[derive(Clone)]
pub struct ProbeResponse {
    pub status: u16,
    pub headers: std::collections::BTreeMap<String, String>,
    pub body: String,
}
pub trait Probe {
    fn request(&self, method: &str, url: &str, token: Option<&str>) -> Result<ProbeResponse>;
}
pub struct HttpsProbe(pub reqwest::blocking::Client);
impl Probe for HttpsProbe {
    fn request(&self, method: &str, url: &str, token: Option<&str>) -> Result<ProbeResponse> {
        use std::io::Read;
        let mut request = self.0.request(method.parse()?, url);
        if method == "POST" {
            request = request
                .header("content-type", "application/json")
                .header("accept", "application/json, text/event-stream")
                .body("{}");
        }
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        let response = request.send()?;
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .filter_map(|(k, v)| v.to_str().ok().map(|v| (k.to_string(), v.to_owned())))
            .collect();
        let mut body = String::new();
        response.take(65537).read_to_string(&mut body)?;
        ensure!(body.len() <= 65536, "Oversize verification response");
        Ok(ProbeResponse {
            status,
            headers,
            body,
        })
    }
}
pub fn healthy(response: &ProbeResponse, artifact: Option<&str>) -> bool {
    response.status == 200
        && source::parse_json(&response.body).is_ok_and(|v| v == json!({"status":"ok"}))
        && artifact.is_none_or(|a| {
            response
                .headers
                .get("x-marketplace-release")
                .is_some_and(|v| v == a)
        })
}
/// Deterministic checks are shared by real HTTPS verification and offline tests.
pub fn verify_endpoints(outputs: &Value, probe: &impl Probe) -> Result<()> {
    let endpoint = outputs["mcp_url"]["value"]
        .as_str()
        .context("Missing endpoint")?;
    let base = endpoint
        .strip_suffix("/mcp")
        .context("Unexpected endpoint")?;
    let health = probe.request("GET", &format!("{base}/health"), None)?;
    ensure!(
        healthy(&health, outputs["artifact_sha256"]["value"].as_str()),
        "Wrong or unhealthy deployed release"
    );
    ensure!(
        health
            .headers
            .get("strict-transport-security")
            .is_some_and(|v| v == "max-age=31536000")
            && health
                .headers
                .get("x-content-type-options")
                .is_some_and(|v| v == "nosniff")
            && health
                .headers
                .get("cache-control")
                .is_some_and(|v| v == "no-store"),
        "Required security headers missing"
    );
    let metadata = probe.request(
        "GET",
        &format!("{base}/.well-known/oauth-protected-resource"),
        None,
    )?;
    ensure!(metadata.status == 200, "OAuth discovery unavailable");
    let metadata = source::parse_json(&metadata.body)?;
    verify_public_metadata(&metadata, endpoint)?;
    if let Some(issuer) = outputs["oauth_issuer"]["value"].as_str() {
        ensure!(
            metadata["authorization_servers"] == json!([issuer]),
            "Wrong OAuth issuer"
        );
    }
    let prompt = probe.request("GET", &format!("{base}/connect.codex"), None)?;
    ensure!(
        prompt.status == 200
            && ["help", "list_skills", "get_skill", "Never ask me to"]
                .iter()
                .all(|v| prompt.body.contains(v)),
        "Connection instructions incomplete"
    );
    for token in [None, Some("not-a-token")] {
        let response = probe.request("POST", endpoint, token)?;
        ensure!(
            response.status == 401
                && response.headers.get("www-authenticate").is_some_and(
                    |v| v.contains(&format!("{base}/.well-known/oauth-protected-resource"))
                ),
            "MCP auth rejection or resource challenge failed"
        );
    }
    let origin = outputs["origin_url"]["value"]
        .as_str()
        .context("Missing origin verification URL")?;
    ensure!(
        probe
            .request("GET", &format!("{origin}/health"), None)?
            .status
            == 403,
        "Direct origin bypassed CloudFront control"
    );
    Ok(())
}
pub fn verify_deployment(root: &Path) -> Result<()> {
    let probe = HttpsProbe(
        reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(15))
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .build()?,
    );
    verify_release(root, &probe, |program, args| {
        crate::json(root, program, args)
    })
}
/// Control-plane and HTTP verification must both pass before writing a cleanup receipt.
pub fn verify_release(
    root: &Path,
    probe: &impl Probe,
    command: impl Fn(&str, &[&str]) -> Result<Value>,
) -> Result<()> {
    let outputs = command("terraform", &["-chdir=infra", "output", "-json"])?;
    let function = outputs["lambda_function_name"]["value"]
        .as_str()
        .context("Missing Lambda function")?;
    let configuration = command(
        "aws",
        &[
            "lambda",
            "get-function-configuration",
            "--function-name",
            function,
            "--region",
            "eu-north-1",
            "--query",
            "{CodeSha256:CodeSha256,LastUpdateStatus:LastUpdateStatus,Runtime:Runtime}",
            "--output",
            "json",
        ],
    )?;
    ensure!(
        configuration["CodeSha256"] == outputs["lambda_code_sha256"]["value"]
            && configuration["LastUpdateStatus"] == "Successful"
            && configuration["Runtime"] == "provided.al2023",
        "Lambda code or deployment status mismatch"
    );
    let endpoint = outputs["mcp_url"]["value"]
        .as_str()
        .context("Missing endpoint")?;
    let base = endpoint
        .strip_suffix("/mcp")
        .context("Unexpected endpoint")?;
    let deadline = Instant::now() + Duration::from_secs(900);
    loop {
        if probe
            .request("GET", &format!("{base}/health"), None)
            .is_ok_and(|r| healthy(&r, outputs["artifact_sha256"]["value"].as_str()))
        {
            break;
        }
        ensure!(
            Instant::now() < deadline,
            "Public HTTPS release did not become ready"
        );
        std::thread::sleep(Duration::from_secs(5));
    }
    verify_endpoints(&outputs, probe)?;
    source::write(&root.join("build/deployment-verified.json"), &outputs)?;
    println!(
        "Verified Lambda code, public HTTPS, OAuth discovery, auth rejection and direct-origin blocking. Owner passkey sign-in requires a real user/client interaction."
    );
    Ok(())
}

/// Inventory only by default. Cleanup is authorised separately after live verification.
pub fn rollback_artifacts(root: &Path, previous: &str, apply: bool) -> Result<Value> {
    let outputs = crate::json(root, "terraform", &["-chdir=infra", "output", "-json"])?;
    let bucket = outputs["artifact_bucket"]["value"]
        .as_str()
        .context("Missing artifact bucket")?;
    let current = outputs["artifact_key"]["value"]
        .as_str()
        .context("Missing deployed artifact")?;
    let verified = source::load(&root.join("build/deployment-verified.json"))?;
    ensure!(
        verified["artifact_key"]["value"] == current,
        "Live deployment must pass verification before cleanup"
    );
    ensure!(
        previous != current,
        "Retain a separate known-good previous release"
    );
    let listed = crate::json(
        root,
        "aws",
        &[
            "s3api",
            "list-objects-v2",
            "--bucket",
            bucket,
            "--prefix",
            "server/",
            "--output",
            "json",
        ],
    )?;
    let mut objects = listed["Contents"].as_array().cloned().unwrap_or_default();
    objects.sort_by(|a, b| b["LastModified"].as_str().cmp(&a["LastModified"].as_str()));
    ensure!(
        objects.iter().any(|v| v["Key"] == previous) && objects.iter().any(|v| v["Key"] == current),
        "Current and confirmed previous artefacts must both exist"
    );
    let remove = objects
        .iter()
        .filter_map(|v| v["Key"].as_str())
        .filter(|v| *v != current && *v != previous)
        .filter(|v| Regex::new(r"^server/[a-f0-9]{64}\.zip$").is_ok_and(|r| r.is_match(v)))
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if apply {
        for key in &remove {
            crate::run(
                root,
                "aws",
                &["s3api", "delete-object", "--bucket", bucket, "--key", key],
            )?;
        }
    }
    Ok(json!({"current":current,"retained_previous":previous,"superseded":remove,"applied":apply}))
}

pub fn install_zig(root: &Path) -> Result<()> {
    let (system, arch, expected) = zig_target(std::env::consts::OS, std::env::consts::ARCH)?;
    let target = root.join("build/tools/zig-0.17.1");
    source::safe_directories(&target)?;
    if target.join("zig").is_file() {
        return Ok(());
    }
    let url = format!("https://ziglang.org/download/0.17.1/zig-{arch}-{system}-0.17.1.tar.xz");
    let data = crate::install::verified_download(&url, expected, 80 * 1024 * 1024, 0)?;
    unpack_zig(&target, &data)
}
pub fn zig_target(
    os: &str,
    architecture: &str,
) -> Result<(&'static str, &'static str, &'static str)> {
    let system = match os {
        "linux" => "linux",
        "macos" => "macos",
        _ => anyhow::bail!("Unsupported Zig platform"),
    };
    let arch = match architecture {
        "aarch64" => "aarch64",
        "x86_64" => "x86_64",
        _ => anyhow::bail!("Unsupported Zig architecture"),
    };
    // Public SHA-256 values published by https://ziglang.org/download/index.json.
    let expected = match (arch, system) {
        ("x86_64", "linux") => "3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a",
        ("aarch64", "linux") => "a1546d5646eb184437918d6635ca6b762a0e889eac09cef720ee7a1ed3fe7795",
        ("x86_64", "macos") => "9af07b20319fbd0c92ee46ad23e81d6a782b1aaea2cfb8dcbff35f1d2c7ddbb7",
        ("aarch64", "macos") => "75f1bc7a1e9852f17ec9a0c1895f767c4ec56d46bc8a834920eece1d0359dd8d",
        _ => anyhow::bail!("Unsupported Zig architecture"),
    };
    Ok((system, arch, expected))
}
/// Called only after checksum verification of the official archive.
pub fn unpack_zig(target: &Path, data: &[u8]) -> Result<()> {
    source::safe_directories(target)?;
    let mut archive = tempfile::NamedTempFile::new()?;
    archive.write_all(data)?;
    archive.flush()?;
    fs::create_dir_all(target)?;
    crate::run(
        target,
        "tar",
        &[
            "-xJf",
            archive
                .path()
                .to_str()
                .context("Invalid temporary archive")?,
            "--strip-components=1",
            "-C",
            target.to_str().context("Invalid Zig target")?,
        ],
    )?;
    ensure!(target.join("zig").is_file(), "Zig executable missing");
    Ok(())
}

/// Cognito service constraints absent from Terraform's structural validation.
pub fn validate_authentication_plan(plan: &Value) -> Result<()> {
    for resource in plan["resource_changes"].as_array().into_iter().flatten() {
        if resource["type"] != "aws_cognito_user_pool" {
            continue;
        }
        let after = &resource["change"]["after"];
        let Some(factors) = after["sign_in_policy"][0]["allowed_first_auth_factors"].as_array()
        else {
            continue;
        };
        ensure!(
            factors.iter().any(|factor| factor == "PASSWORD"),
            "Cognito requires PASSWORD among the first authentication factors"
        );
        if factors.iter().any(|factor| factor == "EMAIL_OTP") {
            ensure!(
                after["email_configuration"][0]["email_sending_account"] == "DEVELOPER",
                "Cognito email codes require the verified SES delivery configuration"
            );
        }
    }
    Ok(())
}

/// Reconcile the disposable prototype directly into the desired serverless stack.
pub fn deploy(root: &Path) -> Result<()> {
    let plan = crate::json(
        root,
        "aws",
        &[
            "freetier",
            "get-account-plan-state",
            "--region",
            "us-east-1",
            "--output",
            "json",
        ],
    )?;
    ensure!(
        plan["accountId"] == "426770175389"
            && plan["accountPlanType"] == "FREE"
            && plan["accountPlanStatus"] == "ACTIVE",
        "Deployment requires the authorised AWS account's active free plan"
    );
    crate::run(
        root,
        "terraform",
        &["-chdir=infra", "plan", "-out=../build/infra.tfplan"],
    )?;
    let plan = crate::json(
        root,
        "terraform",
        &["-chdir=infra", "show", "-json", "../build/infra.tfplan"],
    )?;
    validate_authentication_plan(&plan)?;
    crate::costs::summarize_plan(&plan)?;
    crate::run(
        root,
        "terraform",
        &[
            "-chdir=infra",
            "apply",
            "-input=false",
            "../build/infra.tfplan",
        ],
    )?;
    Ok(())
}

pub fn install_ruff(root: &Path) -> Result<()> {
    let (target, checksum) = match (std::env::consts::OS, std::env::consts::ARCH) {
        // Public SHA-256 values from the official Astral 0.17.6 release assets.
        ("macos", "aarch64") => (
            "aarch64-apple-darwin",
            "72a886253072cd1bb6a5978a33a5a7add848ee315a8b0f1589f164a11c26328d",
        ),
        ("macos", "x86_64") => (
            "x86_64-apple-darwin",
            "5e554db9c2663e1b84911446cab0a9fd4aa6d9a14dc751a4869d2f92209dcb70",
        ),
        ("linux", "aarch64") => (
            "aarch64-unknown-linux-gnu",
            "d4eea36ee6228f6c6bbcf0aea4ebf66fe0e595eedc6cffe628d7b8ba3623390f",
        ),
        ("linux", "x86_64") => (
            "x86_64-unknown-linux-gnu",
            "94b33791f48cd54ab35ad673a443a5c001d3e6d87effeaba9899070b700d45f3",
        ),
        _ => anyhow::bail!("Unsupported Rust payload-checker platform"),
    };
    let folder = root.join("build/tools/ruff-0.17.6");
    source::safe_directories(&folder)?;
    let binary = folder.join("ruff");
    ensure!(!binary.is_symlink(), "Redirected payload checker");
    if binary.is_file() {
        return Ok(());
    }
    let url =
        format!("https://github.com/astral-sh/ruff/releases/download/0.17.6/ruff-{target}.tar.gz");
    let data = crate::install::verified_download(&url, checksum, 64 * 1024 * 1024, 5)?;
    unpack_ruff(&folder, &data)
}
/// Called only after checksum verification of the official archive.
pub fn unpack_ruff(folder: &Path, data: &[u8]) -> Result<()> {
    source::safe_directories(folder)?;
    let binary = folder.join("ruff");
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(data));
    for entry in archive.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        if path.file_name().is_none_or(|name| name != "ruff") {
            continue;
        }
        ensure!(
            entry.header().entry_type().is_file() && entry.size() <= 128 * 1024 * 1024,
            "Invalid Rust payload executable"
        );
        fs::create_dir_all(folder)?;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&binary)?;
        std::io::copy(&mut entry, &mut file)?;
        file.flush()?;
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700))?;
        return Ok(());
    }
    anyhow::bail!("Rust payload executable missing from verified archive")
}
