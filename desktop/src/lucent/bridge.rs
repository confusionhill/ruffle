use ruffle_core::Player;
use ruffle_core::external::Value as ExternalValue;
use serde_json::Value as JsonValue;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub struct LucentBridge {
    player: Option<Arc<Mutex<Player>>>,
}

impl LucentBridge {
    pub fn set_player(&mut self, player: Option<Arc<Mutex<Player>>>) {
        self.player = player;
    }

    pub fn call(&self, name: &str, args: Vec<JsonValue>) -> JsonValue {
        let Some(ref player_arc) = self.player else {
            return JsonValue::Null;
        };
        let ext_args: Vec<ExternalValue> = args.iter().map(json_to_external_value).collect();
        let res = if let Ok(mut player) = player_arc.lock() {
            player.call_internal_interface(name, ext_args)
        } else {
            ExternalValue::Null
        };
        external_value_to_json(&res)
    }

    pub fn call_bool(&self, name: &str, args: Vec<JsonValue>) -> bool {
        match self.call(name, args) {
            JsonValue::Bool(b) => b,
            JsonValue::Number(n) => n.as_i64().unwrap_or(0) != 0,
            JsonValue::String(s) => s.eq_ignore_ascii_case("true") || s == "1",
            _ => false,
        }
    }

