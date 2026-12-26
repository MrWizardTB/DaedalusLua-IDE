//! LuaRocks: the project's rockspecs, the rocks installed for it, and the luarocks
//! command. A project's rocks go in its own tree, `lua_modules`, as npm's packages go in
//! `node_modules`: nothing is installed for the whole computer.

use std::path::{Path, PathBuf};

use daedalus_ui::platform::env::Env;
use daedalus_ui::platform::ext::Launch;

use crate::interp;

pub const TREE: &str = "lua_modules";

pub const NO_LUAROCKS: &str = "LuaRocks was not found. Install it (luarocks.org, or your system's packages: \
     luarocks), then try again.";

/// The commands that work on a tree of rocks: they get the project's.
const TREE_COMMANDS: &[&str] = &[
    "install", "make", "build", "remove", "list", "show", "test", "purge", "path", "which", "doc",
];

/// What a rockspec says of its rock.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rockspec {
    /// From the project folder.
    pub file: String,
    pub package: String,
    pub version: String,
    pub dependencies: Vec<String>,
    pub test_dependencies: Vec<String>,
}

/// The project's rockspecs: at its top, and in a `rockspecs` folder.
pub fn rockspecs(root: &Path) -> Vec<Rockspec> {
    let mut files: Vec<PathBuf> = Vec::new();
    for dir in [root.to_path_buf(), root.join("rockspecs")] {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            files.extend(
                rd.flatten()
                    .map(|e| e.path())
                    .filter(|f| f.extension().is_some_and(|x| x == "rockspec")),
            );
        }
    }
    // The newest version first: "shop-dev-1" and "shop-1.2-1" sort by name, so a
    // `dev` rockspec, when there is one, is the one worked on.
    files.sort();
    files.reverse();
    files
        .iter()
        .filter_map(|f| {
            let text = std::fs::read_to_string(f).ok()?;
            let rel = f.strip_prefix(root).unwrap_or(f).to_string_lossy().into_owned();
            Some(parse(&rel, &text))
        })
        .collect()
}

/// The value of `key = "…"` at the start of a line.
fn string_of(text: &str, key: &str) -> String {
    text.lines()
        .find_map(|l| {
            let rest = l.trim_start().strip_prefix(key)?.trim_start().strip_prefix('=')?.trim();
            let q = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
            let body = &rest[1..];
            Some(body[..body.find(q)?].to_string())
        })
        .unwrap_or_default()
}

/// The strings of `key = { "…", "…" }`, which may take many lines.
fn list_of(text: &str, key: &str) -> Vec<String> {
    let mut at = 0;
    while let Some(i) = text[at..].find(key) {
        let start = at + i;
        at = start + key.len();
        // Only `key` as a whole word, at the start of its line.
        let line_start = text[..start].rfind('\n').map_or(0, |n| n + 1);
        if !text[line_start..start].trim().is_empty() {
            continue;
        }
        let rest = text[at..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else { continue };
        let Some(rest) = rest.trim_start().strip_prefix('{') else {
            continue;
        };
        let Some(end) = rest.find('}') else { continue };
        let body = &rest[..end];
        let b = body.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'-' && b.get(i + 1) == Some(&b'-') {
                // A comment: to the end of its line.
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            if b[i] == b'"' || b[i] == b'\'' {
                let q = b[i];
                let from = i + 1;
                let mut j = from;
                while j < b.len() && b[j] != q {
                    j += 1;
                }
                out.push(body[from..j].trim().to_string());
                i = j + 1;
                continue;
            }
            i += 1;
        }
        return out;
    }
    Vec::new()
}

pub fn parse(file: &str, text: &str) -> Rockspec {
    Rockspec {
        file: file.to_string(),
        package: string_of(text, "package"),
        version: string_of(text, "version"),
        dependencies: list_of(text, "dependencies"),
        test_dependencies: list_of(text, "test_dependencies"),
    }
}

/// The name of a dependency: "penlight >= 1.5" → "penlight".
pub fn dependency_name(dep: &str) -> &str {
    dep.split(|c: char| c.is_whitespace() || "<>=~".contains(c))
        .next()
        .unwrap_or(dep)
}

/// A rock installed in the project's tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub name: String,
    pub version: String,
}

