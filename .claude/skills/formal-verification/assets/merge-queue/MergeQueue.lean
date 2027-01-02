namespace AgentDesk.MergeQueue

inductive Mode where
  | live | simulation
  deriving DecidableEq, BEq

inductive Platform where
  | linux | macos | windows
  deriving DecidableEq, BEq

structure Policy where
  coordinator : Nat
  observer : Nat
  required : List Platform
  deriving DecidableEq

structure Candidate where
  pr : Nat
  author : Nat
  builder : Nat
  reviewer : Nat
  base : Nat
  head : Nat
  tree : Nat
  reviewedHead : Nat
  deriving DecidableEq

structure Receipt where
  attempt : Nat
  head : Nat
  platform : Platform
  source : Mode
  passed : Bool
  deriving DecidableEq

structure Attempt where
  id : Nat
  members : List Candidate
  base : Nat
  head : Nat
  probe : Bool
  checks : Platform → Option Receipt

structure State where
  mode : Mode
  policy : Policy
  base : Nat
  active : Option Attempt

structure Permit where
  attempt : Nat
  pr : Nat
  base : Nat
  head : Nat
  tree : Nat
  deriving DecidableEq

def allPassed (policy : Policy) (attempt : Attempt) : Prop :=
  ∀ p ∈ policy.required, ∃ receipt, attempt.checks p = some receipt ∧ receipt.passed = true

noncomputable def grant (state : State) : Option Permit := by
  classical
  exact if state.mode = .live then
    match state.active with
    | some attempt =>
      match attempt.members with
      | [candidate] =>
        if attempt.probe = false ∧ allPassed state.policy attempt then
          some ⟨attempt.id, candidate.pr, attempt.base, attempt.head, candidate.tree⟩
        else none
      | _ => none
    | none => none
  else none

-- The active attempt is an invariant of the queue transitions, not an extra
-- check performed by Rust's merge_permit.
def Current (state : State) : Prop :=
  ∀ attempt, state.active = some attempt →
    attempt.base = state.base ∧
    (∀ candidate ∈ attempt.members,
      candidate.base = state.base ∧ candidate.reviewedHead = candidate.head ∧
      candidate.builder ≠ candidate.reviewer ∧ candidate.author ≠ candidate.reviewer ∧
      candidate.reviewer ≠ state.policy.coordinator ∧ candidate.reviewer ≠ state.policy.observer ∧
      (attempt.members = [candidate] → attempt.head = candidate.head)) ∧
    (∀ p receipt, attempt.checks p = some receipt →
      receipt.attempt = attempt.id ∧ receipt.head = attempt.head ∧
      receipt.platform = p ∧ receipt.source = state.mode)

def withdraw (state : State) (pr : Nat) : State :=
  match state.active with
  | some attempt =>
    if attempt.members.any (fun candidate => candidate.pr == pr) then
      { state with active := none }
    else state
  | none => state

theorem withdrawn_member_revokes_permit (state : State) (attempt : Attempt) (candidate : Candidate)
    (active : state.active = some attempt) (member : candidate ∈ attempt.members) :
    grant (withdraw state candidate.pr) = none := by
  have found : attempt.members.any (fun c => c.pr == candidate.pr) = true :=
    List.any_eq_true.mpr ⟨candidate, member, by simp⟩
  simp [withdraw, active, found, grant]

theorem simulation_no_permit (state : State) (h : state.mode = .simulation) :
    grant state = none := by
  classical
  simp [grant, h]

theorem permit_has_exact_evidence (state : State) (permit : Permit)
    (current : Current state) (h : grant state = some permit) :
    state.mode = .live ∧
    ∃ attempt candidate,
      state.active = some attempt ∧ attempt.members = [candidate] ∧
      attempt.probe = false ∧
      permit = ⟨attempt.id, candidate.pr, state.base, candidate.head, candidate.tree⟩ ∧
      candidate.reviewedHead = candidate.head ∧ candidate.builder ≠ candidate.reviewer ∧ candidate.author ≠ candidate.reviewer ∧
      ∀ p ∈ state.policy.required, ∃ receipt,
        attempt.checks p = some receipt ∧ receipt.passed = true ∧ receipt.attempt = permit.attempt ∧
        receipt.head = permit.head ∧ receipt.platform = p ∧ receipt.source = .live := by
  classical
  by_cases live : state.mode = .live
  · cases activeEq : state.active with
    | none => simp [grant, live, activeEq] at h
    | some attempt =>
      cases membersEq : attempt.members with
      | nil => simp [grant, live, activeEq, membersEq] at h
      | cons candidate rest =>
        cases rest with
        | nil =>
          by_cases eligible : attempt.probe = false ∧ allPassed state.policy attempt
          · simp [grant, live, activeEq, membersEq, eligible] at h
            subst permit
            obtain ⟨baseEq, candidates, receipts⟩ := current attempt activeEq
            obtain ⟨_, reviewed, independent, author, _, _, headEq⟩ :=
              candidates candidate (by simp [membersEq])
            specialize headEq membersEq
            refine ⟨live, attempt, candidate, rfl, membersEq, eligible.1, ?_, reviewed, independent, author, ?_⟩
            · simp [baseEq, headEq]
            · intro p required
              obtain ⟨receipt, checked, passed⟩ := eligible.2 p required
              obtain ⟨idEq, receiptHead, platformEq, sourceEq⟩ := receipts p receipt checked
              exact ⟨receipt, checked, passed, idEq, receiptHead, platformEq, sourceEq.trans live⟩
          · simp [grant, live, activeEq, membersEq, eligible] at h
        | cons next tail => simp [grant, live, activeEq, membersEq] at h
  · simp [grant, live] at h

