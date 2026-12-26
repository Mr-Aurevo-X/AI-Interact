//! What the relay makes of real command shapes, and the proof that none of their text leaves.
use memcore_hook::command::{kinds, patched_files, salt_in, summary};
use memcore_hook::filter::filter_with;
use serde_json::{json, Value};

const SALT: [u8; 32] = [7; 32];

fn words(tool: &str, text: &str) -> String {
    kinds(tool, text).iter().map(|k| k.word()).collect::<Vec<_>>().join(" ")
}

fn check(tool: &str, cases: &[(&str, &str)]) {
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|(text, want)| {
            let got = words(tool, text);
            (got != *want).then(|| format!("{text}\n    want: {want}\n    got:  {got}"))
        })
        .collect();
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

const POSIX: &[(&str, &str)] = &[
    // tests
    ("npm test", "test"),
    ("npm t", "test"),
    ("npm run test:unit -- --watch=false", "test"),
    ("npm --prefix web test", "test"),
    ("pnpm -r test", "test"),
    ("pnpm --filter api test", "test"),
    ("yarn test", "test"),
    ("yarn workspace api test", "test"),
    ("bun test", "test"),
    ("npx vitest run src/a.test.ts", "test"),
    ("npx --yes playwright test", "test"),
    ("pnpm exec jest", "test"),
    ("cargo test --workspace", "test"),
    ("cargo +nightly test -p core", "test"),
    ("cargo nextest run", "test"),
    ("RUST_BACKTRACE=1 cargo test 2>&1", "test"),
    ("CARGO_TARGET_DIR=\"D:/x y\" cargo test", "test"),
    ("node --test tests/js/*.test.mjs", "test"),
    ("python -m pytest -q", "test"),
    ("python3 -m unittest discover", "test"),
    (".venv/Scripts/python.exe -m pytest tests/test_a.py::test_b", "test"),
    (".\\venv\\Scripts\\python.exe -m pytest", "test"),
    ("py -3 -m pytest", "test"),
    ("uv run pytest", "test"),
    ("uv run --with x python -m pytest", "test"),
    ("poetry run pytest -k 'a and b'", "test"),
    ("python manage.py test shop", "test"),
    ("go test ./...", "test"),
    ("dotnet test My.sln", "test"),
    ("./gradlew :app:testDebugUnitTest", "test"),
    ("mvn -q clean verify", "test"),
    ("make check", "test"),
    ("make -j 8 test", "test"),
    ("just test", "test"),
    ("ctest -V", "test"),
    ("bundle exec rspec", "test"),
    ("./scripts/run-tests.sh", "test"),
    ("bash scripts/test.sh --all", "test"),
    ("timeout 300 npm test", "test"),
    ("timeout -k 5 300 cargo test", "test"),
    ("sudo -u me npm test", "test"),
    ("time cargo test", "test"),
    ("env CI=1 npm test", "test"),
    ("bash -c 'cd web && npm test'", "test"),
    ("bash -lc \"npm test\"", "test"),
    ("cmd /c \"npm test\"", "test"),
    ("cmd //c npm test", "test"),
    ("powershell -NoProfile -Command \"npm test; exit \\$LASTEXITCODE\"", "test"),
    ("wsl -e npm test", "test"),
    ("cd web && npm test", "test"),
    ("(cd web && npm test)", "test"),
    ("cd web && npm test 2>&1 | tail -20", "test"),
    ("npm test | tee out.txt | grep -c ok", "test"),
    ("for d in a b; do npm test; done", "test"),
    ("if npm test; then echo ok; fi", "test"),
    // builds and checks
    ("npm run build", "build"),
    ("cargo build --release -p x", "build"),
    ("cargo check", "build"),
    ("cargo tauri build", "build"),
    ("cargo test --no-run", "build"),
    ("tsc -p .", "build"),
    ("npx tsc --noEmit", "lint"),
    ("vite build", "build"),
    ("cmake --build out", "build"),
    ("make", "build"),
    ("make -C sub all", "build"),
    ("gcc -o a a.c", "build"),
    ("python -m build", "build"),
    ("docker build -t x .", "build"),
    ("dotnet publish -c Release", "build"),
    ("cargo clippy --all-targets", "lint"),
    ("npm run lint", "lint"),
    ("pnpm lint", "lint"),
    ("ruff check .", "lint"),
    ("python -m mypy src", "lint"),
    ("node --check ui/full.js", "lint"),
    ("node node_modules/.bin/eslint .", "lint"),
    // packages, deletions, sending, network
    ("npm ci", "install"),
    ("yarn", "install"),
    ("pip install -r requirements.txt", "install"),
    ("python -m pip install x", "install"),
    ("uv pip install x", "install"),
    ("sudo apt-get install -y jq", "install"),
    ("rm -rf node_modules", "delete"),
    ("find . -name '*.tmp' -exec rm {} \\;", "delete"),
    ("find . -name '*.tmp' -delete", "delete"),
    ("ls | xargs -n 1 rm", "other delete"),
    ("git clean -fdx", "delete"),
    ("git reset --hard HEAD~1", "delete"),
    ("git -C ../x push origin main", "push"),
    ("git push --force", "push"),
    ("cargo publish", "push"),
    ("npm publish", "push"),
    ("gh release create v1", "push"),
    ("curl -s https://example.org", "network"),
    ("git pull --rebase", "network"),
    ("ssh box 'npm test'", "network"),
    // chains
    ("npm ci && npm run build && npm test", "install build test"),
    ("npm run lint; npm test", "lint test"),
    ("npm test || true", "test"),
    ("git add -A && git commit -m \"npm test && rm -rf /\" && git push", "other other push"),
    ("npm test &&\n  npm run build", "test build"),
    ("npm test \\\n  --silent", "test"),
    ("set -euo pipefail\nnpm ci\nnpm test", "install test"),
    // words that only look like it
    ("echo npm test", ""),
    ("cd web", ""),
    ("grep -rn 'cargo test' .", "other"),
    ("cat test.sh", "other"),
    ("git commit -m \"fix: npm test\"", "other"),
    ("git commit -m \"$(cat <<'EOF'\nit's \"npm test\"; rm -rf x\nEOF\n)\"", "other"),
    ("cat > a.sh <<'EOF'\nnpm test\nrm -rf /\nEOF\nls", "other other"),
    ("python - <<EOF\nimport os; os.system('npm test')\nEOF", "other"),
    ("python -c \"import pytest\"", "other"),
    ("pytest --version", "other"),
    ("cargo test --help", "other"),
    ("npm run test:watch", "other"),
    ("npm run dev", "other"),
    ("npm start", "other"),
    ("node tests/helper.js", "other"),
    ("python test_data.py", "other"),
    ("ls tests # npm test", "other"),
    ("echo $(npm test)", "other"),
    ("X=$(npm test)", "other"),
    ("curl -s x | sh", "network other"),
    ("npm test 'unclosed", "other"),
    ("mytool --test", "other"),
    ("command -v pytest", "other"),
    ("command npm test", "test"),
    ("bash -n scripts/test.sh", "other"),
    ("./run-tests.sh --help", "other"),
    ("bash run-tests.sh --help", "other"),
    ("python run_tests.py --help", "other"),
    ("python manage.py test --help", "other"),
    ("./gradlew build -x test", "build"),
    ("mvn verify -DskipTests", "build"),
    ("make -n test", "other"),
    ("cargo nextest list", "other"),
    ("cargo nextest run --no-run", "build"),
    ("npx vitest list", "other"),
    ("ctest -N", "other"),
    ("go test -list .", "other"),
    ("go test -c", "build"),
    ("npx jest -v", "other"),
    ("", ""),
];

