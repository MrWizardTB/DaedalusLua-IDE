//! Languages & Frameworks › Lua: the project's Lua, the tools downloaded once (LuaLS,
//! StyLua), and LuaRocks, busted and LÖVE as found. A Lua project that would use tools
//! not downloaded yet is offered them once.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use daedalus_ui::egui::{self, RichText, Ui, vec2};
use daedalus_ui::ext::{Extensions, SettingsPage};
use daedalus_ui::ide::{Ide, Tone};
use daedalus_ui::{theme, widgets};

use crate::fetch::{self, Fetch, Pinned};
use crate::interp::{self, Interpreter};
use crate::{servers, window};

#[derive(Default)]
struct State {
    fetches: Vec<Fetch>,
    /// Projects already offered the tools in this window.
    offered: HashSet<PathBuf>,
    /// What LuaLS was started for, and when it was last looked at.
    serving: Option<Serving>,
    looked: Option<Instant>,
    /// The interpreters found, read once per visit to the page.
    found: Option<Vec<Interpreter>>,
}

#[derive(PartialEq)]
struct Serving {
    root: PathBuf,
    lua: Option<PathBuf>,
    uses: servers::Uses,
    rocks: bool,
}

pub fn register(x: &mut Extensions) {
    x.settings.push(SettingsPage {
        group: "Languages & Frameworks",
        name: "Lua",
        words: "lua luajit interpreter runtime luals lua-language-server stylua format luarocks rocks busted love löve download",
        ui: page,
    });
    x.ticks.push(tick);
}

pub fn start(ide: &mut Ide, p: &'static Pinned) {
    if ide.part::<State>().fetches.iter().any(|f| std::ptr::eq(f.pinned, p)) {
        return;
    }
    match Fetch::start(&ide.env, p) {
        Ok(f) => ide.part::<State>().fetches.push(f),
        Err(e) => ide.note(Tone::Info, "Not now", &e),
    }
}

/// Does the project hold Lua? Reads only the top folder, `src` and `lua`.
pub fn is_lua(root: &Path) -> bool {
    let has_lua = |d: &Path| {
        std::fs::read_dir(d).is_ok_and(|rd| {
            rd.flatten().any(|e| {
                let p = e.path();
                p.extension().is_some_and(|x| x == "lua" || x == "rockspec")
            })
        })
    };
    [
        ".luarc.json",
        ".luarc.jsonc",
        ".busted",
        "stylua.toml",
        ".stylua.toml",
        ".luacheckrc",
    ]
    .iter()
    .any(|f| root.join(f).is_file())
        || has_lua(root)
        || has_lua(&root.join("src"))
        || has_lua(&root.join("lua"))
}

