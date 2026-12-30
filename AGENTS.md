# AgentDesk contributor guidance

- Test observable behavior through public interfaces with representative inputs.
  Exercise the real rendered app for UI changes, including keyboard access,
  language, theme, and compact layouts.
  Do not assert source or configuration strings, or merely echo inputs.
- Document workflows, design reasons, and non-obvious contracts.
  Link to configuration or CLI help instead of copying it.
- Prefer clear code over comments that repeat it.
  Retain mandatory notices and non-obvious security, platform, or public-contract
  rationale.
- Capture evidence with synthetic workspaces.
  Keep private data out of public changes and artifacts.
- For draft identity, persistence, or checked merge queue changes, follow the
  [formal verification skill](.claude/skills/formal-verification/SKILL.md).
  Keep the model and implementation replay aligned.
