//! New Lua projects the IDE writes itself (an application, a rock to publish, a LÖVE
//! game), and `luarocks init`, run in the Terminal.

use daedalus_ui::platform::ext::{Generator, PackageManager, ProjectInfo, Template};

pub fn managers() -> Vec<PackageManager> {
    vec![PackageManager {
        id: "luarocks",
        name: "LuaRocks",
        get: "Install LuaRocks from luarocks.org, or your system's packages: luarocks.",
    }]
}

pub fn generators() -> Vec<Generator> {
    vec![Generator {
        id: "luarocks-init",
        name: "LuaRocks project",
        description: "luarocks init: a rockspec, a project tree in lua_modules and a ./luarocks for it.",
        icon: "rock",
        site: "https://github.com/luarocks/luarocks/blob/main/docs/creating_a_rock.md",
        command: |m, name| (m == "luarocks").then(|| vec!["init".to_string(), name.to_string()]),
        starter: None,
        made: ".luarocks",
    }]
}

pub fn templates() -> Vec<Template> {
    vec![
        Template {
            id: "lua-app",
            name: "Lua Application",
            description: "A program with a module in src, busted tests in spec and StyLua's settings.",
            icon: "lua",
            files: app,
            open: "main.lua",
        },
        Template {
            id: "lua-rock",
            name: "Lua Rock",
            description: "A module to publish on LuaRocks: a rockspec, its code in src and busted tests.",
            icon: "rock",
            files: rock,
            open: "README.md",
        },
        Template {
            id: "love-game",
            name: "LÖVE Game",
            description: "A game for LÖVE 11: main.lua with load, update and draw, and conf.lua.",
            icon: "love",
            files: love,
            open: "main.lua",
        },
    ]
}

/// The name of a project's module: `my-shop` → `my_shop`.
pub fn module_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let s = s.trim_matches('_').to_string();
    if s.is_empty() || s.starts_with(|c: char| c.is_ascii_digit()) {
        format!("app_{s}").trim_end_matches('_').to_string()
    } else {
        s
    }
}

/// A rock's name: lower case, with dashes.
fn rock_name(name: &str) -> String {
    module_name(name).replace('_', "-")
}

fn readme(i: &ProjectInfo, start: &str) -> String {
    let about = if i.description.is_empty() {
        String::new()
    } else {
        format!("{}\n\n", i.description)
    };
    let by = if i.author.is_empty() {
        String::new()
    } else {
        format!("\n---\n\n© {} {}\n", i.year, i.author)
    };
    format!("# {}\n\n{about}## Start\n\n```sh\n{start}\n```\n{by}", i.title)
}

const GITIGNORE: &str = "/lua_modules/\n/.luarocks/\n/luarocks\n/lua\n*.rock\n*.src.rock\nluacov.*.out\n";

const STYLUA: &str = "column_width = 100\nline_endings = \"Unix\"\nindent_type = \"Spaces\"\nindent_width = 4\nquote_style = \"AutoPreferDouble\"\ncall_parentheses = \"Always\"\n";

const BUSTED: &str = "return {\n    _all = {\n        lpath = \"src/?.lua;src/?/init.lua\",\n    },\n    default = {\n        ROOT = { \"spec\" },\n    },\n}\n";

