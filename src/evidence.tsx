import { useEffect, useEffectEvent, useId, useRef, useState } from "react";
import type { Copy } from "./copy";
import type { AuditInterval, BasePolicy, DesktopReview, DesktopSubmission, DiffPreview, HeadCheckObservation, QueueHistory, Snapshot, WorktreeActivity } from "./host";

export function WorktreeEvidence({
  root, activeChanges, checkout, pullIdentity, queueHistory, readPullIdentity, clearPullIdentity, linkedCheckouts, submitCandidate, reviewAction, assessCandidate, activity, locale, recentCommits, stagedDiff, stagedPathDiff, commitDiff,
  canReadDiff, readStagedDiff, readStagedPathDiff, readCommitDiff, changed, text, auditHistory, cadence, sessions, openTimeline,
}: {
  root: string;
  sessions: NonNullable<Snapshot["managed_mcp"]>["sessions"];
  openTimeline: (id: string) => void;
  activeChanges: Snapshot["active_changes"];
  checkout: Snapshot["active_checkout"];
  pullIdentity: Snapshot["pull_identity"];
  queueHistory: Snapshot["queue_history"];
  readPullIdentity: (repository: string, number: string) => void;
  clearPullIdentity: () => void;
  linkedCheckouts: string[];
  submitCandidate: (submission: DesktopSubmission) => void;
  reviewAction: (action: DesktopReview) => Promise<Snapshot | undefined>;
  assessCandidate: (revision: number) => void;
  auditHistory: () => void;
  cadence: AuditControls["cadence"];
  activity: WorktreeActivity[];
  locale: string;
  recentCommits: Snapshot["recent_commits"];
  stagedDiff: DiffPreview | null;
  stagedPathDiff: Snapshot["staged_path_diff"];
  commitDiff: Snapshot["commit_diff"];
  canReadDiff: boolean;
  readStagedDiff: () => void;
  readStagedPathDiff: (row: number) => void;
  readCommitDiff: (id: string) => void;
  changed: number;
  text: Copy;
}) {
  return <section className="panel worktree-evidence" aria-label={text.evidence}>
    <div className="evidence-heading">
      <h2>{text.evidence}</h2>
      <a href="#request-draft">{text.editDraft}</a>
    </div>
    {sessions.some(session => session.run) && <nav className="worktree-runs" aria-label={text.managed.bySession}>
      <h3>{text.managed.bySession}</h3>
      {sessions.map(({id, agent, run}) => run && <button key={run.id} type="button" className="worktree"
        disabled={!canReadDiff} onClick={() => openTimeline(run.id)}>
        <strong><bdi>{agent}</bdi> · {id.slice(0,8)}</strong>
        <span className="run-state" data-state={run.state}>{text.managed.states[run.state]}</span>
        {run.calls?.some(call=>call.succeeded === false) && <strong className="relay-failure">{text.managed.relayFailure}</strong>}
        <span>{text.launcherNames[run.provider]} · {text.managed.timeline}
          {run.finished_ms !== null && ` · ${run.finished_ms} ms`}</span>
        {run.finished_ms !== null && run.attached_ms === null && <span>{text.managed.noAttachment}</span>}
      </button>)}
    </nav>}
    <details className="checkout-identity">
      <summary>{text.checkoutIdentity}</summary>
      {activeChanges === null ? <p>{text.checkoutNotChecked}</p>
        : checkout === null ? <p>{text.checkoutUnavailable}</p> : <>
          <dl className="checkout-ids">
            <dt>{text.checkoutCommit}</dt><dd><code>{checkout.commit}</code></dd>
            <dt>{text.checkoutTree}</dt><dd><code>{checkout.tree}</code></dd>
          </dl>
          <p>{text.checkoutScope}</p>
        </>}
    </details>
    <PullIdentity key={root} observation={pullIdentity} history={queueHistory} checkout={checkout} enabled={canReadDiff}
      read={readPullIdentity} clear={clearPullIdentity} linkedCheckouts={linkedCheckouts} submitCandidate={submitCandidate} reviewAction={reviewAction} assessCandidate={assessCandidate} text={text} audit={auditHistory} cadence={cadence} locale={locale} />
    <details className="changed-paths">
      <summary>{text.changedPaths}</summary>
      {activeChanges === null ? <p>{text.readChanges}</p>
        : activeChanges.length === 0 ? <p>{text.noChanges}</p>
        : <ChangedPathList key={root} changes={activeChanges} changed={changed} text={text}
          stagedPathDiff={stagedPathDiff} canReadDiff={canReadDiff} readStagedPathDiff={readStagedPathDiff} />}
    </details>
    <details className="staged-diff">
      <summary>{text.stagedDiff}</summary>
      <button type="button" aria-disabled={!canReadDiff} onClick={() => {
        if (canReadDiff) readStagedDiff();
      }}>{text.readStagedDiff}</button>
      <DiffOutput preview={stagedDiff} label={text.stagedDiff} unavailable={text.stagedDiffUnavailable}
        empty={text.stagedDiffEmpty} truncated={text.diffTruncated} />
    </details>
    <details className="recent-commits">
      <summary>{text.activity}</summary>
      <ActivityTimeline key={root} activity={activity} commits={recentCommits} gitLoaded={activeChanges !== null}
        locale={locale} text={text} commitDiff={commitDiff} canReadDiff={canReadDiff} readCommitDiff={readCommitDiff} />
    </details>
  </section>;
}

