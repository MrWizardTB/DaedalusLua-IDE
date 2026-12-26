//! The LuaRocks window (at the right): the project's rockspecs, what each depends on and
//! whether it is installed, and the rocks in `lua_modules`; LuaRocks's commands, also in
//! the Tools menu.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use daedalus_ui::egui::{Align2, ScrollArea, Ui, pos2};
use daedalus_ui::ext::{Action, Extensions, Side, ToolWindow};
use daedalus_ui::ide::{Ide, Tone};
use daedalus_ui::platform::ext::RunConfig;
use daedalus_ui::platform::project;
use daedalus_ui::widgets::{empty, icon_button, menu_item, menu_line, popup_frame, row, text};
use daedalus_ui::{icons, run, theme};

use crate::rocks::{self, Installed, Rockspec};

pub fn has_rocks(ide: &Ide) -> bool {
    ide.project
        .as_ref()
        .is_some_and(|p| !rocks::rockspecs(&p.root).is_empty() || p.has(rocks::TREE))
}

fn is_lua(ide: &Ide) -> bool {
    ide.project.as_ref().is_some_and(|p| crate::setup::is_lua(&p.root))
}

/// Runs `luarocks ARGS` for the project, in the Run window.
pub fn luarocks(ide: &mut Ide, args: &str) {
    if ide.project.is_none() {
        return;
    }
    run::start_temporary(
        ide,
        RunConfig {
            name: format!("luarocks {args}"),
            kind: "luarocks".into(),
            target: args.into(),
            ..RunConfig::default()
        },
        false,
    );
}

/// Installs a rock into the project's tree.
pub fn install_rock(ide: &mut Ide, rock: &str) {
    luarocks(ide, &format!("install {rock}"));
}

/// The first rockspec's file, quoted for the command line when it needs it.
fn spec_now(ide: &Ide) -> Option<String> {
    let p = ide.project.as_ref()?;
    let s = rocks::rockspecs(&p.root).into_iter().next()?;
    Some(if s.file.contains(' ') {
        format!("'{}'", s.file)
    } else {
        s.file
    })
}

fn with_spec(ide: &mut Ide, title: &str, command: &str) {
    match spec_now(ide) {
        Some(spec) => luarocks(ide, &format!("{command} {spec}")),
        None => ide.note(
            Tone::Warning,
            title,
            "There is no rockspec here. Make one with New Project › Lua Rock, or luarocks init.",
        ),
    }
}

/// `install --only-deps` leaves test dependencies out; `test --prepare` installs those
/// too (and the others), so it is used when the rockspec has some.
fn install_deps(ide: &mut Ide) {
    let tests = ide.project.as_ref().is_some_and(|p| {
        rocks::rockspecs(&p.root)
            .first()
            .is_some_and(|s| !s.test_dependencies.is_empty())
    });
    let command = if tests { "test --prepare" } else { "install --only-deps" };
    with_spec(ide, "Install Dependencies", command);
}

fn all_tests(ide: &mut Ide) {
    run::start_temporary(
        ide,
        RunConfig {
            name: "All tests".into(),
            kind: "busted".into(),
            ..RunConfig::default()
        },
        false,
    );
}

pub fn register(x: &mut Extensions) {
    x.windows.push(Box::new(RocksWindow::default()));
    x.actions.extend([
        Action::new(
            "lua-rocks-deps",
            "Install Dependencies",
            "Tools/LuaRocks",
            "",
            install_deps,
        )
        .icon("package")
        .when(has_rocks),
        Action::new("lua-rocks-make", "Make (luarocks make)", "Tools/LuaRocks", "", |i| {
            with_spec(i, "Make", "make");
        })
        .icon("build")
        .when(has_rocks),
        Action::new(
            "lua-rocks-pack",
            "Pack a Rock (luarocks pack)",
            "Tools/LuaRocks",
            "",
            |i| {
                with_spec(i, "Pack", "pack");
            },
        )
        .icon("archive")
        .when(has_rocks),
        Action::new("lua-rocks-busted", "Install busted", "Tools/LuaRocks", "", |i| {
            install_rock(i, "busted");
        })
        .icon("test-file")
        .when(is_lua),
        Action::new("lua-test-all", "-Run All Tests", "Build", "", all_tests)
            .icon("test-file")
            .when(is_lua),
    ]);
}

#[derive(Default)]
pub struct RocksWindow {
    specs: Vec<Rockspec>,
    installed: Vec<Installed>,
    /// The state of the files the lists were read from.
    read: Option<Vec<Option<SystemTime>>>,
    closed: Vec<String>,
}