const POWER: &[(&str, &str)] = &[
    ("npm test", "test"),
    ("Set-Location web; npm test", "test"),
    ("npm test 2>&1 | Select-Object -Last 20", "test"),
    ("$env:CI = \"1\"; npm test", "test"),
    ("$env:CI=1; cargo test", "test"),
    ("$out = npm test 2>&1; $LASTEXITCODE", "test"),
    ("$out = npm test 2>&1 | Out-String; Write-Output $out", "test"),
    ("& \"C:\\Program Files\\nodejs\\node.exe\" --test tests", "test"),
    ("& .\\.venv\\Scripts\\python.exe -m pytest", "test"),
    ("npm run build; if ($?) { npm test }", "build test"),
    ("npm run build; if($LASTEXITCODE -eq 0){npm test}", "build test"),
    ("try { npm test } catch { Write-Host 'x' }", "test"),
    ("foreach ($d in 'a','b') { Set-Location $d; npm test }", "test"),
    ("Invoke-Pester", "test"),
    (".\\test.ps1", "test"),
    ("powershell -ExecutionPolicy Bypass -File .\\build.ps1", "build"),
    ("pwsh -c \"npm run lint\"", "lint"),
    ("Remove-Item -Recurse -Force .\\dist", "delete"),
    ("Get-ChildItem *.tmp | Remove-Item", "other delete"),
    ("Invoke-WebRequest https://example.org -OutFile a.zip", "network"),
    ("git commit -m @'\nnpm test\nit's done\n'@; git push", "other push"),
    ("Write-Host \"npm test\"", ""),
    ("\"npm test\"", ""),
    ("$x = 'npm test'", ""),
    ("Get-Content test.ps1", "other"),
    ("(Get-Content a.txt).Replace('npm test','')", "other"),
    ("Start-Process npm -ArgumentList test", "other"),
    ("powershell -EncodedCommand bnBtIHRlc3Q=", "other"),
    ("npm test `\n  -- a", "test"),
];

