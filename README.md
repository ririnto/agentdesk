# AgentDesk

AgentDesk is a desktop workspace for coding-agent sessions and Git worktrees.
This foundation opens local Git worktrees, shows their branch and change count,
and keeps a request draft for each worktree. Settings let you follow the
system language and appearance or choose a preference. The available languages
are English and Korean, with English as the fallback.

## Develop

Use Node.js 24.22.3 or newer within the 24 series, the pnpm version pinned in
`package.json`, stable Rust, Git, and the platform prerequisites in the
[Tauri guide](https://v2.tauri.app/start/prerequisites/).

```sh
pnpm install --frozen-lockfile
cargo test --locked -p agentdesk-core
pnpm check
pnpm build
pnpm desktop
pnpm build:desktop
```

The desktop build produces an executable. Installer bundling is disabled for
this foundation. Agent execution and remote automation are future milestones.

The browser smoke test uses two generated Git worktrees and a fresh profile.
Install the browser with `pnpm exec playwright install chromium`, and run the
following with `pnpm dev` running in a separate terminal.

```sh
cargo build --locked -p agentdesk-core --example fixture_host
pnpm test:browser
```

The smoke test runs the real frontend and Rust core through a development
transport. Run the installed app separately to validate its Tauri invocation,
OS WebView, IME, keyboard, screen reader and display scaling behavior.

## Architecture

`crates/core` owns worktree inspection, workspace state and persistence.
`src-tauri` exposes one typed workspace command to the local main window.
The renderer calls it through `src/host.ts`. A new native renderer can use the
same core directly. Agent and remote-task lifecycle rules belong in the core
when those capabilities are implemented.

The React shell provides navigation and the draft controls. Schema Stage renders
the worktree overview and hosts a lazy Three.js WebGL2 topology. The worktree
list supports keyboard navigation and remains usable when WebGL2 is unavailable.
Native Rust handles local Git and persistence. The frontend requires no Wasm.