fn tick(ide: &mut Ide) {
    let fetches = std::mem::take(&mut ide.part::<State>().fetches);
    let mut going = Vec::new();
    let mut arrived = false;
    for f in fetches {
        match f.ended() {
            None => going.push(f),
            Some(Ok(())) => {
                arrived = true;
                ide.note(
                    Tone::Info,
                    &format!("{} is ready", f.pinned.name),
                    "It is used from now on, for every project.",
                );
            }
            Some(Err(e)) => ide.note(Tone::Error, &format!("{} was not downloaded", f.pinned.name), &e),
        }
    }
    if arrived {
        ide.code.retry_missing();
    }
    if !going.is_empty() {
        ide.ctx.request_repaint_after(Duration::from_millis(250));
    }
    ide.part::<State>().fetches = going;
    let Some(p) = ide.project.clone() else { return };
    // Another Lua for the project, LÖVE or busted come in, or rocks installed for the
    // first time: LuaLS reads them only when it starts.
    let st = ide.part::<State>();
    if st.looked.is_none_or(|t| t.elapsed() > Duration::from_millis(1500)) {
        st.looked = Some(Instant::now());
        let now = Serving {
            root: p.root.clone(),
            lua: interp::resolve(&ide.env, &p.root).map(|i| i.lua),
            uses: servers::uses(&p.root),
            rocks: p.root.join("lua_modules").join("share").is_dir(),
        };
        let st = ide.part::<State>();
        let restart = st
            .serving
            .as_ref()
            .is_some_and(|was| was.root == now.root && *was != now);
        st.serving = Some(now);
        if restart {
            ide.code.restart();
        }
    }
    if !ide.part::<State>().offered.insert(p.root.clone()) || !is_lua(&p.root) {
        return;
    }
    if interp::resolve(&ide.env, &p.root).is_none() {
        ide.note(Tone::Warning, "No Lua was found", interp::NO_LUA);
    }
    let missing = servers::missing(&ide.env);
    if missing.is_empty() {
        return;
    }
    let mb = (missing.iter().map(|s| s.size).sum::<u64>() as f64 / 100_000.0).round() / 10.0;
    let names: Vec<&str> = missing.iter().map(|s| s.name).collect();
    let get: Rc<dyn Fn(&mut Ide)> = Rc::new(move |ide: &mut Ide| {
        for s in &missing {
            start(ide, s);
        }
    });
    ide.note_with(
        Tone::Info,
        &format!("Download {}?", names.join(" and ")),
        &format!(
            "Completion, errors as you type, Go to Declaration, Rename and Reformat Code. \
             {mb} MB, once for every Daedalus IDE. Settings › Languages & Frameworks › Lua."
        ),
        vec![("Download".into(), get)],
    );
}

fn status(ui: &mut Ui, name: &str, found: Option<String>, missing: &str) {
    let p = theme::p();
    ui.horizontal_top(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 18.0), egui::Sense::hover());
        ui.painter()
            .circle_filled(r.center(), 3.5, if found.is_some() { p.green } else { p.faint });
        ui.label(RichText::new(name).color(p.text));
        let state = found.unwrap_or_else(|| missing.to_string());
        ui.add(egui::Label::new(RichText::new(state).color(p.dim).font(theme::ui(12.5))).wrap());
    });
}

