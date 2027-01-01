mod codex_market;
mod marketplace;
mod package;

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
    InvalidMarketplace,
    InvalidPackage,
    Invalid,
    TooLarge,
    ReadFailed,
    TooMany,
    Duplicate,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PluginImportInput {
    MarketplaceDirectory {
        root: String,
    },
    Directory {
        root: String,
        native: Option<NativeProvider>,
    },
    Ready {
        document: String,
    },
    ClaudeManifest {
        document: String,
    },
    TooLarge,
    ReadFailed,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NativeProvider {
    Codex,
    Claude,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PluginInventory {
    SharedMarketplace {
        name: String,
        entries: Vec<package::SharedEntry>,
    },
    ClaudeInstalled {
        entries: Vec<Installation>,
    },
    Portable(package::Package),
    Codex(package::Codex),
    CodexMarketplace {
        name: String,
        entries: Vec<codex_market::Listing>,
    },
    Ready {
        imported_at: Option<u64>,
        entries: Vec<PluginEntry>,
    },
    Declared {
        manifest: ClaudeManifest,
    },
    Marketplace {
        name: String,
        entries: Vec<marketplace::Listing>,
    },
    Invalid {
        problem: ImportProblem,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ClaudeManifest {
    pub name: String,
    pub version: Option<String>,
    pub skills: usize,
    pub commands: usize,
    pub agents: usize,
    pub hooks: usize,
    pub mcp_servers: usize,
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
    #[serde(flatten)]
    other: serde_json::Map<String, serde_json::Value>,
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

#[derive(Deserialize)]
#[serde(untagged)]
enum CodexDocument {
    Inventory(ExportInventory),
    Marketplace(codex_market::Marketplace),
}

fn parse(document: &str) -> Result<PluginInventory, ImportProblem> {
    if document.len() > MAX_IMPORT_BYTES {
        return Err(ImportProblem::TooLarge);
    }
    let export = match serde_json::from_str(document).map_err(|_| ImportProblem::Invalid)? {
        CodexDocument::Marketplace(market) => return market.inspect(),
        CodexDocument::Inventory(export) => export,
    };
    if ["name", "plugins", "$schema"]
        .iter()
        .any(|key| export.other.contains_key(*key))
    {
        return Err(ImportProblem::Invalid);
    }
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
    Ok(PluginInventory::Ready {
        imported_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|duration| duration.as_secs()),
        entries,
    })
}

#[derive(Deserialize)]
#[serde(untagged)]
enum PathDeclaration {
    Path(String),
    Paths(Vec<String>),
}

fn count_paths(
    value: Option<PathDeclaration>,
    valid: impl Fn(&str) -> bool,
) -> Result<usize, ImportProblem> {
    let paths = match value {
        None => return Ok(0),
        Some(PathDeclaration::Path(path)) => vec![path],
        Some(PathDeclaration::Paths(paths)) => paths,
    };
    if paths.iter().any(|path| !valid(path)) {
        return Err(ImportProblem::Invalid);
    }
    Ok(paths.len())
}

fn safe_path_declaration(path: &str) -> bool {
    path.starts_with("./")
        && path.len() <= 8192
        && !path.chars().any(char::is_control)
        && !path.split(['/', '\\']).any(|part| part == "..")
        && !path.contains('\\')
}

struct UniqueDeclarations<V>(std::collections::BTreeMap<String, V>);

impl<'de, V: Deserialize<'de>> Deserialize<'de> for UniqueDeclarations<V> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor<V>(std::marker::PhantomData<V>);
        impl<'de, V: Deserialize<'de>> serde::de::Visitor<'de> for Visitor<V> {
            type Value = UniqueDeclarations<V>;
            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("declarations with unique names")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut entries = std::collections::BTreeMap::new();
                while let Some((key, value)) = map.next_entry::<String, V>()? {
                    if entries.insert(key, value).is_some() {
                        return Err(serde::de::Error::custom("duplicate declaration"));
                    }
                }
                Ok(UniqueDeclarations(entries))
            }
        }
        deserializer.deserialize_map(Visitor(std::marker::PhantomData))
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum InlineDeclaration {
    Path(String),
    Entries(UniqueDeclarations<serde_json::Value>),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ComponentDeclaration {
    Single(InlineDeclaration),
    Multiple(Vec<InlineDeclaration>),
}

fn count_components(
    value: Option<ComponentDeclaration>,
    path_valid: impl Fn(&str) -> bool,
    inline_entry_valid: impl Fn(&serde_json::Value) -> bool,
) -> Result<usize, ImportProblem> {
    let declarations = match value {
        None => return Ok(0),
        Some(ComponentDeclaration::Single(entry)) => vec![entry],
        Some(ComponentDeclaration::Multiple(entries)) => entries,
    };
    declarations
        .into_iter()
        .try_fold(0usize, |count, entry| match entry {
            InlineDeclaration::Path(path) if path_valid(&path) => Ok(count + 1),
            InlineDeclaration::Entries(UniqueDeclarations(entries))
                if entries
                    .iter()
                    .all(|(name, value)| safe_identifier(name) && inline_entry_valid(value)) =>
            {
                Ok(count + entries.len())
            }
            _ => Err(ImportProblem::Invalid),
        })
}

#[derive(Deserialize)]
#[serde(untagged)]
enum CommandDeclaration {
    Paths(PathDeclaration),
    Entries(UniqueDeclarations<InlineCommand>),
}

#[derive(Deserialize)]
struct InlineCommand {
    #[serde(default, deserialize_with = "optional_field")]
    source: Option<String>,
    #[serde(default, deserialize_with = "optional_field")]
    content: Option<String>,
}

fn count_commands(commands: Option<CommandDeclaration>) -> Result<usize, ImportProblem> {
    match commands {
        None => Ok(0),
        Some(CommandDeclaration::Paths(paths)) => count_paths(Some(paths), safe_path_declaration),
        Some(CommandDeclaration::Entries(UniqueDeclarations(entries))) => {
            if entries.iter().any(|(name, entry)| {
                !safe_identifier(name)
                    || match (&entry.source, &entry.content) {
                        (Some(source), None) => !safe_path_declaration(source),
                        (None, Some(_)) => false,
                        _ => true,
                    }
            }) {
                return Err(ImportProblem::Invalid);
            }
            Ok(entries.len())
        }
    }
}

fn optional_field<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeManifestInput {
    name: String,
    #[serde(default, deserialize_with = "optional_field")]
    version: Option<String>,
    #[serde(default, deserialize_with = "optional_field")]
    skills: Option<PathDeclaration>,
    #[serde(default, deserialize_with = "optional_field")]
    commands: Option<CommandDeclaration>,
    #[serde(default, deserialize_with = "optional_field")]
    agents: Option<PathDeclaration>,
    #[serde(default, deserialize_with = "optional_field")]
    hooks: Option<ComponentDeclaration>,
    #[serde(default, deserialize_with = "optional_field")]
    mcp_servers: Option<ComponentDeclaration>,
    #[serde(rename = "$schema", default, deserialize_with = "optional_field")]
    schema: Option<String>,
    #[serde(flatten)]
    other: serde_json::Map<String, serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ClaudeDocument {
    Installed(Vec<InstalledRow>),
    Marketplace(marketplace::Marketplace),
    Plugin(ClaudeManifestInput),
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum InstallationScope {
    User,
    Project,
    Local,
    Managed,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstalledRow {
    id: String,
    scope: InstallationScope,
    project_path: Option<String>,
    version: String,
    enabled: bool,
    project_enabled: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Installation {
    pub id: String,
    pub scope: InstallationScope,
    pub project: Option<usize>,
    pub version: String,
    pub enabled: bool,
    pub project_enabled: Option<bool>,
}

fn inspect_installed(rows: Vec<InstalledRow>) -> Result<PluginInventory, ImportProblem> {
    if rows.len() > MAX_ENTRIES {
        return Err(ImportProblem::TooMany);
    }
    let mut projects = std::collections::HashMap::new();
    let mut seen = HashSet::new();
    let mut entries = Vec::with_capacity(rows.len());
    for row in rows {
        if !row
            .id
            .split_once('@')
            .is_some_and(|(name, market)| safe_identifier(name) && safe_identifier(market))
            || !safe_version(&row.version)
        {
            return Err(ImportProblem::Invalid);
        }
        // Project numbers are scoped to this export. Paths never leave the parser.
        let project = match (row.scope, row.project_path) {
            (InstallationScope::Local | InstallationScope::Project, Some(path))
                if !path.trim().is_empty() =>
            {
                let next = projects.len() + 1;
                Some(*projects.entry(path).or_insert(next))
            }
            (InstallationScope::User | InstallationScope::Managed, None) => None,
            _ => return Err(ImportProblem::Invalid),
        };
        if !seen.insert((row.id.clone(), row.scope, project)) {
            return Err(ImportProblem::Duplicate);
        }
        entries.push(Installation {
            id: row.id,
            scope: row.scope,
            project,
            version: row.version,
            enabled: row.enabled,
            project_enabled: row.project_enabled,
        });
    }
    Ok(PluginInventory::ClaudeInstalled { entries })
}

fn inspect_claude(document: &str) -> Result<PluginInventory, ImportProblem> {
    if document.len() > MAX_IMPORT_BYTES {
        return Err(ImportProblem::TooLarge);
    }
    match serde_json::from_str(document).map_err(|_| ImportProblem::Invalid)? {
        ClaudeDocument::Installed(rows) => inspect_installed(rows),
        ClaudeDocument::Marketplace(market) => market.inspect(),
        ClaudeDocument::Plugin(plugin) => Ok(PluginInventory::Declared {
            manifest: plugin.inspect()?,
        }),
    }
}

impl ClaudeManifestInput {
    fn inspect(self) -> Result<ClaudeManifest, ImportProblem> {
        if !safe_identifier(&self.name)
            || self
                .version
                .as_deref()
                .is_some_and(|version| !safe_version(version))
            || self
                .schema
                .as_deref()
                .is_some_and(|schema| schema.contains("agent-plugins.org"))
            || [
                "installed",
                "available",
                "plugins",
                "extensions",
                "owner",
                "source",
                "installedByDefault",
                "policy",
            ]
            .iter()
            .any(|key| self.other.contains_key(*key))
        {
            return Err(ImportProblem::Invalid);
        }
        let manifest = ClaudeManifest {
            name: self.name,
            version: self.version,
            skills: count_paths(self.skills, |path| {
                path == "." || safe_path_declaration(path)
            })?,
            commands: count_commands(self.commands)?,
            agents: count_paths(self.agents, |path| {
                safe_path_declaration(path) && path.ends_with(".md")
            })?,
            hooks: count_components(
                self.hooks,
                |path| safe_path_declaration(path) && path.ends_with(".json"),
                |entry| {
                    entry.as_array().is_some_and(|items| {
                        !items.is_empty()
                            && items.iter().all(|group| {
                                group
                                    .get("hooks")
                                    .and_then(serde_json::Value::as_array)
                                    .is_some_and(|handlers| {
                                        !handlers.is_empty()
                                            && handlers.iter().all(|handler| {
                                                handler
                                                    .get("type")
                                                    .and_then(serde_json::Value::as_str)
                                                    .is_some_and(|kind| !kind.is_empty())
                                            })
                                    })
                            })
                    })
                },
            )?,
            mcp_servers: count_components(
                self.mcp_servers,
                |path| {
                    (safe_path_declaration(path)
                        && [".json", ".mcpb", ".dxt"]
                            .iter()
                            .any(|suffix| path.ends_with(suffix)))
                        || (path.starts_with("https://")
                            && path.len() <= 8192
                            && !path.chars().any(char::is_control)
                            && [".mcpb", ".dxt"]
                                .iter()
                                .any(|suffix| path.ends_with(suffix)))
                },
                |entry| entry.is_object(),
            )?,
        };
        if [
            manifest.skills,
            manifest.commands,
            manifest.agents,
            manifest.hooks,
            manifest.mcp_servers,
        ]
        .iter()
        .sum::<usize>()
            > MAX_ENTRIES
        {
            return Err(ImportProblem::TooMany);
        }
        Ok(manifest)
    }
}

pub(crate) fn import_input(input: &PluginImportInput) -> PluginInventory {
    match input {
        PluginImportInput::MarketplaceDirectory { root } => {
            package::marketplace(root).unwrap_or(PluginInventory::Invalid {
                problem: ImportProblem::InvalidMarketplace,
            })
        }
        PluginImportInput::Directory { root, native } => {
            package::inspect(root, *native).unwrap_or(PluginInventory::Invalid {
                problem: ImportProblem::InvalidPackage,
            })
        }
        PluginImportInput::Ready { document } => import(document),
        PluginImportInput::ClaudeManifest { document } => {
            inspect_claude(document).unwrap_or_else(|problem| PluginInventory::Invalid { problem })
        }
        PluginImportInput::TooLarge => PluginInventory::Invalid {
            problem: ImportProblem::TooLarge,
        },
        PluginImportInput::ReadFailed => PluginInventory::Invalid {
            problem: ImportProblem::ReadFailed,
        },
    }
}

fn import(document: &str) -> PluginInventory {
    parse(document).unwrap_or_else(|problem| PluginInventory::Invalid { problem })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_claude_rows_keep_scope_without_forwarding_configuration() {
        let project = serde_json::json!({"id":"atlas@catalog","scope":"project","version":"1.2.0","enabled":true,"projectEnabled":false,"projectPath":"/private-one","installPath":"/private-install","mcpServers":{"tools":{"command":"private-command"}}});
        let mut other = project.clone();
        other["projectPath"] = serde_json::json!("/private-two");
        let import = |rows: Vec<serde_json::Value>| {
            import_input(&PluginImportInput::ClaudeManifest {
                document: serde_json::to_string(&rows).unwrap(),
            })
        };
        let result = import(vec![project.clone(), other.clone()]);
        assert!(!serde_json::to_string(&result).unwrap().contains("private-"));
        let PluginInventory::ClaudeInstalled { entries } = result else {
            panic!()
        };
        assert_ne!(entries[0].project, entries[1].project);
        assert!(entries[0].enabled && entries[0].project_enabled == Some(false));
        assert_eq!(
            import(vec![project.clone(), project]),
            PluginInventory::Invalid {
                problem: ImportProblem::Duplicate
            }
        );
        other["projectPath"] = serde_json::Value::Null;
        assert_eq!(
            import(vec![other]),
            PluginInventory::Invalid {
                problem: ImportProblem::Invalid
            }
        );
    }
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
    fn inspects_claude_manifest_without_disclosing_or_loading_components() {
        let document = json!({
            "name": "fixture-plugin", "version":"1.2.3",
            "skills":["./fixture-private-skill", "./other-skill"],
            "commands":{"status":{"source":"./fixture-private-command.md"}},
            "agents":"./fixture-private-agent.md",
            "hooks":["./fixture-private-hooks.json", {"PostToolUse":[{"hooks":[{"type":"command","command":"fixture-private-executable"}]}]}],
            "mcpServers":{"server":{"command":"fixture-private-executable","env":{"SECRET":"fixture-private-token"}}}
        });
        let inventory = import_input(&PluginImportInput::ClaudeManifest {
            document: document.to_string(),
        });
        assert_eq!(
            inventory,
            PluginInventory::Declared {
                manifest: ClaudeManifest {
                    name: "fixture-plugin".into(),
                    version: Some("1.2.3".into()),
                    skills: 2,
                    commands: 1,
                    agents: 1,
                    hooks: 2,
                    mcp_servers: 1,
                }
            }
        );
        let rendered = serde_json::to_string(&inventory).unwrap();
        assert!(!rendered.contains("fixture-private"));
        assert!(!rendered.contains("installed"));
        assert!(!rendered.contains("enabled"));
        for document in [
            r#"{"name":"fixture","commands":{"a":{"source":"./a.md","content":"secret"}}}"#,
            r#"{"name":"fixture","skills":false}"#,
            r#"{"name":"fixture","skills":null}"#,
            r#"{"name":"fixture","commands":{"status":{"content":"a"},"status":{"content":"b"}}}"#,
            r#"{"name":"fixture","commands":{"status":{"content":"a","content":"b"}}}"#,
            r#"{"name":"fixture","hooks":{"PostToolUse":[{}]}}"#,
            r#"{"name":"fixture","hooks":{"PostToolUse":[{"hooks":[{"type":"command"}]}],"PostToolUse":[{"hooks":[{"type":"command"}]}]}}"#,
            r#"{"name":"fixture","agents":"./../escape.md"}"#,
            r#"{"name":"fixture","commands":[{"a":{"content":"x"}}]}"#,
            r#"{"name":"fixture","installed":[],"available":[]}"#,
            r#"{"name":"fixture","plugins":[]}"#,
            r#"{"name":"fixture","$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json"}"#,
            r#"{"name":"fixture","name":"duplicate"}"#,
        ] {
            assert_eq!(
                import_input(&PluginImportInput::ClaudeManifest {
                    document: document.into()
                }),
                PluginInventory::Invalid {
                    problem: ImportProblem::Invalid
                }
            );
        }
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
