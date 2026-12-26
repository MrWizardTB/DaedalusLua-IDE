//! busted: the results of a run, the marks beside `describe` and `it`, and runs of only
//! some of them. busted writes JSON through our output handler
//! (`lua/daedalus_busted.lua`), which also prints busted's own terminal output.

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use daedalus_ui::platform::env::Env;
use daedalus_ui::platform::ext::{Outcome, RunConfig, TestCase, TestMark, TestPick, TestReport};
use serde::Deserialize;

const HANDLER: &str = include_str!("../lua/daedalus_busted.lua");

/// The variable that tells our handler where to write.
pub const REPORT_VAR: &str = "DAEDALUS_TEST_REPORT";

/// Options of a run of only some tests: exact names (`--name`) and, for groups, Lua
/// patterns (`--filter`), one per line.
pub const NAMES: &str = "names";
pub const FILTERS: &str = "filters";

/// Is this a busted test file, by busted's own pattern (`_spec`) or the usual others?
pub fn is_test(file: &str) -> bool {
    let Some(name) = Path::new(file).file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let Some(stem) = name.strip_suffix(".lua") else {
        return false;
    };
    stem.ends_with("_spec") || stem.ends_with("_test") || stem.starts_with("test_")
}

/// `<cache>/lua/daedalus_busted.lua`, written again when it changed.
pub fn handler(env: &Env) -> Result<PathBuf, String> {
    let dir = env.cache.join("lua");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let file = dir.join("daedalus_busted.lua");
    if std::fs::read_to_string(&file).ok().as_deref() != Some(HANDLER) {
        std::fs::write(&file, HANDLER).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    Ok(file)
}

/// Where a run of this configuration writes its results; one file per window and
/// configuration.
pub fn report_file(env: &Env, c: &RunConfig) -> PathBuf {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (&c.kind, &c.target, &c.args, &c.dir, &c.options).hash(&mut h);
    env.cache
        .join("tests")
        .join(format!("busted-{}-{:016x}.json", std::process::id(), h.finish()))
}

/// The report file, empty of an earlier run, and its folder made.
pub fn fresh_report(env: &Env, c: &RunConfig) -> Result<PathBuf, String> {
    let report = report_file(env, c);
    if let Some(dir) = report.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::remove_file(&report).ok();
    Ok(report)
}

#[derive(Deserialize)]
struct Report {
    #[serde(default)]
    examples: Vec<Example>,
    #[serde(default)]
    errors: Vec<String>,
}

#[derive(Deserialize)]
struct Example {
    #[serde(default)]
    file: String,
    line: Option<usize>,
    #[serde(default)]
    groups: Vec<String>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    status: String,
    millis: Option<f64>,
    #[serde(default)]
    message: String,
    #[serde(default)]
    backtrace: Vec<String>,
}

/// A path busted wrote (`./spec/cart_spec.lua`, or whole), as a whole path.
fn whole(root: &Path, file: &str) -> PathBuf {
    let f = file.strip_prefix("./").unwrap_or(file);
    let p = Path::new(f);
    if p.is_absolute() { p.to_path_buf() } else { root.join(p) }
}

/// The first place of a backtrace in the project's own code (not in its rocks).
fn failed_at(root: &Path, backtrace: &[String]) -> Option<(PathBuf, usize)> {
    backtrace.iter().find_map(|l| {
        let mut parts = l.splitn(3, ':');
        let (file, line) = (parts.next()?, parts.next()?.parse::<usize>().ok()?);
        let path = whole(root, file);
        let own = path.starts_with(root)
            && !path
                .components()
                .any(|c| matches!(c.as_os_str().to_str(), Some("lua_modules" | ".luarocks")));
        (own && line > 0).then(|| (path, line - 1))
    })
}

/// Paths in a message made short: from the project folder.
fn tidy(root: &Path, message: &str) -> String {
    let mut prefix = root.to_string_lossy().into_owned();
    prefix.push('/');
    message.replace(&prefix, "").trim_end().to_string()
}

/// The results a run wrote: `None` when it wrote none (it did not start, or stopped).
pub fn read(path: &Path, root: &Path) -> Option<Result<TestReport, String>> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(parse(&text, root))
}