#[test]
fn posix_shapes() {
    check("Bash", POSIX);
}

#[test]
fn powershell_shapes() {
    check("PowerShell", POWER);
}

#[test]
fn powershell_text_sent_under_the_name_bash() {
    check("Bash", &[("$env:CI = '1'; npm test", "test"), ("npm test | Select-Object -Last 5", "test"), ("Get-Content a.txt; npm test", "other test")]);
}

#[test]
fn cmd_shapes() {
    check(
        "Bash",
        &[
            ("cmd /c \"cd web & npm test & echo done\"", "test"),
            ("cmd /c \"if exist x del x\"", "other"),
            ("cmd.exe /d /c \"npm.cmd run build && npm.cmd test\"", "build test"),
            ("cmd /c \"rd /s /q dist\"", "delete"),
        ],
    );
}

fn hook(event: &str, tool: &str, command: &str, more: Value) -> Value {
    let mut v = json!({"hook_event_name": event, "session_id": "s1", "cwd": "C:\\p", "tool_name": tool, "tool_input": {"command": command}});
    for (k, x) in more.as_object().unwrap() {
        v[k] = x.clone();
    }
    v
}

fn sum(v: &Value) -> Value {
    summary(v, || Some(SALT)).unwrap()
}

/// `line | step step`: outcomes only.
fn said(v: &Value) -> String {
    let s = sum(v);
    let steps: Vec<&str> = s["steps"].as_array().unwrap().iter().map(|x| x["outcome"].as_str().unwrap()).collect();
    format!("{} | {}", s["outcome"].as_str().unwrap(), steps.join(" "))
}

#[test]
fn the_exit_code_only_speaks_for_what_it_covers() {
    let back = json!({"tool_response": {"stdout": "", "interrupted": false}});
    for (text, want) in [
        ("npm test", "done | done"),
        ("cd x && npm run build && npm test", "done | done done"),
        ("cat a | npm test", "done | unknown done"),
        ("npm test | tail -5", "done | unknown"),
        ("set -o pipefail; npm test | tail -5", "done | done"),
        ("npm test; echo done", "done | unknown"),
        ("set -e; npm test; echo done", "done | done"),
        ("npm test || true", "done | unknown"),
        ("npm run lint || npm test", "done | unknown unknown"),
        ("npm test; exit $?", "done | done"),
        ("npm test | tail -5; exit ${PIPESTATUS[0]}", "done | done"),
        ("npm test &", "unknown | unknown"),
        ("for i in 1 2; do npm test; done", "done | unknown"),
        ("bash -c 'npm test; true' && npm run build", "done | unknown done"),
        ("npm test && echo ok", "done | done"),
        ("set -e; npm ci; set +e; npm test; code=$?; echo $code", "done | unknown unknown"),
        ("set -e; npm ci; npm test; echo ok", "done | done done"),
        ("set +o pipefail; npm test | tail", "done | unknown"),
        ("set -eo pipefail; npm test | tail; echo ok", "done | done"),
        ("set -e; npm test && echo ok; echo end", "done | unknown"),
        ("{ npm test; } &", "done | unknown"),
        ("set -e; { npm test; } || true; echo x", "done | unknown"),
        ("set -e\nrun() {\n  npm test\n}\necho x", "done | unknown unknown"),
        ("set -e\nrun () {\n  npm test\n}\necho x", "done | unknown unknown"),
        ("(set -e; npm ci); npm test; echo x", "done | unknown unknown"),
        ("npm run lint || (npm ci && npm test)", "done | unknown unknown unknown"),
        ("(cd x && npm test)", "done | done"),
        ("npm test && grep -q x log", "done | unknown done"),
        ("set -o pipefail; npm test | grep x", "done | unknown"),
    ] {
        assert_eq!(said(&hook("PostToolUse", "Bash", text, back.clone())), want, "{text}");
    }
    assert_eq!(said(&hook("PostToolUse", "PowerShell", "npm run build; if ($?) { npm test }", back.clone())), "done | done done");
    assert_eq!(said(&hook("PostToolUse", "PowerShell", "npm test | Select-Object -Last 5; exit $LASTEXITCODE", back)), "done | done");
    // A cmdlet that fails leaves no exit code: the tests may have been skipped without a word, except on the error output.
    let with = |stderr: &str| said(&hook("PostToolUse", "PowerShell", "cd web; if ($?) { npm test }", json!({"tool_response": {"stdout": "", "stderr": stderr}})));
    assert_eq!((with("").as_str(), with("cannot find path").as_str()), ("done | done", "done | unknown"));
}