type AuditControls = { enabled: boolean; audit: () => void; locale: string; text: Copy;
  cadence: {status?: "pending" | "failed"; interval: AuditInterval; save: (interval: AuditInterval) => void} };

function CandidateHistory({ label, candidate, text }: { label: string; candidate: QueueHistory; text: Copy }) {
  const next = text.queueNext[candidate.state];
  const roles = candidate.roles;
  return <div className="candidate-history">
    <strong>{label}: {text.queueStates[candidate.state]}</strong>
    {roles && <div className="candidate-roles" role="group" aria-label={`${label} · ${text.lanes[roles.lane]}`}>
      <b>{text.lanes[roles.lane]}</b>
      <span>{text.builder} · {text.localAgent(roles.builder)}</span>
      <span>{text.reviewer} · {roles.reviewer === null ? text.unassigned : text.localAgent(roles.reviewer)}</span>
    </div>}
    {candidate.state === "checked" && <>
      <p>{candidate.platforms.map(platform => platform === "MacOs" ? "macOS" : platform).join(" · ")}</p>
      <p>{text.checkedTree}: <code>{candidate.tree}</code></p>
    </>}
    {candidate.state === "withdrawn" && candidate.cause && <p>{text.evidenceLoss[candidate.cause]}</p>}
    {next && <p>{next}</p>}
  </div>;
}

function JournalAudit({ enabled: available, audit, locale, text, history, cadence }: AuditControls & { history: NonNullable<Snapshot["queue_history"]> }) {
  const {interval} = cadence;
  const cadenceId = useId();
  const intervals: readonly AuditInterval[] = ["0", "1", "5", "15"];
  const enabled = available && cadence.status !== "pending";
  const [due, setDue] = useState<AuditInterval>();
  const run = useEffectEvent(audit);
  useEffect(() => {
    if (interval === "0") return;
    const timer = window.setInterval(() => setDue(interval), Number(interval) * 60_000);
    return () => window.clearInterval(timer);
  }, [interval]);
  useEffect(() => {
    if (!due || !enabled) return;
    setDue(undefined);
    if (due === interval) run();
  }, [due, enabled, interval]);
  const checked = history.checked_at === null ? null : new Date(history.checked_at * 1000);
  const pending = cadence.status === "pending" || due === interval;
  const failed = !pending && cadence.status === "failed";
  return <div className="journal-audit">
    <strong role="status">{pending ? text.auditPending
      : !failed && history.change && text.auditChanges[history.change]}</strong>
    {failed && <strong role="alert">{text.auditFailed}</strong>}
    <div className="candidate-pair">
      <CandidateHistory label={text.queueObserved} candidate={history.observed} text={text} />
      <CandidateHistory label={text.queueSimulation} candidate={history.simulation} text={text} />
    </div>
    <p>{text.historyNote}</p>
    <fieldset className="audit-cadence">
      <legend>{text.auditInterval}</legend>
      <div className="audit-choices">
        {intervals.map(value => <label key={value} htmlFor={`${cadenceId}-${value}`}>
          <input type="radio" id={`${cadenceId}-${value}`} name={cadenceId} value={value} checked={interval === value}
            aria-disabled={!enabled} onClick={event => { if (!enabled) event.preventDefault(); }}
            onChange={() => { if (enabled) cadence.save(value); }} />
          {text.auditIntervals[value]}
        </label>)}
      </div>
    </fieldset>
    <div className="actions">
      <button type="button" aria-disabled={!enabled} onClick={() => { if (enabled) audit(); }}>{text.auditNow}</button>
      {checked && <span>{text.auditLast} <time dateTime={checked.toISOString()}>{checked.toLocaleTimeString(locale)}</time></span>}
    </div>
    <p>{text.auditScope}</p>
  </div>;
}

