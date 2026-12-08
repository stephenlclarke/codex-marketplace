//! Cross-module regressions for the old publishing contract and its security limits.
use anyhow::Result;
use marketplace_maintainer::{costs, operations, release, source};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::PathBuf,
};

struct Repo {
    _temporary: tempfile::TempDir,
    root: PathBuf,
}
impl Repo {
    fn new() -> Self {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().canonicalize().unwrap();
        Self {
            _temporary: temporary,
            root,
        }
    }
    fn write(&self, path: &str, text: &str) {
        let target = self.root.join(path);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, text).unwrap();
    }
    fn skill(&self, name: &str) {
        let p = format!("plugins/{name}/skills/{name}");
        self.write(&format!("{p}/SKILL.md"),&format!("---\nname: {name}\ndescription: Explain a useful outcome and when this shared skill should be used by a client.\nlicense: Apache-2.0\n---\n\n# Test skill\n\nRead the request carefully. Gather the relevant evidence, explain the result clearly and ask before any unrelated operation.\n"));
        self.write(&format!("{p}/agents/openai.yaml"),&format!("interface:\n  display_name: Test Skill\n  short_description: Explain useful results from verified evidence\n  default_prompt: Use ${name} to answer the request.\n"));
        self.write(&format!("{p}/publisher.yaml"),"category: Test\ncapabilities:\n  - Read the available evidence\n  - Explain the verified result\n");
        self.write(
            &format!("{p}/LICENSE"),
            &"Example complete licence and copyright notices. ".repeat(8),
        );
        self.write("scripts/check_powershell_syntax.ps1", "# parser fixture\n");
    }
    fn git(&self, args: &[&str]) -> String {
        marketplace_maintainer::git(&self.root, args).unwrap()
    }
    fn init(&self) {
        self.git(&["init", "-b", "main"]);
        self.git(&["config", "user.name", "Test owner"]);
        self.git(&["config", "user.email", "owner@example.test"]);
        self.git(&["config", "commit.gpgSign", "false"]);
    }
    fn commit(&self, message: &str) -> String {
        self.git(&["add", "-A"]);
        self.git(&["commit", "--allow-empty", "-m", message]);
        self.git(&["rev-parse", "HEAD"]).trim().into()
    }
}

fn generate(repo: &Repo) {
    release::prepare(&repo.root, None, true, false).unwrap();
}

