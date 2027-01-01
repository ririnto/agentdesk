---- MODULE MergeQueue ----
EXTENDS Integers, FiniteSets

CONSTANTS MaxRevision, Fault
PRs == {1, 2}
Platforms == {"Linux", "MacOs", "Windows"}
Modes == {"Live", "Simulation"}
Outcomes == {"Passed", "Blocked"}
Head(p, generation) == 10 * p + generation
Tree(p, generation) == 100 + Head(p, generation)
Author(p) == IF p = 1 THEN "Author1" ELSE "Author2"
Builder(p) == IF p = 1 THEN "Builder1" ELSE "Builder2"
EmptyCandidate == [gen |-> 0, base |-> 0, status |-> "Absent",
                   ticket |-> 0, reviewedHead |-> 0, reviewer |-> "None"]
EmptyReceipt == [attempt |-> 0, head |-> 0, source |-> "None",
                 outcome |-> "None", job |-> 0, actor |-> "None"]
EmptyAttempt == [id |-> 0, members |-> {}, base |-> 0, head |-> 0,
                 probe |-> FALSE, checks |-> [p \in Platforms |-> EmptyReceipt]]
EmptyMerge == [actor |-> "None", pr |-> 0, base |-> 0, head |-> 0, tree |-> 0]

VARIABLES revision, writtenAgainst, base, candidates, active, usedJobs, mode, pinnedMode, lastMerge
vars == <<revision, writtenAgainst, base, candidates, active, usedJobs, mode, pinnedMode, lastMerge>>

Init ==
  /\ revision = 0 /\ writtenAgainst = 0 /\ base = 1
  /\ candidates = [p \in PRs |-> EmptyCandidate]
  /\ active = EmptyAttempt /\ usedJobs = {}
  /\ mode \in Modes /\ pinnedMode = mode
  /\ lastMerge = EmptyMerge

Ready(p) == candidates[p].status = "Accepted" /\ candidates[p].base = base
AllPassed == \A p \in Platforms : active.checks[p].outcome = "Passed"
MergeReady == active.id # 0 /\ Cardinality(active.members) = 1 /\ ~active.probe /\ AllPassed
Permit == (MergeReady \/ (Fault = "BatchPermit" /\ active.id # 0 /\ ~active.probe /\ AllPassed))
          /\ (mode = "Live" \/ Fault = "SimulationPermit")

Submit(p, actor) ==
  /\ actor = "Coordinator"
  /\ p \notin active.members /\ candidates[p].status # "Merged"
  /\ candidates[p].gen < 2
  /\ candidates' = [candidates EXCEPT ![p] =
       [gen |-> @.gen + 1, base |-> base, status |-> "Pending",
        ticket |-> 0, reviewedHead |-> 0, reviewer |-> "None"]]
  /\ UNCHANGED <<base, active, usedJobs, mode, pinnedMode, lastMerge>>

Assign(p, actor, reviewer) ==
  /\ actor = "Coordinator"
  /\ (reviewer # Author(p) \/ Fault = "SelfReview")
  /\ candidates[p].status = "Pending" /\ candidates[p].base = base
  /\ candidates' = [candidates EXCEPT ![p].status = "Assigned",
                        ![p].ticket = revision + 1, ![p].reviewer = reviewer]
  /\ UNCHANGED <<base, active, usedJobs, mode, pinnedMode, lastMerge>>

Review(p, actor, ticket, result) ==
  /\ candidates[p].status = "Assigned" /\ candidates[p].base = base
  /\ actor = candidates[p].reviewer /\ ticket = candidates[p].ticket
  /\ candidates' = [candidates EXCEPT ![p].status = result,
                        ![p].reviewedHead = Head(p, candidates[p].gen)]
  /\ UNCHANGED <<base, active, usedJobs, mode, pinnedMode, lastMerge>>

Start(members, probe, actor) ==
  /\ actor = "Coordinator"
  /\ active.id = 0 /\ members # {}
  /\ \A p \in members : Ready(p)
  /\ active' = [id |-> revision + 1, members |-> members, base |-> base,
        head |-> IF Cardinality(members) = 1
                 THEN LET p == CHOOSE p \in members : TRUE
                      IN Head(p, candidates[p].gen)
                 ELSE 1000 + revision,
        probe |-> probe, checks |-> EmptyAttempt.checks]
  /\ UNCHANGED <<base, candidates, usedJobs, mode, pinnedMode, lastMerge>>

Report(platform, id, head, source, outcome, job, actor) ==
  /\ (actor = "Observer" \/ Fault = "UnauthorizedCheck")
  /\ active.id # 0 /\ active.checks[platform] = EmptyReceipt
  /\ ((id = active.id /\ head = active.head) \/ Fault = "StaleReceipt")
  /\ source = mode
  /\ (mode = "Simulation" \/ job \notin usedJobs)
  /\ active' = [active EXCEPT !.checks[platform] =
        [attempt |-> id, head |-> head, source |-> source, outcome |-> outcome, job |-> job, actor |-> actor]]
  /\ usedJobs' = IF mode = "Live" THEN usedJobs \cup {job} ELSE usedJobs
  /\ UNCHANGED <<base, candidates, mode, pinnedMode, lastMerge>>