type Check = Extract<HeadCheckObservation, {state:"reported"}>["checks"][number];
type Workflow = Extract<BasePolicy, {state:"reported"}>["workflows"][number];

function workflowsByIdentity(workflows: Workflow[]) {
  return new Map(workflows.map(workflow => [
    JSON.stringify([workflow.repository_id, workflow.path, workflow.ref, workflow.sha]), workflow,
  ]));
}

function CheckResult({check, text}: {check: Check; text: Copy}) {
  return <>
    <span>{check.app_id === null ? text.headCheckUnknownApp : `${text.headCheckApp}: ${check.app_id}`}</span>
    <span>{text.headCheckStatus[check.status]}{check.conclusion && ` · ${text.headCheckConclusion[check.conclusion]}`}</span>
  </>;
}

function IntegrationStatus({ pull, history, open, policy, workflowPolicy, jobs, ...controls }: AuditControls & {
  pull: Extract<NonNullable<Snapshot["pull_identity"]>, { state: "ready" }>;
  history: Snapshot["queue_history"];
  open: boolean;
  policy: () => void;
  workflowPolicy: (identity: string) => void;
  jobs: () => void;
}) {
  const {text} = controls;
  const [expanded, setExpanded] = useState(false);
  const journal = useRef<HTMLDetailsElement>(null);
  const readinessRegion = useRef<HTMLElement>(null);
  const readiness = pull.readiness;
  const ready = pull.open && readiness.state === "reported" && !readiness.draft
    && readiness.approval === "approved" && readiness.merge === "clean";
  const readinessLabel = ready ? text.readinessReady : readiness.state === "reported" ? text.readinessBlocked : text.readinessUnavailable;
  const checks = pull.checks.state === "reported" && !pull.checks.partial ? pull.checks.checks : null;
  const gaps = [];
  if (checks && pull.rules.state === "reported") {
    for (const required of pull.rules.checks) {
      const matches = checks.filter(check => check.name === required.context);
      const [report] = matches;
      let issue, action;
      if (!report) [issue, action] = [text.missingCheck, text.missingAction];
      else if (matches.length > 1) [issue, action] = [text.ambiguousCheck, text.ambiguousAction];
      else if (required.app_id && report.app_id !== required.app_id) [issue, action] = [text.wrongReporter, text.reporterAction];
      else if (report.status !== "completed" || report.conclusion !== "success") {
        issue = report.status === "completed" && report.conclusion ? text.headCheckConclusion[report.conclusion] : text.headCheckStatus[report.status];
        action = text.jobAction;
      } else continue;
      const label = `${issue}: ${required.context}`;
      gaps.push(<details key={required.context} className="check-blocker">
        <summary dir="auto">{label}</summary>
        <section aria-label={label}>
          <p><strong>{text.ciObserver}</strong> · {action}</p>
          {required.app_id && <p>{text.rulesApp}: {required.app_id}</p>}
          {matches.length > 0 && <ul className="head-checks">{matches.map(check => <li key={check.id}>
            <code>#{check.id}</code>
            <CheckResult check={check} text={text} />
          </li>)}</ul>}
        </section>
      </details>);
    }
  }
  if (pull.rules.state === "reported") {
    const workflows = workflowsByIdentity(pull.rules.workflows);
    for (const [identity, workflow] of workflows) {
      const sharedRef = [...workflows.values()].some(other => other !== workflow &&
        other.repository_id === workflow.repository_id && other.path === workflow.path && other.ref === workflow.ref);
      const label = [`${text.workflowUnverified}: ${workflow.path}`,
        `${text.workflowRepo}: ${workflow.repository_id}`, workflow.ref, sharedRef && workflow.sha].filter(Boolean).join(" · ");
      gaps.push(<details key={`workflow:${identity}`} className="check-blocker">
        <summary dir="auto">{label}</summary>
        <section aria-label={label}>
          <p><strong>{text.ciObserver}</strong> · <span>{text.workflowAction}</span></p>
          <button type="button" onClick={() => workflowPolicy(identity)}>{text.policyStage}</button>
        </section>
      </details>);
    }
  }
  const skipped = checks?.filter(check => check.conclusion === "skipped").map(check => check.name) ?? [];
  return <section className="queue-evidence" aria-label={text.integrationBlocked}>
    <h3>{text.integrationBlocked}</h3>
    <nav className="evidence-path" aria-label={text.evidencePath}>
      <button type="button" onClick={policy}>{text.policyStage}
        <strong>{pull.rules.state === "reported" ? text.requiredApprovals + ": " + pull.rules.approvals : text.blockPolicy}</strong>
      </button>
      <button type="button" onClick={jobs}>{text.jobsStage}
        <strong>{checks ? text.reportedSuccess(checks.filter(check => check.conclusion === "success").length,checks.length) : text.blockChecks}</strong>
      </button>
      <button type="button" onClick={() => readinessRegion.current?.focus()}>{text.readinessStage}
        <strong>{readinessLabel}</strong>
      </button>
      {history && <button type="button" onClick={() => {
        if (!journal.current) return;
        journal.current.open = true;
        journal.current.querySelector("summary")?.focus();
      }}>{text.reviewStage}<strong>{text.queueStates[history.observed.state]}</strong></button>}
    </nav>
    <section ref={readinessRegion} tabIndex={-1} aria-label={text.readinessStage}>
      <h4>{readinessLabel}</h4>
      {!pull.open && <p>{text.pullClosed}</p>}
      {readiness.state === "unavailable" ? <p>{text.readinessUnavailableAction}</p> : <>
        {readiness.draft && <p><strong>{text.readinessDraft}</strong> · {text.readinessDraftAction}</p>}
        <p>{text.readinessApprovalLabel}: <strong>{text.readinessApproval[readiness.approval]}</strong>
          {readiness.approval !== "approved" && <> · {text.readinessApprovalAction}</>}</p>
        <p>{text.readinessMergeLabel}: <strong>{text.readinessMerge[readiness.merge]}</strong>
          {readiness.merge !== "clean" && <> · {text.readinessMergeAction}</>}</p>
        {ready && <p>{text.readinessVerified}</p>}
      </>}
    </section>
    {pull.rules.state !== "reported" && <p>{text.blockPolicy}</p>}
    {!checks && <p>{text.blockChecks}</p>}
    {gaps}
    {skipped.length > 0 && <p>{text.headCheckConclusion.skipped}: <bdi>{skipped.join(", ")}</bdi></p>}
    <p>{text.noAtomicMerge}</p>
    {history && <details ref={journal} onToggle={event => setExpanded(event.currentTarget.open)}>
      <summary>{text.queueHistory}</summary>
      {open && expanded && <JournalAudit {...controls} history={history} />}
    </details>}
  </section>;
}

