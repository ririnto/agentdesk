use agentdesk_core::{ActivityKind, Desk, Error, Request, SessionDraft, Snapshot, Workspace};
use std::fs;
use std::path::Path;
use std::process::Command;

fn open(desk: &mut Desk, directory: &Path) -> String {
    assert!(
        Command::new("git")
            .args(["init", "--quiet", "--initial-branch", "main"])
            .arg(directory)
            .status()
            .unwrap()
            .success()
    );
    desk.dispatch(Request::Open {
        path: directory.to_str().unwrap().into(),
    })
    .unwrap()
    .active
    .unwrap()
}

fn workspace<'a>(snapshot: &'a Snapshot, root: &str) -> &'a Workspace {
    snapshot
        .workspaces
        .iter()
        .find(|workspace| workspace.root == root)
        .unwrap()
}

fn duplicate(desk: &mut Desk, root: &str, name: &str, text: &str) -> Snapshot {
    desk.dispatch(Request::DuplicateSessionDraft {
        root: root.into(),
        draft: SessionDraft {
            name: name.into(),
            text: text.into(),
        },
    })
    .unwrap()
}

#[test]
fn duplicate_keeps_source_and_copy_durable_across_selection_and_restart() {
    let fixture = tempfile::tempdir().unwrap();
    let profile = fixture.path().join("profile");
    let mut desk = Desk::load(&profile, "en").unwrap();
    let root = open(&mut desk, &fixture.path().join("one"));
    let other = open(&mut desk, &fixture.path().join("two"));
    desk.dispatch(Request::SaveDraft {
        root: other.clone(),
        text: "Unrelated work".into(),
    })
    .unwrap();
    let first = duplicate(&mut desk, &root, "a", "First pending edit");
    let first = workspace(&first, &root);
    assert_eq!(first.draft, "First pending edit");
    assert_eq!(first.session_drafts[0].text, first.draft);
    assert_eq!(first.selected_session_draft.as_deref(), Some("a"));

    let second = duplicate(&mut desk, &root, "b", "Second pending edit");
    let before = workspace(&second, &root);
    assert_eq!(before.session_drafts[0].text, "Second pending edit");
    assert_eq!(before.session_drafts[0].text, before.session_drafts[1].text);
    assert_eq!(before.selected_session_draft.as_deref(), Some("b"));
    let persisted = fs::read(profile.join("workspace-v1.json")).unwrap();
    assert!(matches!(
        desk.dispatch(Request::DuplicateSessionDraft {
            root: root.clone(),
            draft: SessionDraft {
                name: " A ".into(),
                text: "Rejected edit".into(),
            },
        }),
        Err(Error::DuplicateSessionDraft)
    ));
    assert_eq!(
        fs::read(profile.join("workspace-v1.json")).unwrap(),
        persisted
    );
    assert_eq!(
        workspace(&desk.dispatch(Request::Snapshot).unwrap(), &root),
        before
    );

    desk.dispatch(Request::SaveDraft {
        root: root.clone(),
        text: "Only the copy changes".into(),
    })
    .unwrap();
    desk.dispatch(Request::RenameSessionDraft {
        root: root.clone(),
        name: "B".into(),
    })
    .unwrap();
    drop(desk);
    let mut desk = Desk::load(&profile, "en").unwrap();
    let snapshot = desk.dispatch(Request::Snapshot).unwrap();
    let reloaded = workspace(&snapshot, &root);
    assert_eq!(reloaded.draft, "First pending edit");
    assert_eq!(reloaded.session_drafts[0].text, "Second pending edit");
    assert_eq!(reloaded.session_drafts[1].text, "Only the copy changes");
    assert_eq!(reloaded.selected_session_draft.as_deref(), Some("B"));
    assert_eq!(workspace(&snapshot, &other).draft, "Unrelated work");
    assert!(matches!(
        desk.dispatch(Request::SelectSessionDraft {
            root: root.clone(),
            name: Some("b".into()),
        }),
        Err(Error::UnknownSessionDraft)
    ));
    assert_eq!(
        workspace(&desk.dispatch(Request::Snapshot).unwrap(), &root),
        reloaded
    );
    assert!(matches!(
        desk.dispatch(Request::DeleteSessionDraft {
            root: root.clone(),
            name: "a".into(),
        }),
        Err(Error::UnknownSessionDraft)
    ));
    let deleted = desk
        .dispatch(Request::DeleteSessionDraft {
            root: root.clone(),
            name: "B".into(),
        })
        .unwrap();
    assert_eq!(workspace(&deleted, &root).selected_session_draft, None);
    assert_eq!(workspace(&deleted, &root).session_drafts.len(), 1);
    assert_eq!(workspace(&deleted, &root).session_drafts[0].name, "a");
}

#[test]
fn failed_persist_does_not_publish_a_draft_in_memory() {
    let fixture = tempfile::tempdir().unwrap();
    let profile = fixture.path().join("profile");
    let mut desk = Desk::load(&profile, "en").unwrap();
    let root = open(&mut desk, &fixture.path().join("one"));
    let prior = desk
        .dispatch(Request::SaveDraft {
            root: root.clone(),
            text: "Saved before failure".into(),
        })
        .unwrap();
    let file = profile.join("workspace-v1.json");
    let held = profile.join("held.json");
    let saved = fs::read(&file).unwrap();
    fs::rename(&file, &held).unwrap();
    fs::create_dir(&file).unwrap();
    assert!(matches!(
        desk.dispatch(Request::CreateSessionDraft {
            root: root.clone(),
            name: "a".into(),
        }),
        Err(Error::StorageUnavailable)
    ));
    let after = desk.dispatch(Request::Snapshot).unwrap();
    assert_eq!(workspace(&after, &root), workspace(&prior, &root));
    assert_eq!(fs::read(&held).unwrap(), saved);
    fs::remove_dir(&file).unwrap();
    fs::rename(&held, &file).unwrap();
    drop(desk);
    let mut desk = Desk::load(&profile, "en").unwrap();
    let reloaded = desk.dispatch(Request::Snapshot).unwrap();
    assert_eq!(workspace(&reloaded, &root), workspace(&prior, &root));
    let retry = desk
        .dispatch(Request::CreateSessionDraft {
            root: root.clone(),
            name: "a".into(),
        })
        .unwrap();
    let committed = workspace(&retry, &root);
    assert_eq!(committed.selected_session_draft.as_deref(), Some("a"));
    let previous_activity = &workspace(&prior, &root).activity;
    assert_eq!(committed.activity.len(), previous_activity.len() + 1);
    assert_eq!(
        &committed.activity[..previous_activity.len()],
        previous_activity.as_slice()
    );
    assert_eq!(
        committed.activity.last().unwrap().kind,
        ActivityKind::DraftCreated
    );
    drop(desk);
    let mut desk = Desk::load(&profile, "en").unwrap();
    assert_eq!(
        workspace(&desk.dispatch(Request::Snapshot).unwrap(), &root),
        committed
    );
}
