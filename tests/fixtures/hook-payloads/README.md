# Hook payloads

Native hook payloads a harness hands oneharness's `[[sync.hooks]]` entries, which
`oneharness_core::io::history::record_payload` records into a session of the
history store — the person's own harness session, as `oh-user-hook-events`
records it. `tests/support/launching_sessions.rs` seeds stores through that
writer with these, rewriting each payload's `session_id` to the session a
journey wants.

The `claude-code-*` files are oneharness's own captures from Claude Code
(`tests/fixtures/hook-payloads` in oneharness), with the host's paths, session
and prompt ids replaced. The `codex-*` files are the fields a Codex payload
must carry for `record_payload` to read it: a `session_id`, a `turn_id`, the
`hook_event_name`, and a prompt's `prompt`.
