<p align="center"><img src="assets/plankey-logo.svg" width="128" alt="plankey logo: a tilted key as the bar of the reduced Planck constant"></p>

# plankey

**Use the AI plan you already pay for in any local app that accepts an OpenAI-style key.**

Apps that ask for an API key normally charge you per call, even if you already pay for a plan.
plankey gives them a key that uses your Claude Code, Codex, OpenCode or Kimi Code plan instead,
with usage warnings, a cap for each app, and a choice of model and effort.

- **Good for:** your own scripts and desktop apps that work with text and can wait a few seconds.
- **Not for:** websites and cloud services, which cannot reach your PC, or sharing your plan with
  other people.

plankey runs the official tools you are signed in to. It never sees your password or token.
The providers have their own rules, and personal use with Claude is a grey area:
see [What the providers allow](#what-the-providers-allow).

## Start

1. Install and sign in to the tools you want to use: `claude`, `codex`, `opencode`, `kimi`.
2. Create a key for your app. It is shown once.

   ```powershell
   plankey key create my-app
   ```

3. Start plankey and leave it running.

   ```powershell
   plankey serve
   ```

Plans, usage and warnings are at <http://127.0.0.1:8787/>, or in the terminal with `plankey status`.

To build plankey yourself you need [Rust](https://rustup.rs):

```powershell
cargo install --path . --target-dir "$env:TEMP\plankey-build"
```

The short build folder avoids a Windows error (LNK1104) when the project is deep inside other folders.

## Connect an app

Any app that lets you change the OpenAI address works:

| Setting | Value |
|---|---|
| Address (base URL) | `http://127.0.0.1:8787/v1` |
| Key | the `sk-local-...` you created |
| Model | `tool/model`, or `tool/model@effort` |

| Tool | Example models |
|---|---|
| Claude Code | `claude/sonnet`, `claude/opus`, `claude/haiku` |
| Codex | `codex/gpt-6.2-sol` |
| OpenCode | `opencode/opencode-go/kimi-k3` |
| Kimi Code | `kimi/k3`, `kimi/kimi-for-coding` |

Efforts are `low`, `medium`, `high`, `xhigh` and `max`; not every model has all of them.
An app can also send `reasoning_effort`. `GET /v1/models` lists what your tools offer.

```python
from openai import OpenAI

client = OpenAI(base_url="http://127.0.0.1:8787/v1", api_key="sk-local-...")
answer = client.chat.completions.create(
    model="claude/sonnet@low",
    messages=[{"role": "user", "content": "Say hi"}],
)
print(answer.choices[0].message.content)
```

## Limits

- **Your plan.** For Claude and Codex, plankey reads how much is used without asking a model.
  It warns at 70% and 90% and stops at 95%. If it cannot read the usage, it does not send the request.
- **Each app.** A key can have its own cap in tokens:

  ```powershell
  plankey key create my-app --cap-5h 200000 --cap-week 1000000
  ```

  OpenCode and Kimi Code do not say how much of their plan is used, so a cap is the only limit there.
- **Warnings** appear on the status page, in the terminal running `plankey serve`, and in the
  `x-plankey-warning` header of each answer.

Usage is read at most once a minute and a request is counted when it ends, so a limit can be
passed slightly. That is why the plan stops at 95% and not at 100%.

`plankey key list` shows your keys and `plankey key revoke my-app` turns one off at once.

## Settings

Optional, in `config.toml` in the `.plankey` folder of your home folder. These are the defaults:

```toml
port = 8787
warn_at = [70, 90]
stop_at = 95
timeout_seconds = 600
max_parallel = 3

# OpenCode logins that apps may use. Others can charge per request.
opencode_providers = ["opencode-go"]

# Only for tools that are not on the PATH.
[tools]
# codex = 'C:\path\to\codex.exe'
```

## Safety

- Only this PC can connect, and every request needs a key. The status page needs no key, so
  anyone using this PC can see app names and usage there.
- Apps only get text back. The tools run without permission to run commands or change files,
  in an empty folder that is deleted afterwards.
- Paid API keys on your PC are hidden from the tools, and a pay-per-use login in Claude Code or
  Codex is refused, so a request cannot turn into a bill by accident.
- Keys are saved only as fingerprints. plankey never saves messages; it saves token counts.

## Good to know

- **Slower than a real API.** A tool has to start for every request: about 3 to 5 seconds for
  Claude Code, Codex and Kimi Code, and 10 for OpenCode, plus the model's own time.
- **Text only.** Images, tool calls and forced JSON formats are refused. `temperature`,
  `max_tokens`, `stop` and similar settings are ignored, because the tools do not have them.
- **The tools add things of their own to a prompt:** the date, your operating system and folder
  paths, which can contain your user name. Claude Code probably also adds your account's email
  address. Codex adds your global `AGENTS.md` and its own long instructions, which use up plan.
- **OpenCode and Kimi Code keep a history** of these conversations in their own folders, and
  OpenCode Go can fall back to paid credit if you turned on "Use balance" there.
- Kimi Code does not report tokens, so its numbers are estimates.

## What the providers allow

Read on 2026-12-23. Rules change, so check them before relying on this.

- **Claude:** scripts that run Claude Code [use your plan's limits](https://support.claude.com/en/articles/15036540-use-the-claude-agent-sdk-with-your-claude-plan).
  Other developers [may not route their users' requests through plan logins](https://code.claude.com/docs/en/legal-and-compliance).
  A personal tool on your own PC is not mentioned. Ask Anthropic before giving the Claude part to others.
- **Codex:** OpenAI [lets open-source, local apps use a person's ChatGPT plan](https://developers.openai.com/siwc/token-sharing-open-source).
  Paid or hosted apps must apply.
- **Kimi:** members [already get an API key](https://www.kimi.com/en/help/kimi-code/membership-guide) for coding tools.
  For your own product, Kimi points to its paid platform.

Never run plankey as a service for other people. Each person needs their own plan on their own PC.

## Development

```powershell
cargo test
cargo clippy --all-targets -- -D warnings
```

The tests use pretend tools and never call a model. [docs/design.md](docs/design.md) explains the
structure; `tests/architecture.rs` fails if a dependency points the wrong way.

## License

[GNU General Public License v3.0](LICENSE)
