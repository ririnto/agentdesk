---- MODULE DesktopAdmission ----
EXTENDS Integers
CONSTANT Fault
PRs == {1, 2}
Ids == {1, 2}
None == [root |-> 0, directory |-> 0]
Checkouts == [root : Ids, directory : Ids]
VARIABLE bindings
Init == bindings = [p \in PRs |-> None]
Active == {p \in PRs : bindings[p] # None}

Submit(p, checkout) ==
  /\ p \notin Active
  /\ \A other \in Active :
     /\ (bindings[other].root # checkout.root \/ Fault = "IgnoreRoot")
     /\ (bindings[other].directory # checkout.directory \/ Fault = "IgnoreDirectory")
  /\ bindings' = [bindings EXCEPT ![p] = checkout]

Withdraw(p) ==
  /\ p \in Active
  /\ bindings' = [bindings EXCEPT ![p] = None]

Next == \E p \in PRs : Withdraw(p) \/ (\E checkout \in Checkouts : Submit(p, checkout))
Spec == Init /\ [][Next]_bindings
DistinctActive ==
  \A p, q \in Active : p # q =>
    bindings[p].root # bindings[q].root /\ bindings[p].directory # bindings[q].directory
====
