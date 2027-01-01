----------------------- MODULE SessionArchive -----------------------
EXTENDS Naturals
CONSTANTS SkipVerify, IgnoreRevision, LoseActive
VARIABLES live, file, archived, revision, worker, expected, bad, stale
vars == <<live, file, archived, revision, worker, expected, bad, stale>>

Init == /\ live = "running" /\ file = "absent" /\ archived = FALSE
        /\ revision = 0 /\ worker = "none" /\ expected = 0
        /\ bad = FALSE /\ stale = FALSE
Finish == /\ live = "running" /\ live' = "idle"
          /\ UNCHANGED <<file, archived, revision, worker, expected, bad, stale>>
Close == /\ (live = "idle" \/ (LoseActive /\ live = "running"))
         /\ live' = "closed" /\ file' = "plain" /\ archived' = TRUE /\ revision' = 1
         /\ bad' = (live = "running")
         /\ UNCHANGED <<worker, expected, stale>>
Compress == /\ file = "plain" /\ archived /\ worker = "none"
            /\ worker' \in {"verified", "invalid"} /\ expected' = revision
            /\ UNCHANGED <<live, file, archived, revision, bad, stale>>
Publish == /\ worker # "none" /\ revision < 5
           /\ (worker = "verified" \/ SkipVerify)
           /\ (expected = revision \/ IgnoreRevision)
           /\ file' = "gzip" /\ revision' = revision + 1 /\ worker' = "none"
           /\ bad' = (bad \/ (worker # "verified")) /\ stale' = (expected # revision)
           /\ UNCHANGED <<live, archived, expected>>
Move == /\ file # "absent" /\ ~bad /\ revision < 5
        /\ archived' = ~archived /\ revision' = revision + 1
        /\ UNCHANGED <<live, file, worker, expected, bad, stale>>
Discard == /\ worker # "none" /\ worker' = "none"
           /\ UNCHANGED <<live, file, archived, revision, expected, bad, stale>>
Next == Finish \/ Close \/ Compress \/ Publish \/ Move \/ Discard
Spec == Init /\ [][Next]_vars
Lossless == ~bad /\ ((live = "closed") = (file # "absent"))
Fresh == ~stale
=====================================================================
