//! Everything about Lua: the language, LuaLS and StyLua, runs with the project's Lua,
//! LÖVE games, LuaRocks, busted tests, the debugger and new projects.

pub mod debug;
mod ending;
pub mod fetch;
pub mod interp;
mod languages;
mod projects;
pub mod rocks;
mod runs;
pub mod servers;
mod setup;
pub mod testing;
mod window;

use daedalus_ui::ext::{EditorHook, Extensions, Plugin};
use daedalus_ui::ide::Ide;

pub struct Lua;

impl Plugin for Lua {
    fn id(&self) -> &'static str {
        "lua"
    }
    fn name(&self) -> &'static str {
        "Lua"
    }
    fn description(&self) -> &'static str {
        "Lua with LuaLS and StyLua; runs with the project's Lua, LÖVE games, LuaRocks, busted tests, a debugger and new projects."
    }
    fn logo(&self) -> Option<&'static [u8]> {
        Some(include_bytes!("../logo.svg"))
    }
    fn category(&self) -> &'static str {
        "Languages & Frameworks"
    }
    fn credits(&self) -> &'static str {
        "Downloads LuaLS by the LuaLS authors (MIT) and StyLua by JohnnyMorganz (MPL-2.0), when asked; \
         uses LuaRocks, busted and LÖVE when they are installed"
    }
    fn register(&self, x: &mut Extensions) {
        languages::register(&mut x.core);
        x.core.servers.extend(servers::all());
        x.core.formatters.extend(servers::formatters());
        x.core.run_types.extend(runs::all());
        x.core.templates.extend(projects::templates());
        x.core.generators.extend(projects::generators());
        x.core.package_managers.extend(projects::managers());
        x.core.generated_dirs.extend([rocks::TREE, ".luarocks"]);
        x.editor_hooks.push(EditorHook {
            keys: ending::keys,
            overlay: |_, _, _, _, _| {},
        });
        setup::register(x);
        window::register(x);
        for (key, light, dark) in [
            (
                "lua",
                &include_bytes!("../assets/icons/lua.svg")[..],
                &include_bytes!("../assets/icons/lua_dark.svg")[..],
            ),
            (
                "rock",
                &include_bytes!("../assets/icons/rock.svg")[..],
                &include_bytes!("../assets/icons/rock_dark.svg")[..],
            ),
            (
                "love",
                &include_bytes!("../assets/icons/love.svg")[..],
                &include_bytes!("../assets/icons/love_dark.svg")[..],
            ),
        ] {
            daedalus_ui::icons::add(key, light, dark);
        }
        x.ticks.push(add_paths);
    }
}

/// The PATH as last seen, by its length.
#[derive(Default)]
struct Paths {
    seen: usize,
}

/// `~/.luarocks/bin` on the IDE's PATH (where `luarocks install --local` puts busted),
/// whenever the PATH changes: the login shell's comes a moment after start.
fn add_paths(ide: &mut Ide) {
    let before = ide.env.path_var().len();
    if ide.part::<Paths>().seen == before {
        return;
    }
    let more = vec![ide.env.home.join(".luarocks").join("bin")];
    ide.env.add_path(more.into_iter().filter(|d| d.is_dir()).collect());
    ide.part::<Paths>().seen = ide.env.path_var().len();
}
