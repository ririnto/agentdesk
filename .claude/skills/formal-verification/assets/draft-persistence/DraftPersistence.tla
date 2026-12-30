---- MODULE DraftPersistence ----
EXTENDS TLC, FiniteSets

CONSTANTS Names, Default, Texts, Empty, BrokenCopy, BrokenPublish, BrokenSelection
ASSUME /\ Default \notin Names
       /\ Empty \in Texts
       /\ BrokenCopy \in BOOLEAN
       /\ BrokenPublish \in BOOLEAN
       /\ BrokenSelection \in BOOLEAN

AllNames == Names \cup {Default}
State == [names: SUBSET Names, selected: AllNames, texts: [AllNames -> Texts]]
Valid(s) == s \in State /\ s.selected \in s.names \cup {Default}
Initial == [names |-> {}, selected |-> Default, texts |-> [n \in AllNames |-> Empty]]

VARIABLES memory, durable, proposed, phase, copy, source, target, value
vars == <<memory, durable, proposed, phase, copy, source, target, value>>

Init == /\ memory = Initial /\ durable = Initial /\ proposed = Initial
        /\ phase = "idle" /\ copy = FALSE /\ source = Default
        /\ target = Default /\ value = Empty

Begin(next, isCopy, old, new, text) ==
    /\ phase = "idle"
    /\ proposed' = next /\ phase' = "writing"
    /\ copy' = isCopy /\ source' = old /\ target' = new /\ value' = text
    /\ UNCHANGED <<memory, durable>>

Create(n) ==
    /\ n \notin memory.names
    /\ Begin([memory EXCEPT !.names = @ \cup {n}, !.selected = n,
                              !.texts[n] = Empty], FALSE, Default, n, Empty)

Duplicate(n, t) ==
    /\ n \notin memory.names
    /\ LET old == memory.selected
           edited == IF BrokenCopy THEN memory.texts ELSE [memory.texts EXCEPT ![old] = t]
       IN Begin([memory EXCEPT !.names = @ \cup {n}, !.selected = n,
                               !.texts = [edited EXCEPT ![n] = t]], TRUE, old, n, t)

Save(t) == Begin([memory EXCEPT !.texts[memory.selected] = t], FALSE, Default, Default, t)

Rename(n) ==
    /\ memory.selected # Default
    /\ n = memory.selected \/ n \notin memory.names
    /\ LET old == memory.selected
       IN Begin([memory EXCEPT !.names = (@ \ {old}) \cup {n}, !.selected = n,
                               !.texts[n] = memory.texts[old]], FALSE, old, n, Empty)

Delete ==
    /\ memory.selected # Default
    /\ Begin([memory EXCEPT !.names = @ \ {memory.selected}, !.selected = Default],
             FALSE, Default, Default, Empty)

Select(n) ==
    /\ BrokenSelection \/ n \in memory.names \cup {Default}
    /\ Begin([memory EXCEPT !.selected = n], FALSE, Default, n, Empty)

Persist == /\ phase = "writing" /\ durable' = proposed /\ phase' = "persisted"
           /\ UNCHANGED <<memory, proposed, copy, source, target, value>>

Fail == /\ phase = "writing" /\ phase' = "idle"
        /\ memory' = IF BrokenPublish THEN proposed ELSE memory
        /\ UNCHANGED <<durable, proposed, copy, source, target, value>>

Publish == /\ phase = "persisted" /\ memory' = durable /\ phase' = "idle"
           /\ UNCHANGED <<durable, proposed, copy, source, target, value>>

Restart == /\ phase # "idle" /\ memory' = durable /\ phase' = "idle"
           /\ UNCHANGED <<durable, proposed, copy, source, target, value>>

Next == \/ \E n \in Names : Create(n) \/ Rename(n)
        \/ \E n \in Names, t \in Texts : Duplicate(n, t)
        \/ \E t \in Texts : Save(t)
        \/ \E n \in AllNames : Select(n)
        \/ Delete \/ Persist \/ Fail \/ Publish \/ Restart

Spec == Init /\ [][Next]_vars

ValidSelection == Valid(memory) /\ Valid(durable) /\ Valid(proposed)
StableAgreement == phase = "idle" => memory = durable
BeforePersistAgreement == phase = "writing" => memory = durable
AfterPersistAgreement == phase = "persisted" => durable = proposed
DuplicateAtomic == (phase \in {"writing", "persisted"} /\ copy) =>
    /\ proposed.names = memory.names \cup {target}
    /\ proposed.selected = target
    /\ proposed.texts[source] = value /\ proposed.texts[target] = value
    /\ \A n \in AllNames \ {source, target} : proposed.texts[n] = memory.texts[n]
====
