use super::bridge::LucentBridge;
use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn now_timestamp() -> String {
    Local::now().format("%H:%M:%S%.3f").to_string()
}

// MARK: - Environment Manager (Drops, Quests, Boosts)

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisteredQuest {
    pub quest_id: i64,
    pub reward_item_id: Option<i64>,
}

#[derive(Default)]
pub struct EnvironmentManager {
    pub drops_enabled: bool,
    pub reject_unregistered_drops: bool,
    pub whitelist_items: Vec<String>,
    pub pending_drops: HashMap<i64, String>,

    pub quests_enabled: bool,
    pub registered_quests: Vec<RegisteredQuest>,

    pub boosts_enabled: bool,
    pub registered_boosts: Vec<String>,
}

impl EnvironmentManager {
    pub fn add_drop_item(&mut self, name: &str) {
        let trimmed = name.trim();
        if trimmed.is_empty()
            || self
                .whitelist_items
                .iter()
                .any(|x| x.eq_ignore_ascii_case(trimmed))
        {
            return;
        }
        self.whitelist_items.push(trimmed.to_string());
    }

    pub fn add_quest(&mut self, quest_id: i64, reward_item_id: Option<i64>) {
        if quest_id <= 0
            || self
                .registered_quests
                .iter()
                .any(|q| q.quest_id == quest_id)
        {
            return;
        }
        self.registered_quests.push(RegisteredQuest {
            quest_id,
            reward_item_id,
        });
    }

    pub fn add_boost(&mut self, name: &str) {
        let trimmed = name.trim();
        if trimmed.is_empty()
            || self
                .registered_boosts
                .iter()
                .any(|x| x.eq_ignore_ascii_case(trimmed))
        {
            return;
        }
        self.registered_boosts.push(trimmed.to_string());
    }

