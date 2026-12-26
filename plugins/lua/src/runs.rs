//! What can be run in a Lua project: a Lua file with the project's Lua, a LÖVE game,
//! the busted tests, and LuaRocks's commands.

use std::path::Path;
use std::sync::Arc;

use daedalus_ui::platform::env::Env;
use daedalus_ui::platform::ext::{DebugLaunch, Launch, RunConfig, RunType, TestMark, TestPick, TestReport};
use daedalus_ui::platform::project::Project;

use crate::{debug, interp, rocks, servers, testing};

pub fn all() -> [Arc<dyn RunType>; 4] {
    // The program first, so a new project's Run starts it; a spec file still runs as a
    // test, as the script leaves test files to busted.
    [Arc::new(Love), Arc::new(Script), Arc::new(Busted), Arc::new(LuaRocks)]
}

/// Arguments as a shell would split them, with quotes but no escapes.
pub fn words(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut quote = None;
    let mut open = false;
    for c in s.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => {
                quote = Some(c);
                if !open {
                    out.push(String::new());
                    open = true;
                }
            }
            (None, c) if c.is_whitespace() => open = false,
            (_, c) => {
                if !open {
                    out.push(String::new());
                    open = true;
                }
                if let Some(w) = out.last_mut() {
                    w.push(c);
                }
            }
        }
    }
    out
}

fn relative(p: &Project, file: &Path) -> String {
    p.relative(file).to_string_lossy().into_owned()
}

/// The configuration's own arguments, folder and variables, after what the run type set.
fn with_args(mut l: Launch, c: &RunConfig, p: &Project) -> Launch {
    l.args.extend(words(&c.args));
    if !c.dir.is_empty() {
        l.dir = p.root.join(&c.dir);
    }
    l.env.extend(c.env.iter().cloned());
    l
}

/// The project's Lua, with its modules and rocks on `LUA_PATH`.
pub fn lua_launch(p: &Project, env: &Env, args: &[&str]) -> Result<Launch, String> {
    let i = interp::need(env, &p.root)?;
    let mut l = Launch::new(&i.lua, args);
    l.env = interp::vars(&p.root, &i);
    Ok(l)
}

/// A Lua file.
pub struct Script;

impl RunType for Script {
    fn id(&self) -> &'static str {
        "lua"
    }
    fn name(&self) -> &'static str {
        "Lua script"
    }
    fn icon(&self) -> &'static str {
        "lua"
    }
    fn target_label(&self) -> &'static str {
        "Lua file, from the project folder"
    }
    fn target_is_file(&self) -> bool {
        true
    }
    /// `main.lua` at the top, unless it is a LÖVE game's.
    fn detect(&self, p: &Project) -> Vec<RunConfig> {
        if !p.root.join("main.lua").is_file() || servers::is_love(&p.root) {
            return Vec::new();
        }
        vec![RunConfig {
            name: "main.lua".into(),
            kind: "lua".into(),
            target: "main.lua".into(),
            ..RunConfig::default()
        }]
    }
    fn for_file(&self, p: &Project, file: &Path) -> Option<RunConfig> {
        let ext = file.extension()?.to_str()?;
        if !matches!(ext, "lua" | "wlua") || testing::is_test(&relative(p, file)) {
            return None;
        }
        Some(RunConfig {
            name: file.file_name()?.to_string_lossy().into_owned(),
            kind: "lua".into(),
            target: relative(p, file),
            ..RunConfig::default()
        })
    }
    fn launch(&self, c: &RunConfig, p: &Project, env: &Env) -> Result<Launch, String> {
        let file = c.target.trim();
        if file.is_empty() {
            return Err("Say which Lua file to run.".into());
        }
        if !p.root.join(file).is_file() {
            return Err(format!("There is no file {file} in the project."));
        }
        let whole = p.root.join(file).to_string_lossy().into_owned();
        Ok(with_args(lua_launch(p, env, &[&whole])?, c, p))
    }
    fn debugs(&self) -> bool {
        true
    }
    fn debug(&self, c: &RunConfig, p: &Project, env: &Env) -> Option<Result<DebugLaunch, String>> {
        Some(self.launch(c, p, env).and_then(|l| debug::launch(env, &p.root, l)))
    }
}

/// A LÖVE game: `love` with the game's folder.
struct Love;

pub const NO_LOVE: &str = "LÖVE was not found. Install it from love2d.org (or your system's packages: love), \
     then start the game again.";

impl RunType for Love {
    fn id(&self) -> &'static str {
        "love"
    }
    fn name(&self) -> &'static str {
        "LÖVE game"
    }
    fn icon(&self) -> &'static str {
        "love"
    }
    fn target_label(&self) -> &'static str {
        "Folder of the game's main.lua; empty is the project"
    }
    fn detect(&self, p: &Project) -> Vec<RunConfig> {
        if !servers::is_love(&p.root) {
            return Vec::new();
        }
        vec![RunConfig {
            name: "LÖVE game".into(),
            kind: "love".into(),
            ..RunConfig::default()
        }]
    }
    fn launch(&self, c: &RunConfig, p: &Project, env: &Env) -> Result<Launch, String> {
        let love = env.find("love").or_else(|| env.find("love2d")).ok_or(NO_LOVE)?;
        let folder = c.target.trim();
        let game = if folder.is_empty() {
            p.root.clone()
        } else {
            p.root.join(folder)
        };
        if !game.join("main.lua").is_file() {
            return Err(format!("{} has no main.lua.", game.display()));
        }
        let mut l = Launch::new(love, &[&game.to_string_lossy()]);
        l.dir = game;
        Ok(with_args(l, c, p))
    }
}

