# AgentDesk

AgentDesk is an experimental desktop workspace for coding agents and Git
worktrees.
Run Codex or Claude Code with approved MCP tools. Remote automation is not yet available.

## Work with repositories

Open a local Git worktree and switch between its linked worktrees in the sidebar.
Use **Switch worktree** (Ctrl+K or Command+K) to search by name, branch or path.
For open worktrees, you can also search by the selected draft’s name.
The switcher never searches draft text.
Closing a worktree preserves its drafts, including after a restart.
Duplicate named request drafts to edit variations independently.
Deleting a named draft requires confirmation and returns to the default.

The topology connects worktrees that share a Git repository.
On the map a circle means clean, and a diamond shows the number of changed
entries at the last Git check. Focus a worktree for its accessible status
or hover to see it with the path. Turning acceleration off keeps these markers.
Drill into a repository or inspect a node without switching the editor.
Use **Switch to worktree** in the inspector to change the active editor.
Keyboard selection also works without WebGL2.

Choose **Branch lanes** to scan branches by repository on the current page.
Each row shows the last observed Git status and named draft count. A separate
badge counts agents currently running in that worktree. Select its row to
open the editor and follow a run from the worktree evidence panel. The rail
groups worktrees, not commit ancestry. This view does not need WebGL. It
keeps the same editor, inspection target and repository scope as the graph.

Choose **Repositories → Worktree districts** to compare open worktrees.
Each platform groups one repository’s worktrees. Amber towers mark worktrees
with changes at the last Git check. Select a platform to see its worktrees.
If the graphics context is lost, the same repository buttons stay available in 2D.
The districts toggle turns off. Press it again to retry without changing
the saved acceleration preference.

In Settings, **Auto** leaves WebGL device selection to the desktop webview.
**On** requests high performance but cannot guarantee a hardware device.
**Off** keeps the 2D list and draws connections with SVG instead of WebGL.
After a WebGL failure, switch to **Off** and back to **On** or **Auto** to
retry without changing the selected repository.

## Read local evidence

The overview and topology report the last Git observation, not live activity.
Refresh uses the local upstream ref without fetching it.
Changed paths shows up to 100 entries, while the overview keeps the full count.
Staged patches compare the index against HEAD.
Merge commit previews use the first parent.
The activity timeline combines recent Git commits and local worktree and draft events.
Filter by source, then search the loaded events by name, commit title or
commit ID. Times show local hours, minutes and seconds. Press Escape to
clear the search. Select a commit to preview its patch. Searches do not
read patch bodies or draft text.
Local history keeps the latest 40 events without storing draft text.
Git patch previews are bounded to 32 KiB of raw output and stay in memory.

**Check agent launchers** in Settings inspects the desktop process PATH for
Codex, Claude Code, [OpenCode], and [Freehand].
A found path is file metadata evidence, not proof of execution readiness.
The check does not establish authentication, version, or model compatibility.
AgentDesk does not start an agent during this check.

## Project skills

Open **Skills** to scan the active worktree's immediate `.agents/skills` and
`.claude/skills` directories.
Search the metadata and choose a valid entry to read its instructions as text.
The scan excludes personal and plugin directories, symlinks, and hardlinks.
If the root is replaced, the previous inventory cannot read the replacement.
Each source scan considers up to 128 entries and each YAML header up to 16 KiB.
A selected instruction preview is bounded to 32 KiB.
The inventory and preview stay in memory and clear on worktree switch.
Declared compatibility is not proof of compatibility with a running agent.
See the [Agent Skills specification].

### Using project skills over MCP

Build `cargo build --locked --bin agentdesk-skills`. Start a separate stdio
process for each trusted project and channel. Pass `tools` or `prompts` as
its first argument and the absolute project folder as its second.

- Connect a model to **tools**. It sees descriptions only for skills that
  allow implicit use. A tool call returns the selected instructions.
- Connect a user-controlled prompt picker to **prompts**. Request a prompt
  only after the user selects it. Never give this connection to the model.

