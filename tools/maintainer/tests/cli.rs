//! Exercise the compiled maintainer with isolated files and narrowly faked cloud tools.
use marketplace_maintainer::{costs, install, source};
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn project() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
        .to_path_buf()
}
fn temp_root() -> tempfile::TempDir {
    tempfile::Builder::new()
        .tempdir_in(std::env::temp_dir().canonicalize().unwrap())
        .unwrap()
}
fn cli(root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_marketplace-maintainer"));
    command
        .arg("--root")
        .arg(root)
        .args(args)
        .env_remove("INFRACOST_CLI_AUTHENTICATION_TOKEN")
        .env_remove("AWS_DEPLOYMENT_CHANGED");
    command
}
fn success(output: Output) -> Output {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}
fn git(root: &Path, args: &[&str]) -> String {
    marketplace_maintainer::git(root, args).unwrap()
}
fn initialized(root: &Path) {
    git(root, &["init", "-b", "main"]);
    git(root, &["config", "user.name", "Owner test"]);
    git(root, &["config", "user.email", "owner@example.test"]);
    git(root, &["config", "commit.gpgSign", "false"]);
}
fn commit(root: &Path, message: &str) -> String {
    git(root, &["add", "-A"]);
    git(root, &["commit", "--allow-empty", "-m", message]);
    git(root, &["rev-parse", "HEAD"]).trim().into()
}
fn copy_skill(root: &Path) {
    // Release snapshots also contain generated manifests. Fixtures must contain
    // canonical skill source so source-ownership checks exercise the same contract.
    // These release tests deliberately create one publish-skill commit. Copy
    // only that fixture, even when the real catalogue contains more skills.
    install::copy_tree(
        &project().join("plugins/publish-skill/skills"),
        &root.join("plugins/publish-skill/skills"),
    )
    .unwrap();
    fs::create_dir_all(root.join("scripts")).unwrap();
    fs::copy(
        project().join("scripts/check_powershell_syntax.ps1"),
        root.join("scripts/check_powershell_syntax.ps1"),
    )
    .unwrap();
}
fn fake(root: &Path, name: &str, body: &str) -> PathBuf {
    let bin = root.join("test-bin");
    fs::create_dir_all(&bin).unwrap();
    let target = bin.join(name);
    fs::write(&target, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o755)).unwrap();
    bin
}
fn with_tools(command: &mut Command, tools: &Path) {
    command.env(
        "PATH",
        format!("{}:{}", tools.display(), std::env::var("PATH").unwrap()),
    );
}

