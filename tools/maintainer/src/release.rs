//! Immutable release history, Conventional Commits and per-skill versioning.
use crate::{git, output, source};
use anyhow::{Context, Result, ensure};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub kind: String,
    pub scope: Option<String>,
    pub breaking: bool,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Bump {
    Patch,
    Minor,
    Major,
}
pub fn parse(message: &str) -> Result<Commit> {
    let mut lines = message.trim().lines();
    let first = lines.next().context("Empty commit")?;
    let re = Regex::new(r"^([a-z]+)(?:\(([^()\r\n]+)\))?(!)?: (.+)$")?;
    let c = re
        .captures(first)
        .context("Use a Conventional Commit header")?;
    Ok(Commit {
        kind: c[1].into(),
        scope: c.get(2).map(|v| v.as_str().into()),
        breaking: c.get(3).is_some()
            || lines
                .any(|l| l.starts_with("BREAKING CHANGE:") || l.starts_with("BREAKING-CHANGE:")),
    })
}
impl Commit {
    pub fn bump(&self) -> Option<Bump> {
        if self.breaking {
            Some(Bump::Major)
        } else {
            match self.kind.as_str() {
                "feat" => Some(Bump::Minor),
                "fix" => Some(Bump::Patch),
                _ => None,
            }
        }
    }
}
pub fn version(value: &str) -> Result<[u64; 3]> {
    let parts = value.split('.').collect::<Vec<_>>();
    ensure!(
        parts.len() == 3
            && parts.iter().all(|v| !v.is_empty()
                && (v.len() == 1 || !v.starts_with('0'))
                && v.bytes().all(|c| c.is_ascii_digit())),
        "Invalid semantic version"
    );
    Ok([parts[0].parse()?, parts[1].parse()?, parts[2].parse()?])
}
pub fn bump(current: Option<&str>, change: Bump) -> Result<String> {
    let Some(current) = current else {
        ensure!(change != Bump::Patch, "A new skill needs feat");
        return Ok("1.0.0".into());
    };
    let [major, minor, patch] = version(current)?;
    let next = match change {
        Bump::Major => [major.checked_add(1).context("Version overflow")?, 0, 0],
        Bump::Minor => [major, minor.checked_add(1).context("Version overflow")?, 0],
        Bump::Patch => [
            major,
            minor,
            patch.checked_add(1).context("Version overflow")?,
        ],
    };
    Ok(format!("{}.{}.{}", next[0], next[1], next[2]))
}
pub fn tagged(root: &Path) -> Result<BTreeMap<String, String>> {
    let mut versions = BTreeMap::<String, String>::new();
    for tag in git(root, &["tag", "--list", "skill/*/v*"])?.lines() {
        let (name, value) = tag
            .strip_prefix("skill/")
            .and_then(|v| v.split_once("/v"))
            .context("Invalid skill release tag")?;
        ensure!(source::identifier(name), "Invalid skill release tag name");
        let parsed = version(value)?;
        if versions
            .get(name)
            .is_none_or(|old| version(old).is_ok_and(|old| parsed > old))
        {
            versions.insert(name.into(), value.into());
        }
    }
    Ok(versions)
}
pub fn commits(root: &Path, base: &str, head: &str) -> Result<Vec<String>> {
    Ok(
        git(root, &["rev-list", "--reverse", &format!("{base}..{head}")])?
            .lines()
            .map(str::to_owned)
            .collect(),
    )
}
pub fn paths(root: &Path, base: Option<&str>, head: &str, status: bool) -> Result<String> {
    let flag = if status {
        "--name-status"
    } else {
        "--name-only"
    };
    match base {
        Some(base) => git(
            root,
            &["diff", "--no-renames", flag, "-z", base, head, "--"],
        ),
        None => git(
            root,
            &[
                "diff-tree",
                "--no-commit-id",
                "--no-renames",
                flag,
                "-z",
                "-r",
                head,
            ],
        ),
    }
}
pub fn skill_ids(paths: &str) -> BTreeSet<String> {
    paths
        .split('\0')
        .filter_map(|p| {
            let parts = p.split('/').collect::<Vec<_>>();
            (parts.len() >= 5
                && parts[0] == "plugins"
                && parts[2] == "skills"
                && parts[1] == parts[3])
                .then(|| parts[1].into())
        })
        .collect()
}
pub fn exists(root: &Path, revision: &str, name: &str) -> Result<bool> {
    Ok(output(
        root,
        "git",
        &[
            "cat-file",
            "-e",
            &format!("{revision}:plugins/{name}/skills/{name}/SKILL.md"),
        ],
    )?
    .status
    .success())
}
pub fn generated(root: &Path, changes: &str, revision: &str) -> Result<bool> {
    let fields = changes
        .split('\0')
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>();
    ensure!(fields.len() % 2 == 0, "Malformed Git diff");
    for pair in fields.as_chunks::<2>().0 {
        let path = pair[1];
        if [source::INDEX, source::RETIREMENTS].contains(&path) {
            return Ok(true);
        }
        let parts = path.split('/').collect::<Vec<_>>();
        if parts.len() >= 3
            && parts[0] == "plugins"
            && (parts[2..] == ["plugin.json"] || parts[2..] == [".codex-plugin", "plugin.json"])
        {
            if pair[0] == "D" && !exists(root, revision, parts[1])? {
                continue;
            }
            return Ok(true);
        }
    }
    Ok(false)
}
fn skill_intent(
    root: &Path,
    commit: &str,
    parsed: &Commit,
    ids: &BTreeSet<String>,
    bootstrap: bool,
) -> Result<()> {
    ensure!(ids.len() <= 1, "Use one skill per commit");
    if let Some(name) = ids.first() {
        ensure!(
            bootstrap || parsed.scope.as_deref() == Some(name),
            "Skill commit scope does not match its source"
        );
        ensure!(
            ["feat", "fix"].contains(&parsed.kind.as_str()),
            "Skill commits require feat or fix"
        );
        ensure!(
            exists(root, commit, name)? || parsed.breaking,
            "Removing a skill requires a breaking change"
        );
    }
    Ok(())
}
pub fn check(
    root: &Path,
    base: &str,
    head: &str,
    title: Option<&str>,
    bootstrap: bool,
    allow_release: bool,
) -> Result<()> {
    let mut intents = BTreeMap::<String, Bump>::new();
    for commit in commits(root, base, head)? {
        if git(root, &["rev-list", "--parents", "-n", "1", &commit])?
            .split_whitespace()
            .count()
            > 2
        {
            continue;
        }
        let parsed = parse(&git(root, &["log", "-1", "--format=%B", &commit])?)?;
        let release =
            allow_release && parsed.kind == "chore" && parsed.scope.as_deref() == Some("release");
        ensure!(
            bootstrap || release || !generated(root, &paths(root, None, &commit, true)?, &commit)?,
            "Generated marketplace files are CI-owned"
        );
        let ids = skill_ids(&paths(root, None, &commit, false)?);
        skill_intent(root, &commit, &parsed, &ids, bootstrap)?;
        if let (Some(name), Some(bump)) = (ids.first(), parsed.bump()) {
            intents
                .entry(name.clone())
                .and_modify(|v| *v = (*v).max(bump))
                .or_insert(bump);
        }
    }
    if let Some(title) = title {
        let parsed = parse(title)?;
        ensure!(
            bootstrap || !generated(root, &paths(root, Some(base), head, true)?, head)?,
            "PR changes generated marketplace files"
        );
        let ids = skill_ids(&paths(root, Some(base), head, false)?);
        skill_intent(root, head, &parsed, &ids, bootstrap)?;
        if let Some(name) = ids.first() {
            ensure!(
                exists(root, base, name)?
                    || !exists(root, head, name)?
                    || tagged(root)?.contains_key(name)
                    || parsed.kind == "feat",
                "A new skill PR must use feat"
            );
            if let Some(intent) = intents.get(name) {
                ensure!(
                    parsed.bump() == Some(*intent),
                    "PR title must match highest skill release intent"
                );
            }
        }
    }
    Ok(())
}
pub fn plan(root: &Path, base: &str, head: &str) -> Result<BTreeMap<String, Bump>> {
    let mut result = BTreeMap::new();
    for commit in commits(root, base, head)? {
        let ids = skill_ids(&paths(root, None, &commit, false)?);
        if ids.is_empty() {
            continue;
        }
        let parsed = parse(&git(root, &["log", "-1", "--format=%B", &commit])?)?;
        ensure!(ids.len() == 1, "Multiple skills in a release commit");
        let name = ids.first().context("Missing release skill")?;
        ensure!(
            parsed.scope.as_deref() == Some(name),
            "Release scope mismatch"
        );
        let change = parsed.bump().context("No release intent")?;
        result
            .entry(name.clone())
            .and_modify(|v: &mut Bump| *v = (*v).max(change))
            .or_insert(change);
    }
    Ok(result)
}
pub fn package_changed(root: &Path, name: &str, version: &str) -> Result<bool> {
    let prefix = format!("plugins/{name}/");
    let tag = format!("refs/tags/skill/{name}/v{version}");
    let listing = git(root, &["ls-tree", "-r", "-z", &tag, "--", &prefix])?;
    let mut published = BTreeMap::new();
    for record in listing.split('\0').filter(|v| !v.is_empty()) {
        let (meta, path) = record.split_once('\t').context("Invalid Git tree")?;
        let parts = meta.split_whitespace().collect::<Vec<_>>();
        ensure!(
            parts.len() == 3 && parts[1] == "blob",
            "Non-file published content"
        );
        published.insert(path.into(), (parts[0].into(), parts[2].into()));
    }
    ensure!(!published.is_empty(), "Published tag has no package");
    use std::os::unix::fs::PermissionsExt;
    let mut current = BTreeMap::<String, (String, String)>::new();
    for file in source::files(&root.join(&prefix))? {
        let mode = if file.metadata()?.permissions().mode() & 0o100 != 0 {
            "100755"
        } else {
            "100644"
        };
        let digest = git(
            root,
            &[
                "hash-object",
                "--no-filters",
                "--",
                file.to_str().context("Invalid file name")?,
            ],
        )?
        .trim()
        .to_string();
        current.insert(
            file.strip_prefix(root)?.to_string_lossy().into(),
            (mode.into(), digest),
        );
    }
    Ok(current != published)
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Plan {
    pub bootstrap: bool,
    pub planned: BTreeMap<String, Bump>,
    pub updated: BTreeMap<String, String>,
    pub removed: Vec<String>,
}
pub fn prepare(
    root: &Path,
    range: Option<(&str, &str)>,
    apply: bool,
    tags_only: bool,
) -> Result<Plan> {
    let skills = source::discover(root)?;
    let planned = if let Some((base, head)) = range {
        plan(root, base, head)?
    } else {
        BTreeMap::new()
    };
    let mut result = Plan {
        bootstrap: range.is_none(),
        planned,
        updated: BTreeMap::new(),
        removed: Vec::new(),
    };
    if !apply {
        return Ok(result);
    }
    if result.bootstrap {
        let mut versions = BTreeMap::new();
        for name in skills.keys() {
            versions.insert(
                name.clone(),
                source::plugin_version(root, name)?.unwrap_or_else(|| "1.0.0".into()),
            );
        }
        source::generate(root, &versions, &BTreeMap::new())?;
        result.updated = versions;
        return Ok(result);
    }
    let historical = tagged(root)?;
    let mut versions = BTreeMap::new();
    for name in skills.keys() {
        let manifest = if tags_only {
            None
        } else {
            source::plugin_version(root, name)?
        };
        let tagged = historical.get(name);
        if let (Some(m), Some(t)) = (&manifest, tagged) {
            ensure!(m == t, "Published manifest disagrees with immutable tag");
        }
        if let Some(v) = manifest.or_else(|| tagged.cloned()) {
            versions.insert(name.clone(), v);
        } else if result.bootstrap {
            versions.insert(name.clone(), "1.0.0".into());
        }
    }
    for (name, change) in &result.planned {
        if !skills.contains_key(name) {
            ensure!(*change == Bump::Major, "Retirement needs a breaking change");
            result.removed.push(name.clone());
            continue;
        }
        let next = bump(versions.get(name).map(String::as_str), *change)?;
        versions.insert(name.clone(), next.clone());
        result.updated.insert(name.clone(), next);
    }
    let retired = historical
        .iter()
        .filter(|(name, _)| !skills.contains_key(*name))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    source::generate(root, &versions, &retired)?;
    for (name, old) in historical
        .iter()
        .filter(|(name, _)| skills.contains_key(*name))
    {
        if !result.updated.contains_key(name) && package_changed(root, name, old)? {
            let next = bump(Some(old), Bump::Patch)?;
            result.updated.insert(name.clone(), next.clone());
            versions.insert(name.clone(), next);
        }
    }
    if result.bootstrap {
        result.updated = versions.clone();
    }
    source::generate(root, &versions, &retired)?;
    Ok(result)
}
pub fn marker_source(root: &Path, reference: &str) -> Result<Option<String>> {
    for commit in git(root, &["rev-list", "--first-parent", reference])?.lines() {
        let tags = git(
            root,
            &[
                "tag",
                "--points-at",
                commit,
                "--list",
                "marketplace-release/*",
            ],
        )?;
        let tags = tags.lines().collect::<Vec<_>>();
        if tags.is_empty() {
            continue;
        }
        ensure!(tags.len() == 1, "Ambiguous release marker");
        let recorded = tags[0]
            .strip_prefix("marketplace-release/")
            .context("Invalid marker")?;
        ensure!(
            recorded.len() == 40 && recorded.bytes().all(|c| c.is_ascii_hexdigit()),
            "Invalid source marker"
        );
        return Ok(Some(
            git(
                root,
                &["rev-parse", "--verify", &format!("{recorded}^{{commit}}")],
            )?
            .trim()
            .into(),
        ));
    }
    Ok(None)
}
pub fn tag_head(root: &Path, tag: &str, message: &str) -> Result<()> {
    let existing = output(
        root,
        "git",
        &["rev-parse", "-q", "--verify", &format!("refs/tags/{tag}")],
    )?;
    if existing.status.success() {
        ensure!(
            git(root, &["rev-list", "-n", "1", tag])?.trim()
                == git(root, &["rev-parse", "HEAD"])?.trim(),
            "Existing immutable tag points elsewhere"
        );
    } else {
        git(
            root,
            &["-c", "tag.gpgSign=false", "tag", "-a", tag, "-m", message],
        )?;
    }
    Ok(())
}
pub fn create_tags(root: &Path, plan: &Plan, source_head: &str) -> Result<()> {
    for (name, version) in &plan.updated {
        ensure!(source::identifier(name), "Invalid release name");
        self::version(version)?;
        let tag = format!("skill/{name}/v{version}");
        tag_head(root, &tag, &format!("Skill release {tag}"))?;
    }
    let source = git(
        root,
        &[
            "rev-parse",
            "--verify",
            &format!("{source_head}^{{commit}}"),
        ],
    )?;
    tag_head(
        root,
        &format!("marketplace-release/{}", source.trim()),
        &format!("Marketplace release for source {}", source.trim()),
    )
}

pub fn new_skill(root: &Path) -> Result<()> {
    let name = crate::env("NEW_SKILL_NAME")?;
    ensure!(source::identifier(&name), "Invalid skill name");
    let description = crate::env("NEW_SKILL_DESCRIPTION")?;
    ensure!(
        description.trim().chars().count() >= 40,
        "Supply a useful skill description"
    );
    let category = crate::env("NEW_SKILL_CATEGORY")?;
    source::text(&serde_json::json!(category), "category", 1, 80)?;
    let path = root.join("plugins").join(&name);
    ensure!(!path.exists() && !path.is_symlink(), "Skill already exists");
    source::safe_directories(&path)?;
    let skill = path.join("skills").join(&name);
    std::fs::create_dir_all(skill.join("agents"))?;
    let display = std::env::var("NEW_SKILL_DISPLAY_NAME")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| name.replace('-', " "));
    let short = std::env::var("NEW_SKILL_SHORT_DESCRIPTION")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| {
            source::subtitle(
                &description.split_whitespace().collect::<Vec<_>>().join(" "),
                64,
            )
        });
    let prompt = std::env::var("NEW_SKILL_DEFAULT_PROMPT")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| format!("Use ${name} when this skill matches the request."));
    let capability = std::env::var("NEW_SKILL_CAPABILITY")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| display.clone());
    for (v, label, min, max) in [
        (&display, "display name", 1, 80),
        (&short, "short description", 25, 64),
        (&prompt, "default prompt", 1, 128),
        (&capability, "capability", 1, 120),
    ] {
        source::text(&serde_json::json!(v), label, min, max)?;
    }
    let yaml = |v: &str| serde_json::to_string(v);
    std::fs::write(
        skill.join("SKILL.md"),
        format!(
            "---\nname: {name}\ndescription: {}\nlicense: CHOOSE-EXPLICIT-LICENCE\n---\n\n# {display}\n\nReplace this sentence with the outcome the skill should produce.\n\nReplace this list with the actions, checks and decisions Codex should follow.\n",
            yaml(&description)?
        ),
    )?;
    std::fs::write(
        skill.join("agents/openai.yaml"),
        format!(
            "interface:\n  display_name: {}\n  short_description: {}\n  default_prompt: {}\n",
            yaml(&display)?,
            yaml(&short)?,
            yaml(&prompt)?
        ),
    )?;
    std::fs::write(
        skill.join("publisher.yaml"),
        format!(
            "category: {}\ncapabilities:\n  - {}\n  - Replace with another distinct user outcome\n",
            yaml(&category)?,
            yaml(&capability)?
        ),
    )?;
    println!(
        "Created skill scaffold. Complete instructions, presentation, icon and full LICENSE before make check."
    );
    Ok(())
}
