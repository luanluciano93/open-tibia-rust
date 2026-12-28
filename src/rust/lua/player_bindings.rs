//! `player:` methods that read or change the state of the player, or send a
//! packet to them alone.
//!
//! C++ side: `src/lua/functions/creatures/player/player_functions.cpp`. A method
//! of somebody who is gone returns nil.

use mlua::prelude::*;

use crate::creatures::player::combat_state::UnjustifiedKill;
use crate::creatures::player::player::ActionDelay;
use crate::creatures::player::Player;
use crate::database::queries;
use crate::enums::creature::PlayerPronoun;
use crate::game::game::{send_stats_update, GameWorld, WorldToPlayerMessage};
use crate::game::condition_system::{self, ConditionType};
use crate::game::kv_store::{self, KvValue};
use crate::game::spell_registry::{self, SpellData};
use crate::game::stance_system::send_packet;
use crate::items::container::Container;
use crate::items::item::Item;
use crate::items::item_type::{get_item_id_by_name, get_item_type};
use crate::lua::creature_events::creature_value;
use crate::lua::functions::condition_lua_functions::runtime_type;
use crate::lua::functions::house_functions::push_house_ref;
use crate::lua::functions::item_functions::push_item_ref;
use crate::lua::functions::item_ref;
use crate::lua::refs::{creature_id_of, find_instant_spell, LuaPlayerRef};
use crate::lua::world_bridge::{with_world, with_world_mut};
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::{CreatureId, Position};

/// Slot and indexes down to an item of the inventory.
type Path = Vec<u16>;

const TALKTYPE_PRIVATE_FROM: u8 = 4;
const SPELLGROUP_ATTACK: u8 = 1;
const FLAG_CANNOT_USE_SPELLS: u64 = 1 << 14;
const FLAG_IGNORE_SPELL_CHECK: u64 = 1 << 35;
const ITEM_FORGE_SLIVER: u16 = 37109;
const ITEM_FORGE_CORE: u16 = 37110;
const SLOT_AMMO: usize = 10;
const SKILL_COUNT: usize = 7;

fn read<R>(id: CreatureId, read: impl FnOnce(&Player) -> R) -> Option<R> {
    with_world(|world| world.players.get(&id).map(read)).flatten()
}

fn change<R>(id: CreatureId, change: impl FnOnce(&mut Player) -> R) -> Option<R> {
    with_world_mut(|world| world.players.get_mut(&id).map(change)).flatten()
}

/// Change the player and show the new numbers.
fn change_stats(id: CreatureId, change: impl FnOnce(&mut Player)) -> Option<bool> {
    with_world_mut(|world| {
        change(world.players.get_mut(&id)?);
        send_stats_update(world, id);
        Some(true)
    })
    .flatten()
}

fn send(id: CreatureId, build: impl FnOnce(&mut OutputMessage)) -> Option<bool> {
    with_world(|world| {
        world.players.contains_key(&id).then(|| send_packet(world, id, build))?;
        Some(true)
    })
    .flatten()
}

fn house_id(value: &LuaValue) -> Option<u32> {
    value.as_table()?.get("_id").ok()
}

/// Item id out of an id or a name; `None` when there is no such item.
fn item_id_of(value: &LuaValue) -> Option<u16> {
    match value {
        LuaValue::String(name) => get_item_id_by_name(&name.to_string_lossy()),
        LuaValue::Integer(id) => u16::try_from(*id).ok(),
        LuaValue::Number(id) => Some(*id as u16),
        _ => None,
    }
    .filter(|id| *id != 0 && get_item_type(*id).is_some())
}

pub fn add_methods<M: LuaUserDataMethods<LuaPlayerRef>>(methods: &mut M) {
    add_combat_methods(methods);
    add_skill_methods(methods);
    add_spell_methods(methods);
    add_blessing_methods(methods);
    add_house_and_guild_methods(methods);
    add_container_methods(methods);
    add_window_methods(methods);
    add_account_methods(methods);
    add_creature_methods(methods);
}

// ── Fight ────────────────────────────────────────────────────────────────────

fn add_combat_methods<M: LuaUserDataMethods<LuaPlayerRef>>(methods: &mut M) {
    methods.add_method("sendIconBakragore", |_, this, bakragore: u8| {
        with_world(|world| {
            let (icons, _) = crate::game::condition_system::client_icons(world, this.0);
            world.send_to_player(this.0, WorldToPlayerMessage::IconsUpdate { icons, bakragore });
        });
        Ok(true)
    });
    methods.add_method("getFightMode", |_, this, ()| {
        Ok(read(this.0, |player| player.fight_mode as u8))
    });
    methods.add_method("hasChaseMode", |_, this, ()| Ok(read(this.0, |player| player.chase_mode)));
    methods.add_method("hasSecureMode", |_, this, ()| {
        Ok(read(this.0, |player| player.secure_mode))
    });
    methods.add_method("getFaction", |_, this, ()| {
        const FACTION_PLAYER: u8 = 1;
        Ok(read(this.0, |player| player.combat.faction.unwrap_or(FACTION_PLAYER)))
    });
    methods.add_method("setFaction", |_, this, faction: u8| {
        Ok(change(this.0, |player| {
            player.combat.faction = Some(faction);
            true
        }))
    });
    methods.add_method("getSkullTime", |_, this, ()| Ok(read(this.0, |player| player.skull_time)));

    methods.add_method("getKills", |lua, this, ()| {
        let Some(kills) = read(this.0, |player| player.combat.kills.clone()) else {
            return Ok(None);
        };
        let list = lua.create_table()?;
        for kill in kills {
            let entry = lua.create_table()?;
            entry.push(kill.target)?;
            entry.push(kill.time)?;
            entry.push(kill.unavenged)?;
            list.push(entry)?;
        }
        Ok(Some(list))
    });
    methods.add_method("setKills", |_, this, kills: LuaTable| {
        let mut list = Vec::new();
        for entry in kills.sequence_values::<LuaTable>() {
            let entry = entry?;
            list.push(UnjustifiedKill {
                target: entry.get(1)?,
                time: entry.get(2)?,
                unavenged: entry.get::<Option<bool>>(3)?.unwrap_or(false),
            });
        }
        Ok(with_world_mut(|world| {
            world.players.get_mut(&this.0)?.combat.kills = list;
            world.send_unjustified_points(this.0);
            Some(true)
        })
        .flatten())
    });

    methods.add_method("canDoExAction", |_, this, ()| {
        Ok(read(this.0, |player| player.can_do_action(ActionDelay::Ui, now_ms())))
    });
    // The time is the moment, cut to 16 bits as in C++.
    methods.add_method("setNextExAction", |_, this, time: f64| {
        Ok(change(this.0, |player| {
            let next = &mut player.next_delayed_action_ms[ActionDelay::Ui as usize];
            *next = (*next).max(u64::from(time as u64 as u16));
            true
        }))
    });

    // player:addDeflectCondition(source, conditionType, deflectChance)
    methods.add_method(
        "addDeflectCondition",
        |_, this, (source, kind, chance): (String, u8, u8)| {
            Ok(change(this.0, |player| {
                if let Some(kind) = runtime_type(kind) {
                    player.combat.deflects.push((source, kind, chance));
                }
                true
            }))
        },
    );
    methods.add_method(
        "removeDeflectCondition",
        |_, this, (source, kind, chance): (String, u8, u8)| {
            Ok(change(this.0, |player| {
                let entry = (source, runtime_type(kind), chance);
                let deflects = &mut player.combat.deflects;
                let found = deflects
                    .iter()
                    .position(|(source, kind, chance)| (source, Some(*kind), *chance) == (&entry.0, entry.1, entry.2));
                if let Some(index) = found {
                    deflects.remove(index);
                }
                true
            }))
        },
    );

    methods.add_method("getMagicShieldCapacityFlat", |_, this, charges: Option<bool>| {
        Ok(magic_shield(this.0, charges.unwrap_or(false), |player| {
            player.total_abilities.magic_shield_capacity_flat
        }))
    });
    methods.add_method("getMagicShieldCapacityPercent", |_, this, charges: Option<bool>| {
        Ok(magic_shield(this.0, charges.unwrap_or(false), |player| {
            i32::from(player.total_abilities.magic_shield_capacity_percent)
        }))
    });
}

