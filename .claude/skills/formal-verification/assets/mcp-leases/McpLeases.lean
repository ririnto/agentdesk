namespace AgentDesk.McpLeases

structure Lease where
  owner : Nat
  child : Nat
  allowed : Bool

def retire (child : Nat) (leases : List Lease) :=
  leases.filter (fun l => l.child != child)

def recover (failed replacement caller : Nat) (leases : List Lease) :=
  { owner := caller, child := replacement, allowed := false : Lease } :: retire failed leases

theorem unrelated_survives (leases : List Lease) (failed : Nat) (l : Lease)
    (other : l.child ≠ failed) : l ∈ retire failed leases ↔ l ∈ leases := by
  simp [retire, other]

theorem no_grant_migrates (leases : List Lease) (failed replacement caller : Nat)
    (fresh : ∀ l ∈ leases, l.child ≠ replacement) (l : Lease)
    (member : l ∈ recover failed replacement caller leases) (allowed : l.allowed = true) :
    l ∈ leases ∧ l.child ≠ failed ∧ l.child ≠ replacement := by
  simp [recover, retire] at member
  rcases member with h | ⟨old, other⟩
  · subst l
    simp at allowed
  · exact ⟨old, other, fresh l old⟩

end AgentDesk.McpLeases
