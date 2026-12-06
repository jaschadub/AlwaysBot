// AlwaysBot permissions: OPEN (the first-version default)
//
// The bot may answer and may run every tool that has a manifest in tools/.
// Removing a manifest removes the tool. To forbid one tool without removing
// it, add a line such as:
//
//   forbid(principal, action == Action::"tool_call::read_file", resource);
//
// A `forbid` always wins over a `permit`. Switch presets with
// `alwaysbot symbiont permissions <open|locked>`; that command overwrites
// policies/alwaysbot.cedar, so keep your own rules in a separate .cedar file.

permit(principal, action, resource);