/// Magic shield bonus of the equipment. With `charges`, each item that gives
/// it loses one.
fn magic_shield(id: CreatureId, charges: bool, bonus: fn(&Player) -> i32) -> Option<i32> {
    let total = read(id, bonus)?;
    if charges && total != 0 {
        with_world_mut(|world| {
            world.change_carried(id, |player| {
                for slot in player.inventory.iter_mut().skip(1).take(SLOT_AMMO) {
                    let Some(item) = slot.as_mut().filter(|item| item.charges > 0) else {
                        continue;
                    };
                    let gives = get_item_type(item.type_id)
                        .and_then(|kind| kind.abilities.as_ref())
                        .is_some_and(|abilities| {
                            abilities.magic_shield_capacity_flat != 0
                                || abilities.magic_shield_capacity_percent != 0
                        });
                    if gives {
                        item.charges -= 1;
                        if item.charges == 0 {
                            *slot = None;
                        }
                    }
                }
            })
        });
    }
    Some(total)
}

fn now_ms() -> u64 {
    crate::creatures::player::combat_state::now_ms().unsigned_abs()
}

// ── Skills ───────────────────────────────────────────────────────────────────

fn add_skill_methods<M: LuaUserDataMethods<LuaPlayerRef>>(methods: &mut M) {
    // Nil after the last skill (fishing).
    methods.add_method("getSkillLevel", |_, this, skill: usize| {
        Ok(skill_of(this.0, skill, |player| player.skills[skill].level))
    });
    methods.add_method("getSkillPercent", |_, this, skill: usize| {
        Ok(skill_of(this.0, skill, |player| player.skills[skill].percent))
    });
    methods.add_method("getSkillTries", |_, this, skill: usize| {
        Ok(skill_of(this.0, skill, |player| player.skills[skill].tries))
    });
    methods.add_method("getEffectiveSkillLevel", |_, this, skill: usize| {
        Ok(skill_of(this.0, skill, |player| player.total_skill(skill)))
    });
    // player:setSkillLevel(skillType, level[, tries])
    methods.add_method(
        "setSkillLevel",
        |_, this, (skill, level, tries): (usize, u16, Option<u64>)| {
            let done = with_world_mut(|world| {
                let player = world.players.get_mut(&this.0)?;
                let vocation = crate::io::xml::get_vocation(player.vocation as u16);
                let tries = tries.unwrap_or(0);
                let needed =
                    vocation.map_or(0, |v| v.get_req_skill_tries(skill as u8, level + 1));
                let state = player.skills.get_mut(skill)?;
                state.level = level;
                state.tries = tries;
                state.percent = (u128::from(tries) * 100)
                    .checked_div(u128::from(needed))
                    .map_or(0, |percent| percent.min(100) as u8);
                send_stats_update(world, this.0);
                world.send_skills_update(this.0);
                Some(true)
            });
            Ok(done.flatten())
        },
    );

    methods.add_method("getBaseMaxMana", |_, this, ()| {
        Ok(with_world(|world| Some(world.creatures.get(&this.0)?.mana_max)).flatten())
    });
    methods.add_method("getMaxSoul", |_, this, ()| {
        let vocation = read(this.0, |player| player.vocation as u16);
        Ok(vocation.and_then(crate::io::xml::get_vocation).map(|vocation| vocation.soul_max))
    });
    methods.add_method("getBaseXpGain", |_, this, ()| {
        Ok(read(this.0, |player| player.base_xp_gain))
    });
    methods.add_method("setBaseXpGain", |_, this, value: u16| {
        Ok(change_stats(this.0, |player| player.base_xp_gain = value))
    });
    methods.add_method("getVoucherXpBoost", |_, this, ()| {
        Ok(read(this.0, |player| player.voucher_xp_boost))
    });
    methods.add_method("setVoucherXpBoost", |_, this, value: u16| {
        Ok(change_stats(this.0, |player| player.voucher_xp_boost = value))
    });
    methods.add_method("setXpBoostTime", |_, this, seconds: u16| {
        Ok(change_stats(this.0, |player| player.xpboost_stamina = seconds))
    });
}

fn skill_of<R>(id: CreatureId, skill: usize, value: impl FnOnce(&Player) -> R) -> Option<R> {
    (skill < SKILL_COUNT).then(|| read(id, value)).flatten()
}

// ── Spells ───────────────────────────────────────────────────────────────────

