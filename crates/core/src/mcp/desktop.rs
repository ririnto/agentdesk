use super::{Broker, Definition, Invocation, Listing, Problem, Scope, Session, archive, native};
use crate::{Workspace, plugins::safe_identifier};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap},
    fmt,
    path::Path,
};
use tokio::{
    runtime::{Builder, Runtime},
    sync::watch,
};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Management {
    pub root: String,
    pub action: Action,
}

// Definitions may carry a bearer token, and call arguments may be private.
impl fmt::Debug for Management {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MCP management")
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    History {
        operation: archive::Request,
    },
    Start {
        agent: String,
    },
    Manage {
        session: String,
        operation: Operation,
    },
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    Define {
        name: String,
        scope: Scope,
        definition: Definition,
    },
    Remove {
        name: String,
        revision: String,
    },
    Connect {
        name: String,
        revision: String,
        consent: bool,
    },
    Disconnect {
        id: String,
    },
    Grant {
        id: String,
        tools: BTreeSet<String>,
    },
    Call {
        id: String,
        tool: String,
        arguments: serde_json::Map<String, serde_json::Value>,
    },
    Cancel {
        call: String,
    },
    Launch {
        id: String,
        provider: native::Provider,
        #[serde(default)]
        code_mode: bool,
        prompt: String,
        consent: bool,
    },
    Stop {
        run: String,
    },
    End,
    Archive {
        consent: bool,
        draft: String,
        provider: native::Provider,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum CallState {
    Running {
        completed: Option<f64>,
        total: Option<f64>,
    },
    Completed {
        succeeded: bool,
    },
    Failed {
        problem: Problem,
    },
    CancelRequested,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolCall {
    id: String,
    tool: String,
    #[serde(flatten)]
    state: CallState,
}
impl ToolCall {
    pub(super) fn running(&self) -> bool {
        matches!(self.state, CallState::Running { .. })
    }
}

fn observe(runtime: &Runtime, tool: String, invocation: Invocation) -> watch::Receiver<ToolCall> {
    let (updates, view) = watch::channel(ToolCall {
        id: Uuid::new_v4().to_string(),
        tool,
        state: CallState::Running {
            completed: None,
            total: None,
        },
    });
    runtime.spawn(async move {
        let mut progress = invocation.progress.clone();
        let outcome = invocation.result();
        tokio::pin!(outcome);
        loop {
            tokio::select! {
                _ = updates.closed() => return,
                Ok(()) = progress.changed() => {
                    if let Some(value) = *progress.borrow_and_update() {
                        updates.send_modify(|call| call.state = CallState::Running { completed: Some(value.completed), total: value.total });
                    }
                }
                result = &mut outcome => {
                    updates.send_modify(|call| call.state = match result {
                        Ok(reply) => CallState::Completed { succeeded: reply.is_error != Some(true) },
                        Err(problem) => CallState::Failed { problem },
                    });
                    return;
                }
            }
        }
    });
    view
}

#[derive(Clone, Debug, Serialize)]
pub struct SessionView {
    pub id: String,
    pub agent: String,
    pub servers: Vec<Listing>,
    pub call: Option<ToolCall>,
    pub run: Option<native::RunView>,
}
#[derive(Clone, Debug, Serialize)]
pub struct View {
    pub history: Option<archive::View>,
    pub packing: bool,
    pub sessions: Vec<SessionView>,
    pub running_by_worktree: HashMap<std::path::PathBuf, usize>,
    pub problem: Option<Problem>,
}

pub(crate) struct Desktop {
    pub archive: archive::Library,
    earlier: HashMap<String, archive::Transcript>,
    runtime: Runtime,
    broker: Broker,
    sessions: Vec<Session>,
    calls: HashMap<String, watch::Receiver<ToolCall>>,
    runs: HashMap<String, native::Run>,
}
impl Desktop {
    pub fn new(base: std::path::PathBuf) -> std::io::Result<Self> {
        let runtime = Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?;
        Ok(Self {
            archive: archive::Library::new(base),
            earlier: HashMap::new(),
            runtime,
            broker: Broker::default(),
            sessions: Vec::new(),
            calls: HashMap::new(),
            runs: HashMap::new(),
        })
    }
    pub fn view(&self, root: &str) -> View {
        let mut running_by_worktree = HashMap::new();
        let mut sessions = Vec::new();
        for session in &self.sessions {
            let run = self.runs.get(&session.session).map(|run| run.view.borrow());
            if run
                .as_ref()
                .is_some_and(|run| matches!(run.outcome, native::Outcome::Running))
            {
                *running_by_worktree
                    .entry(session.workspace.clone())
                    .or_default() += 1;
            }
            if session.workspace == Path::new(root) {
                sessions.push(SessionView {
                    id: session.session.clone(),
                    agent: session.agent.clone(),
                    servers: self.broker.list(session),
                    run: run.as_deref().cloned(),
                    call: self
                        .calls
                        .get(&session.session)
                        .map(|call| call.borrow().clone()),
                });
            }
        }
        View {
            history: self.archive.view(root),
            packing: self.archive.busy(),
            sessions,
            running_by_worktree,
            problem: None,
        }
    }
    pub fn apply(
        &mut self,
        workspace: &Workspace,
        action: Action,
        launchers: &[crate::LauncherEvidence],
    ) -> Result<(), Problem> {
        let project = workspace
            .repository_observation
            .as_ref()
            .map(|repo| Path::new(&repo.common_directory).to_owned());
        let (id, operation) = match action {
            Action::History { operation } => return self.archive.apply(&workspace.root, operation),
            Action::Start { agent } => {
                if !safe_identifier(&agent) {
                    return Err(Problem::Invalid);
                }
                if self.sessions.len() >= 64 {
                    return Err(Problem::Limit);
                }
                self.archive.forget();
                self.sessions.push(Session {
                    workspace: workspace.root.clone().into(),
                    project,
                    agent,
                    session: Uuid::new_v4().to_string(),
                });
                return Ok(());
            }
            Action::Manage { session, operation } => (session, operation),
        };
        let session = self
            .sessions
            .iter()
            .find(|s| {
                s.session == id && s.workspace == Path::new(&workspace.root) && s.project == project
            })
            .ok_or(Problem::Stale)?;
        if matches!(operation, Operation::Call { .. } | Operation::Launch { .. })
            && self.earlier.get(&id).is_some_and(archive::Transcript::full)
        {
            return Err(Problem::Limit);
        }
        let broker = &mut self.broker;
        let runtime = &self.runtime;
        match operation {
            Operation::Define {
                name,
                scope,
                definition,
            } => runtime.block_on(broker.configure(session, scope, &name, Some(definition)))?,
            Operation::Remove { name, revision } => {
                let server = broker
                    .effective(session, &name)
                    .filter(|s| s.revision == revision)
                    .ok_or(Problem::Stale)?;
                runtime.block_on(broker.configure(session, server.scope, &name, None))?;
            }
            Operation::Connect {
                name,
                revision,
                consent,
            } => {
                if !consent {
                    return Err(Problem::Denied);
                }
                runtime.block_on(broker.connect(session, &name, &revision))?;
            }
            Operation::Disconnect { id } => runtime.block_on(broker.disconnect(session, &id))?,
            Operation::Grant { id, tools } => broker.grant(session, &id, tools)?,
            Operation::Call {
                id,
                tool,
                arguments,
            } => {
                if self
                    .calls
                    .get(&session.session)
                    .is_some_and(|call| matches!(call.borrow().state, CallState::Running { .. }))
                {
                    return Err(Problem::Limit);
                }
                let _entered = runtime.enter();
                let request = broker.call(session, &id, &tool, arguments)?;
                if let Some(old) = self.calls.get(&session.session) {
                    self.earlier
                        .entry(session.session.clone())
                        .or_default()
                        .calls
                        .push(old.borrow().clone());
                }
                self.calls
                    .insert(session.session.clone(), observe(runtime, tool, request));
            }
            Operation::Cancel { call } => {
                let pending = self.calls.get_mut(&id).ok_or(Problem::Stale)?;
                let mut current = pending.borrow().clone();
                if current.id != call || !matches!(current.state, CallState::Running { .. }) {
                    return Err(Problem::Stale);
                }
                current.state = CallState::CancelRequested;
                // Dropping the last receiver drops the pending SDK invocation.
                *pending = watch::channel(current).1;
            }
            Operation::Launch {
                id: lease,
                provider,
                code_mode,
                prompt,
                consent,
            } => {
                if !consent {
                    return Err(Problem::Denied);
                }
                if self.runs.get(&id).is_some_and(|run| {
                    matches!(run.view.borrow().outcome, native::Outcome::Running)
                }) {
                    return Err(Problem::Limit);
                }
                let agent = broker.agent(session, &lease)?;
                let run = runtime.block_on(native::launch(
                    provider,
                    code_mode,
                    launchers,
                    &session.workspace,
                    agent,
                    prompt,
                ))?;
                if let Some(old) = self.runs.insert(id.clone(), run) {
                    self.earlier
                        .entry(id)
                        .or_default()
                        .runs
                        .push(old.view.borrow().clone());
                }
            }
            Operation::Stop { run } => {
                let current = self
                    .runs
                    .get(&id)
                    .filter(|current| current.view.borrow().id == run)
                    .ok_or(Problem::Stale)?;
                current.stop.cancel();
            }
            Operation::End | Operation::Archive { .. } => {
                if let Operation::Archive {
                    consent,
                    draft,
                    provider,
                } = operation
                {
                    if !consent {
                        return Err(Problem::Denied);
                    }
                    if draft.len() > 256 * 1024 {
                        return Err(Problem::Limit);
                    }
                    let mut transcript = self.earlier.get(&id).cloned().unwrap_or_default();
                    if let Some(run) = self.runs.get(&id) {
                        let run = run.view.borrow();
                        if matches!(run.outcome, native::Outcome::Running) {
                            return Err(Problem::ArchiveBusy);
                        }
                        transcript.runs.push(run.clone());
                    }
                    if let Some(call) = self.calls.get(&id) {
                        let call = call.borrow();
                        if call.running() {
                            return Err(Problem::ArchiveBusy);
                        }
                        transcript.calls.push(call.clone());
                    }
                    self.archive.save(
                        &workspace.root,
                        &archive::Record {
                            id: id.clone(),
                            agent: session.agent.clone(),
                            draft,
                            provider,
                            transcript,
                        },
                    )?;
                }
                self.earlier.remove(&id);
                self.runs.remove(&id);
                self.calls.remove(&id);
                runtime.block_on(broker.end(session));
                self.sessions.retain(|s| s.session != id);
            }
        }
        Ok(())
    }
    pub fn retain_open(&mut self, workspaces: &[Workspace]) {
        self.sessions.retain(|s| {
            let current = workspaces.iter().any(|w| {
                !w.closed
                    && s.workspace == Path::new(&w.root)
                    && s.project.as_deref()
                        == w.repository_observation
                            .as_ref()
                            .map(|repo| Path::new(&repo.common_directory))
            });
            if !current {
                self.earlier.remove(&s.session);
                self.runs.remove(&s.session);
                self.calls.remove(&s.session);
                self.runtime.block_on(self.broker.end(s));
            }
            current
        });
    }
}
impl Drop for Desktop {
    fn drop(&mut self) {
        self.retain_open(&[]);
    }
}
