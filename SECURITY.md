# Security policy: AI-Interact

## Scope

AI-Interact is a local Windows desktop app (Tauri v2, Rust, WebView2), distributed as source only. It runs
with normal user rights. There is no server, no account, no telemetry, no update check and no download: it
makes no connection outside the machine.

Local network use, always on `127.0.0.1`:

- `3545`: receiver for the events sent by `ai-interact-hook.exe` (the hook relay for Claude Code and, if you
  add its hooks yourself, Codex) and for the settings reload asked by `ai-interact roots …`;
- `3646` (or the `--port` you give): the page served in browser mode, only while browser mode is on.

Files written: `%LOCALAPPDATA%\AI-Interact\` (settings, event log, backups, relay copy in `bin\`, tool
reports in `reports\`, the generated `gitleaks.toml`) and, only when you install, repair or remove the
hooks, `~/.claude/settings.json` (after a backup). Memory files and `CLAUDE.md` files are read only.

A project folder is written only on a click of yours: a file put back by "Undo what the AI did", a takeover document you confirm in the
Coordination view, or coordination documents you tick for the Recycle Bin. The copy of the memory goes in a new folder you choose.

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
  tool call id, the paths of the files a tool works on, why a session started or a rule was loaded, the kind of a
  notification but never its text). Of a shell command, it keeps fixed words (test, build, install, delete, push…, how it ended, whether
  it can delete many things, whether it only reads) and an opaque key: an HMAC under a random secret of this PC, `relay.salt`.
  Prompts, the text of commands and file contents are never forwarded. It prints nothing
  and always exits 0. It sends an event again only when the receiver clearly refused it, within a time limit.
- **Undo what the AI did** is off. When it is on, the relay keeps the first version of each file an AI changes in a session, under
  `%LOCALAPPDATA%\AI-Interact\undo\` only: 5 MB per file, 300 MB in all, 14 days. These copies are **not encrypted**. Never copied: `.env*`,
  key, certificate and credential files, files that hold a private key, the folders of the AIs, `.git`, links and network places. A password
  typed in an ordinary file is copied with that file. The page sends identifiers, never a path, and what is replaced is saved first.
- **Coordination view** is off. It reads known file names in the folders you named, follows no link and runs nothing written in a
  document. A folder on your forbidden list, or that holds one, is refused. Its list of sensitive items in a text is a help, not a guarantee.
- **Project health** starts only the script you named, with fixed options. The suggestions of a report are shown, never run.
- **Browser mode** serves none of these three, nor "Where was I?", "Go to session" and the copy of the memory.
- **Diagnostic trace** is off. Creating an empty file named `diagnostic.on` in the data folder turns it on for
  30 minutes. `diagnostic.jsonl` then holds times, event names, start sources, tool names, whether a face is
  shown and how many events were refused, never an id, a folder, a file name or any text. Tool names can include
  the names of your MCP servers. The file stays until you delete it.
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
