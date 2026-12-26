//! LuaLS (lua-language-server) for completion, errors as you type, hovers, Go to
//! Declaration, Find Usages, Rename, hints and Reformat Code; StyLua for Reformat Code
//! in projects that ask for it (a `stylua.toml`). Both are downloaded once (see
//! `fetch`), or the user's own on the PATH.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use daedalus_ui::platform::env::Env;
use daedalus_ui::platform::ext::{Formatter, Launch, ServerSpec};
use daedalus_ui::platform::process;
use daedalus_ui::platform::project::Project;
use serde_json::{Value, json};

use crate::fetch::{self, Pinned};
use crate::interp;

pub const LUALS: &str = "lua-language-server";
pub const STYLUA: &str = "stylua";

pub const MISSING: &str = "LuaLS is downloaded once: Settings › Languages & Frameworks › Lua.";

const LUALS_ABOUT: &str =
    "Completion, errors as you type, hovers, Go to Declaration, Find Usages, Rename and Reformat Code.";
const STYLUA_ABOUT: &str = "Reformat Code for projects with a stylua.toml.";

macro_rules! luals {
    ($target:literal, $sha:literal, $size:literal) => {
        Pinned {
            id: LUALS,
            name: "LuaLS",
            version: "3.19.4",
            url: concat!(
                "https://github.com/LuaLS/lua-language-server/releases/download/3.19.4/lua-language-server-3.19.4-",
                $target,
                ".tar.gz"
            ),
            sha256: $sha,
            size: $size,
            folder: "lua-language-server-3.19.4",
            inside: "bin/lua-language-server",
            licence: "MIT",
            about: LUALS_ABOUT,
        }
    };
}

macro_rules! stylua {
    ($target:literal, $sha:literal, $size:literal) => {
        Pinned {
            id: STYLUA,
            name: "StyLua",
            version: "2.7.0",
            url: concat!(
                "https://github.com/JohnnyMorganz/StyLua/releases/download/v2.7.0/stylua-",
                $target,
                ".zip"
            ),
            sha256: $sha,
            size: $size,
            folder: "stylua-2.7.0",
            inside: "stylua",
            licence: "MPL-2.0",
            about: STYLUA_ABOUT,
        }
    };
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod pins {
    use super::*;
    pub static LUALS_PIN: Pinned = luals!(
        "linux-x64",
        "a43117ea088ff99c5b312e57c2d491d5fe4d31c9014550778d95aee1e356a558",
        3_721_552
    );
    pub static STYLUA_PIN: Pinned = stylua!(
        "linux-x86_64",
        "0614b17b21f02f8ac6f39723c5a2f1920c3421ecefa4e5a79e0e7a871d821849",
        3_329_913
    );
}
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
mod pins {
    use super::*;
    pub static LUALS_PIN: Pinned = luals!(
        "linux-arm64",
        "daf2d6378fb77f33276918503e2bef365c68f5b53961e0a6a66ae22657340e6d",
        2_632_765
    );
    pub static STYLUA_PIN: Pinned = stylua!(
        "linux-aarch64",
        "c5e4b625c4b2c64ba12b43e3ad762c379c8d61610e144500c29a35547eb83c32",
        3_317_497
    );
}
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
mod pins {
    use super::*;
    pub static LUALS_PIN: Pinned = luals!(
        "darwin-x64",
        "3072a274b6b912a3b5c683d908f54d25be24b09df89a2f4eef39376766087bd4",
        2_340_857
    );
    pub static STYLUA_PIN: Pinned = stylua!(
        "macos-x86_64",
        "c09647cf6c73b12f943b9423503663e5dc993ba9962fb844e515616aaa595e6d",
        3_140_762
    );
}
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod pins {
    use super::*;
    pub static LUALS_PIN: Pinned = luals!(
        "darwin-arm64",
        "989887857042ee424e0685f2c75cf0081e4e939a56ffcbac4b4a393988066993",
        3_314_074
    );
    pub static STYLUA_PIN: Pinned = stylua!(
        "macos-aarch64",
        "34490cc709eecb943296cd4604580a723d875d456a61cf7403875bfd49e486dc",
        3_049_471
    );
}

/// Everything the plugin downloads, for this computer.
#[cfg(any(
    all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")),
    all(target_os = "macos", any(target_arch = "x86_64", target_arch = "aarch64"))
))]
pub fn pinned() -> Vec<&'static Pinned> {
    vec![&pins::LUALS_PIN, &pins::STYLUA_PIN]
}