fn add_spell_methods<M: LuaUserDataMethods<LuaPlayerRef>>(methods: &mut M) {
    methods.add_method("forgetSpell", |_, this, name: String| {
        Ok(change(this.0, |player| {
            player.learned_spells.remove(&name.to_lowercase());
            true
        }))
    });
    methods.add_method("hasLearnedSpell", |_, this, name: String| {
        Ok(read(this.0, |player| player.has_learned_spell(&name)))
    });
    methods.add_method("canLearnSpell", |_, this, name: String| {
        let Some(spell) = find_instant_spell(&name) else {
            tracing::error!("Player:canLearnSpell: spell \"{name}\" not found");
            return Ok(Some(false));
        };
        Ok(read(this.0, |player| {
            let vocation = crate::io::xml::get_vocation(player.vocation as u16);
            player.has_flag(FLAG_IGNORE_SPELL_CHECK)
                || (vocation.is_some_and(|vocation| spell.accepts_vocation(&vocation.name))
                    && player.level >= spell.level
                    && player.magic_level >= spell.magic_level)
        }))
    });

    methods.add_method("canCast", |_, this, spell: LuaValue| {
        let name = match &spell {
            LuaValue::Table(spell) => spell.get::<Option<String>>("name")?,
            LuaValue::String(name) => Some(name.to_string_lossy()),
            _ => None,
        };
        let spell = name.and_then(|name| find_instant_spell(&name));
        Ok(spell.and_then(|spell| read(this.0, |player| can_cast(player, &spell))))
    });
    methods.add_method("getInstantSpells", |lua, this, ()| {
        let spells = read(this.0, |player| {
            let mut spells = spell_registry::instants();
            spells.retain(|spell| can_cast(player, spell));
            spells
        });
        let Some(spells) = spells else {
            return Ok(None);
        };
        let list = lua.create_table()?;
        for spell in spells {
            let entry = lua.create_table()?;
            entry.set("name", spell.name.as_str())?;
            entry.set("words", spell.words.as_str())?;
            entry.set("level", spell.level)?;
            entry.set("mlevel", spell.magic_level)?;
            entry.set("mana", spell.mana)?;
            entry.set("manapercent", spell.mana_percent)?;
            list.push(entry)?;
        }
        Ok(Some(list))
    });

    // player:sendSpellCooldown(spellId = 1, time = 0)
    methods.add_method(
        "sendSpellCooldown",
        |_, this, (spell, time): (Option<u32>, Option<u32>)| {
            let spell = spell.unwrap_or(1) as u8;
            Ok(send(this.0, |msg| {
                send::send_spell_cooldown(msg, u16::from(spell), time.unwrap_or(0));
            }))
        },
    );
    methods.add_method(
        "sendSpellGroupCooldown",
        |_, this, (group, time): (Option<u8>, Option<u32>)| {
            Ok(send(this.0, |msg| {
                let group = group.unwrap_or(SPELLGROUP_ATTACK);
                send::send_spell_group_cooldown(msg, group, time.unwrap_or(0));
            }))
        },
    );
}

/// C++ `InstantSpell::canCast`.
fn can_cast(player: &Player, spell: &SpellData) -> bool {
    if player.has_flag(FLAG_CANNOT_USE_SPELLS) {
        return false;
    }
    if player.has_flag(FLAG_IGNORE_SPELL_CHECK) {
        return true;
    }
    if spell.need_learn {
        return player.has_learned_spell(&spell.name);
    }
    let vocation = crate::io::xml::get_vocation(player.vocation as u16);
    spell.accepts_vocation(vocation.map_or("", |vocation| &vocation.name))
}

// ── Blessings and the store summary ──────────────────────────────────────────

fn summary_scope(player: &Player, key: &str) -> kv_store::KvScope {
    kv_store::scoped("player").scoped(&player.id.to_string()).scoped("summary").scoped(key)
}

fn summary_amount(scope: &kv_store::KvScope) -> u32 {
    match scope.get("amount") {
        Some(KvValue::Int(amount)) => amount.max(0) as u32,
        Some(KvValue::Double(amount)) => amount as u32,
        _ => 0,
    }
}

/// C++ `PlayerCyclopedia::updateStoreSummary`: what was bought in the store.
fn add_to_summary(player: &Player, kind: u8, amount: u16, id: &str) {
    const HOUSE_ITEMS: u8 = 9;
    const BLESSINGS: u8 = 14;
    const ALL_BLESSINGS: u8 = 17;
    let add = |scope: kv_store::KvScope| {
        let total = summary_amount(&scope).saturating_add(u32::from(amount));
        scope.set("amount", KvValue::Int(i64::from(total)));
    };
    match kind {
        HOUSE_ITEMS => add(summary_scope(player, "house-items").scoped(id)),
        BLESSINGS => add(summary_scope(player, "blessings").scoped(id)),
        ALL_BLESSINGS => {
            for blessing in 1..=8 {
                add(summary_scope(player, "blessings").scoped(&blessing.to_string()));
            }
        }
        10 => add(summary_scope(player, "xp-boosts")),
        12 => add(summary_scope(player, "prey-cards")),
        18 => add(summary_scope(player, "instant-rewards")),
        20 => add(summary_scope(player, "hirelings")),
        _ => tracing::debug!("Store offer type {kind} has no summary"),
    }
}

/// Blessings bought in the store and not used yet.
pub fn bought_blessings(player: &Player, id: u8) -> u8 {
    summary_amount(&summary_scope(player, "blessings").scoped(&id.to_string())) as u8
}

fn add_blessing_methods<M: LuaUserDataMethods<LuaPlayerRef>>(methods: &mut M) {
    // player:getBlessingCount(index[, storeCount = false])
    methods.add_method(
        "getBlessingCount",
        |_, this, (index, bought): (Option<u8>, Option<bool>)| {
            let index = index.unwrap_or(0).max(1);
            Ok(read(this.0, |player| match bought {
                Some(true) => bought_blessings(player, index),
                _ => player.blessing_count(index),
            }))
        },
    );
    methods.add_method("addBlessing", |_, this, (blessing, count): (u8, Option<u8>)| {
        Ok(with_world_mut(|world| {
            world.players.get_mut(&this.0)?.add_blessing(blessing, count.unwrap_or(0));
            send_bless_status(world, this.0);
            Some(true)
        })
        .flatten())
    });
    methods.add_method("removeBlessing", |_, this, (blessing, count): (u8, Option<u8>)| {
        Ok(change(this.0, |player| {
            let blessed = player.has_blessing(blessing);
            if blessed {
                player.remove_blessing(blessing, count.unwrap_or(0));
            }
            blessed
        }))
    });
    methods.add_method("sendBlessStatus", |_, this, ()| {
        Ok(with_world(|world| {
            send_bless_status(world, this.0);
            true
        }))
    });
    // player:createTransactionSummary(type, amount[, id])
    methods.add_method(
        "createTransactionSummary",
        |_, this, (kind, amount, id): (Option<u8>, Option<u16>, LuaValue)| {
            let Some(kind) = kind.filter(|kind| *kind != 0) else {
                tracing::error!("Player:createTransactionSummary: the type is missing");
                return Ok(None);
            };
            let id = match &id {
                LuaValue::String(id) => id.to_string_lossy().to_string(),
                LuaValue::Integer(id) => id.to_string(),
                LuaValue::Number(id) => id.to_string(),
                _ => String::new(),
            };
            Ok(read(this.0, |player| {
                add_to_summary(player, kind, amount.unwrap_or(1), &id);
                true
            }))
        },
    );
}

