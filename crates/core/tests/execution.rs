use agentdesk_core::execution::*;
use std::num::NonZero;

fn fixture_plan() -> EvaluationPlan<'static> {
    EvaluationPlan {
        id: "trial-1",
        scope: EvaluationScope {
            model_revision: "fixture-model@1",
            effort: "high",
            runner_revision: "fixture-runner@1",
            structured_revision: "fixture-tools@1",
            shell_first_revision: "fixture-shell@1",
            boundary: ExecutionBoundary {
                policy: "fixture-policy@1",
                time_limit_ms: NonZero::new(150).unwrap(),
                token_limit: NonZero::new(10_000).unwrap(),
                cost_limit_micros: NonZero::new(250).unwrap(),
                memory_limit_bytes: NonZero::new(512).unwrap(),
            },
        },
        fixtures: &["bug-fix@1", "feature@1"],
        gates: Gates {
            minimum_fixtures: NonZero::new(2).unwrap(),
            minimum_wall_time_improvement_percent: NonZero::new(10).unwrap(),
            maximum_peak_memory_increase_percent: 5,
        },
    }
}

fn receipts<'a>(
    plan: &'a EvaluationPlan<'a>,
    evaluation: &'a Evaluation<'a>,
) -> Vec<TrialReceipt<'a>> {
    evaluation
        .slots()
        .map(|slot| TrialReceipt {
            slot,
            scope: &plan.scope,
            outcome: TrialOutcome::Pass,
            wall_time_ms: NonZero::new(if slot.arm == BlindArm::A { 90 } else { 100 }).unwrap(),
            peak_memory_bytes: NonZero::new(if slot.arm == BlindArm::A { 105 } else { 100 })
                .unwrap(),
            input_tokens: 1_700,
            output_tokens: 300,
            cost_micros: Some(60),
            tool_calls: 12,
        })
        .collect()
}

#[test]
fn chooses_shell_first_only_for_the_qualified_plan_and_supported_runner() {
    use BlindArm::{A, B};
    use StrategyDecision::*;
    use StrategyPreference::ShellFirstWhenQualified;

    let plan = fixture_plan();
    let evaluation = Evaluation::new(&plan, A);
    assert_eq!(
        evaluation.slots().map(|slot| slot.arm).collect::<Vec<_>>(),
        [A, B, B, A, B, A, A, B]
    );
    let evidence = evaluation.qualify(&receipts(&plan, &evaluation)).unwrap();
    assert_eq!(
        choose_strategy(ShellFirstWhenQualified, true, &plan, Some(&evidence)),
        ShellFirst {
            evaluation_id: "trial-1"
        }
    );
    assert_eq!(
        choose_strategy(StrategyPreference::default(), true, &plan, Some(&evidence)),
        StructuredByPreference
    );
    assert_eq!(
        choose_strategy(ShellFirstWhenQualified, false, &plan, Some(&evidence)),
        StructuredShellUnavailable
    );
    assert_eq!(
        choose_strategy(ShellFirstWhenQualified, true, &plan, None),
        StructuredEvidenceRequired
    );

    let mut changed = fixture_plan();
    changed.scope.boundary.policy = "fixture-policy@2";
    assert_eq!(
        choose_strategy(ShellFirstWhenQualified, true, &changed, Some(&evidence)),
        StructuredEvidenceRequired
    );
    changed.scope.boundary.policy = plan.scope.boundary.policy;
    changed.gates.maximum_peak_memory_increase_percent = 0;
    assert_eq!(
        choose_strategy(ShellFirstWhenQualified, true, &changed, Some(&evidence)),
        StructuredEvidenceRequired
    );
}

#[test]
fn successful_trials_must_exercise_the_tool_interface() {
    let plan = fixture_plan();
    let evaluation = Evaluation::new(&plan, BlindArm::A);
    let mut runs = receipts(&plan, &evaluation);
    runs[3].tool_calls = 0;
    assert_eq!(
        evaluation.qualify(&runs).unwrap_err(),
        EvaluationRejection::MissingOrMismatchedReceipt
    );
    runs[3].tool_calls = 1;
    runs[3].cost_micros = None;
    assert_eq!(
        evaluation.qualify(&runs).unwrap_err(),
        EvaluationRejection::MissingOrMismatchedReceipt
    );
    runs[3].cost_micros = Some(0);
    assert_eq!(
        evaluation.qualify(&runs).unwrap().pairs()[0]
            .shell
            .cost_micros,
        60
    );
    runs[3].output_tokens = 0;
    assert_eq!(
        evaluation.qualify(&runs).unwrap_err(),
        EvaluationRejection::MissingOrMismatchedReceipt
    );
}