function CandidateSubmission({ revision, worktrees, enabled, text, submit }: {
  revision: number;
  worktrees: string[];
  enabled: boolean;
  text: Copy["queueSubmission"];
  submit: (submission: DesktopSubmission) => void;
}) {
  const [checkout, setCheckout] = useState("");
  const [observer, setObserver] = useState("");
  const [builder, setBuilder] = useState("");
  const [lane, setLane] = useState<DesktopSubmission["lane"]>("Feature");
  const [risk, setRisk] = useState<DesktopSubmission["risk"]>("Routine");
  return <details className="candidate-submission">
    <summary>{text.heading}</summary>
    <p>{text.note}</p>
    <p role="status">{text.revision}: {revision}</p>
    {worktrees.length === 0 ? <p>{text.noCheckout}</p> :
      <form className="pull-identity-form" aria-label={text.heading} onSubmit={event => {
        event.preventDefault();
        if (enabled) submit({ revision, checkout, checks_observer: observer, builder, lane, risk });
      }}>
        <label>{text.checkout}<select name="checkout" required value={worktrees.includes(checkout) ? checkout : ""}
          disabled={!enabled} onChange={event => setCheckout(event.currentTarget.value)}>
          <option value="" disabled>{text.choose}</option>
          {worktrees.map(path => <option key={path} value={path} title={path}>
            {path.split(/[\\/]/).filter(Boolean).slice(-2).reverse().join(" · ")}
          </option>)}
        </select></label>
        {worktrees.includes(checkout) && <small className="candidate-checkout-path" dir="auto">{checkout}</small>}
        <label>{text.observer}<input name="checks_observer" required inputMode="numeric" pattern="[1-9][0-9]*" maxLength={20}
          autoComplete="off" readOnly={!enabled} value={observer} onChange={event => setObserver(event.currentTarget.value)} /></label>
        <label>{text.builder}<input name="builder" required inputMode="numeric" pattern="[1-9][0-9]*" maxLength={20}
          autoComplete="off" readOnly={!enabled} value={builder} onChange={event => setBuilder(event.currentTarget.value)} /></label>
        <label>{text.lane}<select name="lane" value={lane} disabled={!enabled}
          onChange={event => setLane(event.currentTarget.value === "Performance" ? "Performance" : "Feature")}>
          <option value="Feature">{text.feature}</option><option value="Performance">{text.performance}</option>
        </select></label>
        <label>{text.risk}<select name="risk" value={risk} disabled={!enabled}
          onChange={event => setRisk(event.currentTarget.value === "CriticalCore" ? "CriticalCore" : "Routine")}>
          <option value="Routine">{text.routine}</option><option value="CriticalCore">{text.critical}</option>
        </select></label>
        <button type="submit" className="primary" aria-disabled={!enabled}>{text.submit}</button>
      </form>}
  </details>;
}

