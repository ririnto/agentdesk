use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_IMPORT_BYTES: usize = 1024 * 1024;
const MAX_ENTRIES: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Remote,
    Local,
    Git,
    GitSubdir,
    Npm,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum InstallPolicy {
    NotAvailable,
    Available,
    InstalledByDefault,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AuthPolicy {
    OnInstall,
    OnUse,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PluginEntry {
    pub id: String,
    pub name: String,
    pub marketplace: String,
    pub version: Option<String>,
    pub installed: bool,
    pub enabled: bool,
    pub source: SourceKind,
    pub install_policy: InstallPolicy,
    pub auth_policy: AuthPolicy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportProblem {
    Invalid,
    TooLarge,
    ReadFailed,
    TooMany,
    Duplicate,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PluginImportInput {
    Ready { document: String },
    TooLarge,
    ReadFailed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PluginInventory {
    Ready {
        imported_at: Option<u64>,
        entries: Vec<PluginEntry>,
    },
    Invalid {
        problem: ImportProblem,
    },
}

// Source URLs, identifiers, and paths are validated but never returned to the renderer.
#[derive(Deserialize)]
#[serde(tag = "source", rename_all = "kebab-case")]
enum ExportSource {
    Remote { id: String },
    Local { path: String },
    Git { url: String },
    GitSubdir { url: String, path: String },
    Npm { package: String },
}

impl ExportSource {
    fn kind(self) -> Result<SourceKind, ImportProblem> {
        let valid = |value: &str| {
            !value.trim().is_empty() && value.len() <= 8192 && !value.chars().any(char::is_control)
        };
        Ok(match self {
            Self::Remote { id } if valid(&id) => SourceKind::Remote,
            Self::Local { path } if valid(&path) => SourceKind::Local,
            Self::Git { url } if valid(&url) => SourceKind::Git,
            Self::GitSubdir { url, path } if valid(&url) && valid(&path) => SourceKind::GitSubdir,
            Self::Npm { package } if valid(&package) => SourceKind::Npm,
            _ => return Err(ImportProblem::Invalid),
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExportEntry {
    plugin_id: String,
    name: String,
    marketplace_name: String,
    version: Option<String>,
    installed: bool,
    enabled: bool,
    source: ExportSource,
    install_policy: InstallPolicy,
    auth_policy: AuthPolicy,
}

#[derive(Deserialize)]
struct ExportInventory {
    installed: Vec<ExportEntry>,
    available: Vec<ExportEntry>,
}

pub(crate) fn safe_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value.bytes().any(|byte| byte.is_ascii_alphanumeric())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
}

pub(crate) fn safe_version(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.+".contains(&byte))
}

fn parse(document: &str) -> Result<Vec<PluginEntry>, ImportProblem> {
    if document.len() > MAX_IMPORT_BYTES {
        return Err(ImportProblem::TooLarge);
    }
    let export: ExportInventory =
        serde_json::from_str(document).map_err(|_| ImportProblem::Invalid)?;
    if export
        .installed
        .len()
        .saturating_add(export.available.len())
        > MAX_ENTRIES
    {
        return Err(ImportProblem::TooMany);
    }
    let mut ids = HashSet::new();
    let mut entries = Vec::new();
    for (expected_installed, group) in [(true, export.installed), (false, export.available)] {
        for entry in group {
            if !safe_identifier(&entry.name)
                || !safe_identifier(&entry.marketplace_name)
                || entry.plugin_id != format!("{}@{}", entry.name, entry.marketplace_name)
                || entry.installed != expected_installed
                || entry
                    .version
                    .as_deref()
                    .is_some_and(|value| !safe_version(value))
            {
                return Err(ImportProblem::Invalid);
            }
            if !ids.insert(entry.plugin_id.clone()) {
                return Err(ImportProblem::Duplicate);
            }
            entries.push(PluginEntry {
                id: entry.plugin_id,
                name: entry.name,
                marketplace: entry.marketplace_name,
                version: entry.version,
                installed: entry.installed,
                enabled: entry.enabled,
                source: entry.source.kind()?,
                install_policy: entry.install_policy,
                auth_policy: entry.auth_policy,
            });
        }
    }
    Ok(entries)
}

pub(crate) fn import_input(input: &PluginImportInput) -> PluginInventory {
    match input {
        PluginImportInput::Ready { document } => import(document),
        PluginImportInput::TooLarge => PluginInventory::Invalid {
            problem: ImportProblem::TooLarge,
        },
        PluginImportInput::ReadFailed => PluginInventory::Invalid {
            problem: ImportProblem::ReadFailed,
        },
    }
}

fn import(document: &str) -> PluginInventory {
    match parse(document) {
        Ok(entries) => PluginInventory::Ready {
            imported_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .ok()
                .map(|duration| duration.as_secs()),
            entries,
        },
        Err(problem) => PluginInventory::Invalid { problem },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn entry(name: &str, installed: bool, enabled: bool, source: Value) -> Value {
        json!({
            "pluginId": format!("{name}@fictional-market"),
            "name": name,
            "marketplaceName": "fictional-market",
            "version": "1.2.3",
            "installed": installed,
            "enabled": enabled,
            "source": source,
            "installPolicy": "AVAILABLE",
            "authPolicy": "ON_USE"
        })
    }

    #[test]
    fn imports_actual_cli_shape_and_discards_sensitive_source_details() {
        let source_secret = "https://user:secret@example.test/repo?token=secret";
        let document = json!({
            "installed": [
                entry("review", true, false, json!({"source":"git","url":source_secret})),
                entry("notes", true, true, json!({"source":"local","path":"/private/example"}))
            ],
            "available": [
                entry("search", false, true, json!({"source":"remote","id":"remote-secret"})),
                entry("format", false, false, json!({"source":"npm","package":"example"})),
                entry("lint", false, false, json!({"source":"git-subdir","url":source_secret,"path":"plugins/lint"}))
            ]
        });
        let inventory = import(&document.to_string());
        let PluginInventory::Ready {
            imported_at,
            entries,
        } = &inventory
        else {
            panic!("expected imported inventory");
        };
        assert!(imported_at.is_some());
        assert_eq!(
            entries
                .iter()
                .map(|entry| (
                    entry.name.as_str(),
                    entry.installed,
                    entry.enabled,
                    entry.source
                ))
                .collect::<Vec<_>>(),
            [
                ("review", true, false, SourceKind::Git),
                ("notes", true, true, SourceKind::Local),
                ("search", false, true, SourceKind::Remote),
                ("format", false, false, SourceKind::Npm),
                ("lint", false, false, SourceKind::GitSubdir),
            ]
        );
        let serialized = serde_json::to_string(&inventory).unwrap();
        for forbidden in [
            source_secret,
            "remote-secret",
            "/private/example",
            "plugins/lint",
        ] {
            assert!(!serialized.contains(forbidden));
        }
    }

    #[test]
    fn rejects_invalid_duplicate_oversized_and_conflicting_records() {
        let valid = entry(
            "review",
            true,
            true,
            json!({"source":"local","path":"/fixture"}),
        );
        let mut wrong = valid.clone();
        wrong["name"] = json!("other");
        let mut malicious = valid.clone();
        malicious["name"] = json!("review\u{202e}");
        let mut incomplete = valid.clone();
        incomplete["source"] = json!({"source":"git"});
        for document in [
            "{".to_owned(),
            json!({"installed":[]}).to_string(),
            json!({"installed":[wrong],"available":[]}).to_string(),
            json!({"installed":[malicious],"available":[]}).to_string(),
            json!({"installed":[incomplete],"available":[]}).to_string(),
            json!({"installed":[],"available":[valid.clone()]}).to_string(),
        ] {
            assert_eq!(
                import(&document),
                PluginInventory::Invalid {
                    problem: ImportProblem::Invalid
                }
            );
        }
        assert_eq!(
            import(&json!({"installed":[valid.clone(),valid],"available":[]}).to_string()),
            PluginInventory::Invalid {
                problem: ImportProblem::Duplicate
            }
        );
        assert_eq!(
            import(&" ".repeat(MAX_IMPORT_BYTES + 1)),
            PluginInventory::Invalid {
                problem: ImportProblem::TooLarge
            }
        );
        let many: Vec<_> = (0..=MAX_ENTRIES)
            .map(|index| {
                entry(
                    &format!("plugin-{index}"),
                    false,
                    false,
                    json!({"source":"remote","id":"fixture"}),
                )
            })
            .collect();
        assert_eq!(
            import(&json!({"installed":[],"available":many}).to_string()),
            PluginInventory::Invalid {
                problem: ImportProblem::TooMany
            }
        );
        assert!(
            matches!(import(r#"{"installed":[],"available":[]}"#), PluginInventory::Ready { entries, .. } if entries.is_empty())
        );
    }
}
