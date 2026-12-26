//! Commands that only look: they change no file. A short list of well-known forms; anything else is "may write", never a guess.
//! Substitutions, script blocks and redirections are judged by `command.rs`, which sees the whole line.

use crate::command::{first_plain, NEUTRAL};

/// Read whatever their arguments are.
const READERS: [&str; 77] = [
    "ls", "dir", "cat", "head", "tail", "wc", "cut", "tr", "more", "column", "stat", "du", "df", "which", "where", "whereis", "basename",
    "dirname", "realpath", "readlink", "whoami", "uname", "ps", "printenv", "id", "cksum", "md5sum", "sha1sum", "sha256sum",
    "hexdump", "od", "strings", "nl", "tac", "rev", "comm", "join", "paste", "fold", "diff", "cmp", "grep", "egrep", "fgrep", "ag", "test",
    "[", "[[", "findstr", "jq", "tasklist",
    // PowerShell
    "get-childitem", "gci", "get-content", "gc", "get-item", "gi", "get-itemproperty", "test-path", "resolve-path", "split-path", "join-path",
    "get-process", "get-command", "gcm", "get-filehash", "get-date", "get-location", "get-acl", "get-member", "select-string", "sls",
    "select-object", "where-object", "measure-object", "format-table", "format-list",
];
const MORE_READERS: [&str; 11] =
    ["select", "sort-object", "group-object", "out-string", "out-host", "out-null", "convertfrom-json", "convertto-json", "get-service", "get-ciminstance", "type"];

/// Only their version is asked for. An unknown program may do anything with that word.
const VERSIONED: [&str; 34] = [
    "cargo", "rustc", "rustup", "node", "npm", "npx", "pnpm", "yarn", "bun", "deno", "python", "python3", "py", "pip", "pip3", "uv", "ruff", "git", "gh", "go",
    "java", "dotnet", "gcc", "g++", "clang", "cmake", "make", "docker", "ffmpeg", "curl", "wget", "tsc", "pytest", "gitleaks",
];

/// True when no argument can make it write.
pub(crate) fn reads_anything(p: &str) -> bool {
    NEUTRAL.contains(&p) || READERS.contains(&p) || MORE_READERS.contains(&p)
}

/// `p`: the program, lowercase, without its folder.
pub(crate) fn only_reads(p: &str, args: &[String]) -> bool {
    if matches!(args, [one] if one == "--version") && VERSIONED.contains(&p) {
        return true;
    }
    let starts = |x: &str| args.iter().any(|a| a.starts_with(x));
    match p {
        "git" => git(args),
        "gh" => gh(args),
        "sed" => sed(args),
        "awk" | "gawk" | "mawk" => {
            args.iter().all(|a| (!a.starts_with('-') || a.starts_with("-F")) && !["system", "getline", ">", "|", "@"].iter().any(|x| a.contains(x)))
        }
        "find" => !["-exec", "-ok", "-delete", "-fprint", "-fls"].iter().any(|x| starts(x)),
        // Both name a program to run.
        "rg" => !starts("--pre") && !starts("--hostname-bin"),
        // A name would change this computer's.
        "hostname" => args.is_empty(),
        // Their `-o` names a file to write.
        "sort" | "tree" | "less" => !args.iter().any(|a| a.starts_with("--o") || a.starts_with("--log") || a.starts_with("--comp") || (a.starts_with('-') && !a.starts_with("--") && a.to_lowercase().contains('o'))),
        // The second name is where it writes; `-` is a name too.
        "uniq" => args.iter().filter(|a| !a.starts_with('-') || *a == "-").count() < 2 && !args.iter().any(|a| a == "--"),
        _ => reads_anything(p),
    }
}

fn git(args: &[String]) -> bool {
    let Some(at) = first_plain(args, &["-C", "-c", "--git-dir", "--work-tree"]) else { return false };
    // `-c` can name a program to run.
    let harmless = |v: &String| ["core.quotepath=", "color."].iter().any(|k| v.to_lowercase().starts_with(k));
    if args[..at].iter().enumerate().any(|(i, a)| a == "-c" && !harmless(&args[i + 1])) {
        return false;
    }
    let rest = &args[at + 1..];
    if rest.iter().any(|a| a.starts_with("--output") || a.starts_with("-O") || a.starts_with("--open-files") || a == "--ext-diff" || a.starts_with("--upload-pack") || a.starts_with("--exec")) {
        return false;
    }
    let first = rest.first().map_or("", String::as_str);
    match args[at].as_str() {
        "status" | "log" | "show" | "diff" | "blame" | "shortlog" | "describe" | "rev-parse" | "rev-list" | "ls-files" | "ls-tree" | "ls-remote"
        | "cat-file" | "grep" | "merge-base" | "name-rev" | "for-each-ref" | "show-ref" | "count-objects" | "check-ignore" | "version" => true,
        "branch" => rest.iter().all(|a| {
            matches!(a.as_str(), "-a" | "-r" | "-v" | "-vv" | "--all" | "--remotes" | "--list" | "--show-current") || a.starts_with("--sort=") || a.starts_with("--format=")
        }),
        "tag" => rest.is_empty() || matches!(first, "-l" | "--list") && !rest.iter().any(|a| matches!(a.as_str(), "-d" | "--delete")),
        // `git remote -v remove x` removes.
        "remote" => matches!(first, "get-url" | "show") || rest.iter().all(|a| matches!(a.as_str(), "-v" | "--verbose")),
        "stash" => matches!(first, "list" | "show"),
        "worktree" => first == "list",
        "reflog" => matches!(first, "" | "show"),
        "config" => matches!(first, "--get" | "--get-all" | "--list" | "-l" | "get" | "list"),
        _ => false,
    }
}

fn gh(args: &[String]) -> bool {
    matches!(args, [what, action, ..] if matches!(what.as_str(), "pr" | "run" | "issue" | "release" | "repo" | "workflow") && matches!(action.as_str(), "view" | "list" | "diff" | "checks" | "status"))
}

/// `sed -n '1,20p' f` and `sed 's/a/b/' f`. Its other commands can write a file or run a program.
fn sed(args: &[String]) -> bool {
    let mut scripts: Vec<&str> = Vec::new();
    let mut i = 0;
    while let Some(a) = args.get(i).filter(|a| a.starts_with('-')) {
        match a.as_str() {
            "-e" => {
                i += 1;
                scripts.push(args.get(i).map_or("", String::as_str));
            }
            "-n" | "-E" | "-r" | "-s" | "-nE" | "-nr" => {}
            _ => return false,
        }
        i += 1;
    }
    if scripts.is_empty() {
        scripts.push(args.get(i).map_or("", String::as_str));
        i += 1;
    }
    // An option after the names still counts.
    args.iter().skip(i).all(|a| !a.starts_with('-')) && scripts.iter().all(|s| prints(s) || replaces(s))
}

fn prints(script: &str) -> bool {
    !script.is_empty() && script.chars().all(|c| c.is_ascii_digit() || matches!(c, '$' | ',' | ';' | 'p' | 'd' | ' '))
}

fn replaces(script: &str) -> bool {
    let mut ch = script.chars();
    let (Some('s'), Some(mark)) = (ch.next(), ch.next()) else { return false };
    let parts: Vec<&str> = script[1 + mark.len_utf8()..].split(mark).collect();
    !script.contains('\n') && matches!(parts[..], [_, _, flags] if flags.chars().all(|c| c.is_ascii_digit() || matches!(c, 'g' | 'p' | 'i' | 'I')))
}
