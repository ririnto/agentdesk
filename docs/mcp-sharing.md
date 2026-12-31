# Sharing an MCP server

AgentDesk owns its connections. A [Codex configuration read](https://developers.openai.com/codex/mcp) or a thread diagnostic reports what Codex saw, not permission to use it. [Claude Code](https://code.claude.com/docs/en/mcp) also manages its own scopes. Neither interface transfers an existing live transport to AgentDesk. AgentDesk does not edit either provider's settings, use their logins, or claim to pool their connections.

## Ownership

A server name resolves to one complete definition. Session overrides workspace, then project (the common Git directory), then global. A disabled entry masks broader definitions. Removing it reveals the broader definition without reconnecting. Definitions live in the running app, outside draft storage. A new definition, even with the same name, gets a new revision.

The host chooses the workspace, agent and session. A connection needs the revision the user reviewed. Discovery returns tool names, not an execution grant. The user selects permitted tools for that connection. Agent calls carry the connection identity, never a scope override, a command or a credential. Changing the definition, disconnecting or ending the session revokes the grant. A failed call is not retried: the server might have completed the action before the connection failed.

## Transport boundaries

Each HTTP definition owns one connection pool, including its authentication boundary. Each consumer gets its own MCP client, so a protocol session, capabilities and grants never become shared mutable state. HTTP is for loopback only; use HTTPS elsewhere. Redirects and ambient proxies are disabled. A bearer token belongs to the definition, not an agent, and never appears in the listing. Share an authenticated definition only with workspaces that may use that identity.

STDIO starts an absolute executable directly with an argument vector, the active workspace as working directory and no inherited environment. Every connection gets a fresh process. This is not a sandbox: only run a trusted executable. Ending its lease closes the transport and terminates the child. No process, grant or network connection is restored on restart.

## Delivery

The Rust broker owns resolution, transport and authorization. The desktop host binds it to open worktrees and handles teardown. The provider catalog presents managed connections separately from read-only diagnostics. Verify each layer with synthetic servers; never use live provider settings as fixtures.
