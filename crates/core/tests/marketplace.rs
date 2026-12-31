use agentdesk_core::{Desk, ImportProblem, PluginImportInput, PluginInventory, Request};
use serde_json::json;

fn inspect(document: &str) -> PluginInventory {
    let profile = tempfile::tempdir().unwrap();
    Desk::load(profile.path(), "en")
        .unwrap()
        .dispatch(Request::ImportPluginInventory {
            input: PluginImportInput::ClaudeManifest {
                document: document.into(),
            },
        })
        .unwrap()
        .plugins
        .unwrap()
}

#[test]
fn reports_marketplace_sources_without_transport_details_or_installation_claims() {
    let inventory = inspect(include_str!("../../../tests/fixtures/marketplace.json"));
    let output = serde_json::to_value(&inventory).unwrap();
    assert_eq!(output["state"], "marketplace");
    assert_eq!(output["name"], "fictional-market");
    let entries = output["entries"].as_array().unwrap();
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry["source"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "local",
            "github",
            "url",
            "git_subdir",
            "npm",
            "archive",
            "command"
        ]
    );
    assert_eq!(
        entries[0]["manifest"],
        json!({"name":"editor","version":null,"skills":1,"commands":1,"agents":1,"hooks":1,"mcp_servers":1})
    );
    for private in [
        "fixture-private",
        "installed",
        "enabled",
        "Example",
        "./agents",
    ] {
        assert!(!output.to_string().contains(private));
    }
}

#[test]
fn rejects_the_whole_marketplace_on_ambiguous_or_malformed_entries() {
    for document in [
        r#"{"name":"test","plugins":[]}"#,
        r#"{"name":"test","owner":{"name":"Example"}}"#,
        r#"{"name":"test","owner":{"name":"Example"},"plugins":[],"skills":"./skills/"}"#,
        r#"{"name":"test","owner":{"name":"Example"},"plugins":[],"installed":[],"available":[]}"#,
        r#"{"name":"test","owner":{"name":"Example"},"plugins":[{"name":"one","source":"."},{"name":"two","source":"./../outside"}]}"#,
        r#"{"name":"test","owner":{"name":"Example"},"plugins":[{"name":"a","source":{"source":"github","repo":"missing-owner"}}]}"#,
        r#"{"name":"test","owner":{"name":"Example"},"plugins":[{"name":"a","source":{"source":"github","repo":"org/repo","command":"false"}}]}"#,
        r#"{"name":"test","owner":{"name":"Example"},"plugins":[{"name":"a","source":".","source":"./other"}]}"#,
    ] {
        assert_eq!(
            inspect(document),
            PluginInventory::Invalid {
                problem: ImportProblem::Invalid
            }
        );
    }
    assert_eq!(
        inspect(
            r#"{"name":"test","owner":{"name":"Example"},"plugins":[{"name":"a","source":"."},{"name":"a","source":"./other"}]}"#
        ),
        PluginInventory::Invalid {
            problem: ImportProblem::Duplicate
        }
    );
}
