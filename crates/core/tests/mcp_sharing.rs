use agentdesk_core::mcp::{Broker, Definition, Problem, ProcessMode, Scope, Session};
use axum::{
    Json, Router,
    extract::{ConnectInfo, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
};
use serde_json::{Value, json};
use std::{
    net::SocketAddr,
    path::Path,
    sync::{Arc, Mutex},
};

fn session(root: &Path, agent: &str) -> Session {
    Session {
        workspace: root.into(),
        project: root.parent().map(Path::to_owned),
        agent: agent.into(),
        session: "run".into(),
    }
}
type Log = Arc<Mutex<Vec<(SocketAddr, String, String)>>>;
async fn server(
    State(log): State<Log>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(request): Json<Value>,
) -> Response {
    let method = request["method"].as_str().unwrap();
    let auth = headers
        .get("authorization")
        .map(|v| v.to_str().unwrap())
        .unwrap_or_default();
    log.lock().unwrap().push((peer, auth.into(), method.into()));
    let result = match method {
        "server/discover" => return Json(json!({"id":request["id"],"jsonrpc":"2.0","error":{"code":-32602,"message":"Legacy server"}})).into_response(),
        "initialize" => {
            json!({"protocolVersion":"2025-11-25","capabilities":{"tools":{}},"serverInfo":{"name":"fixture","version":"1"}})
        }
        "notifications/initialized" => return StatusCode::ACCEPTED.into_response(),
        "tools/list" => json!({"tools":[{"name":"total","inputSchema":{"type":"object"}}]}),
        "tools/call" if request["params"]["arguments"]["fail"] == true => {
            return StatusCode::FORBIDDEN.into_response();
        }
        "tools/call" => json!({"content":[{"type":"text","text":"42"}]}),
        _ => return StatusCode::METHOD_NOT_ALLOWED.into_response(),
    };
    Json(json!({"id":request["id"],"jsonrpc":"2.0","result":result})).into_response()
}
async fn endpoint() -> (String, Log) {
    let log = Log::default();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let app = Router::new()
        .route("/mcp", post(server))
        .with_state(log.clone());
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap()
    });
    (url, log)
}
async fn connect(b: &mut Broker, s: &Session) -> String {
    let listing = b.list(s).pop().unwrap();
    b.connect(s, &listing.name, &listing.revision)
        .await
        .unwrap()
}
#[tokio::test]
async fn shares_http_connections_not_permissions_or_credentials() {
    let root = tempfile::tempdir().unwrap();
    let a = session(&root.path().join("one"), "builder");
    let b = session(&root.path().join("two"), "reviewer");
    let (url, log) = endpoint().await;
    let mut broker = Broker::default();
    let http = |token: &str| {
        Some(Definition::Http {
            url: url.clone(),
            bearer: Some(token.into()),
        })
    };
    broker
        .configure(&a, Scope::Project, "reports", http("synthetic-one"))
        .await
        .unwrap();
    let before = broker.list(&a).pop().unwrap();
    assert!(log.lock().unwrap().is_empty());
    let first = connect(&mut broker, &a).await;
    let second = connect(&mut broker, &b).await;
    assert_ne!(first, second);
    let listed = serde_json::to_string(&broker.list(&a)).unwrap();
    assert!(!listed.contains("synthetic-one") && !listed.contains(&url));
    let allow = || ["total".into()].into();
    assert_eq!(broker.grant(&b, &first, allow()), Err(Problem::Denied));
    assert_eq!(
        broker.grant(&a, &first, ["unlisted".into()].into()),
        Err(Problem::Denied)
    );
    broker.grant(&a, &first, allow()).unwrap();
    assert_eq!(
        broker
            .call(&b, &second, "total", Default::default())
            .err()
            .unwrap(),
        Problem::Denied
    );
    assert_eq!(
        broker
            .call(&b, &first, "total", Default::default())
            .err()
            .unwrap(),
        Problem::Denied
    );
    assert!(
        !broker
            .call(&a, &first, "total", Default::default())
            .unwrap()
            .result()
            .await
            .unwrap()
            .is_error
            .unwrap_or(false)
    );
    broker.grant(&a, &first, Default::default()).unwrap();
    assert_eq!(
        broker
            .call(&a, &first, "total", Default::default())
            .err()
            .unwrap(),
        Problem::Denied
    );
    {
        let events = log.lock().unwrap();
        assert_eq!(events.iter().filter(|e| e.2 == "tools/list").count(), 2);
        assert_eq!(events.iter().filter(|e| e.2 == "tools/call").count(), 1);
        assert!(
            events
                .iter()
                .all(|e| e.0 == events[0].0 && e.1 == "Bearer synthetic-one")
        );
    }
    broker
        .configure(&b, Scope::Workspace, "reports", http("synthetic-two"))
        .await
        .unwrap();
    assert_eq!(broker.grant(&b, &second, allow()), Err(Problem::Denied));
    assert_eq!(
        broker
            .connect(&b, "reports", &before.revision)
            .await
            .unwrap_err(),
        Problem::Stale
    );
    let replacement = connect(&mut broker, &b).await;
    {
        let events = log.lock().unwrap();
        let last = events.last().unwrap();
        assert_ne!(events[0].0, last.0);
        assert_eq!(last.1, "Bearer synthetic-two");
    }
    broker.grant(&b, &replacement, allow()).unwrap();
    assert_eq!(
        broker
            .call(
                &b,
                &replacement,
                "total",
                serde_json::Map::from_iter([("fail".into(), json!(true))])
            )
            .unwrap()
            .result()
            .await
            .unwrap_err(),
        Problem::Unavailable
    );
    assert!(broker.list(&b)[0].connection.as_ref().unwrap().closed);
    broker.disconnect(&a, &first).await.unwrap();
}