function ReviewControls({assigned, revision, action, enabled, text}: {
  assigned: boolean; revision: number; action: (value: DesktopReview) => Promise<Snapshot | undefined>;
  enabled: boolean; text: Copy["queueReview"];
}) {
  const [receipt, setReceipt] = useState("");
  const [invalid, setInvalid] = useState(false);
  async function download() {
    if (!enabled) return;
    const current = await action({kind:"export", revision});
    const packet = current?.review_packet;
    if (!packet || current.queue_history?.observed.state !== "in_review" ||
      current.queue_history.observed_revision !== revision) return;
    const url = URL.createObjectURL(new Blob([JSON.stringify(packet)], {type:"application/json"}));
    const link = document.createElement("a");
    link.href = url;
    link.download = "agentdesk-review-packet.json";
    link.click();
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
  }
  return <details className="queue-review">
    <summary>{text.heading}</summary>
    <p>{text.scope}</p>
    {!assigned ? <button type="button" disabled={!enabled} onClick={() => void action({kind:"assign", revision})}>{text.assign}</button> : <>
      <button type="button" disabled={!enabled} onClick={() => void download()}>{text.download}</button>
      <p>{text.packet}</p>
      <form className="pull-identity-form" onSubmit={event => {
        event.preventDefault();
        if (!enabled) return;
        try {
          const value: unknown = JSON.parse(receipt);
          if (!value || typeof value !== "object" || Array.isArray(value) || Object.keys(value).length !== 3 ||
            !("ticket" in value) || typeof value.ticket !== "string" || !("result" in value) ||
            (value.result !== "Accept" && value.result !== "RequestChanges") ||
            !("signature" in value) || typeof value.signature !== "string") {
            setInvalid(true);
            return;
          }
          setInvalid(false);
          void action({kind:"import", revision, ticket:value.ticket, result:value.result, signature:value.signature});
        } catch { setInvalid(true); }
      }}>
        <label>{text.receipt}<textarea required maxLength={40000} readOnly={!enabled} value={receipt}
          onChange={event => { setReceipt(event.currentTarget.value); setInvalid(false); }} /></label>
        {invalid && <p role="alert">{text.invalid}</p>}
        <button type="submit" className="primary" disabled={!enabled}>{text.import}</button>
      </form>
    </>}
  </details>;
}

