#![cfg(unix)]

use agentdesk_core::mcp::{Agent, Broker, Definition, Problem, ProcessMode, Scope, Session};
use rmcp::transport::streamable_http_server::{
    StreamableHttpService, session::local::LocalSessionManager,
};
use rmcp::{
    ServiceExt,
    model::{CallToolRequestParams, CallToolResult},
};
use serde_json::{Map, Value, json};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{net::TcpListener, process::Command, time::timeout};

const TOOL: &str = "codegraph_explore";

async fn run(dir: &Path, program: &Path, args: &[&str]) -> String {
    let result = Command::new(program)
        .env_clear()
        .env("HOME", dir)
        .env("PATH", "/usr/bin:/bin")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("CODEGRAPH_TELEMETRY", "0")
        .env("CODEGRAPH_NO_DAEMON", "1")
        .current_dir(dir)
        .args(args)
        .kill_on_drop(true)
        .output()
        .await
        .unwrap();
    assert!(
        result.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap().trim().into()
}

async fn commit(root: &Path, value: &str) -> String {
    let git = Path::new("git");
    std::fs::write(
        root.join("report.ts"),
        format!("export function checkoutReport() {{\n  return '{value}';\n}}\n"),
    )
    .unwrap();
    run(root, git, &["add", "report.ts"]).await;
    run(
        root,
        git,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-qm",
            "Record marker",
        ],
    )
    .await;
    run(root, git, &["show", "HEAD:report.ts"])
        .await
        .lines()
        .find(|line| line.contains("return"))
        .unwrap()
        .trim()
        .into()
}

fn stdio(home: &Path, bin: &Path, process: ProcessMode) -> Definition {
    Definition::Stdio {
        program: "/usr/bin/env".into(),
        args: vec![
            format!("HOME={}", home.display()),
            "PATH=/usr/bin:/bin".into(),
            "CODEGRAPH_NO_DAEMON=1".into(),
            "CODEGRAPH_TELEMETRY=0".into(),
            bin.to_str().unwrap().into(),
            "serve".into(),
            "--mcp".into(),
            "--no-watch".into(),
            "--no-telemetry".into(),
        ],
        process,
    }
}

async fn connect(b: &mut Broker, s: &Session) -> String {
    let row = b.list(s).pop().unwrap();
    b.connect(s, &row.name, &row.revision).await.unwrap()
}

fn query(path: Option<&Path>) -> Map<String, Value> {
    let mut args = Map::from_iter([("query".into(), json!("checkoutReport"))]);
    if let Some(path) = path {
        args.insert("projectPath".into(), json!(path));
    }
    args
}

fn check_source(reply: CallToolResult, expected: &str, other: &str) {
    let source = reply
        .content
        .iter()
        .filter_map(|item| item.as_text())
        .map(|text| text.text.as_str())
        .collect::<String>();
    assert!(
        !reply.is_error.unwrap_or(false) && source.contains(expected) && !source.contains(other),
        "expected {expected}, got {source}"
    );
}

async fn verify(
    broker: &Broker,
    s: &Session,
    lease: &str,
    expected: &str,
    other: &str,
    args: Map<String, Value>,
) {
    let reply = broker
        .call(s, lease, TOOL, args)
        .unwrap()
        .result()
        .await
        .unwrap();
    check_source(reply, expected, other);
}

async fn private_stream(
    agent: Agent,
    wrong_checkout: &Path,
    explicit: Option<&Path>,
    expected: &str,
    other: &str,
) {
    let (server, client) = tokio::io::duplex(8192);
    let (server, client) = tokio::join!(agent.serve(server), ().serve(client));
    let _server = server.unwrap();
    let client = client.unwrap();
    let params = |args| CallToolRequestParams::new(TOOL).with_arguments(args);
    assert!(
        client
            .call_tool(params(query(Some(wrong_checkout))))
            .await
            .is_err()
    );
    if explicit.is_some() {
        assert!(client.call_tool(params(query(None))).await.is_err());
    }
    check_source(
        client.call_tool(params(query(explicit))).await.unwrap(),
        expected,
        other,
    );
}