#[tokio::test]
async fn masks_inherited_definitions_and_releases_only_the_selected_session() {
    let root = tempfile::tempdir().unwrap();
    let a = session(root.path(), "builder");
    let b = session(root.path(), "reviewer");
    let path = root.path().join(".agents/skills/summary");
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(
        path.join("SKILL.md"),
        "---\nname: summary\ndescription: Summarize\n---\nWrite a report.",
    )
    .unwrap();
    let mut broker = Broker::default();
    let name = "skills";
    broker
        .configure(
            &a,
            Scope::Global,
            name,
            Some(Definition::Stdio {
                process: ProcessMode::Shared { directory: None },
                program: env!("CARGO_BIN_EXE_agentdesk-skills").into(),
                args: vec![
                    "tools".into(),
                    root.path()
                        .canonicalize()
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                ],
            }),
        )
        .await
        .unwrap();
    let first = connect(&mut broker, &a).await;
    let second = connect(&mut broker, &b).await;
    broker
        .configure(&a, Scope::Session, name, Some(Definition::Disabled))
        .await
        .unwrap();
    assert!(broker.list(&a)[0].transport.is_none());
    assert_eq!(
        broker
            .connect(&a, name, &broker.list(&a)[0].revision)
            .await
            .unwrap_err(),
        Problem::Denied
    );
    assert_eq!(
        broker.grant(&a, &first, Default::default()),
        Err(Problem::Denied)
    );
    broker.end(&a).await;
    assert_eq!(broker.list(&a)[0].scope, Scope::Global);
    broker
        .grant(&b, &second, ["summary".into()].into())
        .unwrap();
    let value = broker
        .call(&b, &second, "summary", Default::default())
        .unwrap()
        .result()
        .await
        .unwrap();
    assert!(
        serde_json::to_string(&value)
            .unwrap()
            .contains("Write a report.")
    );
    broker.end(&b).await;
    assert!(broker.list(&b)[0].connection.is_none());
}

#[tokio::test]
async fn invalid_updates_leave_the_reviewed_definition_in_place_and_failed_starts_grant_nothing() {
    let root = tempfile::tempdir().unwrap();
    let owner = session(root.path(), "reviewer");
    let mut broker = Broker::default();
    broker
        .configure(
            &owner,
            Scope::Workspace,
            "reports",
            Some(Definition::Stdio {
                process: ProcessMode::Shared { directory: None },
                program: root.path().join("not-installed"),
                args: vec![],
            }),
        )
        .await
        .unwrap();
    let known = broker.list(&owner).pop().unwrap();
    for url in [
        "http://example.invalid/mcp",
        "https://user@example.invalid/mcp",
        "https://example.invalid/mcp?credential=private",
        "file:///example",
    ] {
        assert_eq!(
            broker
                .configure(
                    &owner,
                    Scope::Workspace,
                    "reports",
                    Some(Definition::Http {
                        url: url.into(),
                        bearer: None
                    })
                )
                .await,
            Err(Problem::Invalid)
        );
    }
    assert_eq!(
        broker.connect(&owner, "reports", &known.revision).await,
        Err(Problem::Unavailable)
    );
    assert!(broker.list(&owner)[0].connection.is_none());
}