fn app(i: &ProjectInfo) -> Vec<(String, String)> {
    let m = module_name(&i.name);
    vec![
        (
            "main.lua".into(),
            format!(
                "package.path = \"src/?.lua;src/?/init.lua;\" .. package.path\n\nlocal {m} = require(\"{m}\")\n\nlocal cart = {m}.Cart.new()\ncart:add({{ name = \"Apple\", price = 2 }})\ncart:add({{ name = \"Pear\", price = 3 }})\nprint(\"Items: \" .. #cart.items)\nprint(\"Total: \" .. cart:total())\n"
            ),
        ),
        (
            format!("src/{m}/init.lua"),
            format!(
                "--- {}\nlocal M = {{}}\n\nM.Cart = require(\"{m}.cart\")\n\nreturn M\n",
                if i.description.is_empty() { &i.title } else { &i.description }
            ),
        ),
        (
            format!("src/{m}/cart.lua"),
            "---@class Item\n---@field name string\n---@field price number\n\n---@class Cart\n---@field items Item[]\nlocal Cart = {}\nCart.__index = Cart\n\n---@return Cart\nfunction Cart.new()\n    return setmetatable({ items = {} }, Cart)\nend\n\n---@param item Item\nfunction Cart:add(item)\n    self.items[#self.items + 1] = item\nend\n\n---@return number\nfunction Cart:total()\n    local sum = 0\n    for _, item in ipairs(self.items) do\n        sum = sum + item.price\n    end\n    return sum\nend\n\nreturn Cart\n".into(),
        ),
        (
            format!("spec/{m}_spec.lua"),
            format!(
                "local Cart = require(\"{m}.cart\")\n\ndescribe(\"Cart\", function()\n    it(\"is empty when new\", function()\n        assert.are.equal(0, Cart.new():total())\n    end)\n\n    it(\"sums the prices\", function()\n        local cart = Cart.new()\n        cart:add({{ name = \"Apple\", price = 2 }})\n        cart:add({{ name = \"Pear\", price = 3 }})\n        assert.are.equal(5, cart:total())\n    end)\nend)\n"
            ),
        ),
        (".busted".into(), BUSTED.into()),
        ("stylua.toml".into(), STYLUA.into()),
        (".gitignore".into(), GITIGNORE.into()),
        (
            "README.md".into(),
            readme(i, "lua main.lua\nluarocks install --tree lua_modules busted\nbusted"),
        ),
    ]
}

fn rock(i: &ProjectInfo) -> Vec<(String, String)> {
    let m = module_name(&i.name);
    let r = rock_name(&i.name);
    let summary = if i.description.is_empty() {
        i.title.clone()
    } else {
        i.description.clone()
    };
    let licence_holder = if i.author.is_empty() { "" } else { &i.author };
    vec![
        (
            format!("{r}-dev-1.rockspec"),
            format!(
                "rockspec_format = \"3.0\"\npackage = \"{r}\"\nversion = \"dev-1\"\nsource = {{\n    url = \"git+https://github.com/USER/{r}.git\",\n}}\ndescription = {{\n    summary = \"{}\",\n    license = \"MIT\",\n}}\ndependencies = {{\n    \"lua >= 5.1\",\n}}\ntest_dependencies = {{\n    \"busted\",\n}}\nbuild = {{\n    type = \"builtin\",\n    modules = {{\n        [\"{m}\"] = \"src/{m}/init.lua\",\n    }},\n}}\ntest = {{\n    type = \"busted\",\n}}\n",
                summary.replace('"', "\\\"")
            ),
        ),
        (
            format!("src/{m}/init.lua"),
            format!(
                "--- {summary}\nlocal M = {{}}\n\n--- Says hello to someone.\n---@param name string\n---@return string\nfunction M.greet(name)\n    return \"Hello, \" .. name .. \"!\"\nend\n\nreturn M\n"
            ),
        ),
        (
            format!("spec/{m}_spec.lua"),
            format!(
                "local {m} = require(\"{m}\")\n\ndescribe(\"{m}\", function()\n    it(\"greets\", function()\n        assert.are.equal(\"Hello, Ada!\", {m}.greet(\"Ada\"))\n    end)\nend)\n"
            ),
        ),
        (".busted".into(), BUSTED.into()),
        ("stylua.toml".into(), STYLUA.into()),
        (".gitignore".into(), GITIGNORE.into()),
        (
            "LICENSE".into(),
            format!(
                "MIT License\n\nCopyright (c) {} {licence_holder}\n\nPermission is hereby granted, free of charge, to any person obtaining a copy\nof this software and associated documentation files (the \"Software\"), to deal\nin the Software without restriction, including without limitation the rights\nto use, copy, modify, merge, publish, distribute, sublicense, and/or sell\ncopies of the Software, and to permit persons to whom the Software is\nfurnished to do so, subject to the following conditions:\n\nThe above copyright notice and this permission notice shall be included in all\ncopies or substantial portions of the Software.\n\nTHE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR\nIMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,\nFITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE\nAUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER\nLIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,\nOUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE\nSOFTWARE.\n",
                i.year
            ),
        ),
        (
            "README.md".into(),
            readme(
                i,
                &format!("luarocks --tree lua_modules make {r}-dev-1.rockspec\nluarocks --tree lua_modules test"),
            ),
        ),
    ]
}