    pub fn handle_extension_response(&mut self, payload: &str, bridge: &LucentBridge) {
        let Ok(json) = serde_json::from_str::<JsonValue>(payload) else {
            return;
        };
        let body = json.get("dataObj").unwrap_or(&json);
        let Some(cmd) = body.get("cmd").and_then(|v| v.as_str()) else {
            return;
        };
        if cmd != "dropItem" {
            return;
        }
        let Some(items) = body.get("items").and_then(|v| v.as_object()) else {
            return;
        };
        for (key, info) in items {
            let item_id = info
                .get("ItemID")
                .and_then(|v| {
                    v.as_i64()
                        .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
                })
                .or_else(|| key.parse::<i64>().ok());
            let name = info
                .get("sName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if let Some(id) = item_id
                && !name.is_empty()
            {
                self.pending_drops.insert(id, name.to_string());
            }
        }
        if self.drops_enabled {
            self.process_pending_drops(bridge);
        }
    }

    pub fn find_pending_drop_id(&self, query: &str) -> Option<i64> {
        let trimmed = query.trim();
        if let Ok(id) = trimmed.parse::<i64>()
            && self.pending_drops.contains_key(&id)
        {
            return Some(id);
        }
        self.pending_drops
            .iter()
            .find(|(_, name)| name.eq_ignore_ascii_case(trimmed))
            .map(|(id, _)| *id)
    }

    pub fn accept_drop_by_name_or_id(&mut self, query: &str, bridge: &LucentBridge) -> bool {
        let trimmed = query.trim();
        let id = if let Ok(parsed) = trimmed.parse::<i64>() {
            Some(parsed)
        } else {
            self.find_pending_drop_id(trimmed)
        };
        let Some(id) = id else { return false };
        let ok = bridge.accept_drop_id(id);
        if ok {
            self.pending_drops.remove(&id);
        }
        ok
    }

    pub fn reject_drop_by_name_or_id(&mut self, query: &str, bridge: &LucentBridge) -> bool {
        let trimmed = query.trim();
        let id = if let Ok(parsed) = trimmed.parse::<i64>() {
            Some(parsed)
        } else {
            self.find_pending_drop_id(trimmed)
        };
        let Some(id) = id else { return false };
        let ok = bridge.reject_drop_id(id);
        if ok {
            self.pending_drops.remove(&id);
        }
        ok
    }

    pub fn process_pending_drops(&mut self, bridge: &LucentBridge) {
        if !bridge.is_player_loaded() {
            return;
        }
        let ids: Vec<(i64, String)> = self
            .pending_drops
            .iter()
            .map(|(k, v)| (*k, v.clone()))
            .collect();
        for (id, name) in ids {
            let is_whitelisted = self
                .whitelist_items
                .iter()
                .any(|w| w.eq_ignore_ascii_case(&name));
            if is_whitelisted {
                if bridge.accept_drop_id(id) {
                    self.pending_drops.remove(&id);
                }
            } else if self.reject_unregistered_drops && bridge.reject_drop_id(id) {
                self.pending_drops.remove(&id);
            }
        }
    }

    pub fn tick(&mut self, bridge: &LucentBridge) {
        if !bridge.is_player_loaded() {
            return;
        }
        if self.drops_enabled {
            self.process_pending_drops(bridge);
        }
        if self.quests_enabled {
            for q in &self.registered_quests {
                if !bridge.call_bool("quests.isInProgress", vec![serde_json::json!(q.quest_id)]) {
                    let _ = bridge.accept_quest(q.quest_id);
                } else if bridge.can_complete_quest(q.quest_id) {
                    let _ = bridge.complete_quest(q.quest_id, q.reward_item_id);
                }
            }
        }
        if self.boosts_enabled {
            for boost in &self.registered_boosts {
                let lower = boost.to_ascii_lowercase();
                let type_key = if lower.contains("gold") {
                    "gold"
                } else if lower.contains("class") {
                    "cp"
                } else if lower.contains("rep") {
                    "rep"
                } else {
                    "xp"
                };
                if !bridge.has_active_boost(type_key) {
                    let _ = bridge.use_inventory_item(boost);
                }
            }
        }
    }
}

// MARK: - Combat Engine

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkillConditionMetric {
    PlayerHpBelow,
    PlayerHpAbove,
    PlayerMpBelow,
    PlayerMpAbove,
    Always,
}

impl SkillConditionMetric {
    pub const ALL: [Self; 5] = [
        Self::PlayerHpBelow,
        Self::PlayerHpAbove,
        Self::PlayerMpBelow,
        Self::PlayerMpAbove,
        Self::Always,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::PlayerHpBelow => "HP % <=",
            Self::PlayerHpAbove => "HP % >=",
            Self::PlayerMpBelow => "MP % <=",
            Self::PlayerMpAbove => "MP % >=",
            Self::Always => "Always (Priority)",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillRule {
    pub slot: i64,
    pub metric: SkillConditionMetric,
    pub threshold: i64,
    pub enabled: bool,
}

impl SkillRule {
    pub fn matches(&self, hp: i64, max_hp: i64, mp: i64, max_mp: i64) -> bool {
        if !self.enabled {
            return false;
        }
        let safe_max_hp = max_hp.max(1);
        let safe_max_mp = max_mp.max(1);
        let hp_pct = (hp * 100) / safe_max_hp;
        let mp_pct = (mp * 100) / safe_max_mp;

        match self.metric {
            SkillConditionMetric::PlayerHpBelow => {
                if self.threshold == 0 {
                    hp == 0
                } else {
                    hp_pct <= self.threshold
                }
            }
            SkillConditionMetric::PlayerHpAbove => hp_pct >= self.threshold,
            SkillConditionMetric::PlayerMpBelow => {
                if self.threshold == 0 {
                    mp == 0
                } else {
                    mp_pct <= self.threshold
                }
            }
            SkillConditionMetric::PlayerMpAbove => mp_pct >= self.threshold,
            SkillConditionMetric::Always => true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CombatProfile {
    pub name: String,
    pub skills: Vec<i64>,
    pub skill_delay_ms: u64,
    pub target_query: String,
    pub anti_counter: bool,
    pub skill_rules: Vec<SkillRule>,
}

impl CombatProfile {
    pub fn defaults() -> Vec<Self> {
        vec![
            Self {
                name: "Balanced Rotation (1-4)".to_string(),
                skills: vec![1, 2, 3, 4],
                skill_delay_ms: 350,
                target_query: "*".to_string(),
                anti_counter: true,
                skill_rules: vec![SkillRule {
                    slot: 3,
                    metric: SkillConditionMetric::PlayerHpBelow,
                    threshold: 45,
                    enabled: true,
                }],
            },
            Self {
                name: "Full Spam (1-5)".to_string(),
                skills: vec![1, 2, 3, 4, 5],
                skill_delay_ms: 250,
                target_query: "*".to_string(),
                anti_counter: false,
                skill_rules: vec![SkillRule {
                    slot: 3,
                    metric: SkillConditionMetric::PlayerHpBelow,
                    threshold: 30,
                    enabled: true,
                }],
            },
        ]
    }
}

pub struct CombatEngine {
    pub profiles: Vec<CombatProfile>,
    pub selected_index: usize,
    pub is_auto_attacking: bool,
    pub status_text: String,
    skill_cursor: usize,
    last_tick: Instant,
}

impl Default for CombatEngine {
    fn default() -> Self {
        let profiles = Self::load_profiles().unwrap_or_else(CombatProfile::defaults);
        let profiles = if profiles.is_empty() {
            CombatProfile::defaults()
        } else {
            profiles
        };
        Self {
            profiles,
            selected_index: 0,
            is_auto_attacking: false,
            status_text: "Idle".to_string(),
            skill_cursor: 0,
            last_tick: Instant::now(),
        }
    }
}

impl CombatEngine {
    fn config_path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("lucent").join("combat_profiles.json"))
    }

    pub fn save_profiles(&self) {
        let Some(path) = Self::config_path() else { return };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(&self.profiles) {
            let _ = std::fs::write(path, json);
        }
    }

    fn load_profiles() -> Option<Vec<CombatProfile>> {
        let path = Self::config_path()?;
        let data = std::fs::read_to_string(path).ok()?;
        serde_json::from_str(&data).ok()
    }

    pub fn active_profile(&self) -> &CombatProfile {
        self.profiles
            .get(self.selected_index)
            .unwrap_or(&self.profiles[0])
    }

    pub fn create_profile(&mut self) {
        self.profiles.push(CombatProfile {
            name: "Custom Profile".to_string(),
            skills: vec![1, 2, 3, 4],
            skill_delay_ms: 350,
            target_query: "*".to_string(),
            anti_counter: true,
            skill_rules: vec![SkillRule {
                slot: 3,
                metric: SkillConditionMetric::PlayerHpBelow,
                threshold: 45,
                enabled: true,
            }],
        });
        self.selected_index = self.profiles.len().saturating_sub(1);
        self.save_profiles();
    }

    pub fn delete_selected_profile(&mut self) {
        if self.profiles.len() <= 1 || self.selected_index >= self.profiles.len() {
            return;
        }
        self.profiles.remove(self.selected_index);
        if self.selected_index >= self.profiles.len() {
            self.selected_index = self.profiles.len().saturating_sub(1);
        }
        self.save_profiles();
    }

    pub fn toggle(&mut self, bridge: &LucentBridge) {
        if self.is_auto_attacking {
            self.stop(bridge);
        } else {
            self.start();
        }
    }

    pub fn start(&mut self) {
        if self.is_auto_attacking {
            return;
        }
        self.is_auto_attacking = true;
        self.skill_cursor = 0;
        self.status_text = format!("Running ({})", self.active_profile().name);
        self.last_tick = Instant::now() - Duration::from_secs(1);
    }

    pub fn stop(&mut self, bridge: &LucentBridge) {
        self.is_auto_attacking = false;
        self.status_text = "Idle".to_string();
        bridge.cancel_auto_attack();
    }

    pub fn tick(&mut self, bridge: &LucentBridge) {
        if !self.is_auto_attacking {
            return;
        }
        let delay = Duration::from_millis(self.active_profile().skill_delay_ms.max(150));
        if self.last_tick.elapsed() < delay {
            return;
        }
        self.last_tick = Instant::now();

        if !bridge.is_player_loaded() {
            return;
        }

        let profile = self.active_profile().clone();
        if !bridge.has_target() {
            let target = if profile.target_query.trim().is_empty() {
                "*"
            } else {
                profile.target_query.trim()
            };
            if !bridge.attack_monster(target) {
                self.status_text = format!("Waiting for {target}...");
                return;
            }
            self.status_text = format!("Targeting {target}");
        }

        let hp = bridge.get_player_hp();
        let max_hp = bridge.get_player_max_hp().max(1);
        let mp = bridge.get_player_mp();
        let max_mp = bridge.get_player_max_mp().max(1);

        for rule in &profile.skill_rules {
            if rule.matches(hp, max_hp, mp, max_mp)
                && bridge.get_skill_cooldown_remaining(rule.slot) == 0
            {
                let _ = bridge.use_skill(rule.slot, None, false);
                self.status_text = format!(
                    "Rule: skill {} ({} {}%)",
                    rule.slot,
                    rule.metric.label(),
                    rule.threshold
                );
                return;
            }
        }

        if profile.skills.is_empty() {
            return;
        }
        for offset in 0..profile.skills.len() {
            let idx = (self.skill_cursor + offset) % profile.skills.len();
            let slot = profile.skills[idx];
            if bridge.get_skill_cooldown_remaining(slot) == 0 {
                let _ = bridge.use_skill(slot, None, false);
                self.skill_cursor = (idx + 1) % profile.skills.len();
                self.status_text = format!("Used skill {slot}");
                return;
            }
        }
    }
}

// MARK: - Packet Manager

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PacketDirection {
    Client,
    Server,
}

impl PacketDirection {
    pub fn label(self) -> &'static str {
        match self {
            Self::Client => "C -> S",
            Self::Server => "S -> C",
        }
    }
}

#[derive(Clone)]
pub struct PacketLogEntry {
    pub timestamp: String,
    pub direction: PacketDirection,
    pub payload: String,
}

pub struct PacketManager {
    pub entries: Vec<PacketLogEntry>,
    pub is_paused: bool,
    pub filter_text: String,
    pub spam_packet: String,
    pub spam_to_server: bool,
    pub spam_interval_ms: u64,
    pub is_spamming: bool,
    last_spam: Instant,
}

impl Default for PacketManager {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            is_paused: false,
            filter_text: String::new(),
            spam_packet: String::new(),
            spam_to_server: true,
            spam_interval_ms: 1000,
            is_spamming: false,
            last_spam: Instant::now(),
        }
    }
}

impl PacketManager {
    pub fn record(&mut self, direction: PacketDirection, payload: &str) {
        if self.is_paused {
            return;
        }
        self.entries.push(PacketLogEntry {
            timestamp: now_timestamp(),
            direction,
            payload: payload.to_string(),
        });
        if self.entries.len() > 500 {
            let excess = self.entries.len() - 500;
            self.entries.drain(0..excess);
        }
    }