fn page(ui: &mut Ui, ide: &mut Ide) {
    let p = theme::p();
    let env = ide.env.clone();
    let small = |t: String| RichText::new(t).color(p.dim).font(theme::ui(12.0));
    let head = |ui: &mut Ui, t: &str| {
        ui.label(RichText::new(t).font(theme::semibold(13.0)).color(p.text));
        ui.add_space(4.0);
    };
    head(ui, "Interpreter");
    match ide.project.clone() {
        None => {
            ui.label(small("Open a project to choose its Lua.".into()));
        }
        Some(project) => {
            let root = project.root.clone();
            let found = ide
                .part::<State>()
                .found
                .get_or_insert_with(|| interp::all(&env, &root))
                .clone();
            let chosen = interp::choices(&interp::choices_file(&env))
                .get(root.to_string_lossy().as_ref())
                .cloned()
                .unwrap_or_default();
            let auto = match interp::resolve_unchosen(&env, &root) {
                Some(i) => format!("Automatic: {}", i.label(&env)),
                None => "Automatic: none found".to_string(),
            };
            let mut items = vec![auto];
            items.extend(found.iter().map(|i| format!("{} ({})", i.label(&env), i.from)));
            let at = found
                .iter()
                .position(|i| i.lua.to_string_lossy() == chosen)
                .map_or(0, |i| i + 1);
            if let Some(i) = widgets::dropdown(ui, egui::Id::unique("lua-interpreter"), &items[at], &items, 560.0) {
                let v = if i == 0 {
                    String::new()
                } else {
                    found[i - 1].lua.to_string_lossy().into_owned()
                };
                if let Err(e) = interp::choose(&env, &root, &v) {
                    ide.note(Tone::Error, "The Lua was not saved", &e);
                }
                ide.part::<State>().looked = None;
            }
            ui.label(small(
                "For this project's runs, tests and debugger, and the Lua version LuaLS checks the code \
                 against. Automatic is a hererocks environment in the project, then the first Lua on the PATH. \
                 A LÖVE game is checked as LuaJIT."
                    .into(),
            ));
            ui.add_space(4.0);
            if widgets::button(ui, "Look again", widgets::Look::Plain).clicked() {
                ide.part::<State>().found = None;
            }
        }
    }
    ui.add_space(12.0);
    head(ui, "Downloaded tools");
    let fetches = ide.part::<State>().fetches.clone();
    for s in servers::pinned() {
        let here = fetch::installed(&env, s);
        let mb = (s.size / 100_000) as f64 / 10.0;
        widgets::popup_frame().fill(p.panel).inner_margin(10).show(ui, |ui| {
            ui.set_width(ui.available_width().min(560.0));
            ui.label(RichText::new(s.name).font(theme::semibold(13.0)).color(p.text));
            ui.label(small(s.about.into()));
            ui.label(small(format!(
                "Version {} · {} licence. {mb} MB.",
                s.version, s.licence
            )));
            ui.add_space(4.0);
            ui.horizontal(|ui| match fetches.iter().find(|f| std::ptr::eq(f.pinned, s)) {
                Some(f) => {
                    let done = f.done.load(std::sync::atomic::Ordering::Relaxed) / 100_000;
                    let (r, _) = ui.allocate_exact_size(vec2(200.0, 4.0), egui::Sense::hover());
                    ui.painter().rect_filled(r, 2.0, p.line);
                    let mut full = r;
                    full.set_width((r.width() * f.part()).max(4.0));
                    ui.painter().rect_filled(full, 2.0, p.accent);
                    ui.label(small(format!("{} of {mb} MB", done as f64 / 10.0)));
                    if widgets::button(ui, "Stop", widgets::Look::Plain).clicked() {
                        f.cancel();
                    }
                }
                None if here => {
                    ui.label(RichText::new("On this computer").color(p.green));
                    if widgets::button(ui, "Remove", widgets::Look::Plain).clicked() {
                        match fetch::remove(&env, s) {
                            Ok(()) => ide.code.restart(),
                            Err(e) => ide.note(Tone::Error, "It was not removed", &e),
                        }
                    }
                }
                None => {
                    if let Some(own) = env.find(s.id) {
                        ui.label(small(format!("Using {}", env.short(&own))));
                    }
                    if widgets::button(ui, "Download", widgets::Look::Main).clicked() {
                        start(ide, s);
                    }
                }
            });
        });
        ui.add_space(6.0);
    }
    ui.label(small(format!(
        "Kept in {}, for every Daedalus IDE on this computer.",
        env.short(&fetch::root(&env))
    )));
    ui.add_space(12.0);
    head(ui, "Found on this computer");
    let root = ide.project.as_ref().map(|p| p.root.clone());
    let i = root.as_ref().and_then(|r| interp::resolve(&env, r));
    let tool = |name: &str| match &root {
        Some(r) => interp::tool(&env, r, i.as_ref(), name),
        None => env.find(name),
    };
    status(
        ui,
        "LuaRocks",
        tool("luarocks").map(|t| env.short(&t)),
        "Not installed: rocks and their dependencies need it (luarocks.org).",
    );
    status(
        ui,
        "busted",
        tool("busted").map(|t| env.short(&t)),
        "Not installed: the tests need it.",
    );
    status(
        ui,
        "LÖVE",
        env.find("love").map(|t| env.short(&t)),
        "Not installed: LÖVE games need it (love2d.org).",
    );
    ui.add_space(6.0);
    if root.is_some()
        && tool("busted").is_none()
        && widgets::button(ui, "Install busted", widgets::Look::Plain).clicked()
    {
        window::install_rock(ide, "busted");
    }
    ui.label(small(
        "busted is installed into the project's lua_modules, with LuaRocks, in the Run window.".into(),
    ));
}
