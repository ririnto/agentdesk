use super::{Dir, Problem, open_root, root_identity};
use rmcp::model::{Implementation, Tool};
use serde_json::{Map, Value};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

// Only the shared STDIO contract exercised in mcp_worktrees may receive a local path.
pub(super) fn prepare(
    server: Option<&Implementation>,
    tools: &mut [Tool],
) -> Result<bool, Problem> {
    let Some(server) = server.filter(|info| info.name == "codegraph") else {
        return Ok(false);
    };
    let [tool] = tools else {
        return Err(Problem::Invalid);
    };
    if server.version != "1.6.7" || tool.name != "codegraph_explore" {
        return Err(Problem::Invalid);
    }
    let schema = Arc::make_mut(&mut tool.input_schema);
    let path = schema
        .get_mut("properties")
        .and_then(Value::as_object_mut)
        .and_then(|fields| fields.remove("projectPath"));
    if !path.is_some_and(|field| field["type"] == "string") {
        return Err(Problem::Invalid);
    }
    if let Some(required) = schema.get_mut("required").and_then(Value::as_array_mut) {
        required.retain(|name| name != "projectPath");
    }
    Ok(true)
}

pub(super) struct Checkout {
    root: PathBuf,
    index: Dir,
}

impl Checkout {
    pub(super) fn bind(root: &Path) -> Result<Self, Problem> {
        let index = open_root(&root.join(".codegraph")).map_err(|_| Problem::Unavailable)?;
        Ok(Self {
            root: root.to_owned(),
            index,
        })
    }

    pub(super) fn route(&self, args: &mut Map<String, Value>) -> Result<(), Problem> {
        // CodeGraph walks up to the nearest index. Never let a missing index select a parent.
        let current = open_root(&self.root.join(".codegraph")).map_err(|_| Problem::Stale)?;
        if root_identity(&current).map_err(|_| Problem::Stale)?
            != root_identity(&self.index).map_err(|_| Problem::Stale)?
            || !current
                .symlink_metadata("codegraph.db")
                .is_ok_and(|meta| meta.is_file())
        {
            return Err(Problem::Stale);
        }
        let path = self.root.to_str().ok_or(Problem::Invalid)?;
        if args.get("projectPath").is_some_and(|value| value != path) {
            return Err(Problem::Denied);
        }
        args.insert("projectPath".into(), path.into());
        Ok(())
    }
}
