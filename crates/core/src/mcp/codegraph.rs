use super::{Definition, Dir, Problem, ProcessMode, open_root, root_identity};
use rmcp::model::{Implementation, Tool};
use serde_json::{Map, Value};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

const EXPLORE: &str = "codegraph_explore";

#[derive(Clone, Copy)]
pub(super) enum Selection {
    SharedChild,
    ExplicitHttp,
}

pub(super) fn prepare(
    endpoint: &Definition,
    server: Option<&Implementation>,
    tools: &mut [Tool],
) -> Result<Option<Selection>, Problem> {
    let count = tools.len();
    let explore = tools.iter_mut().find(|tool| tool.name == EXPLORE);
    let (selection, tool) = match endpoint {
        // HTTP bridges can replace serverInfo. Never supply a path on their behalf.
        Definition::Http { .. } => {
            let Some(tool) = explore else { return Ok(None) };
            (Selection::ExplicitHttp, tool)
        }
        Definition::Stdio {
            process: ProcessMode::Shared { .. },
            ..
        } => {
            let codegraph = server.filter(|info| info.name == "codegraph");
            match (codegraph, explore) {
                (None, None) => return Ok(None),
                (Some(info), Some(tool)) if info.version == "1.6.7" && count == 1 => {
                    (Selection::SharedChild, tool)
                }
                _ => return Err(Problem::Invalid),
            }
        }
        _ => return Ok(None),
    };
    let schema = Arc::make_mut(&mut tool.input_schema);
    let fields = schema
        .get_mut("properties")
        .and_then(Value::as_object_mut)
        .ok_or(Problem::Invalid)?;
    if !fields
        .get("projectPath")
        .is_some_and(|field| field["type"] == "string")
    {
        return Err(Problem::Invalid);
    }
    if matches!(selection, Selection::SharedChild) {
        fields.remove("projectPath");
        if let Some(required) = schema.get_mut("required").and_then(Value::as_array_mut) {
            required.retain(|name| name != "projectPath");
        }
    } else {
        let required = schema
            .entry("required")
            .or_insert_with(|| Value::Array(vec![]))
            .as_array_mut()
            .ok_or(Problem::Invalid)?;
        if !required.iter().any(|name| name == "projectPath") {
            required.push("projectPath".into());
        }
    }
    Ok(Some(selection))
}

pub(super) struct Checkout {
    selection: Selection,
    root: PathBuf,
    index: Dir,
}

impl Checkout {
    pub(super) fn bind(root: &Path, selection: Selection) -> Result<Self, Problem> {
        let index = open_root(&root.join(".codegraph")).map_err(|_| Problem::Unavailable)?;
        Ok(Self {
            selection,
            root: root.to_owned(),
            index,
        })
    }

    pub(super) fn route(&self, tool: &str, args: &mut Map<String, Value>) -> Result<(), Problem> {
        if tool != EXPLORE {
            return Ok(());
        }
        let path = self.root.to_str().ok_or(Problem::Invalid)?;
        match args.get("projectPath") {
            Some(value) if value == path => (),
            None if matches!(self.selection, Selection::SharedChild) => {
                args.insert("projectPath".into(), path.into());
            }
            _ => return Err(Problem::Denied),
        }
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
        Ok(())
    }
}
