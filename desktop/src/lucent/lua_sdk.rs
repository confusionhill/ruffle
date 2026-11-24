use super::SharedLucentState;
use chrono::Local;
use mlua::{HookTriggers, Lua, RegistryKey, Thread, ThreadStatus, Value as LuaValue, VmState};
use serde_json::Value as JsonValue;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub struct ScriptLogEntry {
    pub timestamp: String,
    pub message: String,
    pub is_error: bool,
}

fn now_hms() -> String {
    Local::now().format("%H:%M:%S").to_string()
}

pub struct LuaRunner {
    lua: Lua,
    state_ref: Option<Weak<Mutex<super::engines::LucentState>>>,
    thread_key: Option<RegistryKey>,
    next_resume_at: Option<Instant>,
    stop_flag: Arc<AtomicBool>,
    pub is_running: bool,
    pub status_text: String,
    pub last_error: Option<String>,
    pub console_logs: Arc<Mutex<Vec<ScriptLogEntry>>>,
    pub script_name: String,
    pub script_source: String,
}

impl LuaRunner {
    pub fn new() -> Self {
        let console_logs = Arc::new(Mutex::new(Vec::new()));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let lua = Self::create_sandboxed_lua(&console_logs, &stop_flag);
        Self {
            lua,
            state_ref: None,
            thread_key: None,
            next_resume_at: None,
            stop_flag,
            is_running: false,
            status_text: "Idle".to_string(),
            last_error: None,
            console_logs,
            script_name: "bot.lua".to_string(),
            script_source: Self::default_script().to_string(),
        }
    }

    pub fn bind_state(&mut self, state: &SharedLucentState) {
        let weak = Arc::downgrade(state);
        self.state_ref = Some(weak.clone());
        self.register_lucent_api(weak);
        let _ = self
            .lua
            .load(super::DEFAULT_PRELUDE_LUA)
            .set_name("prelude.lua")
            .exec();
    }

    pub fn reset_and_reload(&mut self) {
        self.stop();
        self.lua = Self::create_sandboxed_lua(&self.console_logs, &self.stop_flag);
        if let Some(weak) = self.state_ref.clone() {
            self.register_lucent_api(weak);
            if let Err(err) = self
                .lua
                .load(super::DEFAULT_PRELUDE_LUA)
                .set_name("prelude.lua")
                .exec()
            {
                self.append_log(format!("Prelude error: {err}"), true);
            }
        }
        self.status_text = "Idle".to_string();
        self.last_error = None;
    }

