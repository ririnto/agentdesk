//! Match evaluation receipts and choose a tool interface under one execution boundary.

use std::num::{NonZeroU8, NonZeroU64, NonZeroUsize};
use std::{collections::HashSet, fmt, ptr};

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct ExecutionBoundary<'a> {
    /// Versioned identity of the sandbox, fixture setup, permissions, audit and approvals.
    pub policy: &'a str,
    pub time_limit_ms: NonZeroU64,
    pub token_limit: NonZeroU64,
    pub cost_limit_micros: NonZeroU64,
    pub memory_limit_bytes: NonZeroU64,
}

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct EvaluationScope<'a> {
    pub model_revision: &'a str,
    pub effort: &'a str,
    pub runner_revision: &'a str,
    pub structured_revision: &'a str,
    pub shell_first_revision: &'a str,
    pub boundary: ExecutionBoundary<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlindArm {
    A,
    B,
}

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct EvaluationPlan<'a> {
    pub id: &'a str,
    pub scope: EvaluationScope<'a>,
    /// Ordered, immutable fixture-and-verifier revisions.
    pub fixtures: &'a [&'a str],
    pub gates: Gates,
}

impl EvaluationPlan<'_> {
    pub(crate) fn validate(&self) -> Result<(), EvaluationRejection> {
        let plan = self;
        if [
            plan.id,
            plan.scope.model_revision,
            plan.scope.effort,
            plan.scope.runner_revision,
            plan.scope.structured_revision,
            plan.scope.shell_first_revision,
            plan.scope.boundary.policy,
        ]
        .into_iter()
        .any(str::is_empty)
            || plan.gates.minimum_wall_time_improvement_percent.get() >= 100
            || plan.fixtures.len() < plan.gates.minimum_fixtures.get()
            || plan.fixtures.iter().any(|fixture| fixture.is_empty())
            || plan.fixtures.iter().collect::<HashSet<_>>().len() != plan.fixtures.len()
        {
            return Err(EvaluationRejection::InvalidPlan);
        }
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct Gates {
    pub minimum_fixtures: NonZeroUsize,
    pub minimum_wall_time_improvement_percent: NonZeroU8,
    pub maximum_peak_memory_increase_percent: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrialSlot<'a> {
    pub plan_id: &'a str,
    pub fixture: &'a str,
    pub ordinal: usize,
    pub arm: BlindArm,
    registration: TrialRegistration<'a>,
}

#[derive(Clone, Copy)]
struct TrialRegistration<'a>(&'a BlindArm);

impl PartialEq for TrialRegistration<'_> {
    fn eq(&self, other: &Self) -> bool {
        ptr::eq(self.0, other.0)
    }
}

impl Eq for TrialRegistration<'_> {}

impl fmt::Debug for TrialRegistration<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TrialRegistration")
    }
}

#[derive(Debug)]
pub struct TrialReceipt<'a> {
    pub slot: TrialSlot<'a>,
    pub scope: &'a EvaluationScope<'a>,
    pub outcome: TrialOutcome,
    pub wall_time_ms: NonZeroU64,
    pub peak_memory_bytes: NonZeroU64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_micros: Option<u64>,
    pub tool_calls: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrialOutcome {
    Pass,
    Failed,
    Regressed,
    NotReproduced,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvaluationRejection {
    InvalidPlan,
    MissingOrMismatchedReceipt,
    BoundaryExceeded,
    QualityGate,
    WallTimeGate,
    MemoryGate,
}

/// Issued only by evaluating a complete, matching set of receipts.
#[derive(Debug)]
pub struct Qualification<'a> {
    plan: &'a EvaluationPlan<'a>,
    pairs: Vec<FixturePair<'a>>,
}

impl<'a> Qualification<'a> {
    pub fn pairs(&self) -> &[FixturePair<'a>] {
        &self.pairs
    }
}

#[derive(Debug)]
pub struct FixturePair<'a> {
    pub fixture: &'a str,
    pub shell: ArmTotals,
    pub structured: ArmTotals,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ArmTotals {
    pub wall_time_ms: u128,
    pub input_tokens: u128,
    pub output_tokens: u128,
    pub cost_micros: u128,
    pub tool_calls: u128,
    pub peak_memory_bytes: u64,
}

impl ArmTotals {
    fn measure([a, b]: [&TrialReceipt<'_>; 2]) -> Result<Self, EvaluationRejection> {
        let sum = |x: u64, y: u64| u128::from(x) + u128::from(y);
        let cost = |receipt: &TrialReceipt<'_>| {
            receipt
                .cost_micros
                .ok_or(EvaluationRejection::MissingOrMismatchedReceipt)
        };
        Ok(Self {
            wall_time_ms: sum(a.wall_time_ms.get(), b.wall_time_ms.get()),
            input_tokens: sum(a.input_tokens, b.input_tokens),
            output_tokens: sum(a.output_tokens, b.output_tokens),
            cost_micros: sum(cost(a)?, cost(b)?),
            tool_calls: sum(a.tool_calls, b.tool_calls),
            peak_memory_bytes: a.peak_memory_bytes.max(b.peak_memory_bytes).get(),
        })
    }
}

