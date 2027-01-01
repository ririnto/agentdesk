# Sharing an MCP server

AgentDesk owns its connections. A [Codex configuration read](https://developers.openai.com/codex/mcp) or a thread diagnostic reports what Codex saw, not permission to use it. [Claude Code](https://code.claude.com/docs/en/mcp) also manages its own scopes. Neither interface transfers an existing live transport to AgentDesk. AgentDesk does not edit either provider's settings, use their logins, or claim to pool their connections.

## Ownership

A server name resolves to one complete definition. Session overrides workspace, then project (the common Git directory), then global. A disabled entry masks broader definitions. Removing it reveals the broader definition without reconnecting. Definitions live in the running app, outside draft storage. A new definition, even with the same name, gets a new revision.

The host chooses the workspace, agent and session. A connection needs the revision the user reviewed. Discovery returns tool names, not an execution grant. The user selects permitted tools for that connection. Agent calls carry the connection identity, never a scope override, a command or a credential. Changing the definition, disconnecting or ending the session revokes the grant. A failed call is not retried: the server might have completed the action before the connection failed.

## Transport boundaries

New STDIO definitions default to **Shared process** in **This worktree**. The save button names the scope. A session-only definition cannot be used by a second session, even in shared mode. HTTP starts with session scope. An explicit scope selection takes precedence over either default.

Each HTTP definition owns one connection pool, including its authentication boundary. Each consumer gets its own MCP client, so a protocol session, capabilities and grants never become shared mutable state. HTTP is for loopback only; use HTTPS elsewhere. Redirects and ambient proxies are disabled. A bearer token belongs to the definition, not an agent, and never appears in the listing. Share an authenticated definition only with workspaces that may use that identity.

STDIO starts an absolute executable without a shell or user environment. Windows passes only `SystemRoot` for Winsock initialization. This is not a sandbox. Choose **shared** only if the server can safely share its internal state. All matching callers use one process and one upstream MCP session, including any server-side caches, accounts or transaction state. Choose **isolated** for a stateful server that needs a private child. AgentDesk never switches modes on failure.

The definition revision binds the executable, arguments and child environment. A shared child also requires the same Git project (or workspace outside Git) and effective working directory. AgentDesk holds directory handles to distinguish replacements at the same path. By default each worktree uses its own directory. To share across linked worktrees, explicitly approve a common directory. Replacing a definition invalidates affected leases. The last release closes stdin and shuts down the child.

## Checkout-sensitive tools

A common launch directory does not select the caller's checkout. Keep a workspace-sensitive server isolated unless its calls can select the intended checkout reliably. Sharing a process never isolates its internal state.

For shared STDIO, AgentDesk recognizes the tested [CodeGraph 1.6.7 tool contract](https://github.com/colbymchenry/codegraph/blob/v1.6.7/src/mcp/tools.ts#L1804-L1810) with `codegraph_explore`. Index each checkout first. AgentDesk supplies `projectPath` from the lease, removes that field from the agent's tool schema and refuses a conflicting argument. Because CodeGraph searches ancestors for an index, a missing or replaced index directory stops the call. Use isolated mode for other CodeGraph versions or inventories. The server's reported identity is not executable authentication.

### Reproduce the linked-worktree check

With that release already installed on Unix, run:

```sh
CODEGRAPH_BIN="$(command -v codegraph)" cargo test --locked --test mcp_worktrees -- --ignored
```

The test has a one-minute deadline. It creates two commits in disposable linked worktrees, indexes them under a temporary home and disables the daemon, watcher and telemetry. It first checks isolated STDIO: one child per checkout, with no path argument. Both concurrent queries for `checkoutReport` must match `git show HEAD:report.ts` in their respective checkouts.

On macOS, using the first checkout as the shared working directory originally returned `alpine-copper` for **both** calls. With lease routing, shared STDIO returned the same source as isolated STDIO: `alpine-copper` and `coastal-cedar` respectively. The second lease still returned its own source after the first closed. A private agent could not override the shared checkout selection.

CodeGraph 1.6.7 serves STDIO. The HTTP test uses the MCP SDK's loopback HTTP service in front of a separate CodeGraph child with no default project.
Before the HTTP fix, the second lease could request the first checkout and receive `alpine-copper`.
Both direct and private agent calls now reject that argument and return `coastal-cedar` for the second checkout.
Moving the checkout's index stops calls on both transports.
The permission checks use the same arguments as successful calls, including the explicit HTTP path, so a routing error cannot stand in for a denied grant.

For HTTP bridges exposing `codegraph_explore`, supply the exact checkout root as `projectPath` on each call.
AgentDesk checks the argument against the lease and checks the local index before dispatch. It does not fill in missing paths for HTTP.
Only use a trusted bridge with the same filesystem view and the tested tool contract. AgentDesk cannot verify which index a remote service actually opens.

## Calls and notifications

The [MCP client](https://modelcontextprotocol.io/docs/2026-07-28/develop/build-client) tries discovery first and uses the SDK's compatibility handshake for older servers. One SDK peer allocates upstream request IDs and progress tokens. A caller receives only its result and numeric progress. Dropping a call or revoking a grant cancels the corresponding request, not other sessions. Cancellation cannot undo completed work.

AgentDesk does not advertise resources, sampling, roots or elicitation and does not forward callbacks, logs or arbitrary notifications to agents. Independently launched clients do not join these connections.

## Recovering a connection

A crash or tool-list change invalidates every lease on that upstream. It does not stop a healthy child in another scope. Choose **Reconnect** to approve discovery again. The broker retires the failed group together, so another session need not be open to release its old lease. Only the requesting session gets a new lease. Other sessions can connect to that replacement after approval. Every new lease starts without tool permissions. An old agent stream cannot migrate to a new child.

If a shared child disconnects during the initial `tools/list`, the broker can start one replacement within the original discovery deadline. It rechecks the pinned working directory and project boundary first. This retry never covers a tool call, a protocol rejection or an HTTP request. A failed call may already have changed the server. Check the outcome before submitting another request.

The [STDIO and HTTP transports](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports) use the SDK's [version negotiation](https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning). Modern requests carry their own version and capabilities. Older servers can require an initialization handshake. A shared child has one SDK peer in either case. Each private relay has its own downstream peer. The broker refuses interactive input requests rather than choosing an agent to answer them.

## Attaching an agent

The host can serve `Broker::agent` on a private MCP stream for a single lease. It must authenticate the caller before handing over the stream. There is no public listener or method for a client to choose a session. The client can list and call only tools granted when it attached. Revocation takes effect on existing streams, even for pending requests. A later grant requires a fresh attachment.

Tool inputs and results cross this boundary. Connection settings, upstream request IDs and protocol metadata do not. The host owns the lease and must release it on session exit. Keeping an agent stream open cannot keep the child alive after the final lease closes.

## Native runs

AgentDesk launches the executable found by **Check agent launchers** in the selected worktree. Trust both before proceeding. Windows requires a native executable rather than a command script. The CLI receives only its provider API key, temporary profile paths, basic process environment and a one-use channel capability. The request travels on stdin. No user login, MCP token or provider settings file is copied.

Codex can expand a `$skill` mention even when its automatic catalog is hidden.
Before each launch, AgentDesk checks the project's immediate Agent Skills and Claude skill directories.
It disables names that forbid model invocation in either source, including Codex's `allow_implicit_invocation: false` policy.
An incomplete scan or invalid declaration blocks Codex launch. Inspect **Skills** to find the problem.
Claude runs without slash commands. These controls cover skill invocation, not filesystem access or changes made after launch.

The CLI launches a copy of AgentDesk as a STDIO relay. The relay presents the capability on loopback before the host starts MCP. The listener closes on attachment. The capability is private to this launch, not a sandbox against other code running as the same OS user. Codex uses a read-only shell. Claude runs without built-in tools. Granted tools run with the upstream server’s authority, including writes.

A run stops after ten minutes or 2 MiB of CLI output to bound unattended execution and buffered events.
The desktop shows the last submitted request and its outcome, including the final answer (up to 64 KiB) on success.
Open **Run timeline** to see host elapsed milliseconds from process launch to
MCP attachment and the terminal result after cleanup. Only observed events
appear. Attachment is not evidence of tool invocation or continuing connectivity.
The timeline lists the first 32 granted calls the AgentDesk relay accepted
for this run, then counts further calls. Times mark acceptance, not completion.
Each row shows the observed outcome independently of the final answer. A
tool error can coexist with a completed run. **No result observed** means
the run ended without a recorded outcome, not that the tool did nothing.
These rows do not capture built-in tools or distinguish which script, if any,
issued a request. Older records have no relay rows.

**Relay requests** counts all accepted requests, even after the list fills.
It excludes built-in tools. After a run, the same panel shows available
[client counters](execution-evaluation.md#native-accounting-preflight).
Codex includes cached tokens in input and reasoning tokens in output.
Claude reports cache reads and writes separately. Its USD estimate is not a
bill. A partial breakdown can still have a known total. Missing evidence in
interrupted or older runs does not mean zero usage.

Prior run timelines and call summaries stay in memory until the session ends.
Only [Archive and close](session-archive.md) saves them to disk.
In **Workspace**, **Latest runs by session** lists the active worktree's
latest runs. Select one to open **Sessions** with keyboard focus on its
timeline. The list omits requests and answers. The session label is not
a queue assignment, and a run in this worktree is not evidence for a PR.
**MCP failure observed** flags a failed relay call even if the agent completed.
It only covers retained rows; absence of this warning is not proof of success.
Editing the next request or failing a launch check leaves the previous exchange intact. Starting a run replaces it.
Use **Search sessions and latest runs** to find an agent, provider, state,
server, retained relay tool or outcome, submitted request or final answer
in this worktree. Choose a tool match to open and focus its run timeline.
The local filter excludes unsent drafts and shows where text matched without
previewing other conversations. Choose a result to switch sessions, or
press Escape to clear the filter. The open session and Stop action remain
available even when no session matches.
Do not put credentials in prompts or tool results.

### Experimental Codex Code Mode

In **Sessions**, choose Codex and a connection with granted tools. Select
**Request Codex Code Mode (experimental)** before approving this run. Changing
the option clears approval. It resets after submission and never carries over
from history. The [Codex flag](https://developers.openai.com/codex/config-reference)
lets the model combine calls in JavaScript. Direct tools remain available.
The same read-only shell, skill policy and MCP grants apply. A single script
can make multiple calls; stopping it cannot undo earlier effects.

The option requests a feature, not a guaranteed capability. The CLI can
reject the flag or finish without using it. There is no automatic retry.
On a successful run, AgentDesk checks for a completed `exec` tool item in
Codex's JSON events. This receipt does not prove any particular nested call
or its success. Failed and interrupted runs retain only the request marker.
History stores neither the script nor its results as separate tool records.

[Claude Code Mode](https://code.claude.com/docs/en/code-mode) requires an
interactive terminal. AgentDesk uses print mode, not the separate Claude API
[programmatic tool calling](https://platform.claude.com/docs/en/agents-and-tools/tool-use/programmatic-tool-calling)
interface. Neither this option nor a receipt changes the
[execution strategy qualification](execution-evaluation.md).

### Consumer check

On macOS or Linux with Codex and Claude Code on PATH, build the `fixture_host` example and start `pnpm dev`. Run `node tests/native-agents.mjs` with Playwright Chromium installed. The test uses temporary profiles, synthetic API keys and local streaming model endpoints. It checks both clients’ tool results against the upstream process, stops pending calls and verifies shutdown after the second release.

Tested with Codex 0.180.0 and Claude Code 2.1.358. The fixture compares the
direct and nested tool inventories, combines two measurements from the same
server and checks an opted-in run without a script. It tests CLI behavior,
not live model support, quality or efficiency.