function PullIdentity({ observation, history, checkout, enabled, read, clear, linkedCheckouts, submitCandidate, reviewAction, assessCandidate, text, audit, cadence, locale }: AuditControls & {
  observation: Snapshot["pull_identity"];
  history: Snapshot["queue_history"];
  checkout: Snapshot["active_checkout"];
  read: (repository: string, number: string) => void;
  clear: () => void;
  linkedCheckouts: string[];
  submitCandidate: (submission: DesktopSubmission) => void;
  reviewAction: (action: DesktopReview) => Promise<Snapshot | undefined>;
  assessCandidate: (revision: number) => void;
}) {
  const [open,setOpen] = useState(false);
  const policy = useRef<HTMLElement>(null);
  const workflowRows = useRef(new Map<string, HTMLLIElement>());
  const jobs = useRef<HTMLElement>(null);
  const numberField = useRef<HTMLInputElement>(null);
  const pullStatus = useRef<HTMLParagraphElement>(null);
  const submitted = useRef(false);
  const [repository, setRepository] = useState("");
  const [number, setNumber] = useState("");
  useEffect(() => {
    if (!submitted.current || !enabled) return;
    submitted.current = false;
    if (observation === null) numberField.current?.focus();
    else if (history?.observed.state === "awaiting_review") pullStatus.current?.focus();
  }, [enabled, observation, history]);
  return <details className="pull-identity" onToggle={event => setOpen(event.currentTarget.open)}>
    <summary>{text.pullIdentity}</summary>
    <p>{text.pullScope}</p>
    <form className="pull-identity-form" onSubmit={event => {
      event.preventDefault();
      if (enabled) read(repository.trim(), number.trim());
    }}>
      <label>{text.pullRepository}<input required value={repository} maxLength={201} readOnly={!enabled}
        spellCheck={false} autoComplete="off" onChange={event => setRepository(event.currentTarget.value)} /></label>
      <label>{text.pullNumber}<input ref={numberField} required inputMode="numeric" pattern="[0-9]+" value={number}
        maxLength={20} readOnly={!enabled} onChange={event => setNumber(event.currentTarget.value)} /></label>
      <div className="actions">
        <button type="submit" className="primary" aria-disabled={!enabled}>{text.pullRead}</button>
        {observation && <button type="button" aria-disabled={!enabled} onClick={event => {
          if (!enabled) return;
          if (event.currentTarget === document.activeElement) numberField.current?.focus();
          clear();
        }}>{text.pullClear}</button>}
      </div>
    </form>
    {observation?.state === "unavailable" && <p role="alert">{text.pullProblems[observation.problem]}</p>}
    {observation?.state === "ready" && <div>
      <p ref={pullStatus} tabIndex={-1} role="status"><strong><bdi>{observation.repository} #{observation.number}</bdi></strong> · {observation.open ? text.pullOpen : text.pullClosed}
        {history?.observed.state === "awaiting_review" && <> · {text.queueStates.awaiting_review} · {text.queueSubmission.revision}: {history.observed_revision}</>}</p>
      <IntegrationStatus key={`${observation.repository}:${observation.number}:${observation.head}:${observation.base}`}
        pull={observation} history={history} text={text} open={open} enabled={enabled} audit={audit} cadence={cadence} locale={locale}
        policy={() => policy.current?.focus()} workflowPolicy={identity => workflowRows.current.get(identity)?.focus()}
        jobs={() => jobs.current?.focus()} />
      {observation.open && history?.observed.state === "none" && history.observed_revision !== null &&
        <CandidateSubmission key={`submission:${observation.repository}:${observation.number}:${observation.head}:${observation.base}`}
          revision={history.observed_revision} worktrees={linkedCheckouts} enabled={enabled} text={text.queueSubmission} submit={submission => {
            submitted.current = true;
            submitCandidate(submission);
          }} />}
      {observation.open && history?.observed_revision != null && (history.observed.state === "awaiting_review" || history.observed.state === "in_review") &&
        <ReviewControls key={`review:${observation.repository}:${observation.number}:${observation.head}:${observation.base}`}
          assigned={history.observed.state === "in_review"} revision={history.observed_revision}
          action={reviewAction} enabled={enabled} text={text.queueReview} />}
      {history?.assessment_available && history.observed_revision != null &&
        <details className="queue-assessment" key={`assessment:${observation.repository}:${observation.number}:${observation.head}:${observation.base}`}>
          <summary>{text.queueAssessment.heading}</summary>
          <p>{text.queueAssessment.scope}</p>
          {history.observed.state === "checked" && <p role="status">{text.queueAssessment.blocked}</p>}
          <button type="button" disabled={!enabled} onClick={() => { if (history.observed_revision !== null) assessCandidate(history.observed_revision); }}>
            {history.observed.state === "reviewed" ? text.queueAssessment.assess : text.queueAssessment.recheck}
          </button>
        </details>}
      <dl className="checkout-ids">
        <dt>{text.pullAccount}</dt><dd><bdi>{observation.account}</bdi></dd>
        <dt>{text.pullHead}</dt><dd><code>{observation.head}</code></dd>
        <dt>{text.pullBase}</dt><dd><code>{observation.base}</code></dd>
        <dt>{text.pullTree}</dt><dd><code>{observation.head_tree}</code></dd>
      </dl>
      <p>{!checkout ? text.pullNoCheckout : checkout.commit === observation.head && checkout.tree === observation.head_tree ? text.pullMatch : text.pullMismatch}</p>
      <section ref={policy} tabIndex={-1} aria-label={text.rulesHeading}>
        <h3>{text.rulesHeading} · <bdi>{observation.base_branch}</bdi></h3>
        {observation.rules.state !== "reported" ? <p>{observation.rules.state === "incomplete" ? text.rulesIncomplete : text.rulesUnavailable}</p>
          : <>
          <p>{text.requiredApprovals}: {observation.rules.approvals}</p>
          <ul className="head-checks">
            {observation.rules.code_owners && <li>{text.codeOwners}</li>}
            {observation.rules.last_push && <li>{text.lastPush}</li>}
            {observation.rules.dismiss_stale && <li>{text.dismissStale}</li>}
            {observation.rules.resolve_threads && <li>{text.resolveThreads}</li>}
            {[...workflowsByIdentity(observation.rules.workflows)].map(([identity, workflow]) => <li key={identity} tabIndex={-1}
              ref={element => { if (element) workflowRows.current.set(identity, element); else workflowRows.current.delete(identity); }}>
              <strong><bdi>{workflow.path}</bdi></strong>
              <span>{text.workflowRepo}: {workflow.repository_id}</span>
              {workflow.ref && <bdi>{workflow.ref}</bdi>}
              {workflow.sha && <code>{workflow.sha}</code>}
            </li>)}
            {observation.rules.checks.map(check => <li key={`${check.context}:${check.app_id}:${check.strict}`}>
              <strong><bdi>{check.context}</bdi></strong>
              {check.app_id && <span>{text.rulesApp}: {check.app_id}</span>}
              {check.strict && <span>{text.rulesStrict}</span>}
            </li>)}
          </ul>
          {!observation.rules.workflows.length && !observation.rules.checks.length && <p>{text.rulesEmpty}</p>}
          </>}
      </section>
      <section ref={jobs} tabIndex={-1} aria-label={text.headChecks}>
        <h3>{text.headChecks}</h3>
        {observation.checks.state === "unavailable" ? <p>{text.headChecksUnavailable}</p>
          : <>
            {observation.checks.partial && <p>{text.headChecksPartial}</p>}
            {observation.checks.checks.length === 0 ? <p>{text.headChecksEmpty}</p> : <ul className="head-checks">
              {observation.checks.checks.map(check => <li key={check.id}>
                <strong><bdi>{check.name}</bdi></strong>
                <CheckResult check={check} text={text} />
              </li>)}
            </ul>}
          </>}
      </section>
    </div>}
  </details>;
}