    pub fn call_i64(&self, name: &str, args: Vec<JsonValue>) -> i64 {
        match self.call(name, args) {
            JsonValue::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).unwrap_or(0),
            JsonValue::String(s) => s.trim().parse::<i64>().unwrap_or(0),
            JsonValue::Bool(b) => i64::from(b),
            _ => 0,
        }
    }

    pub fn call_string(&self, name: &str, args: Vec<JsonValue>) -> String {
        match self.call(name, args) {
            JsonValue::String(s) => s,
            JsonValue::Null => String::new(),
            other => other.to_string(),
        }
    }

    pub fn call_json_parsed(&self, name: &str, args: Vec<JsonValue>) -> JsonValue {
        match self.call(name, args) {
            JsonValue::String(s) => serde_json::from_str(&s).unwrap_or(JsonValue::String(s)),
            other => other,
        }
    }

    pub fn call_string_array(&self, name: &str, args: Vec<JsonValue>) -> Vec<String> {
        match self.call_json_parsed(name, args) {
            JsonValue::Array(arr) => arr
                .into_iter()
                .map(|v| match v {
                    JsonValue::String(s) => s,
                    other => other.to_string(),
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    pub fn pretty_json(&self, name: &str, args: Vec<JsonValue>) -> String {
        let val = self.call_json_parsed(name, args);
        serde_json::to_string_pretty(&val).unwrap_or_else(|_| "null".to_string())
    }

    // MARK: - Auth

    pub fn is_logged_in(&self) -> bool {
        self.call_bool("auth.isLoggedIn", vec![])
    }

    pub fn get_servers(&self) -> Vec<JsonValue> {
        match self.call_json_parsed("auth.getServers", vec![]) {
            JsonValue::Array(arr) => arr,
            _ => Vec::new(),
        }
    }

    pub fn login(&self, username: &str, password: &str) -> bool {
        self.call_bool(
            "auth.login",
            vec![JsonValue::String(username.to_string()), JsonValue::String(password.to_string())],
        )
    }

    pub fn connect_to(&self, server: &str) -> JsonValue {
        self.call_json_parsed("auth.connectTo", vec![JsonValue::String(server.to_string())])
    }

    #[allow(dead_code)]
    pub fn logout(&self) {
        let _ = self.call("auth.logout", vec![]);
    }

    // MARK: - Bank

    pub fn open_bank(&self) -> bool {
        self.call_bool("bank.open", vec![])
    }

    pub fn is_bank_open(&self) -> bool {
        self.call_bool("bank.isOpen", vec![])
    }

    pub fn get_bank_items_json(&self) -> String {
        self.pretty_json("bank.getItems", vec![])
    }

    pub fn deposit_to_bank(&self, item: &str) -> bool {
        self.call_bool("bank.deposit", vec![serde_json::json!({ "name": item })])
    }

    pub fn withdraw_from_bank(&self, item: &str) -> bool {
        self.call_bool("bank.withdraw", vec![serde_json::json!({ "name": item })])
    }

    // MARK: - Player & World

    pub fn is_player_loaded(&self) -> bool {
        self.call_bool("player.isLoaded", vec![])
    }

    pub fn get_player_cell(&self) -> String {
        self.call_string("player.getCell", vec![])
    }

    pub fn get_player_pad(&self) -> String {
        self.call_string("player.getPad", vec![])
    }

    pub fn get_player_map(&self) -> String {
        self.call_string("player.getMap", vec![])
    }

    pub fn get_player_hp(&self) -> i64 {
        self.call_i64("player.getHp", vec![])
    }

    pub fn get_player_max_hp(&self) -> i64 {
        self.call_i64("player.getMaxHp", vec![])
    }

    pub fn get_player_mp(&self) -> i64 {
        self.call_i64("player.getMp", vec![])
    }

    pub fn get_player_max_mp(&self) -> i64 {
        self.call_i64("player.getMaxMp", vec![])
    }

    pub fn get_player_data_json(&self) -> String {
        self.pretty_json("player.getData", vec![])
    }

    pub fn has_active_boost(&self, boost_type: &str) -> bool {
        self.call_bool("player.hasActiveBoost", vec![JsonValue::String(boost_type.to_string())])
    }

    pub fn jump(&self, cell: &str, pad: &str) -> bool {
        self.call_bool(
            "player.jump",
            vec![JsonValue::String(cell.to_string()), JsonValue::String(pad.to_string())],
        )
    }

    pub fn join_map(&self, map: &str, cell: &str, pad: &str) -> bool {
        self.call_bool(
            "player.joinMap",
            vec![
                JsonValue::String(map.to_string()),
                JsonValue::String(cell.to_string()),
                JsonValue::String(pad.to_string()),
            ],
        )
    }

    pub fn rest(&self) -> bool {
        self.call_bool("player.rest", vec![])
    }

    pub fn go_to_player(&self, name: &str) {
        let _ = self.call("player.goToPlayer", vec![JsonValue::String(name.to_string())]);
    }

    pub fn get_cells(&self) -> Vec<String> {
        self.call_string_array("world.getCells", vec![])
    }

    pub fn get_cell_pads(&self) -> Vec<String> {
        self.call_string_array("world.getCellPads", vec![])
    }

    pub fn reload_map(&self) {
        let _ = self.call("world.reload", vec![]);
    }

    pub fn set_spawn_point(&self) {
        let _ = self.call("world.setSpawnPoint", vec![]);
    }

    pub fn load_map_swf(&self, swf: &str) {
        let _ = self.call("world.loadSwf", vec![JsonValue::String(swf.to_string())]);
    }

    // MARK: - Combat

    fn monster_selector(query: &str) -> JsonValue {
        let trimmed = query.trim();
        if let Ok(id) = trimmed.parse::<i64>() {
            serde_json::json!({ "monsterMapId": id })
        } else {
            let name = if trimmed.is_empty() { "*" } else { trimmed };
            serde_json::json!({ "name": name })
        }
    }

    pub fn attack_monster(&self, query: &str) -> bool {
        self.call_bool("combat.attackMonster", vec![Self::monster_selector(query)])
    }

    pub fn cancel_auto_attack(&self) {
        let _ = self.call("combat.cancelAutoAttack", vec![]);
    }

    pub fn cancel_target(&self) {
        let _ = self.call("combat.cancelTarget", vec![]);
    }

    pub fn has_target(&self) -> bool {
        self.call_bool("combat.hasTarget", vec![])
    }

    pub fn get_target_json(&self) -> JsonValue {
        self.call_json_parsed("combat.getTarget", vec![])
    }

    pub fn get_skill_cooldown_remaining(&self, slot: i64) -> i64 {
        self.call_i64("combat.getSkillCooldownRemaining", vec![serde_json::json!(slot)])
    }

    pub fn use_skill(&self, slot: i64, target: Option<&str>, force: bool) -> bool {
        let slot_str = JsonValue::String(slot.to_string());
        if let Some(t) = target {
            self.call_bool(
                "combat.useSkill",
                vec![slot_str, Self::monster_selector(t), JsonValue::Bool(force)],
            )
        } else {
            self.call_bool("combat.useSkill", vec![slot_str])
        }
    }

    // MARK: - Drops, Inventory, House, TempInventory

    pub fn accept_drop_id(&self, item_id: i64) -> bool {
        self.call_bool("drops.accept", vec![serde_json::json!(item_id)])
    }

    pub fn reject_drop_id(&self, item_id: i64) -> bool {
        self.call_bool("drops.reject", vec![serde_json::json!(item_id)])
    }

    pub fn get_inventory_json(&self) -> String {
        self.pretty_json("inventory.getItems", vec![])
    }

    pub fn get_house_json(&self) -> String {
        self.pretty_json("house.getItems", vec![])
    }

    pub fn get_temp_inventory_json(&self) -> String {
        self.pretty_json("tempInventory.getItems", vec![])
    }

    pub fn use_inventory_item(&self, query: &str) -> bool {
        self.call_bool("inventory.use", vec![serde_json::json!({ "name": query })])
    }

    pub fn equip_inventory_item(&self, query: &str) -> bool {
        self.call_bool("inventory.equip", vec![serde_json::json!({ "name": query })])
    }

    // MARK: - Quests & Shops

    pub fn load_quest(&self, id: i64, silent: bool) {
        let _ = self.call("quests.load", vec![serde_json::json!(id), JsonValue::Bool(silent)]);
    }

    pub fn accept_quest(&self, id: i64) -> bool {
        self.call_bool("quests.accept", vec![serde_json::json!(id)])
    }

    pub fn can_complete_quest(&self, id: i64) -> bool {
        self.call_bool("quests.canComplete", vec![serde_json::json!(id)])
    }

    pub fn complete_quest(&self, id: i64, reward_id: Option<i64>) -> bool {
        match reward_id {
            Some(rid) if rid > 0 => self.call_bool("quests.complete", vec![serde_json::json!(id), serde_json::json!(rid)]),
            _ => self.call_bool("quests.complete", vec![serde_json::json!(id)]),
        }
    }

    pub fn get_accepted_quests_json(&self) -> String {
        self.pretty_json("quests.getAccepted", vec![])
    }

    pub fn load_shop(&self, id: i64) {
        let _ = self.call("shops.load", vec![serde_json::json!(id)]);
    }

    pub fn load_hair_shop(&self, id: i64) {
        let _ = self.call("shops.loadHairShop", vec![serde_json::json!(id)]);
    }

    pub fn load_armor_customize(&self) {
        let _ = self.call("shops.loadArmorCustomize", vec![]);
    }

    pub fn close_shop(&self) {
        let _ = self.call("shops.close", vec![]);
    }

    // MARK: - Settings

    pub fn set_infinite_range(&self, enabled: bool) {
        let _ = self.call("settings.infiniteRange", vec![JsonValue::Bool(enabled)]);
    }

    pub fn set_provoke_cell(&self, enabled: bool) {
        let _ = self.call("settings.provokeCell", vec![JsonValue::Bool(enabled)]);
    }

    pub fn set_enemy_magnet(&self, enabled: bool) {
        let _ = self.call("settings.enemyMagnet", vec![JsonValue::Bool(enabled)]);
    }

    pub fn set_other_players_visible(&self, visible: bool) {
        let _ = self.call("settings.setOtherPlayersVisible", vec![JsonValue::Bool(visible)]);
    }

    pub fn set_skip_cutscenes(&self, enabled: bool) {
        let _ = self.call("settings.skipCutscenes", vec![JsonValue::Bool(enabled)]);
    }

    pub fn set_animations_enabled(&self, enabled: bool) {
        let _ = self.call("settings.setAnimationsEnabled", vec![JsonValue::Bool(enabled)]);
    }

    pub fn set_collisions_enabled(&self, enabled: bool) {
        let _ = self.call("settings.setCollisionsEnabled", vec![JsonValue::Bool(enabled)]);
    }

    pub fn set_death_ads_visible(&self, visible: bool) {
        let _ = self.call("settings.setDeathAdsVisible", vec![JsonValue::Bool(visible)]);
    }

    pub fn set_lag_killer_enabled(&self, enabled: bool) {
        let _ = self.call("settings.setLagKillerEnabled", vec![JsonValue::Bool(enabled)]);
    }

    pub fn set_walk_speed(&self, speed: i64) {
        let _ = self.call("settings.setWalkSpeed", vec![serde_json::json!(speed)]);
    }

    pub fn set_frame_rate(&self, fps: i64) {
        let _ = self.call("settings.setFrameRate", vec![serde_json::json!(fps)]);
    }

    pub fn set_custom_name(&self, name: &str) {
        let _ = self.call("settings.setCustomName", vec![JsonValue::String(name.to_string())]);
    }

    pub fn reset_custom_name(&self) {
        let _ = self.call("settings.resetCustomName", vec![]);
    }

    pub fn set_custom_guild(&self, guild: &str) {
        let _ = self.call("settings.setCustomGuild", vec![JsonValue::String(guild.to_string())]);
    }

    pub fn reset_custom_guild(&self) {
        let _ = self.call("settings.resetCustomGuild", vec![]);
    }

    // MARK: - Packets

    pub fn send_client_packet(&self, packet: &str, encoding: &str) -> bool {
        let trimmed = packet.trim();
        let resolved = if encoding == "string" {
            "str"
        } else if encoding == "str" && trimmed.starts_with('{') {
            "json"
        } else if encoding == "str" && trimmed.starts_with('<') {
            "xml"
        } else {
            encoding
        };
        self.call_bool(
            "flash.sendClientPacket",
            vec![JsonValue::String(trimmed.to_string()), JsonValue::String(resolved.to_string())],
        )
    }

    pub fn send_server_packet(&self, packet: &str, encoding: &str) -> JsonValue {
        let trimmed = packet.trim();
        let fn_name = if encoding == "json" || trimmed.starts_with('{') {
            "sfc.sendJson"
        } else {
            "sfc.sendString"
        };
        self.call(
            "flash.callGameFunction",
            vec![JsonValue::String(fn_name.to_string()), JsonValue::String(trimmed.to_string())],
        )
    }
}

pub fn external_value_to_json(val: &ExternalValue) -> JsonValue {
    match val {
        ExternalValue::Null | ExternalValue::Undefined => JsonValue::Null,
        ExternalValue::Bool(b) => JsonValue::Bool(*b),
        ExternalValue::Number(n) => {
            if n.fract() == 0.0 && *n >= i64::MIN as f64 && *n <= i64::MAX as f64 {
                JsonValue::Number((*n as i64).into())
            } else {
                serde_json::Number::from_f64(*n)
                    .map(JsonValue::Number)
                    .unwrap_or(JsonValue::Null)
            }
        }
        ExternalValue::String(s) => JsonValue::String(s.clone()),
        ExternalValue::List(items) => {
            JsonValue::Array(items.iter().map(external_value_to_json).collect())
        }
        ExternalValue::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, v) in map {
                out.insert(k.clone(), external_value_to_json(v));
            }
            JsonValue::Object(out)
        }
    }
}

pub fn json_to_external_value(val: &JsonValue) -> ExternalValue {
    match val {
        JsonValue::Null => ExternalValue::Null,
        JsonValue::Bool(b) => ExternalValue::Bool(*b),
        JsonValue::Number(n) => ExternalValue::Number(n.as_f64().unwrap_or(0.0)),
        JsonValue::String(s) => ExternalValue::String(s.clone()),
        JsonValue::Array(arr) => {
            ExternalValue::List(arr.iter().map(json_to_external_value).collect())
        }
        JsonValue::Object(map) => {
            let mut out = BTreeMap::new();
            for (k, v) in map {
                out.insert(k.clone(), json_to_external_value(v));
            }
            ExternalValue::Object(out)
        }
    }
}

