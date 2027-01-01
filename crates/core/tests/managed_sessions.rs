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

#[test]
fn archive_requires_consent_and_preserves_the_request_across_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("profile");
    let mut desk = Desk::load(&state, "en").unwrap();
    let root = open(&mut desk, &tmp.path().join("work"));
    let request = |action| manage(&root, action);
    let start = desk
        .dispatch(request(json!({"kind":"start","agent":"archivist"})))
        .unwrap();
    let id = start.managed_mcp.unwrap().sessions[0].id.clone();
    let draft = "  unsent: 기록\n";
    let close = |consent: bool| {
        request(json!({"kind":"manage","session":id,"operation":{
        "kind":"archive","consent":consent,"draft":draft,"provider":"codex"}}))
    };
    let denied = desk.dispatch(close(false)).unwrap().managed_mcp.unwrap();
    assert_eq!(denied.sessions[0].id, id);
    let closed = desk.dispatch(close(true)).unwrap().managed_mcp.unwrap();
    assert!(closed.sessions.is_empty());
    drop(desk);
    let mut restarted = Desk::load(&state, "en").unwrap();
    let history = |operation| request(json!({"kind":"history","operation":operation}));
    let list = restarted
        .dispatch(history(json!({"kind":"browse"})))
        .unwrap();
    let view = serde_json::to_value(list.managed_mcp.unwrap()).unwrap();
    assert!(!view.to_string().contains("unsent"));
    assert_eq!(view["history"]["entries"][0]["id"], id);
    let read = restarted
        .dispatch(history(json!({"kind":"read","id":id})))
        .unwrap();
    let view = serde_json::to_value(read.managed_mcp.unwrap()).unwrap();
    assert_eq!(view["history"]["opened"]["draft"], draft);
}

