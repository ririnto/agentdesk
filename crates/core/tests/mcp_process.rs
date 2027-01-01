use agentdesk_core::mcp::{Broker, Definition, Invocation, Problem, ProcessMode, Scope, Session};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};
use tokio::time::timeout;

struct Fixture {
    root: tempfile::TempDir,
    broker: Broker,
    a: Session,
    b: Session,
}
impl Fixture {
    async fn new(era: &str, shared: bool) -> Self {
        let root = tempfile::tempdir().unwrap();
        let session = |agent: &str| {
            let workspace = root.path().join(agent);
            std::fs::create_dir(&workspace).unwrap();
            Session {
                workspace,
                project: Some(root.path().into()),
                agent: agent.into(),
                session: "trial".into(),
            }
        };
        let a = session("build");
        let b = session("review");
        let mut fixture = Self {
            root,
            broker: Broker::default(),
            a,
            b,
        };
        let mode = if shared {
            ProcessMode::Shared {
                directory: Some(fixture.root.path().into()),
            }
        } else {
            ProcessMode::Isolated
        };
        fixture.define(era, mode).await;
        fixture
    }
    async fn define(&mut self, era: &str, process: ProcessMode) {
        let node = Command::new("node")
            .args(["-p", "process.execPath"])
            .output()
            .unwrap();
        assert!(node.status.success());
        let script = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap()
            .join("tests/fixtures/mcp-server.mjs");
        let server = Definition::Stdio {
            program: PathBuf::from(String::from_utf8(node.stdout).unwrap().trim()),
            args: vec![
                script.to_string_lossy().into_owned(),
                self.root
                    .path()
                    .join("trace")
                    .to_string_lossy()
                    .into_owned(),
                era.into(),
            ],
            process,
        };
        self.broker
            .configure(&self.a, Scope::Global, "fixture", Some(server))
            .await
            .unwrap();
    }
    fn events(&self, method: &str) -> Vec<Value> {
        std::fs::read_to_string(self.root.path().join("trace"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|e| e["event"] == method)
            .collect()
    }
    fn startup_stage(&self) -> &'static str {
        if !self.root.path().join("trace").is_file() {
            "child did not start recording"
        } else if self.events("server/discover").is_empty() {
            "no discovery request"
        } else if self.events("tools/list").is_empty() {
            "no tool inventory request"
        } else {
            "inventory requested"
        }
    }
    async fn pair(&mut self) -> (String, String) {
        let revision = self.broker.list(&self.a)[0].revision.clone();
        let a = self
            .broker
            .connect(&self.a, "fixture", &revision)
            .await
            .unwrap_or_else(|error| panic!("{error:?}: {}", self.startup_stage()));
        let b = self
            .broker
            .connect(&self.b, "fixture", &revision)
            .await
            .unwrap();
        self.broker
            .grant(&self.a, &a, ["measure".into()].into())
            .unwrap();
        assert!(matches!(
            self.broker.call(&self.b, &b, "measure", Default::default()),
            Err(Problem::Denied)
        ));
        self.broker
            .grant(&self.b, &b, ["measure".into()].into())
            .unwrap();
        (a, b)
    }
    fn call(&self, s: &Session, id: &str, action: &str) -> Invocation {
        self.broker
            .call(
                s,
                id,
                "measure",
                [("action".into(), json!(action))].into_iter().collect(),
            )
            .unwrap()
    }
}
async fn text(call: Invocation) -> String {
    let result = call.result().await.unwrap();
    result.content[0].as_text().unwrap().text.clone()
}
async fn progress(call: &mut Invocation) -> f64 {
    timeout(Duration::from_secs(4), call.progress.changed())
        .await
        .unwrap()
        .unwrap();
    call.progress.borrow().unwrap().completed
}

