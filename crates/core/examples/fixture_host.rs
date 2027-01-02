use agentdesk_core::{Desk, Request};
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};
use std::{
    net::{Ipv4Addr, TcpListener},
    path::PathBuf,
    thread,
    time::Duration,
};
use tungstenite::{Message, accept};

fn remote_summary() -> Value {
    json!({"id":"review@openai-curated-remote","name":"review","version":"2.0.0","localVersion":null,"installed":false,"enabled":false,
            "source":{"type":"remote"},"remotePluginId":"plugins~fixture-private-marker","installPolicy":"AVAILABLE","authPolicy":"ON_INSTALL","availability":"DISABLED_BY_ADMIN",
            "disabledReason":"required_app_unavailable","eligiblePlanTypes":["fixture-private-marker"]})
}

fn catalog_fixture() -> io::Result<u16> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let port = listener.local_addr()?.port();
    thread::spawn(move || {
        for incoming in listener.incoming() {
            let Ok(stream) = incoming else {
                break;
            };
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            stream
                .set_write_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut socket = accept(stream).unwrap();
            for (expected, id) in [
                ("initialize", Some(1)),
                ("initialized", None),
                ("catalog", Some(2)),
            ] {
                let Message::Text(message) = socket.read().unwrap() else {
                    panic!("expected request");
                };
                let request: Value = serde_json::from_str(&message).unwrap();
                if expected != "catalog" {
                    assert_eq!(request["method"], expected);
                }
                assert_eq!(request.get("id").and_then(Value::as_i64), id);
                if expected == "initialize" {
                    socket.send(Message::Text(json!({"id":1,"result":{"userAgent":"fixture","platformFamily":"unix","platformOs":"linux","codexHome":"/fixture-private-marker"}}).to_string().into())).unwrap();
                } else if request["method"] == "plugin/list" {
                    if request["params"]["forceRefetch"] == true {
                        let mut markets = vec![
                            json!({"name":"openai-curated-remote","path":null,"plugins":[remote_summary()]}),
                        ];
                        if request["params"].get("marketplaceKinds").is_none() {
                            markets.push(json!({"name":"local","path":std::env::temp_dir(),"plugins":[{"name":"review","id":"review@local","installed":true,"enabled":true,"source":{"type":"local","path":"/private"},"installPolicy":"AVAILABLE","authPolicy":"ON_USE"}]}));
                        } else {
                            assert_eq!(request["params"]["marketplaceKinds"], json!(["vertical"]));
                        }
                        socket
                            .send(Message::Text(
                                json!({"id":2,"result":{"marketplaces":markets}})
                                    .to_string()
                                    .into(),
                            ))
                            .unwrap();
                    } else {
                        assert_eq!(
                            request["params"],
                            json!({"cwds":[],"marketplaceKinds":["local"],"forceRefetch":false})
                        );
                        socket.send(Message::Text(json!({"id":2,"result":{"marketplaces":[{"name":"local","path":std::env::temp_dir().join("fixture-private-marker"),"plugins":[{
                        "id":"review@local","name":"review","eligiblePlanTypes":["fixture-private-marker","team"],"version":"2.0.0","localVersion":"1.0.0","installed":true,"installedAt":1767225600,"enabled":false,
                        "source":{"type":"local","path":"/fixture-private-marker"},"installPolicy":"AVAILABLE","mustShowInstallationInterstitial":true,"installPolicySource":"WORKSPACE_SETTING","authPolicy":"ON_USE"
                    },{
                        "id":"notes@local","name":"notes","shareContext":{"remotePluginId":"fixture-private-marker","remoteVersion":"3.0.0"},"version":"3.0.0","localVersion":"3.0.0","installed":true,"enabled":true,
                        "source":{"type":"local","path":"/fixture-private-marker"},"installPolicy":"AVAILABLE","mustShowInstallationInterstitial":false,"installPolicySource":"IMPLICIT_CANONICAL_APP","authPolicy":"ON_USE"
                    },{
                        "id":"unknown@local","name":"unknown","version":null,"localVersion":"1.3.0","installed":true,"installedAt":9223372036854775807i64,"enabled":false,
                        "source":{"type":"local","path":"/fixture-private-marker"},"installPolicy":"AVAILABLE","installPolicySource":"UNRECOGNIZED_PROVIDER_SOURCE","authPolicy":"ON_USE"
                    }]}],"marketplaceLoadErrors":[{"message":"fixture-private-marker"}]}}).to_string().into())).unwrap();
                    }
                } else if request["method"] == "plugin/read"
                    && request["params"].get("remoteMarketplaceName").is_some()
                {
                    assert_eq!(
                        request["params"],
                        json!({"remoteMarketplaceName":"openai-curated-remote","pluginName":"plugins~fixture-private-marker"})
                    );
                    socket.send(Message::Text(json!({"id":2,"result":{"plugin":{
                        "marketplaceName":"openai-curated-remote","marketplacePath":null,"summary":remote_summary(),
                        "skills":[{"name":"remote-check","enabled":false,"description":"fixture-private-marker"}],
                        "mcpServers":["remote-docs"],"hooks":[]
                    }}}).to_string().into())).unwrap();
                } else if request["method"] == "plugin/read" {
                    let name = request["params"]["pluginName"].as_str().unwrap();
                    assert!(matches!(name, "review" | "notes"));
                    let path = std::env::temp_dir().join("fixture-private-marker");
                    assert_eq!(
                        request["params"],
                        json!({"marketplacePath":path,"pluginName":name})
                    );
                    let summary = if name == "notes" {
                        json!({"id":"notes@local","name":"notes","shareContext":{"remotePluginId":"fixture-private-marker","remoteVersion":"3.0.1"},"version":"3.0.0","localVersion":"3.0.0","installed":true,"enabled":true,
                            "source":{"type":"local","path":"/fixture-private-marker"},"installPolicy":"AVAILABLE","mustShowInstallationInterstitial":false,"installPolicySource":"IMPLICIT_CANONICAL_APP","authPolicy":"ON_USE"})
                    } else {
                        json!({"id":"review@local","name":"review","eligiblePlanTypes":["team","fixture-private-marker"],"version":"2.0.0","localVersion":"1.0.0","installed":true,"installedAt":1767225600,"enabled":false,"source":{"type":"local","path":"/fixture-private-marker"},"installPolicy":"AVAILABLE","mustShowInstallationInterstitial":true,"installPolicySource":"WORKSPACE_SETTING","authPolicy":"ON_USE"})
                    };
                    socket.send(Message::Text(json!({"id":2,"result":{"plugin":{
                        "marketplaceName":"local","marketplacePath":path,"summary":summary,
                        "skills":[{"name":"review:inspect","enabled":false,"description":"fixture-private-marker","path":"/fixture-private-marker"}],
                        "mcpServers":["fixture-docs"],"hooks":[{"eventName":"preToolUse","key":"fixture-private-marker"}],"description":"fixture-private-marker"
                    }}}).to_string().into())).unwrap();
                } else if request["method"] == "config/read" {
                    let root = request["params"]["cwd"].as_str().unwrap();
                    let exclude_origins = request["params"]["excludeOrigins"].as_bool().unwrap();
                    assert_eq!(
                        request["params"],
                        json!({"cwd":root,"includeLayers":false,"excludeOrigins":exclude_origins})
                    );
                    let configured = PathBuf::from(root)
                        .file_name()
                        .is_some_and(|name| name != "orbit");
                    let origins = if configured {
                        json!({"agents.max_concurrent_threads_per_session":{"name":{"type":"user","file":"/fixture-private-marker"},"version":"fixture"}})
                    } else {
                        json!({})
                    };
                    let mut config = json!({"agents":{"max_concurrent_threads_per_session":2},"token":"fixture-private-marker"});
                    if exclude_origins && configured {
                        let mut servers = serde_json::Map::new();
                        servers.insert("fixture-connected".into(), json!({"url":"https://fixture.invalid/mcp?token=fixture-private-marker","enabled":true,"environment_id":"fixture-env","http_headers":{"Authorization":"fixture-private-marker"}}));
                        servers.insert("fixture-failed".into(), json!({"command":"/fixture-private-marker","enabled":false,"env":{"TOKEN":"fixture-private-marker"}}));
                        for index in 0..19 {
                            servers.insert(format!("fixture-z{index:02}"), json!({"enabled":null}));
                        }
                        config["mcp_servers"] = Value::Object(servers);
                    }
                    socket
                        .send(Message::Text(
                            json!({"id":2,"result":{
                                "config":config,
                                "origins":if exclude_origins { json!({}) } else { origins }
                            }})
                            .to_string()
                            .into(),
                        ))
                        .unwrap();
                } else if request["method"] == "thread/list" {
                    let parent = request["params"]["parentThreadId"].as_str().unwrap();
                    assert_eq!(
                        request["params"],
                        json!({"parentThreadId":parent,"limit":32,"useStateDbOnly":true,"sourceKinds":["subAgentThreadSpawn"]})
                    );
                    let (data, cursor) = match parent {
                        "11111111-2222-4333-8444-555555555555" => (
                            vec![
                                json!({
                                    "id":"22222222-2222-4333-8444-555555555555", "parentThreadId":parent, "sessionId":parent,
                                    "agentNickname":"Reviewer", "agentRole":"reviewer", "modelProvider":"fixture", "model":"fixture/model",
                                    "reasoningEffort":"max", "ephemeral":true, "status":{"type":"active","activeFlags":["waitingOnApproval", "waitingOnUserInput"]},
                                    "preview":"fixture-private-marker","cwd":"/fixture-private-marker"
                                }),
                                json!({
                                    "id":"33333333-2222-4333-8444-555555555555", "parentThreadId":parent, "sessionId":parent,
                                    "agentNickname":"Builder", "agentRole":"builder", "modelProvider":"fixture", "model":null,
                                    "reasoningEffort":null, "ephemeral":false, "status":{"type":"notLoaded"}
                                }),
                                json!({
                                    "id":"66666666-2222-4333-8444-555555555555", "parentThreadId":parent, "sessionId":parent,
                                    "agentNickname":"Failed worker", "agentRole":"builder", "modelProvider":"fixture", "model":null,
                                    "reasoningEffort":null, "ephemeral":false, "status":{"type":"systemError"}
                                }),
                                json!({
                                    "id":"77777777-2222-4333-8444-555555555555", "parentThreadId":parent, "sessionId":parent,
                                    "agentNickname":"Unrecognized worker", "agentRole":"builder", "modelProvider":"fixture", "model":null,
                                    "reasoningEffort":null, "ephemeral":false, "status":{"type":"futureStatus"}
                                }),
                            ],
                            json!("opaque-cursor"),
                        ),
                        "22222222-2222-4333-8444-555555555555" => (
                            vec![json!({
                                "id":"55555555-2222-4333-8444-555555555555", "parentThreadId":parent,
                                "sessionId":"11111111-2222-4333-8444-555555555555",
                                "agentNickname":"Nested reviewer", "agentRole":"reviewer",
                                "modelProvider":"fixture", "model":"fixture/model",
                                "reasoningEffort":"max", "ephemeral":true, "status":{"type":"idle"}
                            })],
                            Value::Null,
                        ),
                        "44444444-2222-4333-8444-555555555555" => (vec![], Value::Null),
                        _ => panic!("unexpected parent"),
                    };
                    socket
                        .send(Message::Text(
                            json!({"id":2,"result":{"data":data,"nextCursor":cursor}})
                                .to_string()
                                .into(),
                        ))
                        .unwrap();
                } else if request["method"] == "mcpServerStatus/list" {
                    let name = request["params"]["serverName"].as_str().unwrap();
                    assert_eq!(
                        request["params"]["threadId"],
                        "11111111-2222-4333-8444-555555555555"
                    );
                    assert_eq!(request["params"]["detail"], "full");
                    assert_eq!(request["params"]["limit"], 1);
                    let data = match name {
                        "fixture-missing" => vec![],
                        "fixture-connected" | "fixture-failed" => {
                            let connected = name == "fixture-connected";
                            vec![json!({"name":name,"environmentId":"fixture-env",
                                "authStatus":if connected {"oAuth"} else {"notLoggedIn"},
                                "runtimeStatus":if connected {"connected"} else {"failed"},
                                "httpOrigin":"https://fixture-private-marker.invalid",
                                "httpUrl":"https://fixture-private-marker.invalid/?token=fixture-private-marker",
                                "serverCapabilities":if connected {json!({"tools":{}})} else {Value::Null},
                                "tools":if connected {json!({"fixture-tool":{"description":"fixture-private-marker"}})} else {json!({})},
                                "toolsError":if connected {Value::Null} else {json!("fixture-private-marker")},
                                "resources":[],"resourceTemplates":[]})]
                        }
                        _ => panic!("unexpected fixture server"),
                    };
                    socket
                        .send(Message::Text(
                            json!({"id":2,"result":{"data":data,"nextCursor":null}})
                                .to_string()
                                .into(),
                        ))
                        .unwrap();
                } else if expected == "catalog" {
                    assert_eq!(request["method"], "skills/list");
                    assert_eq!(request["params"], json!({"cwds":[],"forceReload":false}));
                    let mut skills = vec![
                        json!({"name":"review","description":"fixture-private-marker","path":"/fixture-private-marker","scope":"repo","enabled":false,"pluginId":"review@local"}),
                    ];
                    skills.extend((1..=20).map(|index| json!({"name":format!("skill-{index}"),"description":"fixture-private-marker","path":"/fixture-private-marker","scope":"user","enabled":true,"pluginId":null})));
                    socket.send(Message::Text(json!({"id":2,"result":{"data":[{"cwd":"/fixture-private-marker","skills":skills,"errors":[{"message":"fixture-private-marker"}]}]}}).to_string().into())).unwrap();
                }
            }
            assert!(matches!(socket.read().unwrap(), Message::Close(_)));
        }
    });
    Ok(port)
}

