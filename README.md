# AI-Interact

**A live, local window into what Claude Code remembers and does.** AI-Interact draws your Claude Code memory
(memory files, `CLAUDE.md` rules, sessions) as a living 3D brain, shows one pixel-art face per running session
in a corner of your screen, and can run your own code checks (gitleaks, ruff, cargo-audit…) on what the
sessions touched. Codex sessions can show their faces too. Everything stays on your machine.

![AI-Interact demo](docs/media/ai-interact-demo.gif)

Full demo video (about one minute): [docs/media/ai-interact-demo.mp4](docs/media/ai-interact-demo.mp4).

AI-Interact is the **final version** of [ai-brain-visualizer](https://github.com/Mr-Aurevo-X/ai-brain-visualizer)
and [Memory Core](https://github.com/Mr-Aurevo-X/Memory-Core): everything both of them did, in one app,
finished and pushed further.

> **Windows** is the supported platform. **Linux and macOS**: no build is provided, but
> [AI-SETUP.md](AI-SETUP.md#linux-and-macos-unofficial-port-it-with-your-assistant) has one prompt each that
> tells your AI assistant exactly what to adapt and how to build it. See [Linux and macOS](#linux-and-macos).
>
> **Source only.** There is no ready-made `.exe`, installer or release to download. You build it yourself
> (about 10 minutes the first time), and you are free to change it for your own needs. There is no update
> check either: your copy stays exactly as you built it. If you prefer to let an AI assistant do the setup,
> every step has a copy-paste prompt in [AI-SETUP.md](AI-SETUP.md).

---

## Contents

1. [What you get](#what-you-get)
2. [What it reads and writes](#what-it-reads-and-writes)
3. [Requirements](#requirements)
4. [Build it](#build-it)
5. [Two ways to run it: app or browser](#two-ways-to-run-it-app-or-browser)
6. [First launch, step by step](#first-launch-step-by-step)
7. [The hooks](#the-hooks)
8. [Code folders](#code-folders)
9. [Brain styles](#brain-styles)
10. [Faces](#faces)
11. [The corner window and shortcuts](#the-corner-window-and-shortcuts)
12. [Tools: gitleaks, ruff, cargo-audit and your own](#tools-gitleaks-ruff-cargo-audit-and-your-own)
13. [Every setting](#every-setting)
14. [Command line](#command-line)
15. [Coming from Memory Core](#coming-from-memory-core)
16. [Privacy and network](#privacy-and-network)
17. [Troubleshooting](#troubleshooting)
18. [Uninstall](#uninstall)
19. [Set it up with an AI assistant](#set-it-up-with-an-ai-assistant)
20. [Linux and macOS](#linux-and-macos)
21. [Development](#development)
22. [Support the project](#support-the-project)
23. [License](#license)

---

## What you get

**Full window (inspection mode).**

- **The brain.** Your code folders grow the brain: every folder becomes a branch, every file a point. When a
  session reads or writes a file, the matching spot lights up and the activity travels to it.
- **The spine.** One vertebra per project that Claude Code has memory for. Click a vertebra to dive into that
  project's galaxy (its memories); **Esc** or **← Overview** brings you back.
- **The memory (hippocampus).** Memory files and `CLAUDE.md` rings. Memories that Claude Code loads into a
  session flash when they are recalled.
- **Side panel.** Three tabs:
  - **Activity**: what the AI is doing right now, files written today, live sessions with their context
    gauge (how full each session's context window is);
  - **Memory**: search ("What would Claude recall?"), latest memories;
  - **Code**: folders, files, lines of code, languages, disk size of your code folders.
- **Memory health** (menu ⚙): broken links, orphan memories, duplicates, paths that no longer exist,
  memories never recalled.
- **Zen**: hides everything but the visual (**Esc** to leave).

**Corner window (compact mode).** A small always-on-top window in a corner of the screen, with two modes:

- **Faces**: one pixel-art face per live session, with the project name, the agent (Claude or Codex) and what
  the session is doing (thinking, reading, writing, running a command, waiting for you, done, error…). A small
  satellite orbits the face for each sub-agent the session runs.
- **Brain**: a small live brain.

**Tools.** Run command-line checkers you already have (gitleaks for secrets, ruff for Python, cargo-audit for
Rust dependencies, or any tool you declare) on the files a session touched, on one folder or on all your code
folders. A console shows the progress live, and the report is saved with its path ready to hand to an AI.

**Tray icon.** Show / Hide, Open in browser, Click-through, Launch at startup, hooks, Quit.

---

## What it reads and writes

| | What | How |
|---|---|---|
| **Reads** | `~/.claude/projects/**` | Memory files. From session transcripts: paths, timestamps, session and tool ids, session titles, model name and token counts. **Never message content.** |
| **Reads** | `CLAUDE.md` files loaded by Claude Code | To draw the rule rings. |
| **Reads** | Your code folders | File names, sizes and line counts. Never sent anywhere. |
| **Writes** | `%LOCALAPPDATA%\AI-Interact\` | Its own data: `settings.json`, `events.jsonl`, `backups\`, `bin\`, `reports\`, `gitleaks.toml`, and `diagnostic.jsonl` if you turn the [diagnostic trace](SECURITY.md#hardening) on. |
| **Writes** | `~/.claude/settings.json` | **Only** when you press Install / Repair / Remove hooks, and always after a backup in `%LOCALAPPDATA%\AI-Interact\backups\`. |

Your memories, your `CLAUDE.md` files and your code are **never modified**.

---

## Requirements

- **Windows 10 or 11, 64-bit.** For Linux and macOS, see [Linux and macOS](#linux-and-macos).
- **[Claude Code](https://docs.claude.com/en/docs/claude-code/overview)**, whose memory and sessions
  AI-Interact shows.
- **Microsoft Edge WebView2 Runtime** (already there on Windows 11 and on up-to-date Windows 10).
- **[Git](https://git-scm.com/download/win)** to clone the repository.
- **[Rust](https://rustup.rs/)**, stable, MSVC toolchain (the default of `rustup` on Windows).
- **Microsoft C++ Build Tools** ("Desktop development with C++"), see the
  [Tauri prerequisites for Windows](https://v2.tauri.app/start/prerequisites/).
- **Tauri CLI v2**: `cargo install tauri-cli --version "^2" --locked`
- Optional: **[Node.js](https://nodejs.org/) 22 or later**, only to run the JavaScript tests.
- Optional, for the Tools page: the tools themselves, for example
  [gitleaks](https://github.com/gitleaks/gitleaks), [ruff](https://docs.astral.sh/ruff/) or
  [cargo-audit](https://crates.io/crates/cargo-audit). AI-Interact never downloads them for you.

Check what you have in PowerShell:

```powershell
git --version
cargo --version
cargo tauri --version
node --version   # optional
```

---

## Build it

```powershell
git clone https://github.com/Mr-Aurevo-X/AI-Interact.git
cd AI-Interact
cargo build --release -p memcore-hook
cargo tauri build
```

The order matters: the first command builds the hook relay, which the second one bundles.

You get:

| File | What it is |
|---|---|
| `target\release\ai-interact.exe` | The app. Runs as is, nothing to install. |
| `target\release\ai-interact-hook.exe` | The hook relay used by Claude Code (see [The hooks](#the-hooks)). |
| `target\release\bundle\nsis\AI-Interact_1.1.0_x64-setup.exe` | An optional installer (per user, Start menu entry). |

Nothing is code-signed: if you run the installer, Windows SmartScreen may ask you to confirm
(**More info → Run anyway**). Running `target\release\ai-interact.exe` directly avoids the installer altogether.

To update later: quit AI-Interact, `git pull`, run the same two build commands, start it again, then press
**Repair hooks** if the button shows it (coming from 1.0.0, it does: the relay changed). What changed: [CHANGELOG.md](CHANGELOG.md).

---

## Two ways to run it: app or browser

Below, `ai-interact` stands for the full path of the program: `target\release\ai-interact.exe` in your clone,
or the installed copy if you used the installer.

| | **App** | **Browser** |
|---|---|---|
| Start | `ai-interact.exe` (double-click, or the Start menu entry if installed) | `ai-interact.exe --browser` |
| Where | Its own window, the corner window and a tray icon | Your default browser at `http://127.0.0.1:3646` |
| Data | Live | Live, the same data |

**As an app.** Start it normally. It opens in compact mode (the corner window) or full mode, and puts an icon
in the notification area (tray). **Ctrl+Alt+I** switches between compact and full.

**In the browser.** `ai-interact --browser` starts AI-Interact without a window and opens
`http://127.0.0.1:3646` in your default browser. Options:

- `--port N`: another port (1-65535), for example `ai-interact --browser --port 3747`;
- `--no-open`: serve the page without opening the browser (open the address yourself).

```powershell
.\target\release\ai-interact.exe --browser
.\target\release\ai-interact.exe --browser --port 3747 --no-open
```

From a running app, the tray item **Open in browser** does the same. Only one AI-Interact runs at a time:
`--browser` while the app already runs asks that app to serve the page. The page is served on `127.0.0.1`
only and refuses requests coming from other websites. Close the tab whenever you like; quit from the tray icon.

Other launch option: `--compact` starts directly in the corner window (used by **Launch at startup**).

---

## First launch, step by step

1. **Start it** (app or browser, see above).
2. **Install the hooks**: in the full window, press **Install hooks** in the top bar (or tray menu
   **Install / Repair / Remove hooks…**). Without hooks you still see your memories, but no live sessions,
   faces or activity. Details: [The hooks](#the-hooks).
3. **Restart your Claude Code sessions** (or open a new one): Claude Code reads its hooks when a session
   starts.
4. **Add a code folder**: menu ⚙ → **Settings…** → **Code folders**, paste a path such as `C:\Projects`,
   press **Add**. The brain grows from it. Details: [Code folders](#code-folders).
5. **Pick a look**: Settings → **Brain style** (Neural, Circuit, Helix, Swarm) and **Theme**.
6. **Pick faces**: menu ⚙ → **Face styles…**. Details: [Faces](#faces).
7. Work with Claude Code as usual and watch.

If you used Memory Core before, step 4 may already be done: see [Coming from Memory Core](#coming-from-memory-core).

---

## The hooks

AI-Interact reads the memory files on its own. The hooks add what only Claude Code knows, live: which session
runs where, which tool it uses on which file, which memories it loads, when it waits for you, its sub-agents.

**Install** (button in the full window's top bar, or the tray menu):

1. backs up `~/.claude/settings.json` to `%LOCALAPPDATA%\AI-Interact\backups\` (timestamped);
2. copies the relay to `%LOCALAPPDATA%\AI-Interact\bin\ai-interact-hook.exe`, a stable place, so the hooks
   keep working when you rebuild or move your clone;
3. adds AI-Interact's own entries for 14 events: `SessionStart`, `SessionEnd`, `InstructionsLoaded`,
   `UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `PostToolUseFailure`, `Stop`, `StopFailure`,
   `Notification`, `PermissionRequest`, `SubagentStart`, `SubagentStop`, `PreCompact`;
4. leaves every other hook alone, and refuses (changing nothing) if `settings.json` is not valid JSON.

The relay reads the event, keeps only a small allow-listed summary (event name, session id, folder, tool name
and tool call id, the path of the file a tool works on, why a session started or a rule was loaded, the kind of
a notification, never its text), sends it to `127.0.0.1:3545`, prints nothing and always exits 0. If the
app is closed or busy, it stops trying after 0.8 second, so it never blocks Claude Code.
**Prompts, commands and file contents are never forwarded.**

The button's label follows the state:

- **Install hooks**: no AI-Interact entry yet;
- **Repair hooks**: entries exist but are stale (relay missing or outdated, an event missing): repairs them in
  place, after a backup. Press it after rebuilding a new version;
- **Remove hooks**: everything is in place; pressing it removes only AI-Interact's entries, after a backup.

You can always restore a copy from the `backups\` folder.

### Codex sessions (optional)

[Codex](https://developers.openai.com/codex) can feed the same relay, so its sessions get faces, a badge with
the agent's name, satellites on the map and activity lines. AI-Interact does not touch Codex's configuration:
you add the hooks yourself.

1. Install the Claude Code hooks first (see above): that puts the relay in `%LOCALAPPDATA%\AI-Interact\bin\`.
2. Create `.codex\hooks.json` in your project, or `%USERPROFILE%\.codex\hooks.json` for every project. If the
   file already exists, add these entries to it:

```json
{
  "hooks": {
    "SessionStart": [{ "hooks": [{ "type": "command", "timeout": 2, "command": "cmd.exe /d /c call \"%LOCALAPPDATA%\\AI-Interact\\bin\\ai-interact-hook.exe\" --agent codex" }] }],
    "UserPromptSubmit": [{ "hooks": [{ "type": "command", "timeout": 2, "command": "cmd.exe /d /c call \"%LOCALAPPDATA%\\AI-Interact\\bin\\ai-interact-hook.exe\" --agent codex" }] }],
    "PreToolUse": [{ "hooks": [{ "type": "command", "timeout": 2, "command": "cmd.exe /d /c call \"%LOCALAPPDATA%\\AI-Interact\\bin\\ai-interact-hook.exe\" --agent codex" }] }],
    "PostToolUse": [{ "hooks": [{ "type": "command", "timeout": 2, "command": "cmd.exe /d /c call \"%LOCALAPPDATA%\\AI-Interact\\bin\\ai-interact-hook.exe\" --agent codex" }] }],
    "PermissionRequest": [{ "hooks": [{ "type": "command", "timeout": 2, "command": "cmd.exe /d /c call \"%LOCALAPPDATA%\\AI-Interact\\bin\\ai-interact-hook.exe\" --agent codex" }] }],
    "Stop": [{ "hooks": [{ "type": "command", "timeout": 2, "command": "cmd.exe /d /c call \"%LOCALAPPDATA%\\AI-Interact\\bin\\ai-interact-hook.exe\" --agent codex" }] }],
    "SessionEnd": [{ "hooks": [{ "type": "command", "timeout": 2, "command": "cmd.exe /d /c call \"%LOCALAPPDATA%\\AI-Interact\\bin\\ai-interact-hook.exe\" --agent codex" }] }]
  }
}
```

3. Codex asks you to review new hooks before it runs them (`/hooks` in its command line), then open a new
   Codex session. See the [Codex hooks documentation](https://developers.openai.com/codex/hooks).

What differs from Claude Code:

- `--agent codex` marks each event as coming from Codex; the same allow-list applies;
- memories, rules and the context gauge are read from Claude Code only;
- Codex often reads files through commands: those reads are not counted;
- a forked Codex session stays hidden until it is used, for up to 15 seconds;
- a session whose end Codex does not report falls asleep, then its face leaves after 12 hours.

To stop, remove these entries from `hooks.json`: the **Remove hooks** button only handles Claude Code.

---

## Code folders

The brain is drawn from the folders you choose. With none, the memory views work and the brain stays empty.

- **Settings**: menu ⚙ → **Settings…** → **Code folders**: paste a path, press **Add**; each folder has a
  remove button. Explorer's "Copy as path" quotes are accepted.
- **Command line**: see [Command line](#command-line).

Rules: an absolute path to an existing folder on a local drive. Refused, with a message: a path that does not
exist, a file, a network share (`\\server\share`) or mapped network drive, a drive root (`E:\`), a folder
inside one already listed, a duplicate. A listed folder that is later deleted stays listed and is skipped until
you remove it.

Folders such as `node_modules`, `target`, `.git`, `.venv`, `dist` and `build` are ignored by the scan.

How the brain is laid out: projects are placed by their real folder, so the shape follows your own tree
(top folder → sub-folders → projects). Projects that live outside your code folders are grouped apart.

---

## Brain styles

Settings → **Brain style**, or menu ⚙ → **Next brain style**:

| Style | Look |
|---|---|
| **Neural** (default) | Glowing fibres and neurons; activity fires along the nerves. |
| **Circuit** | A futuristic 3D printed circuit with constellations; traffic flows in the traces only when the AI acts, to the place it acts on. |
| **Helix** | Neurons around a twisting body that follows your folder tree. |
| **Swarm** | A living particle swarm that gathers where the activity is. |

All four show the same data. Only one 3D view runs at a time, to keep memory use low.
**Theme** (Neon or Soft) changes the colours of the whole interface.

---

## Faces

One face per live session, Claude Code or [Codex](#codex-sessions-optional). Menu ⚙ → **Face styles…** (or the **Faces** tab of the full window):

- six faces: **Blob** (default), **Robot**, **Ghost**, **Cat** (pixel art), **Sphere**, **Minimal**;
- a **default face**, plus **one face per project folder** (all sessions in that folder use it);
- on the Faces board, every live session is a tile named after its session: **drag the tiles** wherever you
  like; positions are kept per project folder.

Each face reacts to its session: idle, think, read, write, run, error, done, wait (it needs you), sleep.
A satellite orbits the face for each running sub-agent.

Optional: Settings → **Notify when a session waits** shows a desktop notification when a session starts
waiting for you and no AI-Interact window has focus.

---

## The corner window and shortcuts

The compact window sits in a screen corner, always on top. Move it by dragging; its position is kept.

| Shortcut (default) | Action |
|---|---|
| **Ctrl+Alt+I** | Compact ⇄ full window. Also the way out of click-through. |
| **Ctrl+Alt+F** | Corner window: Faces ⇄ Brain. |

Tray menu: **Show / Hide**, **Open in browser**, **Click-through** (mouse clicks go through the corner window
to what is behind it), **Launch at startup** (starts in the corner window when you log in),
**Install / Repair / Remove hooks…**, **Quit**.

To change a shortcut, quit AI-Interact, edit `%LOCALAPPDATA%\AI-Interact\settings.json` (`"shortcut"` and
`"facesShortcut"`, for example `"Ctrl+Shift+F9"`), then start it again. If both are the same key,
compact/full wins.

---

## Tools: gitleaks, ruff, cargo-audit and your own

Menu ⚙ → **Tools…**. One button per tool declared in the settings. Three presets are there from the start:

| Preset | Checks | Runs on |
|---|---|---|
| **gitleaks** | Secrets (keys, tokens, passwords) in files | the files of a session, one folder, all folders |
| **ruff** | Python lint | the files of a session, one folder, all folders |
| **cargo-audit** | Known vulnerabilities in Rust dependencies (`Cargo.lock`) | one folder, all folders |

Install the tools yourself and make sure they are on your `PATH` (`gitleaks version`, `ruff --version`,
`cargo audit --version`). A tool that is not installed ends its run with "run failed".

**Scopes** (what a run covers):

- **Files of the session**: the files a session touched (and, if the tool has "Run when the session ends",
  automatically when a session ends);
- **Folder**: one code folder;
- **All code folders**;
- **Run** (once, no folder): a single run, for tools that scan a whole tree by themselves.

**While it runs**, a console opens at the bottom of the Tools page: one card per run with a progress bar, the
number of files read, the file being read (gitleaks), the elapsed time and a **Stop** button. At the end it
prints the result and the **report path**, with a **Copy path** button: paste that path to Claude (or any
assistant) and ask it to go through the findings. The console folds away on its own about 20 seconds after
the last run ends.

**Reports** are saved in `%LOCALAPPDATA%\AI-Interact\reports\` as JSON. Click a finding to open the file at
its line (VS Code if `code` is on the `PATH`, else the default program). Files with findings glow red in the
brain, and the menu badge counts them. Delete one report with its **×**, or all of them with **Clear all**
(click twice to confirm).

**gitleaks** gets a built-in configuration that skips build and dependency folders (`node_modules`,
`target`, `.venv`, `dist`, `build`, `.git`…) and files over 5 MB, so a large tree scans in seconds or minutes
instead of timing out (time limit: 10 minutes). Its findings keep the file, the line and the rule only:
**the secret value is never stored or displayed** (it runs with `--redact`).

**Your own tools.** On the Tools page, **Add a tool**: name, command, arguments (one per line), report format,
scopes, time limit. Arguments may use `{target}` (one folder), `{targets}` (the list of files) and `{root}`
(the code folder). Commands are started directly, **never through a shell**, and killed at their time limit.

**Import tools from a JSON file…** (Tools page): a file holding a list of tools in the same shape as in
`settings.json`. Tools with the same id are replaced, the others are added; the list is shown for you to check
before anything is saved.

Tools come **only** from your settings: AI-Interact never runs anything found inside a scanned project.

---

## Every setting

Menu ⚙ → **Settings…**:

| Setting | Values | What it does |
|---|---|---|
| **Language** | English, Français | Interface language. |
| **Theme** | Neon, Soft | Colours of the whole interface. |
| **Brain style** | Neural, Circuit, Helix, Swarm | See [Brain styles](#brain-styles). |
| **Context limit** | Auto, 200k, 1M | Size used for the context gauge of each session. Auto uses the session's model, or the size at which Claude Code last compacted it. |
| **Notify when a session waits** | on / off | Desktop notification when a session needs you. |
| **Code folders** | paths | Folders that grow the brain. |
| **Mascot** | None, robot, custom file | A small mascot at the base of the brain that hops on activity. A custom file is a png, gif, svg, webp or a JSON pixel sprite (see `ui/mascots/robot.json`), 2 MB at most. |
| **Memories shown** | types, projects | Anything unchecked disappears from the map and the results, and stays hidden at the next launch. **Show all** resets it. |

Tools are set on the Tools page (menu ⚙ → **Tools…**). Kept in `%LOCALAPPDATA%\AI-Interact\settings.json`
only (no screen for them): `shortcut`, `facesShortcut`.

To add your own mascot to the list for everyone who builds your copy, drop a JSON sprite in `ui/mascots/`:
its file name becomes its name in Settings.

---

## Command line

`ai-interact.exe` is a Windows (GUI) program. In PowerShell, use `Start-Process -Wait` so the output is
complete:

```powershell
$ai = "C:\Projects\AI-Interact\target\release\ai-interact.exe"   # your path
Start-Process $ai -ArgumentList 'roots','list' -Wait -NoNewWindow
Start-Process $ai -ArgumentList 'roots','add','"C:\Projects\my-app"' -Wait -NoNewWindow
Start-Process $ai -ArgumentList 'roots','remove','"C:\Projects\my-app"' -Wait -NoNewWindow
```

| Command | What it does |
|---|---|
| `ai-interact roots list` | Lists the code folders. |
| `ai-interact roots add <path>` | Adds a code folder (same rules as Settings). |
| `ai-interact roots remove <path>` | Removes one. |
| `ai-interact --browser [--port N] [--no-open]` | Browser mode. |
| `ai-interact --compact` | Starts in the corner window. |

A running app reloads the list at once. Exit codes: 0 done, 1 refused, 2 usage error.

---

## Coming from Memory Core

AI-Interact installs **next to** Memory Core, never over it: different program, data folder
(`%LOCALAPPDATA%\AI-Interact`), ports (3545 / 3646 instead of 3535 / 3636), shortcut and hook entries.

On its first launch, if Memory Core's data folder (`%LOCALAPPDATA%\MemoryCore`) exists, AI-Interact copies
these settings from it, once, read-only: code folders, hidden projects, nicknames, corner window position,
mascot. Memory Core's files and hooks are never touched.

When you are happy with AI-Interact, remove Memory Core's hooks from Memory Core itself, then uninstall it.

---

## Privacy and network

**100 % local.** No account, no telemetry, no update check, no download, no connection outside your machine.

| Port (loopback `127.0.0.1` only) | What | When |
|---|---|---|
| 3545 | Hook receiver: events from the relay, settings reload from the command line | While AI-Interact runs |
| 3646 (or `--port`) | Browser mode page | Only in browser mode |

Details and hardening: [SECURITY.md](SECURITY.md).

---

## Troubleshooting

| Symptom | Fix |
|---|---|
| No faces, no live activity | Install the hooks, then start a **new** Claude Code session. If the button says **Repair hooks**, press it. |
| No face for a Codex session | Check `hooks.json` ([Codex sessions](#codex-sessions-optional)), approve the hooks in Codex, then open a new session. |
| Hooks worked, then stopped after a rebuild | Press **Repair hooks** (refreshes the relay copy in `bin\`). |
| The brain is empty | Add a code folder (Settings → Code folders). |
| The browser page does not load | Another program may use port 3646: try `--browser --port 3747`. |
| A tool run ends with "run failed" | Install it and check it runs from a new PowerShell window (`gitleaks version`…). |
| A run ends with "timed out" | Scan one folder instead of all, or raise the tool's time limit on the Tools page. |
| The window vanished | It is hidden in the tray: click the tray icon, or press **Ctrl+Alt+I**. |
| Clicks go through the corner window | Click-through is on: press **Ctrl+Alt+I**, or untick it in the tray menu. |
| `cargo tauri build` fails on `ai-interact-hook.exe` | Run `cargo build --release -p memcore-hook` first. |
| SmartScreen blocks the installer | **More info → Run anyway** (the build is not signed), or run `target\release\ai-interact.exe` directly. |

---

## Uninstall

1. **Remove the hooks** first: **Remove hooks** button (press **Repair hooks** first if that is what it
   shows), or the tray menu. A backup of `settings.json` is made. If you added the Codex hooks, remove them
   from its `hooks.json` yourself.
2. Untick **Launch at startup** in the tray menu.
3. Quit AI-Interact (tray → **Quit**).
4. If you used the installer: Windows Settings → Apps → AI-Interact → Uninstall.
   Otherwise just delete your clone.
5. Optional: delete `%LOCALAPPDATA%\AI-Interact\` (settings, event log, reports, backups, relay copy).

---

## Set it up with an AI assistant

[AI-SETUP.md](AI-SETUP.md) has one copy-paste prompt per step (build, run as an app, run in the browser,
hooks, code folders, faces, tools, reading a report, uninstall). Each prompt says exactly what to do and what
the assistant must not touch.

---

## Linux and macOS

AI-Interact is built and tested on Windows. It is a Tauri v2 app, and Tauri runs on Linux and macOS too:
most of the code already has non-Windows branches, and what is left is a short, known list. Rather than ship
an untested build, the repository gives you **one prompt per system** in
[AI-SETUP.md](AI-SETUP.md#linux-and-macos-unofficial-port-it-with-your-assistant) (prompt 10 for Linux,
11 for macOS) that tells your AI assistant what to install, what to change and how to build:

| Point | Windows today | Linux | macOS |
|---|---|---|---|
| Data folder | `%LOCALAPPDATA%\AI-Interact` | `~/.local/share/ai-interact` | `~/Library/Application Support/AI-Interact` |
| Package | NSIS installer | `.deb` / AppImage, or the bare binary | `.app` / `.dmg` |
| Stopping a tool run | ends the whole process tree | process group | process group |
| Open a finding in VS Code | `code.cmd` | `code` | `code` |
| "Paths that no longer exist" check | local drives only | absolute paths, network mounts skipped | absolute paths, network shares skipped |
| Transparent corner window | yes | needs a compositor | needs `macOSPrivateApi` |
| Tray icon | yes | AppIndicator (GNOME: extension) | menu bar |
| Global shortcuts | yes | X11; Wayland may block them | may need Accessibility access |

The hook relay, the hooks install, browser mode, the tools and the whole interface are the same everywhere.
If your port works, an issue or a pull request with what you changed is welcome.

---

## Development

On a fresh clone, build the hook relay once before anything else: the app bundles
`target\release\ai-interact-hook.exe`, and without it `cargo test` fails in the build script of `ai-interact`
before running a single test.

```powershell
cargo build --release -p memcore-hook
cargo test --workspace
node --test tests/js/*.test.mjs
cargo tauri dev
```

On Node 24, list the test files (`tests/js/*.test.mjs`) as above: the folder form fails.

Layout:

| Folder | What |
|---|---|
| `crates/memcore-core` | Pure logic: memory graph, health, code tree, events, tools and reports. |
| `crates/memcore-hook` | The hook relay (`ai-interact-hook.exe`). |
| `src-tauri` | The Tauri app: windows, tray, hooks install, live state, browser mode, tool runner. |
| `ui/` | Vanilla JavaScript and three.js (vendored); the only folder bundled in the app. |
| `tests/js/` | JavaScript tests. |

It is yours to change: new faces (`ui/faces/`), new brain styles (`ui/engine/`), new tool formats
(`crates/memcore-core/src/tools.rs`).

---

## Support the project

AI-Interact is free and will stay free. If it is useful to you:

- **Crypto donations**: addresses on [my GitHub profile](https://github.com/Mr-Aurevo-X#user-content-support);
- **Discord**: [Mr-Aurevo-X](https://discord.com/users/406891052516114442) for questions and ideas;
- a ⭐ on the repository helps others find it.

---

## License

[GPL-3.0-or-later](LICENSE). Copyright (C) 2026 Mr-Aurevo-X. Third-party components:
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md). Security reports: [SECURITY.md](SECURITY.md).