fn library(desk: &mut Desk, root: &str, op: Value) -> Value {
    let snapshot = desk
        .dispatch(manage(root, json!({"kind":"history","operation":op})))
        .unwrap();
    serde_json::to_value(snapshot.managed_mcp.unwrap()).unwrap()
}
fn archive(desk: &mut Desk, root: &str, draft: &str) -> Value {
    let session = desk
        .dispatch(manage(root, json!({"kind":"start","agent":"Archive-Test"})))
        .unwrap()
        .managed_mcp
        .unwrap()
        .sessions
        .last()
        .unwrap()
        .id
        .clone();
    let view=desk.dispatch(manage(root,json!({"kind":"manage","session":session,"operation":{"kind":"archive","draft":draft,"provider":"claude","consent":true}}))).unwrap();
    serde_json::to_value(view.managed_mcp.unwrap()).unwrap()
}
fn finished(desk: &mut Desk) -> Value {
    let start = std::time::Instant::now();
    loop {
        let view = desk
            .dispatch(Request::Snapshot)
            .unwrap()
            .managed_mcp
            .unwrap();
        if !view.packing {
            return serde_json::to_value(view.history.unwrap()).unwrap();
        }
        assert!(start.elapsed().as_secs() < 10);
        std::thread::yield_now();
    }
}
fn file(profile: &Path, id: &str) -> std::path::PathBuf {
    let root = std::fs::read_dir(profile.join("sessions-v1"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    root.join(format!("{id}.session"))
}

#[test]
fn session_archive_cancellation_restart_and_stale_compressor_never_erase_the_original() {
    use std::fs;
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("profile");
    let load = || Desk::load(&state, "en").unwrap();
    let mut first = load();
    let root = open(&mut first, &tmp.path().join("work"));
    let draft = "🗂️ session line\r\n".repeat(8000);
    let view = archive(&mut first, &root, &draft);
    let id = view["history"]["packing"].as_str().unwrap();
    let path = file(&state, id);
    let original = fs::read(&path).unwrap();
    let cancel = json!({"kind":"cancel","id":id});
    library(&mut first, &root, cancel);
    assert_eq!(finished(&mut first)["result"], "cancelled");
    assert_eq!(fs::read(&path).unwrap(), original);
    let pack = json!({"kind":"compress","id":id,"revision":1});
    library(&mut first, &root, pack.clone());
    drop(first);
    let mut first = load();
    let mut second = load();
    let list = json!({"kind":"browse"});
    let read = json!({"kind":"read","id":id});
    for desk in [&mut first, &mut second] {
        library(desk, &root, list.clone());
        assert_eq!(
            library(desk, &root, read.clone())["history"]["opened"]["draft"],
            draft
        );
    }
    assert_eq!(fs::read(&path).unwrap(), original);
    library(&mut first, &root, pack.clone());
    assert_eq!(
        library(&mut first, &root, pack.clone())["problem"],
        "archive_busy"
    );
    let restore = json!({"kind":"set_archived","id":id,"revision":1,"archived":false});
    assert_eq!(
        library(&mut second, &root, restore.clone())["history"]["entries"][0]["archived"],
        false
    );
    assert_eq!(finished(&mut first)["result"], "failed");
    assert_eq!(library(&mut first, &root, restore)["problem"], "stale");
    let mut restarted = load();
    let view = library(&mut restarted, &root, list);
    assert_eq!(view["history"]["entries"][0]["archived"], false);
    assert_eq!(
        library(&mut restarted, &root, read)["history"]["opened"]["draft"],
        draft
    );
}

#[test]
fn session_archive_byte_exact_readthrough_integrity_and_move() {
    use std::fs;
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("profile");
    let mut desk = Desk::load(&state, "en").unwrap();
    let root = open(&mut desk, &tmp.path().join("work"));
    let draft = "  Hello\t안녕\r\n".repeat(6000);
    let before = std::time::Instant::now();
    let view = archive(&mut desk, &root, &draft);
    let id = view["history"]["packing"].as_str().unwrap();
    let path = file(&state, id);
    let raw = fs::metadata(&path).unwrap().len();
    assert_eq!(finished(&mut desk)["result"], "saved");
    let time = before.elapsed();
    let gzip = fs::metadata(&path).unwrap().len();
    assert!(raw >= gzip + 4096);
    drop(desk);
    let mut desk = Desk::load(&state, "en").unwrap();
    let list = json!({"kind":"browse"});
    let read = json!({"kind":"read","id":id});
    let start = std::time::Instant::now();
    let index = library(&mut desk, &root, list.clone());
    let listed = start.elapsed();
    assert_eq!(index["history"]["entries"][0]["gzip"], true);
    assert!(index["history"]["opened"].is_null());
    let start = std::time::Instant::now();
    let opened = library(&mut desk, &root, read.clone());
    let latency = start.elapsed();
    assert_eq!(opened["history"]["opened"]["draft"], draft);
    println!(
        "session archive: {raw} -> {gzip} bytes; close to packed {time:?}, list {listed:?}, open {latency:?}"
    );
    for (revision, archived) in [(2, false), (3, true)] {
        let moved = library(
            &mut desk,
            &root,
            json!({"kind":"set_archived","id":id,"revision":revision,"archived":archived}),
        );
        assert_eq!(moved["history"]["entries"][0]["archived"], archived);
        assert_eq!(
            library(&mut desk, &root, read.clone())["history"]["opened"],
            opened["history"]["opened"]
        );
    }
    let original = fs::read(&path).unwrap();
    let mut corrupt = original.clone();
    // The gzip timestamp does not affect decoded text. Check stored bytes too.
    let payload = corrupt.iter().position(|b| *b == b'\n').unwrap() + 1;
    corrupt[payload + 4] ^= 1;
    fs::write(&path, &corrupt).unwrap();
    assert_eq!(
        library(&mut desk, &root, read.clone())["problem"],
        "archive_unavailable"
    );
    let mut corrupt = original.clone();
    *corrupt.last_mut().unwrap() ^= 1;
    fs::write(&path, &corrupt).unwrap();
    let rejected = library(&mut desk, &root, read.clone());
    assert_eq!(rejected["problem"], "archive_unavailable");
    assert!(rejected["history"]["opened"].is_null());
    assert_eq!(
        library(
            &mut desk,
            &root,
            json!({"kind":"set_archived","id":id,"revision":4,"archived":false})
        )["problem"],
        "archive_unavailable"
    );
    assert_eq!(fs::read(&path).unwrap(), corrupt);
    fs::write(&path, b"{").unwrap();
    assert_eq!(
        library(&mut desk, &root, list.clone())["history"]["unreadable"],
        1
    );
    fs::write(&path, original).unwrap();
    library(&mut desk, &root, list);
    fs::remove_file(&path).unwrap();
    assert_eq!(
        library(&mut desk, &root, read)["problem"],
        "archive_unavailable"
    );
}

#[test]
fn session_archive_small_and_low_savings_records_stay_plain_and_scoped() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("profile");
    let mut desk = Desk::load(&state, "en").unwrap();
    let root = open(&mut desk, &tmp.path().join("work"));
    let small = archive(&mut desk, &root, "short");
    assert_eq!(small["packing"], false);
    let entry = &small["history"]["entries"][0];
    let id = entry["id"].as_str().unwrap();
    assert_eq!(entry["gzip"], false);
    let noise = (0..260)
        .map(|_| uuid::Uuid::new_v4().simple().to_string())
        .collect::<String>();
    let view = archive(&mut desk, &root, &noise);
    assert_eq!(view["packing"], true);
    assert_eq!(finished(&mut desk)["result"], "kept_original");
    let other = open(&mut desk, &tmp.path().join("other"));
    assert_eq!(
        library(&mut desk, &other, json!({"kind":"browse"}))["history"]["entries"],
        json!([])
    );
    for foreign in [id, "../workspace-v1.json"] {
        let rejected = library(&mut desk, &other, json!({"kind":"read","id":foreign}));
        assert!(!rejected["problem"].is_null());
        assert!(rejected["history"]["opened"].is_null());
    }
}

#[test]
fn archive_publication_failure_leaves_the_session_and_other_files_intact() {
    let tmp = tempfile::tempdir().unwrap();
    let profile = tmp.path().join("profile");
    let mut desk = Desk::load(&profile, "en").unwrap();
    let root = open(&mut desk, &tmp.path().join("repo"));
    let obstruction = profile.join("sessions-v1");
    std::fs::write(&obstruction, b"unrelated").unwrap();
    let rejected = archive(&mut desk, &root, "retry this draft");
    assert_eq!(rejected["problem"], "archive_unavailable");
    assert_eq!(rejected["sessions"][0]["agent"], "Archive-Test");
    assert_eq!(std::fs::read(&obstruction).unwrap(), b"unrelated");
    std::fs::remove_file(obstruction).unwrap();
    let id = &rejected["sessions"][0]["id"];
    let closed = desk
        .dispatch(manage(
            &root,
            json!({"kind":"manage","session":id,"operation":{
        "kind":"archive","provider":"codex","draft":"retry this draft","consent":true}}),
        ))
        .unwrap();
    assert!(closed.managed_mcp.unwrap().sessions.is_empty());
    assert_eq!(
        library(&mut desk, &root, json!({"kind":"read","id":id}))["history"]["opened"]["draft"],
        "retry this draft"
    );
}
