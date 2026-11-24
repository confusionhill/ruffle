use super::SharedLucentState;
use super::engines::{PacketDirection, SkillConditionMetric, SkillRule};
use egui::{Color32, RichText};

pub fn render_lucent_menu_bar(ui: &mut egui::Ui, shared: &SharedLucentState) {
    let Ok(mut state) = shared.lock() else { return };
    let bridge = state.bridge.clone();

    ui.menu_button("Game Tools", |ui| {
        if ui.button("Open Bank").clicked() {
            if !bridge.is_bank_open() {
                let _ = bridge.open_bank();
            }
            ui.close();
        }
        if ui.button("Reload Map").clicked() {
            bridge.reload_map();
            ui.close();
        }
        if ui.button("Set Spawn Point").clicked() {
            bridge.set_spawn_point();
            ui.close();
        }
    });

    ui.menu_button("Options", |ui| {
        if ui.checkbox(&mut state.options.infinite_range, "Infinite Range").changed() {
            bridge.set_infinite_range(state.options.infinite_range);
        }
        if ui.checkbox(&mut state.options.provoke_cell, "Provoke Cell").changed() {
            bridge.set_provoke_cell(state.options.provoke_cell);
        }
        if ui.checkbox(&mut state.options.enemy_magnet, "Enemy Magnet").changed() {
            bridge.set_enemy_magnet(state.options.enemy_magnet);
        }
        if ui.checkbox(&mut state.options.hide_players, "Hide Other Players").changed() {
            bridge.set_other_players_visible(!state.options.hide_players);
        }
        if ui.checkbox(&mut state.options.skip_cutscenes, "Skip Cutscenes").changed() {
            bridge.set_skip_cutscenes(state.options.skip_cutscenes);
        }
        let mut disable_anim = !state.options.animations_enabled;
        if ui.checkbox(&mut disable_anim, "Disable Animations").changed() {
            state.options.animations_enabled = !disable_anim;
            bridge.set_animations_enabled(state.options.animations_enabled);
        }
        let mut disable_col = !state.options.collisions_enabled;
        if ui.checkbox(&mut disable_col, "Disable Collisions").changed() {
            state.options.collisions_enabled = !disable_col;
            bridge.set_collisions_enabled(state.options.collisions_enabled);
        }
        let mut disable_ads = !state.options.death_ads_visible;
        if ui.checkbox(&mut disable_ads, "Disable Death Ads").changed() {
            state.options.death_ads_visible = !disable_ads;
            bridge.set_death_ads_visible(state.options.death_ads_visible);
        }
        if ui.checkbox(&mut state.options.lag_killer, "Lag Killer").changed() {
            bridge.set_lag_killer_enabled(state.options.lag_killer);
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Walk Speed:");
            ui.add(egui::TextEdit::singleline(&mut state.options.walk_speed_input).desired_width(45.0));
            if ui.button("Set").clicked()
                && let Ok(s) = state.options.walk_speed_input.trim().parse::<i64>()
            {
                bridge.set_walk_speed(s);
            }
        });
        ui.horizontal(|ui| {
            ui.label("FPS:");
            ui.add(egui::TextEdit::singleline(&mut state.options.fps_input).desired_width(45.0));
            if ui.button("Set").clicked()
                && let Ok(fps) = state.options.fps_input.trim().parse::<i64>()
            {
                bridge.set_frame_rate(fps);
            }
        });
        ui.horizontal(|ui| {
            ui.label("Custom Name:");
            ui.add(egui::TextEdit::singleline(&mut state.options.custom_name_input).desired_width(90.0));
            if ui.button("Set").clicked() {
                let n = state.options.custom_name_input.trim().to_string();
                if n.is_empty() {
                    bridge.reset_custom_name();
                } else {
                    bridge.set_custom_name(&n);
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("Custom Guild:");
            ui.add(egui::TextEdit::singleline(&mut state.options.custom_guild_input).desired_width(90.0));
            if ui.button("Set").clicked() {
                let g = state.options.custom_guild_input.trim().to_string();
                if g.is_empty() {
                    bridge.reset_custom_guild();
                } else {
                    bridge.set_custom_guild(&g);
                }
            }
        });
    });

    ui.menu_button("Combat", |ui| {
        let label = if state.combat.is_auto_attacking {
            "Stop Auto-Attack"
        } else {
            "Start Auto-Attack"
        };
        if ui.button(label).clicked() {
            state.combat.toggle(&bridge);
            ui.close();
        }
        if ui.button("Combat Profiles...").clicked() {
            state.panels.combat = true;
            ui.close();
        }
    });

    ui.menu_button("Panels", |ui| {
        ui.checkbox(&mut state.panels.environment, "Environment (Drops, Quests, Boosts)");
        ui.checkbox(&mut state.panels.combat, "Combat Profiles & Auto-Attack");
        ui.checkbox(&mut state.panels.packets, "Packets (Logger & Spammer)");
        ui.checkbox(&mut state.panels.loader_grabber, "Loader / Grabber");
        ui.checkbox(&mut state.panels.travel, "Travel, Follower & Auto-Relogin");
        ui.checkbox(&mut state.panels.script_runner, "Script Runner (Lua 5.4)");
        ui.checkbox(&mut state.panels.http_debugger, "HTTP Debugger");
    });
}

pub fn render_lucent_windows(ctx: &egui::Context, shared: &SharedLucentState) {
    let Ok(mut state) = shared.lock() else { return };
    let bridge = state.bridge.clone();

    render_environment_window(ctx, &mut state);
    render_combat_window(ctx, &mut state, &bridge);
    render_packets_window(ctx, &mut state, &bridge);
    render_loader_grabber_window(ctx, &mut state, &bridge);
    render_travel_window(ctx, &mut state, &bridge);
    render_http_debugger_window(ctx, &mut state);

    let lua_arc = state.lua.clone();
    let mut show_script = state.panels.script_runner;
    drop(state);

    if show_script {
        egui::Window::new("Script Runner — Lua 5.4")
            .open(&mut show_script)
            .default_size([700.0, 480.0])
            .show(ctx, |ui| {
                if let Ok(mut lua) = lua_arc.lock() {
                    render_script_runner_body(ui, &mut lua);
                }
            });
        if let Ok(mut state) = shared.lock() {
            state.panels.script_runner = show_script;
        }
    }
}

fn render_environment_window(ctx: &egui::Context, state: &mut super::engines::LucentState) {
    let mut open = state.panels.environment;
    if !open {
        return;
    }
    egui::Window::new("Environment — Drops, Quests & Boosts")
        .open(&mut open)
        .default_size([460.0, 360.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut state.env_tab, 0, "Drops");
                ui.selectable_value(&mut state.env_tab, 1, "Quests");
                ui.selectable_value(&mut state.env_tab, 2, "Boosts");
            });
            ui.separator();

            match state.env_tab {
                0 => {
                    ui.checkbox(&mut state.env.drops_enabled, "Enable Auto-Pickup / Whitelist");
                    ui.checkbox(&mut state.env.reject_unregistered_drops, "Reject Unregistered Drops");
                    ui.horizontal(|ui| {
                        ui.text_edit_singleline(&mut state.new_drop_item);
                        if ui.button("Add").clicked() {
                            let item = state.new_drop_item.clone();
                            state.env.add_drop_item(&item);
                            state.new_drop_item.clear();
                        }
                    });
                    let mut remove_idx = None;
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for (i, item) in state.env.whitelist_items.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(item);
                                if ui.small_button("x").clicked() {
                                    remove_idx = Some(i);
                                }
                            });
                        }
                    });
                    if let Some(i) = remove_idx {
                        state.env.whitelist_items.remove(i);
                    }
                }
                1 => {
                    ui.checkbox(&mut state.env.quests_enabled, "Enable Auto-Quest Accept / Complete");
                    ui.horizontal(|ui| {
                        ui.label("Quest ID:");
                        ui.add(egui::TextEdit::singleline(&mut state.new_quest_id).desired_width(70.0));
                        ui.label("Reward ID:");
                        ui.add(egui::TextEdit::singleline(&mut state.new_reward_id).desired_width(70.0));
                        if ui.button("Add").clicked()
                            && let Ok(qid) = state.new_quest_id.trim().parse::<i64>()
                        {
                            let rid = state.new_reward_id.trim().parse::<i64>().ok();
                            state.env.add_quest(qid, rid);
                            state.new_quest_id.clear();
                            state.new_reward_id.clear();
                        }
                    });
                    let mut remove_idx = None;
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for (i, q) in state.env.registered_quests.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(format!(
                                    "Quest #{}{}",
                                    q.quest_id,
                                    q.reward_item_id
                                        .map(|r| format!(" (Reward: {r})"))
                                        .unwrap_or_default()
                                ));
                                if ui.small_button("x").clicked() {
                                    remove_idx = Some(i);
                                }
                            });
                        }
                    });
                    if let Some(i) = remove_idx {
                        state.env.registered_quests.remove(i);
                    }
                }
                _ => {
                    ui.checkbox(&mut state.env.boosts_enabled, "Enable Auto-Boost");
                    ui.horizontal(|ui| {
                        ui.text_edit_singleline(&mut state.new_boost_name);
                        if ui.button("Add").clicked() {
                            let b = state.new_boost_name.clone();
                            state.env.add_boost(&b);
                            state.new_boost_name.clear();
                        }
                    });
                    let mut remove_idx = None;
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for (i, b) in state.env.registered_boosts.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(b);
                                if ui.small_button("x").clicked() {
                                    remove_idx = Some(i);
                                }
                            });
                        }
                    });
                    if let Some(i) = remove_idx {
                        state.env.registered_boosts.remove(i);
                    }
                }
            }
        });
    state.panels.environment = open;
}

