pub mod bridge;
pub mod engines;
pub mod lua_sdk;
pub mod navigator;
pub mod ui;

use std::sync::{Arc, Mutex};

pub const DEFAULT_LOADER_SWF: &[u8] =
    include_bytes!("../../../ruffle-demo-macos/ruffle-demo-macos/loader-animation.swf");

pub const DEFAULT_PRELUDE_LUA: &str =
    include_str!("../../../ruffle-demo-macos/ruffle-demo-macos/prelude.lua");

pub type SharedLucentState = Arc<Mutex<engines::LucentState>>;

pub fn create_shared_state() -> SharedLucentState {
    let state = Arc::new(Mutex::new(engines::LucentState::new()));
    if let Ok(guard) = state.lock()
        && let Ok(mut lua) = guard.lua.lock()
    {
        lua.bind_state(&state);
    }
    state
}