#[test]
fn rejects_duplicate_json_and_yaml_fields_recursively() {
    for text in [
        r#"{"key":1,"key":2}"#,
        r#"{"nested":{"key":true,"key":false}}"#,
    ] {
        assert!(source::parse_json(text).is_err());
    }
    for text in [
        "key: 1\nkey: 2\n",
        "key:\n  nested: 1\n  nested: 2\n",
        "- invalid-root",
    ] {
        assert!(source::parse_yaml(text).is_err());
    }
    let good = source::parse_yaml(
        "text: value\nnumber: 42\nsigned: -42\nboolean: true\nitems: [1, null, 1.5]\n",
    )
    .unwrap();
    assert_eq!(good["number"], 42);
    assert_eq!(good["signed"], -42);
    assert_eq!(good["items"][1], Value::Null);
}
#[test]
fn validates_identifier_presentation_and_multiline_frontmatter() {
    for name in ["abc", "a-12", "123"] {
        assert!(source::identifier(name));
    }
    for name in ["", "../x", "two--words", "Upper", "x_1", "-abc", "abc-"] {
        assert!(!source::identifier(name));
    }
    assert!(source::text(&json!("a\nb"), "text", 1, 80).is_err());
    assert!(source::text(&json!(42), "text", 1, 80).is_err());
    assert!(source::frontmatter("missing").is_err());
    assert!(source::frontmatter("---\nname: a").is_err());
    let (v, body) = source::frontmatter(
        "---\nname: a\ndescription: >-\n  One long\n  sentence\n---\nInstructions\n",
    )
    .unwrap();
    assert_eq!(v["description"], "One long sentence");
    assert_eq!(body, "Instructions");
    assert_eq!(source::subtitle("short copy", 30), "short copy");
    assert!(
        source::subtitle(
            "This is a long description with several words after the boundary",
            30
        )
        .len()
            <= 30
    );
}
#[test]
fn generates_valid_portable_compatibility_and_catalogue_licences() {
    let repo = Repo::new();
    repo.skill("alpha");
    assert_eq!(source::validate(&repo.root, true).unwrap(), 1);
    assert!(source::validate(&repo.root, false).is_err());
    generate(&repo);
    assert_eq!(source::validate(&repo.root, false).unwrap(), 1);
    let portable = source::load(&repo.root.join("plugins/alpha/plugin.json")).unwrap();
    let compatibility =
        source::load(&repo.root.join("plugins/alpha/.codex-plugin/plugin.json")).unwrap();
    assert_eq!(portable["version"], "1.0.0");
    assert_eq!(compatibility["skills"], "./skills/");
    assert_eq!(
        portable["extensions"]["com.openai"]["interface"],
        compatibility["interface"]
    );
    let icon = "plugins/alpha/skills/alpha/assets/icon.svg";
    repo.write(icon, "<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>");
    let catalogue = repo.root.join("build/catalogue.json");
    source::catalogue(&repo.root, &catalogue).unwrap();
    let value = source::load(&catalogue).unwrap();
    assert_eq!(value["alpha"]["licence"]["identifier"], "Apache-2.0");
    assert!(
        value["alpha"]["icon"]
            .as_str()
            .unwrap()
            .starts_with("data:image/svg+xml;base64,")
    );
}
#[test]
fn generated_contract_rejects_stale_unknown_and_duplicate_entries() {
    let repo = Repo::new();
    repo.skill("alpha");
    generate(&repo);
    let path = repo.root.join(source::INDEX);
    let original = source::load(&path).unwrap();
    let mut altered = original.clone();
    altered["plugins"][0]["category"] = json!("Other");
    source::write(&path, &altered).unwrap();
    assert!(source::validate(&repo.root, false).is_err());
    assert!(source::validate(&repo.root, true).is_ok());
    altered["plugins"] = json!([original["plugins"][0], original["plugins"][0]]);
    source::write(&path, &altered).unwrap();
    assert!(source::validate(&repo.root, true).is_err());
    source::write(&path, &original).unwrap();
    let path = repo.root.join("plugins/alpha/.codex-plugin/plugin.json");
    let mut altered = source::load(&path).unwrap();
    altered["skills"] = json!("../elsewhere");
    source::write(&path, &altered).unwrap();
    assert!(source::validate(&repo.root, true).is_err());
}
#[test]
fn rejects_redirects_reserved_paths_extra_plugins_and_oversize_content() {
    for bad in [
        ".git/config",
        "node_modules/pkg/file",
        ".venv/file",
        "__pycache__/module",
    ] {
        let repo = Repo::new();
        repo.skill("alpha");
        repo.write(&format!("plugins/alpha/skills/alpha/{bad}"), "not shipped");
        assert!(source::discover(&repo.root).is_err());
    }
    let repo = Repo::new();
    repo.skill("alpha");
    symlink(
        "SKILL.md",
        repo.root.join("plugins/alpha/skills/alpha/link"),
    )
    .unwrap();
    assert!(source::discover(&repo.root).is_err());
    let repo = Repo::new();
    repo.skill("alpha");
    repo.write("plugins/alpha/other", "unsupported plugin root file");
    assert!(source::discover(&repo.root).is_err());
    let repo = Repo::new();
    repo.skill("alpha");
    repo.write(
        "plugins/alpha/skills/alpha/large",
        &"x".repeat(1024 * 1024 + 1),
    );
    assert!(source::discover(&repo.root).is_err());
    let repo = Repo::new();
    repo.skill("alpha");
    for index in 0..100 {
        repo.write(&format!("plugins/alpha/skills/alpha/file{index}"), "small");
    }
    assert!(source::discover(&repo.root).is_err());
}
#[test]
fn rejects_incomplete_metadata_missing_licence_and_unusable_instructions() {
    for (path, text) in [
        ("publisher.yaml", "category: Test\ncapabilities: []\n"),
        (
            "agents/openai.yaml",
            "interface:\n  display_name: Test\n  short_description: A useful sentence for skill discovery\n  default_prompt: Use $alpha-extra\n",
        ),
        ("LICENSE", "too short"),
        (
            "SKILL.md",
            "---\nname: alpha\ndescription: This is a full useful description for the shared skill.\nlicense: MIT\n---\n# Only a heading\n",
        ),
    ] {
        let repo = Repo::new();
        repo.skill("alpha");
        repo.write(&format!("plugins/alpha/skills/alpha/{path}"), text);
        assert!(source::discover(&repo.root).is_err(), "{path}");
    }
    let repo = Repo::new();
    repo.skill("alpha");
    fs::remove_file(repo.root.join("plugins/alpha/skills/alpha/LICENSE")).unwrap();
    assert!(source::discover(&repo.root).is_err());
}
#[test]
fn payload_checks_parse_without_running_and_fail_on_unsafe_shebangs() {
    let repo = Repo::new();
    repo.skill("alpha");
    let root = repo.root.join("plugins/alpha/skills/alpha");
    repo.write(
        "plugins/alpha/skills/alpha/script.py",
        "raise RuntimeError('must never execute')\n",
    );
    source::payloads(&root, &repo.root).unwrap();
    repo.write("plugins/alpha/skills/alpha/script.py", "def broken(:\n");
    assert!(source::payloads(&root, &repo.root).is_err());
    fs::remove_file(root.join("script.py")).unwrap();
    for line in [
        "#!/usr/bin/env bash -c\necho unsafe",
        "#!/usr/bin/env FOO=bad bash\n",
        "#!/tmp/bash\n",
        "#!/usr/bin/env bash\r\n",
        "#!'bash'\n",
        "#!/bin/sh -e\n",
        "#!/usr/bin/env node\n",
    ] {
        repo.write("plugins/alpha/skills/alpha/script.sh", line);
        assert!(source::payloads(&root, &repo.root).is_err(), "{line}");
    }
    repo.write(
        "plugins/alpha/skills/alpha/script.sh",
        "#!/bin/sh\nexit 4\n",
    );
    source::payloads(&root, &repo.root).unwrap();
    fs::set_permissions(root.join("script.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    repo.write("plugins/alpha/skills/alpha/script.sh", "echo no-shebang\n");
    assert!(source::payloads(&root, &repo.root).is_err());
}
#[test]
fn semantic_releases_and_highest_commit_intent_are_enforced() {
    assert_eq!(release::bump(None, release::Bump::Minor).unwrap(), "1.0.0");
    assert!(release::bump(None, release::Bump::Patch).is_err());
    for (bump, expected) in [
        (release::Bump::Patch, "1.2.4"),
        (release::Bump::Minor, "1.3.0"),
        (release::Bump::Major, "2.0.0"),
    ] {
        assert_eq!(release::bump(Some("1.2.3"), bump).unwrap(), expected);
    }
    for version in ["1.2", "01.2.3", "v1.2.3", "1.2.3-rc1", "-1.2.3"] {
        assert!(release::version(version).is_err());
    }
    assert!(release::parse("not conventional").is_err());
    assert!(release::parse("feat(alpha)!: change").unwrap().breaking);
    assert!(
        release::parse("fix(alpha): change\n\nBREAKING CHANGE: contract")
            .unwrap()
            .breaking
    );
    let repo = Repo::new();
    repo.init();
    repo.write("README.md", "test");
    let base = repo.commit("docs: initialise");
    repo.skill("alpha");
    let head = repo.commit("feat(alpha): add useful skill");
    release::check(
        &repo.root,
        &base,
        &head,
        Some("feat(alpha): add skill"),
        false,
        false,
    )
    .unwrap();
    assert!(
        release::check(
            &repo.root,
            &base,
            &head,
            Some("fix(alpha): add skill"),
            false,
            false
        )
        .is_err()
    );
    let plan = release::prepare(&repo.root, Some((&base, &head)), true, true).unwrap();
    assert_eq!(plan.updated["alpha"], "1.0.0");
    assert!(source::validate(&repo.root, false).is_ok());
    let release_commit = repo.commit("chore(release): publish generated plugins");
    release::create_tags(&repo.root, &plan, &head).unwrap();
    assert_eq!(
        release::marker_source(&repo.root, "HEAD").unwrap(),
        Some(head.clone())
    );
    assert!(!release::package_changed(&repo.root, "alpha", "1.0.0").unwrap());
    repo.write(
        "plugins/alpha/skills/alpha/notes.md",
        "More useful evidence",
    );
    let updated = repo.commit("fix(alpha): add notes");
    release::check(
        &repo.root,
        &release_commit,
        &updated,
        Some("fix(alpha): add notes"),
        false,
        false,
    )
    .unwrap();
    let plan = release::prepare(&repo.root, Some((&release_commit, &updated)), true, true).unwrap();
    assert_eq!(plan.updated["alpha"], "1.0.1");
}
#[test]
fn immutable_tags_mode_changes_retirement_and_restore_keep_history() {
    let repo = Repo::new();
    repo.init();
    repo.skill("alpha");
    let source = repo.commit("feat(alpha): add skill");
    let plan = release::prepare(&repo.root, None, true, false).unwrap();
    repo.commit("chore(release): publish");
    release::create_tags(&repo.root, &plan, &source).unwrap();
    release::create_tags(&repo.root, &plan, &source).unwrap();
    let base = repo.git(&["rev-parse", "HEAD"]).trim().to_string();
    fs::set_permissions(
        repo.root.join("plugins/alpha/plugin.json"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    assert!(release::package_changed(&repo.root, "alpha", "1.0.0").unwrap());
    fs::set_permissions(
        repo.root.join("plugins/alpha/plugin.json"),
        fs::Permissions::from_mode(0o644),
    )
    .unwrap();
    fs::remove_dir_all(repo.root.join("plugins/alpha")).unwrap();
    let head = repo.commit("feat(alpha)!: retire alpha");
    let plan = release::prepare(&repo.root, Some((&base, &head)), true, true).unwrap();
    assert_eq!(plan.removed, vec!["alpha"]);
    source::validate(&repo.root, false).unwrap();
    let retirement = repo.commit("chore(release): publish retirement");
    release::create_tags(&repo.root, &plan, &head).unwrap();
    repo.skill("alpha");
    let restored = repo.commit("fix(alpha): restore alpha");
    let plan = release::prepare(&repo.root, Some((&retirement, &restored)), true, true).unwrap();
    assert_eq!(plan.updated["alpha"], "1.0.1");
    assert!(release::tag_head(&repo.root, "skill/alpha/v1.0.0", "must not move").is_err());
}
#[test]
fn catches_multiple_skills_renames_and_manual_generated_files() {
    let repo = Repo::new();
    repo.init();
    repo.write("README.md", "test");
    let base = repo.commit("docs: initialise");
    repo.skill("alpha");
    repo.skill("beta");
    let head = repo.commit("feat(alpha): add two");
    assert!(release::check(&repo.root, &base, &head, None, false, false).is_err());
    assert_eq!(
        release::skill_ids("plugins/alpha/skills/alpha/a\0plugins/beta/skills/beta/b\0").len(),
        2
    );
    let repo = Repo::new();
    repo.init();
    repo.skill("alpha");
    let base = repo.commit("feat(alpha): add skill");
    generate(&repo);
    let head = repo.commit("fix(alpha): hand edit manifests");
    assert!(release::check(&repo.root, &base, &head, None, false, false).is_err());
}
#[derive(Default)]
struct FakeGithub {
    pages: BTreeMap<String, Value>,
}
impl costs::Github for FakeGithub {
    fn request(&self, path: &str, _: &str, _: Option<&Value>) -> Result<Value> {
        Ok(self.pages.get(path).cloned().unwrap_or(json!([])))
    }
}
#[test]
fn cost_checks_limit_their_authority_and_preserve_annotation_costs() {
    for path in [
        "issues/10/comments",
        "issues/10/comments?per_page=100&page=1",
        "issues/comments/12",
        "pulls/10/files?per_page=100&page=1",
    ] {
        assert!(costs::github_path(path));
    }
    for path in [
        "../secrets",
        "issues/10/comments/../secrets",
        "https://evil.example",
        "issues/-1/comments",
    ] {
        assert!(!costs::github_path(path));
    }
    let env = costs::vendor_environment([
        (
            "INFRACOST_CLI_AUTHENTICATION_TOKEN".into(),
            "test-only".into(),
        ),
        ("GITHUB_TOKEN".into(), "excluded".into()),
        ("AWS_SECRET_ACCESS_KEY".into(), "excluded".into()),
        ("PATH".into(), "/bin".into()),
        ("GITHUB_REF_TYPE".into(), "branch".into()),
    ]);
    assert_eq!(env.len(), 3);
    assert!(env.contains(&("GITHUB_REF_TYPE".into(), "branch".into())));
    let message = "Policy advice ".repeat(400)
        + "\n**Monthly estimate increased by $10**\nNew monthly cost $17\nThis comment is updated.";
    let annotation = costs::annotation_text(&message, "infra/main.tf", 1, false).unwrap();
    assert!(annotation.contains("cost $17") && annotation.contains("Before credits"));
    assert!(!annotation.contains('\n'));
    assert!(
        costs::annotation_text("20%\r\n::error::injected", "infra/main.tf", 1, true)
            .unwrap()
            .contains("20%25%0D%0A")
    );
    assert!(costs::annotation_text("report", "bad, title=injected", 1, false).is_err());
    assert_eq!(
        costs::redact("credential test-only".into(), &["test-only".into()]),
        "credential [redacted]"
    );
    assert!(costs::trusted(
        &json!({"pull_request":{"head":{"repo":{"id":1488444792_u64}}}}),
        "22142777"
    ));
    assert!(!costs::trusted(
        &json!({"pull_request":{"head":{"repo":{"id":1}}}}),
        "22142777"
    ));
}
#[test]
fn cost_cache_only_trusts_owner_or_actions_and_handles_non_aws_changes() {
    let mut api = FakeGithub::default();
    assert_eq!(costs::changed_location(&api, 10).unwrap(), None);
    api.pages.insert(
        "pulls/10/files?per_page=100&page=1".into(),
        json!([{"filename":"infra/main.tf","patch":"@@ -2,3 +42,4 @@"}]),
    );
    assert_eq!(
        costs::changed_location(&api, 10).unwrap(),
        Some(("infra/main.tf".into(), 42))
    );
    api.pages.insert(
        "issues/10/comments?per_page=100&page=1".into(),
        json!([{"user":{"login":"stranger"},"body":"<!-- marketplace-infracost --> forged"}]),
    );
    assert!(costs::existing_comment(&api, 10).unwrap().is_none());
    api.pages.insert("issues/10/comments?per_page=100&page=1".into(),json!([{"id":7,"user":{"login":"github-actions[bot]"},"body":"<!-- marketplace-infracost --> genuine"}]));
    assert_eq!(costs::existing_comment(&api, 10).unwrap().unwrap()["id"], 7);
    for (mode, actions, changed) in [
        ("data", json!(["read"]), false),
        ("managed", json!(["no-op"]), false),
        ("managed", json!(["update"]), true),
    ] {
        assert_eq!(
            costs::managed_changes(
                &json!({"resource_changes":[{"mode":mode,"change":{"actions":actions}}]})
            ),
            changed
        );
    }
}
#[test]
fn secret_findings_do_not_expose_values_and_skip_only_generated_paths() {
    for value in [
        format!("api_key = {}", "A1b2C3d4".repeat(5)),
        format!("prefix {}{} suffix", "ghp_", "aB12".repeat(10)),
        format!("{}{}", "-----BEGIN ", "PRIVATE KEY-----"),
    ] {
        assert!(operations::secret_line(&value).unwrap());
    }
    assert!(!operations::secret_line("No credential in this useful documentation line").unwrap());
    assert!(operations::ignored_scan("build/cache/result"));
    assert!(!operations::ignored_scan(
        "plugins/alpha/skills/alpha/references/note.md"
    ));
    assert!(operations::entropy("aaaaaaaa") < 0.1);
    let repo = Repo::new();
    repo.init();
    repo.write("README.md", "Safe content");
    repo.write(
        "build/tools/ripsecrets-0.1.11/bin/ripsecrets",
        "#!/bin/sh\nexit 0\n",
    );
    fs::set_permissions(
        repo.root
            .join("build/tools/ripsecrets-0.1.11/bin/ripsecrets"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    operations::scan_secrets(&repo.root).unwrap();
    repo.write(
        "private.txt",
        &format!("api_key = {}", "A1b2C3d4".repeat(5)),
    );
    let error = operations::scan_secrets(&repo.root)
        .unwrap_err()
        .to_string();
    assert!(error.contains("private.txt:1"));
    assert!(!error.contains("A1b2C3d4"));
}
#[test]
fn owner_app_store_rejects_unsafe_keys_before_any_cloud_command() {
    let repo = Repo::new();
    repo.write("app.pem", &"example test material ".repeat(10));
    let key = repo.root.join("app.pem");
    assert!(operations::store_app(&repo.root, 0, 1, &key).is_err());
    fs::set_permissions(&key, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(operations::store_app(&repo.root, 1, 2, &key).is_err());
    symlink(&key, repo.root.join("linked.pem")).unwrap();
    assert!(operations::store_app(&repo.root, 1, 2, &repo.root.join("linked.pem")).is_err());
}
#[test]
fn verified_public_metadata_requires_resource_and_identity() {
    assert!(operations::verify_public_metadata(&json!({}), "https://mcp.example/mcp").is_err());
    operations::verify_public_metadata(&json!({"resource":"https://mcp.example/mcp","authorization_servers":["https://identity.example"],"oauth_client_ids":["client"]}),"https://mcp.example/mcp").unwrap();
}

#[test]
fn endpoint_verification_checks_identity_artifact_auth_and_origin_without_network() {
    use operations::{Probe, ProbeResponse};
    struct Service {
        bad: Option<&'static str>,
    }
    impl Probe for Service {
        fn request(&self, method: &str, url: &str, _: Option<&str>) -> Result<ProbeResponse> {
            let mut response = ProbeResponse {
                status: 200,
                headers: BTreeMap::new(),
                body: String::new(),
            };
            if url.starts_with("https://origin.example") {
                response.status = if self.bad == Some("origin") { 200 } else { 403 };
            } else if method == "POST" {
                response.status = if self.bad == Some("auth") { 200 } else { 401 };
                response.headers.insert("www-authenticate".into(),"Bearer resource_metadata=\"https://mcp.example/.well-known/oauth-protected-resource\"".into());
            } else if url.ends_with("/health") {
                response.body = "{\"status\":\"ok\"}".into();
                for (key, value) in [
                    ("strict-transport-security", "max-age=31536000"),
                    ("x-content-type-options", "nosniff"),
                    ("cache-control", "no-store"),
                    ("x-marketplace-release", "expected-release"),
                ] {
                    response.headers.insert(key.into(), value.into());
                }
                if self.bad == Some("headers") {
                    response.headers.clear();
                }
            } else if url.ends_with("/connect.codex") {
                response.body = if self.bad == Some("prompt") {
                    String::new()
                } else {
                    "help list_skills get_skill Never ask me to".into()
                };
            } else {
                response.body=json!({"resource":if self.bad==Some("metadata"){"wrong"}else{"https://mcp.example/mcp"},"authorization_servers":["https://identity.example"],"oauth_client_ids":["client"]}).to_string();
            }
            Ok(response)
        }
    }
    let outputs = json!({"mcp_url":{"value":"https://mcp.example/mcp"},"origin_url":{"value":"https://origin.example"},"artifact_sha256":{"value":"expected-release"},"oauth_issuer":{"value":"https://identity.example"}});
    operations::verify_endpoints(&outputs, &Service { bad: None }).unwrap();
    let repo = Repo::new();
    let mut deployment = outputs.clone();
    deployment["lambda_function_name"] = json!({"value":"fixture-function"});
    deployment["lambda_code_sha256"] = json!({"value":"fixture-code"});
    for correct in [false, true] {
        let result = operations::verify_release(
            &repo.root,
            &Service { bad: None },
            |program, args| {
                if program == "terraform" {
                    return Ok(deployment.clone());
                }
                assert!(args.contains(&"get-function-configuration"));
                assert!(args.contains(
                    &"{CodeSha256:CodeSha256,LastUpdateStatus:LastUpdateStatus,Runtime:Runtime}"
                ));
                Ok(
                    json!({"Runtime":"provided.al2023","LastUpdateStatus":"Successful","CodeSha256":if correct {"fixture-code"} else {"wrong-code"}}),
                )
            },
        );
        assert_eq!(result.is_ok(), correct);
        assert_eq!(
            repo.root.join("build/deployment-verified.json").exists(),
            correct
        );
    }
    for bad in ["origin", "auth", "headers", "prompt", "metadata"] {
        assert!(
            operations::verify_endpoints(&outputs, &Service { bad: Some(bad) }).is_err(),
            "{bad}"
        );
    }
    let mut wrong = outputs.clone();
    wrong["artifact_sha256"]["value"] = json!("wrong-release");
    assert!(operations::verify_endpoints(&wrong, &Service { bad: None }).is_err());
}

#[test]
fn pricing_orchestration_enforces_trust_quota_cache_and_redacted_sticky_reports() {
    use std::cell::RefCell;
    struct Api {
        files: Value,
        comments: Value,
        writes: RefCell<Vec<(String, String, Value)>>,
    }
    impl costs::Github for Api {
        fn request(&self, path: &str, method: &str, body: Option<&Value>) -> Result<Value> {
            if method == "GET" {
                return Ok(if path.starts_with("pulls/") {
                    self.files.clone()
                } else {
                    self.comments.clone()
                });
            }
            self.writes
                .borrow_mut()
                .push((path.into(), method.into(), body.unwrap().clone()));
            Ok(json!({"id":123}))
        }
    }
    let repo = Repo::new();
    let event = json!({"pull_request":{"number":10,"head":{"repo":{"id":1488444792_u64}},"html_url":"https://github.com/stephenlclarke/codex-marketplace/pull/10","user":{"login":"stephenlclarke"},"title":"--hostile-title"}});
    let secret = ["fixture-credential-value".into()];
    let context = |actor, token_ready| costs::PrContext {
        root: &repo.root,
        event: &event,
        actor,
        token_ready,
        secrets: &secret,
    };
    let never_inputs = || -> Result<(PathBuf, PathBuf, String)> {
        panic!("No pricing input inspection authorised")
    };
    let never_vendor = |_: &[String]| -> Result<()> { panic!("No paid pricing run authorised") };
    let api = Api {
        files: json!([]),
        comments: json!([]),
        writes: RefCell::new(vec![]),
    };
    costs::price_pr(context("22142777", true), &api, never_inputs, never_vendor).unwrap();
    let mut api = Api {
        files: json!([{"filename":"infra/main.tf","patch":"@@ -1 +2 @@\n+change"}]),
        ..api
    };
    costs::price_pr(context("unknown", true), &api, never_inputs, never_vendor).unwrap();
    costs::price_pr(context("22142777", false), &api, never_inputs, never_vendor).unwrap();
    let fingerprint = "<!-- infracost-inputs:2026-12:base:head -->";
    let inputs = || {
        Ok((
            repo.root.clone(),
            repo.root.clone(),
            fingerprint.to_string(),
        ))
    };
    api.comments = json!([{"id":42,"user":{"login":"github-actions[bot]"},"body":format!("<!-- marketplace-infracost -->\n{fingerprint}\nCached report")}]);
    costs::price_pr(context("22142777", true), &api, inputs, never_vendor).unwrap();
    assert!(api.writes.borrow().is_empty());
    for (comments, expected_path, method) in [
        (json!([]), "issues/10/comments", "POST"),
        (
            json!([{"id":42,"user":{"login":"stephenlclarke"},"body":"<!-- marketplace-infracost -->old"}]),
            "issues/comments/42",
            "PATCH",
        ),
    ] {
        api.comments = comments;
        costs::price_pr(context("22142777", true), &api, inputs, |args| {
            assert!(args.contains(&"--pr-title=--hostile-title".into()));
            fs::write(
                repo.root.join("build/infracost-comment.md"),
                "Estimate fixture-credential-value",
            )?;
            Ok(())
        })
        .unwrap();
        let writes = api.writes.borrow();
        let (path, actual_method, body) = writes.last().unwrap();
        assert_eq!(
            (path.as_str(), actual_method.as_str()),
            (expected_path, method)
        );
        assert!(body["body"].as_str().unwrap().contains("[redacted]"));
        assert!(!body.to_string().contains(&secret[0]));
    }
}

#[test]
fn native_rust_parser_checks_python_payloads_without_executing_them() {
    let repo = Repo::new();
    repo.skill("alpha");
    let directory = repo.root.join("plugins/alpha/skills/alpha");
    for interpreter in ["python", "python3", "python3.14"] {
        repo.write(
            "plugins/alpha/skills/alpha/check.py",
            &format!("#!/usr/bin/env {interpreter}\nraise RuntimeError('must never execute')\n"),
        );
        source::payloads(&directory, &repo.root).unwrap();
    }
    for contents in [
        "#!/usr/bin/env node\nprint('wrong interpreter')\n",
        "#!/usr/bin/env python3\nbreak\n",
        "#!/usr/bin/env python3.\npass\n",
    ] {
        repo.write("plugins/alpha/skills/alpha/check.py", contents);
        assert!(source::payloads(&directory, &repo.root).is_err());
    }
}

#[test]
fn deployment_rejects_invalid_passwordless_service_policies_before_apply() {
    let plan = |factors: Value, sender: &str| json!({"resource_changes":[{"type":"aws_cognito_user_pool","change":{"after":{"sign_in_policy":[{"allowed_first_auth_factors":factors}],"email_configuration":[{"email_sending_account":sender}]}}}]});
    assert!(operations::validate_authentication_plan(&json!({})).is_ok());
    assert!(operations::validate_authentication_plan(&json!({"resource_changes":[{"type":"aws_s3_bucket"},{"type":"aws_cognito_user_pool","change":{"after":null}}]})).is_ok());
    assert!(
        operations::validate_authentication_plan(&plan(
            json!(["EMAIL_OTP", "WEB_AUTHN"]),
            "DEVELOPER"
        ))
        .is_err()
    );
    assert!(
        operations::validate_authentication_plan(&plan(
            json!(["PASSWORD", "EMAIL_OTP"]),
            "COGNITO_DEFAULT"
        ))
        .is_err()
    );
    for factors in [
        json!(["PASSWORD"]),
        json!(["PASSWORD", "EMAIL_OTP", "WEB_AUTHN"]),
    ] {
        operations::validate_authentication_plan(&plan(factors, "DEVELOPER")).unwrap();
    }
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
        let text = format!("{code}: confidential credential must-not-escape");
        assert_eq!(
            marketplace_maintainer::diagnostic_class(text.as_bytes()),
            code
        );
    }
    assert_eq!(
        marketplace_maintainer::diagnostic_class(b"unrecognised confidential output"),
        "unclassified"
    );
}