/// The coordinator holds the assignment and gives graders only the blinded slots.
pub struct Evaluation<'a> {
    plan: &'a EvaluationPlan<'a>,
    shell_first: BlindArm,
}

impl<'a> Evaluation<'a> {
    pub fn new(plan: &'a EvaluationPlan<'a>, shell_first: BlindArm) -> Self {
        Self { plan, shell_first }
    }

    pub fn slots(&self) -> impl Iterator<Item = TrialSlot<'_>> {
        use BlindArm::{A, B};

        self.plan
            .fixtures
            .iter()
            .enumerate()
            .flat_map(move |(index, &fixture)| {
                let order = if index % 2 == 0 {
                    [A, B, B, A]
                } else {
                    [B, A, A, B]
                };
                order
                    .into_iter()
                    .enumerate()
                    .map(move |(position, arm)| TrialSlot {
                        plan_id: self.plan.id,
                        fixture,
                        ordinal: index * order.len() + position,
                        arm,
                        registration: TrialRegistration(&self.shell_first),
                    })
            })
    }

    pub fn qualify(
        &self,
        receipts: &[TrialReceipt<'_>],
    ) -> Result<Qualification<'a>, EvaluationRejection> {
        use EvaluationRejection::*;

        let plan = self.plan;
        plan.validate()?;

        if receipts.len() != plan.fixtures.len() * 4
            || self
                .slots()
                .zip(receipts)
                .any(|(slot, receipt)| slot != receipt.slot || receipt.scope != &plan.scope)
        {
            return Err(MissingOrMismatchedReceipt);
        }

        let boundary = &plan.scope.boundary;
        if receipts.iter().any(|receipt| {
            receipt.wall_time_ms > boundary.time_limit_ms
                || receipt.peak_memory_bytes > boundary.memory_limit_bytes
                || u128::from(receipt.input_tokens) + u128::from(receipt.output_tokens)
                    > u128::from(boundary.token_limit.get())
                || receipt
                    .cost_micros
                    .is_some_and(|cost| cost > boundary.cost_limit_micros.get())
        }) {
            return Err(BoundaryExceeded);
        }

        // A failed or unreproducible run cannot supply a valid speed comparison.
        if receipts
            .iter()
            .any(|receipt| receipt.outcome != TrialOutcome::Pass)
        {
            return Err(QualityGate);
        }

        if receipts
            .iter()
            .any(|r| r.input_tokens == 0 || r.output_tokens == 0 || r.tool_calls == 0)
        {
            return Err(MissingOrMismatchedReceipt);
        }
        let mut pairs = Vec::with_capacity(plan.fixtures.len());
        for (&fixture, [first, second, third, fourth]) in
            plan.fixtures.iter().zip(receipts.as_chunks::<4>().0)
        {
            let (shell, structured) = if first.slot.arm == self.shell_first {
                ([first, fourth], [second, third])
            } else {
                ([second, third], [first, fourth])
            };
            let shell = ArmTotals::measure(shell)?;
            let structured = ArmTotals::measure(structured)?;
            let allowed_wall =
                u128::from(100 - plan.gates.minimum_wall_time_improvement_percent.get());
            if shell.wall_time_ms * 100 > structured.wall_time_ms * allowed_wall {
                return Err(WallTimeGate);
            }
            let allowed_peak = 100 + u128::from(plan.gates.maximum_peak_memory_increase_percent);
            if u128::from(shell.peak_memory_bytes) * 100
                > u128::from(structured.peak_memory_bytes) * allowed_peak
            {
                return Err(MemoryGate);
            }
            pairs.push(FixturePair {
                fixture,
                shell,
                structured,
            });
        }

        Ok(Qualification { plan, pairs })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StrategyPreference {
    #[default]
    Structured,
    ShellFirstWhenQualified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrategyDecision<'a> {
    StructuredByPreference,
    StructuredShellUnavailable,
    StructuredEvidenceRequired,
    ShellFirst { evaluation_id: &'a str },
}

pub fn choose_strategy<'a>(
    preference: StrategyPreference,
    shell_available: bool,
    current: &EvaluationPlan<'_>,
    qualification: Option<&Qualification<'a>>,
) -> StrategyDecision<'a> {
    if preference == StrategyPreference::Structured {
        return StrategyDecision::StructuredByPreference;
    }
    if !shell_available {
        return StrategyDecision::StructuredShellUnavailable;
    }
    match qualification {
        Some(qualification) if qualification.plan == current => StrategyDecision::ShellFirst {
            evaluation_id: qualification.plan.id,
        },
        _ => StrategyDecision::StructuredEvidenceRequired,
    }
}