fn hosted_fixture_state() -> Option<String> {
    std::env::var("AGENTDESK_FIXTURE_HOSTED")
        .ok()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .filter(|state| state == "ready" || state == "invalid")
}

fn hosted_attestation(
    args: impl Iterator<Item = std::ffi::OsString>,
) -> Result<(), Box<dyn std::error::Error>> {
    let args = args.collect::<Vec<_>>();
    let [
        verify,
        path,
        hostname,
        host,
        repo_flag,
        repo,
        workflow_flag,
        workflow,
        signer_flag,
        signer,
        source_flag,
        source,
        deny,
    ] = args.as_slice()
    else {
        return Err("unexpected fixture attestation arguments".into());
    };
    let head = std::env::var("AGENTDESK_FIXTURE_HEAD")?;
    let tree = std::env::var("AGENTDESK_FIXTURE_TREE")?;
    let base = std::env::var("AGENTDESK_FIXTURE_OTHER_HEAD")?;
    let binding: Value = serde_json::from_slice(&std::fs::read(path)?)?;
    let job = binding["job"].as_u64().ok_or("missing fixture job")?;
    let context = match job {
        200 => "Linux",
        201 => "macOS",
        202 => "Windows",
        _ => return Err("unknown fixture job".into()),
    };
    if hosted_fixture_state().as_deref() != Some("ready")
        || verify != "verify"
        || hostname != "--hostname"
        || host != "github.com"
        || repo_flag != "--repo"
        || repo != "fictional/atlas"
        || workflow_flag != "--signer-workflow"
        || workflow != "fictional/atlas/.github/workflows/ci.yml"
        || signer_flag != "--signer-digest"
        || signer != base.as_str()
        || source_flag != "--source-digest"
        || source != head.as_str()
        || deny != "--deny-self-hosted-runners"
        || binding
            != json!({"repository_id":9,"repository":"fictional/atlas","pull_request":1,"branch":"release/v1",
          "base":base,"head":head,"tree":tree,"checkout":head,"workflow":42,"path":".github/workflows/ci.yml",
          "workflow_ref":"refs/heads/release/v1","signer_commit":base,"context":context,"app":51,"run":100,"attempt":1,"job":job})
    {
        return Err("fixture evidence rejected".into());
    }
    Ok(())
}