#[cfg(not(any(
    all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")),
    all(target_os = "macos", any(target_arch = "x86_64", target_arch = "aarch64"))
)))]
pub fn pinned() -> Vec<&'static Pinned> {
    Vec::new()
}

fn pin(id: &str) -> Option<&'static Pinned> {
    pinned().into_iter().find(|p| p.id == id)
}

/// A tool's program: the downloaded one, else the user's own on the PATH.
pub fn program(env: &Env, id: &str) -> Option<PathBuf> {
    pin(id)
        .and_then(|p| p.path(env))
        .filter(|p| p.is_file())
        .or_else(|| env.find(id))
}

/// The pinned tools that are neither downloaded nor the user's own.
pub fn missing(env: &Env) -> Vec<&'static Pinned> {
    pinned()
        .into_iter()
        .filter(|p| !fetch::installed(env, p) && env.find(p.id).is_none())
        .collect()
}

/// What the project uses that LuaLS has its own definitions of (`${3rd}`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Uses {
    pub love: bool,
    pub busted: bool,
    pub openresty: bool,
}

/// Is this a LÖVE game? A `conf.lua`, or a `main.lua` that defines `love.*` callbacks.
pub fn is_love(root: &Path) -> bool {
    let calls_love = |f: &str| {
        std::fs::read_to_string(root.join(f)).is_ok_and(|t| t.contains("function love.") || t.contains("love."))
    };
    root.join("main.lua").is_file() && (calls_love("main.lua") || calls_love("conf.lua"))
}

pub fn uses(root: &Path) -> Uses {
    let nginx = ["nginx.conf", "conf/nginx.conf"]
        .iter()
        .any(|f| std::fs::read_to_string(root.join(f)).is_ok_and(|t| t.contains("_by_lua")));
    Uses {
        love: is_love(root),
        busted: root.join(".busted").is_file() || root.join("spec").is_dir(),
        openresty: nginx,
    }
}

/// LuaLS's settings (the "Lua" section) for a project: the Lua it runs with, where its
/// modules and rocks are, and the definitions of what it uses. A `.luarc.json` in the
/// project is read after these, so it wins.
pub fn config(runtime: &str, minor: &str, root: &Path, u: Uses) -> Value {
    let runtime = if u.love { "LuaJIT" } else { runtime };
    let mut library: Vec<String> = Vec::new();
    let rocks = root.join("lua_modules").join("share").join("lua").join(minor);
    if rocks.is_dir() {
        library.push(rocks.to_string_lossy().into_owned());
    }
    for (on, name) in [
        (u.love, "love2d"),
        (u.busted, "busted"),
        (u.busted, "luassert"),
        (u.openresty, "OpenResty"),
    ] {
        if on {
            library.push(format!("${{3rd}}/{name}/library"));
        }
    }
    json!({
        "runtime": {
            "version": runtime,
            "path": ["?.lua", "?/init.lua", "src/?.lua", "src/?/init.lua"],
        },
        "workspace": {
            // The IDE says what the project uses: LuaLS asks nothing.
            "checkThirdParty": false,
            "library": library,
            "ignoreDir": [".git", "lua_modules", ".luarocks", "node_modules"],
        },
        "telemetry": {"enable": false},
        "hint": {"enable": true, "setType": false, "paramName": "Literal", "arrayIndex": "Disable"},
        "completion": {"callSnippet": "Replace", "keywordSnippet": "Replace"},
        "format": {"enable": true},
        "diagnostics": {"workspaceDelay": 1500},
    })
}

/// The settings of the project LuaLS last started for, for when it asks.
static NOW: Mutex<Option<Value>> = Mutex::new(None);

