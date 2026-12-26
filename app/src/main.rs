//! Daedalus Lua: the Daedalus Platform with the Lua plugin, and Daedalus Web's plugins
//! for the JSON, YAML, HTML and databases that Lua programs work with.
#![cfg_attr(windows, windows_subsystem = "windows")]

use daedalus_ui::egui::Color32;
use daedalus_ui::ext::Product;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Daedalus AI's helper is this program too: before anything else, nothing opens.
    if daedalus_ai::helper::main(&args) {
        return;
    }
    // The run configuration "Web page" starts this program as its server.
    if args.first().is_some_and(|a| a == daedalus_plugin_web::SERVE) {
        if let Err(e) = daedalus_plugin_web::serve(&args[1..]) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    let product = Product {
        name: "Daedalus Lua",
        folder: "Lua1.0",
        version: env!("CARGO_PKG_VERSION"),
        releases: "",
        about: "For Lua: LuaLS, StyLua, LuaRocks, busted tests, LÖVE and the debugger.",
        // The working IDE keeps the blue of focus and selection, as every Daedalus IDE;
        // the brand's Lua blue is in the tile, the splash, Welcome and About.
        accent: Color32::from_rgb(0x5b, 0x7b, 0xff),
        tile: include_bytes!("../../brand/lua.svg"),
        tile_small: include_bytes!("../../brand/lua-small.svg"),
        // Lua first: its run types and file icons win over the web's.
        plugins: vec![
            Box::new(daedalus_plugin_lua::Lua),
            Box::new(daedalus_plugin_web::Web),
            Box::new(daedalus_plugin_database::Database),
            Box::new(daedalus_ai::DaedalusAi),
        ],
    };
    if let Err(e) = daedalus_ui::launch(product) {
        eprintln!("Daedalus Lua did not start: {e}");
        std::process::exit(1);
    }
}
