# Sharing an MCP server

AgentDesk owns its connections. A [Codex configuration read](https://developers.openai.com/codex/mcp) or a thread diagnostic reports what Codex saw, not permission to use it. [Claude Code](https://code.claude.com/docs/en/mcp) also manages its own scopes. Neither interface transfers an existing live transport to AgentDesk. AgentDesk does not edit either provider's settings, use their logins, or claim to pool their connections.

## Ownership

A server name resolves to one complete definition. Session overrides workspace, then project (the common Git directory), then global. A disabled entry masks broader definitions. Removing it reveals the broader definition without reconnecting. Definitions live in the running app, outside draft storage. A new definition, even with the same name, gets a new revision.

The host chooses the workspace, agent and session. A connection needs the revision the user reviewed. Discovery returns tool names, not an execution grant. The user selects permitted tools for that connection. Agent calls carry the connection identity, never a scope override, a command or a credential. Changing the definition, disconnecting or ending the session revokes the grant. A failed call is not retried: the server might have completed the action before the connection failed.

## Transport boundaries

Each HTTP definition owns one connection pool, including its authentication boundary. Each consumer gets its own MCP client, so a protocol session, capabilities and grants never become shared mutable state. HTTP is for loopback only; use HTTPS elsewhere. Redirects and ambient proxies are disabled. A bearer token belongs to the definition, not an agent, and never appears in the listing. Share an authenticated definition only with workspaces that may use that identity.

STDIO starts an absolute executable without a shell or user environment. Windows passes only `SystemRoot` for Winsock initialization. This is not a sandbox. Choose **shared** only if the server can safely share its internal state. All matching callers use one process and one upstream MCP session, including any server-side caches, accounts or transaction state. Choose **isolated** for a stateful server that needs a private child. AgentDesk never switches modes on failure.

The definition revision binds the executable, arguments and child environment. A shared child also requires the same Git project (or workspace outside Git) and effective working directory. AgentDesk holds directory handles to distinguish replacements at the same path. By default each worktree uses its own directory. To share across linked worktrees, explicitly approve a common directory. Replacing a definition invalidates affected leases. The last release closes stdin and shuts down the child.

## Calls and notifications

The [MCP client](https://modelcontextprotocol.io/docs/2026-07-28/develop/build-client) tries discovery first and uses the SDK's compatibility handshake for older servers. One SDK peer allocates upstream request IDs and progress tokens. A caller receives only its result and numeric progress. Dropping a call or revoking a grant cancels the corresponding request, not other sessions. Cancellation cannot undo completed work.

AgentDesk does not advertise sampling, roots or elicitation and does not forward callbacks, logs or arbitrary notifications to agents. Tool-list changes invalidate the connection so callers must review discovery and permissions again. A crash never restarts or replays a request. Release stale leases before reconnecting. Neither provider's native clients join these connections.

## Attaching an agent

The host can serve `Broker::agent` on a private MCP stream for a single lease. It must authenticate the caller before handing over the stream. There is no public listener or method for a client to choose a session. The client can list and call only tools granted when it attached. Revocation takes effect on existing streams, even for pending requests. A later grant requires a fresh attachment.

Tool inputs and results cross this boundary. Connection settings, upstream request IDs and protocol metadata do not. The host owns the lease and must release it on session exit. Keeping an agent stream open cannot keep the child alive after the final lease closes.
