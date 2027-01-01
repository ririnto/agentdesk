use super::{
    AuthPolicy, ImportProblem, InstallPolicy, MAX_ENTRIES, PluginInventory, SourceKind,
    optional_field, safe_identifier, safe_path_declaration, safe_version,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Marketplace {
    name: String,
    #[serde(default, deserialize_with = "optional_field")]
    owner: Option<super::marketplace::Owner>,
    #[serde(rename = "interface")]
    _interface: Option<serde_json::Map<String, serde_json::Value>>,
    plugins: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    name: String,
    #[serde(default, deserialize_with = "optional_field")]
    version: Option<String>,
    source: Source,
    #[serde(default)]
    policy: Policy,
}

#[derive(Default, Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
struct Policy {
    #[serde(default, deserialize_with = "optional_field")]
    installation: Option<InstallPolicy>,
    #[serde(default, deserialize_with = "optional_field")]
    authentication: Option<AuthPolicy>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Listing {
    name: String,
    source: SourceKind,
    version: Option<String>,
    policy: Policy,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Source {
    Path(String),
    Object(Origin),
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case", tag = "source")]
enum Origin {
    Local { path: String },
    Url { url: String, path: Option<String> },
    GitSubdir { url: String, path: String },
    Npm { package: String },
}

impl Source {
    fn kind(self) -> Result<SourceKind, ImportProblem> {
        let valid = |v: &str| !v.trim().is_empty() && !v.chars().any(char::is_control);
        Ok(match self {
            Self::Path(path) | Self::Object(Origin::Local { path })
                if path == "." || safe_path_declaration(&path) =>
            {
                SourceKind::Local
            }
            Self::Object(Origin::Url { url, path: None }) if valid(&url) => SourceKind::Git,
            Self::Object(
                Origin::Url {
                    url,
                    path: Some(path),
                }
                | Origin::GitSubdir { url, path },
            ) if valid(&url)
                && !path.starts_with('/')
                && safe_path_declaration(&format!("./{path}")) =>
            {
                SourceKind::GitSubdir
            }
            Self::Object(Origin::Npm { package }) if valid(&package) => SourceKind::Npm,
            _ => return Err(ImportProblem::Invalid),
        })
    }
}

impl Marketplace {
    pub(super) fn inspect(self) -> Result<PluginInventory, ImportProblem> {
        if !safe_identifier(&self.name) || self.owner.is_some_and(|owner| !owner.valid()) {
            return Err(ImportProblem::Invalid);
        }
        if self.plugins.len() > MAX_ENTRIES {
            return Err(ImportProblem::TooMany);
        }
        let mut seen = HashSet::new();
        let mut entries = Vec::new();
        for entry in self.plugins {
            if !safe_identifier(&entry.name)
                || entry.version.as_deref().is_some_and(|v| !safe_version(v))
            {
                return Err(ImportProblem::Invalid);
            }
            if !seen.insert(entry.name.clone()) {
                return Err(ImportProblem::Duplicate);
            }
            entries.push(Listing {
                name: entry.name,
                source: entry.source.kind()?,
                version: entry.version,
                policy: entry.policy,
            });
        }
        Ok(PluginInventory::CodexMarketplace {
            name: self.name,
            entries,
        })
    }
}