type ActivitySource = keyof Copy["activitySources"];
type TimelineEntry = {timestamp: number; title: string} & (
  | { source: "workspace"; index: number }
  | { source: "git"; id: string }
);

function ActivityTimeline({ activity, commits, gitLoaded, locale, text, commitDiff, canReadDiff, readCommitDiff }: {
  activity: WorktreeActivity[];
  commits: Snapshot["recent_commits"];
  gitLoaded: boolean;
  locale: string;
  text: Copy;
  commitDiff: Snapshot["commit_diff"];
  canReadDiff: boolean;
  readCommitDiff: (id: string) => void;
}) {
  const [filter, setFilter] = useState<ActivitySource>("all");
  const [search, setSearch] = useState("");
  const query = search.trim().toLowerCase();
  const showGit = filter !== "workspace";
  const showWorkspace = filter !== "git";
  const entries: TimelineEntry[] = [];
  if (showWorkspace) {
    for (let index = activity.length - 1; index >= 0; index--) {
      const event = activity[index];
      entries.push({ source: "workspace", index, timestamp: event.at * 1000, title: text.activityKinds[event.kind] });
    }
  }
  if (showGit) {
    for (const commit of commits ?? []) {
      entries.push({ source: "git", id: commit.id, timestamp: Date.parse(commit.committed_at), title: commit.subject || text.emptySubject });
    }
  }
  const day = new Intl.DateTimeFormat(locale, { dateStyle: "long" });
  const time = new Intl.DateTimeFormat(locale, { timeStyle: "medium", hourCycle: "h23" });
  const groups = new Map<string, TimelineEntry[]>();
  entries.sort((left, right) =>
    (Number.isFinite(right.timestamp) ? right.timestamp : -Infinity) -
    (Number.isFinite(left.timestamp) ? left.timestamp : -Infinity));
  for (const entry of entries) {
    if (query && !entry.title.toLowerCase().includes(query)
        && (entry.source !== "git" || !entry.id.includes(query))) continue;
    const date = new Date(entry.timestamp);
    const label = Number.isFinite(date.getTime()) ? day.format(date) : text.unknownActivityDate;
    const group = groups.get(label);
    if (group) group.push(entry);
    else groups.set(label, [entry]);
  }

  return <>
    <div className="activity-filters" role="group" aria-label={text.activityFilter}>
      {(["all", "git", "workspace"] as const).map(source =>
        <button type="button" key={source} aria-pressed={filter === source}
          onClick={() => setFilter(source)}>{text.activitySources[source]}</button>)}
    </div>
    <label className="change-filter">{text.activitySearch}
      <input type="search" autoComplete="off" spellCheck={false} value={search}
        onChange={event => setSearch(event.currentTarget.value)}
        onKeyDown={event => { if (event.key === "Escape" && !event.nativeEvent.isComposing) setSearch(""); }} />
    </label>
    {query && entries.length > 0 && !groups.size && <p role="status">{text.noActivityMatches}</p>}
    {showGit && (gitLoaded
      ? commits === null ? <p>{text.commitsUnavailable}</p> : commits.length === 0 && <p>{text.noCommits}</p>
      : <p>{text.readCommits}</p>)}
    {filter === "workspace" && activity.length === 0 && <p>{text.noWorkspaceActivity}</p>}
    {[...groups].map(([label, items]) => <section className="activity-day" key={label}>
      <h3>{label}</h3>
      <ol role="list">
        {items.map(entry => {
          const date = new Date(entry.timestamp);
          const timestamp = Number.isFinite(date.getTime())
            ? <time dateTime={date.toISOString()}>{time.format(date)}</time>
            : null;
          return <li key={entry.source === "git" ? entry.id : entry.index} data-activity={entry.source}>
            {timestamp}
            <div className="commit-details">
              <bdi>{entry.title}</bdi>
              <span>{text.activitySources[entry.source]}
                {entry.source === "git" && <> · <code>{entry.id}</code></>}</span>
            </div>
            {entry.source === "git" && <>
              <button type="button" aria-disabled={!canReadDiff} aria-pressed={commitDiff?.id === entry.id}
                aria-label={`${text.readCommitDiff} ${entry.id}`} onClick={() => {
                  if (canReadDiff) readCommitDiff(entry.id);
                }}>{text.readCommitDiff}</button>
              {commitDiff?.id === entry.id && <div className="row-patch">
                <DiffOutput preview={commitDiff.patch} label={`${text.commitDiff} ${entry.id}`}
                  unavailable={text.commitDiffUnavailable} empty={text.commitDiffEmpty} truncated={text.diffTruncated} />
              </div>}
            </>}
          </li>;
        })}
      </ol>
    </section>)}
  </>;
}

