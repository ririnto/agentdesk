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

#[test]
fn codex_listings_do_not_infer_policy_or_installation_from_source() {
    let profile = tempfile::tempdir().unwrap();
    let mut desk = Desk::load(profile.path(), "en").unwrap();
    let mut load = |document: serde_json::Value| {
        let input = PluginImportInput::Ready {
            document: document.to_string(),
        };
        serde_json::to_value(
            desk.dispatch(Request::ImportPluginInventory { input })
                .unwrap()
                .plugins,
        )
        .unwrap()
    };
    let doc = json!({"name":"community","plugins":[
        {"name":"remote","source":{"source":"url","url":"https://example.invalid/fixture-private.git"}},
        {"name":"nested","source":{"source":"git-subdir","url":"https://example.invalid/fixture-private.git","path":"tool"}},
        {"name":"package","source":{"source":"npm","package":"fixture-private"}}
    ]});
    let result = load(doc.clone());
    assert_eq!(result["state"], "codex_marketplace");
    for (index, source) in ["git", "git_subdir", "npm"].iter().enumerate() {
        let entry = &result["entries"][index];
        assert_eq!(entry["source"], *source);
        assert_eq!(
            entry["policy"],
            json!({"installation":null,"authentication":null})
        );
        assert!(entry.get("installed").is_none() && entry.get("enabled").is_none());
    }
    assert!(!result.to_string().contains("fixture-private"));
    for entry in [
        json!({"name":"other","source":"./../outside"}),
        json!({"name":"other","source":{"source":"command","command":"fixture-private"}}),
        json!({"name":"other","source":"./ok","policy":{"installation":"unspecified"}}),
    ] {
        let mut malformed = doc.clone();
        malformed["plugins"][1] = entry;
        assert_eq!(
            load(malformed),
            json!({"state":"invalid","problem":"invalid"})
        );
    }
    let mut mixed = doc.clone();
    mixed["installed"] = json!([]);
    mixed["available"] = json!([]);
    assert_eq!(load(mixed)["state"], "invalid");
    let mut duplicate = doc;
    duplicate["plugins"][1]["name"] = json!("remote");
    assert_eq!(load(duplicate)["problem"], "duplicate");
}
