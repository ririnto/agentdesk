---- MODULE McpLeases ----
EXTENDS Naturals
CONSTANT CarryGrants
Agents == {"Builder", "Reviewer"}
VARIABLES generation, live, leases, permits, pending
vars == <<generation, live, leases, permits, pending>>
Empty == [a \in Agents |-> 0]
Init == /\ generation = 0 /\ live = FALSE /\ leases = {}
        /\ permits = Empty /\ pending = {}

\* One compatible key. A successful start (including recovery) is atomic
\* to the broker; discovery failures never publish leases.
Start(a) ==
  /\ ~live /\ generation < 3
  /\ generation' = generation + 1 /\ live' = TRUE
  /\ leases' = {a}
  /\ permits' = IF CarryGrants THEN permits ELSE Empty
  /\ pending' = {}
Join(a) ==
  /\ live /\ a \notin leases /\ leases' = leases \cup {a}
  /\ UNCHANGED <<generation, live, permits, pending>>
Grant(a) ==
  /\ live /\ a \in leases /\ permits' = [permits EXCEPT ![a] = generation]
  /\ UNCHANGED <<generation, live, leases, pending>>
Call(a) ==
  /\ live /\ a \in leases /\ permits[a] # 0
  /\ pending' = pending \cup {a}
  /\ UNCHANGED <<generation, live, leases, permits>>
Cancel(a) ==
  /\ a \in pending /\ pending' = pending \ {a}
  /\ UNCHANGED <<generation, live, leases, permits>>
Release(a) ==
  /\ a \in leases /\ leases' = leases \ {a}
  /\ live' = (live /\ leases' # {})
  /\ permits' = [permits EXCEPT ![a] = 0]
  /\ pending' = pending \ {a} /\ UNCHANGED generation
Crash ==
  /\ live /\ live' = FALSE /\ pending' = {}
  /\ UNCHANGED <<generation, leases, permits>>
Next == Crash \/ \E a \in Agents : Start(a) \/ Join(a) \/ Grant(a) \/ Call(a) \/ Cancel(a) \/ Release(a)
Spec == Init /\ [][Next]_vars
Owned == live => leases # {}
FreshGrants == \A a \in Agents : permits[a] # 0 => (a \in leases /\ permits[a] = generation)
Authorized == \A a \in pending : live /\ a \in leases /\ permits[a] = generation
====
