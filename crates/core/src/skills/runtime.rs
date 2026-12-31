use super::{
    ScannedSkills, SkillBody, SkillEntry, SkillEvidence, SkillMetadata, SourceState, open_root,
    root_identity, scan_directory,
};
use cap_std::fs::Dir;
use std::{collections::BTreeMap, path::Path};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SkillChannel {
    ModelTool,
    UserPrompt,
}

pub struct SkillRuntime {
    anchor: Dir,
    root: String,
    channel: SkillChannel,
}

impl SkillRuntime {
    pub fn open(root: &str, channel: SkillChannel) -> Option<Self> {
        let anchor = open_root(Path::new(root)).ok()?;
        root_identity(&anchor).ok()?;
        Some(Self {
            anchor,
            root: root.to_owned(),
            channel,
        })
    }

    pub fn channel(&self) -> SkillChannel {
        self.channel
    }

    fn current(&self) -> Option<ScannedSkills> {
        let dir = open_root(Path::new(&self.root)).ok()?;
        if root_identity(&self.anchor).ok()? != root_identity(&dir).ok()? {
            return None;
        }
        let current = scan_directory(&self.root, Ok(dir));
        if current
            .inventory
            .sources
            .iter()
            .any(|s| matches!(s.state, SourceState::Partial | SourceState::Unavailable))
        {
            return None;
        }
        Some(current)
    }

    fn eligible<'a>(
        &self,
        scan: &'a ScannedSkills,
    ) -> impl Iterator<Item = (&'a SkillEntry, &'a SkillMetadata)> {
        let mut names = BTreeMap::new();
        for entry in &scan.inventory.entries {
            let candidate = match &entry.evidence {
                SkillEvidence::Valid { metadata } => {
                    let allowed = match self.channel {
                        SkillChannel::ModelTool => metadata.invocation.model_invocable,
                        SkillChannel::UserPrompt => metadata.invocation.user_invocable,
                    };
                    allowed.then_some((entry, metadata))
                }
                SkillEvidence::Invalid { .. } => None,
            };
            // The shared definition wins only if every same-name declaration permits this channel.
            names
                .entry(&entry.directory)
                .and_modify(|first| {
                    if candidate.is_none() {
                        *first = None;
                    }
                })
                .or_insert(candidate);
        }
        names.into_values().flatten()
    }

    pub fn available(&self) -> Vec<(String, String)> {
        let Some(current) = self.current() else {
            return vec![];
        };
        self.eligible(&current)
            .map(|(_, metadata)| (metadata.name.clone(), metadata.description.clone()))
            .collect()
    }

    pub fn invoke(&self, name: &str) -> Option<String> {
        let current = self.current()?;
        let (entry, _) = self
            .eligible(&current)
            .find(|(_, metadata)| metadata.name == name)?;
        match current.read_body(entry) {
            SkillBody::Ready {
                text,
                truncated: false,
            } if !text.trim().is_empty() => Some(text),
            _ => None,
        }
    }
}