function DiffOutput({ preview, label, unavailable, empty, truncated }: {
  preview: DiffPreview | null;
  label: string;
  unavailable: string;
  empty: string;
  truncated: string;
}) {
  return <>
    <div role="status">
      {preview?.state === "unavailable" && <p>{unavailable}</p>}
      {preview?.state === "ready" && (preview.truncated ? <p>{truncated}</p> : !preview.text && <p>{empty}</p>)}
    </div>
    {preview?.state === "ready" && preview.text &&
      <pre className="git-diff" tabIndex={0} aria-label={label}>{preview.text}</pre>}
  </>;
}

function ChangedPathList({ changes, changed, text, stagedPathDiff, canReadDiff, readStagedPathDiff }: {
  changes: NonNullable<Snapshot["active_changes"]>;
  changed: number;
  text: Copy;
  stagedPathDiff: Snapshot["staged_path_diff"];
  canReadDiff: boolean;
  readStagedPathDiff: (row: number) => void;
}) {
  const [query, setQuery] = useState("");
  const search = query.trim().toLowerCase();
  const matches = changes
    .map((change, row) => ({ change, row }))
    .filter(({ change }) => !search || change.path.toLowerCase().includes(search) ||
      change.previous_path?.toLowerCase().includes(search));

  return <>
    <label className="change-filter">{text.filterChangedPaths}
      <input type="search" value={query} spellCheck={false} autoComplete="off"
        onChange={event => setQuery(event.currentTarget.value)} />
    </label>
    {changes.length < changed && <p>{text.shownChanges} {changes.length} / {changed}</p>}
    <div role="status">
      {search && <p>{matches.length > 0 ? `${text.matchingPaths} ${matches.length}` : text.noMatchingPaths}</p>}
    </div>
    {matches.length > 0 && <ul role="list">
      {matches.map(({ change, row }) => <li key={row}>
        <div className="change-path">
          <code><bdi>{change.path}</bdi></code>
          {change.previous_path &&
            <span>{text.previousPath} <code><bdi>{change.previous_path}</bdi></code></span>}
        </div>
        <div className="change-actions">
          <div className="change-status">
            {change.conflicted ? <span>{text.conflicted}</span> : <>
              {change.index && <span>{text.staged} · {text.fileStatus[change.index]}</span>}
              {change.worktree === "untracked" ? <span>{text.fileStatus.untracked}</span>
                : change.worktree && <span>{text.unstaged} · {text.fileStatus[change.worktree]}</span>}
            </>}
          </div>
          {change.index && !change.conflicted &&
            <button type="button" aria-disabled={!canReadDiff} aria-pressed={stagedPathDiff?.row === row}
              aria-label={`${text.readStagedPathDiff} ${change.path}`} onClick={() => {
                if (canReadDiff) readStagedPathDiff(row);
              }}>{text.readStagedPathDiff}</button>}
        </div>
        {stagedPathDiff?.row === row && <div className="row-patch">
          <DiffOutput preview={stagedPathDiff.patch} label={`${text.stagedPathDiff} ${change.path}`}
            unavailable={text.stagedDiffUnavailable} empty={text.stagedPathDiffEmpty} truncated={text.diffTruncated} />
        </div>}
      </li>)}
    </ul>}
  </>;
}
