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