fn love(i: &ProjectInfo) -> Vec<(String, String)> {
    vec![
        (
            "main.lua".into(),
            "local player = { x = 400, y = 300, speed = 220, size = 24 }\n\nfunction love.load()\n    love.graphics.setBackgroundColor(0.09, 0.11, 0.16)\nend\n\n---@param dt number seconds since the last frame\nfunction love.update(dt)\n    local dx, dy = 0, 0\n    if love.keyboard.isDown(\"left\", \"a\") then dx = dx - 1 end\n    if love.keyboard.isDown(\"right\", \"d\") then dx = dx + 1 end\n    if love.keyboard.isDown(\"up\", \"w\") then dy = dy - 1 end\n    if love.keyboard.isDown(\"down\", \"s\") then dy = dy + 1 end\n    player.x = player.x + dx * player.speed * dt\n    player.y = player.y + dy * player.speed * dt\nend\n\nfunction love.draw()\n    love.graphics.setColor(0.25, 0.37, 0.75)\n    love.graphics.circle(\"fill\", player.x, player.y, player.size)\n    love.graphics.setColor(1, 1, 1)\n    love.graphics.print(\"Move with the arrow keys. Esc quits.\", 16, 16)\nend\n\nfunction love.keypressed(key)\n    if key == \"escape\" then\n        love.event.quit()\n    end\nend\n".into(),
        ),
        (
            "conf.lua".into(),
            format!(
                "function love.conf(t)\n    t.identity = \"{}\"\n    t.version = \"11.5\"\n    t.window.title = \"{}\"\n    t.window.width = 800\n    t.window.height = 600\nend\n",
                module_name(&i.name),
                i.title.replace('"', "\\\"")
            ),
        ),
        ("stylua.toml".into(), STYLUA.into()),
        (".gitignore".into(), "*.love\n/dist/\n".into()),
        ("README.md".into(), readme(i, "love .")),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_for_modules_and_rocks() {
        assert_eq!(module_name("My-Shop"), "my_shop");
        assert_eq!(module_name("2048"), "app_2048");
        assert_eq!(module_name("--"), "app");
        assert_eq!(rock_name("My Shop"), "my-shop");
    }

    #[test]
    fn templates_write_what_they_open() {
        let i = ProjectInfo::new("my-shop", "A \"shop\".", "Ada");
        for t in templates() {
            let files = (t.files)(&i);
            assert!(files.iter().any(|(p, _)| p == t.open), "{}", t.id);
        }
        let r = rock(&i);
        assert!(
            r.iter()
                .any(|(p, t)| p == "my-shop-dev-1.rockspec" && t.contains("summary = \"A \\\"shop\\\".\""))
        );
        let a = app(&i);
        assert!(a.iter().any(|(p, _)| p == "src/my_shop/cart.lua"));
    }

    /// The new program runs from a plain terminal too, where nothing sets `LUA_PATH`.
    #[test]
    fn the_new_program_runs() {
        let Some(lua) = ["lua5.4", "lua", "luajit", "lua5.1"].iter().find_map(|n| {
            std::env::var_os("PATH")
                .and_then(|p| std::env::split_paths(&p).map(|d| d.join(n)).find(|f| f.is_file()))
        }) else {
            eprintln!("no Lua here: skipped");
            return;
        };
        let root = std::env::temp_dir().join(format!("daedalus-lua-app-{}", std::process::id()));
        for (path, text) in app(&ProjectInfo::new("my-shop", "", "")) {
            let file = root.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let out = std::process::Command::new(lua)
            .arg("main.lua")
            .current_dir(&root)
            .env_remove("LUA_PATH")
            .env_remove("LUA_PATH_5_4")
            .output()
            .unwrap();
        std::fs::remove_dir_all(&root).ok();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "Items: 2\nTotal: 5\n", "{out:?}");
    }
}