fn render_combat_window(
    ctx: &egui::Context,
    state: &mut super::engines::LucentState,
    bridge: &super::bridge::LucentBridge,
) {
    let mut open = state.panels.combat;
    if !open {
        return;
    }
    egui::Window::new("Combat Profiles & Auto-Attack")
        .open(&mut open)
        .default_size([640.0, 400.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                let btn = if state.combat.is_auto_attacking {
                    "Stop Auto-Attack"
                } else {
                    "Start Auto-Attack"
                };
                if ui.button(btn).clicked() {
                    state.combat.toggle(bridge);
                }
                ui.label(RichText::new(&state.combat.status_text).weak());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add_enabled(state.combat.profiles.len() > 1, egui::Button::new("Delete")).clicked() {
                        state.combat.delete_selected_profile();
                    }
                    if ui.button("New Profile").clicked() {
                        state.combat.create_profile();
                    }
                });
            });
            ui.separator();

            let mut changed = false;
            ui.columns(2, |cols| {
                cols[0].heading("Profiles");
                egui::ScrollArea::vertical()
                    .id_salt("combat_profiles_list")
                    .show(&mut cols[0], |ui| {
                        for i in 0..state.combat.profiles.len() {
                            let selected = state.combat.selected_index == i;
                            let name = state.combat.profiles[i].name.clone();
                            if ui.selectable_label(selected, name).clicked() {
                                state.combat.selected_index = i;
                            }
                        }
                    });

                let idx = state.combat.selected_index.min(state.combat.profiles.len().saturating_sub(1));
                if let Some(profile) = state.combat.profiles.get_mut(idx) {
                    egui::ScrollArea::vertical()
                        .id_salt("combat_profile_editor")
                        .show(&mut cols[1], |ui| {
                            ui.horizontal(|ui| {
                                ui.label("Name:");
                                changed |= ui.text_edit_singleline(&mut profile.name).changed();
                            });
                            let mut skills_str = profile
                                .skills
                                .iter()
                                .map(ToString::to_string)
                                .collect::<Vec<_>>()
                                .join(", ");
                            ui.horizontal(|ui| {
                                ui.label("Skills (0-5):");
                                if ui.text_edit_singleline(&mut skills_str).changed() {
                                    let parsed: Vec<i64> = skills_str
                                        .split(',')
                                        .filter_map(|s| s.trim().parse::<i64>().ok())
                                        .filter(|s| (0..=5).contains(s))
                                        .collect();
                                    if !parsed.is_empty() {
                                        profile.skills = parsed;
                                        changed = true;
                                    }
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label("Delay (ms):");
                                changed |= ui
                                    .add(egui::DragValue::new(&mut profile.skill_delay_ms).range(150..=5000))
                                    .changed();
                            });
                            ui.horizontal(|ui| {
                                ui.label("Target Query:");
                                changed |= ui.text_edit_singleline(&mut profile.target_query).changed();
                            });
                            changed |= ui
                                .checkbox(&mut profile.anti_counter, "Pause on Boss Counter-Attack")
                                .changed();

                            ui.separator();
                            ui.label(RichText::new("Conditional Skill Rules (Priority)").strong());

                            let mut remove_rule = None;
                            for (r_idx, rule) in profile.skill_rules.iter_mut().enumerate() {
                                ui.horizontal(|ui| {
                                    changed |= ui.checkbox(&mut rule.enabled, "").changed();
                                    egui::ComboBox::from_id_salt(("slot", r_idx))
                                        .selected_text(if rule.slot == 0 {
                                            "Auto (0)".to_string()
                                        } else {
                                            format!("Skill {}", rule.slot)
                                        })
                                        .width(80.0)
                                        .show_ui(ui, |ui| {
                                            for s in 0..=5 {
                                                let lbl = if s == 0 {
                                                    "Auto (0)".to_string()
                                                } else {
                                                    format!("Skill {s}")
                                                };
                                                changed |= ui
                                                    .selectable_value(&mut rule.slot, s, lbl)
                                                    .changed();
                                            }
                                        });
                                    egui::ComboBox::from_id_salt(("metric", r_idx))
                                        .selected_text(rule.metric.label())
                                        .width(110.0)
                                        .show_ui(ui, |ui| {
                                            for m in SkillConditionMetric::ALL {
                                                changed |= ui
                                                    .selectable_value(&mut rule.metric, m, m.label())
                                                    .changed();
                                            }
                                        });
                                    if rule.metric != SkillConditionMetric::Always {
                                        changed |= ui
                                            .add(egui::DragValue::new(&mut rule.threshold).range(0..=100))
                                            .changed();
                                        ui.label("%");
                                    }
                                    if ui.small_button("-").clicked() {
                                        remove_rule = Some(r_idx);
                                    }
                                });
                            }
                            if let Some(r_idx) = remove_rule {
                                profile.skill_rules.remove(r_idx);
                                changed = true;
                            }
                            if ui.button("+ Add Rule (e.g. MP % <= 0)").clicked() {
                                profile.skill_rules.push(SkillRule {
                                    slot: 5,
                                    metric: SkillConditionMetric::PlayerMpBelow,
                                    threshold: 0,
                                    enabled: true,
                                });
                                changed = true;
                            }
                        });
                }
            });
            if changed {
                state.combat.save_profiles();
            }
        });
    state.panels.combat = open;
}

