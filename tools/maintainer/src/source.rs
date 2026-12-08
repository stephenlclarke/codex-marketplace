//! Strict contributor source validation and deterministic marketplace generation.
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{
    Deserialize, Deserializer,
    de::{self, MapAccess, SeqAccess, Visitor},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt, fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

pub const MARKETPLACE: &str = "codex-marketplace";
pub const INDEX: &str = ".agents/plugins/marketplace.json";
pub const RETIREMENTS: &str = ".agents/plugins/deprecations.json";
pub const SCHEMA: &str = "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json";
const RESERVED: &[&str] = &[
    ".git",
    ".venv",
    "__pycache__",
    "node_modules",
    ".coverage",
    ".pytest_cache",
];

/// Both JSON and YAML reject duplicate fields rather than silently overwriting.
struct Strict(Value);
impl<'de> Deserialize<'de> for Strict {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct StrictVisitor;
        impl<'de> Visitor<'de> for StrictVisitor {
            type Value = Strict;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a unique-key JSON/YAML value")
            }
            fn visit_map<A: MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Strict, A::Error> {
                let mut result = serde_json::Map::new();
                while let Some(key) = map.next_key::<String>()? {
                    if result.contains_key(&key) {
                        return Err(de::Error::custom("duplicate mapping field"));
                    }
                    result.insert(key, map.next_value::<Strict>()?.0);
                }
                Ok(Strict(Value::Object(result)))
            }
            fn visit_seq<A: SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<Strict, A::Error> {
                let mut result = Vec::new();
                while let Some(item) = seq.next_element::<Strict>()? {
                    result.push(item.0);
                }
                Ok(Strict(Value::Array(result)))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> std::result::Result<Strict, E> {
                Ok(Strict(json!(v)))
            }
            fn visit_string<E: de::Error>(self, v: String) -> std::result::Result<Strict, E> {
                Ok(Strict(json!(v)))
            }
            fn visit_bool<E: de::Error>(self, v: bool) -> std::result::Result<Strict, E> {
                Ok(Strict(json!(v)))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> std::result::Result<Strict, E> {
                Ok(Strict(json!(v)))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> std::result::Result<Strict, E> {
                Ok(Strict(json!(v)))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> std::result::Result<Strict, E> {
                Ok(Strict(json!(v)))
            }
            fn visit_unit<E: de::Error>(self) -> std::result::Result<Strict, E> {
                Ok(Strict(Value::Null))
            }
            fn visit_none<E: de::Error>(self) -> std::result::Result<Strict, E> {
                Ok(Strict(Value::Null))
            }
        }
        deserializer.deserialize_any(StrictVisitor)
    }
}
pub fn parse_json(text: &str) -> Result<Value> {
    Ok(serde_json::from_str::<Strict>(text)?.0)
}
pub fn parse_yaml(text: &str) -> Result<Value> {
    let v = serde_saphyr::from_str::<Strict>(text)
        .map_err(|_| anyhow::anyhow!("Invalid YAML metadata; source values suppressed"))?
        .0;
    ensure!(v.is_object(), "YAML must contain an object");
    Ok(v)
}
pub fn load(path: &Path) -> Result<Value> {
    real_file(path)?;
    parse_json(&fs::read_to_string(path)?)
}
pub fn write(path: &Path, value: &Value) -> Result<()> {
    if let Some(parent) = path.parent() {
        safe_directories(parent)?;
        fs::create_dir_all(parent)?;
    }
    ensure!(!path.is_symlink(), "Refusing redirected output");
    fs::write(path, serde_json::to_string_pretty(value)? + "\n")?;
    Ok(())
}
pub fn real_file(path: &Path) -> Result<()> {
    ensure!(
        !path.is_symlink() && path.is_file(),
        "Expected a real file: {}",
        path.display()
    );
    Ok(())
}
pub fn real_dir(path: &Path) -> Result<()> {
    ensure!(
        !path.is_symlink() && path.is_dir(),
        "Expected a real directory: {}",
        path.display()
    );
    Ok(())
}
pub fn safe_directories(path: &Path) -> Result<()> {
    for parent in path.ancestors() {
        ensure!(
            !parent.is_symlink(),
            "Refusing redirected directory: {}",
            parent.display()
        );
    }
    Ok(())
}
pub fn children(path: &Path) -> Result<Vec<PathBuf>> {
    let mut paths = fs::read_dir(path)?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    paths.sort();
    Ok(paths)
}
pub fn files(path: &Path) -> Result<Vec<PathBuf>> {
    real_dir(path)?;
    let mut result = Vec::new();
    for entry in children(path)? {
        ensure!(!entry.is_symlink(), "Symbolic links are not packaged");
        if entry.is_dir() {
            result.extend(files(&entry)?);
        } else {
            real_file(&entry)?;
            result.push(entry);
        }
    }
    Ok(result)
}
pub fn identifier(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        })
}
pub fn text(value: &Value, label: &str, min: usize, max: usize) -> Result<String> {
    let v = value
        .as_str()
        .context(format!("{label} must be text"))?
        .trim();
    ensure!(
        !v.contains(['\r', '\n']) && (min..=max).contains(&v.chars().count()),
        "{label} must be one line of {min} to {max} characters"
    );
    Ok(v.into())
}
pub fn frontmatter(contents: &str) -> Result<(Value, String)> {
    let normal = contents.replace("\r\n", "\n");
    let mut lines = normal.lines();
    ensure!(lines.next() == Some("---"), "Missing YAML frontmatter");
    let mut yaml = Vec::new();
    let mut closed = false;
    for line in lines.by_ref() {
        if line == "---" {
            closed = true;
            break;
        }
        yaml.push(line);
    }
    ensure!(closed, "Unclosed YAML frontmatter");
    Ok((
        parse_yaml(&yaml.join("\n"))?,
        lines.collect::<Vec<_>>().join("\n"),
    ))
}
pub fn subtitle(value: &str, max: usize) -> String {
    let chars = value.chars().collect::<Vec<_>>();
    if chars.len() <= max {
        return value.into();
    }
    let prefix = chars[..max].iter().collect::<String>();
    if chars[max] == ' ' {
        return prefix;
    }
    prefix
        .rsplit_once(' ')
        .map_or(prefix.clone(), |(before, _)| before.into())
}
#[derive(Debug, Clone)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub display_name: String,
    pub short_description: String,
    pub prompt: String,
    pub category: String,
    pub capabilities: Vec<String>,
    pub path: PathBuf,
    pub licence: String,
    pub licence_text: String,
}
impl Skill {
    pub fn interface(&self) -> Value {
        json!({"displayName":self.display_name,"shortDescription":subtitle(&self.short_description,30),"longDescription":self.description,"developerName":"Stephen Clarke","category":self.category,"capabilities":self.capabilities,"defaultPrompt":[self.prompt]})
    }
    pub fn portable(&self, version: &str) -> Value {
        json!({"$schema":SCHEMA,"name":self.name,"version":version,"description":self.description,"author":{"name":"Stephen Clarke"},"extensions":{"com.openai":{"interface":self.interface()}}})
    }
    pub fn compatibility(&self, version: &str) -> Value {
        json!({"name":self.name,"version":version,"description":self.description,"author":{"name":"Stephen Clarke"},"skills":"./skills/","interface":self.interface()})
    }
    pub fn entry(&self) -> Value {
        json!({"name":self.name,"source":{"source":"local","path":format!("./plugins/{}",self.name)},"policy":{"installation":"AVAILABLE","authentication":"ON_INSTALL"},"category":self.category})
    }
}
pub fn validate_tree(path: &Path) -> Result<()> {
    let paths = files(path)?;
    ensure!(paths.len() <= 100, "Skill exceeds 100-file limit");
    let mut total = 0;
    for file in paths {
        ensure!(
            !file
                .strip_prefix(path)?
                .components()
                .any(|c| RESERVED.contains(&c.as_os_str().to_str().unwrap_or_default())),
            "Reserved development files cannot be packaged"
        );
        let size = file.metadata()?.len();
        ensure!(size <= 1024 * 1024, "Skill file exceeds 1 MiB");
        total += size;
    }
    ensure!(total <= 5 * 1024 * 1024, "Skill exceeds 5 MiB");
    Ok(())
}
pub fn discover(root: &Path) -> Result<BTreeMap<String, Skill>> {
    for name in [".agents", ".agents/plugins"] {
        let path = root.join(name);
        ensure!(
            !path.is_symlink() && (!path.exists() || path.is_dir()),
            "Invalid catalogue directory"
        );
    }
    for name in [INDEX, RETIREMENTS] {
        let p = root.join(name);
        ensure!(
            !p.is_symlink() && (!p.exists() || p.is_file()),
            "Invalid catalogue file"
        );
    }
    let plugins = root.join("plugins");
    if !plugins.exists() {
        return Ok(BTreeMap::new());
    }
    real_dir(&plugins)?;
    let mut skills = BTreeMap::new();
    for plugin in children(&plugins)? {
        real_dir(&plugin)?;
        let name = plugin
            .file_name()
            .context("Missing skill name")?
            .to_string_lossy()
            .into_owned();
        ensure!(identifier(&name), "Invalid skill identifier");
        for entry in children(&plugin)? {
            let filename = entry.file_name().context("Invalid path")?.to_string_lossy();
            ensure!(
                ["skills", "plugin.json", ".codex-plugin"].contains(&filename.as_ref()),
                "Unexpected plugin-root entry"
            );
            ensure!(!entry.is_symlink(), "Redirected plugin path");
        }
        let compatibility = plugin.join(".codex-plugin");
        if compatibility.exists() {
            ensure!(
                children(&compatibility)? == vec![compatibility.join("plugin.json")],
                "Unexpected compatibility files"
            );
            real_file(&compatibility.join("plugin.json"))?;
        }
        let skill_root = plugin.join("skills");
        real_dir(&skill_root)?;
        let path = skill_root.join(&name);
        ensure!(
            children(&skill_root)? == vec![path.clone()],
            "Plugin must contain exactly its named skill"
        );
        validate_tree(&path)?;
        let instructions = fs::read_to_string(path.join("SKILL.md"))?;
        let (meta, body) = frontmatter(&instructions)?;
        ensure!(meta["name"] == name, "Skill name does not match directory");
        let description = meta["description"]
            .as_str()
            .context("Missing description")?
            .trim()
            .to_string();
        ensure!(
            description.chars().count() >= 40,
            "Description must explain purpose and activation"
        );
        let substantive = body
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
            .map(str::trim)
            .collect::<Vec<_>>()
            .join(" ");
        ensure!(
            substantive.chars().count() >= 80,
            "Instructions need substantive workflow content"
        );
        ensure!(
            !instructions.contains("Replace this sentence with")
                && !instructions.contains("Replace this list with"),
            "Incomplete scaffold"
        );
        let agent = path.join("agents/openai.yaml");
        real_file(&agent)?;
        let agent = parse_yaml(&fs::read_to_string(agent)?)?;
        let interface = &agent["interface"];
        let display_name = text(&interface["display_name"], "display name", 1, 80)?;
        let short_description = text(&interface["short_description"], "short description", 25, 64)?;
        let prompt = text(&interface["default_prompt"], "default prompt", 1, 128)?;
        let reference = format!("${name}");
        ensure!(
            prompt
                .match_indices(&reference)
                .any(|(at, _)| prompt[at + reference.len()..]
                    .chars()
                    .next()
                    .is_none_or(|c| !c.is_ascii_alphanumeric() && !"_-".contains(c))),
            "Default prompt needs a complete skill reference"
        );
        let publisher = path.join("publisher.yaml");
        real_file(&publisher)?;
        let publisher = parse_yaml(&fs::read_to_string(publisher)?)?;
        let category = text(&publisher["category"], "category", 1, 80)?;
        let raw = publisher["capabilities"]
            .as_array()
            .context("Capabilities must be an array")?;
        ensure!((2..=5).contains(&raw.len()), "Expected 2 to 5 capabilities");
        let capabilities = raw
            .iter()
            .map(|v| text(v, "capability", 1, 120))
            .collect::<Result<Vec<_>>>()?;
        ensure!(
            capabilities.iter().collect::<BTreeSet<_>>().len() == capabilities.len()
                && !capabilities.iter().any(|c| c.starts_with("Replace with ")),
            "Capabilities must be unique completed outcomes"
        );
        let licence = text(&meta["license"], "licence identifier", 1, 128)?;
        let licence_path = path.join("LICENSE");
        real_file(&licence_path)?;
        let licence_text = fs::read_to_string(licence_path)?;
        ensure!(
            (100..=32768).contains(&licence_text.len()),
            "Include full licence text (100–32768 bytes)"
        );
        payloads(&path, root)?;
        skills.insert(
            name.clone(),
            Skill {
                name,
                description,
                display_name,
                short_description,
                prompt,
                category,
                capabilities,
                path,
                licence,
                licence_text,
            },
        );
    }
    Ok(skills)
}