#[test]
fn cli_exposes_maintainer_commands_and_refuses_incomplete_input() {
    let root = temp_root();
    for args in [&["--help"][..], &["--version"][..]] {
        success(cli(root.path(), args).output().unwrap());
    }
    for args in [
        &["unknown"][..],
        &["release-plan"][..],
        &["commits"][..],
        &["release-plan", "--bootstrap", "HEAD", "HEAD"][..],
    ] {
        assert!(!cli(root.path(), args).output().unwrap().status.success());
    }
}
#[test]
fn compiled_cli_builds_catalogue_and_runs_real_isolated_client_installation() {
    let temporary = temp_root();
    let root = temporary.path();
    copy_skill(root);
    success(
        cli(root, &["validate", "--allow-pending-publish"])
            .output()
            .unwrap(),
    );
    success(
        cli(root, &["native-contract", "--allow-pending-publish"])
            .output()
            .unwrap(),
    );
    assert!(!cli(root, &["validate"]).output().unwrap().status.success());
    success(
        cli(
            root,
            &[
                "release-plan",
                "--bootstrap",
                "--apply",
                "--output",
                "build/plan.json",
            ],
        )
        .current_dir(root)
        .output()
        .unwrap(),
    );
    success(cli(root, &["validate"]).output().unwrap());
    success(
        cli(root, &["catalogue", "--output", "build/catalogue.json"])
            .current_dir(root)
            .output()
            .unwrap(),
    );
    assert!(
        source::load(&root.join("build/catalogue.json")).unwrap()["publish-skill"]["licence"]
            .is_object()
    );
    success(cli(root, &["deployment-catalogue"]).output().unwrap());
    let native = project().join("node_modules/.bin/codex");
    assert!(
        native.exists(),
        "Run make ci-deps to install the pinned native test client"
    );
    success(
        cli(root, &["candidate", "--codex", native.to_str().unwrap()])
            .output()
            .unwrap(),
    );
    success(
        cli(
            root,
            &["install-smoke", "--codex", native.to_str().unwrap()],
        )
        .output()
        .unwrap(),
    );
}
#[test]
fn cli_scaffold_requires_metadata_and_remains_unpublishable_until_completed() {
    let temporary = temp_root();
    let root = temporary.path();
    let output=success(cli(root,&["new-skill"]).env("NEW_SKILL_NAME","test-workflow").env("NEW_SKILL_DESCRIPTION","Explain a complete useful outcome when the reader needs help with verified evidence.").env("NEW_SKILL_CATEGORY","Test").output().unwrap());
    assert!(String::from_utf8_lossy(&output.stdout).contains("Complete instructions"));
    assert!(
        root.join("plugins/test-workflow/skills/test-workflow/SKILL.md")
            .is_file()
    );
    assert!(
        !cli(root, &["validate", "--allow-pending-publish"])
            .output()
            .unwrap()
            .status
            .success()
    );
}
#[test]
fn cli_releases_enforce_conventional_scope_and_publish_immutable_history() {
    let temporary = temp_root();
    let root = temporary.path();
    initialized(root);
    fs::write(root.join("README.md"), "Initial").unwrap();
    let base = commit(root, "docs: initialise");
    copy_skill(root);
    let head = commit(root, "feat(publish-skill): add workflow");
    success(
        cli(
            root,
            &[
                "commits",
                &base,
                &head,
                "--pull-request-title",
                "feat(publish-skill): add workflow",
            ],
        )
        .output()
        .unwrap(),
    );
    success(
        cli(root, &["pr-check"])
            .env("BASE", &base)
            .env("HEAD", &head)
            .env("PR_TITLE", "feat(publish-skill): add workflow")
            .output()
            .unwrap(),
    );
    success(
        cli(
            root,
            &[
                "release-plan",
                &base,
                &head,
                "--apply",
                "--tag-versions-only",
                "--output",
                "build/release-plan.json",
            ],
        )
        .current_dir(root)
        .output()
        .unwrap(),
    );
    let remote = temp_root();
    git(remote.path(), &["init", "--bare"]);
    git(
        root,
        &["remote", "add", "origin", remote.path().to_str().unwrap()],
    );
    success(
        cli(root, &["release-publish"])
            .env("SOURCE_HEAD", &head)
            .output()
            .unwrap(),
    );
    assert!(git(root, &["tag", "--list", "skill/*"]).contains("skill/publish-skill/v1.0.0"));
    // Mirror the accepted source tip into main, then prepare from the release marker.
    git(
        root,
        &["push", "origin", &format!("{head}:refs/heads/main")],
    );
    git(root, &["fetch", "origin"]);
    let outputs = root.join("step-output");
    success(
        cli(root, &["release-prepare"])
            .env("GITHUB_OUTPUT", &outputs)
            .output()
            .unwrap(),
    );
    assert!(
        fs::read_to_string(outputs)
            .unwrap()
            .contains("source_head=")
    );
    let summary = root.join("summary");
    success(
        cli(
            root,
            &[
                "rollback-reference",
                "--tag",
                "skill/publish-skill/v1.0.0",
                "--reason",
                "Verified reference test",
            ],
        )
        .env("GITHUB_STEP_SUMMARY", &summary)
        .output()
        .unwrap(),
    );
    assert!(
        fs::read_to_string(summary)
            .unwrap()
            .contains("Verified reference test")
    );
}
#[test]
fn plan_contents_never_escape_and_noop_baselines_use_no_pricing_run() {
    let temporary = temp_root();
    let root = temporary.path();
    fs::write(root.join("input.tfplan"), "fixture").unwrap();
    let tools = fake(
        root,
        "terraform",
        r#"printf '%s' '{"private":"must-not-print","resource_changes":[{"mode":"managed","change":{"actions":["update"]}}]}'"#,
    );
    let file = root.join("outputs");
    let mut command = cli(
        root,
        &[
            "plan-summary",
            "--plan",
            root.join("input.tfplan").to_str().unwrap(),
        ],
    );
    with_tools(&mut command, &tools);
    let output = success(command.env("GITHUB_OUTPUT", &file).output().unwrap());
    assert_eq!(fs::read_to_string(file).unwrap(), "aws_changes=true\n");
    assert!(!String::from_utf8_lossy(&output.stdout).contains("must-not-print"));
    let output = success(cli(root, &["cost-baseline"]).output().unwrap());
    assert!(String::from_utf8_lossy(&output.stdout).contains("no pricing run"));
    let output = success(
        cli(root, &["cost-baseline"])
            .env("AWS_DEPLOYMENT_CHANGED", "true")
            .output()
            .unwrap(),
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("token missing"));
    assert!(
        !cli(root, &["cost-pr"])
            .env_remove("GITHUB_EVENT_PATH")
            .output()
            .unwrap()
            .status
            .success()
    );
}
#[test]
fn owner_setup_uses_private_temporary_input_and_rejects_wrong_account() {
    let temporary = temp_root();
    let root = temporary.path();
    let key = Command::new("openssl")
        .args(["genrsa", "2048"])
        .output()
        .unwrap();
    assert!(key.status.success());
    let path = root.join("owner-app.pem");
    fs::write(&path, &key.stdout).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let tools = fake(
        root,
        "aws",
        r#"if [ "$1" = sts ]; then printf '426770175389\n'; else printf 'stored\n'; fi"#,
    );
    let mut command = cli(
        root,
        &[
            "submission-app-store",
            "--app-id",
            "1",
            "--installation-id",
            "2",
            "--private-key",
            path.to_str().unwrap(),
        ],
    );
    with_tools(&mut command, &tools);
    let result = success(command.output().unwrap());
    assert!(!String::from_utf8_lossy(&result.stdout).contains("PRIVATE KEY"));
    fake(root, "aws", "printf '000000000000\\n'");
    let mut command = cli(
        root,
        &[
            "submission-app-store",
            "--app-id",
            "1",
            "--installation-id",
            "2",
            "--private-key",
            path.to_str().unwrap(),
        ],
    );
    with_tools(&mut command, &tools);
    assert!(!command.output().unwrap().status.success());
}
#[test]
fn signed_vendor_archives_extract_one_regular_executable_and_reject_tampering() {
    use std::io::Write;
    let temporary = temp_root();
    let gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let mut archive = tar::Builder::new(gzip);
    let mut header = tar::Header::new_gnu();
    header.set_size(4);
    header.set_mode(0o755);
    header.set_cksum();
    archive
        .append_data(&mut header, "infracost-ci", b"test".as_slice())
        .unwrap();
    let gzip = archive.into_inner().unwrap();
    let bytes = gzip.finish().unwrap();
    let checksum = format!("{:x}", Sha256::digest(&bytes));
    let target = temporary.path().join("tool");
    assert!(costs::extract_archive(b"tampered", &checksum, &target).is_err());
    costs::extract_archive(&bytes, &checksum, &target).unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"test");
    assert_eq!(
        target.metadata().unwrap().permissions().mode() & 0o777,
        0o700
    );
    for os in ["linux", "macos"] {
        for arch in ["x86_64", "aarch64"] {
            assert_eq!(costs::archive_target(os, arch).unwrap().1.len(), 64);
        }
    }
    assert!(costs::archive_target("other", "x86_64").is_err());
    let mut file = tempfile::NamedTempFile::new().unwrap();
    file.write_all(b"not a credential").unwrap();
}