impl RocksWindow {
    fn sources(root: &Path, specs: &[Rockspec]) -> Vec<PathBuf> {
        let mut f: Vec<PathBuf> = specs.iter().map(|s| root.join(&s.file)).collect();
        f.push(root.to_path_buf());
        let lib = root.join(rocks::TREE).join("lib").join("luarocks");
        // An install changes `rocks-5.4/`, not the folder above it.
        if let Ok(rd) = std::fs::read_dir(&lib) {
            f.extend(
                rd.flatten()
                    .map(|e| e.path())
                    .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("rocks-"))),
            );
        }
        f.push(lib);
        f
    }

    fn refresh(&mut self, root: &Path, force: bool) {
        let state: Vec<Option<SystemTime>> = Self::sources(root, &self.specs)
            .iter()
            .map(|f| project::modified(f))
            .collect();
        if !force && self.read.as_ref() == Some(&state) {
            return;
        }
        self.specs = rocks::rockspecs(root);
        self.installed = rocks::installed(root);
        self.read = Some(
            Self::sources(root, &self.specs)
                .iter()
                .map(|f| project::modified(f))
                .collect(),
        );
    }

    fn is_open(&self, key: &str) -> bool {
        !self.closed.iter().any(|k| k == key)
    }

    fn toggle(&mut self, key: &str) {
        match self.closed.iter().position(|k| k == key) {
            Some(i) => {
                self.closed.remove(i);
            }
            None => self.closed.push(key.to_string()),
        }
    }

    fn version_of(&self, name: &str) -> Option<&str> {
        self.installed
            .iter()
            .find(|r| r.name == name)
            .map(|r| r.version.as_str())
    }
}

enum Do {
    Open(PathBuf, usize),
    Toggle(String),
}

fn chevron(ui: &Ui, open: bool, x: f32, y: f32) {
    icons::mono(
        ui.painter(),
        if open { "chevron-down" } else { "chevron-right" },
        pos2(x, y),
        12.0,
        theme::p().dim,
    );
}

/// The line of a rockspec that names a dependency, from 0.
fn line_of(root: &Path, spec: &Rockspec, dep: &str) -> usize {
    std::fs::read_to_string(root.join(&spec.file))
        .ok()
        .and_then(|t| t.lines().position(|l| l.contains(dep)))
        .unwrap_or(0)
}

/// A group's row: chevron and name, at a depth.
fn group(ui: &mut Ui, label: &str, open: bool, depth: f32) -> daedalus_ui::egui::Response {
    let p = theme::p();
    let (r, resp) = row(ui, 24.0, false, label);
    chevron(ui, open, r.left() + 12.0 + depth, r.center().y);
    text(
        ui.painter(),
        pos2(r.left() + 24.0 + depth, r.center().y),
        Align2::LEFT_CENTER,
        label,
        theme::ui(13.0),
        p.dim,
        r.width() - 32.0 - depth,
    );
    resp
}

/// A rock's row: its icon, name and what is known of its version.
fn rock_row(ui: &mut Ui, name: &str, note: &str, missing: bool) -> daedalus_ui::egui::Response {
    let p = theme::p();
    let (r, resp) = row(ui, 24.0, false, name);
    icons::mono(
        ui.painter(),
        "package",
        pos2(r.left() + 50.0, r.center().y),
        14.0,
        if missing { p.faint } else { p.dim },
    );
    let shown = text(
        ui.painter(),
        pos2(r.left() + 64.0, r.center().y),
        Align2::LEFT_CENTER,
        name,
        theme::ui(13.0),
        p.text,
        r.width() - 150.0,
    );
    text(
        ui.painter(),
        pos2(shown.right() + 8.0, r.center().y),
        Align2::LEFT_CENTER,
        note,
        theme::ui(12.0),
        if missing { p.yellow } else { p.dim },
        (r.right() - shown.right() - 12.0).max(0.0),
    );
    resp
}

