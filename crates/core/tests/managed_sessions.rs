use agentdesk_core::{Desk, Error, Request};
use serde_json::{Value, json};
use std::{path::Path, process::Command};

fn open(desk: &mut Desk, path: &Path) -> String {
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .arg(path)
            .status()
            .unwrap()
            .success()
    );
    desk.dispatch(Request::Open {
        path: path.to_string_lossy().into_owned(),
    })
    .unwrap()
    .active
    .unwrap()
}

fn manage(root: &str, action: Value) -> Request {
    serde_json::from_value(json!({"kind":"manage_mcp", "input": {"root": root, "action": action}}))
        .unwrap()
}

#[test]
fn scope_and_consent_survive_selection_but_not_close_or_restart() {
    let fixture = tempfile::tempdir().unwrap();
    let state = fixture.path().join("state");
    let mut desk = Desk::load(&state, "en").unwrap();
    let start = || json!({"kind":"start","agent":"author"});
    let atlas = open(&mut desk, &fixture.path().join("atlas"));
    let session = desk
        .dispatch(manage(&atlas, start()))
        .unwrap()
        .managed_mcp
        .unwrap()
        .sessions
        .remove(0)
        .id;
    let operation = |op: Value| json!({"kind":"manage","session":session,"operation":op});
    let define = manage(
        &atlas,
        operation(
            json!({"kind":"define","scope":"global","name":"reports","definition":{
                "transport":"http", "url":"https://synthetic.invalid/private-server", "bearer":"fixture-private-bearer"
            }}),
        ),
    );
    let snapshot = desk.dispatch(define).unwrap();
    let observed = serde_json::to_string(&snapshot).unwrap();
    assert!(!observed.contains("private-server") && !observed.contains("fixture-private-bearer"));
    let view = snapshot.managed_mcp.unwrap();
    let revision = &view.sessions[0].servers[0].revision;
    let connect = || {
        operation(json!({"kind":"connect","name":"reports","revision":revision,"consent":false}))
    };
    let result = desk
        .dispatch(manage(&atlas, connect()))
        .unwrap()
        .managed_mcp
        .unwrap();
    assert_eq!(result.problem, Some(agentdesk_core::mcp::Problem::Denied));
    let second = open(&mut desk, &fixture.path().join("second"));
    assert!(matches!(
        desk.dispatch(manage(&atlas, connect())),
        Err(Error::UnknownWorkspace)
    ));
    assert_eq!(
        desk.dispatch(manage(&second, connect()))
            .unwrap()
            .managed_mcp
            .unwrap()
            .problem,
        Some(agentdesk_core::mcp::Problem::Stale)
    );
    let other = desk
        .dispatch(manage(&second, start()))
        .unwrap()
        .managed_mcp
        .unwrap();
    assert_eq!(other.sessions[0].servers[0].revision, *revision);
    assert!(other.sessions[0].servers[0].connection.is_none());
    let selected = desk
        .dispatch(Request::Select {
            root: atlas.clone(),
        })
        .unwrap();
    assert_eq!(selected.managed_mcp.unwrap().sessions[0].id, session);
    desk.dispatch(Request::Close {
        root: atlas.clone(),
    })
    .unwrap();
    let reopened = desk
        .dispatch(Request::Reopen {
            root: atlas.clone(),
        })
        .unwrap();
    assert!(reopened.managed_mcp.unwrap().sessions.is_empty());
    assert_eq!(
        desk.dispatch(manage(&atlas, connect()))
            .unwrap()
            .managed_mcp
            .unwrap()
            .problem,
        Some(agentdesk_core::mcp::Problem::Stale)
    );
    drop(desk);
    let mut restored = Desk::load(&state, "en").unwrap();
    let fresh = restored
        .dispatch(manage(&atlas, start()))
        .unwrap()
        .managed_mcp
        .unwrap();
    assert!(fresh.sessions[0].servers.is_empty());
}