/// Parse bundled scripts without executing contributor code or shebang options.
pub fn payloads(path: &Path, root: &Path) -> Result<()> {
    for file in files(path)? {
        let suffix = file
            .extension()
            .and_then(|v| v.to_str())
            .unwrap_or_default()
            .to_lowercase();
        let data = fs::read(&file)?;
        let line = data.split(|c| *c == b'\n').next().unwrap_or_default();
        let shebang = if line.starts_with(b"#!") {
            ensure!(!line.contains(&b'\r'), "CRLF shebang is unsafe");
            let value = std::str::from_utf8(&line[2..])?;
            ensure!(
                !value.contains(['\'', '"', '\\'])
                    && !value.chars().any(|c| c.is_control() && c != '\t'),
                "Invalid shebang"
            );
            let words = value.split_whitespace().collect::<Vec<_>>();
            let executable = *words.first().context("Empty shebang")?;
            let name = if ["/usr/bin/env", "/bin/env"].contains(&executable) {
                ensure!(
                    words.len() == 2
                        && !words[1].starts_with('-')
                        && !words[1].contains(['=', '/']),
                    "Unsafe env shebang"
                );
                words[1]
            } else {
                ensure!(
                    words.len() == 1
                        && [
                            "/bin/sh",
                            "/bin/bash",
                            "/usr/bin/sh",
                            "/usr/bin/bash",
                            "/usr/bin/node",
                            "/usr/bin/nodejs",
                            "/usr/bin/python",
                            "/usr/bin/python3",
                            "/usr/bin/pwsh",
                            "/usr/bin/powershell"
                        ]
                        .contains(&executable),
                    "Unsupported interpreter path"
                );
                executable
                    .rsplit('/')
                    .next()
                    .context("Missing interpreter")?
            };
            Some(name.to_owned())
        } else {
            None
        };
        ensure!(
            file.metadata()?.permissions().mode() & 0o111 == 0 || shebang.is_some(),
            "Executable payloads need a matching shebang"
        );
        let checker = match suffix.as_str() {
            "py" | "pyi" => Some(("python", Vec::new())),
            "sh" | "bash" => Some((
                if shebang.as_deref() == Some("sh") {
                    "sh"
                } else {
                    "bash"
                },
                vec!["-n"],
            )),
            "js" | "mjs" | "cjs" => Some(("node", vec!["--check"])),
            "ps1" | "psd1" | "psm1" => Some((
                "pwsh",
                vec![
                    "-NoLogo",
                    "-NoProfile",
                    "-NonInteractive",
                    "-File",
                    "scripts/check_powershell_syntax.ps1",
                ],
            )),
            _ => None,
        };
        if let Some((tool, args)) = checker {
            if let Some(ref interpreter) = shebang {
                let valid = match tool {
                    "python" => {
                        interpreter == "python"
                            || interpreter == "python3"
                            || interpreter.strip_prefix("python3.").is_some_and(|v| {
                                !v.is_empty() && v.bytes().all(|c| c.is_ascii_digit())
                            })
                    }
                    "node" => ["node", "nodejs"].contains(&interpreter.as_str()),
                    "pwsh" => ["pwsh", "powershell"].contains(&interpreter.as_str()),
                    _ => ["sh", "bash"].contains(&interpreter.as_str()),
                };
                ensure!(valid, "Suffix and shebang disagree");
            }
            if tool == "python" {
                ensure!(
                    crate::run(root, "ruff", &["--version"])?.trim() == "ruff 0.17.6",
                    "Use the pinned Rust payload checker from make ci-deps"
                );
                crate::run(
                    root,
                    "ruff",
                    &[
                        "check",
                        "--isolated",
                        "--no-cache",
                        "--select",
                        "F701,F702,F704,F706,F707",
                        file.to_str().context("Invalid payload path")?,
                    ],
                )?;
            } else {
                let mut args = args;
                let filename = file.to_str().context("Non-UTF-8 payload path")?;
                args.push(filename);
                crate::run(root, tool, &args)?;
            }
        } else if shebang.is_some()
            || file.metadata()?.permissions().mode() & 0o111 != 0
            || [
                "bat", "cmd", "command", "cs", "fish", "fs", "go", "java", "jsx", "ksh", "kt",
                "lua", "php", "pl", "r", "rb", "rs", "swift", "ts", "tsx", "zsh",
            ]
            .contains(&suffix.as_str())
        {
            bail!("Unsupported executable payload: {}", file.display());
        }
    }
    Ok(())
}