fn render_packets_window(
    ctx: &egui::Context,
    state: &mut super::engines::LucentState,
    bridge: &super::bridge::LucentBridge,
) {
    let mut open = state.panels.packets;
    if !open {
        return;
    }
    egui::Window::new("Packets — Logger & Spammer")
        .open(&mut open)
        .default_size([660.0, 440.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.packets.filter_text)
                        .hint_text("Filter packets...")
                        .desired_width(320.0),
                );
                if ui
                    .button(if state.packets.is_paused { "Resume" } else { "Pause" })
                    .clicked()
                {
                    state.packets.is_paused = !state.packets.is_paused;
                }
                if ui.button("Clear").clicked() {
                    state.packets.entries.clear();
                }
            });
            ui.separator();

            let q = state.packets.filter_text.trim().to_ascii_lowercase();
            let mut copy_payload = None;
            egui::ScrollArea::vertical()
                .max_height(260.0)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for entry in &state.packets.entries {
                        if !q.is_empty() && !entry.payload.to_ascii_lowercase().contains(&q) {
                            continue;
                        }
                        ui.horizontal(|ui| {
                            ui.monospace(RichText::new(&entry.timestamp).weak());
                            let color = if entry.direction == PacketDirection::Client {
                                Color32::LIGHT_BLUE
                            } else {
                                Color32::LIGHT_GREEN
                            };
                            ui.monospace(RichText::new(entry.direction.label()).color(color));
                            if ui.monospace(&entry.payload).clicked() {
                                copy_payload = Some(entry.payload.clone());
                            }
                        });
                    }
                });
            if let Some(pkt) = copy_payload {
                state.packets.spam_packet = pkt;
            }

            ui.separator();
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.packets.spam_packet)
                        .hint_text("Packet payload (e.g. %xt%zm%...)...")
                        .desired_width(360.0),
                );
                egui::ComboBox::from_id_salt("pkt_dir")
                    .selected_text(if state.packets.spam_to_server {
                        "To Server"
                    } else {
                        "To Client"
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut state.packets.spam_to_server, true, "To Server");
                        ui.selectable_value(&mut state.packets.spam_to_server, false, "To Client");
                    });
                if ui.button("Send Once").clicked() {
                    state.packets.send_once(
                        &state.packets.spam_packet,
                        state.packets.spam_to_server,
                        bridge,
                    );
                }
            });
            ui.horizontal(|ui| {
                ui.label("Spam Interval (ms):");
                ui.add(egui::DragValue::new(&mut state.packets.spam_interval_ms).range(100..=60000));
                let spam_lbl = if state.packets.is_spamming {
                    "Stop Spam"
                } else {
                    "Start Spam"
                };
                if ui.button(spam_lbl).clicked() {
                    state.packets.is_spamming = !state.packets.is_spamming;
                }
            });
        });
    state.panels.packets = open;
}