async fn exercise(endpoint: Definition, sessions: &[Session; 2], markers: &[String; 2]) {
    let [a, b] = sessions;
    let [first, second] = markers;
    let isolated = matches!(
        endpoint,
        Definition::Stdio {
            process: ProcessMode::Isolated,
            ..
        }
    );
    let http = matches!(endpoint, Definition::Http { .. });
    let first_query = || query(http.then_some(a.workspace.as_path()));
    let second_query = || query(http.then_some(b.workspace.as_path()));
    let mut broker = Broker::default();
    broker
        .configure(a, Scope::Project, "index", Some(endpoint))
        .await
        .unwrap();
    let x = connect(&mut broker, a).await;
    let y = connect(&mut broker, b).await;
    let allow = || [TOOL.to_owned()].into();
    broker.grant(a, &x, allow()).unwrap();
    // Each request would route correctly for the lease owner with a grant.
    for (lease, args) in [(&x, first_query()), (&y, second_query())] {
        assert!(matches!(
            broker.call(b, lease, TOOL, args),
            Err(Problem::Denied)
        ));
    }
    broker.grant(b, &y, allow()).unwrap();
    if !http {
        assert_eq!(
            broker.list(a)[0].connection.as_ref().unwrap().consumers,
            if isolated { 1 } else { 2 }
        );
    }
    tokio::join!(
        verify(&broker, a, &x, first, second, first_query()),
        verify(&broker, b, &y, second, first, second_query())
    );
    broker.grant(a, &x, Default::default()).unwrap();
    assert!(matches!(
        broker.call(a, &x, TOOL, first_query()),
        Err(Problem::Denied)
    ));
    broker.end(a).await;
    verify(&broker, b, &y, second, first, second_query()).await;
    if isolated {
        broker.end(b).await;
        return;
    }
    assert!(matches!(
        broker.call(b, &y, TOOL, query(Some(&a.workspace))),
        Err(Problem::Denied)
    ));
    private_stream(
        broker.agent(b, &y).unwrap(),
        &a.workspace,
        http.then_some(b.workspace.as_path()),
        second,
        first,
    )
    .await;
    let index = b.workspace.join(".codegraph");
    let moved = b.workspace.join("moved-index");
    std::fs::rename(&index, &moved).unwrap();
    assert!(matches!(
        broker.call(b, &y, TOOL, second_query()),
        Err(Problem::Stale)
    ));
    std::fs::rename(moved, index).unwrap();
    broker.end(b).await;
}

#[tokio::test]
#[ignore = "requires an installed CodeGraph 1.6.7 executable; see docs/mcp-sharing.md"]
async fn linked_worktrees_return_their_own_committed_source() {
    timeout(Duration::from_secs(60), acceptance())
        .await
        .expect("CodeGraph acceptance exceeded one minute");
}
async fn acceptance() {
    let bin = PathBuf::from(
        std::env::var_os("CODEGRAPH_BIN").expect("set CODEGRAPH_BIN to the installed executable"),
    );
    assert!(bin.is_absolute());
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().canonicalize().unwrap();
    assert_eq!(run(&home, &bin, &["--version"]).await, "1.6.7");
    let left = home.join("left");
    let right = home.join("right");
    let git = Path::new("git");
    run(&home, git, &["init", "-q", "-b", "main", "left"]).await;
    let one = commit(&left, "alpine-copper").await;
    run(
        &left,
        git,
        &["worktree", "add", "-qb", "review", "../right"],
    )
    .await;
    let two = commit(&right, "coastal-cedar").await;
    assert_ne!(one, two);
    for tree in [&left, &right] {
        run(
            &home,
            &bin,
            &["init", "--yes", "--local-only", tree.to_str().unwrap()],
        )
        .await;
    }
    let project = left.join(".git");
    let sessions = [left.clone(), right].map(|workspace| Session {
        project: Some(project.clone()),
        workspace,
        agent: "inspect".into(),
        session: uuid::Uuid::new_v4().to_string(),
    });
    let markers = [one, two];
    exercise(
        stdio(&home, &bin, ProcessMode::Isolated),
        &sessions,
        &markers,
    )
    .await;
    exercise(
        stdio(
            &home,
            &bin,
            ProcessMode::Shared {
                directory: Some(left),
            },
        ),
        &sessions,
        &markers,
    )
    .await;

    // CodeGraph ships STDIO only. Expose one real child through the SDK's HTTP service.
    let relay = Session {
        workspace: home.clone(),
        ..sessions[0].clone()
    };
    let mut upstream = Broker::default();
    upstream
        .configure(
            &relay,
            Scope::Session,
            "relay",
            Some(stdio(&home, &bin, ProcessMode::Isolated)),
        )
        .await
        .unwrap();
    let lease = connect(&mut upstream, &relay).await;
    upstream
        .grant(&relay, &lease, [TOOL.to_owned()].into())
        .unwrap();
    let child = Arc::new(upstream);
    let owner = relay.clone();
    let service: StreamableHttpService<Agent, LocalSessionManager> = StreamableHttpService::new(
        move || Ok(child.agent(&owner, &lease).unwrap()),
        Default::default(),
        Default::default(),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let path = format!("/{}", uuid::Uuid::new_v4());
    let url = format!("http://{}{path}", listener.local_addr().unwrap());
    let app = axum::Router::new().route_service(&path, service);
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    exercise(Definition::Http { url, bearer: None }, &sessions, &markers).await;
    task.abort();
    let _ = task.await;
}