    pub fn send_once(&self, packet: &str, to_server: bool, bridge: &LucentBridge) {
        let trimmed = packet.trim();
        if trimmed.is_empty() {
            return;
        }
        if to_server {
            let _ = bridge.send_server_packet(trimmed, "string");
        } else {
            let _ = bridge.send_client_packet(trimmed, "str");
        }
    }

    pub fn tick(&mut self, bridge: &LucentBridge) {
        if !self.is_spamming {
            return;
        }
        let interval = Duration::from_millis(self.spam_interval_ms.max(100));
        if self.last_spam.elapsed() >= interval {
            self.last_spam = Instant::now();
            self.send_once(&self.spam_packet, self.spam_to_server, bridge);
        }
    }
}

// MARK: - Follower & Auto-Relogin

pub struct FollowerManager {
    pub target_player: String,
    pub is_following: bool,
    last_tick: Instant,
}

impl Default for FollowerManager {
    fn default() -> Self {
        Self {
            target_player: String::new(),
            is_following: false,
            last_tick: Instant::now(),
        }
    }
}

impl FollowerManager {
    pub fn tick(&mut self, bridge: &LucentBridge) {
        if !self.is_following || self.target_player.trim().is_empty() {
            return;
        }
        if self.last_tick.elapsed() >= Duration::from_secs(2) {
            self.last_tick = Instant::now();
            if bridge.is_player_loaded() {
                bridge.go_to_player(self.target_player.trim());
            }
        }
    }
}

pub struct AutoReloginManager {
    pub is_enabled: bool,
    pub username: String,
    pub password: String,
    pub server_name: String,
    pub delay_seconds: u64,
    pub servers: Vec<String>,
    pub status_text: String,
    pending_at: Option<Instant>,
}

impl Default for AutoReloginManager {
    fn default() -> Self {
        Self {
            is_enabled: false,
            username: String::new(),
            password: String::new(),
            server_name: "Artix".to_string(),
            delay_seconds: 5,
            servers: Vec::new(),
            status_text: "Idle".to_string(),
            pending_at: None,
        }
    }
}

impl AutoReloginManager {
    pub fn refresh_servers(&mut self, bridge: &LucentBridge) {
        self.servers = bridge
            .get_servers()
            .into_iter()
            .filter_map(|v| {
                v.get("sName")
                    .or_else(|| v.get("name"))
                    .and_then(|s| s.as_str())
                    .map(ToString::to_string)
            })
            .collect();
        if !self.servers.is_empty() && !self.servers.contains(&self.server_name) {
            self.server_name = self.servers[0].clone();
        }
    }