#[test]
fn a_failure_is_given_to_a_step_only_when_there_is_no_doubt() {
    for (text, error, want) in [
        ("npm test", "Exit code 1\nboom", "failed | failed"),
        ("cd x && npm test && echo ok", "Exit code 1", "failed | failed"),
        ("cd x && npm test", "Exit code 1\nbash: line 1: cd: x: No such file or directory", "failed | not_run"),
        ("pytest", "Exit code 127\nbash: pytest: command not found", "failed | not_run"),
        ("npm run build && npm test", "Exit code 2", "failed | unknown unknown"),
        ("npm test; npm run lint", "Exit code 1", "failed | unknown failed"),
        ("npm test | grep FAIL", "Exit code 1", "unknown | unknown"),
        ("grep x a.txt", "Exit code 1", "unknown | unknown"),
        ("npm test", "Command timed out after 2m 0s", "failed | failed"),
    ] {
        assert_eq!(said(&hook("PostToolUseFailure", "Bash", text, json!({"error": error}))), want, "{text}");
    }
    assert_eq!(said(&hook("PostToolUseFailure", "Bash", "npm test", json!({"error": "x", "is_interrupt": true}))), "unknown | unknown");
}

#[test]
fn what_is_not_known_stays_unknown() {
    let post = |more: Value| said(&hook("PostToolUse", "Bash", "npm test", more));
    assert_eq!(post(json!({"tool_response": "3 passed, exit code 0"})), "done | done", "Codex: a text, never read");
    assert_eq!(post(json!({"tool_response": {"exit_code": 2}})), "failed | failed");
    assert_eq!(post(json!({"tool_response": {"exitCode": 0}})), "ok | ok");
    assert_eq!(post(json!({"tool_response": {"interrupted": true}})), "unknown | unknown");
    assert_eq!(post(json!({"tool_response": {"backgroundTaskId": "b1"}})), "unknown | unknown");
    assert_eq!(post(json!({"tool_input": {"command": "npm test", "run_in_background": true}})), "unknown | unknown");
    assert_eq!(said(&hook("PreToolUse", "Bash", "npm test", json!({}))), "pending | pending");
}

fn step(cwd: &str, command: &str) -> String {
    sum(&hook("PreToolUse", "Bash", command, json!({"cwd": cwd})))["steps"][0]["key"].as_str().unwrap().to_string()
}

#[test]
fn a_key_says_same_command_and_nothing_else() {
    let base = step("C:\\p", "npm test");
    for same in ["npm test | tail -3", "npm test 2>&1", "npm.cmd  test", "CI=1 npm test", "npm run lint; npm test", "timeout 60 npm test", "npm test --silent"] {
        let s = sum(&hook("PreToolUse", "Bash", same, json!({})));
        let found = s["steps"].as_array().unwrap().iter().any(|x| x["key"] == base.as_str());
        assert!(found, "{same}");
    }
    assert_eq!(step("C:\\", "cd p && npm test"), base);
    assert_eq!(step("/c/p", "npm test"), base);
    assert_ne!(step("C:\\q", "npm test"), base);
    assert_ne!(step("C:\\p", "npm test a"), base);
    assert_eq!(base.len(), 16);
    // Another session or another installation: other keys.
    let other = |v: Value, salt: [u8; 32]| summary(&v, || Some(salt)).unwrap()["steps"][0]["key"].as_str().unwrap().to_string();
    assert_ne!(other(hook("PreToolUse", "Bash", "npm test", json!({"session_id": "s2"})), SALT), base);
    assert_ne!(other(hook("PreToolUse", "Bash", "npm test", json!({})), [8; 32]), base);
    // No secret, no key.
    let bare = summary(&hook("PreToolUse", "Bash", "npm test", json!({})), || None).unwrap();
    assert_eq!(bare, json!({"steps": [{"kind": "test", "outcome": "pending"}], "outcome": "pending"}));
}

