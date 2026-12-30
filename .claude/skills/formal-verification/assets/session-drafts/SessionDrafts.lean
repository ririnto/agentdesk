namespace AgentDesk.SessionDrafts

structure Draft where
  name : Nat
  text : String

structure State where
  defaultText : String
  drafts : List Draft
  selected : Option Nat

def names (drafts : List Draft) : List Nat := drafts.map Draft.name

def readNamed (name : Nat) : List Draft → Option String
  | [] => none
  | draft :: rest => if draft.name = name then some draft.text else readNamed name rest

def writeNamed (name : Nat) (text : String) : List Draft → List Draft
  | [] => []
  | draft :: rest =>
    if draft.name = name then { draft with text := text } :: rest
    else draft :: writeNamed name text rest

def readSelected (state : State) : Option String :=
  match state.selected with
  | none => some state.defaultText
  | some name => readNamed name state.drafts

def save (state : State) (text : String) : State :=
  match state.selected with
  | none => { state with defaultText := text }
  | some name => { state with drafts := writeNamed name text state.drafts }

def duplicate (state : State) (fresh : Nat) (text : String) : State :=
  let saved := save state text
  { saved with drafts := saved.drafts ++ [{ name := fresh, text := text }], selected := some fresh }

theorem write_preserves_names (name : Nat) (text : String) (drafts : List Draft) :
    names (writeNamed name text drafts) = names drafts := by
  induction drafts with
  | nil => rfl
  | cons draft rest ih =>
    by_cases h : draft.name = name
    · simp [names, writeNamed, h]
    · simpa [names, writeNamed, h] using congrArg (List.cons draft.name) ih

theorem write_preserves_other (target other : Nat) (text : String) (drafts : List Draft)
    (different : target ≠ other) :
    readNamed other (writeNamed target text drafts) = readNamed other drafts := by
  induction drafts with
  | nil => rfl
  | cons draft rest ih =>
    by_cases h : draft.name = target
    · simp [writeNamed, h, readNamed, different]
    · simp [writeNamed, h, readNamed, ih]

theorem write_sets_existing (name : Nat) (text : String) (drafts : List Draft)
    (present : name ∈ names drafts) :
    readNamed name (writeNamed name text drafts) = some text := by
  induction drafts with
  | nil => simp [names] at present
  | cons draft rest ih =>
    by_cases h : draft.name = name
    · simp [writeNamed, h, readNamed]
    · have member : name ∈ names rest := by simpa [names, Ne.symm h] using present
      simp [writeNamed, h, readNamed, ih member]

theorem save_preserves_names (state : State) (text : String) :
    names (save state text).drafts = names state.drafts := by
  unfold save
  split <;> simp [write_preserves_names]

theorem save_sets_selected (state : State) (text : String)
    (valid : ∀ name, state.selected = some name → name ∈ names state.drafts) :
    readSelected (save state text) = some text := by
  cases h : state.selected with
  | none => simp [save, readSelected, h]
  | some name => simpa [save, readSelected, h] using write_sets_existing name text state.drafts (valid name h)

theorem duplicate_names (state : State) (fresh : Nat) (text : String) :
    names (duplicate state fresh text).drafts = names state.drafts ++ [fresh] := by
  simp only [duplicate, names, List.map_append, List.map_cons, List.map_nil]
  change names (save state text).drafts ++ [fresh] = names state.drafts ++ [fresh]
  rw [save_preserves_names]

theorem duplicate_unique (state : State) (fresh : Nat) (text : String)
    (unique : (names state.drafts).Nodup) (absent : fresh ∉ names state.drafts) :
    (names (duplicate state fresh text).drafts).Nodup := by
  rw [duplicate_names]
  simp [List.nodup_append, unique]
  intro name member equal
  exact absent (equal ▸ member)

theorem read_append_fresh (drafts : List Draft) (fresh : Nat) (text : String)
    (absent : fresh ∉ names drafts) :
    readNamed fresh (drafts ++ [{ name := fresh, text := text }]) = some text := by
  induction drafts with
  | nil => simp [readNamed]
  | cons draft rest ih =>
    have different : draft.name ≠ fresh := by
      intro equal
      exact absent (by simp [names, equal])
    have tailAbsent : fresh ∉ names rest := by
      intro member
      exact absent (by simp [names] at member ⊢; exact Or.inr member)
    simp [readNamed, different, ih tailAbsent]

theorem read_append_existing (drafts : List Draft) (entry : Draft) (name : Nat) (text : String)
    (found : readNamed name drafts = some text) :
    readNamed name (drafts ++ [entry]) = some text := by
  induction drafts with
  | nil => simp [readNamed] at found
  | cons draft rest ih =>
    by_cases h : draft.name = name
    · simpa [readNamed, h] using found
    · simpa [readNamed, h] using ih (by simpa [readNamed, h] using found)

theorem duplicate_copy (state : State) (fresh : Nat) (text : String)
    (absent : fresh ∉ names state.drafts) :
    readSelected (duplicate state fresh text) = some text := by
  change readNamed fresh ((save state text).drafts ++ [{ name := fresh, text := text }]) = some text
  apply read_append_fresh
  rwa [save_preserves_names]

theorem duplicate_source_committed (state : State) (fresh : Nat) (text : String)
    (valid : ∀ name, state.selected = some name → name ∈ names state.drafts) :
    readSelected { duplicate state fresh text with selected := state.selected } = some text := by
  cases h : state.selected with
  | none => simp [readSelected, duplicate, save, h]
  | some name =>
    have found : readNamed name (save state text).drafts = some text := by
      simpa [save, h] using write_sets_existing name text state.drafts (valid name h)
    simpa [readSelected, duplicate, h] using
      read_append_existing (save state text).drafts { name := fresh, text := text } name text found

end AgentDesk.SessionDrafts
