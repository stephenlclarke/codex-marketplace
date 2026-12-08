//! Isolated native-client installation checks for generated release packages.
use crate::release;
use crate::source::{self, MARKETPLACE};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    source::real_dir(from)?;
    source::safe_directories(to)?;
    fs::create_dir_all(to)?;
    for entry in source::children(from)? {
        ensure!(!entry.is_symlink(), "Cannot copy redirected source");
        let target = to.join(entry.file_name().context("Invalid source entry")?);
        if entry.is_dir() {
            copy_tree(&entry, &target)?;
        } else {
            source::real_file(&entry)?;
            fs::copy(entry, target)?;
        }
    }
    Ok(())
}
pub fn candidate(root: &Path, codex: Option<&Path>, catalogue: Option<&Path>) -> Result<()> {
    source::discover(root)?;
    let temporary = tempfile::Builder::new().tempdir_in(std::env::temp_dir().canonicalize()?)?;
    let candidate = temporary.path().join("marketplace");
    fs::create_dir(&candidate)?;
    if root.join("plugins").exists() {
        copy_tree(&root.join("plugins"), &candidate.join("plugins"))?;
    }
    if root.join(".agents/plugins").exists() {
        copy_tree(
            &root.join(".agents/plugins"),
            &candidate.join(".agents/plugins"),
        )?;
    }
    fs::create_dir(candidate.join("scripts"))?;
    fs::copy(
        root.join("scripts/check_powershell_syntax.ps1"),
        candidate.join("scripts/check_powershell_syntax.ps1"),
    )?;
    release::prepare(&candidate, None, true, false)?;
    source::validate(&candidate, false)?;
    if let Some(output) = catalogue {
        source::catalogue(&candidate, output)?;
    }
    if let Some(codex) = codex {
        smoke(&candidate, codex)?;
    }
    Ok(())
}
#[derive(Clone)]
pub struct Client {
    pub executable: PathBuf,
    pub root: PathBuf,
    pub home: PathBuf,
}
impl Client {
    pub fn run(&self, args: &[&str]) -> Result<Value> {
        source::real_dir(&self.home)?;
        let result = Command::new(&self.executable)
            .arg("plugin")
            .args(args)
            .arg("--json")
            .env("CODEX_HOME", &self.home)
            .current_dir(&self.root)
            .output()?;
        ensure!(
            result.status.success(),
            "Native plugin operation failed; diagnostics suppressed"
        );
        source::parse_json(std::str::from_utf8(&result.stdout)?)
    }
}
pub fn records<'a>(value: &'a Value, key: &str) -> Result<&'a Vec<Value>> {
    let records = value[key]
        .as_array()
        .with_context(|| format!("Client omitted {key}"))?;
    ensure!(
        records.iter().all(Value::is_object),
        "Invalid native-client record"
    );
    Ok(records)
}
pub fn smoke(root: &Path, codex: &Path) -> Result<()> {
    let isolated = tempfile::Builder::new().tempdir_in(std::env::temp_dir().canonicalize()?)?;
    let home = isolated.path().join("codex");
    fs::create_dir(&home)?;
    let executable = if codex.components().count() > 1 {
        codex.canonicalize()?
    } else {
        codex.to_path_buf()
    };
    let client = Client {
        root: root.canonicalize()?,
        executable,
        home,
    };
    let root_text = client.root.to_str().context("Invalid repository path")?;
    ensure!(
        client.run(&["marketplace", "add", root_text])?["marketplaceName"] == MARKETPLACE,
        "Marketplace registration failed"
    );
    ensure!(
        records(&client.run(&["marketplace", "list"])?, "marketplaces")?
            .iter()
            .any(|v| v["name"] == MARKETPLACE),
        "Marketplace not discoverable"
    );
    let available = client.run(&["list", "--available"])?;
    let ids = records(&available, "available")?
        .iter()
        .filter_map(|v| v["pluginId"].as_str())
        .collect::<BTreeSet<_>>();
    for name in source::discover(root)?.keys() {
        ensure!(
            ids.contains(format!("{name}@{MARKETPLACE}").as_str()),
            "Published plugin not discoverable"
        );
        let id = format!("{name}@{MARKETPLACE}");
        ensure!(
            client.run(&["add", &id])?["pluginId"] == id,
            "Unexpected installed plugin"
        );
        ensure!(
            records(&client.run(&["list"])?, "installed")?
                .iter()
                .any(|entry| entry["pluginId"] == id && entry["installed"] == true),
            "Installed plugin is not discoverable"
        );
        ensure!(
            client.run(&["remove", &id])?["pluginId"] == id,
            "Unexpected removed plugin"
        );
        ensure!(
            !records(&client.run(&["list"])?, "installed")?
                .iter()
                .any(|entry| entry["pluginId"] == id),
            "Plugin remained installed"
        );
    }
    client.run(&["marketplace", "remove", MARKETPLACE])?;
    println!("Isolated native installation, and removal passed");
    Ok(())
}

/// Fetch only an HTTPS release archive, then verify its pinned checksum before use.
pub fn verified_download(
    url: &str,
    checksum: &str,
    limit: u64,
    redirects: usize,
) -> anyhow::Result<Vec<u8>> {
    use std::io::Read;
    let response = reqwest::blocking::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::limited(redirects))
        .timeout(std::time::Duration::from_secs(120))
        .build()?
        .get(url)
        .send()?;
    anyhow::ensure!(
        response.status().is_success(),
        "Pinned tool download failed"
    );
    let mut bytes = Vec::new();
    response.take(limit + 1).read_to_end(&mut bytes)?;
    verify_download(&bytes, checksum, limit)?;
    Ok(bytes)
}
pub fn verify_download(bytes: &[u8], checksum: &str, limit: u64) -> anyhow::Result<()> {
    use sha2::{Digest, Sha256};
    anyhow::ensure!(
        bytes.len() as u64 <= limit && format!("{:x}", Sha256::digest(bytes)) == checksum,
        "Pinned tool checksum mismatch"
    );
    Ok(())
}