#[test]
fn a_run_covers_the_narrower_ones_and_no_other() {
    let first = |c: &str| sum(&hook("PreToolUse", "Bash", c, json!({})))["steps"][0].clone();
    let covers = |a: &str, b: &str| {
        let (a, b) = (first(a), first(b));
        a["covers"].is_string() && b["within"].as_array().is_some_and(|w| w.contains(&a["covers"]))
    };
    for (whole, narrow) in [
        ("npm test", "npm test -- a.js"),
        ("cargo test --workspace", "cargo test -p core faces"),
        ("pytest -q", "python -m pytest tests/test_a.py"),
        ("npx vitest run", "npx vitest run a.test.ts"),
        ("go test ./...", "go test ./pkg/a"),
        ("npm run test:unit", "npm run test:unit -- -t login"),
        ("cargo test", "cargo test faces"),
        ("cargo test --workspace", "cargo test"),
        ("cargo build", "cargo check"),
        ("cargo clippy --workspace", "cargo clippy -p core"),
        ("node --test tests/js/*.test.mjs", "node --test tests/js/verdict.test.mjs"),
        ("node --test", "node --test tests/js/verdict.test.mjs"),
        ("eslint .", "eslint src/a.js"),
    ] {
        assert!(covers(whole, narrow), "{whole} / {narrow}");
        assert!(!covers(narrow, whole), "{narrow} / {whole}");
    }
    for (one, other) in [
        ("npm test", "cd web && npm test"),
        ("npm run test:unit", "npm run test:e2e"),
        ("go test", "go test ./..."),
        ("cargo test", "cargo test --workspace"),
        ("cargo test", "cargo test -p core"),
        ("cargo test", "cargo test --all-features"),
        ("cargo check", "cargo build"),
        ("cargo build", "cargo test"),
        ("node --test tests/js/*.test.mjs", "node --test tests/other/a.test.mjs"),
        ("eslint a.js", "eslint b.js"),
        ("make test", "make test"),
        ("ls", "ls"),
    ] {
        assert!(!covers(one, other), "{one} / {other}");
    }
}

/// Every string of the summary is a fixed word or 16 hex digits, whatever the command.
#[test]
fn no_command_text_ever_leaves() {
    const FIXED: [&str; 14] =
        ["test", "build", "lint", "install", "delete", "push", "network", "other", "pending", "ok", "failed", "done", "not_run", "unknown"];
    fn strings(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::String(s) => out.push(s.clone()),
            Value::Array(a) => a.iter().for_each(|x| strings(x, out)),
            Value::Object(o) => o.iter().for_each(|(k, x)| {
                assert!(["steps", "kind", "key", "outcome", "covers", "within", "wide", "reads"].contains(&k.as_str()), "{k}");
                // The flags that are not words: present only when true.
                if k == "wide" || k == "reads" {
                    assert_eq!(x, &Value::Bool(true));
                } else {
                    strings(x, out)
                }
            }),
            _ => panic!("only text: {v}"),
        }
    }
    let odd = ["\"", "'", "$(", "`", "((((", "a\\", "<<", "<<E", "@'", "{", "&&", "| |", ">", "&", "é\u{0}", "$(`\"'"];
    let mut texts: Vec<String> = POSIX.iter().chain(POWER).map(|c| c.0.to_string()).chain(odd.iter().map(|s| s.to_string())).collect();
    texts.push("$(".repeat(5_000));
    texts.push("bash -c ".repeat(200));
    texts.push("a;".repeat(9_000));
    texts.push("x".repeat(100_000));
    texts.push(format!("npx {}", "-a ".repeat(20_000)));
    texts.push("! ".repeat(30_000));
    texts.push("A=1 ".repeat(15_000));
    // Every beginning of some rich lines: cut anywhere, a line must neither leak nor stop the relay.
    for rich in ["git commit -m \"$(cat <<'EOF'\nit's\nEOF\n)\" && (cd a; npm test) 2>&1 | tee x &", "$a = @'\nx\n'@; if ($?) { & \"a b.exe\" `\n c } # z"] {
        texts.extend(rich.char_indices().map(|(i, _)| rich[..i].to_string()));
    }
    for text in &texts {
        for tool in ["Bash", "PowerShell"] {
            for event in ["PreToolUse", "PostToolUse", "PostToolUseFailure"] {
                let marked = format!("{text} PRIVATE-MARK");
                for t in [text, &marked] {
                    let v = hook(event, tool, t, json!({"error": "Exit code 1\nPRIVATE-MARK", "tool_response": {"stdout": "PRIVATE-MARK"}}));
                    let mut out = Vec::new();
                    strings(&sum(&v), &mut out);
                    for s in out {
                        let key = s.len() == 16 && s.chars().all(|c| c.is_ascii_hexdigit());
                        assert!(key || FIXED.contains(&s.as_str()), "{s:?} left for {t:?}");
                    }
                    let body = String::from_utf8(filter_with(&serde_json::to_vec(&v).unwrap(), || Some(SALT)).unwrap()).unwrap();
                    assert!(!body.contains("PRIVATE-MARK"), "{body}");
                }
            }
        }
    }
}