def authorizeObservation (policy : Policy) (actor : Nat) : Bool :=
  actor == policy.coordinator

theorem unauthorized_observation (policy : Policy) (actor : Nat)
    (h : actor ≠ policy.coordinator) : authorizeObservation policy actor = false := by
  simp [authorizeObservation, h]

def replayAllowed (initialPolicy requestedPolicy : Policy)
    (initialMode requestedMode : Mode) (initialBase requestedBase : Nat) : Bool :=
  decide (initialPolicy = requestedPolicy ∧ initialMode = requestedMode ∧ initialBase = requestedBase)

theorem replay_pins_mode_policy_base (initialPolicy requestedPolicy : Policy)
    (initialMode requestedMode : Mode) (initialBase requestedBase : Nat)
    (h : replayAllowed initialPolicy requestedPolicy initialMode requestedMode initialBase requestedBase = true) :
    initialPolicy = requestedPolicy ∧ initialMode = requestedMode ∧ initialBase = requestedBase := by
  simpa [replayAllowed] using h

def commitRevision (current expected entries : Nat) (persisted : Bool) : Nat :=
  if current = expected ∧ persisted then current + entries else current

theorem stale_or_interrupted_preserves_revision (current expected entries : Nat) (persisted : Bool)
    (h : current ≠ expected ∨ persisted = false) :
    commitRevision current expected entries persisted = current := by
  rcases h with stale | interrupted
  · simp [commitRevision, stale]
  · simp [commitRevision, interrupted]

def admissionAllowed (active : List (Nat × Nat)) (checkout : Nat × Nat) : Bool :=
  active.all (fun prior => prior.1 != checkout.1 && prior.2 != checkout.2)

theorem admitted_checkout_disjoint (active : List (Nat × Nat)) (checkout prior : Nat × Nat)
    (member : prior ∈ active) (accepted : admissionAllowed active checkout = true) :
    prior.1 ≠ checkout.1 ∧ prior.2 ≠ checkout.2 := by
  rcases prior with ⟨root, directory⟩
  simp [admissionAllowed, List.all_eq_true] at accepted
  have disjoint := accepted root directory member
  simp_all

def completeAdmissions (expected : List (Nat × Nat)) (observed : Nat → Option Nat) : Bool :=
  expected.all (fun binding => observed binding.1 == some binding.2)

theorem admitted_record_pins_identity (expected : List (Nat × Nat)) (observed : Nat → Option Nat)
    (id fingerprint : Nat) (member : (id, fingerprint) ∈ expected)
    (valid : completeAdmissions expected observed = true) : observed id = some fingerprint := by
  simp [completeAdmissions, List.all_eq_true] at valid
  have binding := valid id fingerprint member
  simp_all

structure RecoveryIntent where
  id : Nat
  provider : Nat
  exactScope : Nat
  tree : Nat
  deriving DecidableEq

structure RecoveryReceipt where
  intent : RecoveryIntent
  tree : Nat
  authenticated : Bool

def recoveryAllowed (pending : RecoveryIntent) (receipt : RecoveryReceipt)
    (authority : Nat) (verifiedTree : Nat) : Bool :=
  decide (receipt.intent = pending ∧ authority = pending.provider ∧
    receipt.authenticated = true ∧ receipt.tree = pending.tree ∧ verifiedTree = pending.tree)

theorem recovery_requires_exact_receipt (pending : RecoveryIntent) (receipt : RecoveryReceipt)
    (authority verifiedTree : Nat)
    (accepted : recoveryAllowed pending receipt authority verifiedTree = true) :
    receipt.intent = pending ∧ authority = pending.provider ∧
    receipt.authenticated = true ∧ receipt.tree = pending.tree ∧ verifiedTree = pending.tree := by
  simpa [recoveryAllowed] using accepted

def dispatchAllowed (durable armed : Bool) (calls : Nat) : Bool :=
  decide (durable = true ∧ armed = true ∧ calls = 0)

theorem dispatch_requires_new_durable_intent (durable armed : Bool) (calls : Nat)
    (allowed : dispatchAllowed durable armed calls = true) :
    durable = true ∧ armed = true ∧ calls = 0 := by
  simpa [dispatchAllowed] using allowed

def intentMatchesMarker (marker payload : Nat) : Bool :=
  decide (marker = payload)

theorem recovered_intent_matches_marker (marker payload : Nat)
    (allowed : intentMatchesMarker marker payload = true) : marker = payload := by
  simpa [intentMatchesMarker] using allowed

end AgentDesk.MergeQueue
