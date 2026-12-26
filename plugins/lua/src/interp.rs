//! The Lua a project runs with: one chosen for it, else a hererocks environment in the
//! project, else the first Lua on the PATH. Its version tells LuaLS which Lua the code
//! is written for, and which `lua_modules` folder holds the project's rocks.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use daedalus_ui::platform::env::Env;
use daedalus_ui::platform::ext::Launch;
use daedalus_ui::platform::process;

pub const NO_LUA: &str = "Lua was not found. Install it (lua.org, your system's packages such as lua5.4, \
     or hererocks), then choose it in Settings › Languages & Frameworks › Lua.";

/// The programs looked for on the PATH, in this order.
pub const NAMES: &[&str] = &[
    "lua", "lua5.4", "lua54", "luajit", "lua5.5", "lua5.3", "lua53", "lua5.2", "lua5.1", "lua51",
];

/// A Lua interpreter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interpreter {
    pub lua: PathBuf,
    /// "Lua 5.4.6", "LuaJIT 2.1.1703358377"; empty when it did not say.
    pub version: String,
    /// Where it was found: "PATH", "hererocks", "chosen".
    pub from: &'static str,
}

impl Interpreter {
    pub fn label(&self, env: &Env) -> String {
        let v = if self.version.is_empty() { "Lua" } else { &self.version };
        format!("{v} — {}", env.short(&self.lua))
    }

    /// The runtime LuaLS checks the code against: "Lua 5.4", "LuaJIT".
    pub fn runtime(&self) -> &'static str {
        runtime_of(&self.version)
    }

    /// "5.4", for the folders of rocks (`lua_modules/share/lua/5.4`).
    pub fn minor(&self) -> &'static str {
        match self.runtime() {
            "Lua 5.1" | "LuaJIT" => "5.1",
            "Lua 5.2" => "5.2",
            "Lua 5.3" => "5.3",
            "Lua 5.5" => "5.5",
            _ => "5.4",
        }
    }
}

/// The LuaLS runtime for what `lua -v` said.
pub fn runtime_of(version: &str) -> &'static str {
    if version.starts_with("LuaJIT") {
        return "LuaJIT";
    }
    let number = version.strip_prefix("Lua ").unwrap_or(version);
    match number.get(..3) {
        Some("5.1") => "Lua 5.1",
        Some("5.2") => "Lua 5.2",
        Some("5.3") => "Lua 5.3",
        Some("5.5") => "Lua 5.5",
        _ => "Lua 5.4",
    }
}

/// What `-v` says, once per program: "Lua 5.4.6", "LuaJIT 2.1.0-beta3".
pub fn version_of(lua: &Path) -> String {
    static SEEN: Mutex<Option<HashMap<PathBuf, String>>> = Mutex::new(None);
    if let Some(v) = SEEN.lock().ok().and_then(|s| s.as_ref()?.get(lua).cloned()) {
        return v;
    }
    let l = Launch::new(lua, &["-v"]);
    let said = process::outputs(&Env::default(), &l, Path::new("/"), None, Duration::from_secs(5))
        .map(|r| format!("{} {}", r.out, r.err))
        .unwrap_or_default();
    let v = parse_version(&said);
    if let Ok(mut s) = SEEN.lock() {
        s.get_or_insert_with(HashMap::new).insert(lua.to_path_buf(), v.clone());
    }
    v
}

/// "Lua 5.4.6  Copyright (C) 1994-2023 Lua.org, PUC-Rio" → "Lua 5.4.6".
pub fn parse_version(said: &str) -> String {
    let t = said.trim();
    let mut w = t.split_whitespace();
    match (w.next(), w.next()) {
        (Some(name @ ("Lua" | "LuaJIT")), Some(number)) => format!("{name} {number}"),
        _ => String::new(),
    }
}

/// The file the choices are kept in, by project folder.
pub fn choices_file(env: &Env) -> PathBuf {
    env.config.join("lua-interpreters.json")
}

pub fn choices(file: &Path) -> BTreeMap<String, String> {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// Keeps the choice for a project; empty goes back to automatic.
pub fn choose(env: &Env, root: &Path, lua: &str) -> Result<(), String> {
    let file = choices_file(env);
    let mut all = choices(&file);
    let key = root.to_string_lossy().into_owned();
    if lua.is_empty() {
        all.remove(&key);
    } else {
        all.insert(key, lua.to_string());
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
    std::fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))
}

/// A hererocks environment in the project's top folder: a folder with `bin/lua` and
/// `bin/luarocks` both.
pub fn project_env(root: &Path) -> Option<Interpreter> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    dirs.into_iter().find_map(|d| {
        let bin = d.join("bin");
        let lua = ["lua", "luajit"].iter().map(|n| bin.join(n)).find(|p| p.is_file())?;
        bin.join("luarocks").is_file().then(|| Interpreter {
            version: version_of(&lua),
            lua,
            from: "hererocks",
        })
    })
}

/// Every Lua found on the PATH and in the project, each once.
pub fn all(env: &Env, root: &Path) -> Vec<Interpreter> {
    let mut out: Vec<Interpreter> = project_env(root).into_iter().collect();
    for n in NAMES {
        if let Some(lua) = env.find(n) {
            let real = std::fs::canonicalize(&lua).unwrap_or_else(|_| lua.clone());
            let seen = out
                .iter()
                .any(|i| std::fs::canonicalize(&i.lua).unwrap_or_else(|_| i.lua.clone()) == real);
            if !seen {
                out.push(Interpreter {
                    version: version_of(&lua),
                    lua,
                    from: "PATH",
                });
            }
        }
    }
    out
}

