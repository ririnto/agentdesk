---- MODULE AtomicRecovery ----
EXTENDS Naturals

CONSTANT Fault
Targets == {1, 2}
Empty == [target |-> 0, outcome |-> "None"]
Receipts == {[target |-> target, outcome |-> outcome]
             : target \in Targets, outcome \in {"Accepted", "Rejected"}}

VARIABLES current, providerTarget, intent, journalIntent, durable, armed, calls, authority, remote, recorded, authorized
vars == <<current, providerTarget, intent, journalIntent, durable, armed, calls, authority, remote, recorded, authorized>>

Init == /\ current = 1 /\ providerTarget = 1 /\ intent = 0 /\ journalIntent = 0 /\ durable = FALSE /\ armed = FALSE /\ calls = 0
        /\ authority = TRUE /\ remote = Empty /\ recorded = Empty /\ authorized = FALSE

Pending == intent # 0 /\ recorded = Empty

Prepare == /\ intent = 0 /\ authority
           /\ intent' = current /\ journalIntent' = current /\ durable' = FALSE /\ armed' = TRUE
           /\ UNCHANGED <<current, providerTarget, calls, authority, remote, recorded, authorized>>

Barrier == /\ Pending /\ armed /\ ~durable
           /\ durable' = TRUE
           /\ UNCHANGED <<current, providerTarget, intent, journalIntent, armed, calls, authority, remote, recorded, authorized>>

Dispatch == /\ ((armed /\ intent # 0 /\ (durable \/ Fault = "NoBarrier") /\ calls = 0) \/ (Fault = "Retry" /\ Pending /\ calls = 1))
            /\ calls' = calls + 1 /\ armed' = FALSE
            /\ remote' = IF authority /\ (providerTarget = intent \/ Fault = "WrongEvidence")
                         THEN [target |-> providerTarget, outcome |-> "Accepted"]
                         ELSE [target |-> intent, outcome |-> "Rejected"]
            /\ UNCHANGED <<current, providerTarget, intent, journalIntent, durable, authority, recorded, authorized>>

LoseUnflushed == /\ Pending /\ ~durable /\ calls = 0
                 /\ intent' = 0 /\ journalIntent' = 0 /\ armed' = FALSE
                 /\ UNCHANGED <<current, providerTarget, durable, calls, authority, remote, recorded, authorized>>

Crash == /\ armed' = FALSE
         /\ UNCHANGED <<current, providerTarget, intent, journalIntent, durable, calls, authority, remote, recorded, authorized>>

ChangeAuthority == /\ authority' = ~authority
                   /\ UNCHANGED <<current, providerTarget, intent, journalIntent, durable, armed, calls, remote, recorded, authorized>>

ChangeProvider == /\ providerTarget' = IF providerTarget = 1 THEN 2 ELSE 1
                  /\ UNCHANGED <<current, intent, journalIntent, durable, armed, calls, authority, remote, recorded, authorized>>

ChangeQueue == /\ (~Pending \/ Fault = "Unfrozen")
               /\ current' = IF current = 1 THEN 2 ELSE 1
               /\ UNCHANGED <<providerTarget, intent, journalIntent, durable, armed, calls, authority, remote, recorded, authorized>>

Recover(receipt) == /\ Pending
                    /\ (authority \/ Fault = "Revoked")
                    /\ ((receipt = remote /\ receipt.target = intent) \/ Fault = "WrongReceipt")
                    /\ recorded' = receipt /\ authorized' = authority /\ armed' = FALSE
                    /\ UNCHANGED <<current, providerTarget, intent, journalIntent, durable, calls, authority, remote>>

ForgetIntent == /\ Fault = "ForgottenIntent" /\ intent # 0
                /\ intent' = 0
                /\ UNCHANGED <<current, providerTarget, journalIntent, durable, armed, calls, authority, remote, recorded, authorized>>

Next == ForgetIntent \/ Prepare \/ Barrier \/ LoseUnflushed \/ Dispatch \/ Crash \/ ChangeAuthority \/ ChangeProvider \/ ChangeQueue \/ (\E r \in Receipts : Recover(r))
Spec == Init /\ [][Next]_vars

MarkerMatches == intent = journalIntent
DurableBeforeAcceptance == calls = 0 \/ durable
SingleAcceptance == calls <= 1
FrozenPending == Pending => current = intent
AtomicEvidence == remote.outcome = "Accepted" => remote.target = intent /\ calls > 0
ExactReceipt == recorded # Empty => recorded = remote /\ recorded.target = intent /\ calls > 0
AuthorizedRecord == recorded # Empty => authorized
====