#[test]
fn deploy_uses_reviewed_plan_and_cleanup_requires_verified_current_and_previous() {
    let temporary = temp_root();
    let root = temporary.path();
    fs::create_dir_all(root.join("build")).unwrap();
    let current = format!("server/{}.zip", "a".repeat(64));
    let previous = format!("server/{}.zip", "b".repeat(64));
    let stale = format!("server/{}.zip", "c".repeat(64));
    let outputs = serde_json::json!({"artifact_bucket":{"value":"fixture-bucket"},"artifact_key":{"value":current}});
    source::write(&root.join("outputs.json"), &outputs).unwrap();
    source::write(&root.join("objects.json"),&serde_json::json!({"Contents":[{"Key":current},{"Key":previous},{"Key":stale},{"Key":"server/unrelated-not-a-release"}]})).unwrap();
    let tools = fake(
        root,
        "terraform",
        r#"case "$2" in
plan) printf 'fixture' > build/infra.tfplan ;;
show) printf '%s' '{"resource_changes":[{"mode":"managed","change":{"actions":["create"]}}]}' ;;
apply) test "$4" = ../build/infra.tfplan; printf 'applied' > applied ;;
output) cat outputs.json ;;
*) exit 1 ;;
esac"#,
    );
    fake(
        root,
        "aws",
        r#"if [ "$1" = freetier ]; then printf '%s' '{"accountId":"426770175389","accountPlanType":"FREE","accountPlanStatus":"ACTIVE"}'; elif [ "$2" = list-objects-v2 ]; then cat objects.json; elif [ "$2" = delete-object ]; then printf '%s\n' "$*" >> deleted; else exit 1; fi"#,
    );
    let mut command = cli(root, &["deploy"]);
    with_tools(&mut command, &tools);
    success(command.output().unwrap());
    assert!(root.join("applied").is_file());
    let mut command = cli(
        root,
        &["rollback-artifacts", "--previous-key", &previous, "--apply"],
    );
    with_tools(&mut command, &tools);
    assert!(!command.output().unwrap().status.success());
    assert!(!root.join("deleted").exists());
    source::write(&root.join("build/deployment-verified.json"), &outputs).unwrap();
    for apply in [false, true] {
        let mut args = vec!["rollback-artifacts", "--previous-key", previous.as_str()];
        if apply {
            args.push("--apply");
        }
        let mut command = cli(root, &args);
        with_tools(&mut command, &tools);
        let result = success(command.output().unwrap());
        let value: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(value["superseded"], serde_json::json!([stale]));
        assert_eq!(root.join("deleted").exists(), apply);
    }
    let removed = fs::read_to_string(root.join("deleted")).unwrap();
    assert!(removed.contains(&stale));
    assert!(!removed.contains(&previous));
    assert!(!removed.contains(&current));
    for keep in [&current, "server/missing.zip"] {
        let mut command = cli(root, &["rollback-artifacts", "--previous-key", keep]);
        with_tools(&mut command, &tools);
        assert!(!command.output().unwrap().status.success());
    }
}

