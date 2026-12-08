//! One bounded shared-skill proposal per PR. Merge authority stays with the owner.

use std::{
    collections::BTreeMap,
    path::Path,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::Mutex;

use crate::{auth::Principal, icons, rate_limit::RateLimit};

const REPOSITORY: &str = "stephenlclarke/codex-marketplace";
pub const DISCLAIMER: &str = "This is one shared marketplace backed by a public repository. Skills, descriptions, icons and PR discussions are public. Never submit personal details, credentials or confidential material. Each skill retains its explicitly stated licence; the platform uses Apache 2.0.";

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Licence {
    /// The skill's existing or explicitly selected SPDX licence identifier.
    pub identifier: String,
    /// Full licence text, including any required copyright and attribution notices.
    pub text: String,
}

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UploadedFile {
    pub download_url: String,
    pub file_id: String,
    pub mime_type: Option<String>,
    pub file_name: Option<String>,
}

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Submission {
    pub name: String,
    /// Markdown instructions, without YAML frontmatter. Never include credentials or personal details.
    pub instructions: String,
    pub description: Option<String>,
    /// Only shared is supported. Never silently convert a private request.
    pub visibility: Option<String>,
    pub licence: Option<Licence>,
    /// Choose default, url or upload. An explicit default choice assigns varied monochrome artwork.
    pub icon_choice: Option<String>,
    pub icon_url: Option<String>,
    /// Base64-encoded PNG, JPEG or WebP bytes when the client supports direct transfer.
    pub icon_base64: Option<String>,
    /// An attachment passed by the client's supported file input.
    pub icon_file: Option<UploadedFile>,
    /// Full separate icon licence and attribution, if its terms differ from the skill.
    pub icon_licence: Option<String>,
    pub acknowledge_public: Option<bool>,
    pub confirm_rights: Option<bool>,
}

#[derive(Serialize, JsonSchema)]
pub struct SubmissionResult {
    pub status: &'static str,
    pub message: String,
    pub missing_fields: Vec<&'static str>,
    pub pull_request_url: Option<String>,
}

impl SubmissionResult {
    pub fn unavailable() -> Self {
        Self {status:"unavailable",message:"Submissions are not enabled until the owner installs the submission GitHub App and grants submitter permission.".into(),missing_fields:vec![],pull_request_url:None}
    }
}

pub struct Proposals {
    app: GitHubApp,
    limits: RateLimit,
    serial: Mutex<()>,
}

impl Proposals {
    pub fn load(path: &Path) -> Result<Arc<Self>> {
        Self::from_bytes(&std::fs::read(path)?)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Arc<Self>> {
        if bytes.len() > 16_384 {
            bail!("submission App configuration is too large");
        }
        let config: AppConfig = serde_json::from_slice(bytes)?;
        Ok(Arc::new(Self {
            app: GitHubApp::new(config)?,
            limits: RateLimit::new(3, 1024),
            serial: Mutex::new(()),
        }))
    }

    pub async fn submit(
        &self,
        principal: &Principal,
        input: Submission,
    ) -> Result<SubmissionResult> {
        if !self.limits.allow(&principal.subject) {
            bail!("submission limit reached; try again later");
        }
        // Read the current allowlist from protected main on every request, including retries.
        let token = self.app.installation_token().await?;
        let acl = self
            .app
            .api(
                "GET",
                "/contents/.marketplace/submitters.json?ref=main",
                &token,
                None,
            )
            .await?;
        let bytes = STANDARD.decode(acl["content"].as_str().unwrap_or("").replace('\n', ""))?;
        let policy: Submitters = serde_json::from_slice(&bytes)?;
        let subject = format!("{:x}", Sha256::digest(principal.subject.as_bytes()));
        if !policy.enabled || !policy.subject_sha256.contains(&subject) {
            bail!("current identity is not authorised to submit skills");
        }
        let missing = input.validate()?;
        if !missing.is_empty() {
            return Ok(SubmissionResult {
                status: "needs_input",
                message: format!("Supply or confirm the missing fields. {DISCLAIMER}"),
                missing_fields: missing,
                pull_request_url: None,
            });
        }
        let _serial = self
            .serial
            .try_lock()
            .map_err(|_| anyhow::anyhow!("another submission is in progress; retry shortly"))?;
        let files = input.files().await?;
        let identity_and_content = serde_json::to_vec(&(&subject, &files))?;
        let digest = format!("{:x}", Sha256::digest(identity_and_content));
        let branch = format!("submission/{digest}");
        let existing = self.app.find_pr(&token, &branch).await?;
        let (url, status) = if let Some(existing) = existing {
            existing
        } else {
            (
                self.app
                    .open_pr(&token, &input.name, &branch, files, &digest)
                    .await?,
                "pending_review",
            )
        };
        Ok(SubmissionResult {
            status,
            message: format!(
                "Proposal state: {status}. A PR URL does not prove publication. Only the owner may merge; publishing runs after that merge. Confirm published content through a fresh marketplace lookup."
            ),
            missing_fields: vec![],
            pull_request_url: Some(url),
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Submitters {
    enabled: bool,
    subject_sha256: Vec<String>,
}

impl Submission {
    fn validate(&self) -> Result<Vec<&'static str>> {
        if self.name.len() > 64 || !crate::catalogue::valid_identifier(&self.name) {
            bail!("skill name must be at most 64 characters of lowercase kebab-case");
        }
        let substantive = self
            .instructions
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .collect::<Vec<_>>()
            .join(" ");
        if substantive.chars().count() < 80
            || self.instructions.len() > 65_536
            || self.instructions.starts_with("---")
            || self
                .instructions
                .contains("Replace this sentence with the outcome the skill should produce.")
            || self.instructions.contains(
                "Replace this list with the actions, checks and decisions Codex should follow.",
            )
        {
            bail!("supply 80 to 65536 bytes of instructions without YAML frontmatter");
        }
        if self.visibility.as_deref().is_some_and(|v| v != "shared") {
            bail!("only shared skills are supported; private submissions are unavailable");
        }
        if let Some(value) = &self.description
            && (value.chars().count() < 40
                || value.len() > 512
                || value.chars().any(char::is_control))
        {
            bail!("description must be one line of 40 to 512 characters");
        }
        if let Some(licence) = &self.licence
            && (licence.identifier.is_empty()
                || licence.identifier.len() > 100
                || !licence
                    .identifier
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-+.".contains(&b))
                || licence.text.len() < 100
                || licence.text.len() > 32_768)
        {
            bail!("supply a licence identifier and its full text (100 to 32768 bytes)");
        }
        let sources = usize::from(self.icon_url.is_some())
            + usize::from(self.icon_base64.is_some())
            + usize::from(self.icon_file.is_some());
        match self.icon_choice.as_deref() {
            Some("default") if sources == 0 => {}
            Some("url") if self.icon_url.is_some() && sources == 1 => {}
            Some("upload") if self.icon_url.is_none() && sources == 1 => {}
            None if sources == 0 => {}
            _ => bail!("choose exactly one supported icon source: default, url or upload"),
        }
        if self
            .icon_licence
            .as_ref()
            .is_some_and(|text| text.len() > 32_768)
        {
            bail!("icon licence is too large");
        }
        // A first pass rejects common credential material before any public Git write.
        // CI's independent secret scanner and owner review remain required.
        // Scan only text that enters the public skill. Opaque image bytes and
        // temporary attachment URLs are not published and can match by chance.
        let text = [
            Some(self.name.as_str()),
            Some(self.instructions.as_str()),
            self.description.as_deref(),
            self.licence
                .as_ref()
                .map(|licence| licence.identifier.as_str()),
            self.licence.as_ref().map(|licence| licence.text.as_str()),
            self.icon_licence.as_deref(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n");
        for marker in [
            "PRIVATE KEY-----",
            "AKIA",
            "ASIA",
            "ghp_",
            "github_pat_",
            "ghs_",
            "xoxb-",
            "xoxp-",
            "sk-proj-",
        ] {
            if text.contains(marker) {
                bail!("possible credential material detected; remove it before submission");
            }
        }
        let mut missing = Vec::new();
        if self
            .description
            .as_ref()
            .is_none_or(|text| text.trim().is_empty())
        {
            missing.push("description");
        }
        if self.visibility.is_none() {
            missing.push("visibility: shared");
        }
        if self.licence.is_none() {
            missing.push("licence identifier and full text");
        }
        if self.icon_choice.is_none() {
            missing.push("icon choice");
        }
        if self.acknowledge_public != Some(true) {
            missing.push("acknowledge_public");
        }
        if self.confirm_rights != Some(true) {
            missing.push("confirm_rights");
        }
        Ok(missing)
    }

    async fn files(&self) -> Result<BTreeMap<String, Vec<u8>>> {
        let description = self
            .description
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("missing description"))?;
        let licence = self
            .licence
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("missing licence"))?;
        let root = format!("plugins/{0}/skills/{0}", self.name);
        let mut files = BTreeMap::new();
        let quoted = |text: &str| serde_json::to_string(text).unwrap_or_default();
        let skill = format!(
            "---\nname: {}\ndescription: {}\nlicense: {}\n---\n\n{}\n",
            self.name,
            quoted(description),
            quoted(&licence.identifier),
            self.instructions.trim()
        );
        files.insert(format!("{root}/SKILL.md"), skill.into_bytes());
        files.insert(format!("{root}/LICENSE"), licence.text.as_bytes().to_vec());
        if let Some(text) = &self.icon_licence {
            files.insert(
                format!("{root}/assets/ICON-LICENSE"),
                text.as_bytes().to_vec(),
            );
        }
        let (icon_name, icon) = self.icon().await?;
        files.insert(format!("{root}/assets/{icon_name}"), icon);
        let short = description.chars().take(64).collect::<String>();
        let agent = format!(
            "interface:\n  display_name: {}\n  short_description: {}\n  default_prompt: {}\n  icon_small: {}\n  icon_large: {}\n",
            quoted(&self.name.replace('-', " ")),
            quoted(&short),
            quoted(&format!("Use ${} for the user's request.", self.name)),
            quoted(&format!("./assets/{icon_name}")),
            quoted(&format!("./assets/{icon_name}"))
        );
        files.insert(format!("{root}/agents/openai.yaml"), agent.into_bytes());
        let mut capability = format!("Apply the {} workflow", self.name);
        if capability == short {
            capability = "Use the supplied instructions for a matching request".into();
        }
        let publisher = format!(
            "category: Shared Skills\ncapabilities:\n  - {}\n  - {}\n",
            quoted(&short),
            quoted(&capability)
        );
        files.insert(format!("{root}/publisher.yaml"), publisher.into_bytes());
        Ok(files)
    }

    async fn icon(&self) -> Result<(&'static str, Vec<u8>)> {
        match self.icon_choice.as_deref() {
            Some("default") => {
                let data = icons::default_icon(&self.name);
                let bytes = STANDARD.decode(
                    data.split_once(',')
                        .ok_or_else(|| anyhow::anyhow!("invalid default icon"))?
                        .1,
                )?;
                Ok(("icon.svg", bytes))
            }
            Some("url") => Ok((
                "icon.png",
                icons::download(
                    self.icon_url
                        .as_deref()
                        .ok_or_else(|| anyhow::anyhow!("missing icon URL"))?,
                )
                .await?,
            )),
            Some("upload") => {
                let image = if let Some(file) = &self.icon_file {
                    icons::download(&file.download_url).await?
                } else {
                    let data = self
                        .icon_base64
                        .as_deref()
                        .ok_or_else(|| anyhow::anyhow!("missing image bytes"))?;
                    if data.len() > (icons::MAX_ICON_BYTES * 4 / 3) + 4 {
                        bail!("icon upload is too large");
                    }
                    let bytes = STANDARD.decode(data)?;
                    tokio::task::spawn_blocking(move || icons::normalise(&bytes)).await??
                };
                Ok(("icon.png", image))
            }
            _ => bail!("missing icon choice"),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AppConfig {
    app_id: u64,
    installation_id: u64,
    private_key: String,
}

struct GitHubApp {
    config: AppConfig,
    key: EncodingKey,
    client: reqwest::Client,
    base: String,
}

impl GitHubApp {
    fn new(config: AppConfig) -> Result<Self> {
        if config.app_id == 0 || config.installation_id == 0 {
            bail!("invalid submission App configuration");
        }
        let key = EncodingKey::from_rsa_pem(config.private_key.as_bytes())?;
        let client = reqwest::Client::builder()
            .https_only(true)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(5))
            .user_agent("marketplace-submission")
            .build()?;
        Ok(Self {
            config,
            key,
            client,
            base: "https://api.github.com".into(),
        })
    }

    async fn request(
        &self,
        method: &str,
        path: &str,
        token: &str,
        body: Option<Value>,
    ) -> Result<Value> {
        let mut request = self
            .client
            .request(method.parse()?, format!("{}{path}", self.base))
            .bearer_auth(token)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28");
        if let Some(body) = body {
            request = request.json(&body);
        }
        let mut response = request
            .send()
            .await
            .map_err(|_| anyhow::anyhow!("GitHub connection failed"))?;
        if !response.status().is_success() {
            bail!(
                "GitHub rejected the proposal operation ({})",
                response.status().as_u16()
            );
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            if bytes.len() + chunk.len() > 1 << 20 {
                bail!("GitHub response is too large");
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(serde_json::from_slice(&bytes)?)
    }

    async fn api(
        &self,
        method: &str,
        path: &str,
        token: &str,
        body: Option<Value>,
    ) -> Result<Value> {
        self.request(method, &format!("/repos/{REPOSITORY}{path}"), token, body)
            .await
    }

    async fn installation_token(&self) -> Result<String> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        let jwt = encode(
            &Header::new(Algorithm::RS256),
            &json!({"iat":now.saturating_sub(30),"exp":now+300,"iss":self.config.app_id}),
            &self.key,
        )?;
        let result=self.request("POST",&format!("/app/installations/{}/access_tokens",self.config.installation_id),&jwt,Some(json!({"repositories":["codex-marketplace"],"permissions":{"contents":"write","pull_requests":"write"}}))).await?;
        result["token"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| anyhow::anyhow!("GitHub did not issue an installation token"))
    }

    async fn find_pr(&self, token: &str, branch: &str) -> Result<Option<(String, &'static str)>> {
        let result = self
            .api(
                "GET",
                &format!("/pulls?state=all&head=stephenlclarke:{branch}&per_page=1"),
                token,
                None,
            )
            .await?;
        let items = result
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("invalid PR response"))?;
        let Some(pr) = items.first() else {
            return Ok(None);
        };
        let url = pr["html_url"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("missing proposal URL"))?
            .to_owned();
        let status = if !pr["merged_at"].is_null() {
            "merged"
        } else if pr["state"] == "closed" {
            "closed"
        } else {
            "pending_review"
        };
        Ok(Some((url, status)))
    }

    async fn open_pr(
        &self,
        token: &str,
        name: &str,
        branch: &str,
        files: BTreeMap<String, Vec<u8>>,
        digest: &str,
    ) -> Result<String> {
        let head = self.api("GET", "/git/ref/heads/main", token, None).await?;
        let parent = head["object"]["sha"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("missing main revision"))?;
        let commit = self
            .api("GET", &format!("/git/commits/{parent}"), token, None)
            .await?;
        let tree = commit["tree"]["sha"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("missing main tree"))?;
        let original = self
            .api(
                "GET",
                &format!("/git/trees/{tree}?recursive=1"),
                token,
                None,
            )
            .await?;
        if original["truncated"] == true {
            bail!("repository tree exceeds safe submission inspection");
        }
        let entries = original["tree"]
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("invalid main tree"))?;
        let prefix = format!("plugins/{name}/");
        if entries.iter().any(|entry| {
            entry["path"]
                .as_str()
                .is_some_and(|path| path.starts_with(&prefix))
        }) {
            bail!(
                "this skill already exists; updates require owner review outside the add-skill tool"
            );
        }
        let mut entries = Vec::new();
        for (path, bytes) in files {
            let blob = self
                .api(
                    "POST",
                    "/git/blobs",
                    token,
                    Some(json!({"content":STANDARD.encode(bytes),"encoding":"base64"})),
                )
                .await?;
            let sha = blob["sha"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("missing blob revision"))?;
            entries.push(json!({"path":path,"mode":"100644","type":"blob","sha":sha}));
        }
        let tree = self
            .api(
                "POST",
                "/git/trees",
                token,
                Some(json!({"base_tree":tree,"tree":entries})),
            )
            .await?;
        let title = format!("feat({name}): add shared skill");
        let commit = self
            .api(
                "POST",
                "/git/commits",
                token,
                Some(json!({"message":title,"tree":tree["sha"],"parents":[parent]})),
            )
            .await?;
        // A failed PR creation leaves only a non-main proposal branch. Retrying can reuse it.
        let reference = self
            .api(
                "POST",
                "/git/refs",
                token,
                Some(json!({"ref":format!("refs/heads/{branch}"),"sha":commit["sha"]})),
            )
            .await;
        if reference.is_err() {
            let existing = self
                .api("GET", &format!("/git/ref/heads/{branch}"), token, None)
                .await?;
            let existing_sha = existing["object"]["sha"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("missing proposal revision"))?;
            let existing_commit = self
                .api("GET", &format!("/git/commits/{existing_sha}"), token, None)
                .await?;
            if existing_commit["tree"]["sha"] != tree["sha"] {
                bail!(
                    "proposal branch exists with different content; owner intervention is required"
                );
            }
        }
        let pr=self.api("POST","/pulls",token,Some(json!({"title":title,"head":branch,"base":"main","body":format!("Shared skill submission. The submitter acknowledged public publication and confirmed rights to the included licence and icon. Full licence text and any icon attribution are included in the skill directory.\n\nOwner review and passing checks are required. Submission digest: `{digest}`.\n\n{DISCLAIMER}")}))).await?;
        pr["html_url"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| anyhow::anyhow!("GitHub did not return a PR URL"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, extract::State, http::Method, routing::any};
    use std::sync::Mutex as StdMutex;

    fn proposal() -> Submission {
        Submission {
            name:"test-skill".into(),instructions:"Inspect the supplied evidence. Explain the result and identify any remaining gaps. Ask for missing input before proceeding.".into(),
            description:Some("Review supplied evidence and explain any remaining gaps.".into()),visibility:Some("shared".into()),
            licence:Some(Licence{identifier:"MIT".into(),text:"A full supplied licence and attribution notice. ".repeat(5)}),
            icon_choice:Some("default".into()),icon_url:None,icon_base64:None,icon_file:None,icon_licence:None,
            acknowledge_public:Some(true),confirm_rights:Some(true),
        }
    }

    #[tokio::test]
    async fn canonical_files_include_the_full_licence_icon_and_notices() {
        let mut input = proposal();
        input.icon_licence = Some("Separate icon licence".into());
        assert!(input.validate().unwrap().is_empty());
        let files = input.files().await.unwrap();
        assert_eq!(files.len(), 6);
        assert!(
            files
                .keys()
                .all(|path| path.starts_with("plugins/test-skill/skills/test-skill/"))
        );
        assert_eq!(
            files["plugins/test-skill/skills/test-skill/LICENSE"],
            input.licence.unwrap().text.as_bytes()
        );
        assert_eq!(
            files["plugins/test-skill/skills/test-skill/assets/ICON-LICENSE"],
            b"Separate icon licence"
        );
        let skill =
            String::from_utf8(files["plugins/test-skill/skills/test-skill/SKILL.md"].clone())
                .unwrap();
        assert!(skill.contains("license: \"MIT\""));
        assert!(files.contains_key("plugins/test-skill/skills/test-skill/assets/icon.svg"));
    }

    #[test]
    fn missing_metadata_is_requested_and_unconfirmed_or_private_input_cannot_publish() {
        let mut input = proposal();
        input.description = None;
        input.visibility = None;
        input.licence = None;
        input.icon_choice = None;
        input.acknowledge_public = None;
        input.confirm_rights = Some(false);
        assert_eq!(input.validate().unwrap().len(), 6);
        input.visibility = Some("personal".into());
        assert!(input.validate().is_err());
        for name in ["../main", "a/b", "-a", "A", "", &"a".repeat(65)] {
            let mut input = proposal();
            input.name = name.into();
            assert!(input.validate().is_err());
        }
        for instructions in [
            "short".into(),
            "---\nmalicious metadata".repeat(8),
            "a".repeat(65_537),
        ] {
            let mut input = proposal();
            input.instructions = instructions;
            assert!(input.validate().is_err());
        }
        for description in [
            "short".into(),
            "a".repeat(513),
            "A long enough description that contains a\nnewline".into(),
        ] {
            let mut input = proposal();
            input.description = Some(description);
            assert!(input.validate().is_err());
        }
        for identifier in ["", "../MIT", "MIT OR Apache-2.0"] {
            let mut input = proposal();
            input.licence.as_mut().unwrap().identifier = identifier.into();
            assert!(input.validate().is_err());
        }
        for text in ["short".into(), "a".repeat(32_769)] {
            let mut input = proposal();
            input.licence.as_mut().unwrap().text = text;
            assert!(input.validate().is_err());
        }
        let mut input = proposal();
        input.instructions.push_str(" ghp_examplecredential");
        assert!(input.validate().is_err());
        let mut input = proposal();
        input.icon_licence = Some("a".repeat(32_769));
        assert!(input.validate().is_err());
        let mut input = proposal();
        input.icon_url = Some("https://example.com/icon.png".into());
        assert!(input.validate().is_err());
        assert_eq!(SubmissionResult::unavailable().status, "unavailable");
    }

    #[tokio::test]
    async fn uploads_are_normalised_and_unsafe_or_ambiguous_icon_inputs_fail() {
        let mut input = proposal();
        input.icon_choice = Some("upload".into());
        input.icon_base64 = Some("invalid-base64".into());
        assert!(input.icon().await.is_err());
        input.icon_base64 = Some(STANDARD.encode(b"<svg onload='evil()'/>"));
        assert!(input.icon().await.is_err());
        input.icon_base64 = Some("a".repeat((icons::MAX_ICON_BYTES * 4 / 3) + 5));
        assert!(input.icon().await.is_err());
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(2, 2)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        input.icon_base64 = Some(STANDARD.encode(png.get_ref()));
        assert!(input.validate().unwrap().is_empty());
        assert_eq!(input.icon().await.unwrap().0, "icon.png");
        input.icon_base64 = None;
        input.icon_file = Some(UploadedFile {
            download_url: "https://127.0.0.1/a".into(),
            file_id: "file-example".into(),
            mime_type: None,
            file_name: None,
        });
        assert!(input.icon().await.is_err());
        input.icon_file = None;
        input.icon_choice = Some("url".into());
        input.icon_url = Some("http://127.0.0.1/a".into());
        assert!(input.validate().is_ok());
        assert!(input.icon().await.is_err());
        input.icon_choice = Some("unknown".into());
        assert!(input.validate().is_err());
        assert!(input.icon().await.is_err());
        input.icon_choice = None;
        input.icon_url = None;
        assert!(input.icon().await.is_err());
    }

    #[derive(Clone, Default)]
    struct FakeGitHub {
        requests: Arc<StdMutex<Vec<(String, Value)>>>,
        deny: bool,
        existing: bool,
        existing_skill: bool,
        fail_ref: bool,
        fail_path: Option<String>,
    }

    async fn github(
        State(state): State<FakeGitHub>,
        method: Method,
        uri: axum::http::Uri,
        body: axum::body::Bytes,
    ) -> (axum::http::StatusCode, axum::Json<Value>) {
        let path = uri.path();
        let body = if body.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&body).unwrap()
        };
        state
            .requests
            .lock()
            .unwrap()
            .push((format!("{method} {uri}"), body));
        if state.fail_path.as_deref() == Some(path)
            || (state.fail_ref && path.ends_with("/git/refs"))
        {
            return (
                axum::http::StatusCode::UNPROCESSABLE_ENTITY,
                axum::Json(json!({"error":"rejected"})),
            );
        }
        let value = if path.ends_with("/access_tokens") {
            json!({"token":"test-installation-credential"})
        } else if path.ends_with("/contents/.marketplace/submitters.json") {
            let subjects = if state.deny {
                vec![]
            } else {
                vec![format!("{:x}", Sha256::digest(b"test-subject"))]
            };
            json!({"content":STANDARD.encode(serde_json::to_vec(&json!({"enabled":true,"subject_sha256":subjects})).unwrap())})
        } else if path.ends_with("/pulls") && method == Method::GET {
            if state.existing {
                json!([{"html_url":"https://github.com/stephenlclarke/codex-marketplace/pull/1"}])
            } else {
                json!([])
            }
        } else if path.ends_with("/pulls") {
            json!({"html_url":"https://github.com/stephenlclarke/codex-marketplace/pull/1"})
        } else if path.contains("/git/ref/heads/") {
            json!({"object":{"sha":"parent"}})
        } else if path.contains("/git/commits/") {
            json!({"tree":{"sha":if state.fail_ref{"proposed-tree"}else{"base-tree"}}})
        } else if path.contains("/git/trees/") {
            json!({"tree":if state.existing_skill{json!([{"path":"plugins/test-skill/skills/test-skill/SKILL.md"}])}else{json!([])},"truncated":false})
        } else if path.ends_with("/git/trees") {
            json!({"sha":"proposed-tree"})
        } else {
            json!({"sha":"object-sha"})
        };
        (axum::http::StatusCode::OK, axum::Json(value))
    }

    fn app_config() -> AppConfig {
        static KEY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        let pem = KEY.get_or_init(|| {
            let output = std::process::Command::new("openssl")
                .args(["genrsa", "-traditional", "2048"])
                .output()
                .unwrap();
            assert!(output.status.success());
            String::from_utf8(output.stdout).unwrap()
        });
        AppConfig {
            app_id: 1,
            installation_id: 2,
            private_key: pem.clone(),
        }
    }

    async fn backend(state: FakeGitHub) -> (Proposals, tokio::task::JoinHandle<()>) {
        let app = Router::new()
            .route("/{*path}", any(github))
            .with_state(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let mut app = GitHubApp::new(app_config()).unwrap();
        app.client = reqwest::Client::builder().no_proxy().build().unwrap();
        app.base = format!("http://{address}");
        (
            Proposals {
                app,
                limits: RateLimit::new(3, 1024),
                serial: Mutex::new(()),
            },
            server,
        )
    }
    fn principal() -> Principal {
        Principal {
            subject: "test-subject".into(),
            username: "reader".into(),
            client_id: "test-client".into(),
        }
    }

    #[tokio::test]
    async fn github_submission_checks_current_permission_and_creates_only_one_skill_pr() {
        for state in [
            FakeGitHub::default(),
            FakeGitHub {
                fail_ref: true,
                ..Default::default()
            },
        ] {
            let requests = state.requests.clone();
            let (backend, server) = backend(state).await;
            let result = backend.submit(&principal(), proposal()).await.unwrap();
            assert_eq!(result.status, "pending_review");
            assert!(result.pull_request_url.unwrap().ends_with("/pull/1"));
            let records = requests.lock().unwrap();
            let tree = records
                .iter()
                .find(|(path, _)| {
                    path.ends_with("POST /repos/stephenlclarke/codex-marketplace/git/trees")
                })
                .unwrap();
            let paths = tree.1["tree"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v["path"].as_str().unwrap())
                .collect::<Vec<_>>();
            assert_eq!(paths.len(), 5);
            assert!(paths.iter().any(|path| path.ends_with("/LICENSE")));
            assert!(
                paths
                    .iter()
                    .all(|path| path.starts_with("plugins/test-skill/skills/test-skill/"))
            );
            assert!(
                !records
                    .iter()
                    .any(|(path, _)| path.contains("/merge") || path.starts_with("PATCH"))
            );
            let token_request = &records[0].1;
            assert_eq!(
                token_request["permissions"],
                json!({"contents":"write","pull_requests":"write"})
            );
            server.abort();
        }
    }

    #[tokio::test]
    async fn denied_missing_retry_and_failure_paths_never_gain_merge_authority() {
        let (backend, server) = backend(FakeGitHub {
            deny: true,
            ..Default::default()
        })
        .await;
        assert!(backend.submit(&principal(), proposal()).await.is_err());
        server.abort();
        let (backend, server) = self::backend(FakeGitHub {
            existing: true,
            ..Default::default()
        })
        .await;
        let mut input = proposal();
        input.licence = None;
        assert_eq!(
            backend.submit(&principal(), input).await.unwrap().status,
            "needs_input"
        );
        assert_eq!(
            backend
                .submit(&principal(), proposal())
                .await
                .unwrap()
                .status,
            "pending_review"
        );
        assert!(backend.submit(&principal(), proposal()).await.is_ok());
        assert!(backend.submit(&principal(), proposal()).await.is_err());
        server.abort();
        let (backend, server) = self::backend(FakeGitHub {
            existing_skill: true,
            ..Default::default()
        })
        .await;
        assert!(backend.submit(&principal(), proposal()).await.is_err());
        server.abort();
        let (backend, server) = self::backend(FakeGitHub {
            fail_path: Some("/app/installations/2/access_tokens".into()),
            ..Default::default()
        })
        .await;
        assert!(backend.submit(&principal(), proposal()).await.is_err());
        server.abort();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("app.json");
        assert!(Proposals::load(&path).is_err());
        std::fs::write(&path, "{}").unwrap();
        assert!(Proposals::load(&path).is_err());
        std::fs::write(&path, "a".repeat(16_385)).unwrap();
        assert!(Proposals::load(&path).is_err());
        std::fs::write(
            &path,
            serde_json::to_vec(
                &json!({"app_id":1,"installation_id":2,"private_key":app_config().private_key}),
            )
            .unwrap(),
        )
        .unwrap();
        assert!(Proposals::load(&path).is_ok());
        assert!(
            GitHubApp::new(AppConfig {
                app_id: 0,
                installation_id: 0,
                private_key: String::new()
            })
            .is_err()
        );
    }
}