/// busted, for a spec file or all of them.
struct Busted;

pub const NO_BUSTED: &str = "busted was not found. Install it with LuaRocks: luarocks install busted \
     (Tools › LuaRocks › Install busted).";

impl RunType for Busted {
    fn id(&self) -> &'static str {
        "busted"
    }
    fn name(&self) -> &'static str {
        "busted"
    }
    fn icon(&self) -> &'static str {
        "test"
    }
    fn target_label(&self) -> &'static str {
        "Spec file or folder; empty runs them all"
    }
    fn target_is_file(&self) -> bool {
        true
    }
    fn detect(&self, p: &Project) -> Vec<RunConfig> {
        if !(p.has(".busted") || p.has("spec")) {
            return Vec::new();
        }
        vec![RunConfig {
            name: "All tests".into(),
            kind: "busted".into(),
            ..RunConfig::default()
        }]
    }
    fn for_file(&self, p: &Project, file: &Path) -> Option<RunConfig> {
        let rel = relative(p, file);
        testing::is_test(&rel).then(|| RunConfig {
            name: file
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            kind: "busted".into(),
            target: rel,
            ..RunConfig::default()
        })
    }
    fn launch(&self, c: &RunConfig, p: &Project, env: &Env) -> Result<Launch, String> {
        let i = interp::resolve(env, &p.root);
        let busted = interp::tool(env, &p.root, i.as_ref(), "busted").ok_or(NO_BUSTED)?;
        let handler = testing::handler(env)?.to_string_lossy().into_owned();
        let report = testing::fresh_report(env, c)?;
        let mut l = Launch::new(busted, &["-o", &handler]);
        l.args.extend(testing::picked_args(c));
        let target = c.target.trim();
        // A test file outside busted's pattern (`_test.lua`) is run as it is named.
        if !target.is_empty() {
            if !target.ends_with("_spec.lua") && target.ends_with(".lua") {
                l.args.push("--pattern=.lua$".into());
            }
            l.args.push(target.to_string());
        }
        if let Some(i) = &i {
            l.env = interp::vars(&p.root, i);
        }
        l.env
            .push((testing::REPORT_VAR.into(), report.to_string_lossy().into_owned()));
        Ok(with_args(l, c, p))
    }
    fn tests(&self, _c: &RunConfig, _p: &Project) -> bool {
        true
    }
    fn report(&self, c: &RunConfig, p: &Project, env: &Env) -> Option<Result<TestReport, String>> {
        let root = if c.dir.is_empty() {
            p.root.clone()
        } else {
            p.root.join(&c.dir)
        };
        testing::read(&testing::report_file(env, c), &root)
    }
    fn tests_in(&self, p: &Project, file: &Path, text: &str) -> Vec<TestMark> {
        if testing::is_test(&relative(p, file)) {
            testing::marks(text)
        } else {
            Vec::new()
        }
    }
    fn only(&self, c: &RunConfig, p: &Project, tests: &[TestPick]) -> Option<RunConfig> {
        testing::only(c, &p.root, tests)
    }
}

/// A LuaRocks command for the project's rockspec: `make`, `test`, `install --only-deps`.
struct LuaRocks;

impl RunType for LuaRocks {
    fn id(&self) -> &'static str {
        "luarocks"
    }
    fn name(&self) -> &'static str {
        "LuaRocks"
    }
    fn icon(&self) -> &'static str {
        "rock"
    }
    fn target_label(&self) -> &'static str {
        "Command and its arguments, such as make or test"
    }
    fn targets(&self, _p: &Project) -> Vec<String> {
        ["make", "test", "build", "lint", "pack", "install --only-deps"]
            .iter()
            .map(|s| (*s).to_string())
            .collect()
    }
    fn detect(&self, p: &Project) -> Vec<RunConfig> {
        let Some(spec) = rocks::rockspecs(&p.root).into_iter().next() else {
            return Vec::new();
        };
        ["make", "test"]
            .iter()
            .map(|cmd| RunConfig {
                name: format!("luarocks {cmd}"),
                kind: "luarocks".into(),
                target: format!("{cmd} {}", spec.file),
                ..RunConfig::default()
            })
            .collect()
    }
    fn launch(&self, c: &RunConfig, p: &Project, env: &Env) -> Result<Launch, String> {
        let args = words(c.target.trim());
        if args.is_empty() {
            return Err("Say which LuaRocks command to run, such as make.".into());
        }
        let l = rocks::launch(env, &p.root, &args)?;
        Ok(with_args(l, c, p))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_split_like_a_shell() {
        assert_eq!(
            words("make 'my rock-1.0-1.rockspec' -v"),
            vec!["make", "my rock-1.0-1.rockspec", "-v"]
        );
        assert_eq!(words(""), Vec::<String>::new());
    }
}