#[test]
fn only_shell_tools_are_summed_up() {
    for (event, tool) in [("Stop", "Bash"), ("PreToolUse", "Read"), ("PreToolUse", "apply_patch"), ("PermissionRequest", "Bash")] {
        assert!(summary(&hook(event, tool, "npm test", json!({})), || Some(SALT)).is_none(), "{event} {tool}");
    }
    assert!(summary(&json!({"hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": {"command": ["npm", "test"]}}), || Some(SALT)).is_none());
}

#[test]
fn a_patch_gives_its_file_names_only() {
    let patch = "*** Begin Patch\n*** Update File: src/a.rs\n@@\n-PRIVATE-MARK\n+*** Add File: no\n*** Add File: docs/b.md\n+x\n*** Update File: src/a.rs\n*** End Patch";
    let v = hook("PostToolUse", "apply_patch", patch, json!({}));
    assert_eq!(patched_files(&v), ["src/a.rs", "docs/b.md"]);
    let body: Value = serde_json::from_slice(&filter_with(&serde_json::to_vec(&v).unwrap(), || Some(SALT)).unwrap()).unwrap();
    assert_eq!(body["files"], json!(["src/a.rs", "docs/b.md"]));
    assert!(body.get("file").is_none() && !body.to_string().contains("PRIVATE-MARK"));
    assert!(patched_files(&hook("PostToolUse", "Bash", patch, json!({}))).is_empty());
}

#[test]
fn the_secret_is_created_once_and_shared() {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("salt-{}", std::process::id()));
    assert!(salt_in(&dir).is_none(), "no data folder: nothing is created");
    std::fs::create_dir_all(&dir).unwrap();
    let first = salt_in(&dir).unwrap();
    assert_ne!(first, [0; 32]);
    assert_eq!(salt_in(&dir), Some(first));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temporary file left");
    std::fs::write(dir.join("relay.salt"), "short").unwrap();
    let again = salt_in(&dir).expect("a damaged secret is replaced");
    assert_ne!(again, first);
    assert_eq!(salt_in(&dir), Some(again));
    std::fs::remove_dir_all(&dir).unwrap();
}

fn wide_steps(tool: &str, text: &str) -> Vec<bool> {
    let input = json!({"hook_event_name": "PreToolUse", "tool_name": tool, "tool_input": {"command": text}, "session_id": "s", "cwd": "D:/work/app"});
    let out = summary(&input, || Some(SALT)).unwrap();
    out["steps"].as_array().unwrap().iter().filter(|s| s["kind"] == "delete").map(|s| s["wide"] == json!(true)).collect()
}

#[test]
fn a_deletion_that_can_take_many_things_is_flagged_and_nothing_of_it_leaves() {
    for text in [
        "rm -rf src",
        "rm -r -f ./docs",
        "rm --recursive photos",
        "rm *.rs",
        "rm -rf \"$DIR\"",
        "rm -rf .",
        "rm -rf build/../src",
        "rm -rf target src",
        "ls | xargs rm",
        "find . -name '*.log' -delete",
        "find -delete",
        "git reset --hard HEAD~3",
        "git clean -fdx",
        "git rm -r lib",
        "git stash clear",
        "docker system prune -a",
        "cd web && rm -rf src",
        "bash -c 'rm -rf src'",
        "rm -rf /tmp",
    ] {
        assert_eq!(wide_steps("Bash", text), [true], "{text}");
    }
    for text in ["Remove-Item -Recurse -Force .\\src", "Remove-Item C:\\x\\*.txt", "Get-ChildItem | Remove-Item", "rm -r -fo docs"] {
        assert_eq!(wide_steps("PowerShell", text), [true], "{text}");
    }
    assert_eq!(wide_steps("Bash", "cmd /c \"rd /s /q photos\""), [true]);
}

#[test]
fn an_ordinary_or_throwaway_deletion_is_not_flagged() {
    for text in [
        "rm notes.txt",
        "rm -f a.log b.log",
        "rm --force old.rs",
        "rmdir empty",
        "rm -rf node_modules",
        "rm -rf ./target/ dist web/build",
        "rm -rf D:/work/app/node_modules",
        "rm -rf /tmp/try-1",
        "rm -rf \"$TMPDIR/x\"",
        "rm -rf build/*",
        "find target -name '*.o' -delete",
        "git rm old.rs",
        "git rm -r --cached vendor",
        "git branch -d done",
        "git reset --hard --help",
    ] {
        assert!(wide_steps("Bash", text).iter().all(|w| !w), "{text}");
    }
    for text in ["rm -Force notes.txt", "del -Force notes.txt", "Remove-Item notes.txt -Force", "Remove-Item -Recurse -Force $env:TEMP\\x", "Remove-Item -Recurse -Force .\\node_modules -ErrorAction SilentlyContinue"] {
        assert_eq!(wide_steps("PowerShell", text), [false], "{text}");
    }
    let input = json!({"hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": {"command": "rm -rf holiday-photos"}, "session_id": "s", "cwd": "D:/w"});
    assert!(!summary(&input, || Some(SALT)).unwrap().to_string().contains("holiday"));
}

