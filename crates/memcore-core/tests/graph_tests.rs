use memcore_core::graph::{build_graph, pretty_slug, scan_projects, EdgeTarget, Graph};
use std::collections::HashMap;
use std::path::Path;

fn graph() -> Graph {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/projects");
    build_graph(scan_projects(&dir))
}

fn hub_targets(g: &Graph) -> HashMap<String, EdgeTarget> {
    // hub.md links [[a]] [[b]] [[c]] [[zzz]] in order; edges keep that order.
    let hub: Vec<_> = g
        .edges
        .iter()
        .filter(|e| in_project(&e.from, "P1") && e.from.ends_with("hub.md"))
        .collect();
    assert_eq!(hub.len(), 4);
    ["a", "b", "c", "zzz"]
        .iter()
        .zip(hub)
        .map(|(n, e)| (n.to_string(), e.to.clone()))
        .collect()
}

fn in_project(p: &Path, proj: &str) -> bool {
    p.to_string_lossy().replace('\\', "/").contains(&format!("/{proj}/memory/"))
}

#[test]
fn same_project_wins() {
    match &hub_targets(&graph())["a"] {
        EdgeTarget::Node(p) => assert!(in_project(p, "P1")),
        other => panic!("{other:?}"),
    }
}

#[test]
fn unique_other_project() {
    match &hub_targets(&graph())["b"] {
        EdgeTarget::Node(p) => assert!(in_project(p, "P2")),
        other => panic!("{other:?}"),
    }
}

#[test]
fn ambiguous() {
    match &hub_targets(&graph())["c"] {
        EdgeTarget::Ambiguous(n, paths) => {
            assert_eq!(n, "c");
            assert_eq!(paths.len(), 2);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn missing_is_ghost() {
    assert!(matches!(&hub_targets(&graph())["zzz"], EdgeTarget::Missing(n) if n == "zzz"));
}

#[test]
fn empty_project_skipped() {
    let g = graph();
    assert!(!g.projects.contains(&"EMPTY".to_string()));
    assert!(g.nodes.iter().all(|m| m.project != "EMPTY"));
    assert_eq!(g.projects, vec!["P1", "P2", "P3"]);
}

#[test]
fn index_nodes_included_without_edges() {
    let g = graph();
    assert!(g.nodes.iter().any(|m| m.is_index && m.project == "P1"));
    assert!(g.edges.iter().all(|e| !e.from.ends_with("MEMORY.md")));
}

#[test]
fn pretty_slug_nickname() {
    let mut n = HashMap::new();
    n.insert("C--Projects".to_string(), "C:\\Projects".to_string());
    assert_eq!(pretty_slug("C--Projects", &n), "C:\\Projects");
    assert_eq!(pretty_slug("C--Projects", &HashMap::new()), "Projects");
}

#[test]
fn same_project_double_match_is_ambiguous() {
    let g = graph();
    let e = g
        .edges
        .iter()
        .find(|e| in_project(&e.from, "P1") && e.from.ends_with("dup-linker.md"))
        .expect("edge from dup-linker");
    match &e.to {
        EdgeTarget::Ambiguous(n, paths) => {
            assert_eq!(n, "x");
            assert_eq!(paths.len(), 2);
            assert!(paths.iter().all(|p| in_project(p, "P1")));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn same_named_projects_get_the_parent_folder_that_tells_them_apart() {
    use memcore_core::graph::project_labels;
    let slugs: Vec<String> = [
        "D--Code-Work-Space-03-Standalones-Dashboard",
        "D--WorkSpacePrePublic-03-Standalones-Dashboard",
        "c--Users-alex-Desktop-Dashboard",
        "D--Code-Other-Tool",
    ]
    .map(String::from)
    .to_vec();
    let folders = |s: &str| match s {
        "D--Code-Work-Space-03-Standalones-Dashboard" => Some(r"D:\Code\Work Space\03_Standalones\Dashboard".to_string()),
        "D--WorkSpacePrePublic-03-Standalones-Dashboard" => Some(r"D:\WorkSpacePrePublic\03_Standalones\Dashboard".to_string()),
        _ => None,
    };
    let l = project_labels(&slugs, &HashMap::new(), folders);
    assert_eq!(l["D--Code-Work-Space-03-Standalones-Dashboard"], "Dashboard · Work Space");
    assert_eq!(l["D--WorkSpacePrePublic-03-Standalones-Dashboard"], "Dashboard · WorkSpacePrePublic");
    assert_eq!(l["c--Users-alex-Desktop-Dashboard"], "Dashboard · Desktop", "slug fallback");
    assert_eq!(l["D--Code-Other-Tool"], "Tool", "unique names are unchanged");
    // two only: the closest parent is enough
    let two: Vec<String> = ["D--Code-03-Standalones-Dashboard", "C--Users-me-Desktop-Dashboard"].map(String::from).to_vec();
    let l = project_labels(&two, &HashMap::new(), |s| (s.starts_with("D--")).then(|| r"D:\Code\03_Standalones\Dashboard".to_string()));
    assert_eq!(l["D--Code-03-Standalones-Dashboard"], "Dashboard · 03_Standalones");
    assert_eq!(l["C--Users-me-Desktop-Dashboard"], "Dashboard · Desktop");
    // a nickname is the user's choice: kept as it is, and not a reason to rename the others
    let mut n = HashMap::new();
    n.insert("D--Code-03-Standalones-Dashboard".to_string(), "Dashboard".to_string());
    let l = project_labels(&two, &n, |_| None);
    assert_eq!(l["D--Code-03-Standalones-Dashboard"], "Dashboard");
    assert_eq!(l["C--Users-me-Desktop-Dashboard"], "Dashboard");
}

#[test]
fn transcript_cwd_reads_the_folder_of_a_project() {
    use memcore_core::graph::transcript_cwd;
    let tmp = tempfile::tempdir().unwrap();
    let slug = "D--Code-03-Standalones-Dashboard";
    std::fs::create_dir_all(tmp.path().join(slug)).unwrap();
    std::fs::write(
        tmp.path().join(slug).join("a.jsonl"),
        "{\"type\":\"summary\"}\n{\"type\":\"user\",\"cwd\":\"D:\\\\Code\\\\03_Standalones\\\\Dashboard\"}\n",
    )
    .unwrap();
    assert_eq!(transcript_cwd(tmp.path(), slug).as_deref(), Some(r"D:\Code\03_Standalones\Dashboard"));
    assert_eq!(transcript_cwd(tmp.path(), "D--Nope"), None);
    // a cwd of another folder (the session moved) is not taken
    std::fs::create_dir_all(tmp.path().join("D--X")).unwrap();
    std::fs::write(tmp.path().join("D--X").join("a.jsonl"), "{\"cwd\":\"D:\\\\Y\"}\n").unwrap();
    assert_eq!(transcript_cwd(tmp.path(), "D--X"), None);
}