#[test]
fn measured_pairs_follow_the_blind_assignment_and_use_the_larger_peak() {
    let plan = fixture_plan();
    for shell in [BlindArm::A, BlindArm::B] {
        let evaluation = Evaluation::new(&plan, shell);
        let mut runs = receipts(&plan, &evaluation);
        for row in &mut runs {
            let first = row.slot.arm == shell;
            row.wall_time_ms = NonZero::new(if first { 80 } else { 100 }).unwrap();
            row.peak_memory_bytes = NonZero::new(if first {
                90 + row.slot.ordinal as u64
            } else {
                100
            })
            .unwrap();
            row.tool_calls = if first { 2 } else { 5 };
        }
        let evidence = evaluation.qualify(&runs).unwrap();
        assert_eq!(evidence.pairs().len(), 2);
        for (index, pair) in evidence.pairs().iter().enumerate() {
            assert_eq!(pair.fixture, plan.fixtures[index]);
            assert_eq!(pair.structured.tool_calls, 10);
            let peak = match (shell, index) {
                (BlindArm::A, 0) => 93,
                (BlindArm::B, 0) => 92,
                (BlindArm::A, _) => 96,
                (BlindArm::B, _) => 97,
            };
            assert_eq!(
                pair.shell,
                ArmTotals {
                    wall_time_ms: 160,
                    input_tokens: 3400,
                    output_tokens: 600,
                    cost_micros: 120,
                    tool_calls: 4,
                    peak_memory_bytes: peak
                }
            );
        }
    }
}

#[test]
fn requires_a_complete_ordered_matrix_under_the_same_boundary() {
    use EvaluationRejection::*;

    let plan = fixture_plan();
    let evaluation = Evaluation::new(&plan, BlindArm::A);
    let mut runs = receipts(&plan, &evaluation);
    assert_eq!(
        evaluation.qualify(&runs[..7]).unwrap_err(),
        MissingOrMismatchedReceipt
    );
    runs.swap(0, 1);
    assert_eq!(
        evaluation.qualify(&runs).unwrap_err(),
        MissingOrMismatchedReceipt
    );
    runs.swap(0, 1);
    let mut changed = fixture_plan();
    changed.scope.boundary.time_limit_ms = NonZero::new(160).unwrap();
    runs[3].scope = &changed.scope;
    assert_eq!(
        evaluation.qualify(&runs).unwrap_err(),
        MissingOrMismatchedReceipt
    );
    runs[3].scope = &plan.scope;
    runs[3].input_tokens = plan.scope.boundary.token_limit.get();
    assert_eq!(evaluation.qualify(&runs).unwrap_err(), BoundaryExceeded);
    runs[3].input_tokens = u64::MAX;
    assert_eq!(evaluation.qualify(&runs).unwrap_err(), BoundaryExceeded);
}

#[test]
fn rejects_quality_regressions_and_blocks_that_miss_either_resource_gate() {
    use EvaluationRejection::*;

    let plan = fixture_plan();
    let evaluation = Evaluation::new(&plan, BlindArm::A);
    let mut runs = receipts(&plan, &evaluation);
    for outcome in [
        TrialOutcome::Failed,
        TrialOutcome::Regressed,
        TrialOutcome::NotReproduced,
    ] {
        runs[6].outcome = outcome;
        assert_eq!(evaluation.qualify(&runs).unwrap_err(), QualityGate);
    }
    runs[6].outcome = TrialOutcome::Pass;
    runs[0].wall_time_ms = NonZero::new(1).unwrap();
    runs[6].wall_time_ms = NonZero::new(91).unwrap();
    assert_eq!(evaluation.qualify(&runs).unwrap_err(), WallTimeGate);
    runs[6].wall_time_ms = NonZero::new(90).unwrap();
    runs[6].peak_memory_bytes = NonZero::new(106).unwrap();
    assert_eq!(evaluation.qualify(&runs).unwrap_err(), MemoryGate);
}

#[test]
fn repeated_fixtures_do_not_satisfy_the_minimum_sample_gate() {
    let mut plan = fixture_plan();
    plan.fixtures = &["bug-fix@1", "bug-fix@1"];
    let evaluation = Evaluation::new(&plan, BlindArm::A);
    assert_eq!(
        evaluation
            .qualify(&receipts(&plan, &evaluation))
            .unwrap_err(),
        EvaluationRejection::InvalidPlan
    );
}

#[test]
fn a_blinded_receipt_cannot_be_reused_after_registration_changes() {
    use EvaluationRejection::*;

    let mut stricter = fixture_plan();
    stricter.gates.minimum_wall_time_improvement_percent = NonZero::new(20).unwrap();
    let first = Evaluation::new(&stricter, BlindArm::A);
    let runs = receipts(&stricter, &first);
    assert_eq!(first.qualify(&runs).unwrap_err(), WallTimeGate);

    let relaxed = fixture_plan();
    let second = Evaluation::new(&relaxed, BlindArm::A);
    assert_eq!(
        second.qualify(&runs).unwrap_err(),
        MissingOrMismatchedReceipt
    );

    let reversed = Evaluation::new(&stricter, BlindArm::B);
    assert_eq!(
        reversed.qualify(&runs).unwrap_err(),
        MissingOrMismatchedReceipt
    );
}