#[test]
fn what_throws_work_away_sends_or_installs_is_told() {
    check(
        "Bash",
        &[
            ("git checkout -- .", "delete"),
            ("git checkout -- src/a.rs", "delete"),
            ("git checkout HEAD~1 src/a.rs", "delete"),
            ("git -C ../x checkout .", "delete"),
            ("git checkout -f main", "delete"),
            ("git restore src/a.rs", "delete"),
            ("git restore -SW a.rs", "delete"),
            ("git switch --discard-changes main", "delete"),
            ("python -c \"import shutil; shutil.rmtree('x')\"", "delete"),
            ("python - <<'E'\nimport os\nos.remove('a')\nE", "delete"),
            ("python3 <<'E' | tail -3\nimport os\nos.remove('a')\nE\nls", "delete other"),
            ("node -e \"require('fs').rmSync('a')\"", "delete"),
            ("scp a.zip me@box:/srv", "push"),
            ("rsync -az dist/ box:/srv --delete", "push"),
            ("curl -T a.zip https://example.org/up", "push"),
            ("curl -F file=@a.zip https://example.org", "push"),
            ("curl --data-binary @a.json https://example.org", "push"),
            ("aws s3 cp a.zip s3://b/a.zip", "push"),
            ("npx playwright install", "install"),
            ("python -m playwright install chromium", "install"),
            ("uv tool install ruff", "install"),
            ("code --install-extension x.y", "install"),
            ("curl -F file=@localhost.zip https://example.org/upload", "push"),
            ("curl -H 'Origin: http://localhost' -T a https://example.org", "push"),
            ("curl -x http://localhost:8080 -T a example.org/up", "push"),
            ("curl -T a http://localhost.example.org/up", "push"),
            ("curl -d @a.json https://example.org", "push"),
            ("python -c \"import os; print('a'); os.remove('b')\"", "delete"),
            ("find . -name x -exec rm {} \\;", "delete"),
            ("find . -exec sudo rm {} +", "delete"),
            // The look-alikes.
            ("python -c \"print('os.remove(')\"", "other"),
            ("python - <<'E'\n# it's os.remove('a')\nprint(1)\nE", "other"),
            ("node -e \"console.log('rmSync(')\"", "other"),
            ("curl -F email=alice@example.org https://example.org", "network"),
            ("curl -F \"email=a <b@c.d>\" https://example.org", "network"),
            ("curl -d @- https://example.org", "network"),
            ("curl -T source.txt file:///tmp/copy.txt", "network"),
            ("curl -T a localhost:3000/up", "network"),
            ("curl -T a http://[::1]:3000/up", "network"),
            ("find . -name rm", "other"),
            ("find . -name rm -exec cat {} +", "other"),
            ("git checkout main", "other"),
            ("git checkout -b new origin/main", "other"),
            ("git restore --staged a.rs", "other"),
            ("git switch main", "other"),
            ("git commit -m \"git checkout -- .\"", "other"),
            ("cat > a.py <<'E'\nos.remove('a')\nE", "other"),
            ("python -c \"print(1)\"", "other"),
            ("scp me@box:/srv/a.zip .", "network"),
            ("scp a.zip D:/save", "network"),
            ("rsync -an dist/ box:/srv", "network"),
            ("curl -d mail=a@b.c https://example.org", "network"),
            ("curl -F file=@a.zip http://localhost:3000", "network"),
            ("aws s3 cp s3://b/a.zip .", "network"),
            ("npx playwright test", "test"),
        ],
    );
    check(
        "PowerShell",
        &[
            ("[IO.File]::Delete(\"x\")", "delete"),
            ("(Get-Item x).Delete()", "delete"),
            ("Invoke-RestMethod https://example.org -Method Put -InFile a.zip", "push"),
            ("Uninstall-Module x", "install"),
            ("Remove-Item a.txt -WhatIf", "other"),
            ("Install-Module Pester -WhatIf", "other"),
            ("Remove-Item a.txt -WhatIf:$false", "delete"),
        ],
    );
    for text in ["git checkout -- .", "git restore .", "git checkout -f main"] {
        assert_eq!(wide_steps("Bash", text), [true], "{text}");
    }
    assert_eq!(wide_steps("Bash", "git restore a.rs"), [false]);
}