fn github_fixture(
    args: impl Iterator<Item = std::ffi::OsString>,
) -> Result<(), Box<dyn std::error::Error>> {
    let args = args.collect::<Vec<_>>();
    let [hostname, host, method, verb, endpoint] = args.as_slice() else {
        return Err("unexpected GitHub fixture arguments".into());
    };
    let graphql = method == "graphql" && verb == "-f";
    if hostname != "--hostname"
        || host != "github.com"
        || (!graphql && (method != "--method" || verb != "GET"))
    {
        return Err("unexpected GitHub fixture operation".into());
    }
    let head = std::env::var("AGENTDESK_FIXTURE_HEAD")?;
    let tree = std::env::var("AGENTDESK_FIXTURE_TREE")?;
    let other = std::env::var("AGENTDESK_FIXTURE_OTHER_HEAD")?;
    let other_tree = std::env::var("AGENTDESK_FIXTURE_OTHER_TREE")?;
    let endpoint = endpoint.to_str().ok_or("invalid endpoint")?;
    let hosted = hosted_fixture_state().is_some();
    let jobs = [("Linux", 200), ("macOS", 201), ("Windows", 202)].map(|(name, id)|
        json!({"id":id,"name":name,"head_sha":head,"status":"completed","conclusion":"success","app":{"id":51},
          "run_id":100,"run_attempt":1,"check_run_url":format!("https://api.github.com/repos/fictional/atlas/check-runs/{id}")}));
    let data = match endpoint {
        query if graphql && query.starts_with("query=query Approvals") => {
            let state = std::env::var("AGENTDESK_FIXTURE_READINESS")
                .ok()
                .and_then(|path| std::fs::read_to_string(path).ok())
                .unwrap_or_default();
            if state == "missing" {
                return Err("readiness response unavailable".into());
            }
            if query.contains("pullRequest(number:2)") {
                json!({"data":{"viewer":{"databaseId":1,"login":"fixture-account"},
                "repository":{"fullDatabaseId":"9","nameWithOwner":"fictional/atlas","pullRequest":{
                    "number":2,"author":{"databaseId":4},"state":"CLOSED","isDraft":false,"baseRefName":"main",
                    "headRefOid":other,"baseRefOid":head,"reviewDecision":null,"mergeStateStatus":"UNKNOWN"
                }}}})
            } else {
                let (draft, approval, merge) = match state.as_str() {
                    "draft" => (true, "CHANGES_REQUESTED", "BLOCKED"),
                    "unknown" => (false, "REVIEW_REQUIRED", "UNKNOWN"),
                    _ => (false, "APPROVED", "CLEAN"),
                };
                json!({"data":{"viewer":{"databaseId":1,"login":"fixture-account"},
                "repository":{"fullDatabaseId":"9","nameWithOwner":"fictional/atlas","pullRequest":{
                    "number":1,"author":{"databaseId":4},"state":"OPEN","isDraft":draft,"baseRefName":"release/v1",
                    "headRefOid":head,"baseRefOid":other,"reviewDecision":approval,"mergeStateStatus":merge,
                    "body":"fixture-private-marker"
                }}}})
            }
        }
        _ if graphql && hosted => {
            json!({"data":{"repository":{"nameWithOwner":"fictional/atlas","viewerPermission":"ADMIN",
                "ref":{"name":"release/v1","target":{"oid":other},"branchProtectionRule":null}}}})
        }
        _ if graphql => {
            json!({"data":{"repository":{"nameWithOwner":"fictional/atlas","viewerPermission":"ADMIN",
            "ref":{"name":"release/v1","target":{"oid":other},"branchProtectionRule":{
                "requiresStatusChecks":true,"requiresStrictStatusChecks":false,
                "requiredStatusChecks":[{"context":"Packaging","app":{"databaseId":51}}],
                "requiresApprovingReviews":true,"requiredApprovingReviewCount":2,"requiresCodeOwnerReviews":true,
                "requireLastPushApproval":false,"dismissesStaleReviews":true,"requiresConversationResolution":true,
                "requiresDeployments":false,"requiresCommitSignatures":false,"requiresLinearHistory":false,"restrictsPushes":false,"lockBranch":false
            }}}}})
        }
        "user" => json!({"id":1,"login":"fixture-account","email":"fixture-private-marker"}),
        "repos/fictional/atlas/collaborators/grader/permission" => {
            let permission = std::env::var("AGENTDESK_FIXTURE_REVIEWER_PERMISSION")
                .ok()
                .and_then(|path| std::fs::read_to_string(path).ok())
                .unwrap_or_else(|| "write".into());
            json!({"user":{"id":3,"login":"grader"},"permission":permission.trim()})
        }
        "repos/fictional/atlas/pulls/1" => {
            json!({"number":1,"user":{"id":4},"head":{"sha":head},"base":{"ref":"release/v1","sha":other,"repo":{"id":9,"full_name":"fictional/atlas"}},"state":"open","body":"fixture-private-marker"})
        }
        "repos/fictional/atlas/pulls/2" => {
            json!({"number":2,"user":{"id":4},"head":{"sha":other},"base":{"ref":"main","sha":head,"repo":{"id":9,"full_name":"fictional/atlas"}},"state":"closed"})
        }
        "repos/fictional/atlas/rules/branches/release%2Fv1?per_page=100" if hosted => json!([
            {"type":"required_status_checks","parameters":{"required_status_checks":[{"context":"Linux","integration_id":51}],"strict_required_status_checks_policy":true}}
        ]),
        "repos/fictional/atlas/actions/runs/100" if hosted => {
            json!({"id":100,"repository":{"id":9},"run_attempt":1,"workflow_id":42,"path":".github/workflows/ci.yml",
            "event":"pull_request","head_sha":head,"status":"completed","conclusion":"success","pull_requests":[{"number":1,"head":{"sha":head},"base":{"sha":other,"ref":"release/v1","repo":{"id":9}}}]})
        }
        "repos/fictional/atlas/actions/runs/100/attempts/1/jobs?per_page=100" if hosted => {
            json!({"total_count":3,"jobs":jobs})
        }
        "repos/fictional/atlas/rules/branches/release%2Fv1?per_page=100" => json!([
            {"type":"deletion"},
            {"type":"workflows","parameters":{"workflows":[
                {"path":".github/workflows/quality.yml","repository_id":80,"ref":"refs/heads/main"},
                {"path":".github/workflows/quality.yml","repository_id":81,"ref":"refs/heads/main"},
                {"path":".github/workflows/quality.yml","repository_id":80,"ref":"refs/heads/release","sha":head},
                {"path":".github/workflows/quality.yml","repository_id":80,"ref":"refs/heads/release","sha":other}
            ]}},
            {"type":"required_status_checks","parameters":{
                "required_status_checks":[{"context":"Release verification","integration_id":42},{"context":"Build"}],
                "strict_required_status_checks_policy":true},"ruleset_source":"fixture-private-marker"}
        ]),
        endpoint if endpoint == format!("repos/fictional/atlas/git/commits/{head}") => {
            json!({"sha":head,"tree":{"sha":tree}})
        }
        endpoint if endpoint == format!("repos/fictional/atlas/git/commits/{other}") => {
            json!({"sha":other,"tree":{"sha":other_tree}})
        }
        endpoint
            if endpoint
                == format!(
                    "repos/fictional/atlas/commits/{head}/check-runs?per_page=100&filter=latest"
                ) =>
        {
            if hosted {
                json!({"total_count":3,"check_runs":jobs})
            } else {
                json!({"total_count":4,"check_runs":[
                    {"id":1,"head_sha":head,"name":"Build","app":{"id":9007199254740993_u64,"owner":{"login":"fixture-private-marker"}},"status":"completed","conclusion":"success","output":{"text":"fixture-private-marker"}},
                    {"id":2,"head_sha":head,"name":"Browser","app":null,"status":"completed","conclusion":"skipped"},
                    {"id":3,"head_sha":head,"name":"Formal","status":"in_progress","conclusion":null},
                    {"id":4,"head_sha":head,"name":"Build","app":{"id":52},"status":"completed","conclusion":"failure"}
                ]})
            }
        }
        _ => return Err("fixture response unavailable".into()),
    };
    serde_json::to_writer(io::stdout(), &data)?;
    Ok(())
}

