//! Words looked for in the documents of a coordination folder. They are written in French, so the patterns are French too;
//! the English words and the status codes are understood as well.
use regex::Regex;
use std::sync::OnceLock;

/// Lower case, accents and typographic marks folded: "Clôturée" and "cloturee" are the same word.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            'à' | 'â' | 'ä' | 'á' => out.push('a'),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'î' | 'ï' | 'í' => out.push('i'),
            'ô' | 'ö' | 'ó' => out.push('o'),
            'ù' | 'û' | 'ü' | 'ú' => out.push('u'),
            'ç' => out.push('c'),
            'œ' => out.push_str("oe"),
            '’' => out.push('\''),
            '*' | '`' => {}
            '\u{a0}' | '\u{202f}' => out.push(' '),
            // An accent written as a mark of its own, after its letter.
            '\u{300}'..='\u{36f}' => {}
            c => out.push(c),
        }
    }
    out.trim().to_string()
}

/// A lot state as written in a table: the words of the owner's rules, or a status code. What follows a mark ("Bloquée : disque
/// plein") is a comment; any other word after it makes the state unknown rather than guessed.
pub fn lot_state(cell: &str) -> &'static str {
    const WORDS: [(&str, &str); 38] = [
        ("terminee (a controler)", "delivered"), ("termine (a controler)", "delivered"),
        ("attribuee", "assigned"), ("attribue", "assigned"), ("prise en charge", "accepted"), ("pris en charge", "accepted"),
        ("en cours", "doing"), ("en attente", "waiting"), ("en relecture", "review"),
        ("corrections demandees", "changes"), ("correction demandee", "changes"),
        ("bloquee", "blocked"), ("bloque", "blocked"), ("decision necessaire", "decision"), ("decision attendue", "decision"),
        ("terminee", "delivered"), ("termine", "delivered"), ("validee", "validated"), ("valide", "validated"),
        ("cloturee", "closed"), ("cloture", "closed"), ("annulee", "cancelled"), ("annule", "cancelled"),
        ("in_progress/accepted", "accepted"), ("in_progress/changes", "changes"), ("in_progress/validated", "validated"),
        ("waiting_review/delivered", "delivered"), ("ready/assigned", "assigned"), ("planned/waiting", "waiting"),
        ("ready", "assigned"), ("planned", "waiting"), ("in_progress", "doing"), ("waiting_review", "review"), ("waiting_approval", "decision"),
        ("blocked", "blocked"), ("completed", "closed"), ("cancelled", "cancelled"), ("validated", "validated"),
    ];
    let c = fold(cell).replace(" / ", "/");
    WORDS
        .iter()
        .find(|(w, _)| c.strip_prefix(w).is_some_and(|rest| {
            let r = rest.trim_start();
            r.is_empty() || r.starts_with([':', ',', '.', ';', '(', '|', '—', '–']) || r.starts_with("- ")
        }))
        .map_or("unknown", |(_, s)| s)
}

/// What a column of the lot table holds, from its heading.
pub fn column(head: &str) -> Option<&'static str> {
    let h = fold(head);
    let is = |list: &[&str]| list.iter().any(|w| h.starts_with(w));
    if is(&["lot"]) {
        Some("lot")
    } else if is(&["responsable", "owner"]) {
        Some("owner")
    } else if is(&["resultat", "result"]) {
        Some("result")
    } else if is(&["fichier", "file"]) {
        Some("files")
    } else if is(&["depend"]) {
        Some("depends")
    } else if is(&["verification", "controle", "check"]) {
        Some("check")
    } else if is(&["etat", "state", "statut", "status"]) {
        Some("state")
    } else if is(&["poids", "weight"]) {
        Some("weight")
    } else if is(&["phase", "etape"]) {
        Some("phase")
    } else if h == "ia" || h == "ai" || is(&["participant"]) {
        Some("ai")
    } else if is(&["role"]) {
        Some("role")
    } else {
        None
    }
}

struct W {
    level: Regex,
    lead: Regex,
    team: Regex,
    project: Regex,
    blocker: Regex,
    replaces: Regex,
}
fn w() -> &'static W {
    static R: OnceLock<W> = OnceLock::new();
    R.get_or_init(|| {
        let re = |s: &str| Regex::new(s).unwrap();
        W {
            level: re(r"(?i)\b(?:niveau|level)\s*:\s*\**\s*(simple|standard|avanc|advanced)"),
            lead: re(r"(?i)^[\s>*-]*(?:pilote|lead)\s*\**\s*:\s*\**\s*([^.;|]+)"),
            team: re(r"(?i)\b(participants?)\s*\**\s*:\s*\**\s*([^|]+)"),
            project: re(r"(?i)^[\s>*-]*(?:projet|project)\s*\**\s*:\s*\**\s*([^`|]+)"),
            blocker: re(r"(?i)^[\s>*-]*(?:blocages?|blockers?)\b[^:]*:\s*(.+)$"),
            replaces: re(r"(?i)\b(?:remplacement de|remplace|replaces)\s+([^\s\],.;)][^\],.;)]*)"),
        }
    })
}

