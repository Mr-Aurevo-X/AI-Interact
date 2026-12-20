use memcore_core::faces::project_slug;
use memcore_core::projtree::{build_tree, decode_slug, folder_missing, scan, session_stats, transcript_cwd, worktree_owner, ProjectFolder, ProjectTree, SCRATCH_LABEL};
use std::collections::HashMap;

fn pf(slug: &str, folder: Option<&str>, memories: usize, sessions: usize) -> ProjectFolder {
    ProjectFolder { slug: slug.into(), folder: folder.map(String::from), memories, sessions, last_session_ms: None, missing: false }
}
fn f(path: &str, memories: usize, sessions: usize) -> ProjectFolder {
    pf(&project_slug(path), Some(path), memories, sessions)
}
fn gone(path: &str, memories: usize, sessions: usize) -> ProjectFolder {
    ProjectFolder { missing: true, ..f(path, memories, sessions) }
}

/// The tree as indented lines: "label [memories/sessions]" for projects, "label" for folders.
fn outline(t: &ProjectTree) -> Vec<String> {
    t.nodes
        .iter()
        .map(|n| {
            let data = n.project.map(|p| format!(" [{}/{}]", t.projects[p].memories, t.projects[p].sessions)).unwrap_or_default();
            format!("{}{}{}", "  ".repeat(n.depth), n.label, data)
        })
        .collect()
}

#[test]
fn transcript_cwd_reads_the_head_of_the_newest_transcript() {
    let tmp = tempfile::tempdir().unwrap();
    let slug = "D--Code-03-Standalones-Dashboard";
    let dir = tmp.path().join(slug);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.jsonl"), "{\"type\":\"summary\"}\n{\"type\":\"user\",\"cwd\":\"D:\\\\Code\\\\03_Standalones\\\\Dashboard\"}\n").unwrap();
    assert_eq!(transcript_cwd(tmp.path(), slug).as_deref(), Some(r"D:\Code\03_Standalones\Dashboard"));
    // a cwd of another folder (the session moved) is not taken; no transcript: none
    std::fs::create_dir_all(tmp.path().join("D--X")).unwrap();
    std::fs::write(tmp.path().join("D--X").join("a.jsonl"), "{\"cwd\":\"D:\\\\Y\"}\n").unwrap();
    assert_eq!(transcript_cwd(tmp.path(), "D--X"), None);
    assert_eq!(transcript_cwd(tmp.path(), "D--Nope"), None);
    // counts and newest time
    let (n, last) = session_stats(&dir);
    assert_eq!(n, 1);
    assert!(last.is_some());
    std::fs::create_dir_all(dir.join("memory")).unwrap();
    std::fs::write(dir.join("notes.txt"), "x").unwrap();
    assert_eq!(session_stats(&dir).0, 1, "only .jsonl files count");
}