fn render_loader_grabber_window(
    ctx: &egui::Context,
    state: &mut super::engines::LucentState,
    bridge: &super::bridge::LucentBridge,
) {
    let mut open = state.panels.loader_grabber;
    if !open {
        return;
    }
    egui::Window::new("Loader / Grabber")
        .open(&mut open)
        .default_size([660.0, 460.0])
        .show(ctx, |ui| {
            ui.heading("Loader");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut state.loader_shop_id).hint_text("Shop ID").desired_width(80.0));
                if ui.button("Load Shop").clicked()
                    && let Ok(id) = state.loader_shop_id.trim().parse::<i64>()
                {
                    bridge.load_shop(id);
                }
                ui.add(egui::TextEdit::singleline(&mut state.loader_hair_id).hint_text("Hair Shop ID").desired_width(80.0));
                if ui.button("Load Hair").clicked()
                    && let Ok(id) = state.loader_hair_id.trim().parse::<i64>()
                {
                    bridge.load_hair_shop(id);
                }
                ui.add(egui::TextEdit::singleline(&mut state.loader_quest_id).hint_text("Quest ID").desired_width(80.0));
                if ui.button("Load Quest").clicked()
                    && let Ok(id) = state.loader_quest_id.trim().parse::<i64>()
                {
                    bridge.load_quest(id, false);
                }
                if ui.button("Armor Customize").clicked() {
                    bridge.load_armor_customize();
                }
            });
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut state.loader_map_swf).hint_text("Map SWF path/URL").desired_width(360.0));
                if ui.button("Load Map SWF").clicked() {
                    bridge.load_map_swf(state.loader_map_swf.trim());
                }
            });
            ui.separator();
            ui.heading("Grabber (Live Game Data)");
            ui.horizontal(|ui| {
                if ui.button("Inventory").clicked() {
                    state.grabber_output = bridge.get_inventory_json();
                }
                if ui.button("Bank").clicked() {
                    state.grabber_output = bridge.get_bank_items_json();
                }
                if ui.button("House").clicked() {
                    state.grabber_output = bridge.get_house_json();
                }
                if ui.button("Temp Inv").clicked() {
                    state.grabber_output = bridge.get_temp_inventory_json();
                }
                if ui.button("Player").clicked() {
                    state.grabber_output = bridge.get_player_data_json();
                }
                if ui.button("Quests").clicked() {
                    state.grabber_output = bridge.get_accepted_quests_json();
                }
                if ui.button("Cells").clicked() {
                    state.grabber_output = bridge.get_cells().join(", ");
                }
                if ui.button("Copy").clicked() {
                    ctx.copy_text(state.grabber_output.clone());
                }
            });
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut state.grabber_output)
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(14),
                );
            });
        });
    state.panels.loader_grabber = open;
}

