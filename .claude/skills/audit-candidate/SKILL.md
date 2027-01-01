---
name: audit-candidate
description: Check a candidate during a supervised review window and verify recovery after local journal interruption.
---

Open the selected pull request's **Journal history**. Compare observed evidence
and simulation separately. Record the lane, builder, assigned reviewer and
blocking checks. Agent numbers belong only to their journal.

Use the [procedure](procedure.json) for an approved one-minute watch:

- `watch`: note the current interval. With the operator's permission, choose
  **Every minute** and keep the panel open for a full interval. An unreadable
  journal has no current owners.
- `refresh`: after recovery, choose **Audit local journals** before reporting
  that the candidate and its owners have returned. Compare the blockers again.

Restore the operator's interval. Do not repair a journal, refresh GitHub or
merge anything as part of this check. Local history is not live authority.
