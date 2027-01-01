# AgentDesk contributor guidance

- Test observable behavior through public interfaces with representative inputs.
  Exercise the real rendered app for UI changes, including keyboard access,
  language, theme, and compact layouts.
  Do not assert source or configuration strings, or merely echo inputs.
- Document workflows, design reasons, and non-obvious contracts.
  Link to configuration or CLI help instead of copying it.
- Keep instructions self-contained. In documentation, use release versions,
  named branches, relative source links or runtime lookups instead of fixed
  hashes or commit-specific links.
- Use official release tags for GitHub Actions. When replacing a pin, verify
  that the release tag resolves to the same revision in the action's upstream
  repository. Preserve integrity checks, provenance and exact-head guards.
- Prefer clear code over comments that repeat it.
  Retain mandatory notices and non-obvious security, platform, or public-contract
  rationale.
- Capture evidence with synthetic workspaces.
  Keep private data out of public changes and artifacts.
- Use one root `plugin.json` and the standard Agent Plugins component paths
  for compatible CLIs. Add native configuration only for a documented gap
  reproduced with the actual host in a disposable profile. Do not duplicate
  manifests or catalogs for convenience.
- For draft identity, persistence, or checked merge queue changes, follow the
  [formal verification skill](.claude/skills/formal-verification/SKILL.md).
  Keep the model and implementation replay aligned.