fn send_bless_status(world: &GameWorld, id: CreatureId) {
    if let Some(player) = world.players.get(&id) {
        send_packet(world, id, |msg| send::send_bless_status(msg, player));
    }
}

// ── Houses and guilds ────────────────────────────────────────────────────────

fn add_house_and_guild_methods<M: LuaUserDataMethods<LuaPlayerRef>>(methods: &mut M) {
    methods.add_method("getHouse", |lua, this, ()| match owned_houses(this.0).first() {
        Some(house) => push_house_ref(lua, *house),
        None => Ok(LuaNil),
    });
    methods.add_method("getAllHouses", |lua, this, ()| {
        let houses = owned_houses(this.0);
        let refs = houses.iter().map(|house| push_house_ref(lua, *house));
        lua.create_sequence_from(refs.collect::<LuaResult<Vec<_>>>()?)
    });
    // player:setEditHouse(house, listId)
    methods.add_method("setEditHouse", |_, this, (house, list): (LuaValue, u32)| {
        let Some(house) = house_id(&house) else {
            return Ok(None);
        };
        Ok(change(this.0, |player| {
            let last = player.house_edit_window_id.unwrap_or(0);
            player.house_edit_window_id = Some(last.wrapping_add(1));
            player.house_edit_info = Some((house, list));
            true
        }))
    });
    methods.add_method("sendHouseWindow", |_, this, (house, list): (LuaValue, u32)| {
        let Some(house) = house_id(&house) else {
            return Ok(None);
        };
        Ok(with_world(|world| {
            let window = world.players.get(&this.0)?.house_edit_window_id.unwrap_or(0);
            if let Some(text) = world.house_system.get_access_list(house, list) {
                send_packet(world, this.0, |msg| send::send_house_window(msg, window, &text));
            }
            Some(true)
        })
        .flatten())
    });
    // player:sendHouseAuctionMessage(houseId, type, index, bidSuccess)
    methods.add_method(
        "sendHouseAuctionMessage",
        |_, this, (house, kind, index, success): (u32, u8, u8, Option<bool>)| {
            Ok(send(this.0, |msg| {
                let success = success.unwrap_or(false);
                send::send_house_auction_message(msg, house, kind, index, success);
            }))
        },
    );
    methods.add_method("setTown", |_, this, town: LuaValue| {
        let Some(town) = house_id(&town).filter(|town| *town != 0) else {
            return Ok(Some(false));
        };
        Ok(change(this.0, |player| {
            player.town_id = town;
            true
        }))
    });

    methods.add_method("getGuildLevel", |_, this, ()| {
        Ok(read(this.0, |player| player.guild_id.and(player.guild_rank)).flatten())
    });
    methods.add_method("setGuildLevel", |_, this, level: u32| {
        Ok(with_world_mut(|world| {
            let player = world.players.get_mut(&this.0)?;
            let guild = world.guild_system.get(player.guild_id?)?;
            let exists = guild.get_rank_by_level(level).is_some();
            if exists {
                player.guild_rank = Some(level);
            }
            Some(exists)
        })
        .flatten())
    });
    methods.add_method("sendCreatureEmblem", |_, this, creature: LuaValue| {
        let Some(creature) = creature_id_of(&creature) else {
            tracing::error!("Player:sendCreatureEmblem: creature not found");
            return Ok(None);
        };
        Ok(with_world(|world| show_again(world, this.0, creature)).flatten())
    });
}

/// Take a creature off the screen and show it again: the client only reads
/// the emblem when a creature appears.
fn show_again(world: &GameWorld, viewer: CreatureId, id: CreatureId) -> Option<bool> {
    let creature = world.creatures.get(&id)?;
    let position = creature.position;
    let from = world.creatures.get(&viewer)?.position;
    let near = from.z == position.z
        && from.x.abs_diff(position.x) <= 9
        && from.y.abs_diff(position.y) <= 7;
    if near {
        let stack_pos = world.compute_creature_stack_pos(&position);
        world.send_to_player(
            viewer,
            WorldToPlayerMessage::CreatureDisappear { creature_id: id, position, stack_pos },
        );
        world.send_to_player(
            viewer,
            WorldToPlayerMessage::CreatureAppear {
                creature: creature.clone(),
                stack_pos,
                viewer_augment_icons: world.compute_creature_appear_augment(viewer, id),
            },
        );
    }
    Some(true)
}

fn owned_houses(id: CreatureId) -> Vec<u32> {
    with_world(|world| {
        let guid = world.players.get(&id).map_or(0, |player| player.id);
        let houses = world.house_system.iter_houses();
        let mut houses: Vec<u32> = houses
            .filter(|house| guid != 0 && house.owner_guid == guid)
            .map(|house| house.id)
            .collect();
        houses.sort_unstable();
        houses
    })
    .unwrap_or_default()
}

// ── Containers, stash and forge ──────────────────────────────────────────────

/// Where the container behind a window is in the inventory.
fn window_path(player: &Player, cid: u8) -> Option<Path> {
    let window = player.open_containers.get(&cid)?;
    if let Some(slot) = window.inventory_slot {
        return Some(vec![u16::from(slot)]);
    }
    let mut path = window_path(player, window.parent_cid?)?;
    path.push(window.parent_index? as u16);
    Some(path)
}

/// The item behind an open window. What is neither carried nor directly on the
/// floor comes without a place: it can be read but not changed.
fn window_ref(lua: &Lua, id: CreatureId, cid: u8) -> LuaResult<LuaValue> {
    let found = read(id, |player| {
        let window = player.open_containers.get(&cid)?;
        let ground = window.position.filter(|_| window.parent_cid.is_none());
        Some((window.item_id as u16, window_path(player, cid), ground))
    });
    let Some((item_id, path, ground)) = found.flatten() else {
        return Ok(LuaNil);
    };
    let item = push_item_ref(lua, None, item_id, ground, None, 1)?;
    if let (LuaValue::Table(table), Some(path)) = (&item, path) {
        table.raw_set("_held_by", id)?;
        table.raw_set("_held_path", path)?;
    }
    if let LuaValue::Table(table) = &item {
        table.raw_set("_window", cid)?;
    }
    Ok(item)
}

