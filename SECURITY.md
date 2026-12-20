# Security policy: AI-Interact

## Scope

AI-Interact is a local Windows desktop app (Tauri v2, Rust, WebView2), distributed as source only. It runs
with normal user rights. There is no server, no account, no telemetry, no update check and no download: it
makes no connection outside the machine.

Local network use, always on `127.0.0.1`:

- `3545`: receiver for the events sent by `ai-interact-hook.exe` (the Claude Code hook relay) and for the
  settings reload asked by `ai-interact roots …`;
- `3646` (or the `--port` you give): the page served in browser mode, only while browser mode is on.

Files written: `%LOCALAPPDATA%\AI-Interact\` (settings, event log, backups, relay copy in `bin\`, tool
reports in `reports\`, the generated `gitleaks.toml`) and, only when you install, repair or remove the
hooks, `~/.claude/settings.json` (after a backup). Memory files, `CLAUDE.md` files and code folders are read
only.

Covered: the source in <https://github.com/Mr-Aurevo-X/AI-Interact> and builds made from it unchanged.
Modified copies are not covered.

## Reporting

Please report security problems **privately** with a GitHub Security Advisory:
<https://github.com/Mr-Aurevo-X/AI-Interact/security/advisories/new>, or by e-mail to `Mr-Aurevo-X@pm.me`.

Do not open a public issue with exploit details. This is a one-person project: expect a first answer within a
few weeks.

## Hardening

- **Browser mode** binds `127.0.0.1` only. Every request needs a `Host` of `127.0.0.1:<port>` or
  `localhost:<port>` (against DNS rebinding); a request with an `Origin` must come from that same origin;
  `POST` needs `Content-Type: application/json`; on `/api/*`, a `Sec-Fetch-Site` header, when sent, must be
  `same-origin`. Only an allow-list of app commands is reachable.
- **Hook receiver** binds `127.0.0.1` only and refuses any request that carries an `Origin` header (that is,
  from a web page) or a `Host` other than the loopback address and its port.
- **Hook relay** keeps only an allow-listed summary of each event (event name, session id, folder, tool name,
  the path of the file a tool works on, the short text of a notification). Prompts, commands and file
  contents are never forwarded. It prints nothing and always exits 0.
- **Hook install** changes only AI-Interact's own entries in `~/.claude/settings.json`, after a backup, and
  refuses to touch a file that is not valid JSON.
- **Session transcripts**: only paths, timestamps, session and tool ids, session titles, model names and token
  counts are read, never message content.
- **External tools** (Tools page) are declared only in the app's own settings, never read from a scanned
  project. They are started directly, without a shell, with a time limit, and can be stopped (the whole
  process tree is ended). Their reports are written only under `%LOCALAPPDATA%\AI-Interact\reports\`.
  gitleaks runs with `--redact`, and only the file, line and rule of a finding are kept: secret values are
  never stored or shown. Importing tools from a JSON file shows every command for confirmation first.
- **Interface** is loaded from the app itself, under a Content Security Policy that blocks remote scripts;
  the app window cannot navigate away from it.
- **Mascot files**: png, gif, svg, webp or json only, 2 MB at most; images are shown as data URLs, never run.