#[test]
fn secret_scanning_is_confined_and_cached_native_tools_need_no_download() {
    let temporary = temp_root();
    let root = temporary.path();
    initialized(root);
    fs::write(root.join("README.md"), "No sensitive data\n").unwrap();
    fs::write(root.join("binary.png"), [0xff, 0x00, 0xaa]).unwrap();
    for (folder, binary) in [
        ("ruff-0.17.6", "ruff"),
        ("zig-0.17.1", "zig"),
        ("ripsecrets-0.1.11/bin", "ripsecrets"),
    ] {
        let path = root.join("build/tools").join(folder);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join(binary), "#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(path.join(binary), fs::Permissions::from_mode(0o755)).unwrap();
    }
    for args in [
        &["secret-check"][..],
        &["install-ruff"][..],
        &["install-zig"][..],
    ] {
        success(cli(root, args).output().unwrap());
    }
    // A recognised fixture in a temporary repository must fail without echoing its value.
    let credential = format!("ghp_{}", "a".repeat(36));
    fs::write(root.join("bad.txt"), &credential).unwrap();
    let result = cli(root, &["secret-check"]).output().unwrap();
    assert!(!result.status.success());
    assert!(!String::from_utf8_lossy(&result.stderr).contains(&credential));
}

#[test]
fn native_tool_archives_reject_links_missing_executables_and_overwrites() {
    use marketplace_maintainer::operations;
    fn gzip(entries: &[(&str, tar::EntryType)]) -> Vec<u8> {
        let gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        let mut archive = tar::Builder::new(gzip);
        for (path, kind) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(*kind);
            header.set_size(if kind.is_file() { 4 } else { 0 });
            header.set_mode(0o755);
            if kind.is_symlink() {
                header.set_link_name("/outside").unwrap();
            }
            header.set_cksum();
            archive
                .append_data(
                    &mut header,
                    path,
                    if kind.is_file() {
                        b"test".as_slice()
                    } else {
                        b""
                    },
                )
                .unwrap();
        }
        archive.into_inner().unwrap().finish().unwrap()
    }
    for os in ["linux", "macos"] {
        for arch in ["aarch64", "x86_64"] {
            assert_eq!(operations::zig_target(os, arch).unwrap().2.len(), 64);
        }
    }
    assert!(operations::zig_target("unknown", "x86_64").is_err());
    assert!(operations::zig_target("linux", "unknown").is_err());
    for entries in [
        vec![("pkg/README", tar::EntryType::Regular)],
        vec![("pkg/ruff", tar::EntryType::Symlink)],
    ] {
        let temporary = temp_root();
        assert!(operations::unpack_ruff(temporary.path(), &gzip(&entries)).is_err());
    }
    let temporary = temp_root();
    let folder = temporary.path().join("ruff");
    let data = gzip(&[
        ("pkg/README", tar::EntryType::Regular),
        ("pkg/ruff", tar::EntryType::Regular),
    ]);
    operations::unpack_ruff(&folder, &data).unwrap();
    assert_eq!(fs::read(folder.join("ruff")).unwrap(), b"test");
    assert!(operations::unpack_ruff(&folder, &data).is_err());
    // Use the native tar format for the actual cross-compiler extraction boundary.
    let fixture = temporary.path().join("pkg");
    fs::create_dir(&fixture).unwrap();
    fs::write(fixture.join("zig"), "fixture").unwrap();
    let tar = temporary.path().join("fixture.tar.xz");
    success(
        Command::new("tar")
            .args([
                "-cJf",
                tar.to_str().unwrap(),
                "-C",
                temporary.path().to_str().unwrap(),
                "pkg",
            ])
            .output()
            .unwrap(),
    );
    let target = temporary.path().join("zig-extracted");
    operations::unpack_zig(&target, &fs::read(tar).unwrap()).unwrap();
    assert_eq!(fs::read_to_string(target.join("zig")).unwrap(), "fixture");
    assert!(operations::unpack_zig(&temporary.path().join("bad"), b"invalid archive").is_err());
}

