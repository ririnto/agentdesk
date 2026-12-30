export const state = ({ phase }) => ({
  idle: "Ready",
  writing: "Saving candidate",
  persisted: "Durable, not yet published"
})[phase];

export const step = (action, from) => {
  if (from.phase === "idle") return "Accept a draft request";
  if (action.startsWith("Persist")) return "Replace profile file";
  if (action.startsWith("Fail")) return "Write failed";
  if (action.startsWith("Publish")) return "Publish saved state";
  return "Restart from durable profile";
};
