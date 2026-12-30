# AgentDesk

AgentDesk is an experimental project.

AgentDesk is a desktop workspace for coding-agent sessions and Git worktrees.
This foundation opens local Git worktrees, shows their branch and change count,
and keeps a default request draft and optional named session drafts for each
worktree. To try a variation, name and duplicate the current draft. The copy
and its source can be edited separately. Rename or delete the active named
draft in the composer. Deletion
requires confirmation and returns to the default draft. The sidebar lists
available linked worktrees for the active repository. Select one to open it.
Close a worktree to move it out of the active list. Reopen it from **Closed worktrees**
to resume the selected draft, including after an app restart. Use **Switch worktree**
or press Ctrl+K or Command+K to find another saved worktree or an unopened linked
worktree observed in the current repository by name, branch, or path. The results
identify whether you will switch, reopen or open a worktree. Press Enter to act on
the only matching result, or Tab to choose among several.
The worktree overview shows configured upstream branches and their local ahead
and behind counts. Refresh compares against the locally available upstream ref.
Expand Changed paths to inspect staged, unstaged, untracked and conflicted
entries. Refresh updates the evidence and the linked worktree list. Changed
paths stay in memory and can be refreshed after restart. The list shows up to
100 entries, while the overview shows the full count. Filter the shown entries
by current or previous path. Staged diff previews the index against HEAD. Use Read file patch in Changed paths
to inspect one staged file.
Recent commits lists up to eight commits for the active worktree. Select a
commit to preview its patch. Merge patches use the first parent. Patch previews
use at most the first 32 KiB of raw Git output and stay in memory.
Settings let you follow
the system language and appearance or choose a preference. The available
languages are English and Korean, with English as the fallback.

Use **Check agent launchers** in Settings to inspect the desktop process PATH
for Codex, [OpenCode](https://opencode.ai/docs/) and [Freehand](https://github.com/microsoft/FreeHand).
The check reports unchecked, missing, or found states with the resolved path.
It reads file metadata only and does not launch agents or establish their
versions, authentication, model compatibility or execution readiness.

## Project skills

Open **Skills** in the active worktree and choose **Scan project skills**.
The scan reads metadata from immediate skill directories in `.agents/skills`
(shared project convention) and `.claude/skills` (Claude Code project convention).
It does not inspect personal or installed plugin directories, follow symbolic
links, evaluate compatibility with a running agent, or execute instructions.
Each source scan considers up to 128 entries and each YAML header up to 16 KiB.
Invalid, unavailable and partial results are distinguished. Choose a valid row
to read up to 32 KiB of instructions as plain text. The scan and preview are
memory-only and cleared when switching worktrees. See the [Agent Skills
specification](https://agentskills.io/specification) for metadata conventions.

## Develop

Use Node.js 24.24.0 or newer within the 24 series, the pnpm version pinned in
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

## Desktop verification

CI builds the desktop executable on Linux, macOS and Windows. The Chromium
smoke test exercises the frontend and Rust fixture transport in a separate
job. Check desktop interactions on each operating system with a synthetic
profile and two local Git worktrees.

| Platform | Native interaction evidence |
| --- | --- |
| Linux WebKitGTK | The Debian 13 desktop executable was exercised with a software-rendered X11 display. Verified keyboard and graph selection, draft isolation and restart, Korean labels, and compact and 2× layouts. |
| macOS WKWebView | Native app launch and interaction verification are pending. |
| Windows WebView2 | Native app launch and interaction verification are pending. |

Native physical IME composition, assistive technology, hardware rendering,
and installer behavior are still unverified. Test draft entry and switching
by keyboard and pointer, then restart to check persistence. Include compact
and scaled windows, Korean text, and worktree selection with WebGL2 unavailable.

## Architecture

`crates/core` owns worktree inspection, workspace state and persistence.
`src-tauri` exposes one typed workspace command to the local main window.
The renderer calls it through `src/host.ts`. A new native renderer can use the
same core directly. Agent and remote-task lifecycle rules belong in the core
when those capabilities are implemented.

The React shell provides navigation and the draft controls. Schema Stage renders
the worktree overview and hosts a lazy Three.js WebGL2 topology. The topology shows open worktrees and connects those that share a Git
repository. Use **Repositories** for grouped counts of open worktrees recorded
as clean or changed at their individual last Git check, not live activity.
Select a repository to drill into its worktrees without switching the editor.
Use **Current repository only** to focus on related worktrees.
The buttons support keyboard selection with or without WebGL2.
Turn on **Inspect worktrees** to view a node's branch, path, last recorded Git
status and named draft count without switching the editor. Choose **Switch to
worktree** in the inspector to switch explicitly; the previous draft is saved
by the normal workspace switch. Turn inspection off for direct node switching.
Native Rust handles local Git and persistence. The frontend requires no Wasm.