fn render_travel_window(
    ctx: &egui::Context,
    state: &mut super::engines::LucentState,
    bridge: &super::bridge::LucentBridge,
) {
    let mut open = state.panels.travel;
    if !open {
        return;
    }
    egui::Window::new("Travel, Follower & Auto-Relogin")
        .open(&mut open)
        .default_size([620.0, 400.0])
        .show(ctx, |ui| {
            ui.heading("Travel & Map");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut state.travel_map).hint_text("Map (e.g. battleon-1)").desired_width(180.0));
                ui.add(egui::TextEdit::singleline(&mut state.travel_cell).hint_text("Cell").desired_width(90.0));
                ui.add(egui::TextEdit::singleline(&mut state.travel_pad).hint_text("Pad").desired_width(90.0));
                if ui.button("Join Map").clicked() && !state.travel_map.trim().is_empty() {
                    let _ = bridge.join_map(state.travel_map.trim(), state.travel_cell.trim(), state.travel_pad.trim());
                }
            });
            ui.horizontal(|ui| {
                if ui.button("Jump to Cell/Pad").clicked() {
                    let _ = bridge.jump(state.travel_cell.trim(), state.travel_pad.trim());
                }
                if ui.button("Refresh Cells").clicked() {
                    state.travel_cells = bridge.get_cells();
                    state.travel_pads = bridge.get_cell_pads();
                }
                if ui.button("Reload Map").clicked() {
                    bridge.reload_map();
                }
                if ui.button("Set Spawn Point").clicked() {
                    bridge.set_spawn_point();
                }
            });
            ui.separator();
            ui.heading("Follower");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut state.follower.target_player).hint_text("Player username").desired_width(220.0));
                let lbl = if state.follower.is_following {
                    "Stop Following"
                } else {
                    "Follow Player"
                };
                if ui.button(lbl).clicked() {
                    state.follower.is_following = !state.follower.is_following;
                }
            });
            ui.separator();
            ui.heading("Auto-Relogin");
            ui.horizontal(|ui| {
                ui.checkbox(&mut state.relogin.is_enabled, "Enable Auto-Relogin");
                ui.label(RichText::new(&state.relogin.status_text).weak());
                if ui.button("Cancel Pending").clicked() {
                    state.relogin.cancel_pending();
                }
            });
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut state.relogin.username).hint_text("Username").desired_width(160.0));
                ui.add(egui::TextEdit::singleline(&mut state.relogin.password).password(true).hint_text("Password").desired_width(160.0));
                ui.add(egui::TextEdit::singleline(&mut state.relogin.server_name).hint_text("Server").desired_width(120.0));
                if ui.button("Refresh Servers").clicked() {
                    state.relogin.refresh_servers(bridge);
                }
            });
        });
    state.panels.travel = open;
}