    pub fn handle_connection_event(&mut self, status: &str) {
        if status.eq_ignore_ascii_case("OnConnection") {
            self.pending_at = None;
            self.status_text = "Connected".to_string();
        } else if (status.eq_ignore_ascii_case("OnConnectionLost")
            || status.eq_ignore_ascii_case("OnConnectionFailed"))
            && self.is_enabled
            && !self.username.trim().is_empty()
            && !self.password.is_empty()
        {
            let delay = Duration::from_secs(self.delay_seconds.max(1));
            self.pending_at = Some(Instant::now() + delay);
            self.status_text = format!("Reconnecting in {}s...", delay.as_secs());
        }
    }

    pub fn cancel_pending(&mut self) {
        self.pending_at = None;
        self.status_text = "Idle".to_string();
    }

    pub fn tick(&mut self, bridge: &LucentBridge) {
        let Some(target) = self.pending_at else { return };
        if Instant::now() < target {
            return;
        }
        self.pending_at = None;
        if !self.is_enabled {
            return;
        }
        self.status_text = "Logging in...".to_string();
        if !bridge.is_logged_in() {
            let _ = bridge.login(self.username.trim(), &self.password);
        }
        let _ = bridge.connect_to(&self.server_name);
        self.status_text = format!("Connecting to {}...", self.server_name);
    }
}

// MARK: - HTTP Debugger

#[derive(Clone, Debug)]
pub enum HttpEvent {
    Start {
        id: u64,
        method: String,
        url: String,
        req_headers: BTreeMap<String, String>,
        req_body: Option<String>,
        req_mime: Option<String>,
    },
    Response {
        id: u64,
        url: String,
        status: i32,
        bytes: u64,
        duration_ms: u64,
        redirected: bool,
    },
    Body {
        id: u64,
        bytes: u64,
        res_body: String,
    },
    Error {
        id: u64,
        url: String,
        duration_ms: u64,
        error: String,
    },
}

#[derive(Clone)]
pub struct HttpLogEntry {
    pub id: u64,
    pub timestamp: String,
    pub method: String,
    pub url: String,
    pub status_code: i32,
    pub bytes: u64,
    pub duration_ms: u64,
    pub redirected: bool,
    pub req_headers: BTreeMap<String, String>,
    pub req_body: Option<String>,
    pub req_mime: Option<String>,
    pub res_body: Option<String>,
    pub error: Option<String>,
}

impl HttpLogEntry {
    pub fn status_display(&self) -> String {
        if self.status_code < 0 {
            "...".to_string()
        } else if self.status_code == 0 {
            "ERR".to_string()
        } else {
            self.status_code.to_string()
        }
    }