    fn default_script() -> &'static str {
        r#"-- Sample Lucent Lua Script
print("Map:", player.map(), "HP:", player.hp(), "/", player.maxHp())

env.whitelistDrop("Bone Dust")
env.enableDrops(true)

for i = 1, 5 do
    if player.isLoaded() then
        if player.hp() < (player.maxHp() * 0.4) then
            print("Low HP, resting...")
            player.rest()
            sleep(1500)
        else
            kill("*")
        end
    end
    sleep(250)
end
print("Done!")
"#
    }

    fn create_sandboxed_lua(
        logs: &Arc<Mutex<Vec<ScriptLogEntry>>>,
        stop_flag: &Arc<AtomicBool>,
    ) -> Lua {
        let lua = Lua::new();

        // Remove unsafe filesystem/process globals
        let globals = lua.globals();
        for blocked in ["io", "dofile", "loadfile"] {
            let _ = globals.set(blocked, LuaValue::Nil);
        }
        if let Ok(os_tbl) = globals.get::<mlua::Table>("os") {
            for fn_name in ["execute", "remove", "rename", "exit", "setlocale", "tmpname", "getenv"] {
                let _ = os_tbl.set(fn_name, LuaValue::Nil);
            }
        }
        if let Ok(pkg_tbl) = globals.get::<mlua::Table>("package") {
            let _ = pkg_tbl.set("loadlib", LuaValue::Nil);
        }

        // Capture print(...)
        let logs_clone = logs.clone();
        if let Ok(print_fn) = lua.create_function(move |_, args: mlua::Variadic<LuaValue>| {
            let parts: Vec<String> = args.into_iter().map(lua_value_to_string).collect();
            let msg = parts.join("\t");
            if let Ok(mut guard) = logs_clone.lock() {
                guard.push(ScriptLogEntry {
                    timestamp: now_hms(),
                    message: msg,
                    is_error: false,
                });
                if guard.len() > 400 {
                    let excess = guard.len() - 400;
                    guard.drain(0..excess);
                }
            }
            Ok(())
        }) {
            let _ = globals.set("print", print_fn);
        }

        // Built-in yielding sleep(ms)
        let _ = lua
            .load("function sleep(ms) return coroutine.yield(math.max(1, tonumber(ms) or 16)) end")
            .set_name("sleep_shim")
            .exec();

        // Stop hook every 50,000 instructions
        let flag = stop_flag.clone();
        lua.set_hook(
            HookTriggers::new().every_nth_instruction(50_000),
            move |_, _| {
                if flag.load(Ordering::Relaxed) {
                    Err(mlua::Error::RuntimeError("Script stopped".to_string()))
                } else {
                    Ok(VmState::Continue)
                }
            },
        );

        lua
    }

    pub fn append_log(&self, msg: String, is_error: bool) {
        if let Ok(mut guard) = self.console_logs.lock() {
            guard.push(ScriptLogEntry {
                timestamp: now_hms(),
                message: msg,
                is_error,
            });
            if guard.len() > 400 {
                let excess = guard.len() - 400;
                guard.drain(0..excess);
            }
        }
    }

    pub fn clear_logs(&self) {
        if let Ok(mut guard) = self.console_logs.lock() {
            guard.clear();
        }
    }

    pub fn run(&mut self, source: &str, name: &str) {
        self.stop();
        self.last_error = None;
        self.stop_flag.store(false, Ordering::Relaxed);

        let func = match self.lua.load(source).set_name(name).into_function() {
            Ok(f) => f,
            Err(err) => {
                let msg = err.to_string();
                self.last_error = Some(msg.clone());
                self.status_text = "Error".to_string();
                self.append_log(msg, true);
                return;
            }
        };

        let thread = match self.lua.create_thread(func) {
            Ok(t) => t,
            Err(err) => {
                let msg = err.to_string();
                self.last_error = Some(msg.clone());
                self.status_text = "Error".to_string();
                self.append_log(msg, true);
                return;
            }
        };

        match self.lua.create_registry_value(thread) {
            Ok(key) => {
                self.thread_key = Some(key);
                self.is_running = true;
                self.status_text = format!("Running {name}");
                self.next_resume_at = Some(Instant::now());
                self.step_resume();
            }
            Err(err) => {
                let msg = err.to_string();
                self.last_error = Some(msg.clone());
                self.status_text = "Error".to_string();
                self.append_log(msg, true);
            }
        }
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        self.next_resume_at = None;
        if let Some(key) = self.thread_key.take() {
            let _ = self.lua.remove_registry_value(key);
        }
        if self.is_running {
            self.is_running = false;
            self.status_text = "Stopped".to_string();
            self.append_log("Script stopped.".to_string(), false);
        }
    }

    pub fn tick(&mut self) {
        if !self.is_running {
            return;
        }
        let Some(due) = self.next_resume_at else {
            return;
        };
        if Instant::now() < due {
            return;
        }
        self.step_resume();
    }

    fn step_resume(&mut self) {
        if self.stop_flag.load(Ordering::Relaxed) {
            return;
        }
        let Some(ref key) = self.thread_key else {
            self.is_running = false;
            return;
        };
        let Ok(thread) = self.lua.registry_value::<Thread>(key) else {
            self.finish_run(Some("Coroutine lost".to_string()));
            return;
        };

        match thread.resume::<LuaValue>(()) {
            Ok(yielded) => match thread.status() {
                ThreadStatus::Resumable => {
                    let delay_ms = match yielded {
                        LuaValue::Integer(i) => i.max(1) as u64,
                        LuaValue::Number(n) => n.max(1.0) as u64,
                        _ => 16,
                    };
                    self.next_resume_at = Some(Instant::now() + Duration::from_millis(delay_ms));
                }
                ThreadStatus::Finished => {
                    self.finish_run(None);
                }
                ThreadStatus::Error => {
                    self.finish_run(Some("Coroutine error".to_string()));
                }
                ThreadStatus::Running => {}
            },
            Err(err) => {
                self.finish_run(Some(err.to_string()));
            }
        }
    }

    fn finish_run(&mut self, error: Option<String>) {
        self.next_resume_at = None;
        if let Some(key) = self.thread_key.take() {
            let _ = self.lua.remove_registry_value(key);
        }
        self.is_running = false;
        if let Some(err) = error {
            self.last_error = Some(err.clone());
            self.status_text = "Error".to_string();
            self.append_log(err, true);
        } else {
            self.status_text = "Finished".to_string();
        }
    }

    // MARK: - Lucent API Registration

    fn register_lucent_api(&self, weak: Weak<Mutex<super::engines::LucentState>>) {
        let lua = &self.lua;

        // player.*
        if let Ok(tbl) = lua.create_table() {
            reg_fn(lua, &tbl, "isLoaded", weak.clone(), |s, _| {
                Ok(LuaValue::Boolean(s.bridge.is_player_loaded()))
            });
            reg_fn(lua, &tbl, "hp", weak.clone(), |s, _| {
                Ok(LuaValue::Integer(s.bridge.get_player_hp()))
            });
            reg_fn(lua, &tbl, "maxHp", weak.clone(), |s, _| {
                Ok(LuaValue::Integer(s.bridge.get_player_max_hp()))
            });
            reg_fn(lua, &tbl, "mp", weak.clone(), |s, _| {
                Ok(LuaValue::Integer(s.bridge.get_player_mp()))
            });
            reg_fn(lua, &tbl, "maxMp", weak.clone(), |s, _| {
                Ok(LuaValue::Integer(s.bridge.get_player_max_mp()))
            });
            reg_fn(lua, &tbl, "cell", weak.clone(), |s, l| {
                Ok(LuaValue::String(l.create_string(&s.bridge.get_player_cell())?))
            });
            reg_fn(lua, &tbl, "pad", weak.clone(), |s, l| {
                Ok(LuaValue::String(l.create_string(&s.bridge.get_player_pad())?))
            });
            reg_fn(lua, &tbl, "map", weak.clone(), |s, l| {
                Ok(LuaValue::String(l.create_string(&s.bridge.get_player_map())?))
            });
            reg_fn(lua, &tbl, "data", weak.clone(), |s, l| {
                json_to_lua(l, &s.bridge.call_json_parsed("player.getData", vec![]))
            });
            reg_fn_args(lua, &tbl, "jump", weak.clone(), |s, _, args| {
                let cell = arg_str(&args, 0).unwrap_or_else(|| "Enter".to_string());
                let pad = arg_str(&args, 1).unwrap_or_else(|| "Spawn".to_string());
                Ok(LuaValue::Boolean(s.bridge.jump(&cell, &pad)))
            });
            reg_fn_args(lua, &tbl, "join", weak.clone(), |s, _, args| {
                let Some(map) = arg_str(&args, 0) else {
                    return Ok(LuaValue::Boolean(false));
                };
                let cell = arg_str(&args, 1).unwrap_or_else(|| "Enter".to_string());
                let pad = arg_str(&args, 2).unwrap_or_else(|| "Spawn".to_string());
                Ok(LuaValue::Boolean(s.bridge.join_map(&map, &cell, &pad)))
            });
            reg_fn(lua, &tbl, "rest", weak.clone(), |s, _| {
                Ok(LuaValue::Boolean(s.bridge.rest()))
            });
            reg_fn_args(lua, &tbl, "goTo", weak.clone(), |s, _, args| {
                if let Some(name) = arg_str(&args, 0) {
                    s.bridge.go_to_player(&name);
                }
                Ok(LuaValue::Nil)
            });
            reg_fn_args(lua, &tbl, "hasBoost", weak.clone(), |s, _, args| {
                let ok = arg_str(&args, 0)
                    .map(|k| s.bridge.has_active_boost(&k))
                    .unwrap_or(false);
                Ok(LuaValue::Boolean(ok))
            });
            let _ = lua.globals().set("player", tbl);
        }

        // world.*
        if let Ok(tbl) = lua.create_table() {
            reg_fn(lua, &tbl, "cells", weak.clone(), |s, l| {
                let arr: Vec<JsonValue> = s.bridge.get_cells().into_iter().map(JsonValue::String).collect();
                json_to_lua(l, &JsonValue::Array(arr))
            });
            reg_fn(lua, &tbl, "pads", weak.clone(), |s, l| {
                let arr: Vec<JsonValue> = s.bridge.get_cell_pads().into_iter().map(JsonValue::String).collect();
                json_to_lua(l, &JsonValue::Array(arr))
            });
            reg_fn(lua, &tbl, "reload", weak.clone(), |s, _| {
                s.bridge.reload_map();
                Ok(LuaValue::Nil)
            });
            reg_fn(lua, &tbl, "setSpawnPoint", weak.clone(), |s, _| {
                s.bridge.set_spawn_point();
                Ok(LuaValue::Nil)
            });
            reg_fn_args(lua, &tbl, "loadSwf", weak.clone(), |s, _, args| {
                if let Some(path) = arg_str(&args, 0) {
                    s.bridge.load_map_swf(&path);
                }
                Ok(LuaValue::Nil)
            });
            let _ = lua.globals().set("world", tbl);
        }

        // combat.*
        if let Ok(tbl) = lua.create_table() {
            reg_fn_args(lua, &tbl, "attack", weak.clone(), |s, _, args| {
                let target = arg_str(&args, 0).unwrap_or_else(|| "*".to_string());
                Ok(LuaValue::Boolean(s.bridge.attack_monster(&target)))
            });
            reg_fn_args(lua, &tbl, "useSkill", weak.clone(), |s, _, args| {
                let Some(slot) = arg_i64(&args, 0) else {
                    return Ok(LuaValue::Boolean(false));
                };
                let target = arg_str(&args, 1);
                let force = arg_bool(&args, 2).unwrap_or(false);
                Ok(LuaValue::Boolean(
                    s.bridge.use_skill(slot, target.as_deref(), force),
                ))
            });
            reg_fn(lua, &tbl, "hasTarget", weak.clone(), |s, _| {
                Ok(LuaValue::Boolean(s.bridge.has_target()))
            });
            reg_fn(lua, &tbl, "target", weak.clone(), |s, l| {
                json_to_lua(l, &s.bridge.get_target_json())
            });
            reg_fn_args(lua, &tbl, "cooldown", weak.clone(), |s, _, args| {
                let cd = arg_i64(&args, 0)
                    .map(|slot| s.bridge.get_skill_cooldown_remaining(slot))
                    .unwrap_or(0);
                Ok(LuaValue::Integer(cd))
            });
            reg_fn(lua, &tbl, "cancelAutoAttack", weak.clone(), |s, _| {
                s.bridge.cancel_auto_attack();
                Ok(LuaValue::Nil)
            });
            reg_fn(lua, &tbl, "cancelTarget", weak.clone(), |s, _| {
                s.bridge.cancel_target();
                Ok(LuaValue::Nil)
            });
            reg_fn_args(lua, &tbl, "startAuto", weak.clone(), |s, _, args| {
                if let Some(name) = arg_str(&args, 0)
                    && let Some(idx) = s
                        .combat
                        .profiles
                        .iter()
                        .position(|p| p.name.eq_ignore_ascii_case(&name))
                {
                    s.combat.selected_index = idx;
                }
                s.combat.start();
                Ok(LuaValue::Nil)
            });
            reg_fn(lua, &tbl, "stopAuto", weak.clone(), |s, _| {
                s.combat.stop(&s.bridge);
                Ok(LuaValue::Nil)
            });
            let _ = lua.globals().set("combat", tbl);
        }

        // inventory.*, temp.*, house.*, bank.*
        if let Ok(tbl) = lua.create_table() {
            reg_fn(lua, &tbl, "items", weak.clone(), |s, l| {
                json_to_lua(l, &s.bridge.call_json_parsed("inventory.getItems", vec![]))
            });
            reg_fn_args(lua, &tbl, "count", weak.clone(), |s, _, args| {
                let cnt = arg_str(&args, 0)
                    .map(|name| count_item(&s.bridge, "inventory.getItems", &name))
                    .unwrap_or(0);
                Ok(LuaValue::Integer(cnt))
            });
            reg_fn_args(lua, &tbl, "equip", weak.clone(), |s, _, args| {
                let ok = arg_str(&args, 0)
                    .map(|name| s.bridge.equip_inventory_item(&name))
                    .unwrap_or(false);
                Ok(LuaValue::Boolean(ok))
            });
            reg_fn_args(lua, &tbl, "use", weak.clone(), |s, _, args| {
                let ok = arg_str(&args, 0)
                    .map(|name| s.bridge.use_inventory_item(&name))
                    .unwrap_or(false);
                Ok(LuaValue::Boolean(ok))
            });
            let _ = lua.globals().set("inventory", tbl);
        }

        if let Ok(tbl) = lua.create_table() {
            reg_fn(lua, &tbl, "items", weak.clone(), |s, l| {
                json_to_lua(l, &s.bridge.call_json_parsed("tempInventory.getItems", vec![]))
            });
            reg_fn_args(lua, &tbl, "count", weak.clone(), |s, _, args| {
                let cnt = arg_str(&args, 0)
                    .map(|name| count_item(&s.bridge, "tempInventory.getItems", &name))
                    .unwrap_or(0);
                Ok(LuaValue::Integer(cnt))
            });
            let _ = lua.globals().set("temp", tbl);
        }

        if let Ok(tbl) = lua.create_table() {
            reg_fn(lua, &tbl, "items", weak.clone(), |s, l| {
                json_to_lua(l, &s.bridge.call_json_parsed("house.getItems", vec![]))
            });
            let _ = lua.globals().set("house", tbl);
        }

        if let Ok(tbl) = lua.create_table() {
            reg_fn(lua, &tbl, "open", weak.clone(), |s, _| {
                Ok(LuaValue::Boolean(s.bridge.open_bank()))
            });
            reg_fn(lua, &tbl, "isOpen", weak.clone(), |s, _| {
                Ok(LuaValue::Boolean(s.bridge.is_bank_open()))
            });
            reg_fn(lua, &tbl, "items", weak.clone(), |s, l| {
                json_to_lua(l, &s.bridge.call_json_parsed("bank.getItems", vec![]))
            });
            reg_fn_args(lua, &tbl, "deposit", weak.clone(), |s, _, args| {
                let ok = arg_str(&args, 0)
                    .map(|item| s.bridge.deposit_to_bank(&item))
                    .unwrap_or(false);
                Ok(LuaValue::Boolean(ok))
            });
            reg_fn_args(lua, &tbl, "withdraw", weak.clone(), |s, _, args| {
                let ok = arg_str(&args, 0)
                    .map(|item| s.bridge.withdraw_from_bank(&item))
                    .unwrap_or(false);
                Ok(LuaValue::Boolean(ok))
            });
            let _ = lua.globals().set("bank", tbl);
        }

        // quests.*, drops.*, shops.*
        if let Ok(tbl) = lua.create_table() {
            reg_fn_args(lua, &tbl, "load", weak.clone(), |s, _, args| {
                if let Some(id) = arg_i64(&args, 0) {
                    let silent = arg_bool(&args, 1).unwrap_or(false);
                    s.bridge.load_quest(id, silent);
                }
                Ok(LuaValue::Nil)
            });
            reg_fn_args(lua, &tbl, "accept", weak.clone(), |s, _, args| {
                let ok = arg_i64(&args, 0)
                    .map(|id| s.bridge.accept_quest(id))
                    .unwrap_or(false);
                Ok(LuaValue::Boolean(ok))
            });
            reg_fn_args(lua, &tbl, "canComplete", weak.clone(), |s, _, args| {
                let ok = arg_i64(&args, 0)
                    .map(|id| s.bridge.can_complete_quest(id))
                    .unwrap_or(false);
                Ok(LuaValue::Boolean(ok))
            });
            reg_fn_args(lua, &tbl, "complete", weak.clone(), |s, _, args| {
                let ok = arg_i64(&args, 0)
                    .map(|id| s.bridge.complete_quest(id, arg_i64(&args, 1)))
                    .unwrap_or(false);
                Ok(LuaValue::Boolean(ok))
            });
            reg_fn(lua, &tbl, "accepted", weak.clone(), |s, l| {
                json_to_lua(l, &s.bridge.call_json_parsed("quests.getAccepted", vec![]))
            });
            let _ = lua.globals().set("quests", tbl);
        }

        if let Ok(tbl) = lua.create_table() {
            reg_fn_args(lua, &tbl, "accept", weak.clone(), |s, _, args| {
                let ok = if let Some(id) = arg_i64(&args, 0) {
                    s.bridge.accept_drop_id(id)
                } else if let Some(name) = arg_str(&args, 0) {
                    s.env.accept_drop_by_name_or_id(&name, &s.bridge)
                } else {
                    false
                };
                Ok(LuaValue::Boolean(ok))
            });
            reg_fn_args(lua, &tbl, "reject", weak.clone(), |s, _, args| {
                let ok = if let Some(id) = arg_i64(&args, 0) {
                    s.bridge.reject_drop_id(id)
                } else if let Some(name) = arg_str(&args, 0) {
                    s.env.reject_drop_by_name_or_id(&name, &s.bridge)
                } else {
                    false
                };
                Ok(LuaValue::Boolean(ok))
            });
            let _ = lua.globals().set("drops", tbl);
        }

        if let Ok(tbl) = lua.create_table() {
            reg_fn_args(lua, &tbl, "load", weak.clone(), |s, _, args| {
                if let Some(id) = arg_i64(&args, 0) {
                    s.bridge.load_shop(id);
                }
                Ok(LuaValue::Nil)
            });
            reg_fn_args(lua, &tbl, "loadHair", weak.clone(), |s, _, args| {
                if let Some(id) = arg_i64(&args, 0) {
                    s.bridge.load_hair_shop(id);
                }
                Ok(LuaValue::Nil)
            });
            reg_fn(lua, &tbl, "loadArmorCustomize", weak.clone(), |s, _| {
                s.bridge.load_armor_customize();
                Ok(LuaValue::Nil)
            });
            reg_fn(lua, &tbl, "close", weak.clone(), |s, _| {
                s.bridge.close_shop();
                Ok(LuaValue::Nil)
            });
            let _ = lua.globals().set("shops", tbl);
        }

        // env.*
        if let Ok(tbl) = lua.create_table() {
            reg_fn_args(lua, &tbl, "enableDrops", weak.clone(), |s, _, args| {
                s.env.drops_enabled = arg_bool(&args, 0).unwrap_or(true);
                Ok(LuaValue::Nil)
            });
            reg_fn_args(lua, &tbl, "rejectUnregistered", weak.clone(), |s, _, args| {
                s.env.reject_unregistered_drops = arg_bool(&args, 0).unwrap_or(true);
                Ok(LuaValue::Nil)
            });
            reg_fn_args(lua, &tbl, "whitelistDrop", weak.clone(), |s, _, args| {
                if let Some(item) = arg_str(&args, 0) {
                    s.env.add_drop_item(&item);
                }
                Ok(LuaValue::Nil)
            });
            reg_fn_args(lua, &tbl, "enableQuests", weak.clone(), |s, _, args| {
                s.env.quests_enabled = arg_bool(&args, 0).unwrap_or(true);
                Ok(LuaValue::Nil)
            });
            reg_fn_args(lua, &tbl, "registerQuest", weak.clone(), |s, _, args| {
                if let Some(qid) = arg_i64(&args, 0) {
                    s.env.add_quest(qid, arg_i64(&args, 1));
                }
                Ok(LuaValue::Nil)
            });
            reg_fn_args(lua, &tbl, "enableBoosts", weak.clone(), |s, _, args| {
                s.env.boosts_enabled = arg_bool(&args, 0).unwrap_or(true);
                Ok(LuaValue::Nil)
            });
            reg_fn_args(lua, &tbl, "registerBoost", weak.clone(), |s, _, args| {
                if let Some(name) = arg_str(&args, 0) {
                    s.env.add_boost(&name);
                }
                Ok(LuaValue::Nil)
            });
            let _ = lua.globals().set("env", tbl);
        }

        // packet.* & settings.*
        if let Ok(tbl) = lua.create_table() {
            reg_fn_args(lua, &tbl, "send", weak.clone(), |s, _, args| {
                if let Some(pkt) = arg_str(&args, 0) {
                    let _ = s.bridge.send_server_packet(&pkt, "string");
                }
                Ok(LuaValue::Nil)
            });
            reg_fn_args(lua, &tbl, "sendClient", weak.clone(), |s, _, args| {
                let ok = arg_str(&args, 0)
                    .map(|pkt| {
                        let enc = arg_str(&args, 1).unwrap_or_else(|| "str".to_string());
                        s.bridge.send_client_packet(&pkt, &enc)
                    })
                    .unwrap_or(false);
                Ok(LuaValue::Boolean(ok))
            });
            let _ = lua.globals().set("packet", tbl);
        }

        if let Ok(tbl) = lua.create_table() {
            reg_fn_args(lua, &tbl, "infiniteRange", weak.clone(), |s, _, args| {
                s.bridge.set_infinite_range(arg_bool(&args, 0).unwrap_or(true));
                Ok(LuaValue::Nil)
            });
            reg_fn_args(lua, &tbl, "provokeCell", weak.clone(), |s, _, args| {
                s.bridge.set_provoke_cell(arg_bool(&args, 0).unwrap_or(true));
                Ok(LuaValue::Nil)
            });
            reg_fn_args(lua, &tbl, "enemyMagnet", weak.clone(), |s, _, args| {
                s.bridge.set_enemy_magnet(arg_bool(&args, 0).unwrap_or(true));
                Ok(LuaValue::Nil)
            });
            reg_fn_args(lua, &tbl, "hidePlayers", weak.clone(), |s, _, args| {
                s.bridge.set_other_players_visible(!arg_bool(&args, 0).unwrap_or(true));
                Ok(LuaValue::Nil)
            });
            reg_fn_args(lua, &tbl, "skipCutscenes", weak.clone(), |s, _, args| {
                s.bridge.set_skip_cutscenes(arg_bool(&args, 0).unwrap_or(true));
                Ok(LuaValue::Nil)
            });
            reg_fn_args(lua, &tbl, "animations", weak.clone(), |s, _, args| {
                s.bridge.set_animations_enabled(arg_bool(&args, 0).unwrap_or(true));
                Ok(LuaValue::Nil)
            });
            reg_fn_args(lua, &tbl, "collisions", weak.clone(), |s, _, args| {
                s.bridge.set_collisions_enabled(arg_bool(&args, 0).unwrap_or(true));
                Ok(LuaValue::Nil)
            });
            reg_fn_args(lua, &tbl, "deathAds", weak.clone(), |s, _, args| {
                s.bridge.set_death_ads_visible(arg_bool(&args, 0).unwrap_or(true));
                Ok(LuaValue::Nil)
            });
            reg_fn_args(lua, &tbl, "lagKiller", weak.clone(), |s, _, args| {
                s.bridge.set_lag_killer_enabled(arg_bool(&args, 0).unwrap_or(true));
                Ok(LuaValue::Nil)
            });
            reg_fn_args(lua, &tbl, "walkSpeed", weak.clone(), |s, _, args| {
                if let Some(speed) = arg_i64(&args, 0) {
                    s.bridge.set_walk_speed(speed);
                }
                Ok(LuaValue::Nil)
            });
            reg_fn_args(lua, &tbl, "fps", weak.clone(), |s, _, args| {
                if let Some(fps) = arg_i64(&args, 0) {
                    s.bridge.set_frame_rate(fps);
                }
                Ok(LuaValue::Nil)
            });
            reg_fn_args(lua, &tbl, "customName", weak.clone(), |s, _, args| {
                match arg_str(&args, 0) {
                    Some(name) if !name.is_empty() => s.bridge.set_custom_name(&name),
                    _ => s.bridge.reset_custom_name(),
                }
                Ok(LuaValue::Nil)
            });
            reg_fn_args(lua, &tbl, "customGuild", weak, |s, _, args| {
                match arg_str(&args, 0) {
                    Some(guild) if !guild.is_empty() => s.bridge.set_custom_guild(&guild),
                    _ => s.bridge.reset_custom_guild(),
                }
                Ok(LuaValue::Nil)
            });
            let _ = lua.globals().set("settings", tbl);
        }
    }
}

