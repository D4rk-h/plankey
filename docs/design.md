# plankey design

## Why

You already pay for a coding plan (Claude, ChatGPT, OpenCode Go, Kimi). plankey lets
your own apps use that plan through a normal-looking API key, so you do not also pay
per request. Each person runs it on their own PC with their own login.

## What was decided

By the owner: support Claude Code, Codex, OpenCode and Kimi Code; Rust; hexagonal
architecture; test-driven; limit warnings; choice of model and effort.

By the builder (change any of these):

- Apps talk to it in the OpenAI chat format, because most apps accept a custom address in it.
- The model name carries the tool: `claude/sonnet`, `codex/gpt-6.2-sol`,
  `opencode/opencode-go/kimi-k3`, `kimi/k3`. An effort can be added: `claude/sonnet@high`.
- Warn at 70% and 90% of a plan limit, stop at 95%.
- Listen on this PC only. That is not configurable.

## Not goals

- A hosted or shared service. The providers do not allow it.
- Reading, storing or forwarding anyone's login. The official tools keep their own.
- Letting apps run commands, edit files or browse through a tool.

## Approaches considered

1. **Run the official tools (chosen).** Works with the login you already have and never
   touches it. Costs a few seconds of start-up per request.
2. **Call the providers directly with the saved login.** Faster, but means copying tokens
   out of the tools, which Anthropic's terms forbid for third-party apps.
3. **Keep one long-running process per tool.** Faster after the first request, but four
   different protocols to keep in step. Worth revisiting if speed matters.

## Shape

```text
 apps ──HTTP──▶ adapters/inbound ──▶ application ──▶ domain
 you ──command─▶                        │ ports (traits)
                                        ▼
                               adapters/outbound ──▶ claude, codex, opencode, kimi
                                                 ──▶ ~/.plankey files, clock, random
```

- `domain`: models, conversations, limits, keys. No I/O, no async, no outside libraries.
- `application`: the use cases (chat, keys, status) and the ports they need.
- `adapters`: everything that touches the world. They depend inward, never on each other's internals.
- `bootstrap.rs`: the only place that knows every concrete type.

## Rules that matter

| Rule | How |
|---|---|
| Paid keys on this PC are never used | Tools start with an allow-list of environment variables |
| A pay-per-use login is refused | Claude and Codex must report a plan before a request is sent |
| OpenCode and Kimi stay on subscriptions | Only `opencode-go/*` by default, and only Kimi's `kimi-code/*` models |
| No usage reading, no request | If Claude's or Codex's usage cannot be read, the request is refused |
| Each app has its own optional cap | Tokens in a rolling 5 hours and a rolling week |
| A cancelled request stops costing | The whole process tree is killed when an app disconnects |
| A failed request is not repeated | Errors carry `x-should-retry: false`, which official OpenAI clients obey |
| Usage is never counted twice or lost | One server per home folder, and usage is saved before the app sees the end |
| Websites cannot reach it through the browser | Requests must be addressed to `127.0.0.1` or `localhost`, and need a key |

## What testing the real tools showed

Checked on 2026-12-23 against a fake model on the same PC, so these checks spent no plan usage:
Claude Code 2.1.302, Codex 0.180.0, OpenCode 1.19.6, Kimi Code 2.10.2.

- **Claude Code reads files named with `@path` in a message, even with every tool off.**
  Blocked twice: attachments are disabled, and reading is denied.
- Claude Code reports plan usage through a `get_usage` request without calling a model.
- Codex keeps a patch tool with the shell off. Its read-only sandbox refused both write attempts.
- OpenCode includes `~/.claude/CLAUDE.md` in prompts unless told not to, and sometimes
  does not exit after answering, so plankey stops it at its "finished" event.
- OpenCode's own `{file:...}` and `{env:...}` shortcuts are not expanded inside an app's text.
- Windows keeps a folder locked for a moment after a tool has ended, so deleting it is retried.
  Folders left by a crash are deleted at the next start.
- Kimi Code expands `${name}` in agent files, so that sequence is broken up on the way in
  and restored on the way out. It does not report tokens, so those are estimated.

Also on 2026-12-23, one real question went through the released 0.1.0 program to Claude Haiku
on a Pro plan. The answer was right, its 598 tokens were counted, and it took 10 seconds,
including the first reading of the plan's limits.

Not checked: a real model's answer through Codex, OpenCode or Kimi Code, and the plan usage of
a signed-in Codex, whose format comes from Codex's own description of its interface.