fn render_script_runner_body(ui: &mut egui::Ui, lua: &mut super::lua_sdk::LuaRunner) {
    ui.horizontal(|ui| {
        if ui.button("Open .lua...").clicked()
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("Lua Scripts", &["lua", "txt"])
                .pick_file()
            && let Ok(src) = std::fs::read_to_string(&path)
        {
            lua.script_source = src;
            lua.script_name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "script.lua".to_string());
        }
        if ui.button("Save .lua...").clicked()
            && let Some(path) = rfd::FileDialog::new()
                .set_file_name(&lua.script_name)
                .add_filter("Lua Scripts", &["lua", "txt"])
                .save_file()
        {
            let _ = std::fs::write(&path, &lua.script_source);
        }
        if ui
            .add_enabled(!lua.is_running, egui::Button::new("Reset State"))
            .clicked()
        {
            lua.reset_and_reload();
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let btn = if lua.is_running { "Stop" } else { "Run" };
            if ui.button(btn).clicked() {
                if lua.is_running {
                    lua.stop();
                } else {
                    let src = lua.script_source.clone();
                    let name = lua.script_name.clone();
                    lua.run(&src, &name);
                }
            }
            let status_color = if lua.last_error.is_some() {
                Color32::LIGHT_RED
            } else {
                Color32::GRAY
            };
            ui.label(RichText::new(&lua.status_text).color(status_color));
        });
    });
    ui.separator();
    egui::ScrollArea::vertical()
        .id_salt("lua_editor_scroll")
        .max_height(240.0)
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut lua.script_source)
                    .code_editor()
                    .desired_width(f32::INFINITY)
                    .desired_rows(12),
            );
        });
    ui.separator();
    ui.horizontal(|ui| {
        ui.label(RichText::new("Console").strong());
        if ui.small_button("Clear").clicked() {
            lua.clear_logs();
        }
    });
    egui::ScrollArea::vertical()
        .id_salt("lua_console_scroll")
        .stick_to_bottom(true)
        .show(ui, |ui| {
            if let Ok(logs) = lua.console_logs.lock() {
                for entry in logs.iter() {
                    ui.horizontal(|ui| {
                        ui.monospace(RichText::new(&entry.timestamp).weak());
                        let col = if entry.is_error {
                            Color32::LIGHT_RED
                        } else {
                            Color32::LIGHT_GRAY
                        };
                        ui.monospace(RichText::new(&entry.message).color(col));
                    });
                }
            }
        });
}