impl ToolWindow for RocksWindow {
    fn id(&self) -> &'static str {
        "luarocks"
    }
    fn title(&self) -> &'static str {
        "LuaRocks"
    }
    fn icon(&self) -> &'static str {
        "rock"
    }
    fn side(&self) -> Side {
        Side::Right
    }
    fn available(&self, ide: &Ide) -> bool {
        is_lua(ide)
    }

    fn header(&mut self, ui: &mut Ui, ide: &mut Ide) {
        if icon_button(ui, "refresh", "Read the rockspecs again", false).clicked()
            && let Some(p) = ide.project.clone()
        {
            self.refresh(&p.root, true);
        }
        if icon_button(ui, "package", "Install dependencies", false).clicked() {
            install_deps(ide);
        }
        if icon_button(ui, "test-file", "Run all tests", false).clicked() {
            all_tests(ide);
        }
        let r = icon_button(ui, "menu", "More LuaRocks commands", false);
        daedalus_ui::egui::Popup::menu(&r).frame(popup_frame()).show(|ui| {
            for (icon, name, command) in [
                ("build", "Make (luarocks make)", "make"),
                ("test-file", "Test (luarocks test)", "test"),
                ("check", "Lint the rockspec (luarocks lint)", "lint"),
                ("archive", "Pack a Rock (luarocks pack)", "pack"),
            ] {
                if menu_item(ui, icon, name, "", true).clicked() {
                    with_spec(ide, name, command);
                    ui.close();
                }
            }
            menu_line(ui);
            if menu_item(ui, "test-file", "Install busted", "", true).clicked() {
                install_rock(ide, "busted");
                ui.close();
            }
            if menu_item(ui, "list", "List Installed Rocks", "", true).clicked() {
                luarocks(ide, "list");
                ui.close();
            }
        });
    }

    fn ui(&mut self, ui: &mut Ui, ide: &mut Ide) {
        let p = theme::p();
        let Some(proj) = ide.project.clone() else { return };
        self.refresh(&proj.root, false);
        if self.specs.is_empty() && self.installed.is_empty() {
            empty(
                ui,
                "No rockspec here",
                "A rockspec names a rock and what it needs: make one with New Project › Lua Rock, or luarocks init.",
            );
            return;
        }
        let mut todo: Option<Do> = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for spec in &self.specs {
                let key = spec.file.clone();
                let open = self.is_open(&key);
                let label = if spec.package.is_empty() {
                    &spec.file
                } else {
                    &spec.package
                };
                let (r, resp) = row(ui, 26.0, false, label);
                chevron(ui, open, r.left() + 12.0, r.center().y);
                icons::color(ui.painter(), "rock", pos2(r.left() + 28.0, r.center().y), 15.0, p.dim);
                let shown = text(
                    ui.painter(),
                    pos2(r.left() + 42.0, r.center().y),
                    Align2::LEFT_CENTER,
                    label,
                    theme::ui(13.0),
                    p.text,
                    r.width() - 60.0,
                );
                text(
                    ui.painter(),
                    pos2(shown.right() + 8.0, r.center().y),
                    Align2::LEFT_CENTER,
                    &format!("{}  {}", spec.version, spec.file),
                    theme::ui(12.0),
                    p.dim,
                    (r.right() - shown.right() - 16.0).max(0.0),
                );
                if resp.clicked() {
                    todo = Some(Do::Toggle(key.clone()));
                }
                if resp.double_clicked() {
                    todo = Some(Do::Open(proj.root.join(&spec.file), 0));
                }
                if !open {
                    continue;
                }
                for (title, list) in [
                    ("Dependencies", &spec.dependencies),
                    ("Test dependencies", &spec.test_dependencies),
                ] {
                    // `lua >= 5.1` is the language, not a rock.
                    let rocks: Vec<&String> = list.iter().filter(|d| rocks::dependency_name(d) != "lua").collect();
                    if rocks.is_empty() {
                        continue;
                    }
                    let gk = format!("{key}/{title}");
                    let gopen = self.is_open(&gk);
                    if group(ui, &format!("{title}  {}", rocks.len()), gopen, 18.0).clicked() {
                        todo = Some(Do::Toggle(gk.clone()));
                    }
                    if !gopen {
                        continue;
                    }
                    for dep in rocks {
                        let name = rocks::dependency_name(dep);
                        let wanted = dep[name.len()..].trim();
                        let (note, missing) = match self.version_of(name) {
                            Some(v) => (format!("{v}  {wanted}"), false),
                            None => (format!("not installed  {wanted}"), true),
                        };
                        let resp = rock_row(ui, name, note.trim(), missing);
                        if resp.double_clicked() {
                            todo = Some(Do::Open(proj.root.join(&spec.file), line_of(&proj.root, spec, dep)));
                        }
                    }
                }
            }
            if !self.installed.is_empty() {
                let gk = "installed".to_string();
                let gopen = self.is_open(&gk);
                if group(
                    ui,
                    &format!("Installed in lua_modules  {}", self.installed.len()),
                    gopen,
                    0.0,
                )
                .clicked()
                {
                    todo = Some(Do::Toggle(gk));
                }
                if gopen {
                    for r in &self.installed {
                        rock_row(ui, &r.name, &r.version, false);
                    }
                }
            }
        });
        match todo {
            Some(Do::Toggle(k)) => self.toggle(&k),
            Some(Do::Open(f, line)) => ide.open_at(&f, line, 0),
            None => {}
        }
    }
}
