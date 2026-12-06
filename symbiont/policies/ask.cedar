// AlwaysBot permissions: ASK FIRST
//
// The bot may answer, and may use every tool that has a manifest in tools/,
// but only after you said yes to that exact call. AlwaysBot marks every tool
// `human_approval = true` while this preset is on, so Symbiont holds each
// call until you answer in the face's chat, by voice or with
// `alwaysbot approvals`. No answer within a minute counts as no.
//
// The forbid below repeats that rule in policy: a tool call that arrives
// here without an approval is refused, even if a manifest was added by hand
// without the flag. A `forbid` always wins over a `permit`.
//
// Switch presets with `alwaysbot symbiont permissions <open|ask|locked>`;
// that command overwrites policies/alwaysbot.cedar, so keep your own rules
// in a separate .cedar file.

permit(principal, action, resource);

forbid(principal, action, resource)
when { resource has tool_name }
unless { context has has_human_approval && context.has_human_approval == true };