fn simulate_review(profile: &std::path::Path) -> Result<(), String> {
    use agentdesk_core::integration::{writer::Writer, *};
    use std::num::NonZeroU64;
    let id = |n| NonZeroU64::new(n).unwrap();
    let actor = |n| Agent(id(n));
    let pull_request = PullRequest(id(1));
    let object = |key| GitId::try_from(std::env::var(key).unwrap()).unwrap();
    let base = object("AGENTDESK_FIXTURE_OTHER_HEAD");
    let policy = QueuePolicy::new(actor(1), actor(2), PlatformRequirements::default()).unwrap();
    let build = Build {
        pull_request,
        author: actor(4),
        builder: actor(5),
        isolation: id(1),
        base: base.clone(),
        head: object("AGENTDESK_FIXTURE_HEAD"),
        tree: object("AGENTDESK_FIXTURE_TREE"),
        risk: Risk::Routine,
        lane: Lane::Feature,
    };
    // PR 2 now points to the other commit. Its observed journal predates that move.
    Writer::new(
        profile,
        id(9),
        policy.clone(),
        QueueMode::Live,
        base.clone(),
    )
    .append(
        0,
        Entry {
            actor: actor(1),
            event: Event::Submit(Build {
                pull_request: PullRequest(id(2)),
                ..build.clone()
            }),
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    let writer = Writer::new(profile, id(9), policy, QueueMode::Simulation, base);
    let append = |revision, actor, event| {
        writer
            .append(revision, Entry { actor, event })
            .map_err(|e| format!("{e:?}"))
    };
    append(0, actor(1), Event::Submit(build))?;
    append(
        1,
        actor(1),
        Event::AssignReview {
            pull_request,
            reviewer: actor(3),
        },
    )?;
    let ticket = writer
        .snapshot()
        .unwrap()
        .review_ticket(pull_request)
        .unwrap();
    append(
        2,
        actor(3),
        Event::Review {
            ticket,
            result: ReviewResult::RequestChanges,
        },
    )
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if agentdesk_core::mcp::relay_if_requested()? {
        return Ok(());
    }
    let mut args = std::env::args_os().skip(1);
    let first = args.next().ok_or("fixture state directory required")?;
    if first == "api" {
        return github_fixture(args);
    }
    if first == "attestation" {
        return hosted_attestation(args);
    }
    let directory = PathBuf::from(first);
    let locale = args.next().unwrap_or_default();
    if locale == "--simulate-review" {
        simulate_review(&directory)?;
        return Ok(());
    }
    let mut desk = Desk::load(&directory, &locale.to_string_lossy())
        .map_err(|error| format!("fixture state: {error:?}"))?;
    let mut stdout = io::stdout().lock();
    serde_json::to_writer(&mut stdout, &json!({"catalogPort":catalog_fixture()?}))?;
    stdout.write_all(b"\n")?;
    stdout.flush()?;
    for line in io::stdin().lock().lines() {
        let request: Request = serde_json::from_str(&line?)?;
        serde_json::to_writer(&mut stdout, &desk.dispatch(request))?;
        stdout.write_all(b"\n")?;
        stdout.flush()?;
    }
    Ok(())
}