    pub fn size_display(&self) -> String {
        if self.bytes == 0 {
            "-".to_string()
        } else if self.bytes < 1024 {
            format!("{} B", self.bytes)
        } else {
            format!("{:.1} KB", self.bytes as f64 / 1024.0)
        }
    }

    pub fn curl_command(&self) -> String {
        let mut parts = vec![format!("curl -X {} '{}'", self.method, self.url)];
        for (k, v) in &self.req_headers {
            parts.push(format!("-H '{k}: {v}'"));
        }
        if let Some(ref mime) = self.req_mime
            && !mime.is_empty()
        {
            parts.push(format!("-H 'Content-Type: {mime}'"));
        }
        if let Some(ref body) = self.req_body
            && !body.is_empty()
            && !body.starts_with('<')
        {
            let escaped = body.replace('\'', "'\\''");
            parts.push(format!("--data-raw '{escaped}'"));
        }
        parts.join(" \\\n  ")
    }
}

pub struct HttpLoggerManager {
    pub entries: Vec<HttpLogEntry>,
    pub is_paused: bool,
    pub filter_text: String,
    pub errors_only: bool,
    pub show_pending: bool,
    pub selected_id: Option<u64>,
    pub inspector_tab: usize,
}

impl Default for HttpLoggerManager {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            is_paused: false,
            filter_text: String::new(),
            errors_only: false,
            show_pending: true,
            selected_id: None,
            inspector_tab: 0,
        }
    }
}

