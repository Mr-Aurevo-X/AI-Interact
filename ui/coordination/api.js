// The only file of ui/ that talks to the coordination commands (a Rust test reads it).
// `get_coordination({ open })` doubles as the "view is open" signal: the backend counts the view as open for 25 s after the
// last `open: true` and stops reading at once on `open: false`. No command of this file exists in browser mode.
export function createCoordinationApi(invoke) {
  return {
    get: (open) => invoke('get_coordination', { open: !!open }),
    // Windows' own folder window: the path picked, null when the user gave up. Nothing is read there.
    chooseFolder: () => invoke('choose_project_folder'),
    // A document of a coordination folder, by the key of the snapshot and its name: the page never sends a path.
    readDoc: (key, name) => invoke('read_coordination_doc', { key, name }),
    showDoc: (key, name) => invoke('show_coordination_doc', { key, name }),
    // The three below act on a coordination folder, on the user's click only: a new takeover document (never over a file), the list of
    // what a closed mission leaves, and the ticked documents to the Recycle Bin. `ticked`: `[{ name, stamp }]` of that list.
    writeResume: (key, name, text) => invoke('write_coordination_resume', { key, name, text }),
    papers: (key) => invoke('list_coordination_papers', { key }),
    tidy: (key, ticked) => invoke('tidy_coordination_papers', { key, ticked }),
    set: (change) => invoke('set_coordination', { change }),
    // Ids of the snapshot only: what was looked at is kept by the app, never written in a document.
    markAlerts: (ids, seen) => invoke('mark_coordination_alerts', { ids, seen: !!seen }),
  };
}
