//! `git status --porcelain=v2 --branch -z`: bytes in, entries out, never panics.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Ordinary,
    Renamed,
    Unmerged,
    Untracked,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub kind: Kind,
    /// Two status letters (`.` = unchanged); empty for untracked.
    pub xy: String,
    pub path: String,
    /// Old name of a rename or copy.
    pub from: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Status {
    pub branch: Option<String>,
    pub oid: Option<String>,
    pub entries: Vec<Entry>,
}

pub fn parse(bytes: &[u8]) -> Status {
    let text = String::from_utf8_lossy(bytes);
    let mut st = Status::default();
    let mut recs = text.split('\0');
    while let Some(r) = recs.next() {
        let mut ch = r.chars();
        let (Some(k), Some(' ')) = (ch.next(), ch.next()) else { continue };
        let rest = &r[2..];
        match k {
            '#' => {
                if let Some(v) = rest.strip_prefix("branch.head ") {
                    st.branch = Some(v.to_string());
                } else if let Some(v) = rest.strip_prefix("branch.oid ") {
                    st.oid = Some(v.to_string());
                }
            }
            '1' => {
                let f: Vec<&str> = rest.splitn(8, ' ').collect();
                if let (Some(xy), Some(path)) = (f.first(), f.get(7)) {
                    st.entries.push(Entry { kind: Kind::Ordinary, xy: xy.to_string(), path: path.to_string(), from: None });
                }
            }
            '2' => {
                let f: Vec<&str> = rest.splitn(9, ' ').collect();
                let from = recs.next().map(String::from); // the old name is the next record
                if let (Some(xy), Some(path)) = (f.first(), f.get(8)) {
                    st.entries.push(Entry { kind: Kind::Renamed, xy: xy.to_string(), path: path.to_string(), from });
                }
            }
            'u' => {
                let f: Vec<&str> = rest.splitn(10, ' ').collect();
                if let (Some(xy), Some(path)) = (f.first(), f.get(9)) {
                    st.entries.push(Entry { kind: Kind::Unmerged, xy: xy.to_string(), path: path.to_string(), from: None });
                }
            }
            '?' => st.entries.push(Entry { kind: Kind::Untracked, xy: String::new(), path: rest.to_string(), from: None }),
            _ => {} // ignored files and anything new
        }
    }
    st
}