fn render_http_debugger_window(ctx: &egui::Context, state: &mut super::engines::LucentState) {
    let mut open = state.panels.http_debugger;
    if !open {
        return;
    }
    egui::Window::new("HTTP Debugger — Ruffle Network Requests")
        .open(&mut open)
        .default_size([860.0, 500.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.http_logger.filter_text)
                        .hint_text("Filter URL, method, or status...")
                        .desired_width(280.0),
                );
                ui.checkbox(&mut state.http_logger.errors_only, "Errors Only");
                ui.checkbox(&mut state.http_logger.show_pending, "Show Pending");
                if ui
                    .button(if state.http_logger.is_paused { "Resume" } else { "Pause" })
                    .clicked()
                {
                    state.http_logger.is_paused = !state.http_logger.is_paused;
                }
                if ui.button("Clear").clicked() {
                    state.http_logger.entries.clear();
                    state.http_logger.selected_id = None;
                }
            });
            ui.separator();

            let q = state.http_logger.filter_text.trim().to_ascii_lowercase();
            ui.columns(2, |cols| {
                egui::ScrollArea::vertical()
                    .id_salt("http_req_list")
                    .show(&mut cols[0], |ui| {
                        for entry in &state.http_logger.entries {
                            if !state.http_logger.show_pending && entry.status_code < 0 {
                                continue;
                            }
                            if state.http_logger.errors_only
                                && entry.status_code != 0
                                && entry.status_code < 400
                            {
                                continue;
                            }
                            if !q.is_empty()
                                && !entry.url.to_ascii_lowercase().contains(&q)
                                && !entry.method.to_ascii_lowercase().contains(&q)
                                && !entry.status_display().to_ascii_lowercase().contains(&q)
                            {
                                continue;
                            }
                            let selected = state.http_logger.selected_id == Some(entry.id);
                            let status_color = if entry.status_code < 0 {
                                Color32::LIGHT_BLUE
                            } else if entry.status_code == 0 || entry.status_code >= 400 {
                                Color32::LIGHT_RED
                            } else if entry.status_code >= 300 {
                                Color32::GOLD
                            } else {
                                Color32::LIGHT_GREEN
                            };
                            let row = ui.horizontal(|ui| {
                                ui.monospace(RichText::new(&entry.timestamp).weak());
                                ui.monospace(&entry.method);
                                ui.monospace(RichText::new(entry.status_display()).color(status_color));
                                ui.monospace(if entry.status_code < 0 {
                                    "-".to_string()
                                } else {
                                    format!("{} ms", entry.duration_ms)
                                });
                                ui.monospace(entry.size_display());
                                ui.selectable_label(selected, &entry.url)
                            });
                            if row.inner.clicked() {
                                state.http_logger.selected_id = Some(entry.id);
                            }
                        }
                    });

                if let Some(sel_id) = state.http_logger.selected_id
                    && let Some(entry) = state.http_logger.entries.iter().find(|e| e.id == sel_id).cloned()
                {
                    cols[1].horizontal(|ui| {
                        ui.selectable_value(&mut state.http_logger.inspector_tab, 0, "Overview");
                        ui.selectable_value(
                            &mut state.http_logger.inspector_tab,
                            1,
                            format!("Headers ({})", entry.req_headers.len()),
                        );
                        ui.selectable_value(&mut state.http_logger.inspector_tab, 2, "Request");
                        ui.selectable_value(&mut state.http_logger.inspector_tab, 3, "Response");
                        if ui.small_button("Copy cURL").clicked() {
                            ctx.copy_text(entry.curl_command());
                        }
                    });
                    cols[1].separator();
                    egui::ScrollArea::vertical()
                        .id_salt("http_inspector_body")
                        .show(&mut cols[1], |ui| match state.http_logger.inspector_tab {
                            0 => {
                                ui.monospace(format!("URL: {}", entry.url));
                                ui.monospace(format!("Method: {}", entry.method));
                                ui.monospace(format!("Status: {}", entry.status_display()));
                                ui.monospace(format!("Duration: {} ms", entry.duration_ms));
                                ui.monospace(format!("Size: {}", entry.size_display()));
                                ui.monospace(format!("Redirected: {}", entry.redirected));
                                if let Some(ref err) = entry.error {
                                    ui.monospace(RichText::new(format!("Error: {err}")).color(Color32::LIGHT_RED));
                                }
                            }
                            1 => {
                                if let Some(ref mime) = entry.req_mime {
                                    ui.monospace(format!("Content-Type: {mime}"));
                                }
                                for (k, v) in &entry.req_headers {
                                    ui.monospace(format!("{k}: {v}"));
                                }
                            }
                            2 => {
                                let mut txt = entry.req_body.unwrap_or_else(|| "<no request body>".to_string());
                                ui.add(egui::TextEdit::multiline(&mut txt).code_editor().desired_width(f32::INFINITY));
                            }
                            _ => {
                                let mut txt = entry.res_body.unwrap_or_else(|| "<no response body>".to_string());
                                ui.add(egui::TextEdit::multiline(&mut txt).code_editor().desired_width(f32::INFINITY));
                            }
                        });
                } else {
                    cols[1].label("Select a request to inspect headers, request body, and response body.");
                }
            });
        });
    state.panels.http_debugger = open;
}