#[test]
fn deployed_cost_baseline_uses_only_dedicated_vendor_environment_and_redacts_failures() {
    let temporary = temp_root();
    let root = temporary.path();
    let folder = root.join("build/tools/infracost-ci-2.1.12");
    fs::create_dir_all(&folder).unwrap();
    let vendor = folder.join("infracost-ci");
    fs::write(&vendor,"#!/bin/sh\nset -eu\ntest \"$1\" = scan\ntest -z \"${AWS_SECRET_ACCESS_KEY:-}\"\ntest -z \"${GITHUB_TOKEN:-}\"\ntest \"${GITHUB_REF_TYPE:-}\" = branch\ntest \"${INFRACOST_CLI_AUTHENTICATION_TOKEN:-}\" = fixture\n").unwrap();
    fs::set_permissions(&vendor, fs::Permissions::from_mode(0o755)).unwrap();
    let output = success(
        cli(root, &["cost-baseline"])
            .env("AWS_DEPLOYMENT_CHANGED", "true")
            .env("INFRACOST_CLI_AUTHENTICATION_TOKEN", "fixture")
            .env("GITHUB_REF_TYPE", "branch")
            .env("AWS_SECRET_ACCESS_KEY", "must-not-propagate")
            .env("GITHUB_TOKEN", "must-not-propagate")
            .output()
            .unwrap(),
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("one pricing run"));
    fs::write(vendor, "#!/bin/sh\nprintf 'fixture' >&2\nexit 1\n").unwrap();
    let output = cli(root, &["cost-baseline"])
        .env("AWS_DEPLOYMENT_CHANGED", "true")
        .env("INFRACOST_CLI_AUTHENTICATION_TOKEN", "fixture")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!String::from_utf8_lossy(&output.stderr).contains("fixture"));
    initialized(root);
    fs::create_dir_all(root.join("infra")).unwrap();
    fs::write(root.join("infra/main.tf"), "# fixture").unwrap();
    commit(root, "chore: test inputs");
    let (_, _, fingerprint) = costs::pricing_inputs(root, root, root).unwrap();
    assert!(fingerprint.starts_with("<!-- infracost-inputs:"));
    let tree = git(root, &["rev-parse", "HEAD:infra"]);
    assert_eq!(fingerprint.matches(tree.trim()).count(), 2);
    let data = b"verified fixture";
    let checksum = format!("{:x}", Sha256::digest(data));
    install::verify_download(data, &checksum, 100).unwrap();
    assert!(install::verify_download(data, &checksum, 1).is_err());
    assert!(install::verify_download(b"tampered", &checksum, 100).is_err());
}

