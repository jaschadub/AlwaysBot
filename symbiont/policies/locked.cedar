// AlwaysBot permissions: LOCKED
//
// The bot may only talk. Every tool call is refused, because nothing here
// permits it and Symbiont denies by default. Permit single tools by name:
//
//   permit(principal, action == Action::"tool_call::read_file", resource);
//
// AlwaysBot turns down calls that wait for approval without asking you.
//
// Switch presets with `alwaysbot symbiont permissions <open|ask|locked>`;
// that command overwrites policies/alwaysbot.cedar, so keep your own rules
// in a separate .cedar file.

permit(principal, action == Action::"respond", resource);
permit(principal, action == Action::"terminate", resource);