impl HttpLoggerManager {
    pub fn record(&mut self, event: HttpEvent) {
        match event {
            HttpEvent::Start {
                id,
                method,
                url,
                req_headers,
                req_body,
                req_mime,
            } => {
                if self.is_paused {
                    return;
                }
                self.entries.push(HttpLogEntry {
                    id,
                    timestamp: now_timestamp(),
                    method,
                    url,
                    status_code: -1,
                    bytes: 0,
                    duration_ms: 0,
                    redirected: false,
                    req_headers,
                    req_body,
                    req_mime,
                    res_body: None,
                    error: None,
                });
                if self.entries.len() > 1000 {
                    let excess = self.entries.len() - 1000;
                    self.entries.drain(0..excess);
                }
            }
            HttpEvent::Response {
                id,
                url,
                status,
                bytes,
                duration_ms,
                redirected,
            } => {
                if let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) {
                    if !url.is_empty() {
                        entry.url = url;
                    }
                    entry.status_code = status;
                    if bytes > 0 {
                        entry.bytes = bytes;
                    }
                    entry.duration_ms = duration_ms;
                    entry.redirected = redirected;
                }
            }
            HttpEvent::Body {
                id,
                bytes,
                res_body,
            } => {
                if let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) {
                    if bytes > 0 {
                        entry.bytes = bytes;
                    }
                    entry.res_body = Some(res_body);
                }
            }
            HttpEvent::Error {
                id,
                url,
                duration_ms,
                error,
            } => {
                if let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) {
                    if !url.is_empty() {
                        entry.url = url;
                    }
                    entry.status_code = 0;
                    entry.duration_ms = duration_ms;
                    entry.error = Some(error);
                }
            }
        }
    }
}

// MARK: - Shared LucentState

#[derive(Default)]
pub struct PanelVisibility {
    pub environment: bool,
    pub combat: bool,
    pub packets: bool,
    pub loader_grabber: bool,
    pub travel: bool,
    pub script_runner: bool,
    pub http_debugger: bool,
}

pub struct LucentOptions {
    pub infinite_range: bool,
    pub provoke_cell: bool,
    pub enemy_magnet: bool,
    pub hide_players: bool,
    pub skip_cutscenes: bool,
    pub animations_enabled: bool,
    pub collisions_enabled: bool,
    pub death_ads_visible: bool,
    pub lag_killer: bool,
    pub walk_speed_input: String,
    pub fps_input: String,
    pub custom_name_input: String,
    pub custom_guild_input: String,
}

impl Default for LucentOptions {
    fn default() -> Self {
        Self {
            infinite_range: false,
            provoke_cell: false,
            enemy_magnet: false,
            hide_players: false,
            skip_cutscenes: false,
            animations_enabled: true,
            collisions_enabled: true,
            death_ads_visible: true,
            lag_killer: false,
            walk_speed_input: "8".to_string(),
            fps_input: "24".to_string(),
            custom_name_input: String::new(),
            custom_guild_input: String::new(),
        }
    }
}

pub struct LucentState {
    pub bridge: LucentBridge,
    pub is_game_loaded: bool,
    pub connection_status: String,
    pub env: EnvironmentManager,
    pub combat: CombatEngine,
    pub packets: PacketManager,
    pub follower: FollowerManager,
    pub relogin: AutoReloginManager,
    pub http_logger: HttpLoggerManager,
    pub panels: PanelVisibility,
    pub options: LucentOptions,
    pub lua: Arc<Mutex<super::lua_sdk::LuaRunner>>,

    // UI temporary inputs
    pub env_tab: usize,
    pub new_drop_item: String,
    pub new_quest_id: String,
    pub new_reward_id: String,
    pub new_boost_name: String,
    pub loader_shop_id: String,
    pub loader_hair_id: String,
    pub loader_quest_id: String,
    pub loader_map_swf: String,
    pub grabber_output: String,
    pub travel_map: String,
    pub travel_cell: String,
    pub travel_pad: String,
    pub travel_cells: Vec<String>,
    pub travel_pads: Vec<String>,

    last_env_tick: Instant,
}

