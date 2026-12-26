//! The debugger: not written yet.

use daedalus_ui::platform::env::Env;
use daedalus_ui::platform::ext::{DebugLaunch, Launch};
use daedalus_ui::platform::project::Project;

pub fn launch(_env: &Env, _p: &Project, _l: Launch) -> Result<DebugLaunch, String> {
    Err("The Lua debugger is not ready yet.".into())
}