fn count_item(bridge: &super::bridge::LucentBridge, endpoint: &str, name: &str) -> i64 {
    let JsonValue::Array(items) = bridge.call_json_parsed(endpoint, vec![]) else {
        return 0;
    };
    let target = name.trim();
    let mut total = 0;
    for item in items {
        let item_name = item
            .get("sName")
            .or_else(|| item.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if item_name.eq_ignore_ascii_case(target) {
            let qty = item
                .get("iQty")
                .or_else(|| item.get("quantity"))
                .and_then(|v| v.as_i64())
                .unwrap_or(1);
            total += qty;
        }
    }
    total
}

fn reg_fn<F>(
    lua: &Lua,
    tbl: &mlua::Table,
    name: &str,
    weak: Weak<Mutex<super::engines::LucentState>>,
    f: F,
) where
    F: Fn(&mut super::engines::LucentState, &Lua) -> mlua::Result<LuaValue> + 'static,
{
    if let Ok(func) = lua.create_function(move |l, _: mlua::Variadic<LuaValue>| {
        let Some(arc) = weak.upgrade() else {
            return Ok(LuaValue::Nil);
        };
        let Ok(mut state) = arc.lock() else {
            return Ok(LuaValue::Nil);
        };
        f(&mut state, l)
    }) {
        let _ = tbl.set(name, func);
    }
}

fn reg_fn_args<F>(
    lua: &Lua,
    tbl: &mlua::Table,
    name: &str,
    weak: Weak<Mutex<super::engines::LucentState>>,
    f: F,
) where
    F: Fn(&mut super::engines::LucentState, &Lua, Vec<LuaValue>) -> mlua::Result<LuaValue>
        + 'static,
{
    if let Ok(func) = lua.create_function(move |l, args: mlua::Variadic<LuaValue>| {
        let Some(arc) = weak.upgrade() else {
            return Ok(LuaValue::Nil);
        };
        let Ok(mut state) = arc.lock() else {
            return Ok(LuaValue::Nil);
        };
        let vec_args: Vec<LuaValue> = args.into_iter().collect();
        f(&mut state, l, vec_args)
    }) {
        let _ = tbl.set(name, func);
    }
}

fn arg_str(args: &[LuaValue], idx: usize) -> Option<String> {
    match args.get(idx)? {
        LuaValue::String(s) => s.to_str().ok().map(|b| b.to_string()),
        LuaValue::Integer(i) => Some(i.to_string()),
        LuaValue::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn arg_i64(args: &[LuaValue], idx: usize) -> Option<i64> {
    match args.get(idx)? {
        LuaValue::Integer(i) => Some(*i),
        LuaValue::Number(n) => Some(*n as i64),
        LuaValue::String(s) => s.to_str().ok().and_then(|v| v.trim().parse::<i64>().ok()),
        _ => None,
    }
}

fn arg_bool(args: &[LuaValue], idx: usize) -> Option<bool> {
    match args.get(idx)? {
        LuaValue::Boolean(b) => Some(*b),
        LuaValue::Integer(i) => Some(*i != 0),
        _ => None,
    }
}

fn lua_value_to_string(v: LuaValue) -> String {
    match v {
        LuaValue::Nil => "nil".to_string(),
        LuaValue::Boolean(b) => b.to_string(),
        LuaValue::Integer(i) => i.to_string(),
        LuaValue::Number(n) => n.to_string(),
        LuaValue::String(s) => s.to_str().map(|b| b.to_string()).unwrap_or_default(),
        other => format!("{other:?}"),
    }
}

fn json_to_lua(lua: &Lua, val: &JsonValue) -> mlua::Result<LuaValue> {
    match val {
        JsonValue::Null => Ok(LuaValue::Nil),
        JsonValue::Bool(b) => Ok(LuaValue::Boolean(*b)),
        JsonValue::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(LuaValue::Integer(i))
            } else {
                Ok(LuaValue::Number(n.as_f64().unwrap_or(0.0)))
            }
        }
        JsonValue::String(s) => Ok(LuaValue::String(lua.create_string(s)?)),
        JsonValue::Array(arr) => {
            let tbl = lua.create_table()?;
            for (idx, item) in arr.iter().enumerate() {
                tbl.set(idx + 1, json_to_lua(lua, item)?)?;
            }
            Ok(LuaValue::Table(tbl))
        }
        JsonValue::Object(map) => {
            let tbl = lua.create_table()?;
            for (k, v) in map {
                tbl.set(k.as_str(), json_to_lua(lua, v)?)?;
            }
            Ok(LuaValue::Table(tbl))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_lua_basic_and_print_capture() {
        let mut runner = LuaRunner::new();
        runner.run(
            r#"
            local sum = 0
            for i = 1, 5 do
                if i % 2 == 1 then sum = sum + i end
            end
            print("sum=" .. sum)
            "#,
            "test.lua",
        );
        assert!(!runner.is_running);
        assert!(runner.last_error.is_none());
        let logs = runner.console_logs.lock().expect("logs lock");
        assert_eq!(logs.last().map(|l| l.message.as_str()), Some("sum=9"));
    }

    #[test]
    fn test_lua_coroutine_sleep_and_stop() {
        let mut runner = LuaRunner::new();
        runner.run(
            r#"
            print("tick1")
            sleep(500)
            print("tick2")
            "#,
            "sleep.lua",
        );
        assert!(runner.is_running);
        runner.stop();
        assert!(!runner.is_running);
        let logs = runner.console_logs.lock().expect("logs lock");
        assert_eq!(logs.first().map(|l| l.message.as_str()), Some("tick1"));
        assert_eq!(logs.last().map(|l| l.message.as_str()), Some("Script stopped."));
    }
}