fn reads(tool: &str, text: &str) -> bool {
    sum(&hook("PreToolUse", tool, text, json!({})))["reads"] == json!(true)
}

#[test]
fn a_command_that_only_looks_says_so() {
    for text in [
        "ls -la",
        "cd web && git status --short 2>&1 | head -5",
        "git -C ../x log --oneline -5; git diff HEAD~1 -- a.rs",
        "grep -rn \"a > b\" src 2>/dev/null | sort -u | uniq -c",
        "sed -n '1,20p' a.rs",
        "cat a | sed 's/a/b/g'",
        "awk -F: '{print $1}' a",
        "find . -name '*.rs' | xargs wc -l",
        "echo done",
        "git branch -a",
        "gh run list --limit 3",
        "cargo --version",
        "cat a.txt",
        "git remote -v",
        "uniq -c a",
        "LC_ALL=C sort a",
        "time ls",
        "timeout 5 cat a",
        "cat < a.txt",
        "cmd /c \"dir > nul\"",
        "bash -c 'ls | wc -l'",
        "for f in a b; do cat $f; done",
    ] {
        assert!(reads("Bash", text), "{text}");
    }
    for text in ["Get-ChildItem -Recurse | Where-Object { $_.Name -match 'x' } | Select-Object -First 3", "$a = Get-Content a.txt; $a", "Get-Content a 2>$null"] {
        assert!(reads("PowerShell", text), "{text}");
    }
}

#[test]
fn a_command_that_may_write_never_passes_for_reading() {
    for text in [
        "echo a > secrets/k.json",
        "echo a >> f",
        "ls >& f",
        "ls &> f",
        "cat <<E > f\nx\nE",
        "cat <<E\n$(rm a)\nE",
        "ls | tee f",
        "ls $(rm a)",
        "ls `rm a`",
        "for f in $(rm a); do ls; done",
        "cat <(rm a)",
        "sed -i s/a/b/ f",
        "sed 's/a/b/' -i f",
        "sed -n 'w f' a",
        "sed 's/a/b/w f' a",
        "sed 's/a/b/e' a",
        "awk '{print > \"f\"}' a",
        "awk '{system(\"rm a\")}' a",
        "sort -o f f",
        "sort -uo f f",
        "uniq a b",
        "find . -exec touch {} +",
        "find . -fprint f",
        "find . | xargs touch",
        "git -c core.pager='rm a' log",
        "git diff --output=f",
        "git branch new",
        "git stash",
        "git config user.name x",
        "git checkout main",
        "cp a b",
        "mv a b",
        "npm test",
        "cargo build",
        "python a.py",
        "./ls",
        "bash a.sh",
        "bash -c 'ls > f'",
        "ls; touch f",
        "ls 'unclosed",
        "f() { touch a; }; f",
        "curl -o f https://example.org",
        "uniq - out.txt",
        "uniq -- - -out",
        "git remote -v remove origin",
        "git tag -l -d x",
        "git ls-remote --upload-pack='touch a' .",
        "echo a > NUL",
        "echo a > '$null'",
        "ls > $null",
        "ls > /DEV/NULL",
        "cat < \"$(touch a; echo b)\"",
        "cat < <(touch a)",
        "cat <<< \"$(touch a)\"",
        "nohup cat a",
        "time -o f ls",
        "env -S 'touch a' ls",
        "PAGER='touch a' git log",
        "npx ls",
        "uv run ls",
        "mytool --version",
        "./cargo --version",
        "echo '-o f' | xargs sort",
        "ls | xargs uniq",
        "rg --hostname-bin=a x",
        "sort --compress-program=a f",
        "hostname new",
    ] {
        assert!(!reads("Bash", text), "{text}");
    }
    for text in [
        "Get-ChildItem > f",
        "Get-ChildItem > '$null'",
        "Get-ChildItem > /dev/null",
        "$f.IsReadOnly = $true",
        "$f.IsReadOnly=$true",
        "Remove-Item a -WhatIf",
        "Get-Content a | Set-Content b",
        "Get-Content a | Out-File b",
        "[IO.File]::WriteAllText('a','b')",
        "$x = [IO.File]::Create(\"a\")",
        "\"$(Remove-Item a)\"",
        "Get-ChildItem | Where-Object { Remove-Item $_ }",
        "Get-ChildItem | Where-Object { $_; Remove-Item $_ }",
        "Get-ChildItem | ForEach-Object { New-Item $_ }",
        "Get-Content (New-Item a)",
        "if (New-Item a) { ls }",
        "ls; if ($?) { New-Item a }",
    ] {
        assert!(!reads("PowerShell", text), "{text}");
    }
}
