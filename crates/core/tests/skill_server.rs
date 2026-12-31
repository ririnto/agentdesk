use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdout, Command, Stdio},
};

struct Client {
    process: Child,
    responses: BufReader<ChildStdout>,
    id: u64,
}

impl Client {
    fn connect(mode: &str, root: &Path) -> Self {
        let mut process = Command::new(env!("CARGO_BIN_EXE_agentdesk-skills"))
            .arg(mode)
            .arg(root.canonicalize().unwrap())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let responses = BufReader::new(process.stdout.take().unwrap());
        let mut client = Self {
            process,
            responses,
            id: 0,
        };
        let response=client.request("initialize",json!({"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}));
        assert!(
            response["result"]["capabilities"][mode].is_object(),
            "{response}"
        );
        client.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
        client
    }

    fn send(&mut self, message: Value) {
        writeln!(self.process.stdin.as_mut().unwrap(), "{message}").unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        self.send(json!({"jsonrpc":"2.0","method":method,"id":self.id,"params":params}));
        let mut line = String::new();
        self.responses.read_line(&mut line).unwrap();
        let response: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(response["id"], self.id);
        response
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        drop(self.process.stdin.take());
        let _ = self.process.wait();
    }
}

fn skill(root: &Path, source: &str, name: &str, flags: &str, policy: bool) {
    let folder = root.join(source).join("skills").join(name);
    fs::create_dir_all(folder.join("agents")).unwrap();
    fs::write(
        folder.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: Use {name}\n{flags}---\nInstructions for {name}"),
    )
    .unwrap();
    fs::write(
        folder.join("agents/openai.yaml"),
        format!("policy:\n  allow_implicit_invocation: {policy}\n"),
    )
    .unwrap();
}

#[test]
fn model_tools_and_explicit_prompts_have_independent_live_permissions() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    skill(
        path,
        ".agents",
        "automatic",
        "user-invocable: false\n",
        true,
    );
    skill(
        path,
        ".claude",
        "manual",
        "disable-model-invocation: true\n",
        true,
    );
    skill(
        path,
        ".agents",
        "codex",
        "disable-model-invocation: false\n",
        false,
    );
    skill(path, ".agents", "blocked", "user-invocable: false\n", false);
    skill(path, ".agents", "shared", "", true);
    let mut model = Client::connect("tools", path);
    let mut user = Client::connect("prompts", path);
    let tools = model.request("tools/list", json!({}));
    let prompts = user.request("prompts/list", json!({}));
    for private in ["manual", "codex", "blocked", "Instructions"] {
        assert!(!tools.to_string().contains(private));
    }
    for private in ["automatic", "blocked", "Instructions"] {
        assert!(!prompts.to_string().contains(private));
    }
    assert!(tools.to_string().contains("Use automatic"));
    assert!(prompts.to_string().contains("Use manual"));
    for name in ["manual", "codex", "blocked", "../manual", "missing"] {
        let denied = model.request("tools/call", json!({"name":name,"arguments":{}}));
        assert!(denied["error"].is_object(), "{denied}");
        assert!(!denied.to_string().contains("Instructions"));
    }
    for name in ["manual", "codex", "shared"] {
        let result = user.request("prompts/get", json!({"name":name}));
        assert_eq!(
            result["result"]["messages"][0]["content"]["text"],
            format!("Instructions for {name}")
        );
    }
    for name in ["automatic", "blocked"] {
        assert!(user.request("prompts/get", json!({"name":name}))["error"].is_object());
    }
    assert!(model.request("prompts/get", json!({"name":"manual"}))["error"].is_object());
    assert!(model.request("prompts/list", json!({}))["error"].is_object());
    assert!(user.request("tools/call", json!({"name":"automatic"}))["error"].is_object());
    let result = model.request("tools/call", json!({"name":"automatic","arguments":{}}));
    assert_eq!(
        result["result"]["content"][0]["text"],
        "Instructions for automatic"
    );
    skill(
        path,
        ".agents",
        "automatic",
        "user-invocable: false\n",
        false,
    );
    assert!(model.request("tools/call", json!({"name":"automatic"}))["error"].is_object());
    skill(
        path,
        ".claude",
        "shared",
        "disable-model-invocation: true\nuser-invocable: false\n",
        true,
    );
    assert!(model.request("tools/call", json!({"name":"shared"}))["error"].is_object());
    assert!(user.request("prompts/get", json!({"name":"shared"}))["error"].is_object());
    assert_eq!(
        model.request("tools/list", json!({}))["result"]["tools"],
        json!([])
    );
}

#[test]
fn refuses_partial_instructions_and_replaced_project() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("workspace");
    skill(&path, ".agents", "check", "", true);
    let mut model = Client::connect("tools", &path);
    let invoke = |model: &mut Client| model.request("tools/call", json!({"name":"check"}));
    assert_eq!(
        invoke(&mut model)["result"]["content"][0]["text"],
        "Instructions for check"
    );
    let file = path.join(".agents/skills/check/SKILL.md");
    fs::OpenOptions::new()
        .append(true)
        .open(file)
        .unwrap()
        .write_all(&vec![b'x'; 65536])
        .unwrap();
    assert!(invoke(&mut model)["error"].is_object());
    #[cfg(unix)]
    {
        fs::rename(&path, root.path().join("old")).unwrap();
        skill(&path, ".agents", "check", "", true);
        assert_eq!(
            model.request("tools/list", json!({}))["result"]["tools"],
            json!([])
        );
        assert!(invoke(&mut model)["error"].is_object());
    }
}