/// Id of the window that shows this container.
fn window_of(id: CreatureId, container: &LuaTable) -> Option<u8> {
    if let Ok(cid) = container.raw_get::<u8>("_window") {
        return Some(cid);
    }
    let path = container.raw_get::<Path>("_held_path").ok();
    let axis = |name| container.raw_get::<u16>(name).ok();
    let position = axis("_item_x").zip(axis("_item_y")).zip(axis("_item_z"));
    let position = position.map(|((x, y), z)| Position::new(x, y, z as u8));
    let type_id = container.raw_get::<u32>("_item_type_id").ok()?;
    read(id, |player| {
        let is_it = |cid: u8, window: &Container| {
            window.item_id == type_id
                && match &path {
                    Some(path) => window_path(player, cid).as_ref() == Some(path),
                    None => {
                        window.parent_cid.is_none()
                            && window.position.is_some()
                            && window.position == position
                    }
                }
        };
        let mut windows = player.open_containers.iter();
        windows.find(|(cid, window)| is_it(**cid, window)).map(|(cid, _)| *cid)
    })
    .flatten()
}

fn forge_count(player: &Player, item_id: u16) -> u64 {
    let stashed = player.stash_items.get(&item_id).copied().unwrap_or(0);
    u64::from(player.carried_item_count(item_id)) + u64::from(stashed)
}

fn add_container_methods<M: LuaUserDataMethods<LuaPlayerRef>>(methods: &mut M) {
    methods.add_method("getContainerById", |lua, this, cid: u8| window_ref(lua, this.0, cid));
    methods.add_method("getContainerId", |_, this, container: LuaValue| {
        let container = container.as_table();
        Ok(container.map(|container| window_of(this.0, container).map_or(-1, i32::from)))
    });
    methods.add_method("getContainerIndex", |_, this, cid: u8| {
        Ok(read(this.0, |player| {
            player.open_containers.get(&cid).map_or(0, |window| window.first_index)
        }))
    });
    // Window id -> container.
    methods.add_method("getOpenContainers", |lua, this, ()| {
        let open = read(this.0, |player| player.open_containers.keys().copied().collect::<Vec<_>>());
        let Some(open) = open else {
            return Ok(None);
        };
        let table = lua.create_table()?;
        for cid in open {
            table.raw_set(cid, window_ref(lua, this.0, cid)?)?;
        }
        Ok(Some(table))
    });
    for name in ["sendContainer", "sendUpdateContainer"] {
        methods.add_method(name, |_, this, container: LuaValue| {
            let Some(container) = container.as_table() else {
                return Ok(None);
            };
            if let Some(cid) = window_of(this.0, container) {
                with_world_mut(|world| {
                    crate::game::item_system::handle_refresh_container(world, this.0, cid);
                });
            }
            Ok(Some(true))
        });
    }
    methods.add_method("sendInventory", |_, this, ()| {
        Ok(with_world(|world| {
            let player = world.players.get(&this.0)?;
            // The eleven slots come first, by their numbers.
            let slots: Vec<(u16, u8)> = (1..=11).map(|slot| (slot, 0)).collect();
            let carried = player.carried_by_tier().into_iter();
            let carried: Vec<_> = carried.map(|((id, tier), count)| (id, tier, count)).collect();
            send_packet(world, this.0, |msg| send::send_inventory_ids(msg, &slots, &carried));
            Some(true)
        })
        .flatten())
    });
    methods.add_method("isNearDepotBox", |_, this, ()| {
        Ok(with_world(|world| world.is_near_depot_box(this.0)))
    });
    // player:setSpecialContainersAvailable(stash, market, depotSearch)
    methods.add_method(
        "setSpecialContainersAvailable",
        |_, this, (stash, market, _search): (Option<bool>, Option<bool>, Option<bool>)| {
            let market = market.unwrap_or(false) && crate::config::get_boolean("enableMarket");
            Ok(send(this.0, |msg| {
                send::send_special_containers_available(msg, stash.unwrap_or(false), market);
            }))
        },
    );
    methods.add_method("getStashItemCount", |_, this, item: LuaValue| {
        Ok(item_id_of(&item).and_then(|item| {
            read(this.0, |player| player.stash_items.get(&item).copied().unwrap_or(0))
        }))
    });
    // player:removeStashItem(itemId, count): all of them or none.
    methods.add_method("removeStashItem", |_, this, (item, count): (LuaValue, u32)| {
        Ok(item_id_of(&item).and_then(|item| {
            change(this.0, |player| {
                let Some(left) = player
                    .stash_items
                    .get(&item)
                    .and_then(|stashed| stashed.checked_sub(count))
                else {
                    return false;
                };
                match left {
                    0 => player.stash_items.remove(&item),
                    left => player.stash_items.insert(item, left),
                };
                true
            })
        }))
    });

    methods.add_method("getForgeSlivers", |_, this, ()| {
        Ok(read(this.0, |player| forge_count(player, ITEM_FORGE_SLIVER)))
    });
    methods.add_method("getForgeCores", |_, this, ()| {
        Ok(read(this.0, |player| forge_count(player, ITEM_FORGE_CORE)))
    });
    for (name, sign) in [("addForgeDustLevel", 1), ("removeForgeDustLevel", -1)] {
        methods.add_method(name, move |_, this, amount: Option<i64>| {
            Ok(with_world_mut(|world| {
                let forge = &mut world.players.get_mut(&this.0)?.forge;
                forge.dust_limit = forge.dust_limit.saturating_add_signed(amount.unwrap_or(1) * sign);
                world.send_resource_balances(this.0);
                Some(true)
            })
            .flatten())
        });
    }

    methods.add_method("onClearAllImbuementsOnEtcher", |_, this, item: LuaValue| {
        let Some(item) = item.as_table() else {
            tracing::error!("Player:onClearAllImbuementsOnEtcher: item not found");
            return Ok(false);
        };
        let (item, path) = (item_ref::snapshot(item), item_ref::held_by(item, this.0));
        with_world_mut(|world| crate::game::imbuing::use_etcher(world, this.0, &item, path));
        Ok(true)
    });
    methods.add_method(
        "applyImbuementScrollToItem",
        |_, this, (scroll, item): (u16, LuaValue)| {
            let Some(item) = item.as_table() else {
                tracing::error!("Player:applyImbuementScrollToItem: item not found");
                return Ok(false);
            };
            let (item, path) = (item_ref::snapshot(item), item_ref::held_by(item, this.0));
            with_world_mut(|world| crate::game::imbuing::use_scroll(world, this.0, scroll, &item, path));
            Ok(true)
        },
    );
}

// ── Windows, messages and sounds ─────────────────────────────────────────────

/// Name and level of who speaks, as the chat packets want them.
fn speaker(world: &GameWorld, value: &LuaValue) -> (String, u16) {
    let id = creature_id_of(value);
    let name = id.and_then(|id| world.creatures.get(&id)).map_or("", |creature| &creature.name);
    let level = id.and_then(|id| world.players.get(&id)).map_or(0, |player| player.level as u16);
    (name.to_string(), level)
}