fn options(env: &Env, root: &Path) -> Value {
    let i = interp::resolve(env, root);
    let c = config(
        i.as_ref().map_or("Lua 5.4", interp::Interpreter::runtime),
        i.as_ref().map_or("5.4", interp::Interpreter::minor),
        root,
        uses(root),
    );
    if let Ok(mut now) = NOW.lock() {
        *now = Some(c.clone());
    }
    json!({"settings": {"Lua": c}})
}

/// LuaLS writes its log and the definitions it makes into this edition's cache, not
/// into the shared servers folder.
fn launch_luals(env: &Env) -> Option<Launch> {
    let server = program(env, LUALS)?;
    let dir = env.cache.join("luals");
    let log = dir.join("log");
    let meta = dir.join("meta");
    std::fs::create_dir_all(&log).ok();
    std::fs::create_dir_all(&meta).ok();
    let mut l = Launch::new(server, &[]);
    l.args = vec![
        format!("--logpath={}", log.to_string_lossy()),
        format!("--metapath={}", meta.to_string_lossy()),
    ];
    Some(l)
}

pub fn all() -> Vec<ServerSpec> {
    vec![ServerSpec {
        id: "luals",
        name: "LuaLS",
        languages: &["lua"],
        launch: launch_luals,
        options,
        settings: |section| match section {
            "Lua" => NOW.lock().ok().and_then(|n| n.clone()).unwrap_or(Value::Null),
            _ => Value::Null,
        },
        missing: MISSING,
        ..ServerSpec::default()
    }]
}

/// StyLua's own settings file in the project, which makes it the formatter.
pub fn stylua_config(p: &Project) -> bool {
    p.has("stylua.toml") || p.has(".stylua.toml")
}

/// StyLua, for projects with its settings file; LuaLS formats the others.
pub fn formatters() -> Vec<Formatter> {
    vec![Formatter {
        name: "StyLua",
        languages: &["lua"],
        wanted: |p, _| stylua_config(p),
        run: stylua,
    }]
}

fn stylua(env: &Env, p: &Project, file: &Path, text: &str) -> Result<String, String> {
    let program = program(env, STYLUA).ok_or("StyLua is downloaded once: Settings › Languages & Frameworks › Lua.")?;
    let path = file.to_string_lossy().into_owned();
    // The file's path finds the nearest stylua.toml; the text comes on stdin.
    let l = Launch::new(program, &["--stdin-filepath", &path, "-"]);
    let ran = process::outputs(env, &l, &p.root, Some(text.to_string()), Duration::from_secs(20))?;
    if ran.ok {
        Ok(ran.out)
    } else {
        Err(ran.err.trim().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pin_is_whole() {
        for p in pinned() {
            assert_eq!(p.sha256.len(), 64, "{}", p.id);
            assert!(p.url.starts_with("https://github.com/"), "{}", p.id);
            assert!(p.url.contains(p.version), "{}", p.id);
            assert!(p.size > 1_000_000, "{}", p.id);
        }
    }

    #[test]
    fn settings_follow_the_project() {
        let root = std::env::temp_dir().join(format!("daedalus-lua-servers-{}", std::process::id()));
        std::fs::create_dir_all(root.join("spec")).unwrap();
        std::fs::create_dir_all(root.join("lua_modules/share/lua/5.4")).unwrap();
        std::fs::write(root.join("main.lua"), "function love.draw() end\n").unwrap();
        let u = uses(&root);
        assert_eq!(
            u,
            Uses {
                love: true,
                busted: true,
                openresty: false
            }
        );
        let c = config("Lua 5.4", "5.4", &root, u);
        assert_eq!(c["runtime"]["version"], "LuaJIT", "LÖVE is LuaJIT");
        assert_eq!(c["workspace"]["checkThirdParty"], false);
        let lib: Vec<&str> = c["workspace"]["library"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert!(lib[0].ends_with("lua_modules/share/lua/5.4"));
        assert!(lib.contains(&"${3rd}/love2d/library"));
        assert!(lib.contains(&"${3rd}/busted/library"));
        let plain = config("Lua 5.3", "5.3", Path::new("/nowhere"), Uses::default());
        assert_eq!(plain["runtime"]["version"], "Lua 5.3");
        assert_eq!(plain["workspace"]["library"], json!([]));
        std::fs::remove_dir_all(&root).ok();
    }
}
