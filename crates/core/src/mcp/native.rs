use super::{Agent, Problem};
use crate::{Discovery, Launcher, LauncherEvidence};
use rmcp::ServiceExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    env,
    io::{self, Write},
    net::{Ipv4Addr, Shutdown, TcpStream},
    path::Path,
    process::Stdio,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    process::{Child, Command},
    sync::watch,
    time::timeout,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const CHANNEL: &str = "AGENTDESK_CHANNEL";
const RELAY: &str = "--agentdesk-mcp-stdio";
const OUTPUT_LIMIT: u64 = 2 * 1024 * 1024;

// Provider-launched copy of this executable. The capability never travels in argv.
pub fn relay_if_requested() -> io::Result<bool> {
    if env::args_os().nth(1).as_deref() != Some(RELAY.as_ref()) {
        return Ok(false);
    }
    let channel = env::var(CHANNEL).map_err(io::Error::other)?;
    let (port, key) = channel.split_once(':').ok_or(io::ErrorKind::InvalidInput)?;
    let mut stream = TcpStream::connect((
        Ipv4Addr::LOCALHOST,
        port.parse::<u16>().map_err(io::Error::other)?,
    ))?;
    stream.write_all(key.as_bytes())?;
    let mut writer = stream.try_clone()?;
    std::thread::spawn(move || {
        let _ = io::copy(&mut io::stdin().lock(), &mut writer);
        let _ = writer.shutdown(Shutdown::Write);
    });
    io::copy(&mut stream, &mut io::stdout().lock())?;
    Ok(true)
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    Codex,
    Claude,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CodeMode {
    Requested,
    ExecReported,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Outcome {
    Running,
    Completed { answer: String },
    Failed,
    Stopped,
    TimedOut,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunView {
    pub id: String,
    pub prompt: String,
    pub provider: Provider,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_mode: Option<CodeMode>,
    pub server: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<RelayCall>,
    #[serde(default)]
    pub omitted_calls: usize,
    pub attached_ms: Option<u128>,
    pub finished_ms: Option<u128>,
    #[serde(flatten)]
    pub outcome: Outcome,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RelayCall {
    pub ms: u128,
    pub tool: String,
    pub succeeded: Option<bool>,
}

pub(super) struct Trace {
    state: watch::Sender<RunView>,
    started: Instant,
}

impl Trace {
    pub(super) fn begin(&self, tool: &str) -> Option<(&Self, usize)> {
        let mut slot = None;
        self.state.send_modify(|run| {
            if !matches!(run.outcome, Outcome::Running) {
                return;
            }
            // Bound retained evidence across 128 prior exchanges, not the calls themselves.
            if run.calls.len() == 32 {
                run.omitted_calls += 1;
                return;
            }
            slot = Some((self, run.calls.len()));
            run.calls.push(RelayCall {
                ms: self.started.elapsed().as_millis(),
                tool: tool.to_owned(),
                succeeded: None,
            });
        });
        slot
    }

    pub(super) fn finish(&self, index: usize, succeeded: bool) {
        self.state.send_modify(|run| {
            if matches!(run.outcome, Outcome::Running) {
                run.calls[index].succeeded = Some(succeeded);
            }
        });
    }
}

pub(super) struct Run {
    pub view: watch::Receiver<RunView>,
    pub stop: CancellationToken,
}

async fn serve(
    listener: TcpListener,
    key: String,
    mut agent: Agent,
    state: &watch::Sender<RunView>,
    started: Instant,
) -> io::Result<()> {
    let stream = loop {
        let (mut stream, _) = listener.accept().await?;
        let mut presented = [0; 32];
        if matches!(
            timeout(Duration::from_secs(1), stream.read_exact(&mut presented)).await,
            Ok(Ok(_))
        ) && presented == key.as_bytes()
        {
            break stream;
        }
    };
    drop(listener);
    agent.trace = Some(Trace {
        state: state.clone(),
        started,
    });
    let service = agent.serve(stream).await.map_err(io::Error::other)?;
    state.send_modify(|run| run.attached_ms = Some(started.elapsed().as_millis()));
    service.waiting().await.map_err(io::Error::other)?;
    Ok(())
}

impl Provider {
    fn command(
        self,
        code_mode: bool,
        launchers: &[LauncherEvidence],
        workspace: &Path,
        home: &Path,
        tools: &[String],
    ) -> Result<Command, Problem> {
        let (launcher, credential) = match self {
            Self::Codex => (Launcher::Codex, "CODEX_API_KEY"),
            Self::Claude if code_mode => return Err(Problem::Unavailable),
            Self::Claude => (Launcher::Claude, "ANTHROPIC_API_KEY"),
        };
        let Some(Discovery::Found { path }) = launchers
            .iter()
            .find(|item| item.launcher == launcher)
            .map(|item| &item.discovery)
        else {
            return Err(Problem::Unavailable);
        };
        #[cfg(windows)]
        if !path.to_ascii_lowercase().ends_with(".exe") {
            return Err(Problem::Invalid);
        }
        let key = env::var_os(credential)
            .filter(|value| !value.is_empty())
            .ok_or(Problem::MissingKey)?;
        let mut command = Command::new(path);
        command
            .env_clear()
            .env(credential, key)
            .env("HOME", home)
            .env("USERPROFILE", home);
        for name in ["PATH", "SystemRoot", "TEMP", "TMP", "TMPDIR"] {
            if let Some(value) = env::var_os(name) {
                command.env(name, value);
            }
        }
        let relay = env::current_exe().map_err(|_| Problem::Unavailable)?;
        let relay = relay.to_str().ok_or(Problem::Invalid)?;
        match self {
            Self::Codex => {
                let scan = crate::skills::scan(workspace.to_str().ok_or(Problem::Invalid)?);
                let blocked = scan
                    .inventory
                    .blocked_model_skills()
                    .ok_or(Problem::SkillPolicy)?;
                // Hiding the catalog alone still expands $skill mentions in ordinary requests.
                let exclusions = blocked
                    .into_iter()
                    .map(|name| format!("{{name={},enabled=false}}", json!(name)))
                    .collect::<Vec<_>>()
                    .join(",");
                let server = format!(
                    "mcp_servers.agentdesk={{command={},args=[\"{RELAY}\"],env_vars=[\"{CHANNEL}\"],required=true,default_tools_approval_mode=\"approve\"}}",
                    json!(relay)
                );
                command.env("CODEX_HOME", home).args([
                    "exec",
                    "--ignore-user-config",
                    "--ephemeral",
                    "--json",
                    "--sandbox",
                    "read-only",
                    "--web-search",
                    "disabled",
                    "--no-subagents",
                    "-c",
                    &format!("skills.config=[{exclusions}]"),
                    "--disable",
                    "plugins",
                    "--disable",
                    "mcp_connection_sharing",
                    "-c",
                    "shell_environment_policy.inherit=\"none\"",
                    "-c",
                    &server,
                ]);
                if code_mode {
                    command.args(["--enable", "code_mode"]);
                }
                command.arg("-");
            }
            Self::Claude => {
                let config = json!({"mcpServers":{"agentdesk":{"command":relay,"args":[RELAY],"env":{(CHANNEL):format!("${{{CHANNEL}}}")}}}});
                command
                    .env("CLAUDE_CONFIG_DIR", home)
                    .args([
                        "--bare",
                        "--disable-slash-commands",
                        "-p",
                        "--output-format",
                        "json",
                        "--no-session-persistence",
                        "--strict-mcp-config",
                        "--mcp-config",
                    ])
                    .arg(config.to_string())
                    .args([
                        "--tools",
                        "",
                        "--permission-mode",
                        "dontAsk",
                        "--allowedTools",
                    ])
                    .args(tools.iter().map(|name| format!("mcp__agentdesk__{name}")));
            }
        }
        Ok(command)
    }
    fn answer(self, bytes: &[u8]) -> Option<String> {
        let result = match self {
            Self::Claude => {
                let value: Value = serde_json::from_slice(bytes).ok()?;
                if value["is_error"] != false {
                    return None;
                }
                value["result"].as_str()?.to_owned()
            }
            Self::Codex => bytes.split(|b| *b == b'\n').rev().find_map(|line| {
                let value: Value = serde_json::from_slice(line).ok()?;
                if value["type"] != "item.completed" || value["item"]["type"] != "agent_message" {
                    return None;
                }
                Some(value["item"]["text"].as_str()?.to_owned())
            })?,
        };
        (!result.trim().is_empty() && result.len() <= 65536).then_some(result)
    }
}

async fn execute(
    child: &mut Child,
    prompt: String,
    provider: Provider,
    mode: &mut Option<CodeMode>,
) -> io::Result<Outcome> {
    let mut input = child.stdin.take().expect("piped stdin");
    let mut output = child
        .stdout
        .take()
        .expect("piped stdout")
        .take(OUTPUT_LIMIT + 1);
    let mut bytes = Vec::new();
    tokio::try_join!(
        async {
            input.write_all(prompt.as_bytes()).await?;
            drop(input);
            Ok(())
        },
        output.read_to_end(&mut bytes)
    )?;
    if bytes.len() as u64 <= OUTPUT_LIMIT
        && child.wait().await?.success()
        && let Some(answer) = provider.answer(&bytes)
    {
        if mode.is_some()
            && bytes.split(|b| *b == b'\n').any(|line| {
                serde_json::from_slice::<Value>(line).is_ok_and(|event| {
                    event["type"] == "item.completed"
                        && event["item"]["type"] == "tool_call"
                        && event["item"]["tool"] == "exec"
                })
            })
        {
            *mode = Some(CodeMode::ExecReported);
        }
        return Ok(Outcome::Completed { answer });
    }
    Ok(Outcome::Failed)
}

pub(super) async fn launch(
    provider: Provider,
    code_mode: bool,
    launchers: &[LauncherEvidence],
    workspace: &Path,
    agent: Agent,
    prompt: String,
) -> Result<Run, Problem> {
    if prompt.trim().is_empty() || prompt.len() > 65536 {
        return Err(Problem::Invalid);
    }
    let tools: Vec<_> = agent.grants.keys().cloned().collect();
    if tools.is_empty() {
        return Err(Problem::Denied);
    }
    let home = tempfile::tempdir().map_err(|_| Problem::Unavailable)?;
    let mut command = provider.command(code_mode, launchers, workspace, home.path(), &tools)?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(|_| Problem::Unavailable)?;
    let port = listener
        .local_addr()
        .map_err(|_| Problem::Unavailable)?
        .port();
    let key = Uuid::new_v4().simple().to_string();
    let mut child = command
        .current_dir(workspace)
        .env(CHANNEL, format!("{port}:{key}"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| Problem::Unavailable)?;
    let started = Instant::now();
    let mut mode = code_mode.then_some(CodeMode::Requested);
    let (state, view) = watch::channel(RunView {
        id: Uuid::new_v4().to_string(),
        prompt: prompt.clone(),
        provider,
        code_mode: mode,
        server: agent.server.clone(),
        calls: Vec::new(),
        omitted_calls: 0,
        attached_ms: None,
        finished_ms: None,
        outcome: Outcome::Running,
    });
    let stop = CancellationToken::new();
    let cancelled = stop.clone();
    tokio::spawn(async move {
        let outcome = {
            let stream = serve(listener, key, agent, &state, started);
            tokio::pin!(stream);
            let mut serving = true;
            let run = timeout(
                Duration::from_secs(600),
                execute(&mut child, prompt, provider, &mut mode),
            );
            tokio::pin!(run);
            loop {
                tokio::select! {
                    biased;
                    _ = state.closed() => break Outcome::Stopped,
                    _ = cancelled.cancelled() => break Outcome::Stopped,
                    result = &mut stream, if serving => {
                        if result.is_err() { break Outcome::Failed; }
                        serving = false;
                    }
                    result = &mut run => break match result {
                        Err(_) => Outcome::TimedOut,
                        Ok(Ok(outcome)) if state.borrow().attached_ms.is_some() => outcome,
                        _ => Outcome::Failed,
                    }
                }
            }
        };
        let _ = child.kill().await;
        drop(home);
        state.send_modify(|run| {
            run.code_mode = mode;
            run.finished_ms = Some(started.elapsed().as_millis());
            run.outcome = outcome;
        });
    });
    Ok(Run { view, stop })
}
