use super::{
    ClaudeManifest, ClaudeManifestInput, ImportProblem, MAX_ENTRIES, PluginInventory,
    optional_field, safe_identifier, safe_path_declaration,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Listing {
    source: SourceKind,
    manifest: ClaudeManifest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum SourceKind {
    Local,
    Github,
    Url,
    GitSubdir,
    Npm,
    Archive,
    Command,
}

#[derive(Deserialize)]
pub(super) struct Owner {
    name: String,
}

impl Owner {
    pub(super) fn valid(&self) -> bool {
        valid_text(&self.name)
    }
}

#[derive(Default, Deserialize)]
struct Metadata {
    #[serde(rename = "pluginRoot", default, deserialize_with = "optional_field")]
    plugin_root: Option<String>,
}

#[derive(Deserialize)]
struct Entry {
    source: Source,
    #[serde(flatten)]
    manifest: ClaudeManifestInput,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Source {
    Path(String),
    External(External),
}

#[derive(Deserialize)]
#[serde(tag = "source", rename_all = "kebab-case", deny_unknown_fields)]
enum External {
    Github {
        repo: String,
        r#ref: Option<String>,
        sha: Option<String>,
    },
    Url {
        url: String,
        r#ref: Option<String>,
        sha: Option<String>,
    },
    GitSubdir {
        url: String,
        path: String,
        r#ref: Option<String>,
        sha: Option<String>,
    },
    Npm {
        package: String,
        version: Option<String>,
        registry: Option<String>,
    },
    Archive {
        url: String,
        sha256: Option<String>,
    },
    Command {
        command: String,
        timeout: Option<u16>,
        mode: Option<String>,
    },
}

fn github(repo: &str) -> bool {
    repo.split_once('/')
        .is_some_and(|(owner, project)| safe_identifier(owner) && safe_identifier(project))
}

fn git_url(url: &str) -> bool {
    ["https://", "http://", "file://", "git@"]
        .iter()
        .any(|prefix| url.strip_prefix(prefix).is_some_and(valid_text))
}

fn valid_text(value: &str) -> bool {
    !value.trim().is_empty() && !value.chars().any(char::is_control)
}

fn git_revision(reference: Option<&str>, sha: Option<&str>) -> bool {
    reference.is_none_or(valid_text)
        && sha.is_none_or(|sha| {
            sha.len() == 40
                && sha
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        })
}

impl Source {
    fn kind(self, has_root: bool) -> Result<SourceKind, ImportProblem> {
        Ok(match self {
            Self::Path(path)
                if path == "."
                    || safe_path_declaration(&path)
                    || (has_root && safe_identifier(&path)) =>
            {
                SourceKind::Local
            }
            Self::External(external) => match external {
                External::Github { repo, r#ref, sha }
                    if github(&repo) && git_revision(r#ref.as_deref(), sha.as_deref()) =>
                {
                    SourceKind::Github
                }
                External::Url { url, r#ref, sha }
                    if git_url(&url) && git_revision(r#ref.as_deref(), sha.as_deref()) =>
                {
                    SourceKind::Url
                }
                External::GitSubdir {
                    url,
                    path,
                    r#ref,
                    sha,
                } if (github(&url) || git_url(&url))
                    && valid_text(&path)
                    && !path.starts_with('/')
                    && safe_path_declaration(&format!("./{path}"))
                    && git_revision(r#ref.as_deref(), sha.as_deref()) =>
                {
                    SourceKind::GitSubdir
                }
                External::Npm {
                    package,
                    version,
                    registry,
                } if valid_text(&package)
                    && version.as_deref().is_none_or(valid_text)
                    && registry.as_deref().is_none_or(valid_text) =>
                {
                    SourceKind::Npm
                }
                External::Archive { url, sha256 }
                    if url.strip_prefix("https://").is_some_and(valid_text)
                        && sha256.as_ref().is_none_or(|hash| {
                            hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())
                        }) =>
                {
                    SourceKind::Archive
                }
                External::Command {
                    command,
                    timeout,
                    mode,
                } if valid_text(&command)
                    && command.is_ascii()
                    && command.len() <= 500
                    && !command.contains("    ")
                    && timeout.is_none_or(|t| (1..=600).contains(&t))
                    && matches!(mode.as_deref(), None | Some("copy" | "link")) =>
                {
                    SourceKind::Command
                }
                _ => return Err(ImportProblem::Invalid),
            },
            _ => return Err(ImportProblem::Invalid),
        })
    }
}

#[derive(Deserialize)]
pub(super) struct Marketplace {
    name: String,
    owner: Owner,
    plugins: Vec<Entry>,
    #[serde(default)]
    metadata: Metadata,
    #[serde(rename = "$schema", default, deserialize_with = "optional_field")]
    schema: Option<String>,
    #[serde(flatten)]
    other: serde_json::Map<String, serde_json::Value>,
}

impl Marketplace {
    pub(super) fn inspect(self) -> Result<PluginInventory, ImportProblem> {
        if !safe_identifier(&self.name)
            || !self.name.starts_with(|c: char| c.is_ascii_alphanumeric())
            || self.name.contains("..")
            || !self.owner.valid()
            || self
                .schema
                .is_some_and(|schema| schema.contains("agent-plugins.org"))
            || self
                .metadata
                .plugin_root
                .as_deref()
                .is_some_and(|path| !safe_path_declaration(path))
            || [
                "installed",
                "available",
                "extensions",
                "source",
                "skills",
                "commands",
                "agents",
                "hooks",
                "mcpServers",
            ]
            .iter()
            .any(|key| self.other.contains_key(*key))
        {
            return Err(ImportProblem::Invalid);
        }
        if self.plugins.len() > MAX_ENTRIES {
            return Err(ImportProblem::TooMany);
        }
        let mut names = HashSet::new();
        let mut entries = Vec::new();
        for entry in self.plugins {
            if !entry
                .manifest
                .name
                .starts_with(|c: char| c.is_ascii_alphanumeric())
                || !matches!(
                    entry.manifest.hooks,
                    None | Some(super::ComponentDeclaration::Single(
                        super::InlineDeclaration::Entries(_)
                    ))
                )
            {
                return Err(ImportProblem::Invalid);
            }
            let source = entry.source.kind(self.metadata.plugin_root.is_some())?;
            let manifest = entry.manifest.inspect()?;
            if !names.insert(manifest.name.clone()) {
                return Err(ImportProblem::Duplicate);
            }
            entries.push(Listing { source, manifest });
        }
        Ok(PluginInventory::Marketplace {
            name: self.name,
            entries,
        })
    }
}