pub fn level(line: &str) -> Option<&'static str> {
    let c = w().level.captures(line)?;
    Some(match &c[1].to_lowercase()[..2] {
        "si" => "simple",
        "st" => "standard",
        _ => "advanced",
    })
}

/// "Pilote : Claude. Participants : …": the one who leads.
pub fn lead(line: &str) -> Option<String> {
    w().lead.captures(line).map(|c| c[1].trim().to_string())
}

/// "Participants : A (role), B (role)" or "Participant : A, role": who takes part, with a role when one is given.
pub fn team(line: &str) -> Vec<(String, Option<String>)> {
    let Some(c) = w().team.captures(line) else { return Vec::new() };
    let rest = c[2].trim().trim_end_matches('.');
    if !c[1].to_lowercase().ends_with('s') {
        let (n, r) = rest.split_once(',').map_or((rest, None), |(n, r)| (n, Some(r)));
        let (n, own) = name_role(n);
        return vec![(n, own.or(r.map(|r| r.trim().to_string())))];
    }
    split_flat(rest).iter().map(|p| name_role(p)).collect()
}

/// "Codex (code, tests)" as a name and a role.
pub fn name_role(s: &str) -> (String, Option<String>) {
    match s.split_once('(') {
        Some((n, r)) => (n.trim().to_string(), Some(r.trim().trim_end_matches(')').trim().to_string()).filter(|r| !r.is_empty())),
        None => (s.trim().to_string(), None),
    }
}

/// Several names in one cell or sentence: cut at commas and at the word "and", never inside brackets.
pub fn split_flat(s: &str) -> Vec<String> {
    let (mut out, mut cur, mut depth) = (Vec::new(), String::new(), 0);
    for word in s.split_inclusive(' ') {
        if depth == 0 && matches!(word.trim().to_lowercase().as_str(), "et" | "and" | "&" | "+") {
            out.push(std::mem::take(&mut cur));
            continue;
        }
        for c in word.chars() {
            match c {
                '(' => depth += 1,
                ')' => depth = (depth - 1).max(0),
                _ => {}
            }
            if depth == 0 && matches!(c, ',' | '/' | ';') {
                out.push(std::mem::take(&mut cur));
            } else {
                cur.push(c);
            }
        }
    }
    out.push(cur);
    out.iter().map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()
}

/// The paths of a "files" cell: what stands between marks, or else what is cut by commas. A word that does not look like a path is left out.
pub fn paths(cell: &str) -> Vec<String> {
    let marked: Vec<&str> = cell.split('`').skip(1).step_by(2).collect();
    let parts: Vec<&str> = if marked.is_empty() { cell.split([',', ';']).flat_map(|p| p.split(" et ")).flat_map(|p| p.split(" and ")).collect() } else { marked };
    let ext = |s: &str| s.rsplit_once('.').is_some_and(|(a, e)| !a.is_empty() && (1..=8).contains(&e.len()) && e.bytes().all(|b| b.is_ascii_alphanumeric()));
    parts
        .into_iter()
        .map(|p| p.trim().trim_end_matches(['.', ' ']).trim())
        .filter(|p| !p.is_empty() && p.len() <= 260 && !p.contains(['*', '?', '<', '>', '|']) && (p.contains(['/', '\\']) || ext(p)))
        .take(50)
        .map(String::from)
        .collect()
}

/// One of the words, in a part of the sentence that does not say "no" or "without" before it.
fn says(text: &str, words: &[&str]) -> bool {
    const NO: [&str; 9] = ["aucun", "sans ", "pas de", "pas d'", "ne pas", "interdi", "jamais", "no ", "without "];
    fold(text).split(['.', ',', ';', ':', '(']).any(|p| words.iter().filter_map(|w| p.find(w)).min().is_some_and(|at| !NO.iter().any(|n| p[..at].contains(n))))
}
/// The lot that puts everything together.
pub fn is_join(text: &str) -> bool {
    says(text, &["integration", "fusion", "merge"])
}
/// It builds the program, as far as its line tells.
pub fn is_build(text: &str) -> bool {
    says(text, &["compil", "cargo build", "tauri build"])
}