pub fn parse(text: &str, root: &Path) -> Result<TestReport, String> {
    let r: Report = serde_json::from_str(text).map_err(|e| format!("The test results could not be read: {e}"))?;
    let cases = r
        .examples
        .into_iter()
        .map(|e| {
            let outcome = match e.status.as_str() {
                "passed" => Outcome::Passed,
                "pending" | "skipped" => Outcome::Skipped,
                _ => Outcome::Failed,
            };
            let failed = if outcome == Outcome::Failed {
                failed_at(root, &e.backtrace)
            } else {
                None
            };
            TestCase {
                file: whole(root, &e.file),
                groups: e.groups,
                name: e.name,
                project: String::new(),
                line: e.line.and_then(|l| l.checked_sub(1)),
                outcome,
                millis: e.millis,
                message: tidy(root, &e.message),
                failed_at: failed,
            }
        })
        .collect();
    let errors = r
        .errors
        .into_iter()
        .map(|m| {
            // "spec/broken_spec.lua:1: unexpected symbol": the file it is about.
            let file = m
                .split_once(':')
                .map(|(f, _)| whole(root, f))
                .filter(|f| f.extension().is_some_and(|x| x == "lua"));
            (file, tidy(root, &m))
        })
        .collect();
    Ok(TestReport { cases, errors })
}

/// The first argument of a call when it is a plain string: its text, and whether it
/// is made at run time (`"adds " .. n`). `None` when it is not a string.
fn first_argument(rest: &str) -> Option<(String, bool)> {
    let t = rest.trim_start().strip_prefix('(')?.trim_start();
    let quote = t.chars().next()?;
    if quote != '"' && quote != '\'' {
        // `it(name, function()`: named at run time.
        return Some((String::new(), true));
    }
    let body = &t[1..];
    let mut out = String::new();
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(n) = chars.next() {
                    out.push(match n {
                        'n' => '\n',
                        't' => '\t',
                        o => o,
                    });
                }
            }
            c if c == quote => {
                let after = chars.as_str().trim_start();
                return Some((out, after.starts_with("..")));
            }
            c => out.push(c),
        }
    }
    None
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// The name a line calls, and the rest.
fn call_of(line: &str) -> (&str, &str) {
    let t = line.trim_start();
    let end = t.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(t.len());
    (&t[..end], &t[end..])
}

/// The tests and groups a file holds, for the marks beside them.
pub fn marks(text: &str) -> Vec<TestMark> {
    let mut out = Vec::new();
    // Open groups: their indent and name.
    let mut open: Vec<(usize, String)> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let t = line.trim();
        if t.is_empty() || t.starts_with("--") {
            continue;
        }
        let ind = indent(line);
        while open.last().is_some_and(|(i, _)| *i >= ind) {
            open.pop();
        }
        let groups: Vec<String> = open.iter().map(|(_, g)| g.clone()).collect();
        let (word, rest) = call_of(line);
        let block = rest.contains("function");
        match word {
            "describe" | "context" | "insulate" | "expose" if block => {
                let Some((name, filled)) = first_argument(rest) else {
                    continue;
                };
                out.push(TestMark {
                    line: n,
                    groups,
                    name: name.clone(),
                    group: true,
                    filled,
                });
                open.push((ind, name));
            }
            "it" | "spec" | "test" => {
                let Some((name, filled)) = first_argument(rest) else {
                    continue;
                };
                out.push(TestMark {
                    line: n,
                    groups,
                    name,
                    group: false,
                    filled,
                });
            }
            _ => {}
        }
    }
    out
}

/// A Lua pattern that matches `s` as it is.
pub fn pattern_quote(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if "^$()%.[]*+-?".contains(c) {
            out.push('%');
        }
        out.push(c);
    }
    out
}

/// A configuration that runs only these tests: each test by its whole name, each group
/// by the start of its tests' names, in the file of the first.
pub fn only(c: &RunConfig, root: &Path, tests: &[TestPick]) -> Option<RunConfig> {
    let first = tests.first()?;
    let rel = first
        .file
        .strip_prefix(root)
        .unwrap_or(&first.file)
        .to_string_lossy()
        .into_owned();
    let mut names = Vec::new();
    let mut filters = Vec::new();
    for t in tests {
        let mut whole: Vec<&str> = t.groups.iter().map(String::as_str).collect();
        whole.push(&t.name);
        let full = whole.join(" ");
        if t.group {
            filters.push(format!("^{} ", pattern_quote(&full)));
        } else {
            names.push(full);
        }
    }
    let mut out = c.clone();
    out.found = false;
    out.target = rel.clone();
    out.options.insert(NAMES.into(), names.join("\n"));
    out.options.insert(FILTERS.into(), filters.join("\n"));
    out.options.retain(|_, v| !v.is_empty());
    let file = rel.rsplit('/').next().unwrap_or(&rel);
    out.name = if tests.len() == 1 {
        format!("{file}: {}", first.name)
    } else {
        format!("{file} ({})", tests.len())
    };
    Some(out)
}

