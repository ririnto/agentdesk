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
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let directory = match args.as_slice() {
        [] => None,
        [flag, path] if flag == "--record" => Some(std::path::Path::new(path)),
        _ => return Err(TrialError::InvalidPlan),
    };
    let batch = synthetic_trials::run(&plan, shell, directory)?;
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
            let mut result = row.measurement();
            result["ordinal"] = json!(row.ordinal);
            result["arm"] = json!(format!("{:?}", row.arm));
            result["harness"] = json!(match row.harness {
                SyntheticHarness::ShellFirst => plan.scope.shell_first_revision,
                SyntheticHarness::Structured => plan.scope.structured_revision,
            });
            result["fixture"] = json!(row.artifact.fixture);
            result["grade"] = json!(format!("{:?}", row.grade));
            result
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