/// The section that lists who takes part, one AI per line.
pub fn is_team_heading(h: &str) -> bool {
    let f = fold(h);
    ["equipe", "participants", "ia participantes", "team"].iter().any(|w| f.starts_with(w))
}

/// "Projet : name, `path`": the name only. A path read in a document is never used.
pub fn project(line: &str) -> Option<String> {
    let c = w().project.captures(line)?;
    let n = c[1].trim().trim_end_matches(['(', ',', '-', ':']).trim();
    (!n.is_empty()).then(|| n.to_string())
}

/// What blocks, or what has to be decided, in a report; nothing when it says there is nothing.
pub fn blocker<'a>(lines: impl Iterator<Item = &'a str>) -> Option<String> {
    // A report keeps its earlier sections: the last line written is the one that holds.
    let t = lines.filter_map(|l| w().blocker.captures(l)).last()?[1].trim().to_string();
    let f = fold(&t);
    let none = ["aucun", "neant", "rien", "none", "sans objet"].iter().any(|n| f.strip_prefix(n).is_some_and(|r| r.trim_start_matches('e').trim_matches(['.', ' ']).is_empty()));
    (!none).then_some(t)
}

/// "[ID] | Reprise par Codex, remplacement de Claude": the AI that is replaced.
pub fn replaces(line: &str) -> Option<String> {
    w().replaces.captures(line).map(|c| c[1].trim().to_string())
}

/// Words that stand in the place of a name when nobody has the lot.
pub fn is_nobody(name: &str) -> bool {
    matches!(fold(name).as_str(), "" | "-" | "—" | "–" | "aucun" | "aucune" | "personne" | "a definir" | "a attribuer" | "none" | "?" | "tous" | "toutes" | "all")
}

/// The role says that this AI reads the work of others.
pub fn is_review(role: &str) -> bool {
    let f = fold(role);
    f.contains("relect") || f.contains("relecteur") || f.contains("review")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_are_read_as_displayed_or_as_codes_and_never_guessed() {
        for (cell, want) in [
            ("Attribuée", "assigned"), ("**Prise en charge**", "accepted"), ("En cours", "doing"), ("en attente (lot 1)", "waiting"), ("En relecture", "review"),
            ("Corrections demandées", "changes"), ("Bloquée : disque plein", "blocked"), ("Décision nécessaire", "decision"), ("Terminée (à contrôler)", "delivered"),
            ("Terminée", "delivered"), ("Validée", "validated"), ("CLÔTURÉE", "closed"), ("Annulée", "cancelled"), ("`ready`", "assigned"), ("planned", "waiting"),
            ("in_progress / changes", "changes"), ("waiting_review", "review"), ("completed", "closed"),
            ("En cours de relecture", "unknown"), ("pas terminée", "unknown"), ("", "unknown"), ("Terminée à moitié", "unknown"), ("valideur", "unknown"),
        ] {
            assert_eq!(lot_state(cell), want, "{cell}");
        }
    }

    #[test]
    fn the_team_is_read_from_the_shapes_seen_in_real_documents() {
        assert_eq!(lead("- Pilote : Claude. Participants : Codex (code, tests), Gemini").as_deref(), Some("Claude"));
        assert_eq!(team("- Pilote : Claude. Participants : Codex (code, tests) et Gemini."), vec![("Codex".into(), Some("code, tests".into())), ("Gemini".into(), None)]);
        assert_eq!(team("- Pilote : Claude. Participant : Codex, relecteur"), vec![("Codex".into(), Some("relecteur".into()))]);
        assert_eq!(lead("| Claude | Pilote : coordination |"), None);
        assert_eq!(lead("- Claude 1 : pilote (bilan)"), None);
        assert_eq!(level("Vérification attendue : `node --test` passe. Niveau : Simple."), Some("simple"));
        assert_eq!(level("- Niveau : avancé"), Some("advanced"));
        assert_eq!(level("- Niveau : inconnu"), None);
        assert_eq!(project("- Projet : Démo été, `D:\\Demo`").as_deref(), Some("Démo été"));
        assert_eq!(project("Projet : Démo (`D:\\Demo`)").as_deref(), Some("Démo"));
        assert_eq!(blocker("- Blocages et décisions nécessaires : aucun.".lines()), None);
        assert_eq!(blocker("- Blocages et décisions nécessaires : garder l’ancien format ?".lines()).as_deref(), Some("garder l’ancien format ?"));
        assert_eq!(replaces("# A-1 | Reprise par Codex, remplacement de Claude 2").as_deref(), Some("Claude 2"));
    }
}
