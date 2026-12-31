use agentdesk_core::{
    execution::BlindArm,
    synthetic_trials::{self, BlindGrade, SyntheticHarness, TrialError},
};
use serde_json::json;
use uuid::Uuid;

fn main() -> Result<(), TrialError> {
    let plan = synthetic_trials::plan();
    let shell = if Uuid::new_v4().as_u128() & 1 == 0 {
        BlindArm::A
    } else {
        BlindArm::B
    };
    let batch = synthetic_trials::run(&plan, shell)?;
    let grades = batch
        .artifacts()
        .map(|artifact| BlindGrade {
            id: artifact.id.clone(),
            outcome: synthetic_trials::outcome(artifact),
        })
        .collect();
    let report = batch.complete(grades)?;
    let rows: Vec<_> = report
        .rows
        .iter()
        .map(|row| {
            json!({
                "ordinal": row.ordinal,
                "arm": format!("{:?}",row.arm),
                "harness": match row.harness {
                    SyntheticHarness::ShellFirst => plan.scope.shell_first_revision,
                    SyntheticHarness::Structured => plan.scope.structured_revision,
                },
                "fixture": row.artifact.fixture,
                "commit": row.fixture_commit,
                "baseline": format!("{:?}",row.artifact.baseline),
                "verification": format!("{:?}",row.artifact.verification),
                "grade": format!("{:?}",row.grade),
                "edit_ns": row.edit_elapsed.as_nanos(),
                "elapsed_ns": row.elapsed.as_nanos(),
                "tokens": row.model_tokens,
                "cost_micros": row.model_cost_micros,
                "tool_calls": row.model_tool_calls,
                "peak_memory_bytes": row.peak_memory_bytes,
            })
        })
        .collect();
    println!(
        "{}",
        json!({
            "suite":plan.id,
            "model":plan.scope.model_revision,
            "runner":plan.scope.runner_revision,
            "os":std::env::consts::OS,
            "arch":std::env::consts::ARCH,
            "policy":plan.scope.boundary.policy,
            "deadline_ms":plan.scope.boundary.time_limit_ms,
            "trials":rows,
        })
    );
    Ok(())
}