#[tokio::test]
async fn multiplexes_two_worktrees_routes_progress_and_cancels_only_one_caller() {
    let mut f = Fixture::new("modern", true).await;
    let (a, b) = f.pair().await;
    assert_eq!(f.events("start").len(), 1);
    assert_eq!(f.events("tools/list").len(), 1);
    assert!(f.events("initialize").is_empty());
    let pid = text(f.call(&f.a, &a, "pid")).await;
    assert_eq!(pid, text(f.call(&f.b, &b, "pid")).await);
    let mut first = f.call(&f.a, &a, "pair");
    assert_eq!(progress(&mut first).await, 31.0);
    let mut pending = f.call(&f.b, &b, "hold");
    assert_eq!(progress(&mut pending).await, 72.0);
    let held = f.events("tools/call").pop().unwrap();
    drop(pending);
    assert_eq!(
        text(f.call(&f.b, &b, "cancelled")).await,
        held["id"].to_string()
    );
    assert_eq!(first.progress.borrow().unwrap().completed, 31.0);
    let second = f.call(&f.b, &b, "release");
    assert_eq!(
        tokio::join!(text(first), text(second)),
        ("27".into(), "14".into())
    );
    let calls = f.events("tools/call");
    assert_eq!(
        calls.iter().map(|e| &e["id"]).collect::<HashSet<_>>().len(),
        calls.len()
    );
    let mut in_flight = f.call(&f.a, &a, "hold");
    progress(&mut in_flight).await;
    f.broker.end(&f.a).await;
    assert_eq!(in_flight.result().await.unwrap_err(), Problem::Denied);
    assert!(f.events("eof").is_empty());
    assert_eq!(text(f.call(&f.b, &b, "pid")).await, pid);
    f.broker.end(&f.b).await;
    assert_eq!(f.events("eof").len(), 1);
}

#[tokio::test]
async fn separates_workspace_directories_project_boundaries_revisions_and_isolated_processes() {
    let mut f = Fixture::new("modern", false).await;
    f.b.workspace = f.a.workspace.clone();
    let (a, b) = f.pair().await;
    assert_ne!(
        text(f.call(&f.a, &a, "pid")).await,
        text(f.call(&f.b, &b, "pid")).await
    );
    f.define("modern", ProcessMode::Shared { directory: None })
        .await;
    assert_eq!(f.events("eof").len(), 2);
    f.b.workspace = f.root.path().join("review");
    let (a, b) = f.pair().await;
    assert_ne!(
        text(f.call(&f.a, &a, "pid")).await,
        text(f.call(&f.b, &b, "pid")).await
    );
    f.define(
        "modern",
        ProcessMode::Shared {
            directory: Some(f.root.path().into()),
        },
    )
    .await;
    f.b.project = Some(f.b.workspace.clone());
    let (a, b) = f.pair().await;
    assert_ne!(
        text(f.call(&f.a, &a, "pid")).await,
        text(f.call(&f.b, &b, "pid")).await
    );
    f.broker
        .configure(&f.a, Scope::Global, "fixture", None)
        .await
        .unwrap();
    assert_eq!(f.events("eof").len(), 6);
}

#[tokio::test]
async fn refuses_ambiguous_legacy_callbacks_and_invalidates_changed_tools() {
    let mut f = Fixture::new("legacy", true).await;
    let (a, b) = f.pair().await;
    assert_eq!(f.events("initialize").len(), 1);
    assert_eq!(f.events("notifications/initialized").len(), 1);
    assert_eq!(text(f.call(&f.a, &a, "callback")).await, "-32601");
    assert_eq!(
        f.call(&f.b, &b, "changed").result().await.unwrap_err(),
        Problem::Stale
    );
    assert!(matches!(
        f.broker.call(&f.a, &a, "measure", Default::default()),
        Err(Problem::Stale)
    ));
    f.broker.end(&f.a).await;
    f.broker.end(&f.b).await;
}

#[tokio::test]
async fn reconnect_retires_a_failed_group_without_replay_or_transferring_grants() {
    let mut f = Fixture::new("modern", true).await;
    let (a, b) = f.pair().await;
    let mut third = f.b.clone();
    third.project = Some(third.workspace.clone());
    let revision = f.broker.list(&third)[0].revision.clone();
    let other = f
        .broker
        .connect(&third, "fixture", &revision)
        .await
        .unwrap();
    f.broker
        .grant(&third, &other, ["measure".into()].into())
        .unwrap();
    let survivor = text(f.call(&third, &other, "pid")).await;
    let mut held = f.call(&f.b, &b, "hold");
    progress(&mut held).await;
    assert!(f.call(&f.a, &a, "crash").result().await.is_err());
    assert!(held.result().await.is_err());
    assert!(f.broker.list(&f.b)[0].connection.as_ref().unwrap().closed);
    let fresh = f.broker.connect(&f.b, "fixture", &revision).await.unwrap();
    assert_eq!(f.events("start").len(), 3);
    assert_eq!(f.events("tools/call").len(), 3);
    assert!(f.broker.list(&f.a)[0].connection.is_none());
    assert!(matches!(f.broker.agent(&f.a, &a), Err(Problem::Denied)));
    assert!(matches!(f.broker.agent(&f.b, &b), Err(Problem::Denied)));
    assert!(matches!(
        f.broker.call(&f.b, &fresh, "measure", Default::default()),
        Err(Problem::Denied)
    ));
    let joined = f.broker.connect(&f.a, "fixture", &revision).await.unwrap();
    assert_eq!(f.events("start").len(), 3);
    assert_eq!(
        f.broker.list(&f.a)[0]
            .connection
            .as_ref()
            .unwrap()
            .consumers,
        2
    );
    f.broker
        .grant(&f.a, &joined, ["measure".into()].into())
        .unwrap();
    f.broker.end(&f.b).await;
    assert_ne!(text(f.call(&f.a, &joined, "pid")).await, survivor);
    f.broker.end(&f.a).await;
    assert_eq!(text(f.call(&third, &other, "pid")).await, survivor);
    f.broker.end(&third).await;
    assert_eq!(f.events("eof").len(), 2);
}

