use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use marketplace_maintainer::{self as maintain, costs, install, operations, release, source};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    about = "Owner-only marketplace maintenance; end users interact through MCP",
    version
)]
struct Cli {
    #[arg(long, default_value = ".", global = true)]
    root: PathBuf,
    #[command(subcommand)]
    command: Operation,
}
#[derive(Subcommand)]
enum Operation {
    Validate {
        #[arg(long)]
        allow_pending_publish: bool,
    },
    NativeContract {
        #[arg(long)]
        allow_pending_publish: bool,
    },
    Commits {
        base: String,
        head: String,
        #[arg(long)]
        pull_request_title: Option<String>,
        #[arg(long)]
        allow_generated_bootstrap: bool,
        #[arg(long)]
        allow_generated_release_commits: bool,
    },
    ReleasePlan {
        base: Option<String>,
        head: Option<String>,
        #[arg(long)]
        bootstrap: bool,
        #[arg(long)]
        apply: bool,
        #[arg(long)]
        tag_versions_only: bool,
        #[arg(long)]
        output: Option<PathBuf>,
    },
    ReleasePrepare,
    ReleasePublish,
    PrCheck,
    RollbackReference {
        #[arg(long, env = "SKILL_TAG")]
        tag: String,
        #[arg(long, env = "REASON")]
        reason: String,
    },
    NewSkill,
    Catalogue {
        #[arg(long)]
        output: PathBuf,
    },
    DeploymentCatalogue,
    Candidate {
        #[arg(long, default_value = "codex")]
        codex: PathBuf,
    },
    InstallSmoke {
        #[arg(long, default_value = "codex")]
        codex: PathBuf,
    },
    SecretCheck,
    InstallZig,
    InstallRuff,
    SubmissionAppStore {
        #[arg(long, env = "SUBMISSION_APP_ID")]
        app_id: u64,
        #[arg(long, env = "SUBMISSION_INSTALLATION_ID")]
        installation_id: u64,
        #[arg(long, env = "SUBMISSION_KEY_FILE")]
        private_key: PathBuf,
    },
    CostPr,
    CostBaseline,
    PlanSummary {
        #[arg(long, default_value = "build/infra.tfplan")]
        plan: PathBuf,
    },
    AwsVerify,
    Deploy,
    RollbackArtifacts {
        #[arg(long)]
        previous_key: String,
        #[arg(long)]
        apply: bool,
    },
}
fn execute(cli: Cli) -> Result<()> {
    let root = cli.root.canonicalize()?;
    match cli.command {
        Operation::Validate {
            allow_pending_publish,
        }
        | Operation::NativeContract {
            allow_pending_publish,
        } => {
            println!(
                "Validated {} skill(s)",
                source::validate(&root, allow_pending_publish)?
            );
        }
        Operation::Commits {
            base,
            head,
            pull_request_title,
            allow_generated_bootstrap,
            allow_generated_release_commits,
        } => release::check(
            &root,
            &base,
            &head,
            pull_request_title.as_deref(),
            allow_generated_bootstrap,
            allow_generated_release_commits,
        )?,
        Operation::ReleasePlan {
            base,
            head,
            bootstrap,
            apply,
            tag_versions_only,
            output,
        } => {
            ensure!(
                bootstrap == (base.is_none() && head.is_none()),
                "Use BASE HEAD or --bootstrap"
            );
            let range = if bootstrap {
                None
            } else {
                Some((
                    base.as_deref().context("Missing BASE")?,
                    head.as_deref().context("Missing HEAD")?,
                ))
            };
            let plan = release::prepare(&root, range, apply, tag_versions_only)?;
            let value = serde_json::to_value(plan)?;
            if let Some(path) = output {
                source::write(&path, &value)?;
            }
            println!("{}", serde_json::to_string_pretty(&value)?);
        }
        Operation::ReleasePrepare => operations::prepare_release(&root)?,
        Operation::ReleasePublish => operations::publish_release(&root)?,
        Operation::PrCheck => {
            release::check(
                &root,
                &maintain::env("BASE")?,
                &maintain::env("HEAD")?,
                Some(&maintain::env("PR_TITLE")?),
                false,
                false,
            )?;
        }
        Operation::RollbackReference { tag, reason } => operations::rollback(&root, &tag, &reason)?,
        Operation::NewSkill => release::new_skill(&root)?,
        Operation::Catalogue { output } => source::catalogue(&root, &output)?,
        Operation::DeploymentCatalogue => {
            install::candidate(&root, None, Some(&root.join("build/catalogue.json")))?
        }
        Operation::Candidate { codex } => install::candidate(&root, Some(&codex), None)?,
        Operation::InstallSmoke { codex } => install::smoke(&root, &codex)?,
        Operation::SecretCheck => operations::scan_secrets(&root)?,
        Operation::InstallZig => operations::install_zig(&root)?,
        Operation::InstallRuff => operations::install_ruff(&root)?,
        Operation::SubmissionAppStore {
            app_id,
            installation_id,
            private_key,
        } => operations::store_app(&root, app_id, installation_id, &private_key)?,
        Operation::CostPr => costs::pr(&root)?,
        Operation::CostBaseline => costs::baseline(&root)?,
        Operation::PlanSummary { plan } => costs::plan_summary(&root, &plan)?,
        Operation::AwsVerify => operations::verify_deployment(&root)?,
        Operation::Deploy => operations::deploy(&root)?,
        Operation::RollbackArtifacts {
            previous_key,
            apply,
        } => println!(
            "{}",
            operations::rollback_artifacts(&root, &previous_key, apply)?
        ),
    }
    Ok(())
}
fn main() -> std::process::ExitCode {
    match execute(Cli::parse()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Maintenance failed: {error:#}");
            std::process::ExitCode::FAILURE
        }
    }
}
