use super::{
    ImportProblem, MAX_IMPORT_BYTES, PluginInventory, UniqueDeclarations, safe_identifier,
    safe_version,
};
use crate::{SkillEvidence, SkillProblem, SourceState, skills};
use cap_fs_ext::DirExt;
use cap_std::fs::Dir;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    io::{ErrorKind, Read},
    path::Path,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Package {
    name: String,
    version: Option<String>,
    schema: Schema,
    ignored_fields: usize,
    overlay: Option<Overlay>,
    skills: Option<Counts>,
    mcp: Option<Counts>,
    hooks: Option<Counts>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Codex {
    name: String,
    version: Option<String>,
    features: Vec<Feature>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Schema {
    #[serde(rename(
        serialize = "1.1.0",
        deserialize = "https://agent-plugins.org/schemas/1.1.0/plugin.schema.json"
    ))]
    Current,
    #[serde(rename(
        serialize = "1.0.0",
        deserialize = "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json"
    ))]
    Compatible,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "source", rename_all = "snake_case")]
enum Overlay {
    Inline { features: Vec<Feature> },
    Legacy { features: Vec<Feature> },
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Feature {
    Skills,
    Mcp,
    Apps,
    Hooks,
    Onboarding,
    Interface,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
struct Counts {
    declared: usize,
    skipped: usize,
}

#[derive(Deserialize)]
struct Manifest {
    #[serde(rename = "$schema")]
    schema: Schema,
    name: String,
    #[serde(default, deserialize_with = "super::optional_field")]
    version: Option<String>,
    #[serde(default = "empty_extensions")]
    extensions: UniqueDeclarations<UniqueDeclarations<Value>>,
    #[serde(flatten)]
    metadata: UniqueDeclarations<Value>,
}

fn empty_extensions() -> UniqueDeclarations<UniqueDeclarations<Value>> {
    UniqueDeclarations(Default::default())
}

fn metadata(manifest: &Manifest) -> Result<usize, ImportProblem> {
    let name = &manifest.name;
    if !(1..=64).contains(&name.len())
        || name.starts_with(['.', '-'])
        || name.ends_with(['.', '-'])
        || name.contains("..")
        || name.contains("--")
        || !name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b".-".contains(&b))
        || manifest.extensions.0.keys().any(|key| {
            !key.contains('.')
                || key.split('.').any(|label| {
                    label.is_empty()
                        || !label
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                })
        })
    {
        return Err(ImportProblem::Invalid);
    }
    let mut ignored = 0;
    for (key, value) in &manifest.metadata.0 {
        let valid = match key.as_str() {
            "author" => value.as_object().is_some_and(|fields| {
                fields.iter().all(|(key, value)| {
                    matches!(key.as_str(), "name" | "email" | "url") && value.is_string()
                })
            }),
            "keywords" => value
                .as_array()
                .is_some_and(|items| items.iter().all(Value::is_string)),
            "description" | "homepage" | "repository" | "license" => value.is_string(),
            "displayName" | "privacyPolicyUrl" | "termsOfServiceUrl"
                if manifest.schema == Schema::Current =>
            {
                value.is_string()
            }
            _ => {
                ignored += 1;
                continue;
            }
        };
        if !valid {
            return Err(ImportProblem::Invalid);
        }
    }
    Ok(ignored)
}

fn document(dir: &Dir, name: &str) -> Result<Option<String>, ImportProblem> {
    let file = match skills::open_regular(dir, name) {
        Ok(file) => file,
        Err(SkillProblem::MissingFile) => return Ok(None),
        Err(_) => return Err(ImportProblem::ReadFailed),
    };
    let mut bytes = Vec::new();
    file.take((MAX_IMPORT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| ImportProblem::ReadFailed)?;
    if bytes.len() > MAX_IMPORT_BYTES {
        return Err(ImportProblem::TooLarge);
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| ImportProblem::Invalid)
}

fn native(root: &Dir, folder: &str) -> Result<Option<String>, ImportProblem> {
    match root.open_dir_nofollow(folder) {
        Ok(dir) => document(&dir, "plugin.json"),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err(ImportProblem::ReadFailed),
    }
}

fn features(fields: &UniqueDeclarations<Value>, portable: bool) -> Vec<Feature> {
    let mut features = Vec::new();
    if !portable {
        if fields.0.contains_key("skills") {
            features.push(Feature::Skills);
        }
        if fields.0.contains_key("mcpServers") {
            features.push(Feature::Mcp);
        }
    }
    for (key, feature) in [
        ("apps", Feature::Apps),
        ("hooks", Feature::Hooks),
        ("onboardingSkill", Feature::Onboarding),
        ("interface", Feature::Interface),
    ] {
        if fields.0.contains_key(key) {
            features.push(feature);
        }
    }
    features
}

fn overlay(root: &Dir, manifest: &Manifest) -> Option<Overlay> {
    if let Some(inline) = manifest.extensions.0.get("com.openai") {
        return Some(Overlay::Inline {
            features: features(inline, true),
        });
    }
    match native(root, ".codex-plugin") {
        Ok(None) => None,
        Ok(Some(text)) => Some(
            serde_json::from_str(&text)
                .map(|fields| Overlay::Legacy {
                    features: features(&fields, true),
                })
                .unwrap_or(Overlay::Unavailable),
        ),
        Err(_) => Some(Overlay::Unavailable),
    }
}

fn skill_counts(root: &Dir) -> Option<Counts> {
    let mut counts = Counts::default();
    match skills::visit_skills(root.open_dir_nofollow("skills"), |_, skill| match skill {
        SkillEvidence::Valid { .. } => counts.declared += 1,
        SkillEvidence::Invalid { .. } => counts.skipped += 1,
    }) {
        SourceState::Absent | SourceState::Ready => Some(counts),
        SourceState::Unavailable | SourceState::Partial => None,
    }
}

fn declarations(root: &Dir, schema: Schema, component: &str) -> Option<Counts> {
    let mut counts = Counts::default();
    let Some(text) = document(root, &format!("{component}.json")).ok()? else {
        return Some(counts);
    };
    let version = match schema {
        Schema::Current => "1.1.0",
        Schema::Compatible if component == "mcp" => "1.0.0",
        _ => return None,
    };
    let UniqueDeclarations(mut config): UniqueDeclarations<Value> =
        serde_json::from_str(&text).ok()?;
    let key = if component == "mcp" {
        "mcpServers"
    } else {
        "hooks"
    };
    if config.len() != 2
        || config.get("$schema")?.as_str()?
            != format!("https://agent-plugins.org/schemas/{version}/{component}.schema.json")
    {
        return None;
    }
    for (key, value) in config.remove(key)?.as_object()? {
        if component == "mcp" {
            let field = match value["type"].as_str() {
                Some("stdio") => "command",
                Some("sse" | "streamable-http") => "url",
                _ => {
                    counts.skipped += 1;
                    continue;
                }
            };
            if value[field].as_str().is_some_and(|v| !v.is_empty()) {
                counts.declared += 1;
            } else {
                counts.skipped += 1;
            }
        } else if matches!(
            key.as_str(),
            "SessionStart" | "UserPromptSubmit" | "Stop" | "PreToolUse" | "PostToolUse"
        ) && let Some(handlers) = value.as_array().filter(|a| !a.is_empty())
        {
            for handler in handlers {
                if handler["command"].as_str().is_some_and(|v| !v.is_empty()) {
                    counts.declared += 1;
                } else {
                    counts.skipped += 1;
                }
            }
        } else {
            counts.skipped += 1;
        }
    }
    Some(counts)
}

pub(super) fn inspect(
    path: &str,
    provider: Option<super::NativeProvider>,
) -> Result<PluginInventory, ImportProblem> {
    let root = skills::open_root(Path::new(path)).map_err(|_| ImportProblem::ReadFailed)?;
    if let Some(text) = document(&root, "plugin.json")? {
        let manifest: Manifest = serde_json::from_str(&text).map_err(|_| ImportProblem::Invalid)?;
        let ignored_fields = metadata(&manifest)?;
        return Ok(PluginInventory::Portable(Package {
            ignored_fields,
            overlay: overlay(&root, &manifest),
            name: manifest.name,
            version: manifest.version.filter(|v| safe_version(v)),
            schema: manifest.schema,
            skills: skill_counts(&root),
            mcp: declarations(&root, manifest.schema, "mcp"),
            hooks: declarations(&root, manifest.schema, "hooks"),
        }));
    }
    let manifests = match provider {
        Some(super::NativeProvider::Codex) => (native(&root, ".codex-plugin")?, None),
        Some(super::NativeProvider::Claude) => (None, native(&root, ".claude-plugin")?),
        None => (
            native(&root, ".codex-plugin")?,
            native(&root, ".claude-plugin")?,
        ),
    };
    match manifests {
        (None, Some(text)) => {
            let plugin: super::ClaudeManifestInput =
                serde_json::from_str(&text).map_err(|_| ImportProblem::Invalid)?;
            Ok(PluginInventory::Declared {
                manifest: plugin.inspect()?,
            })
        }
        (Some(text), None) => {
            let fields: UniqueDeclarations<Value> =
                serde_json::from_str(&text).map_err(|_| ImportProblem::Invalid)?;
            let name = fields
                .0
                .get("name")
                .and_then(Value::as_str)
                .filter(|v| safe_identifier(v))
                .ok_or(ImportProblem::Invalid)?;
            let version = fields
                .0
                .get("version")
                .map(|v| {
                    v.as_str()
                        .filter(|v| safe_version(v))
                        .map(str::to_owned)
                        .ok_or(ImportProblem::Invalid)
                })
                .transpose()?;
            Ok(PluginInventory::Codex(Codex {
                name: name.to_owned(),
                version,
                features: features(&fields, false),
            }))
        }
        _ => Err(ImportProblem::Invalid),
    }
}
