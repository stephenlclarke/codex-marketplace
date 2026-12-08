//! Owner maintenance tools. No module in this crate is exposed through MCP.
pub mod costs;
pub mod install;
pub mod operations;
pub mod release;
pub mod source;

use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    path::Path,
    process::{Command, Output},
};

/// Capture tool diagnostics: commands can handle secrets, so never print raw errors.
pub fn output(root: &Path, tool: &str, args: &[&str]) -> Result<Output> {
    Command::new(tool)
        .args(args)
        .current_dir(root)
        .output()
        .with_context(|| format!("Cannot start {tool}"))
}
pub fn run(root: &Path, tool: &str, args: &[&str]) -> Result<String> {
    let result = output(root, tool, args)?;
    ensure!(
        result.status.success(),
        "{tool} failed ({}); raw output suppressed because it can contain credentials",
        diagnostic_class(&result.stderr)
    );
    String::from_utf8(result.stdout).context("Tool returned non-UTF-8 output")
}
/// Emit only fixed classifications, never fragments of potentially sensitive output.
pub fn diagnostic_class(bytes: &[u8]) -> &'static str {
    for code in [
        "AccessDeniedException",
        "AccessDenied",
        "InvalidParameterException",
        "InvalidParameterValueException",
        "InvalidRequestException",
        "ThrottlingException",
        "TooManyRequestsException",
        "InvalidViewerCertificate",
        "LimitExceededException",
        "SubscriptionRequiredException",
    ] {
        if bytes
            .windows(code.len())
            .any(|window| window == code.as_bytes())
        {
            return code;
        }
    }
    "unclassified"
}
pub fn git(root: &Path, args: &[&str]) -> Result<String> {
    run(root, "git", args)
}
pub fn json(root: &Path, tool: &str, args: &[&str]) -> Result<Value> {
    Ok(serde_json::from_str(&run(root, tool, args)?)?)
}
pub fn env(name: &str) -> Result<String> {
    std::env::var(name).with_context(|| format!("Set {name}"))
}
pub fn append_output(name: &str, text: &str) -> Result<()> {
    use std::io::Write;
    if let Ok(path) = std::env::var(name) {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?
            .write_all(text.as_bytes())?;
    }
    Ok(())
}
