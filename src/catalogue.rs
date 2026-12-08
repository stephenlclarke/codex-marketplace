use std::{collections::BTreeMap, io::Read};

use anyhow::{Result, bail};
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

const MAX_CATALOGUE_BYTES: u64 = 32 << 20;

/// A validated release snapshot; callers never supply filesystem paths.
#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub version: String,
    pub instructions: String,
    pub licence: crate::submissions::Licence,
    #[serde(default)]
    pub icon: Option<String>,
}

#[derive(Serialize, JsonSchema)]
pub struct Summary {
    pub name: String,
    pub description: String,
    pub version: String,
    pub licence: String,
    pub icon: String,
}

/// Sorted immutable content, shared across concurrent read-only requests.
pub struct Catalogue(BTreeMap<String, Skill>);

impl Catalogue {
    pub fn from_reader(source: impl Read) -> Result<Self> {
        let mut bytes = Vec::new();
        source
            .take(MAX_CATALOGUE_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_CATALOGUE_BYTES {
            bail!("catalogue is too large");
        }
        let skills: BTreeMap<String, Skill> = serde_json::from_slice(&bytes)?;
        for (name, skill) in &skills {
            if !valid_identifier(name)
                || name != &skill.name
                || skill.description.trim().is_empty()
                || skill.version.trim().is_empty()
                || skill.instructions.trim().is_empty()
                || skill.instructions.len() > 1024 * 1024
                || skill.licence.identifier.trim().is_empty()
                || skill.licence.identifier.len() > 100
                || skill.licence.text.len() < 100
                || skill.licence.text.len() > 32_768
            {
                bail!("catalogue contains an invalid skill");
            }
        }
        Ok(Self(skills))
    }

    pub fn list(&self) -> Vec<Summary> {
        self.0
            .values()
            .map(|skill| Summary {
                name: skill.name.clone(),
                description: skill.description.clone(),
                version: skill.version.clone(),
                licence: skill.licence.identifier.clone(),
                icon: skill
                    .icon
                    .clone()
                    .unwrap_or_else(|| crate::icons::default_icon(&skill.name)),
            })
            .collect()
    }

    pub fn get(&self, name: &str) -> Result<Skill, String> {
        self.0
            .get(name)
            .cloned()
            .map(|mut skill| {
                if skill.icon.is_none() {
                    skill.icon = Some(crate::icons::default_icon(&skill.name));
                }
                skill
            })
            .ok_or_else(|| "Unknown skill".to_owned())
    }
}

pub(crate) fn valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}