#[test]
fn verification_http_client_preserves_challenge_bounds_bodies_and_sends_no_query_credentials() {
    use marketplace_maintainer::operations::{HttpsProbe, Probe};
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let task = std::thread::spawn(move || {
        for (index, stream) in listener.incoming().take(3).enumerate() {
            let mut stream = stream.unwrap();
            let mut buffer = [0; 4096];
            let count = stream.read(&mut buffer).unwrap();
            let input = String::from_utf8_lossy(&buffer[..count]);
            if index == 0 {
                assert!(input.starts_with("POST /mcp HTTP/1.1"));
                assert!(input.contains("authorization: Bearer fixture-token"));
                assert!(!input.contains("?"));
                assert!(input.contains("application/json"));
            }
            let body = if index == 2 {
                "x".repeat(65537)
            } else {
                "{}".into()
            };
            write!(stream,"HTTP/1.1 401 Unauthorized\r\nContent-Length: {}\r\nWWW-Authenticate: Bearer resource_metadata=fixture\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        }
    });
    let probe = HttpsProbe(
        reqwest::blocking::Client::builder()
            .no_proxy()
            .build()
            .unwrap(),
    );
    let url = format!("http://{address}/mcp");
    let response = probe.request("POST", &url, Some("fixture-token")).unwrap();
    assert_eq!(response.status, 401);
    assert!(response.headers["www-authenticate"].contains("resource_metadata"));
    probe.request("GET", &url, None).unwrap();
    assert!(probe.request("GET", &url, None).is_err());
    task.join().unwrap();
    let strict = HttpsProbe(
        reqwest::blocking::Client::builder()
            .https_only(true)
            .build()
            .unwrap(),
    );
    assert!(strict.request("GET", &url, None).is_err());
    let client = reqwest::blocking::Client::new();
    let request = costs::repository_request(
        &client,
        "fixture-token",
        "issues/10/comments",
        "POST",
        Some(&serde_json::json!({"body":"safe report"})),
    )
    .unwrap();
    assert_eq!(
        request.url().as_str(),
        "https://api.github.com/repos/stephenlclarke/codex-marketplace/issues/10/comments"
    );
    assert_eq!(request.headers()["authorization"], "Bearer fixture-token");
    assert!(
        costs::repository_request(&client, "fixture-token", "../other-repo", "GET", None).is_err()
    );
    let request =
        costs::repository_request(&client, "fixture-token", "issues/10/comments", "GET", None)
            .unwrap();
    assert!(request.body().is_none());
}

#[test]
fn first_release_preparation_bootstraps_from_main_without_an_existing_release_branch() {
    let temporary = temp_root();
    let root = temporary.path();
    initialized(root);
    copy_skill(root);
    let head = commit(root, "feat(publish-skill): add initial source");
    let remote = temp_root();
    git(remote.path(), &["init", "--bare"]);
    git(
        root,
        &["remote", "add", "origin", remote.path().to_str().unwrap()],
    );
    git(root, &["push", "origin", "HEAD:refs/heads/main"]);
    let file = root.join("outputs");
    success(
        cli(root, &["release-prepare"])
            .env("GITHUB_OUTPUT", &file)
            .output()
            .unwrap(),
    );
    let output = fs::read_to_string(file).unwrap();
    assert!(output.contains(&format!("source_head={head}")));
    assert!(output.contains("release_prepared=true"));
    let plan = source::load(&root.join("build/release-plan.json")).unwrap();
    assert_eq!(plan["bootstrap"], true);
    source::validate(root, false).unwrap();
}
