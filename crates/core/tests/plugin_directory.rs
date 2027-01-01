use agentdesk_core::{Desk, Request};
use serde_json::{Value, json};
use std::{fs, path::Path};

fn put(root: &Path, file: &str, data: &str) {
    let path = root.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

fn inspect(root: &Path) -> Value {
    inspect_native(root, None)
}

fn inspect_native(root: &Path, native: Option<&str>) -> Value {
    let profile = tempfile::tempdir().unwrap();
    let mut desk = Desk::load(profile.path(), "en").unwrap();
    let request: Request = serde_json::from_value(json!({"kind":"import_plugin_inventory", "input":{"state":"directory", "native":native,"root":root.canonicalize().unwrap()}})).unwrap();
    serde_json::to_value(desk.dispatch(request).unwrap().plugins).unwrap()
}

#[test]
fn canonical_package_uses_fixed_files_and_exactly_one_overlay() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(
        root,
        ".codex-plugin/plugin.json",
        r#"{"name":"legacy","apps":"./private.json","onboardingSkill":"./skills/setup/SKILL.md"}"#,
    );
    put(
        root,
        ".claude-plugin/plugin.json",
        r#"{"name":"claude","agents":"./private.md"}"#,
    );
    put(
        root,
        "plugin.json",
        r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json","name":"acme.review","version":"not semver","skills":"./private","extensions":{"com.openai":{"hooks":"./private.json"},"com.example":{"private":false}}}"#,
    );
    put(
        root,
        "skills/review/SKILL.md",
        "---\nname: review\ndescription: private\n---\nsecret body",
    );
    put(root, "skills/invalid/SKILL.md", "invalid");
    put(
        root,
        "mcp.json",
        r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json","mcpServers":{"private":{"type":"stdio","command":"secret"},"bad":null}}"#,
    );
    put(
        root,
        "hooks.json",
        r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/hooks.schema.json","hooks":{"Stop":[{"command":"secret"},{"command":"private"}]}}"#,
    );
    let result = inspect(root);
    assert_eq!(result["name"], "acme.review");
    assert_eq!(result["schema"], "1.1.0");
    assert_eq!(result["ignored_fields"], 1);
    assert_eq!(result["skills"], json!({"declared":1,"skipped":1}));
    assert_eq!(result["mcp"], json!({"declared":1,"skipped":1}));
    assert_eq!(result["hooks"], json!({"declared":2,"skipped":0}));
    assert_eq!(
        result["overlay"],
        json!({"source":"inline","features":["hooks"]})
    );
    for hidden in [
        "private",
        "secret",
        "legacy",
        "claude",
        "installed",
        root.to_str().unwrap(),
    ] {
        assert!(!result.to_string().contains(hidden));
    }
    put(
        root,
        "plugin.json",
        r#"{"$schema":"https://agent-plugins.org/schemas/1.0.0/plugin.schema.json","name":"acme"}"#,
    );
    let old = inspect(root);
    assert_eq!(old["schema"], "1.0.0");
    assert_eq!(
        old["overlay"],
        json!({"source":"legacy","features":["apps","onboarding"]})
    );
    assert_eq!(old["mcp"], Value::Null);
    assert_eq!(old["skills"]["declared"], 1);
    assert_eq!(old["hooks"], Value::Null);
}

#[test]
fn only_absence_allows_native_fallback() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, ".claude-plugin/plugin.json", r#"{"name":"claude"}"#);
    assert_eq!(inspect(root)["manifest"]["name"], "claude");
    put(
        root,
        ".codex-plugin/plugin.json",
        r#"{"name":"legacy","skills":"./skills/","mcpServers":"./.mcp.json"}"#,
    );
    assert_eq!(inspect(root)["state"], "invalid");
    assert_eq!(
        inspect_native(root, Some("claude"))["manifest"]["name"],
        "claude"
    );
    assert_eq!(
        inspect_native(root, Some("codex"))["features"],
        json!(["skills", "mcp"])
    );
    fs::remove_file(root.join(".claude-plugin/plugin.json")).unwrap();
    assert_eq!(inspect_native(root, Some("claude"))["state"], "invalid");
    let native = inspect(root);
    assert_eq!(native["name"], "legacy");
    assert_eq!(native["features"], json!(["skills", "mcp"]));
    for value in [
        "{",
        r#"{"name":"unversioned"}"#,
        r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json","name":"Bad"}"#,
        r#"{"$schema":"https://agent-plugins.org/schemas/2.0.0/plugin.schema.json","name":"future"}"#,
    ] {
        put(root, "plugin.json", value);
        assert_eq!(inspect(root)["state"], "invalid");
        assert_eq!(inspect_native(root, Some("codex"))["state"], "invalid");
    }
    for field in [
        r#""name":"Bad""#,
        r#""author":{"other":1}"#,
        r#""extensions":{"com.openai":false}"#,
        r#""keywords":[2]"#,
        r#""version":null"#,
        r#""extensions":{"com.openai":{},"com.openai":{}}"#,
    ] {
        put(
            root,
            "plugin.json",
            &format!(
                r#"{{"$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json","name":"good",{field}}}"#
            ),
        );
        assert_eq!(inspect(root)["state"], "invalid");
    }
    fs::remove_file(root.join("plugin.json")).unwrap();
    put(
        root,
        "alias.json",
        r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json","name":"linked"}"#,
    );
    fs::hard_link(root.join("alias.json"), root.join("plugin.json")).unwrap();
    assert_eq!(inspect(root)["state"], "invalid");
}

#[cfg(unix)]
#[test]
fn rejects_redirected_manifest_and_isolates_redirected_components() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("package");
    put(&root, ".codex-plugin/plugin.json", r#"{"name":"fallback"}"#);
    symlink("../missing", root.join("plugin.json")).unwrap();
    assert_eq!(inspect(&root)["state"], "invalid");
    fs::remove_file(root.join("plugin.json")).unwrap();
    put(
        &root,
        "plugin.json",
        r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json","name":"reports","extensions":{"com.openai":{}}}"#,
    );
    symlink("..", root.join("skills")).unwrap();
    put(
        dir.path(),
        "private.json",
        r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json","mcpServers":{}}"#,
    );
    symlink("../private.json", root.join("mcp.json")).unwrap();
    let report = inspect(&root);
    assert_eq!(report["overlay"], json!({"source":"inline","features":[]}));
    assert_eq!(report["skills"], Value::Null);
    assert_eq!(report["mcp"], Value::Null);
    assert_eq!(report["hooks"]["declared"], 0);
}
