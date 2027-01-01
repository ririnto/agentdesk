use super::{EvidenceError, MAX_JOBS, PullBase, read};
use crate::integration::GitId;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, num::NonZeroU64};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum BasePolicy {
    Reported(Requirements),
    Incomplete,
    Unavailable,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Requirements {
    pub checks: Vec<RequiredCheck>,
    pub workflows: Vec<Workflow>,
    pub approvals: u8,
    pub code_owners: bool,
    pub last_push: bool,
    pub dismiss_stale: bool,
    pub resolve_threads: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RequiredCheck {
    pub context: String,
    pub app_id: Option<String>,
    pub strict: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workflow {
    #[serde(serialize_with = "as_decimal")]
    pub repository_id: NonZeroU64,
    pub path: String,
    #[serde(rename = "ref")]
    pub reference: Option<String>,
    pub sha: Option<GitId>,
}

fn as_decimal<S: serde::Serializer>(id: &NonZeroU64, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(id)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Response {
    data: Data,
}
#[derive(Deserialize)]
struct Data {
    repository: Repository,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Repository {
    name_with_owner: String,
    viewer_permission: String,
    #[serde(rename = "ref")]
    branch: Branch,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Branch {
    name: String,
    target: Target,
    // Missing fields are not evidence of an unprotected ref. Require explicit null.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    branch_protection_rule: Option<Classic>,
}
#[derive(Deserialize)]
struct Target {
    oid: GitId,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Classic {
    requires_status_checks: bool,
    requires_strict_status_checks: bool,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    required_status_checks: Option<Vec<ClassicCheck>>,
    requires_approving_reviews: bool,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    required_approving_review_count: Option<u8>,
    requires_code_owner_reviews: bool,
    require_last_push_approval: bool,
    dismisses_stale_reviews: bool,
    requires_conversation_resolution: bool,
    requires_deployments: bool,
    requires_commit_signatures: bool,
    requires_linear_history: bool,
    restricts_pushes: bool,
    lock_branch: bool,
}
#[derive(Deserialize)]
struct ClassicCheck {
    context: String,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    app: Option<App>,
}
#[derive(Deserialize)]
struct App {
    #[serde(rename = "databaseId")]
    id: NonZeroU64,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Rule {
    RequiredStatusChecks {
        parameters: StatusChecks,
    },
    Workflows {
        parameters: Workflows,
    },
    PullRequest {
        parameters: Reviews,
    },
    Deletion,
    Creation,
    NonFastForward,
    #[serde(other)]
    Unsupported,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusChecks {
    required_status_checks: Vec<Context>,
    strict_required_status_checks_policy: bool,
    #[serde(rename = "do_not_enforce_on_create")]
    _on_create: Option<bool>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Context {
    context: String,
    integration_id: Option<NonZeroU64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Workflows {
    workflows: Vec<Workflow>,
    #[serde(rename = "do_not_enforce_on_create")]
    _on_create: Option<bool>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reviews {
    required_approving_review_count: u8,
    require_code_owner_review: bool,
    require_last_push_approval: bool,
    dismiss_stale_reviews_on_push: bool,
    required_review_thread_resolution: bool,
    allowed_merge_methods: Option<Vec<String>>,
    #[serde(default)]
    require_extra_approval_for_unattributed_changes: bool,
    #[serde(default)]
    required_reviewers: Vec<serde_json::Value>,
}

fn combine(classic: Option<Classic>, rules: Vec<Rule>) -> Result<Requirements, BasePolicy> {
    use BasePolicy::Incomplete;
    let mut policy = Requirements::default();
    let mut checks = BTreeMap::new();
    let mut add = |context: String, app: Option<NonZeroU64>, strict: bool| {
        if context.trim().is_empty() || context.len() > 256 || context.chars().any(char::is_control)
        {
            return Err(Incomplete);
        }
        let entry = checks.entry(context).or_insert((None, false));
        if entry.0.is_some() && app.is_some() && entry.0 != app {
            return Err(Incomplete);
        }
        entry.0 = app.or(entry.0);
        entry.1 |= strict;
        Ok(())
    };
    if let Some(rule) = classic {
        if rule.requires_deployments
            || rule.requires_commit_signatures
            || rule.requires_linear_history
            || rule.restricts_pushes
            || rule.lock_branch
        {
            return Err(Incomplete);
        }
        let contexts = rule.required_status_checks.unwrap_or_default();
        if rule.requires_status_checks == contexts.is_empty() {
            return Err(Incomplete);
        }
        for check in contexts {
            add(
                check.context,
                check.app.map(|a| a.id),
                rule.requires_strict_status_checks,
            )?;
        }
        if rule.requires_approving_reviews {
            policy.approvals = rule.required_approving_review_count.ok_or(Incomplete)?;
        } else if rule.required_approving_review_count.unwrap_or(0) != 0 {
            return Err(Incomplete);
        }
        policy.code_owners = rule.requires_code_owner_reviews;
        policy.last_push = rule.require_last_push_approval;
        policy.dismiss_stale = rule.dismisses_stale_reviews;
        policy.resolve_threads = rule.requires_conversation_resolution;
    }
    for rule in rules {
        match rule {
            Rule::RequiredStatusChecks { parameters: params } => {
                if params.required_status_checks.is_empty() {
                    return Err(Incomplete);
                }
                for check in params.required_status_checks {
                    add(
                        check.context,
                        check.integration_id,
                        params.strict_required_status_checks_policy,
                    )?;
                }
            }
            Rule::Workflows { parameters } => {
                if parameters.workflows.is_empty() {
                    return Err(Incomplete);
                }
                for workflow in parameters.workflows {
                    if !workflow.path.starts_with(".github/workflows/")
                        || workflow.path.len() > 256
                        || workflow.path.chars().any(char::is_control)
                        || workflow
                            .reference
                            .as_ref()
                            .is_some_and(|v| v.trim().is_empty() || v.chars().any(char::is_control))
                    {
                        return Err(Incomplete);
                    }
                    policy.workflows.push(workflow);
                }
            }
            Rule::PullRequest { parameters: review } => {
                if review.require_extra_approval_for_unattributed_changes
                    || !review.required_reviewers.is_empty()
                    || review
                        .allowed_merge_methods
                        .is_some_and(|methods| !methods.iter().any(|m| m == "squash"))
                {
                    return Err(Incomplete);
                }
                policy.approvals = policy.approvals.max(review.required_approving_review_count);
                policy.code_owners |= review.require_code_owner_review;
                policy.last_push |= review.require_last_push_approval;
                policy.dismiss_stale |= review.dismiss_stale_reviews_on_push;
                policy.resolve_threads |= review.required_review_thread_resolution;
            }
            Rule::Creation | Rule::Deletion | Rule::NonFastForward => (),
            Rule::Unsupported => return Err(Incomplete),
        }
    }
    if checks.len() > MAX_JOBS || policy.workflows.len() > MAX_JOBS || policy.approvals > 10 {
        return Err(Incomplete);
    }
    policy.checks = checks
        .into_iter()
        .map(|(context, (app, strict))| RequiredCheck {
            context,
            app_id: app.map(|id| id.to_string()),
            strict,
        })
        .collect();
    Ok(policy)
}

pub(super) fn observe(
    get: &mut impl FnMut(&str) -> Result<Vec<u8>, EvidenceError>,
    prefix: &str,
    base: &PullBase,
) -> BasePolicy {
    let Some((owner, name)) = base.repo.full_name.split_once('/') else {
        return BasePolicy::Unavailable;
    };
    let qualified = serde_json::json!(format!("refs/heads/{}", base.branch));
    let query = format!(
        r#"query Protection {{ repository(owner: "{owner}", name: "{name}") {{ nameWithOwner viewerPermission ref(qualifiedName: {qualified}) {{ name target {{oid}} branchProtectionRule {{
        requiresStatusChecks requiresStrictStatusChecks requiredStatusChecks {{context app {{databaseId}}}}
        requiresApprovingReviews requiredApprovingReviewCount requiresCodeOwnerReviews requireLastPushApproval
        dismissesStaleReviews requiresConversationResolution requiresDeployments requiresCommitSignatures
        requiresLinearHistory restrictsPushes lockBranch
    }} }} }} }}"#
    );
    let Ok(response) = read::<Response>(get, &query) else {
        return BasePolicy::Unavailable;
    };
    let repo = response.data.repository;
    if repo.viewer_permission != "ADMIN"
        || repo.name_with_owner != base.repo.full_name
        || repo.branch.name != base.branch
        || repo.branch.target.oid != base.sha
    {
        return BasePolicy::Unavailable;
    }
    let branch = utf8_percent_encode(&base.branch, NON_ALPHANUMERIC);
    let endpoint = format!("{prefix}/rules/branches/{branch}?per_page=100");
    let Ok(rules) = read::<Vec<Rule>>(get, &endpoint) else {
        return BasePolicy::Unavailable;
    };
    if rules.len() >= 100 {
        return BasePolicy::Incomplete;
    }
    combine(repo.branch.branch_protection_rule, rules)
        .map(BasePolicy::Reported)
        .unwrap_or_else(|problem| problem)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github_evidence::{
        PullIdentityObservation, PullIdentityProblem, PullIdentityRequest,
        observe_pull_identity_with,
    };
    use serde_json::{Value, json};

    fn classic() -> Value {
        json!({"requiresStatusChecks":true,"requiresStrictStatusChecks":false,
               "requiredStatusChecks":[{"context":"build","app":{"databaseId":51}}],
               "requiresApprovingReviews":true,"requiredApprovingReviewCount":2,"requiresCodeOwnerReviews":true,
               "requireLastPushApproval":false,"dismissesStaleReviews":true,"requiresConversationResolution":false,
               "requiresDeployments":false,"requiresCommitSignatures":false,"requiresLinearHistory":false,"restrictsPushes":false,"lockBranch":false})
    }

    fn rules() -> Value {
        json!([{"type":"required_status_checks","parameters":{"required_status_checks":[{"context":"build"}],"strict_required_status_checks_policy":true}},
            {"type":"workflows","parameters":{"workflows":[{"repository_id":9,"path":".github/workflows/test.yml","sha":"c".repeat(40)}]}},
            {"type":"pull_request","parameters":{"required_approving_review_count":1,"require_code_owner_review":false,"require_last_push_approval":true,"dismiss_stale_reviews_on_push":false,"required_review_thread_resolution":true}}])
    }

    fn snapshot(
        classic: Value,
        rules: Value,
        change: impl Fn(&mut Value),
    ) -> PullIdentityObservation {
        let request = PullIdentityRequest {
            root: "fixture".into(),
            repository: "sample/desk".into(),
            number: "17".into(),
            consent: true,
        };
        let head = "a".repeat(40);
        let base = "b".repeat(40);
        let mut observed = false;
        observe_pull_identity_with(&request, |endpoint| {
            let mut value = match endpoint {
                "user" => json!({"id":1,"login":"reader"}),
                "repos/sample/desk/pulls/17" => {
                    json!({"number":17,"user":{"id":4},"head":{"sha":head},"base":{"ref":"release/v1","sha":base,"repo":{"id":9,"full_name":"sample/desk"}},"state":"open"})
                }
                query if query.starts_with("query ") => {
                    json!({"data":{"repository":{"nameWithOwner":"sample/desk","viewerPermission":"ADMIN","ref":{"name":"release/v1","target":{"oid":base},"branchProtectionRule":classic}}}})
                }
                "repos/sample/desk/rules/branches/release%2Fv1?per_page=100" => rules.clone(),
                route if route.ends_with(&head) => {
                    json!({"sha":head,"tree":{"sha":"c".repeat(40)}})
                }
                _ => {
                    observed = true;
                    return Err(EvidenceError::Unavailable);
                }
            };
            if observed {
                change(&mut value);
            }
            Ok(serde_json::to_vec(&value).unwrap())
        })
    }

    fn observed(classic: Value, rules: Value) -> BasePolicy {
        let PullIdentityObservation::Ready(pull) = snapshot(classic, rules, |_| {}) else {
            panic!("expected PR identity")
        };
        pull.rules
    }

    #[test]
    fn independent_sources_combine_without_weakening_app_or_approval_constraints() {
        let BasePolicy::Reported(only_classic) = observed(classic(), json!([])) else {
            panic!()
        };
        assert_eq!(only_classic.approvals, 2);
        assert!(!only_classic.checks[0].strict);
        let BasePolicy::Reported(only_rules) = observed(Value::Null, rules()) else {
            panic!()
        };
        assert_eq!(only_rules.approvals, 1);
        assert!(only_rules.checks[0].app_id.is_none());
        let BasePolicy::Reported(both) = observed(classic(), rules()) else {
            panic!()
        };
        assert_eq!(both.approvals, 2);
        assert!(both.code_owners && both.last_push && both.dismiss_stale && both.resolve_threads);
        assert_eq!(both.checks.len(), 1);
        assert!(both.checks[0].strict);
        assert_eq!(both.checks[0].app_id.as_deref(), Some("51"));
        assert_eq!(both.workflows, only_rules.workflows);
        assert!(both.workflows[0].sha.is_some());
    }

    #[test]
    fn incomplete_or_conflicting_evidence_never_yields_an_empty_policy() {
        let mut conflict = rules();
        conflict[0]["parameters"]["required_status_checks"][0]["integration_id"] = json!(88);
        for rules in [
            conflict,
            json!([{"type":"future_rule"}]),
            json!(vec![json!({"type":"deletion"}); 100]),
        ] {
            assert_eq!(observed(classic(), rules), BasePolicy::Incomplete);
        }
        for rules in [
            json!([{"type":"pull_request"}]),
            json!([{"type":"required_status_checks","parameters":{}}]),
            json!(null),
        ] {
            assert_eq!(observed(classic(), rules), BasePolicy::Unavailable);
        }
        let mut missing = classic();
        missing
            .as_object_mut()
            .unwrap()
            .remove("requiredStatusChecks");
        assert_eq!(observed(missing, json!([])), BasePolicy::Unavailable);
        assert_eq!(
            observed(Value::Null, json!([])),
            BasePolicy::Reported(Requirements::default())
        );
    }

    #[test]
    fn revoked_visibility_retargeted_base_changed_tree_policy_or_account_invalidate_read() {
        for field in ["viewer", "base", "tree", "policy", "user"] {
            let read = snapshot(classic(), rules(), |response| {
                if let Some(repo) = response.pointer_mut("/data/repository") {
                    match field {
                        "viewer" => repo["viewerPermission"] = json!("READ"),
                        "base" => repo["ref"]["target"]["oid"] = json!("f".repeat(40)),
                        "policy" => repo["ref"]["branchProtectionRule"] = Value::Null,
                        _ => (),
                    }
                }
                if field == "tree" && response.get("tree").is_some() {
                    response["tree"]["sha"] = json!("d".repeat(40));
                }
                if field == "user" && response.get("login").is_some() {
                    response["id"] = json!(99);
                }
            });
            assert_eq!(
                read,
                PullIdentityObservation::Unavailable {
                    problem: PullIdentityProblem::ChangedDuringRead
                },
                "{field}"
            );
        }
    }
}
