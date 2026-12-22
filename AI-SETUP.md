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

### Codex sessions (optional)

```text
Connect Codex to AI-Interact (https://github.com/Mr-Aurevo-X/AI-Interact) on this Windows PC.
1. Check that %LOCALAPPDATA%\AI-Interact\bin\ai-interact-hook.exe exists. If not, stop: the Claude Code hooks
   must be installed from the app first (prompt 4).
2. Read the section "Codex sessions (optional)" of the README and show me the entries it gives.
3. Ask me: this project only (<project>\.codex\hooks.json) or every project (%USERPROFILE%\.codex\hooks.json)?
   If the file exists, copy it next to itself with the date in its name, then add the entries without changing
   the others. Show me the result before writing it.
4. Tell me to review the new hooks in Codex (/hooks in its command line) and to open a new Codex session.
Rules: change no other Codex setting, never approve the hooks for me, never touch ~/.claude/settings.json.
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

---

## Linux and macOS (unofficial: port it with your assistant)

AI-Interact is built and tested on Windows only. Tauri v2 runs on Linux and macOS, and most of the code
already has non-Windows branches, so a port is mostly a matter of the points listed in the prompts below.
Nobody has tested these ports yet: expect a few build or behaviour fixes, and share what works (an issue or a
pull request) if you like.

### 10. Port and build on Linux

```text
Port AI-Interact (https://github.com/Mr-Aurevo-X/AI-Interact) to this Linux PC and build it. It is a Tauri v2
app (Rust + vanilla JS) written for Windows; the goal is a working local build for me, not a pull request.
1. Requirements: check and list what is missing, ask me before installing anything: rustup (stable), the
   Tauri CLI v2 (cargo install tauri-cli --version "^2" --locked), and the Tauri v2 Linux prerequisites
   for my distribution (https://v2.tauri.app/start/prerequisites/): webkit2gtk-4.1, libayatana-appindicator3
   (tray icon), librsvg2, build tools, OpenSSL dev files, libxdo dev files.
2. Clone the repository into <~/src/AI-Interact> (ask first if that folder exists).
3. Make these changes, one small commit each, and show me each diff before committing:
   a. Data folder (src-tauri/src/live.rs, the function that builds the data path from LOCALAPPDATA):
      on non-Windows use $XDG_DATA_HOME/ai-interact, falling back to ~/.local/share/ai-interact. Keep
      Windows unchanged. Do the same for the Memory Core import path just below it
      (~/.local/share/memorycore), or skip the import when that folder does not exist.
   b. Bundle targets (src-tauri/tauri.conf.json, bundle.targets is ["nsis"]): use ["deb", "appimage"],
      or leave bundling off and run the binary directly.
   c. Tool runner (crates/memcore-core/src/toolrun.rs, kill_tree): on Unix, start each tool in its own
      process group (std::os::unix::process::CommandExt::process_group(0)) and on stop/timeout kill the
      whole group (kill -TERM then -KILL on the negative pgid, via libc or nix), so child processes die too.
   d. "Open the finding in VS Code" (src-tauri/src/tools.rs looks for code.cmd on the PATH): also look for
      a plain `code` executable on non-Windows.
   e. Memory health "paths that no longer exist" (is_local_disk and drive_is_local in src-tauri/src/live.rs,
      is_local_disk_path in src-tauri/src/commands.rs): on non-Windows treat absolute paths as local, but
      skip paths under network mounts if you can detect them (e.g. /proc/mounts types nfs, cifs, smb3, sshfs).
4. Build: cargo build --release -p memcore-hook, then cargo tauri build (or cargo build --release -p
   ai-interact if bundling is off). Run cargo test --workspace and node --test tests/js/*.test.mjs; tests
   that only fail because they use Windows paths may be marked #[cfg(windows)], tell me which ones.
5. Start target/release/ai-interact and tell me what to check: tray icon (GNOME needs the AppIndicator
   extension), corner window transparency (needs a compositor), global shortcuts Ctrl+Alt+I / Ctrl+Alt+F
   (may not work on Wayland: try an X11 session or change the keys in settings.json), browser mode
   (ai-interact --browser, then http://127.0.0.1:3646).
Rules: keep the app 100 % local (no new network calls). It may write only to its data folder and, through its
own "Install hooks" button, to ~/.claude/settings.json after a backup; never edit ~/.claude/settings.json
yourself and never touch ~/.claude/projects or CLAUDE.md files. Do not push or open anything on GitHub.
```

### 11. Port and build on macOS

```text
Port AI-Interact (https://github.com/Mr-Aurevo-X/AI-Interact) to this Mac and build it. It is a Tauri v2 app
(Rust + vanilla JS) written for Windows; the goal is a working local build for me, not a pull request.
1. Requirements: check and list what is missing, ask me before installing anything: Xcode Command Line
   Tools (xcode-select --install), rustup (stable), the Tauri CLI v2
   (cargo install tauri-cli --version "^2" --locked). See https://v2.tauri.app/start/prerequisites/.
2. Clone the repository into <~/src/AI-Interact> (ask first if that folder exists).
3. Make these changes, one small commit each, and show me each diff before committing:
   a. Data folder (src-tauri/src/live.rs, the function that builds the data path from LOCALAPPDATA):
      on macOS use ~/Library/Application Support/AI-Interact. Keep Windows unchanged. Memory Core import
      path just below it: ~/Library/Application Support/MemoryCore, or skip the import when it is missing.
   b. Bundle targets (src-tauri/tauri.conf.json, bundle.targets is ["nsis"]): use ["app", "dmg"].
   c. Transparent corner window (tauri.conf.json, the "compact" window has transparent: true): add
      "macOSPrivateApi": true under "app" and enable the matching tauri crate feature "macos-private-api"
      in src-tauri/Cargo.toml, or set transparent to false if I prefer not to use private APIs.
   d. Tool runner (crates/memcore-core/src/toolrun.rs, kill_tree): on Unix, start each tool in its own
      process group (std::os::unix::process::CommandExt::process_group(0)) and on stop/timeout kill the
      whole group, so child processes die too.
   e. "Open the finding in VS Code" (src-tauri/src/tools.rs looks for code.cmd): also look for `code`
      (installed from VS Code with "Shell Command: Install 'code' command in PATH").
   f. Memory health "paths that no longer exist" (is_local_disk and drive_is_local in src-tauri/src/live.rs,
      is_local_disk_path in src-tauri/src/commands.rs): on macOS treat absolute paths as local, but skip
      /Volumes/* network shares if you can detect them.
   g. Shortcuts: the defaults Ctrl+Alt+I / Ctrl+Alt+F stay valid; offer me Cmd+Alt variants in settings.json.
4. Build: cargo build --release -p memcore-hook, then cargo tauri build. Run cargo test --workspace and
   node --test tests/js/*.test.mjs; tests that only fail because they use Windows paths may be marked
   #[cfg(windows)], tell me which ones.
5. The app is not signed: tell me how to open it the first time (right-click → Open, or
   xattr -dr com.apple.quarantine on the .app I built myself). Tell me to allow it in System Settings if the
   global shortcuts need Accessibility access. Browser mode: ai-interact --browser, then
   http://127.0.0.1:3646.
Rules: keep the app 100 % local (no new network calls). It may write only to its data folder and, through its
own "Install hooks" button, to ~/.claude/settings.json after a backup; never edit ~/.claude/settings.json
yourself and never touch ~/.claude/projects or CLAUDE.md files. Do not push or open anything on GitHub.
```