The server checks both providers' restrictions again on every request.
A denial in either project directory wins for that skill name and channel.
Otherwise the shared definition takes precedence. Restart the process if
you replace the project folder. The server returns no partial instructions,
runs no scripts and grants no permissions. It does not control a provider's
own filesystem access or native skill discovery.

## Imported plugin inventory

In **Plugins**, enter an absolute folder path and choose **Inspect folder**.
AgentDesk checks the root [Agent Plugins manifest](https://agent-plugins.org/specification)
before reading skill metadata or counting MCP and hook declarations.
An invalid or unsupported root stops inspection. Only an absent root permits
a standalone Codex or Claude manifest. When both are present, choose **Codex**
or **Claude** under **Native fallback**. **Auto** refuses to guess. The selected
fallback never bypasses a malformed or unsupported portable root.
[Inline Codex settings](https://developers.openai.com/plugins/build/plugins)
replace the legacy overlay as a whole. Neither changes portable discovery.
Counts do not prove that a component can run. No plugin is activated.

### One local marketplace for Codex and Claude Code

Enter the marketplace folder, not a JSON file, and choose **Inspect shared
marketplace**. AgentDesk reads up to 20 local entries and checks each root
`plugin.json` against the listing. The [shared example](tests/fixtures/shared-market)
has one catalog, one portable package and one `skills/inspect/SKILL.md`.
There is no host-specific plugin manifest. Agent Plugins defines the package,
not the host's marketplace registry.

Use `.claude-plugin/marketplace.json` for this shared catalog.
[Claude Code](https://code.claude.com/docs/en/plugins/marketplace-reference)
requires that location for directory registration, and
[Codex](https://developers.openai.com/plugins/build/plugins) also reads it.
Claude Code 2.1.358 rejected a directory containing only the Codex-specific
index. Codex 0.180.0 installed the root 1.0.0 package but rejected the same
package with a 1.1.0 schema. AgentDesk can inspect both schemas. It does not
rewrite a package or add a second manifest to work around a host limitation.

For a versioned, skills-only 1.0.0 package, open **Install with a CLI**.
Review the entire folder and the target marketplace name before running
the commands for your chosen CLI in that directory. Installation can enable
code. AgentDesk never runs these commands. Use the CLI's installation export
to check the result. A listing alone is not installation or update evidence.
Conflicting indexes, native manifests, nonlocal sources and path redirects
are not accepted by this shared workflow. Use the native imports below for
other layouts.

To repeat the install and discovery check on a Unix host with both CLIs,
run `cargo build --locked --example fixture_host` followed by
`node tests/native-plugins.mjs`. It uses disposable homes and a copy of
the local fixture. It checks Codex app-server skill discovery, Claude plugin
details and both installation exports through AgentDesk without a model run.

### Native imports and provider catalog

For single-file inspection choose a [Codex plugin list JSON export], a [Codex marketplace](https://developers.openai.com/plugins/build/plugins), a Claude plugin manifest, an installed Claude inventory, or a [Claude marketplace](https://code.claude.com/docs/en/plugins/marketplace-reference).
AgentDesk reads only the selected file and does not start a provider.
For Claude installations, choose the JSON output of `claude plugin list --json`.
Treat the export as private. AgentDesk groups repeated installations by scope
and numbers project paths within that import, without displaying the paths or
MCP settings. `enabled` and `projectEnabled` can differ. Neither establishes
that a plugin is active in the selected worktree.
For Claude manifests, the counts cover declarations in that file only.
A marketplace entry can omit components declared in the plugin itself.
AgentDesk does not follow references or infer installation status.
Reported installation, enablement, source, version, and policies are not live
runtime or authorization evidence.
Raw source paths and URLs are not displayed.
The source timestamp is unknown; the import time records when you opened it.
Imports are limited to 1 MiB and 512 entries, and stay in memory until cleared.
Use **Provider catalog** for a one-time read from a trusted, already running
local Codex app-server.
Choose **Read curated remote catalog** to query the remote collection.
If it returns no listings, **Try default discovery** asks Codex to search its default marketplaces, including local ones.
AgentDesk keeps only the remote `openai-curated-remote` marketplace from that search.

Confirm your consent again to inspect a listing.
AgentDesk repeats the same search before requesting details. If the source,
installation or reported versions change, read the catalog again. A local
version can describe a materialized package even when Codex reports it as
uninstalled. Neither matching nor different versions confirm update eligibility.
Inspection also compares the remote sharing identity, release, access roles
and eligible installation plans. Reordering members or plans is not a change.
Their private identifiers stay out of the desktop view. Installation plans
and a shared release version do not establish permission to update.
The Codex 0.180.0 list, installed and detail responses do not report that decision.
For a remote listing, Codex reports remote skills and MCP server names but takes hook events [from the installed copy](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/app-server/src/request_processors/plugins.rs#L2459).
An empty hook list does not prove the remote package has no hooks.
AgentDesk does not request installation or run setup.
The server can still sync its installed plugins using its own account.
Provider skills are scoped to the server’s default working directory, not the
selected AgentDesk worktree.
Only skill names, scopes, reported enablement and owning plugin IDs are shown.
The workspace MCP configuration and selected-thread connection evidence are separate reads.
Selecting a configured server does not initiate an MCP connection or grant tool access.
Automatic marketplace installation and updates are not supported.

### Sharing MCP servers

Open a worktree and go to **Sessions**.
Start a tool session, define a trusted server and choose who can discover it.
Sharing a definition does not start the server. Each session must connect and
approve its own tools before calling them. The panel reports whether a call
succeeded without displaying its output.

New STDIO definitions default to sharing one process in this worktree.
After a crash, **Reconnect** starts discovery without restoring permissions
or repeating calls. Other sessions can then join the new process.
For a stateful STDIO server, choose an isolated process unless the sessions
can safely share its state. To share a child between linked worktrees, use a
project definition with a common working directory. Closing a worktree ends
its sessions. Quitting clears definitions and grants. See [MCP sharing](docs/mcp-sharing.md)
for inheritance, connection lifetimes and authentication boundaries.

### Running a native agent

Start AgentDesk with `CODEX_API_KEY` for Codex or `ANTHROPIC_API_KEY` for Claude Code.
In **Sessions**, check the launcher, connect a trusted server and allow tools.
Type a request or copy the current workspace draft with **Use workspace draft**.
Review the executable, server and tool list before approving **Run agent**.
This sends worktree context and tool output to the provider and can incur charges.

Each request starts a new CLI process with a temporary profile.
Switch sessions to monitor another run. **Stop run** leaves the session connected.
**End session** stops the run and releases its leases. Neither action undoes prior tool effects.
See [native transport and verification](docs/mcp-sharing.md#native-runs).

### Archive a local session

In **Sessions**, finish active work, then choose **Archive and close**.
Confirm only if you want to save the session text and unsent request locally.
This releases connections after a verified save. **End session** does not
save an archive. Neither operation archives a provider's conversation.

Open **Session history** to search this worktree by agent or session ID.
Select a row to read runs, answers, call outcomes and the request draft.
**Unarchive** moves it to **Restored**. **Continue in new session** copies
the draft and provider into a fresh session without sending anything or
restoring permissions. **Archive again** moves the closed record back.
See [storage, compression and recovery](docs/session-archive.md).

Settings follow the system language and appearance by default.
English is the fallback for unsupported languages; Korean is supported.

## Develop

Use the Node.js and pnpm versions declared in `package.json`.
Install stable Rust, Git, and platform prerequisites from the [Tauri guide].

```sh
pnpm install --frozen-lockfile
cargo test --locked -p agentdesk-core
pnpm build
```

Run the desktop app in development with `pnpm desktop`.
Run `pnpm build:desktop` on the target OS to create a desktop package.
Use `pnpm build:desktop --no-bundle` for an executable without an installer.

The browser smoke test uses synthetic Git repositories and a fresh profile.
Install Chromium with `pnpm exec playwright install chromium`.
Start `pnpm dev` in a separate terminal, then run:

```sh
cargo build --locked -p agentdesk-core --example fixture_host
pnpm test:browser
```

The test runs the real frontend and Rust core through a development transport.
It does not validate the native Tauri invocation or OS WebView.

### Compare local audit procedures

With the browser setup above, run the [candidate audit skill](.claude/skills/audit-candidate/SKILL.md)
against an interrupted simulation journal:

```sh
EVIDENCE_DIR="$(mktemp -d)"
AGENTDESK_AUDIT_STUDY=1 EVIDENCE_DIR="$EVIDENCE_DIR" pnpm test:browser
cat "$EVIDENCE_DIR/audit-study.json"
```

The test executes the skill's watch and refresh steps, not a language model.
Each of two randomized blocks starts three fresh profiles with the same
simulated candidate. The browser clock advances through one minute with an
unreadable journal. The fixture restores the original bytes before the next
tick. A separate grader receives shuffled anonymous observations, not step
names or trial order. The output joins scores to procedures after grading.

Observed in Chromium with the Rust fixture host:

| Procedure | Detected interruption | Confirmed recovery | Preserved required blockers |
| --- | ---: | ---: | ---: |
| Manual audit after repair | 0/2 | 2/2 | 2/2 |
| Watch and audit after repair | 2/2 | 2/2 | 2/2 |
| Watch without final audit | 2/2 | 0/2 | 2/2 |

Detection requires a completed local audit and an unreadable result without
current owners, including owners from a different lane. Recovery requires
another audit after repair and the original decision, lane, builder and
reviewer in the simulation itself. The observed history must remain empty
and all three required blockers must remain visible during interruption and
after repair. Packaging and Release verification are missing. Build has
multiple reports. The skipped Browser job is not required. These are
deterministic regression checks, not estimates of model or operator effectiveness.
A separate negative control substitutes another team during interruption
and puts the expected agent numbers in the wrong journal after repair. It
must fail all three checks and does not contribute to the table.

To rescore without the browser, pass only the anonymous cards to the
[grader](tests/grade-audit.mjs). Compare its results by ID with the stored
rows after grading. Older cards without all three blockers or the absence
of other owners cannot establish these results. Rerun the study instead.

```sh
jq '.cards | sort_by(.id)' "$EVIDENCE_DIR/audit-study.json" | node tests/grade-audit.mjs
```

## Desktop verification

CI runs Rust core behavior tests on Linux, macOS, and Windows.
The native build job produces a Debian/Ubuntu package, a macOS disk image,
or a Windows NSIS installer as an experimental CI artifact.
These artifacts are not intended as distribution-signed or notarized releases.
Git must be available to the app on macOS and Windows; the Debian package
declares it as a dependency.
Native interaction evidence remains separate from browser or compile results:

The hosted Linux and Windows checks create a temporary named draft in the
linked checkout. Cancel must preserve its unsaved edit and return focus to
Delete draft. Confirm must return focus to Session drafts and restore the
linked default, which must also survive a process restart.

The three desktop checks copy the linked draft into a managed session and
edit the request independently. They wait for verified compression before
closing the process. After restart, unarchive and continue must recover the
entire edited request in a new session, not the shorter workspace draft.
The browser course separately checks completed and failed tool calls without
replaying them or exposing call arguments in the compressed record.

- Linux WebKitGTK: Debian 13, software-rendered X11.
  Verified keyboard and graph selection, draft isolation and restart, Korean
  labels, and compact and 2× layouts.
- macOS WKWebView: Apple silicon, packaged debug application launched from
  its disk image.
  Verified pointer and keyboard worktree selection, named draft isolation
  and restoration after restart, Korean/system dark and English/light layouts.
  A separate release bundle check covers launcher removal, cancellation,
  confirmed deletion, focus, and topology selection after restart.
- Windows WebView2: the hosted Windows package job silently installs the NSIS
  build and opens it through Windows UI Automation. It checks a synthetic
  `codex.cmd` before opening a worktree, without executing the launcher.
  It saves a draft on `main`,
  checks that the linked checkout starts empty, and returns to the original
  draft without restarting the app. It then saves a separate linked draft,
  closes the process, removes the synthetic launcher directory from the
  app's PATH and checks both drafts and the missing launchers after restart.
  The [installed Windows frame check](docs/window-frames.md#installed-webview2-topology)
  then compares Auto and Off on eight linked worktrees. It checks the graph
  selection against captured node pixels and the replacement draft.

The [macOS window-frame comparison](docs/window-frames.md#space-to-a-rendered-window-change-on-macos) covers the
WebGL draw path and rendered changes on one Apple silicon Mac. A separate
[private installation](docs/window-frames.md#installed-draft-rendering)
measures startup and the first worktree switch to visible draft text.
Physical IME composition, screen reader use, physical display latency,
Windows and Linux hardware rendering, and interactive installer dialogs
remain unverified.
Use a synthetic profile with local Git worktrees when testing interactions.
Include keyboard and pointer navigation, Korean text, compact and scaled
windows, restart persistence, and worktree selection without WebGL2.

### Native journal audit evidence

On macOS, a disposable release WKWebView used the background configuration
below and a synthetic `gh` on its isolated PATH. The existing Rust fixture
host supplied `fictional/atlas`, two pull identities and a simulated review.
Only the disposable command wrapper held or rejected audit responses after
the real local read released the host lock. No delay or failure hook ships
in AgentDesk.

- **Input and cadence.** With keyboard events sent only to the inactive
  app, selecting Manual survived restart. Selecting Every minute triggered
  a real timer. The focused PR number field kept its edited value through
  the delayed response. The one-minute interval survived another restart.
- **Replacement and dismissal.** Reading the second PR before releasing a
  held reply preserved the second PR's changed-head evidence. Closing
  Journal history kept focus on its disclosure and produced no further
  local read in 65 seconds. Reopening retained the selected interval.
- **Announcements.** A process-scoped macOS accessibility observer checked
  `AXAnnouncementRequested` payloads against the English and Korean UI.
  Holding each response separately produced pending, failure, pending and
  unchanged-result requests in order. The retry button retained focus.
  The earlier panel-wide atomic status exposed 58 text nodes and five
  controls and produced no matching requests in the same check. Each new
  audit region exposed one message and no controls. A release with the
  original command wrapper also produced pending and completion requests
  in both languages and retained focus on the audit button.

The hosted Windows and Linux checks use the same synthetic `gh` client.
They change Manual only to Every minute, create an unreadable simulation
journal, and wait for the scheduled result without invoking the audit button.
A manual recheck of that same file must report no change. Both checks verify
focus on the button, dismiss Journal history, and reopen the synthetic PR
after a process restart to check the saved interval.

- [Installed WebView2](tests/webview2.ps1) raises UI Automation
  `LiveRegionChanged` events. The observer reads the status bar's child text
  at callback time and checks both results in order. The event itself has
  no message payload.
- [WebKitGTK](tests/webkitgtk.py) exposes both results in order as polite
  AT-SPI status bars on a private session bus. The listener did not receive
  matching announcement or text-insertion payloads. Status text read from
  the accessibility tree does not establish notification delivery.

These checks use synthetic input. They do not establish spoken output,
physical IME composition or hardware timing. The held-response, failure
and stale-result checks above remain specific to the Mac native course.

### Repeat the macOS release check

On a Mac with Command Line Tools, Python 3, and an already authorized
Accessibility test terminal, use a dedicated bundle identifier. The
[runner](tests/wkwebview.py) refuses the normal identifier. It uses temporary
homes and synthetic worktrees. The [probe](tests/wkwebview.swift) sends
accessibility actions only to the launched process. No provider login is
needed. Build from a disposable copy of the current commit because Tauri
generates permissions and updates dependency declarations in the source tree.

```sh
check_dir="$(mktemp -d)"
git archive HEAD | tar -x -C "$check_dir"
(
  set -e
  cd "$check_dir"
  pnpm install --frozen-lockfile
  cargo build --locked -p agentdesk-core --example fixture_host
  pnpm build:desktop --bundles app \
    --config '{"identifier":"com.ririnto.agentdesk.wkcheck"}' -- --locked
  python3 tests/wkwebview.py target/release/bundle/macos/AgentDesk.app
)
```

Before opening a worktree, check a synthetic launcher twice. The path must
disappear after removal without executing the launcher or losing focus.
Cancel and confirm deletion of a named draft, then restart five times per
acceleration preference. Each restart selects the main checkout through the
topology and returns to the linked checkout through the rail.

The runner reports time from process launch to the linked draft becoming
accessible, app-process RSS at that point, and time from topology activation
to the main draft becoming accessible. Timing includes probe overhead and
polling. RSS excludes separate WebKit processes. This two-worktree test
does not measure frame presentation, prove GPU use, or compare renderers
on the larger benchmark fixture.

### Compare topology and timeline interactions on macOS

For a background measurement, follow the disposable build above. The probe
requires existing Accessibility and event-posting access. Before
`pnpm build:desktop`, run these steps inside the copy to keep the test
window behind other windows. Use `--config src-tauri/background.json` in
place of the inline configuration, not in addition to it.

```sh
python3 - <<'PY'
import json, plistlib
from pathlib import Path
src = Path('src-tauri')
window = json.loads((src / 'tauri.conf.json').read_text())['app']['windows'][0]
window.update(focus=False, alwaysOnBottom=True, width=1280, height=800)
(src / 'Info.plist').write_bytes(plistlib.dumps({'LSUIElement': True}))
(src / 'background.json').write_text(json.dumps({
    'identifier': 'com.ririnto.agentdesk.wkcheck', 'app': {'windows': [window]}}))
PY
```

Run `python3 tests/wkwebview.py target/release/bundle/macos/AgentDesk.app --renderer`
instead of the two-worktree course. Five interleaved starts per preference
use one full page of eight linked worktrees and eight commits. The probe
verifies the stored preference and the active legend, not just the presence
of selectable nodes. Auto and On must create WebGL 2 for this qualification;
an accessible fallback is not a successful accelerated run. Off uses SVG.
Changing Git evidence rebuilds the scene without replacing its WebGL context.

The runner checks keyboard focus, then sends synthetic Space events to the
test process only. It refuses to send them if the app took foreground
activation. Window focus alone does not control macOS app activation, so
the desktop also respects the no-focus configuration at launch.

The runner times process launch to an accessible draft, Space on a topology
node to the selected draft, and Space on the Git filter to the oldest
displayed commit. RSS is sampled with the timeline loaded. These timings
include background event dispatch, accessibility traversal and polling,
not physical key or display presentation times. Ready text can take most
of a short interval to locate. WebKit may composite on the GPU even in Off mode.
Neither the backend label nor a GPU process proves hardware presentation.

To measure changed window pixels instead of accessibility discovery, follow
the [frame course](docs/window-frames.md) **before building**. It requires
an additional observer in the disposable copy and existing window capture
access. It does not modify the production app or its permissions.

## Architecture

`crates/core` owns local Git inspection, workspace state, and persistence.
`src-tauri` exposes one typed workspace command to the main window.
React calls it through `src/host.ts`.
Schema Stage renders the worktree overview.
Three.js provides lazy topology rendering with an accessible fallback.
The frontend requires no Wasm.

The Rust core also models [checked pull-request integration](docs/checked-pull-request-queue.md),
including independent review, platform gates and deterministic batch isolation.

## Execution evaluation

The core includes a matched evaluation contract for choosing between structured tools and a shell-first interface.
See the [evaluation and workflow design](docs/execution-evaluation.md) for the evidence gates and the planned isolated runner.

[OpenCode]: https://opencode.ai/docs/
[Freehand]: https://github.com/microsoft/FreeHand
[Agent Skills specification]: https://agentskills.io/specification
[Tauri guide]: https://v2.tauri.app/start/prerequisites/
[Codex plugin list JSON export]: https://github.com/openai/codex/blob/main/codex-rs/cli/src/plugin_cmd.rs