pub fn generate(
    root: &Path,
    versions: &BTreeMap<String, String>,
    retired: &BTreeMap<String, String>,
) -> Result<()> {
    let skills = discover(root)?;
    ensure!(
        skills.keys().eq(versions.keys()),
        "Every skill requires one version"
    );
    ensure!(
        !retired.keys().any(|k| skills.contains_key(k)),
        "Active skills cannot be retired"
    );
    for (name, skill) in &skills {
        crate::release::version(&versions[name])?;
        let plugin = root.join("plugins").join(name);
        write(
            &plugin.join("plugin.json"),
            &skill.portable(&versions[name]),
        )?;
        write(
            &plugin.join(".codex-plugin/plugin.json"),
            &skill.compatibility(&versions[name]),
        )?;
    }
    write(
        &root.join(INDEX),
        &json!({"name":MARKETPLACE,"interface":{"displayName":"Community Skills"},"plugins":skills.values().map(Skill::entry).collect::<Vec<_>>()}),
    )?;
    write(
        &root.join(RETIREMENTS),
        &json!({"marketplace":MARKETPLACE,"plugins":retired.iter().map(|(name,version)|json!({"name":name,"lastVersion":version,"lastTag":format!("skill/{name}/v{version}")})).collect::<Vec<_>>()}),
    )
}
pub fn plugin_version(root: &Path, name: &str) -> Result<Option<String>> {
    for relative in ["plugin.json", ".codex-plugin/plugin.json"] {
        let path = root.join("plugins").join(name).join(relative);
        if path.exists() {
            let manifest = load(&path)?;
            let version = manifest["version"]
                .as_str()
                .context("Missing plugin version")?
                .to_string();
            crate::release::version(&version)?;
            return Ok(Some(version));
        }
    }
    Ok(None)
}
pub fn retirements(root: &Path, active: &BTreeSet<String>) -> Result<BTreeMap<String, String>> {
    let value = load(&root.join(RETIREMENTS))?;
    ensure!(
        value["marketplace"] == MARKETPLACE,
        "Wrong retirement marketplace"
    );
    let mut result = BTreeMap::new();
    for entry in value["plugins"]
        .as_array()
        .context("Missing retirement records")?
    {
        let name = entry["name"].as_str().context("Invalid retirement name")?;
        let ver = entry["lastVersion"]
            .as_str()
            .context("Invalid retirement version")?;
        ensure!(
            identifier(name)
                && entry.as_object().is_some_and(|v| v.len() == 3)
                && entry["lastTag"] == format!("skill/{name}/v{ver}"),
            "Invalid retirement record"
        );
        crate::release::version(ver)?;
        ensure!(
            !active.contains(name) && result.insert(name.into(), ver.into()).is_none(),
            "Duplicate or active retirement"
        );
    }
    Ok(result)
}
pub fn validate(root: &Path, pending: bool) -> Result<usize> {
    let skills = discover(root)?;
    let index_path = root.join(INDEX);
    let index = if index_path.exists() {
        load(&index_path)?
    } else {
        json!({"plugins":[]})
    };
    let mut entries = BTreeMap::new();
    for entry in index["plugins"]
        .as_array()
        .context("Invalid marketplace entries")?
    {
        let name = entry["name"].as_str().context("Invalid marketplace name")?;
        ensure!(
            entries.insert(name.to_owned(), entry).is_none(),
            "Duplicate marketplace entry"
        );
    }
    for (name, skill) in &skills {
        let version = plugin_version(root, name)?;
        let Some(version) = version else {
            ensure!(pending, "Missing generated plugin");
            continue;
        };
        let plugin = root.join("plugins").join(name);
        let portable = load(&plugin.join("plugin.json"))?;
        let compat_path = plugin.join(".codex-plugin/plugin.json");
        if !compat_path.exists() {
            ensure!(pending, "Missing compatibility manifest");
            continue;
        }
        let compat = load(&compat_path)?;
        ensure!(
            portable["$schema"] == SCHEMA
                && portable["name"] == *name
                && compat["skills"] == "./skills/",
            "Invalid native plugin contract"
        );
        for key in ["name", "version", "description"] {
            ensure!(
                portable[key] == compat[key],
                "Portable and compatibility manifests disagree"
            );
        }
        let expected = skill.portable(&version);
        let expected_compat = skill.compatibility(&version);
        if portable != expected
            || compat != expected_compat
            || entries.get(name).copied() != Some(&skill.entry())
        {
            ensure!(
                pending,
                "Generated presentation or marketplace entry is stale"
            );
        }
    }
    if !pending {
        ensure!(
            entries.keys().eq(skills.keys()),
            "Marketplace/source identifiers disagree"
        );
    }
    if root.join(RETIREMENTS).exists() {
        retirements(root, &skills.keys().cloned().collect())?;
    } else {
        ensure!(pending, "Missing retirement record");
    }
    Ok(skills.len())
}
pub fn catalogue(root: &Path, output: &Path) -> Result<()> {
    validate(root, false)?;
    let mut catalogue = BTreeMap::new();
    for (name, skill) in discover(root)? {
        let mut value = json!({"name":name,"description":skill.description,"version":plugin_version(root,&name)?,"instructions":fs::read_to_string(skill.path.join("SKILL.md"))?,"licence":{"identifier":skill.licence,"text":skill.licence_text}});
        for (ext, mime) in [("png", "image/png"), ("svg", "image/svg+xml")] {
            let icon = skill.path.join(format!("assets/icon.{ext}"));
            if icon.exists() {
                real_file(&icon)?;
                let data = fs::read(icon)?;
                ensure!(data.len() <= 2 * 1024 * 1024, "Icon too large");
                value["icon"] = json!(format!("data:{mime};base64,{}", STANDARD.encode(data)));
                break;
            }
        }
        catalogue.insert(name, value);
    }
    write(output, &serde_json::to_value(catalogue)?)
}
