namespace AgentDesk.SessionArchive

structure File where
  version : Nat
  body : List Nat
  compressed : Bool
  archived : Bool
  revision : Nat

def reopen (decode : List Nat → Option (List Nat)) (file : File) :=
  if file.version = 1 then
    if file.compressed then decode file.body else some file.body
  else none

def publish (decode : List Nat → Option (List Nat)) (old candidate : File)
    (expected : Nat) (cancelled : Bool) : File :=
  if old.revision = expected ∧ !cancelled ∧ old.archived ∧ candidate.archived ∧
      candidate.revision = expected + 1 ∧ (reopen decode old).isSome ∧
      reopen decode candidate = reopen decode old then candidate else old

theorem preserve_history (decode : List Nat → Option (List Nat)) (old candidate : File)
    (rev : Nat) (cancelled : Bool) :
    reopen decode (publish decode old candidate rev cancelled) = reopen decode old := by
  unfold publish
  split
  · simp_all
  · rfl

theorem reject_late (decode : List Nat → Option (List Nat)) (old candidate : File)
    (rev : Nat) (cancelled : Bool) (late : old.revision ≠ rev ∨ cancelled = true) :
    publish decode old candidate rev cancelled = old := by
  rcases late with stale | stopped
  · simp [publish, stale]
  · simp [publish, stopped]

theorem move_preserves_history (decode : List Nat → Option (List Nat)) (file : File) :
    reopen decode { file with archived := !file.archived, revision := file.revision + 1 } =
      reopen decode file := by rfl

end AgentDesk.SessionArchive