Revoke(actor) ==
  /\ actor \in {"Coordinator", "Observer"}
  /\ active.id # 0 /\ active' = EmptyAttempt
  /\ UNCHANGED <<base, candidates, usedJobs, mode, pinnedMode, lastMerge>>

Withdraw(p, actor) ==
  /\ actor = "Coordinator"
  /\ candidates[p].gen # 0
  /\ candidates[p].status \notin {"Merged", "Withdrawn", "Rejected"}
  /\ candidates' = [candidates EXCEPT ![p].status = "Withdrawn"]
  /\ active' = IF p \in active.members /\ Fault # "KeepWithdrawn" THEN EmptyAttempt ELSE active
  /\ UNCHANGED <<base, usedJobs, mode, pinnedMode, lastMerge>>

Advance(actor) ==
  /\ actor = "Coordinator"
  /\ base = 1 /\ base' = 2
  /\ active' = IF Fault = "KeepActive" THEN active ELSE EmptyAttempt
  /\ UNCHANGED <<candidates, usedJobs, mode, pinnedMode, lastMerge>>

ObserveMerge(actor) ==
  /\ MergeReady /\ base = 1 /\ (actor = "Coordinator" \/ Fault = "UnauthorizedMerge")
  /\ LET p == CHOOSE p \in active.members : TRUE
     IN /\ candidates' = [candidates EXCEPT ![p].status = "Merged"]
        /\ lastMerge' = [actor |-> actor, pr |-> p, base |-> active.base,
                          head |-> active.head, tree |-> Tree(p, candidates[p].gen)]
  /\ base' = 2 /\ active' = EmptyAttempt
  /\ UNCHANGED <<usedJobs, mode, pinnedMode>>

Replay(requestedMode) ==
  /\ (requestedMode = pinnedMode \/ Fault = "UnpinnedReplay") /\ mode' = requestedMode
  /\ UNCHANGED <<base, candidates, active, usedJobs, pinnedMode, lastMerge>>

Next ==
  /\ revision < MaxRevision /\ revision' = revision + 1
  /\ \E expected \in {revision, 0} :
       /\ expected = revision \/ Fault = "StaleWriter"
       /\ writtenAgainst' = expected
  /\ ( \/ \E p \in PRs, actor \in {"Coordinator", "Reviewer"} :
             Submit(p, actor) \/ Withdraw(p, actor) \/
             (\E reviewer \in {"Reviewer", Author(p)} : Assign(p, actor, reviewer))
       \/ \E p \in PRs : \E actor \in {"Reviewer", Builder(p), Author(p)}, result \in {"Accepted", "Rejected"},
             ticket \in {candidates[p].ticket, candidates[p].ticket - 1} :
             Review(p, actor, ticket, result)
       \/ \E members \in SUBSET PRs, probe \in BOOLEAN, actor \in {"Coordinator", "Reviewer"} :
             Start(members, probe, actor)
       \/ \E platform \in Platforms,
             id \in (IF Fault = "StaleReceipt" THEN {active.id, active.id - 1} ELSE {active.id}),
             head \in (IF Fault = "StaleReceipt" THEN {active.head, active.head + 1} ELSE {active.head}),
             outcome \in Outcomes, actor \in {"Observer", "Reviewer"} :
             Report(platform, id, head, mode, outcome, revision + 1, actor)
       \/ \E actor \in {"Coordinator", "Observer", "Reviewer"} : Revoke(actor)
       \/ \E actor \in {"Coordinator", "Reviewer"} : Advance(actor)
       \/ \E actor \in {"Coordinator", "Reviewer"} : ObserveMerge(actor)
       \/ Replay(IF mode = "Live" THEN "Simulation" ELSE "Live"))

Spec == Init /\ [][Next]_vars

ActiveCurrent ==
  active.id = 0 \/
    (active.base = base /\ active.members # {} /\
     \A p \in active.members : Ready(p) /\
       candidates[p].reviewedHead = Head(p, candidates[p].gen) /\
       candidates[p].reviewer # Builder(p) /\ candidates[p].reviewer # Author(p) /\
       (Cardinality(active.members) # 1 \/ active.head = Head(p, candidates[p].gen)))

ExactReceipts ==
  \A p \in Platforms : LET r == active.checks[p]
    IN r = EmptyReceipt \/ (r.attempt = active.id /\ r.head = active.head /\
        r.source = mode /\ r.actor = "Observer" /\ (mode # "Live" \/ r.job \in usedJobs))

PermitSafe == Permit => mode = "Live" /\ ActiveCurrent /\ ExactReceipts /\ MergeReady

AuthorizedMerge ==
  lastMerge.pr = 0 \/ (lastMerge.actor = "Coordinator" /\ lastMerge.base = 1 /\
    lastMerge.head = Head(lastMerge.pr, candidates[lastMerge.pr].gen) /\
    lastMerge.tree = Tree(lastMerge.pr, candidates[lastMerge.pr].gen))

PinnedMode == mode = pinnedMode
FreshWrite == revision = 0 \/ writtenAgainst + 1 = revision
====