fn add_window_methods<M: LuaUserDataMethods<LuaPlayerRef>>(methods: &mut M) {
    methods.add_method("popupFYI", |_, this, text: String| {
        Ok(send(this.0, |msg| send::send_fyi_box(msg, &text)))
    });
    methods.add_method("sendOutfitWindow", |_, this, ()| {
        Ok(with_world(|world| {
            crate::game::outfit::show_window(world, this.0);
            true
        }))
    });
    methods.add_method("sendMultiOfflineTrainingDialog", |_, this, ()| {
        Ok(send(this.0, send::send_multi_offline_training_dialog))
    });
    methods.add_method("openForge", |_, this, ()| {
        Ok(with_world(|world| {
            world.send_open_forge(this.0);
            true
        }))
    });
    methods.add_method("closeForge", |_, this, ()| {
        Ok(with_world(|world| {
            world.close_forge(this.0);
            true
        }))
    });
    methods.add_method("openMarket", |_, this, ()| {
        Ok(with_world(|world| {
            world.send_market_enter(this.0);
            true
        }))
    });
    methods.add_method("openStash", |_, this, _npc: Option<bool>| {
        Ok(with_world(|world| {
            world.send_open_stash(this.0);
            true
        }))
    });
    methods.add_method("openImbuementWindow", |_, this, _item: LuaValue| {
        with_world_mut(|world| crate::game::imbuing::show_choice(world, this.0));
        Ok(())
    });
    methods.add_method("closeImbuementWindow", |_, this, ()| {
        send(this.0, send::send_close_imbuement_window);
        Ok(())
    });

    // player:channelSay(speaker, type, text, channelId)
    methods.add_method(
        "channelSay",
        |_, this, (from, kind, text, channel): (LuaValue, u8, String, u16)| {
            Ok(with_world(|world| {
                let (name, level) = speaker(world, &from);
                send_packet(world, this.0, |msg| {
                    send::send_channel_message(msg, 0, &name, level, kind, channel, &text);
                });
                true
            }))
        },
    );
    // player:sendPrivateMessage(speaker, text[, type])
    methods.add_method(
        "sendPrivateMessage",
        |_, this, (from, text, kind): (LuaValue, String, Option<u8>)| {
            Ok(with_world(|world| {
                let (name, level) = speaker(world, &from);
                let kind = kind.unwrap_or(TALKTYPE_PRIVATE_FROM);
                send_packet(world, this.0, |msg| {
                    send::send_private_message(msg, 0, &name, level, kind, &text);
                });
                true
            }))
        },
    );
    // Returns nothing, as in C++.
    methods.add_method(
        "sendQuestProgress",
        |_, this, (quest, completed): (String, Option<bool>)| {
            send(this.0, |msg| {
                send::send_screenshot_banner_quest(msg, &quest, completed.unwrap_or(false));
            });
            Ok(())
        },
    );
    methods.add_method(
        "sendWeaponProficiencyExperience",
        |_, this, (item, experience): (Option<u16>, Option<u32>)| {
            Ok(send(this.0, |msg| {
                let (item, experience) = (item.unwrap_or(0), experience.unwrap_or(0));
                send::send_weapon_proficiency_experience(msg, item, experience);
            }))
        },
    );
    // player:updateKillTracker(creature, corpse)
    methods.add_method(
        "updateKillTracker",
        |_, this, (creature, corpse): (LuaValue, LuaValue)| {
            let (Some(creature), Some(corpse)) = (creature_id_of(&creature), corpse.as_table())
            else {
                return Ok(None);
            };
            let loot = item_ref::read(corpse, |corpse| {
                let items = &corpse.container.as_ref()?.items;
                Some(items.iter().map(|item| (item.type_id, item.count.min(255) as u8)).collect())
            });
            let loot: Vec<(u16, u8)> = loot.unwrap_or_default();
            Ok(with_world(|world| {
                let creature = world.creatures.get(&creature)?;
                send_packet(world, this.0, |msg| {
                    send::send_kill_tracker(msg, &creature.name, &creature.outfit, &loot);
                });
                Some(true)
            })
            .flatten())
        },
    );
    methods.add_method("getSlotBossId", |_, this, slot: u8| {
        Ok(read(this.0, |player| {
            let index = usize::from(slot).wrapping_sub(1);
            player.bestiary.boss_slots.get(index).copied().unwrap_or(0)
        }))
    });
    methods.add_method("removeIconBakragore", |_, this, icon: Option<u32>| {
        let icon = icon.unwrap_or(0);
        Ok(with_world_mut(|world| {
            condition_system::remove_where(world, this.0, |condition| {
                condition.condition_type == ConditionType::Bakragore
                    && (icon == 0 || condition.sub_id == icon)
            });
            true
        }))
    });
    // player:sendLootStats(item, count)
    methods.add_method("sendLootStats", |_, this, (item, count): (LuaValue, Option<u8>)| {
        let count = count.unwrap_or(0);
        let Some(table) = item.as_table().filter(|_| count != 0) else {
            return Ok(None);
        };
        let looted = item_ref::read(table, |item| Some(item.clone())).or_else(|| {
            Some(Item::from_type(table.raw_get("_item_type_id").ok()?, u16::from(count)))
        });
        Ok(looted.and_then(|mut item| {
            item.count = u16::from(count);
            with_world_mut(|world| {
                crate::game::analyzers::looted(world, this.0, &item);
                true
            })
        }))
    });
    methods.add_method("updateSupplyTracker", |_, this, item: LuaValue| {
        let item_id = item.as_table().and_then(|item| item.raw_get("_item_type_id").ok());
        let track = |id| {
            with_world_mut(|world| {
                crate::game::weapon_attack::track_supply(world, this.0, id);
                true
            })
        };
        Ok(item_id.and_then(track))
    });

    // Sounds play where the player is; they are the actor unless told otherwise.
    methods.add_method(
        "sendSingleSoundEffect",
        |_, this, (sound, actor): (u16, Option<bool>)| {
            Ok(with_world(|world| {
                let position = world.creatures.get(&this.0)?.position;
                let source = u8::from(actor.unwrap_or(true));
                send_packet(world, this.0, |msg| {
                    send::send_single_sound_effect(msg, &position, 1, source, sound);
                });
                Some(true)
            })
            .flatten())
        },
    );
    methods.add_method(
        "sendDoubleSoundEffect",
        |_, this, (main, second, actor): (u16, u16, Option<bool>)| {
            Ok(with_world(|world| {
                let position = world.creatures.get(&this.0)?.position;
                let source = u8::from(actor.unwrap_or(true));
                send_packet(world, this.0, |msg| {
                    send::send_double_sound_effect(msg, &position, source, main, source, second);
                });
                Some(true)
            })
            .flatten())
        },
    );
    methods.add_method("sendAmbientSoundEffect", |_, this, sound: u16| {
        Ok(send(this.0, |msg| send::send_ambient_sound_effect(msg, sound)))
    });
    methods.add_method("sendMusicSoundEffect", |_, this, sound: u16| {
        Ok(send(this.0, |msg| send::send_music_sound_effect(msg, sound)))
    });
}

