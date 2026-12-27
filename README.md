# Daedalus Lua 1.0.1

An IDE for Lua, on the Daedalus Platform. Free and open source, under the [MIT licence](LICENSE).

It is written for Lua 5.1 to 5.5 and LuaJIT, and has:

- errors as you type and completion, from [LuaLS](https://github.com/LuaLS/lua-language-server) 3.19.4;
- reformatting with [StyLua](https://github.com/JohnnyMorganz/StyLua) 2.7.0, and an `end` written for you after Enter;
- running a script, and [busted](https://lunarmodules.github.io/busted/) tests with marks in the gutter, so one test can run alone;
- a debugger of its own, written in plain Lua: breakpoints with conditions, stepping, pausing, variables, tables with their metatables, evaluating in a frame, coroutines and errors that are not caught;
- a LuaRocks window: the project's rockspec, its dependencies, and rocks kept per project in `lua_modules`.

LuaLS and StyLua are offered as a download the first time; each file is checked against a fixed SHA-256.

## New projects

New Project offers a **Lua Application** (`main.lua`, modules in `src`, busted specs), a
**Lua Rock** (a rockspec with its test dependencies) and a **LÖVE Game**.

## Build

This repository holds all the IDE's source code: `core/` contains the Daedalus core and Daedalus
Web's plugins, so one clone builds the whole IDE.

    git clone https://github.com/MrWizardTB/DaedalusLua-IDE.git DaedalusLua
    cd DaedalusLua
    scripts/cargo-safe run -p daedalus-lua -- FOLDER

Tests: `scripts/cargo-safe test -p daedalus-plugin-lua`. The debugger's test runs under every Lua it finds on PATH.

| Folder | |
|---|---|
| `app` | `main.rs`: the name, the logo and the list of plugins |
| `plugins/lua` | The Lua plugin: language, LuaLS and StyLua, runs, busted, the debugger, LuaRocks, new projects |
| `core/crates` | The Daedalus core: text, platform, UI and AI. Copied from [Daedalus Platform](https://github.com/MrWizardTB/DaedalusPlatform), branch `fast-v1`, commit 3d327ca |
| `core/plugins` | The Web and Database plugins. Copied from [Daedalus Web](https://github.com/MrWizardTB/DaedalusWeb-IDE), tag v1.0.6 |
| `core/assets` | The core's icons, fonts, themes and brand |
| `brand` | Logo and tiles (from the Daedalus Studio brand) |

## Tested, and not yet

Tested in the app on Linux with Lua 5.4: editing, completion, reformatting, running, busted,
the debugger, both Lua templates, the LuaRocks window and the downloads. The debugger's test also
passes on Lua 5.1 and LuaJIT.

Not tested yet: LÖVE and its template, running on Lua 5.2, 5.3 and 5.5, hererocks, macOS and Windows.
The debugger needs named pipes, so it does not work on Windows. Not built yet: debugging busted tests
and LÖVE games, luacheck or selene, Luau, coverage.
