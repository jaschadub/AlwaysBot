// AlwaysBot permissions: OPEN (the first-version default)
//
// The bot may answer and may run every tool that has a manifest in tools/.
// Tools that only read run without asking. Tools that change something (a
// web call other than GET, such as switching a light) always ask first: their
// manifests carry `human_approval = true`, which Symbiont enforces whatever
// this file says.
//
// Removing a manifest removes the tool. To forbid one tool without removing
// it, add a line such as:
//
//   forbid(principal, action == Action::"tool_call::read_file", resource);
//
// A `forbid` always wins over a `permit`. Switch presets with
// `alwaysbot symbiont permissions <open|ask|locked>`; that command
// overwrites policies/alwaysbot.cedar, so keep your own rules in a separate
// .cedar file.

permit(principal, action, resource);
