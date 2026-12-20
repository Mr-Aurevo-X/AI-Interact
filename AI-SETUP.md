# Set up AI-Interact with an AI assistant

Paste one of these prompts into your coding assistant (Claude Code, or any other assistant that can run
commands on your Windows PC). Each prompt stands on its own: it names the repository, says exactly what to do,
and says what the assistant must not do. Replace the example paths in `<angle brackets>` with your own.

Repository: <https://github.com/Mr-Aurevo-X/AI-Interact> (source only: there is no release to download).

In every prompt, `<clone>` is the folder where you cloned the repository, for example `C:\Projects\AI-Interact`.

---

## 1. Check the requirements and build

```text
Build AI-Interact from https://github.com/Mr-Aurevo-X/AI-Interact on this Windows PC. It is source only:
there is no release to download.
1. Check the requirements from its README: Windows 10/11 64-bit, Git, Rust stable with the MSVC toolchain,
   the Microsoft C++ Build Tools (Desktop development with C++), the WebView2 Runtime, and the Tauri CLI v2
   (cargo install tauri-cli --version "^2" --locked). Run git --version, cargo --version and
   cargo tauri --version. Tell me what is missing and ask me before installing anything.
2. Clone the repository into <C:\Projects\AI-Interact> (ask me first if that folder already exists).
3. In the clone run, in this order: cargo build --release -p memcore-hook, then cargo tauri build.
4. Tell me the full paths of target\release\ai-interact.exe and of the installer in
   target\release\bundle\nsis\. Do not run the installer and do not start the app unless I ask.
Rules: change nothing outside the clone. Do not edit ~/.claude/settings.json. Do not push, fork or open
anything on GitHub.
```

## 2. Run it as a desktop app

```text
Start AI-Interact (https://github.com/Mr-Aurevo-X/AI-Interact) as a desktop app.
Use <clone>\target\release\ai-interact.exe. If it does not exist, stop and tell me to build it first
(prompt 1 of AI-SETUP.md). Start it without arguments and without waiting for it to exit.
Then tell me: the tray icon is in the notification area; Ctrl+Alt+I switches between the corner window and
the full window; Ctrl+Alt+F switches the corner window between Faces and Brain.
Rules: do not install, change or remove anything. Do not edit ~/.claude/settings.json.
```

## 3. Run it in the browser

```text
Start AI-Interact (https://github.com/Mr-Aurevo-X/AI-Interact) in browser mode.
Run <clone>\target\release\ai-interact.exe --browser without waiting for it to exit. It serves the interface
on http://127.0.0.1:3646 and opens it in my default browser. If that port is taken, use --port 3747 instead
and give me the address. If the exe does not exist, stop and tell me to build it first (prompt 1).
Rules: do not install, change or remove anything. Do not open the port to other machines.
```

## 4. Install, repair or remove the hooks

```text
Help me with the Claude Code hooks of AI-Interact (https://github.com/Mr-Aurevo-X/AI-Interact).
Do not edit ~/.claude/settings.json yourself: the app does it with a backup.
1. Make sure AI-Interact is running (<clone>\target\release\ai-interact.exe); start it if not.
2. Tell me to open the full window (Ctrl+Alt+I) and press the hooks button in the top bar, or use the tray
   menu "Install / Repair / Remove hooks...". Explain the label: Install hooks = none yet; Repair hooks =
   stale (press it after every rebuild); Remove hooks = all in place, pressing it removes only AI-Interact's
   entries.
3. When I say it is done, read ~/.claude/settings.json (read only) and confirm that the hook entries point to
   %LOCALAPPDATA%\AI-Interact\bin\ai-interact-hook.exe, and list which backup was made in
   %LOCALAPPDATA%\AI-Interact\backups\.
4. Remind me to start a new Claude Code session so the hooks are loaded.
Rules: never write to ~/.claude/settings.json, never delete a backup, never touch hooks of other tools.
```

## 5. Add code folders

```text
Add code folders to AI-Interact (https://github.com/Mr-Aurevo-X/AI-Interact) so its brain is drawn from them.
Folders to add: <C:\Projects> <D:\Work>
Use the command line of <clone>\target\release\ai-interact.exe, one folder at a time, in PowerShell:
  Start-Process "<exe>" -ArgumentList 'roots','add','"<folder>"' -Wait -NoNewWindow
Then run roots list the same way and show me the list. A refusal (missing folder, network drive, drive root,
folder inside one already listed, duplicate) prints a reason: tell me the reason and do not retry another way.
Rules: only use the roots command; do not edit settings.json by hand; change nothing else.
```

## 6. Choose the faces

```text
Help me choose the faces in AI-Interact (https://github.com/Mr-Aurevo-X/AI-Interact). Do not edit any file.
Explain, step by step: open the full window (Ctrl+Alt+I), menu ⚙ → "Face styles...". There are six faces:
Blob (default), Robot, Ghost, Cat, Sphere, Minimal. I can set a default face and one face per project folder;
on the Faces board I can drag the session tiles where I want. Each face shows its session's state (idle,
think, read, write, run, error, done, wait, sleep) and a satellite per sub-agent.
Settings → "Notify when a session waits" adds a desktop notification when a session needs me.
```

## 7. Set up the Tools page (gitleaks, ruff, cargo-audit)

```text
Help me use the Tools page of AI-Interact (https://github.com/Mr-Aurevo-X/AI-Interact).
1. Check which of these are on my PATH: gitleaks version, ruff --version, cargo audit --version.
   For each missing one, tell me the official install method and ask me before installing anything.
2. Explain where the tools are: full window, menu ⚙ → "Tools...". The presets gitleaks, ruff and cargo-audit
   are there already. A run covers the files of a session, one code folder, or all code folders.
3. If I want a custom tool, help me fill "Add a tool": name, command (the exe on my PATH or a full path),
   arguments one per line ({target} = a folder, {targets} = the list of files, {root} = the code folder),
   report format, scopes, timeout in seconds. Commands run without a shell.
Rules: do not edit %LOCALAPPDATA%\AI-Interact\settings.json by hand. Do not run any tool on folders I did
not name.
```

## 8. Read a report

```text
Here is an AI-Interact report path: <%LOCALAPPDATA%\AI-Interact\reports\....json>
Read it (read only). It is JSON with the tool, the scope, the folder and a list of findings (file, line,
rule, message). Group the findings by file, say which ones look real and which look like false positives,
and propose fixes one file at a time. Ask me before changing any file.
For gitleaks findings the secret value is not in the report (it is redacted): open the file at that line to
see what it is, and if it is a real secret, tell me to rotate it; never paste the secret back to me.
Rules: do not delete or edit the report; do not commit or push anything.
```

## 9. Uninstall

```text
Help me remove AI-Interact (https://github.com/Mr-Aurevo-X/AI-Interact) cleanly.
1. Tell me to press "Remove hooks" in its full window (or "Repair hooks" first if that is what it shows), or
   use the tray menu. Do not edit ~/.claude/settings.json yourself. When I say it is done, read it (read only)
   and confirm that no entry mentions ai-interact-hook.
2. Tell me to untick "Launch at startup" in the tray menu, then quit from the tray ("Quit").
3. If I used the installer, tell me to uninstall it from Windows Settings, Apps. Otherwise ask me whether to
   delete the clone folder <clone>, and delete it only if I say yes.
4. Ask me whether to delete %LOCALAPPDATA%\AI-Interact\ (settings, event log, reports, backups). Delete it
   only if I say yes, after listing what is inside.
Rules: never touch ~/.claude/projects or any CLAUDE.md file. Never delete anything I did not confirm.
```