/// The arguments of `only`'s choices.
pub fn picked_args(c: &RunConfig) -> Vec<String> {
    let lines = |k: &str| {
        c.option(k)
            .lines()
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    let mut out: Vec<String> = lines(NAMES).into_iter().map(|n| format!("--name={n}")).collect();
    out.extend(lines(FILTERS).into_iter().map(|f| format!("--filter={f}")));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_files_by_name() {
        assert!(is_test("spec/cart_spec.lua"));
        assert!(is_test("test/cart_test.lua"));
        assert!(is_test("test/test_cart.lua"));
        assert!(!is_test("src/cart.lua"));
        assert!(!is_test("spec/cart_spec.rb"));
    }

    #[test]
    fn busted_marks() {
        let text = "local Cart = require('shop.cart')\n\ndescribe(\"Cart\", function()\n    it(\"is empty\", function()\n    end)\n\n    describe('total', function()\n        it(\"sums \" .. n, function() end)\n        it('says \\'hi\\'', function()\n        end)\n    end)\n    -- it('not a test', function() end)\n    pending(\"later\")\nend)\nit('alone', function() end)\n";
        let m = marks(text);
        let at = |l: usize| m.iter().find(|x| x.line == l).cloned().unwrap();
        assert_eq!((at(2).name.as_str(), at(2).group), ("Cart", true));
        assert_eq!(at(3).name, "is empty");
        assert_eq!(at(3).groups, vec!["Cart"]);
        assert_eq!(at(6).groups, vec!["Cart"]);
        assert!(at(7).filled);
        assert_eq!(at(8).name, "says 'hi'");
        assert_eq!(at(8).groups, vec!["Cart", "total"]);
        assert!(at(14).groups.is_empty());
        assert_eq!(m.len(), 6);
    }

    #[test]
    fn results_are_read() {
        let root = Path::new("/project");
        let json = r##"{"tool":"busted","errors":["spec/broken_spec.lua:1: unexpected symbol near '='"],"examples":[
          {"file":"spec/cart_spec.lua","line":4,"groups":["Cart"],"name":"is empty","status":"passed","millis":1.5,"backtrace":[]},
          {"file":"./spec/cart_spec.lua","line":9,"groups":["Cart","total"],"name":"sums","status":"failed",
           "message":"spec/cart_spec.lua:13: Expected objects to be equal. in /project/src/cart.lua",
           "backtrace":["lua_modules/share/lua/5.4/luassert/assert.lua:1:","spec/cart_spec.lua:13:"]},
          {"file":"spec/cart_spec.lua","line":21,"groups":["Cart"],"name":"later","status":"pending"}]}"##;
        let r = parse(json, root).unwrap();
        assert_eq!(r.cases.len(), 3);
        assert_eq!(r.cases[0].file, Path::new("/project/spec/cart_spec.lua"));
        assert_eq!((r.cases[0].line, r.cases[0].outcome), (Some(3), Outcome::Passed));
        assert_eq!(r.cases[1].outcome, Outcome::Failed);
        assert_eq!(
            r.cases[1].failed_at,
            Some((PathBuf::from("/project/spec/cart_spec.lua"), 12))
        );
        assert!(r.cases[1].message.ends_with("in src/cart.lua"));
        assert_eq!(r.cases[2].outcome, Outcome::Skipped);
        assert_eq!(r.errors[0].0, Some(PathBuf::from("/project/spec/broken_spec.lua")));
    }

    #[test]
    fn only_some_tests() {
        let root = Path::new("/project");
        let c = RunConfig {
            name: "All tests".into(),
            kind: "busted".into(),
            ..RunConfig::default()
        };
        let pick = |groups: &[&str], name: &str, group| TestPick {
            file: root.join("spec/cart_spec.lua"),
            groups: groups.iter().map(|g| (*g).to_string()).collect(),
            name: name.into(),
            line: Some(3),
            group,
        };
        let o = only(&c, root, &[pick(&["Cart", "total"], "sums the prices", false)]).unwrap();
        assert_eq!(o.target, "spec/cart_spec.lua");
        assert_eq!(picked_args(&o), vec!["--name=Cart total sums the prices"]);
        let o = only(&c, root, &[pick(&["Cart"], "a.b (x)", true)]).unwrap();
        assert_eq!(picked_args(&o), vec!["--filter=^Cart a%.b %(x%) "]);
        assert!(!o.options.contains_key(NAMES));
    }
}