// ── Account and connection ───────────────────────────────────────────────────

fn add_account_methods<M: LuaUserDataMethods<LuaPlayerRef>>(methods: &mut M) {
    methods.add_method("getPronoun", |_, this, ()| Ok(read(this.0, |player| player.pronoun as u8)));
    methods.add_method("setPronoun", |_, this, pronoun: u8| {
        Ok(change(this.0, |player| {
            player.pronoun = PlayerPronoun::from_u8(pronoun);
            true
        }))
    });
    methods.add_method("getVipTime", |_, this, ()| Ok(read(this.0, |player| player.premium_ends)));
    methods.add_method("isOffline", |_, this, ()| {
        Ok(read(this.0, |player| !player.online).unwrap_or(true))
    });
    methods.add_method("getClient", |lua, this, ()| {
        let Some(system) = read(this.0, |player| player.operating_system) else {
            return Ok(None);
        };
        let client = lua.create_table()?;
        client.set("version", crate::utils::constants::CLIENT_VERSION)?;
        client.set("os", system)?;
        Ok(Some(client))
    });
    methods.add_method("dropConnection", |_, this, ()| {
        Ok(with_world_mut(|world| {
            world.remove_player(this.0);
            true
        }))
    });
    methods.add_method("changeName", |_, this, name: String| {
        with_world_mut(|world| rename(world, this.0, &name));
        Ok(())
    });

    // C++ keeps both for old scripts and they do nothing there.
    for name in ["setWeeklyResetTimestamp", "setWeeklyUnknownByte"] {
        methods.add_method(name, |_, _, _: LuaValue| Ok(true));
    }

    methods.add_method("getStorageValueByName", |_, this, name: String| {
        deprecated_storage("getStorageValueByName");
        let key = crate::io::xml::storage_key(&name);
        Ok(read(this.0, |player| key.map_or(-1, |key| player.get_storage(key))))
    });
    methods.add_method("setStorageValueByName", |_, this, (name, value): (String, i32)| {
        deprecated_storage("setStorageValueByName");
        let Some(key) = crate::io::xml::storage_key(&name) else {
            tracing::error!("Storage name '{name}' is not in storages.xml");
            return Ok(Some(true));
        };
        Ok(change(this.0, |player| {
            player.set_storage(key, value);
            true
        }))
    });

    // What has no system behind it here says so instead of pretending.
    // Nothing sets one, see `setMapShader` below.
    methods.add_method("getMapShader", |_, _, ()| Ok(""));
    for name in [
        "addCustomOutfit",
        "removeCustomOutfit",
        "getDepotLocker",
        "performWeeklyReset",
        "reloadGuildWarList",
        "removeReward",
        "setMapShader",
    ] {
        methods.add_method(name, move |_, _, _: LuaMultiValue| {
            tracing::error!("Player:{name} is not supported");
            Ok(false)
        });
    }
}

fn deprecated_storage(method: &str) {
    tracing::warn!("The function 'player:{method}' is deprecated, please use the KV system");
}

/// C++ `IOLoginDataSave::savePlayerNamesAndChangeName`: the player has to log
/// in again with the new name.
fn rename(world: &mut GameWorld, id: CreatureId, name: &str) {
    let Some(player) = world.players.get_mut(&id) else {
        return;
    };
    kv_store::scoped("player").scoped(&player.id.to_string()).remove("namelock");
    if let Some((pool, handle)) = GameWorld::db_context() {
        let renamed = handle.block_on(queries::rename_player(pool, player.id, name, &player.name));
        if let Err(error) = renamed {
            tracing::error!("Renaming {} to {name}: {error}", player.name);
            return;
        }
    }
    player.name = name.to_string();
    if let Some(creature) = world.creatures.get_mut(&id) {
        creature.name = name.to_string();
    }
    world.logged_characters.retain(|_, logged| *logged != id);
    world.logged_characters.insert(name.to_lowercase(), id);
    world.remove_player(id);
}

// ── What C++ inherits from Creature ──────────────────────────────────────────

