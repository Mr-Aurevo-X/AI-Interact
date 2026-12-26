# Changelog

## 2.0.0

The biggest update so far. AI-Interact no longer only shows what your AI sessions do: it helps you check their work, take it back,
pass it on, and run a job shared by several AIs. The number goes to 2 because three brain styles are gone, the hook relay
changed, and the app can now write in a project folder, only when you click (see "Before you update").

### Added

**Checking what an AI says**

- **Really done?** When a session says it has finished, its card tells whether tests, builds and checks were seen, whether they
  passed, and whether files changed after them.
- **Going in circles**: a session that repeats the same command, fails the same way or rewrites the same file is pointed out.
- **Careful!** A warning when a session runs a command that can delete many things, sends something online, writes outside its
  project or changes the settings of an AI. One switch per kind. It never blocks the AI.
- **Are my rules followed?** Pick rules (send nothing online, run the tests, never touch this folder...) and see for each open
  session: followed so far, not followed, or cannot tell.
- **Same file**: a badge when two sessions edited the same file less than 30 minutes apart.

**Taking back and picking up again**

- **Undo what the AI did**: put back one file, or all the files of a session, as they were before the AI. Off until you turn it on.
- **Where was I?** Project by project, what the sessions changed last and what is left to check.
- **Hand over**: a message ready to copy, to carry the work of a session to another AI.
- **Go to session**: opens a Claude session in the Claude app. A session that waits says what it wants.

**Several AIs on one job: the Coordination view** (off until you turn it on)

- **Start a coordination**: describe the job once, choose the AIs, their roles and the level, copy the first message.
- **Cards**: who does what, how many tasks are finished, what waits for your decision, and the short message to pass on.
- **What needs a look**: a report with no follow-up recorded, two AIs on the same files, a mission without news. Optional notifications.
- **Go on or hand over**: a takeover document, shown and corrected before it is created. An existing one is never replaced.
- **Closing and clean-up**: what still stands in the way, then the documents you tick go to the Recycle Bin.
- **Detailed view**: agents, missions, reserved files, and the reserved files that changed.
- It starts no AI, sends nothing and never says who changed a file unless that AI announced it.

**Memory**

- **Map**: the same memories without 3D, one bubble per project, or a list to sort. It takes over when 3D cannot be drawn.
- Act on a memory from its card: correct it, merge it, or say that it is out of date. The app writes the message, not the memory.
- **Sort the memory**: memories never read again, five at a time.
- **Take the memory to another PC**: a checked copy of the memories and `CLAUDE.md` files in a new folder.
- What each project loads before your first message, in estimated tokens.
- One message that lists what to clean up in the memory, for the AI of your choice.

**The rest**

- **Any AI** that can run a command on its events may connect: `--agent <name>`, with its own face, badge and color.
- **Project health**: shows the diagnosis written by a script of yours, and can start that script.
- A warning when the context of a session is nearly full: on the face from 80 %, and as an optional notification.
- **Reduced effects**: fewer frames and a lighter glow, for a quieter PC.
- **Names on the map**: projects and folders, projects only, or hidden.
- The version in the title bar, and a new icon.

### Changed

- **Strings**, **Atom** and **Tokamak** replace Circuit, Helix and Swarm. Each kind of action has its own side and color. A saved
  old style moves to its replacement. Neural stays the default.
- French is complete: settings, messages, notifications, corner window and tray menu.
- The brain style is chosen in Settings; its buttons left the top bar. Long lists of the Memory tab are folded.
- The relay now says what a shell command was for (test, build, delete, send...) and gives it an opaque key. The text of the command
  still never leaves the relay. See [SECURITY.md](SECURITY.md).

### Fixed

- Notifications could stay refused for good, and now carry the name of the app.
- The brain comes back after the graphics driver restarts.

### Known limits

- The messages and documents prepared by the Coordination view are written in French, whatever the language of the interface.
- The demo video and picture still show 1.0.0, with the three former styles.
- **Undo** covers the files an AI changes with its file tools, not those changed by a command.

### Before you update

1. Quit the app, build it again (README, "Build it"), start it.
2. Press **Repair hooks**: the relay changed. Without it, "Really done?", "Going in circles", "Careful!", "My rules" and "Undo" do
   not see what they need.
3. **Undo**, **Coordination** and **Project health** do nothing until you turn them on or set them up.

## 1.1.0

Added

- Codex sessions: faces, badges, satellites and activity, through the same relay (`--agent codex`). See
  "Codex sessions" in the README.
- An optional diagnostic trace, off by default, that holds technical names only. See SECURITY.md.

Changed

- The relay sends the kind of a notification instead of its text.
- The relay sends an event again when the app is too busy to take it, within its time limit.
- The app reads hooks in a limited number of slots and handles them one at a time, in order.

Fixed

- After a rebuild, the hooks button says **Repair hooks** when the relay in use is not the new one. Before, it
  stayed on **Remove hooks** and the old relay kept running.
- Two sessions opened within a minute could be taken for the same one.
- A late event no longer brings back the face of a session that ended.
- Every visible face has its satellite on the map, and both leave together.
- A folder outside the known projects shows its whole name.
- Recaps count each tool call once.
- Faces board: a click with a small move opens the card, and a tile that goes away while pressed no longer
  blocks the next clicks.

After updating, press **Repair hooks**: the relay changed.

## 1.0.0

First public release.