#[tokio::test]
async fn retries_only_interrupted_shared_inventory_once() {
    let mut f = Fixture::new("exit-once", true).await;
    let (a, b) = f.pair().await;
    assert_eq!(f.events("start").len(), 2);
    assert_eq!(
        text(f.call(&f.a, &a, "pid")).await,
        text(f.call(&f.b, &b, "pid")).await
    );
    f.broker.end(&f.a).await;
    f.broker.end(&f.b).await;
    for (era, shared, starts) in [
        ("always-exit", true, 2),
        ("always-exit", false, 1),
        ("refuse", true, 1),
        ("future", true, 1),
    ] {
        let mut f = Fixture::new(era, shared).await;
        let revision = f.broker.list(&f.a)[0].revision.clone();
        assert_eq!(
            f.broker.connect(&f.a, "fixture", &revision).await,
            Err(Problem::Unavailable)
        );
        assert!(f.broker.list(&f.a)[0].connection.is_none());
        assert_eq!(f.events("start").len(), starts, "{era}");
        assert!(f.events("tools/call").is_empty());
    }
}

#[tokio::test]
async fn crashes_never_replay_or_downgrade_on_unsupported_discovery() {
    let mut f = Fixture::new("modern", true).await;
    let (a, b) = f.pair().await;
    assert_eq!(
        f.call(&f.a, &a, "crash").result().await.unwrap_err(),
        Problem::Unavailable
    );
    assert!(matches!(
        f.broker.call(&f.b, &b, "measure", Default::default()),
        Err(Problem::Stale)
    ));
    assert_eq!(f.events("tools/call").len(), 1);
    assert_eq!(f.events("start").len(), 1);
    f.define("future", ProcessMode::Isolated).await;
    let revision = f.broker.list(&f.a)[0].revision.clone();
    assert_eq!(
        f.broker.connect(&f.a, "fixture", &revision).await,
        Err(Problem::Unavailable)
    );
    assert!(f.events("initialize").is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn interrupted_inventory_does_not_restart_in_a_replaced_directory() {
    let mut f = Fixture::new("modern", true).await;
    f.define("replace-directory", ProcessMode::Shared { directory: None })
        .await;
    let revision = f.broker.list(&f.a)[0].revision.clone();
    assert_eq!(
        f.broker.connect(&f.a, "fixture", &revision).await,
        Err(Problem::Stale)
    );
    assert!(f.root.path().join("build-previous").is_dir());
    assert_eq!(f.events("start").len(), 1);
}

#[cfg(unix)]
#[tokio::test]
async fn replaced_working_directory_cannot_join_a_live_child() {
    let mut f = Fixture::new("modern", true).await;
    let cwd = f.a.workspace.clone();
    f.define(
        "modern",
        ProcessMode::Shared {
            directory: Some(cwd.clone()),
        },
    )
    .await;
    let revision = f.broker.list(&f.a)[0].revision.clone();
    f.broker.connect(&f.a, "fixture", &revision).await.unwrap();
    std::fs::rename(&cwd, f.root.path().join("previous")).unwrap();
    std::fs::create_dir(&cwd).unwrap();
    f.broker.connect(&f.b, "fixture", &revision).await.unwrap();
    assert_eq!(f.events("start").len(), 2);
    f.broker.end(&f.a).await;
    f.broker.end(&f.b).await;
}

#[tokio::test]
async fn private_agent_streams_reuse_one_child_but_not_ids_progress_or_grants() {
    use rmcp::{
        ClientHandler, RoleClient, ServiceExt,
        model::{CallToolRequestParams, ClientRequest, ProgressNotificationParam, Request},
        service::{NotificationContext, PeerRequestOptions},
    };
    use tokio::sync::mpsc;
    struct Agent(mpsc::UnboundedSender<ProgressNotificationParam>);
    impl ClientHandler for Agent {
        async fn on_progress(
            &self,
            progress: ProgressNotificationParam,
            _: NotificationContext<RoleClient>,
        ) {
            self.0.send(progress).unwrap();
        }
    }
    let mut f = Fixture::new("modern", true).await;
    let (a, b) = f.pair().await;
    assert!(matches!(f.broker.agent(&f.b, &a), Err(Problem::Denied)));
    let mut streams = Vec::new();
    for (owner, lease) in [(&f.a, &a), (&f.b, &b)] {
        let server = f.broker.agent(owner, lease).unwrap();
        let (input, output) = tokio::io::duplex(8192);
        let (events, progress) = mpsc::unbounded_channel();
        let (server, client) = tokio::join!(server.serve(input), Agent(events).serve(output));
        let client = client.unwrap();
        let tools = client.list_tools(None).await.unwrap().tools;
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].name, "measure");
        streams.push((server.unwrap(), client, progress));
    }
    let (_s1, first, mut updates1) = streams.remove(0);
    let (_s2, second, mut updates2) = streams.remove(0);
    let params = |action: &str| {
        CallToolRequestParams::new("measure").with_arguments(serde_json::Map::from_iter([(
            "action".into(),
            json!(action),
        )]))
    };
    let call = |action| ClientRequest::CallToolRequest(Request::new(params(action)));
    let one = first
        .send_cancellable_request(call("pair"), PeerRequestOptions::no_options())
        .await
        .unwrap();
    let p = timeout(Duration::from_secs(3), updates1.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(p.progress_token, one.progress_token);
    assert_eq!(p.progress, 31.);
    let two = second
        .send_cancellable_request(call("hold"), PeerRequestOptions::no_options())
        .await
        .unwrap();
    assert_eq!(one.id, two.id);
    let p = timeout(Duration::from_secs(3), updates2.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(p.progress_token, two.progress_token);
    assert_eq!(p.progress, 72.);
    let held = f.events("tools/call").pop().unwrap();
    two.cancel(None).await.unwrap();
    let text =
        |result: rmcp::model::CallToolResult| result.content[0].as_text().unwrap().text.clone();
    assert_eq!(
        text(second.call_tool(params("cancelled")).await.unwrap()),
        held["id"].to_string()
    );
    assert_eq!(
        text(second.call_tool(params("release")).await.unwrap()),
        "14"
    );
    let rmcp::model::ServerResult::CallToolResult(reply) = one.rx.await.unwrap().unwrap() else {
        panic!("missing result")
    };
    assert_eq!(text(reply), "27");
    assert!(updates1.try_recv().is_err() && updates2.try_recv().is_err());
    f.broker.grant(&f.a, &a, Default::default()).unwrap();
    f.broker.grant(&f.a, &a, ["measure".into()].into()).unwrap();
    assert!(first.list_tools(None).await.unwrap().tools.is_empty());
    assert!(first.call_tool(params("pid")).await.is_err());
    assert_eq!(f.events("tools/call").len(), 4);
    f.broker.end(&f.a).await;
    assert!(second.call_tool(params("pid")).await.is_ok());
    f.broker.end(&f.b).await;
    assert_eq!(f.events("start").len(), 1);
    assert_eq!(f.events("eof").len(), 1);
    assert!(second.call_tool(params("pid")).await.is_err());
}

#[tokio::test]
async fn a_cwd_only_codegraph_cannot_join_a_common_process() {
    let mut f = Fixture::new("cwd-only", true).await;
    let revision = f.broker.list(&f.b)[0].revision.clone();
    assert_eq!(
        f.broker.connect(&f.b, "fixture", &revision).await,
        Err(Problem::Invalid)
    );
    assert!(f.events("tools/call").is_empty());
    f.define("cwd-only", ProcessMode::Isolated).await;
    let (a, b) = f.pair().await;
    for (session, id) in [(&f.a, a), (&f.b, b)] {
        let dir = text(f.call(session, &id, "directory")).await;
        assert_eq!(
            Path::new(&dir).canonicalize().unwrap(),
            session.workspace.canonicalize().unwrap()
        );
    }
    f.broker.end(&f.a).await;
    f.broker.end(&f.b).await;
}