fn add_creature_methods<M: LuaUserDataMethods<LuaPlayerRef>>(methods: &mut M) {
    methods.add_method("getSummons", |lua, this, ()| {
        let summons = with_world(|world| Some(world.creatures.get(&this.0)?.summons.clone()));
        let Some(summons) = summons.flatten() else {
            return Ok(None);
        };
        lua.create_sequence_from(summons.iter().map(|id| creature_value(lua, Some(*id)))).map(Some)
    });
    // Two values: level and color.
    methods.add_method("getLight", |_, this, ()| {
        let light = with_world(|world| Some(world.creatures.get(&this.0)?.light)).flatten();
        Ok((light.map(|light| light.level), light.map(|light| light.color)))
    });
    methods.add_method("setLight", |_, this, (color, level): (u8, u8)| {
        Ok(with_world_mut(|world| {
            let light = &mut world.creatures.get_mut(&this.0)?.light;
            light.color = color;
            light.level = level;
            condition_system::show_light(world, this.0);
            Some(true)
        })
        .flatten())
    });
    methods.add_method("getZones", |lua, this, ()| {
        let zones = with_world(|world| {
            let position = world.creatures.get(&this.0)?.position;
            let map = world.map.read();
            let ids = map.zones_for_tile(&position).iter();
            Some(ids.filter_map(|id| map.zone_names.get(id).cloned()).collect::<Vec<_>>())
        });
        let Some(zones) = zones.flatten() else {
            return Ok(None);
        };
        let class: LuaTable = lua.globals().get("Zone")?;
        let zones = zones.into_iter().map(|name| class.call::<LuaValue>(name));
        lua.create_sequence_from(zones.collect::<LuaResult<Vec<_>>>()?).map(Some)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::enums::creature::CreatureType;
    use crate::items::item_type::{use_item_types, ItemType};
    use crate::lua::world_bridge;

    const ID: CreatureId = 0x1000_0001;

    /// Run a script with `player` as the character with database id 7.
    fn run<R: FromLuaMulti>(
        prepare: impl FnOnce(&mut GameWorld),
        script: &str,
    ) -> (R, GameWorld, Vec<WorldToPlayerMessage>) {
        let mut world = GameWorld::default();
        let mut player = Player::new(7, 1);
        player.creature_id = ID;
        player.name = "Bob".into();
        world.players.insert(ID, player);
        let mut creature = Creature::new(ID, "Bob".into(), CreatureType::Player);
        creature.position = Position::new(100, 100, 7);
        world.add_creature(creature);
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        world.player_senders.insert(ID, sender);
        prepare(&mut world);

        let lua = crate::lua::environment::create_lua_state().expect("state");
        world_bridge::set_world(&mut world);
        lua.globals().set("player", LuaPlayerRef(ID)).expect("player");
        let result = lua.load(script).eval::<R>();
        world_bridge::clear_world();
        let sent = std::iter::from_fn(|| receiver.try_recv().ok()).collect();
        (result.expect("script"), world, sent)
    }

    fn raw(sent: &[WorldToPlayerMessage]) -> Vec<&[u8]> {
        let raw = sent.iter().filter_map(|message| match message {
            WorldToPlayerMessage::RawMessage { data } => Some(data.as_slice()),
            _ => None,
        });
        raw.collect()
    }

    fn backpack(items: Vec<Item>) -> Item {
        let mut backpack = Item::from_type(2854, 1);
        let mut container = Container::new(2854, 20);
        container.items = items;
        backpack.container = Some(Box::new(container));
        backpack
    }

    #[test]
    fn sounds_play_where_the_player_is() {
        let (_, _, sent) = run::<()>(|_| (), "player:sendSingleSoundEffect(300) player:sendSingleSoundEffect(300, false)");
        let own = [0x83, 100, 0, 100, 0, 7, 1, 1, 44, 1, 0];
        let mut global = own;
        global[7] = 0;
        assert_eq!(raw(&sent), [&own[..], &global[..]]);
    }

    #[test]
    fn what_the_player_lacks_comes_from_creature() {
        let (values, ..) = run::<(bool, i64, bool)>(
            |_| (),
            "function Creature:twice(n) return self:isPlayer() and n * 2 end
             player:setSpeed(333)
             return player:isPlayer(), player:twice(4), player:getSpeed() == 333",
        );
        assert_eq!(values, (true, 8, true));
    }

    #[test]
    fn skills_stop_at_fishing() {
        let (values, world, _) = run::<(Option<i64>, Option<i64>)>(
            |_| (),
            "player:setSkillLevel(SKILL_SWORD, 40)
             return player:getSkillLevel(SKILL_SWORD), player:getSkillLevel(7)",
        );
        assert_eq!(values, (Some(40), None));
        assert_eq!(world.players[&ID].skills[2].level, 40);
    }

    #[test]
    fn kills_go_and_come_as_lists() {
        let (values, world, _) = run::<(i64, bool)>(
            |_| (),
            "player:setKills({{9, 1000, true}, {8, 2000, false}})
             local kills = player:getKills()
             return kills[1][1], kills[2][3]",
        );
        assert_eq!(values, (9, false));
        assert_eq!(world.players[&ID].combat.kills.len(), 2);
    }

    #[test]
    fn the_best_deflection_counts_until_it_is_removed() {
        let (_, world, _) = run::<()>(
            |_| (),
            "player:addDeflectCondition('a', CONDITION_PARALYZE, 30)
             player:addDeflectCondition('b', CONDITION_PARALYZE, 50)
             player:removeDeflectCondition('b', CONDITION_PARALYZE, 50)",
        );
        assert_eq!(world.players[&ID].deflect_chance(ConditionType::Paralyze), 30);
        assert_eq!(world.players[&ID].deflect_chance(ConditionType::Poison), 0);
    }

    #[test]
    fn next_action_only_moves_forward() {
        let (can, world, _) = run::<bool>(
            |_| (),
            "player:setNextExAction(500) player:setNextExAction(200) return player:canDoExAction()",
        );
        assert!(can);
        assert_eq!(world.players[&ID].next_delayed_action_ms[0], 500);
    }

    #[test]
    fn stash_gives_all_or_nothing() {
        let (values, world, _) = run::<(bool, bool, i64)>(
            |world| {
                use_item_types([ItemType { id: 3031, ..ItemType::default() }]);
                world.players.get_mut(&ID).expect("player").stash_items.insert(3031, 10);
            },
            "return player:removeStashItem(3031, 11), player:removeStashItem(3031, 4),
                 player:getStashItemCount(3031)",
        );
        assert_eq!(values, (false, true, 6));
        assert_eq!(world.players[&ID].stash_items[&3031], 6);
    }

    #[test]
    fn containers_are_found_by_their_window() {
        let (values, ..) = run::<(i64, i64, i64, i64)>(
            |world| {
                let player = world.players.get_mut(&ID).expect("player");
                player.inventory[3] = Some(backpack(vec![backpack(Vec::new())]));
                let mut outer = Container::new(2854, 20);
                outer.inventory_slot = Some(3);
                outer.first_index = 5;
                let mut inner = Container::new(2854, 20);
                inner.parent_cid = Some(0);
                inner.parent_index = Some(0);
                player.open_containers.insert(0, outer);
                player.open_containers.insert(4, inner);
            },
            "local open = player:getOpenContainers()
             return player:getContainerId(open[4]), player:getContainerId(player:getSlotItem(3)),
                 player:getContainerIndex(0), player:getContainerIndex(9)",
        );
        assert_eq!(values, (4, 0, 5, 0));
    }

    #[test]
    fn bought_blessings_go_to_the_summary() {
        kv_store::init();
        let (values, ..) = run::<(i64, i64, i64, bool)>(
            |_| (),
            "player:addBlessing(3, 1)
             local before = player:getBlessingCount(3, true)
             player:createTransactionSummary(17, 2)
             return player:getBlessingCount(3), player:getBlessingCount(3, true) - before,
                 player:getBlessingCount(4), player:removeBlessing(5, 1)",
        );
        assert_eq!(values, (1, 2, 0, false));
    }

    #[test]
    fn faction_is_the_one_a_script_gave() {
        let (values, ..) = run::<(i64, i64)>(
            |_| (),
            "local before = player:getFaction() player:setFaction(4) return before, player:getFaction()",
        );
        assert_eq!(values, (1, 4));
    }

    #[test]
    fn light_has_level_then_color() {
        let (values, _, sent) = run::<(i64, i64)>(|_| (), "player:setLight(215, 8) return player:getLight()");
        assert_eq!(values, (8, 215));
        assert!(sent.iter().any(|message| matches!(
            message,
            WorldToPlayerMessage::CreatureLight { level: 8, color: 215, .. }
        )));
    }

    #[test]
    fn what_has_no_system_does_not_claim_success() {
        let (done, ..) = run::<bool>(|_| (), "return player:addCustomOutfit('aura', 1)");
        assert!(!done);
    }
}
