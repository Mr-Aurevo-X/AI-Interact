# Changelog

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