impl LucentState {
    pub fn new() -> Self {
        Self {
            bridge: LucentBridge::default(),
            is_game_loaded: false,
            connection_status: "Disconnected".to_string(),
            env: EnvironmentManager::default(),
            combat: CombatEngine::default(),
            packets: PacketManager::default(),
            follower: FollowerManager::default(),
            relogin: AutoReloginManager::default(),
            http_logger: HttpLoggerManager::default(),
            panels: PanelVisibility::default(),
            options: LucentOptions::default(),
            lua: Arc::new(Mutex::new(super::lua_sdk::LuaRunner::new())),
            env_tab: 0,
            new_drop_item: String::new(),
            new_quest_id: String::new(),
            new_reward_id: String::new(),
            new_boost_name: String::new(),
            loader_shop_id: String::new(),
            loader_hair_id: String::new(),
            loader_quest_id: String::new(),
            loader_map_swf: String::new(),
            grabber_output: String::new(),
            travel_map: String::new(),
            travel_cell: "Enter".to_string(),
            travel_pad: "Spawn".to_string(),
            travel_cells: Vec::new(),
            travel_pads: Vec::new(),
            last_env_tick: Instant::now(),
        }
    }

    pub fn handle_external_call(&mut self, name: &str, args: &[JsonValue]) {
        match name {
            "onLoaded" | "loaded" => {
                self.is_game_loaded = true;
            }
            "onConnection" => {
                let status = args
                    .first()
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                self.connection_status = status.clone();
                self.relogin.handle_connection_event(&status);
            }
            "packetFromClient" => {
                if let Some(pkt) = args.first().and_then(|v| v.as_str()) {
                    self.packets.record(PacketDirection::Client, pkt);
                }
            }
            "packetFromServer" => {
                if let Some(pkt) = args.first().and_then(|v| v.as_str()) {
                    self.packets.record(PacketDirection::Server, pkt);
                }
            }
            "onExtensionResponse" => {
                if let Some(payload) = args.first().and_then(|v| v.as_str()) {
                    self.env.handle_extension_response(payload, &self.bridge);
                }
            }
            _ => {}
        }
    }

    pub fn tick_engines(&mut self) {
        self.combat.tick(&self.bridge);
        self.packets.tick(&self.bridge);
        self.follower.tick(&self.bridge);
        self.relogin.tick(&self.bridge);

        if self.last_env_tick.elapsed() >= Duration::from_millis(750) {
            self.last_env_tick = Instant::now();
            self.env.tick(&self.bridge);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_skill_rule_mp_zero_and_thresholds() {
        let mp_zero = SkillRule {
            slot: 5,
            metric: SkillConditionMetric::PlayerMpBelow,
            threshold: 0,
            enabled: true,
        };
        assert!(mp_zero.matches(100, 100, 0, 100));
        assert!(!mp_zero.matches(100, 100, 1, 100));

        let hp_low = SkillRule {
            slot: 3,
            metric: SkillConditionMetric::PlayerHpBelow,
            threshold: 45,
            enabled: true,
        };
        assert!(hp_low.matches(45, 100, 50, 100));
        assert!(!hp_low.matches(46, 100, 50, 100));
    }

    #[test]
    fn test_drop_item_data_obj_parsing() {
        let mut env = EnvironmentManager::default();
        let bridge = LucentBridge::default();
        let payload = r#"{"type":"json","dataObj":{"cmd":"dropItem","items":{"70":{"ItemID":70,"sName":"Banana"}}}}"#;
        env.handle_extension_response(payload, &bridge);
        assert_eq!(env.find_pending_drop_id("banana"), Some(70));
    }

    #[test]
    fn test_http_logger_correlates_phases() {
        let mut logger = HttpLoggerManager::default();
        logger.record(HttpEvent::Start {
            id: 1,
            method: "GET".to_string(),
            url: "http://localhost:8080/getversion.asp".to_string(),
            req_headers: BTreeMap::new(),
            req_body: None,
            req_mime: None,
        });
        logger.record(HttpEvent::Response {
            id: 1,
            url: "http://localhost:8080/getversion.asp".to_string(),
            status: 200,
            bytes: 64,
            duration_ms: 12,
            redirected: false,
        });
        logger.record(HttpEvent::Body {
            id: 1,
            bytes: 64,
            res_body: "status=success".to_string(),
        });
        assert_eq!(logger.entries.len(), 1);
        assert_eq!(logger.entries[0].status_code, 200);
        assert_eq!(logger.entries[0].res_body.as_deref(), Some("status=success"));
    }
}