/// The project's Lua, as chosen or found.
pub fn resolve(env: &Env, root: &Path) -> Option<Interpreter> {
    let chosen = choices(&choices_file(env));
    if let Some(lua) = chosen.get(root.to_string_lossy().as_ref()).map(PathBuf::from)
        && lua.is_file()
    {
        return Some(Interpreter {
            version: version_of(&lua),
            lua,
            from: "chosen",
        });
    }
    resolve_unchosen(env, root)
}

/// The Lua found without a choice.
pub fn resolve_unchosen(env: &Env, root: &Path) -> Option<Interpreter> {
    project_env(root).or_else(|| {
        NAMES.iter().find_map(|n| {
            let lua = env.find(n)?;
            Some(Interpreter {
                version: version_of(&lua),
                lua,
                from: "PATH",
            })
        })
    })
}

pub fn need(env: &Env, root: &Path) -> Result<Interpreter, String> {
    resolve(env, root).ok_or_else(|| NO_LUA.to_string())
}

/// Where a program of the project is looked for first: `lua_modules/bin` (rocks
/// installed with `--tree lua_modules`), the hererocks environment's `bin`, then the
/// user's `~/.luarocks/bin`.
pub fn bin_dirs(env: &Env, root: &Path, i: Option<&Interpreter>) -> Vec<PathBuf> {
    let mut out = vec![root.join("lua_modules").join("bin")];
    if let Some(dir) = i.filter(|i| i.from == "hererocks").and_then(|i| i.lua.parent()) {
        out.push(dir.to_path_buf());
    }
    out.push(env.home.join(".luarocks").join("bin"));
    out
}

/// A program of the project's tools (busted, luarocks), from its own folders first.
pub fn tool(env: &Env, root: &Path, i: Option<&Interpreter>, name: &str) -> Option<PathBuf> {
    bin_dirs(env, root, i)
        .into_iter()
        .map(|d| d.join(name))
        .find(|p| p.is_file())
        .or_else(|| env.find(name))
}

/// `LUA_PATH` and `LUA_CPATH` for runs: the project's `src` and its `lua_modules` first,
/// then Lua's own (`;;`).
pub fn vars(root: &Path, i: &Interpreter) -> Vec<(String, String)> {
    let v = i.minor();
    let modules = root.join("lua_modules");
    let m = modules.to_string_lossy();
    let path = format!(
        "./?.lua;./?/init.lua;./src/?.lua;./src/?/init.lua;{m}/share/lua/{v}/?.lua;{m}/share/lua/{v}/?/init.lua;;"
    );
    let cpath = format!("./?.so;{m}/lib/lua/{v}/?.so;;");
    let suffix = match v {
        "5.1" => "",
        "5.2" => "_5_2",
        "5.3" => "_5_3",
        "5.5" => "_5_5",
        _ => "_5_4",
    };
    vec![
        (format!("LUA_PATH{suffix}"), path),
        (format!("LUA_CPATH{suffix}"), cpath),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_and_runtimes() {
        assert_eq!(
            parse_version("Lua 5.4.6  Copyright (C) 1994-2023 Lua.org, PUC-Rio\n"),
            "Lua 5.4.6"
        );
        assert_eq!(
            parse_version("LuaJIT 2.1.1703358377 -- Copyright (C) 2005-2023 Mike Pall."),
            "LuaJIT 2.1.1703358377"
        );
        assert_eq!(parse_version("bash: no"), "");
        assert_eq!(runtime_of("Lua 5.1.5"), "Lua 5.1");
        assert_eq!(runtime_of("Lua 5.3.6"), "Lua 5.3");
        assert_eq!(runtime_of("LuaJIT 2.1"), "LuaJIT");
        assert_eq!(runtime_of(""), "Lua 5.4");
        let i = Interpreter {
            lua: "/usr/bin/luajit".into(),
            version: "LuaJIT 2.1".into(),
            from: "PATH",
        };
        assert_eq!(i.minor(), "5.1");
    }

    #[test]
    fn paths_by_version() {
        let i = Interpreter {
            lua: "/usr/bin/lua5.4".into(),
            version: "Lua 5.4.6".into(),
            from: "PATH",
        };
        let v = vars(Path::new("/p"), &i);
        assert_eq!(v[0].0, "LUA_PATH_5_4");
        assert!(v[0].1.contains("/p/lua_modules/share/lua/5.4/?.lua"));
        assert!(v[0].1.ends_with(";;"));
        let jit = Interpreter {
            version: "LuaJIT 2.1".into(),
            ..i
        };
        assert_eq!(vars(Path::new("/p"), &jit)[1].0, "LUA_CPATH");
    }

    #[test]
    fn a_hererocks_env_is_found() {
        let root = std::env::temp_dir().join(format!("daedalus-lua-interp-{}", std::process::id()));
        let bin = root.join("lua54").join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("lua"), "").unwrap();
        assert_eq!(project_env(&root), None, "no luarocks beside it");
        std::fs::write(bin.join("luarocks"), "").unwrap();
        let i = project_env(&root).unwrap();
        assert_eq!((i.lua, i.from), (bin.join("lua"), "hererocks"));
        std::fs::remove_dir_all(&root).ok();
    }
}