/// The rocks in `lua_modules`, for every Lua version it holds rocks of.
pub fn installed(root: &Path) -> Vec<Installed> {
    let base = root.join(TREE).join("lib").join("luarocks");
    let mut out = Vec::new();
    let Ok(trees) = std::fs::read_dir(&base) else {
        return out;
    };
    for t in trees.flatten() {
        if !t.file_name().to_string_lossy().starts_with("rocks-") {
            continue;
        }
        for rock in std::fs::read_dir(t.path()).into_iter().flatten().flatten() {
            if !rock.path().is_dir() {
                continue;
            }
            let name = rock.file_name().to_string_lossy().into_owned();
            for v in std::fs::read_dir(rock.path()).into_iter().flatten().flatten() {
                if v.path().is_dir() {
                    out.push(Installed {
                        name: name.clone(),
                        version: v.file_name().to_string_lossy().into_owned(),
                    });
                }
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out.dedup();
    out
}

/// `luarocks ARGS`, for the project: its tree for the commands that use one, and the
/// Lua version of the project's Lua.
pub fn launch(env: &Env, root: &Path, args: &[String]) -> Result<Launch, String> {
    let i = interp::resolve(env, root);
    let luarocks = interp::tool(env, root, i.as_ref(), "luarocks").ok_or(NO_LUAROCKS)?;
    let mut l = Launch::new(luarocks, &[]);
    l.args = project_args(root, i.as_ref().map(interp::Interpreter::minor), args);
    l.dir = root.to_path_buf();
    Ok(l)
}

/// The arguments for luarocks: `--tree` before a tree command, unless one is given.
pub fn project_args(root: &Path, minor: Option<&str>, args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let command = args.iter().find(|a| !a.starts_with('-')).map(String::as_str);
    let has_tree = args
        .iter()
        .any(|a| a.starts_with("--tree") || a == "--local" || a == "--global");
    if command.is_some_and(|c| TREE_COMMANDS.contains(&c)) && !has_tree {
        out.push(format!("--tree={}", root.join(TREE).to_string_lossy()));
    }
    if let Some(v) = minor
        && !args.iter().any(|a| a.starts_with("--lua-version"))
    {
        out.push(format!("--lua-version={v}"));
    }
    out.extend(args.iter().cloned());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPEC: &str = r#"package = "shop"
version = "1.0-1"
source = { url = "git+https://example.com/shop.git" }
dependencies = {
   "lua >= 5.1", -- the language
   'penlight ~> 1.13',
   "lpeg",
}
test_dependencies = { "busted" }
build = { type = "builtin", modules = { shop = "src/shop/init.lua" } }
"#;

    #[test]
    fn a_rockspec_is_read() {
        let r = parse("shop-1.0-1.rockspec", SPEC);
        assert_eq!((r.package.as_str(), r.version.as_str()), ("shop", "1.0-1"));
        assert_eq!(r.dependencies, vec!["lua >= 5.1", "penlight ~> 1.13", "lpeg"]);
        assert_eq!(r.test_dependencies, vec!["busted"]);
        assert_eq!(dependency_name("penlight ~> 1.13"), "penlight");
        assert_eq!(dependency_name("lpeg"), "lpeg");
    }

    #[test]
    fn the_projects_tree_is_used() {
        let root = Path::new("/p");
        let a = |s: &[&str]| s.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
        assert_eq!(
            project_args(root, Some("5.4"), &a(&["install", "busted"])),
            a(&["--tree=/p/lua_modules", "--lua-version=5.4", "install", "busted"])
        );
        assert_eq!(
            project_args(root, None, &a(&["install", "--local", "busted"])),
            a(&["install", "--local", "busted"])
        );
        assert_eq!(
            project_args(root, None, &a(&["search", "lpeg"])),
            a(&["search", "lpeg"])
        );
    }

    #[test]
    fn installed_rocks_are_listed() {
        let root = std::env::temp_dir().join(format!("daedalus-lua-rocks-{}", std::process::id()));
        let r = root.join("lua_modules/lib/luarocks/rocks-5.4");
        std::fs::create_dir_all(r.join("busted/2.3.0-1")).unwrap();
        std::fs::create_dir_all(r.join("say/1.4.1-3")).unwrap();
        std::fs::write(r.join("manifest"), "").unwrap();
        let all = installed(&root);
        assert_eq!(all.len(), 2);
        assert_eq!((all[0].name.as_str(), all[0].version.as_str()), ("busted", "2.3.0-1"));
        std::fs::remove_dir_all(&root).ok();
    }
}