#[test]
fn a_slug_without_transcripts_is_decoded_from_the_folders_on_disk() {
    let tmp = tempfile::tempdir().unwrap();
    // Long-name form of the temp folder: a short 8.3 name (`RUNNER~1` on CI runners) is never what
    // Claude Code records as a cwd, and its `~` cannot be decoded back from a slug.
    let long = std::fs::canonicalize(tmp.path()).unwrap();
    let long = std::path::PathBuf::from(long.to_string_lossy().trim_start_matches(r"\\?\").to_string());
    let base = long.as_path();
    for d in ["Work Space Games/Decomp", "Work Space Games/Script/Amnesia", "Work Space/03_Standalones/Hub-Reseau", "Dev Central/Tree"] {
        std::fs::create_dir_all(base.join(d)).unwrap();
    }
    for d in ["Work Space Games/Decomp", "Work Space Games/Script/Amnesia", "Work Space/03_Standalones/Hub-Reseau"] {
        let real = base.join(d);
        let slug = project_slug(&real.to_string_lossy());
        let got = decode_slug(&slug).unwrap();
        assert_eq!(got.to_lowercase(), real.to_string_lossy().replace('/', "\\").to_lowercase(), "{d}");
    }
    // a folder that no longer exists: the deepest folder found plus the rest of the slug
    let gone = base.join("Work Space Games").join("Gone-Away");
    let got = decode_slug(&project_slug(&gone.to_string_lossy())).unwrap();
    assert!(got.to_lowercase().starts_with(&base.join("Work Space Games").to_string_lossy().to_lowercase()), "{got}");
    assert!(got.ends_with("Gone-Away"), "{got}");
    assert_eq!(decode_slug("Alpha"), None, "no drive");
}

#[test]
fn worktrees_merge_into_their_owner() {
    assert_eq!(worktree_owner(r"D:\Code\X\.claude\worktrees\faces-1").as_deref(), Some(r"D:\Code\X"));
    assert_eq!(worktree_owner(r"D:\Code\X"), None);
    let t = build_tree(&[
        f(r"D:\Code\A\B\X", 2, 2),
        f(r"D:\Code\A\B\X\.claude\worktrees\one", 0, 1),
        f(r"D:\Code\A\B\X\.claude\worktrees\two", 1, 1),
        f(r"D:\Code\A\B\Y", 1, 0),
    ]);
    let x = &t.projects[t.project_of_slug(&project_slug(r"D:\Code\A\B\X")).unwrap()];
    assert_eq!((x.memories, x.sessions), (3, 4));
    assert_eq!(x.slug, project_slug(r"D:\Code\A\B\X"), "the owner's own slug is kept");
    assert_eq!(x.aliases.len(), 2);
    assert_eq!(t.project_of_slug(&project_slug(r"D:\Code\A\B\X\.claude\worktrees\two")), t.project_of_slug(&x.slug));
    assert_eq!(t.projects.len(), 2);
}

#[test]
fn folders_deeper_than_three_levels_merge_into_their_ancestor() {
    let t = build_tree(&[
        f(r"D:\Code\A\Lab\satellites\Track", 0, 2),
        f(r"D:\Code\A\Lab\satellites\Hash", 1, 0),
        f(r"D:\Code\A\Other", 0, 1),
    ]);
    assert_eq!(outline(&t), vec!["Code", "  A", "    Lab › satellites [1/2]", "    Other [0/1]"]);
    assert_eq!(t.projects[0].folder, r"D:\Code\A\Lab\satellites");
    // outside the main root, deep folders are kept (their empty chain collapses)
    let t = build_tree(&[f(r"D:\Code\A\X", 1, 0), f(r"D:\Code\B", 1, 0), f(r"C:\Users\me\src\repos\co\p1", 0, 1), f(r"C:\Users\me\src\repos\co\p2", 0, 1)]);
    assert_eq!(&outline(&t)[3..], ["Outside Code", "  src › repos › co", "    p1 [0/1]", "    p2 [0/1]"]);
}

#[test]
fn chains_of_empty_single_child_folders_collapse() {
    let t = build_tree(&[
        f(r"D:\Code\Games\Decomp", 16, 0),
        f(r"D:\Code\Games\Script\Amnesia", 5, 0),
        f(r"D:\Code\Games\Doc\Amnesia", 0, 4),
        f(r"C:\Users\me\Documents\Unreal Projects\Drivers", 1, 2),
        f(r"C:\Users\me\Desktop\Decomp", 0, 14),
        f(r"C:\Users\me\Desktop\Script", 0, 4),
    ]);
    assert_eq!(
        outline(&t),
        vec![
            "Code",
            "  Games",
            "    Decomp [16/0]",
            "    Doc › Amnesia [0/4]",
            "    Script › Amnesia [5/0]",
            "Outside Code",
            "  Desktop",
            "    Decomp [0/14]",
            "    Script [0/4]",
            "  Documents › Unreal Projects › Drivers [1/2]",
        ]
    );
}

#[test]
fn empty_shells_are_hidden_and_a_folder_with_data_keeps_its_children() {
    let t = build_tree(&[
        f(r"D:\Code", 33, 35),
        f(r"D:\Code\Tree", 0, 5),
        f(r"D:\Code\Tree\03_Standalones\App", 2, 2),
        f(r"D:\Code\Tree\01_Hubs\Hub", 0, 0),
        pf("D--Code-Gone", None, 0, 0),
    ]);
    assert_eq!(outline(&t), vec!["Code [33/35]", "  Tree [0/5]", "    03_Standalones › App [2/2]"]);
    assert_eq!(t.projects.len(), 3);
    assert_eq!(t.nodes[t.projects[0].node].label, "Code");
}

#[test]
fn scratch_folders_merge_into_sessions_without_folder() {
    let s1 = r"C:\Users\me\AppData\Local\Claude-Data\claude-x\scratch-workspaces\aaa\scratch-2026-12-19-1";
    let s2 = r"C:\Users\me\AppData\Local\Claude-Data\claude-x\scratch-workspaces\aaa\scratch-2026-12-19-2";
    let t = build_tree(&[f(s1, 0, 1), f(s2, 2, 1), f(r"D:\Code\A\X", 1, 0), f(r"D:\Code\A\Y", 1, 0)]);
    let last = t.nodes.last().unwrap();
    assert_eq!((last.label.as_str(), last.parent), (SCRATCH_LABEL, None));
    let p = &t.projects[last.project.unwrap()];
    assert!(p.scratch);
    assert_eq!((p.memories, p.sessions), (2, 2));
    assert_eq!(p.slug, project_slug(s2), "the slug with memories is kept");
    assert_eq!(p.aliases, vec![project_slug(s1)]);
}

#[test]
fn outside_projects_group_by_their_nearest_meaningful_folder() {
    let t = build_tree(&[
        f(r"D:\Code\A\X", 1, 0),
        f(r"D:\Code\B", 1, 0),
        f(r"D:\Cube", 0, 1),
        f(r"D:\ClaudeBrainFX", 0, 1),
        f(r"D:\WorkSpacePrePublic\01_Hubs\Hub-Reseau", 0, 1),
        f(r"D:\WorkSpacePrePublic\03_Standalones\Dashboard", 0, 1),
        f(r"D:\WorkSpacePrePublic\03_Standalones\VoidBlob", 0, 1),
        f(r"C:\Users\me\Desktop\Toolbox", 0, 1),
        f(r"C:\Users\me\Desktop\Stats-Editor", 0, 1),
    ]);
    assert_eq!(
        outline(&t),
        vec![
            "Code",
            "  A › X [1/0]",
            "  B [1/0]",
            "Outside Code",
            "  ClaudeBrainFX [0/1]",
            "  Cube [0/1]",
            "  Desktop",
            "    Stats-Editor [0/1]",
            "    Toolbox [0/1]",
            "  WorkSpacePrePublic",
            "    01_Hubs › Hub-Reseau [0/1]",
            "    03_Standalones",
            "      Dashboard [0/1]",
            "      VoidBlob [0/1]",
        ]
    );
    assert_eq!(t.nodes[6].path, r"C:\Users\me\Desktop");
}

#[test]
fn a_file_routes_to_the_deepest_project_that_holds_it() {
    let t = build_tree(&[
        f(r"D:\Code", 3, 1),
        f(r"D:\Code\Tree", 0, 1),
        f(r"D:\Code\Tree\03_Standalones\App", 1, 1),
        f(r"D:\Code\Tree\03_Standalones\Apple", 1, 1),
        f(r"D:\Code\Tree\03_Standalones\App\.claude\worktrees\w1", 0, 1),
    ]);
    let slug = |f: &str| t.route_file(f).map(|p| t.nodes[p.node].label.clone());
    assert_eq!(slug(r"D:\Code\Tree\03_Standalones\App\src\main.rs").as_deref(), Some("App"));
    assert_eq!(slug("d:/code/tree/03_standalones/app/src/main.rs").as_deref(), Some("App"), "spelling does not matter");
    assert_eq!(slug(r"D:\Code\Tree\03_Standalones\App\.claude\worktrees\w1\x.rs").as_deref(), Some("App"), "a worktree file");
    assert_eq!(slug(r"D:\Code\Tree\03_Standalones\Apple\x.rs").as_deref(), Some("Apple"), "not a mere name prefix");
    assert_eq!(slug(r"D:\Code\Tree\01_Hubs\Hub\x.py").as_deref(), Some("Tree"), "no project there: its ancestor");
    assert_eq!(slug(r"D:\Code\README.md").as_deref(), Some("Code"));
    assert_eq!(slug(r"E:\elsewhere\x").as_deref(), None);
}

#[test]
fn labels_use_nicknames_and_tell_same_named_projects_apart() {
    let t = build_tree(&[
        f(r"D:\Code\Tree\03_Standalones\Dashboard", 1, 1),
        f(r"D:\WorkSpacePrePublic\03_Standalones\Dashboard", 0, 1),
        f(r"D:\Code\Tree\03_Standalones\Other", 1, 1),
    ]);
    let l = t.labels(&HashMap::new());
    let by = |folder: &str| l[t.projects.iter().position(|p| p.folder == folder).unwrap()].clone();
    assert_eq!(by(r"D:\Code\Tree\03_Standalones\Dashboard"), "Dashboard · Tree");
    assert_eq!(by(r"D:\WorkSpacePrePublic\03_Standalones\Dashboard"), "Dashboard · WorkSpacePrePublic");
    assert_eq!(by(r"D:\Code\Tree\03_Standalones\Other"), "Other");
    let mut n = HashMap::new();
    n.insert(project_slug(r"D:\Code\Tree\03_Standalones\Other"), "Mine".to_string());
    let l = t.labels(&n);
    assert!(l.contains(&"Mine".to_string()));
    // a collapsed chain keeps the whole chain on its node, the project is named after its folder
    let t = build_tree(&[f(r"D:\Code\Games\Script\Amnesia", 5, 0), f(r"D:\Code\Games\Doc\Amnesia", 0, 4), f(r"D:\Code\Games\Decomp", 1, 0)]);
    let l = t.labels(&HashMap::new());
    assert_eq!(l, vec!["Decomp", "Amnesia · Doc", "Amnesia · Script"]);
    assert_eq!(t.nodes[t.projects[2].node].label, "Script › Amnesia");
}

#[test]
fn missing_folders_without_memories_are_hidden_and_with_memories_flagged() {
    let t = build_tree(&[
        f(r"D:\Code\Games\Decomp", 16, 0),
        gone(r"C:\Users\me\Desktop\Decomp", 0, 14),
        gone(r"D:\Code\Tree\03_Standalones\Plurivue", 0, 1),
        gone(r"D:\Code\Tree\03_Standalones\OldNotes", 2, 0),
        f(r"D:\Code\Tree\03_Standalones\ViewKit", 1, 1),
        ProjectFolder { missing: true, ..pf("Alpha", None, 0, 3) },
        ProjectFolder { missing: true, ..pf("Beta", None, 1, 0) },
    ]);
    let folders: Vec<&str> = t.projects.iter().map(|p| p.folder.as_str()).collect();
    assert!(!folders.iter().any(|p| p.contains("Desktop") || p.contains("Plurivue")), "{folders:?}");
    assert!(!t.projects.iter().any(|p| p.slug == "Alpha"), "unresolved and empty: hidden");
    let old = t.projects.iter().find(|p| p.folder.ends_with("OldNotes")).unwrap();
    assert!(old.missing && old.memories == 2, "memories never vanish");
    assert!(t.projects.iter().find(|p| p.slug == "Beta").unwrap().missing);
    assert!(!t.projects.iter().find(|p| p.folder.ends_with("ViewKit")).unwrap().missing);
    assert!(!t.nodes.iter().any(|n| n.label.contains("Users") || n.label.contains("Desktop")), "no empty Outside branch left");
    // disambiguation only sees the visible projects
    let l = t.labels(&HashMap::new());
    assert_eq!(l[t.projects.iter().position(|p| p.folder.ends_with("Decomp")).unwrap()], "Decomp");
}

#[test]
fn a_merged_project_is_missing_only_when_every_folder_is_gone() {
    let t = build_tree(&[f(r"D:\Code\X", 1, 1), gone(r"D:\Code\X\.claude\worktrees\w1", 2, 1), f(r"D:\Code\Y", 0, 1)]);
    let x = t.projects.iter().find(|p| p.folder == r"D:\Code\X").unwrap();
    assert!(!x.missing);
    assert_eq!((x.memories, x.aliases.len()), (3, 1));
}

#[test]
fn folder_missing_checks_the_disk_and_worktrees_by_their_owner() {
    let tmp = tempfile::tempdir().unwrap();
    let here = tmp.path().join("Proj");
    std::fs::create_dir_all(&here).unwrap();
    let here_s = here.to_string_lossy().into_owned();
    assert!(!folder_missing(&project_slug(&here_s), Some(&here_s)));
    let gone_s = tmp.path().join("Gone").to_string_lossy().into_owned();
    assert!(folder_missing(&project_slug(&gone_s), Some(&gone_s)));
    let wt = format!(r"{here_s}\.claude\worktrees\removed");
    assert!(!folder_missing(&project_slug(&wt), Some(&wt)), "a removed worktree counts by its owner");
    assert!(folder_missing("Alpha", None), "unresolved");
    assert!(!folder_missing("C--Users-x-scratch-workspaces-abc", None), "scratch is never missing");
}

#[test]
fn scan_flags_and_build_hides_folders_gone_from_disk() {
    let tmp = tempfile::tempdir().unwrap();
    let projects = tmp.path().join("projects");
    let real = tmp.path().join("Work").join("Kept");
    std::fs::create_dir_all(&real).unwrap();
    let real_s = real.to_string_lossy().into_owned();
    let gone_s = tmp.path().join("Work").join("Removed").to_string_lossy().into_owned();
    let gone2_s = gone_s.replace("Removed", "Removed2");
    for cwd in [&real_s, &gone_s, &gone2_s] {
        let slug = project_slug(cwd);
        let dir = projects.join(&slug);
        std::fs::create_dir_all(&dir).unwrap();
        let line = serde_json::json!({ "type": "user", "cwd": cwd }).to_string();
        std::fs::write(dir.join("s.jsonl"), format!("{line}\n")).unwrap();
    }
    let mut memories = HashMap::new();
    memories.insert(project_slug(&gone2_s), 3usize);
    let mut cache = HashMap::new();
    let scanned = scan(&projects, &memories, &mut cache);
    assert_eq!(scanned.len(), 3);
    assert_eq!(scanned.iter().filter(|p| p.missing).count(), 2);
    let t = build_tree(&scanned);
    let names: Vec<String> = t.projects.iter().map(|p| p.folder.rsplit(['\\', '/']).next().unwrap_or("").to_string()).collect();
    assert!(names.contains(&"Kept".to_string()) && names.contains(&"Removed2".to_string()), "{names:?}");
    assert!(!names.contains(&"Removed".to_string()), "{names:?}");
    assert!(t.projects.iter().find(|p| p.folder.ends_with("Removed2")).unwrap().missing);
}
