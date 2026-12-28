//! Lua bindings for Guild and Party classes.
//!
//! Maps to C++ `src/lua/functions/creatures/guild_functions.cpp`
//! and `party_functions.cpp`.

use crate::game::guild_system::GuildRank;
use crate::game::party as game_party;
use crate::game::rates::{self, Script};
use crate::lua::functions::vocation_functions::base_vocation_id;
use crate::lua::refs::LuaPlayerRef;
use crate::lua::world_bridge::{with_world, with_world_mut};
use mlua::prelude::*;

fn rank_to_table(lua: &Lua, rank: &GuildRank) -> LuaResult<LuaTable> {
    let table = lua.create_table()?;
    table.set("id", rank.id)?;
    table.set("name", rank.name.clone())?;
    table.set("level", rank.level)?;
    Ok(table)
}

fn guild_exists(guild_id: u32) -> bool {
    with_world(|w| w.guild_system.get(guild_id).is_some()).unwrap_or(false)
}

fn build_members_online(lua: &Lua, guild_id: u32) -> LuaResult<LuaTable> {
    let members = with_world(|w| {
        let mut members = w
            .players
            .iter()
            .filter_map(|(&cid, player)| {
                if player.online && player.guild_id == Some(guild_id) {
                    let name = w
                        .creatures
                        .get(&cid)
                        .map(|creature| creature.name.clone())
                        .unwrap_or_default();
                    Some((name, cid))
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        members.sort_by(|left, right| left.0.cmp(&right.0));
        members.into_iter().map(|(_, cid)| cid).collect::<Vec<_>>()
    })
    .unwrap_or_default();

    let result = lua.create_table()?;
    for (index, cid) in members.iter().enumerate() {
        result.set(index + 1, lua.create_userdata(LuaPlayerRef(*cid))?)?;
    }

    Ok(result)
}

fn lookup_guild_ref(lua: &Lua, guild_id: u32) -> LuaResult<LuaValue> {
    if guild_exists(guild_id) {
        Ok(LuaValue::Table(create_guild_ref(lua, guild_id)?))
    } else {
        Ok(LuaNil)
    }
}

pub(crate) fn create_guild_ref(lua: &Lua, guild_id: u32) -> LuaResult<LuaTable> {
    let guild_ref = lua.create_table()?;
    guild_ref.set("_guild_id", guild_id)?;
    guild_ref.set("_type", "Guild")?;
    if let Ok(mt) = lua.named_registry_value::<LuaTable>("__guild_mt") {
        guild_ref.set_metatable(Some(mt));
    }
    Ok(guild_ref)
}

fn party_exists(party_id: u32) -> bool {
    with_world(|w| w.parties.contains_key(&party_id)).unwrap_or(false)
}

fn lookup_party_ref(lua: &Lua, party_id: u32) -> LuaResult<LuaValue> {
    if party_exists(party_id) {
        Ok(LuaValue::Table(create_party_ref(lua, party_id)?))
    } else {
        Ok(LuaNil)
    }
}

pub(crate) fn create_party_ref(lua: &Lua, party_id: u32) -> LuaResult<LuaTable> {
    let party_ref = lua.create_table()?;
    party_ref.set("_party_id", party_id)?;
    party_ref.set("_type", "Party")?;
    if let Ok(mt) = lua.named_registry_value::<LuaTable>("__party_mt") {
        party_ref.set_metatable(Some(mt));
    }
    Ok(party_ref)
}

fn global_class_method(lua: &Lua, class_name: &str, key: &str) -> LuaResult<Option<LuaValue>> {
    let Ok(class_table) = lua.globals().get::<LuaTable>(class_name) else {
        return Ok(None);
    };
    let value: LuaValue = class_table.raw_get(key)?;
    if matches!(value, LuaNil) {
        Ok(None)
    } else {
        Ok(Some(value))
    }
}

fn party_player_id(value: &LuaValue) -> Option<u32> {
    match value {
        LuaValue::UserData(userdata) => {
            if let Ok(player) = userdata.borrow::<LuaPlayerRef>() {
                Some(player.0)
            } else {
                None
            }
        }
        LuaValue::Table(table) => table.get("_cid").ok(),
        LuaValue::Integer(id) if *id > 0 => Some(*id as u32),
        LuaValue::Number(id) if *id > 0.0 => Some(*id as u32),
        _ => None,
    }
}

/// The id of a party that still exists.
fn living_party(party: &LuaTable) -> LuaResult<Option<u32>> {
    let id: u32 = party.get("_party_id")?;
    Ok(party_exists(id).then_some(id))
}

/// `party:method(player)`: nil once the party is gone.
fn party_player_method(
    lua: &Lua,
    run: fn(&Lua, u32, u32) -> Option<bool>,
) -> LuaResult<LuaFunction> {
    lua.create_function(move |lua, (party, player): (LuaTable, LuaValue)| {
        let player = party_player_id(&player)
            .filter(|id| with_world(|w| w.players.contains_key(id)).unwrap_or(false));
        let Some(player) = player else {
            tracing::error!("Lua Party: player not found");
            return Ok(None);
        };
        Ok(living_party(&party)?.and_then(|party| run(lua, party, player)))
    })
}

pub fn register_guild(lua: &Lua) -> LuaResult<()> {
    // Metatables para rawgetmetatable
    let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
    let g_mt = lua.create_table()?;
    g_mt.set("__index", g_mt.clone())?;
    registry.set("Guild", g_mt)?;
    let p_mt = lua.create_table()?;
    p_mt.set("__index", p_mt.clone())?;
    registry.set("Party", p_mt)?;

    // Guild reference metatable used by runtime ref tables.
    let guild_ref_mt = lua.create_table()?;
    guild_ref_mt.set(
        "__eq",
        lua.create_function(|_, (left, right): (LuaTable, LuaTable)| {
            Ok(left.get::<u32>("_guild_id").ok() == right.get::<u32>("_guild_id").ok())
        })?,
    )?;
    guild_ref_mt.set(
        "__index",
        lua.create_function(
            |lua, (_table, key): (LuaTable, String)| match key.as_str() {
                "getId" => lua
                    .create_function(move |_, guild: LuaTable| -> LuaResult<u32> {
                        guild.get("_guild_id")
                    })?
                    .into_lua(lua),
                "getName" => lua
                    .create_function(move |_, guild: LuaTable| {
                        let guild_id: u32 = guild.get("_guild_id")?;
                        Ok(
                            with_world(|w| w.guild_system.get(guild_id).map(|g| g.name.clone()))
                                .flatten(),
                        )
                    })?
                    .into_lua(lua),
                "getOwnerGuid" | "getOwnerId" => lua
                    .create_function(move |_, guild: LuaTable| {
                        let guild_id: u32 = guild.get("_guild_id")?;
                        Ok(
                            with_world(|w| w.guild_system.get(guild_id).map(|g| g.owner_id))
                                .flatten(),
                        )
                    })?
                    .into_lua(lua),
                "getMotd" => lua
                    .create_function(move |_, guild: LuaTable| {
                        let guild_id: u32 = guild.get("_guild_id")?;
                        Ok(
                            with_world(|w| w.guild_system.get(guild_id).map(|g| g.motd.clone()))
                                .flatten(),
                        )
                    })?
                    .into_lua(lua),
                "getMemberCount" => lua
                    .create_function(move |_, guild: LuaTable| {
                        let guild_id: u32 = guild.get("_guild_id")?;
                        Ok(with_world(|w| {
                            w.guild_system
                                .get(guild_id)
                                .map(|g| g.member_count() as u32)
                        })
                        .flatten())
                    })?
                    .into_lua(lua),
                "isMember" => lua
                    .create_function(move |_, (guild, player_id): (LuaTable, u32)| {
                        let guild_id: u32 = guild.get("_guild_id")?;
                        Ok(with_world(|w| {
                            w.guild_system.get(guild_id).map(|g| g.is_member(player_id))
                        })
                        .flatten()
                        .unwrap_or(false))
                    })?
                    .into_lua(lua),
                "getMembersOnline" => lua
                    .create_function(move |lua, guild: LuaTable| {
                        let guild_id: u32 = guild.get("_guild_id")?;
                        if !guild_exists(guild_id) {
                            return Ok(LuaNil);
                        }
                        Ok(LuaValue::Table(build_members_online(lua, guild_id)?))
                    })?
                    .into_lua(lua),
                "getRanks" => lua
                    .create_function(move |lua, guild: LuaTable| {
                        let guild_id: u32 = guild.get("_guild_id")?;
                        let Some(ranks) =
                            with_world(|w| w.guild_system.get(guild_id).map(|g| g.ranks.clone()))
                                .flatten()
                        else {
                            return Ok(LuaNil);
                        };

                        let result = lua.create_table()?;
                        for (index, rank) in ranks.iter().enumerate() {
                            result.set(index + 1, rank_to_table(lua, rank)?)?;
                        }
                        Ok(LuaValue::Table(result))
                    })?
                    .into_lua(lua),
                "addRank" => lua
                    .create_function(
                        |_, (guild, id, name, level): (LuaTable, u32, String, u32)| {
                            let guild_id: u32 = guild.get("_guild_id")?;
                            Ok(with_world_mut(|w| {
                                let guild = w.guild_system.get_mut(guild_id)?;
                                guild.ranks.push(GuildRank { id, name, level });
                                Some(true)
                            })
                            .flatten())
                        },
                    )?
                    .into_lua(lua),
                "getRankById" => lua
                    .create_function(move |lua, (guild, rank_id): (LuaTable, u32)| {
                        let guild_id: u32 = guild.get("_guild_id")?;
                        match with_world(|w| {
                            w.guild_system
                                .get(guild_id)
                                .and_then(|g| g.get_rank_by_id(rank_id).cloned())
                        })
                        .flatten()
                        {
                            Some(rank) => Ok(LuaValue::Table(rank_to_table(lua, &rank)?)),
                            None => Ok(LuaNil),
                        }
                    })?
                    .into_lua(lua),
                "getRankByLevel" => lua
                    .create_function(move |lua, (guild, level): (LuaTable, u32)| {
                        let guild_id: u32 = guild.get("_guild_id")?;
                        match with_world(|w| {
                            w.guild_system
                                .get(guild_id)
                                .and_then(|g| g.get_rank_by_level(level).cloned())
                        })
                        .flatten()
                        {
                            Some(rank) => Ok(LuaValue::Table(rank_to_table(lua, &rank)?)),
                            None => Ok(LuaNil),
                        }
                    })?
                    .into_lua(lua),
                _ => Ok(lua
                    .create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(LuaNil))?
                    .into_lua(lua)?),
            },
        )?,
    )?;
    lua.set_named_registry_value("__guild_mt", guild_ref_mt)?;

    let party_ref_mt = lua.create_table()?;
    party_ref_mt.set(
        "__eq",
        lua.create_function(|_, (left, right): (LuaTable, LuaTable)| {
            Ok(left.get::<u32>("_party_id").ok() == right.get::<u32>("_party_id").ok())
        })?,
    )?;
    party_ref_mt.set(
        "__index",
        lua.create_function(
            |lua, (_table, key): (LuaTable, String)| -> LuaResult<LuaValue> {
                match key.as_str() {
                    "getId" => lua
                        .create_function(|_, party: LuaTable| -> LuaResult<u32> {
                            party.get::<u32>("_party_id")
                        })?
                        .into_lua(lua),
                    "getLeader" => lua
                        .create_function(|lua, party: LuaTable| {
                            let party_id: u32 = party.get("_party_id")?;
                            match with_world(|w| w.parties.get(&party_id).map(|p| p.leader))
                                .flatten()
                            {
                                Some(player_id) => Ok(LuaValue::UserData(
                                    lua.create_userdata(LuaPlayerRef(player_id))?,
                                )),
                                None => Ok(LuaNil),
                            }
                        })?
                        .into_lua(lua),
                    "getMembers" => lua
                        .create_function(|lua, party: LuaTable| {
                            let party_id: u32 = party.get("_party_id")?;
                            let members = with_world(|w| {
                                let party = w.parties.get(&party_id)?;
                                Some(
                                    party
                                        .members
                                        .iter()
                                        .copied()
                                        .filter(|member_id| *member_id != party.leader)
                                        .collect::<Vec<_>>(),
                                )
                            })
                            .flatten()
                            .unwrap_or_default();

                            let table = lua.create_table()?;
                            for (index, member_id) in members.into_iter().enumerate() {
                                table.raw_set(
                                    index + 1,
                                    LuaValue::UserData(
                                        lua.create_userdata(LuaPlayerRef(member_id))?,
                                    ),
                                )?;
                            }
                            Ok(table)
                        })?
                        .into_lua(lua),
                    "getMemberCount" => lua
                        .create_function(|_, party: LuaTable| {
                            let party_id: u32 = party.get("_party_id")?;
                            Ok(with_world(|w| {
                                w.parties.get(&party_id).map(|party| {
                                    party
                                        .members
                                        .iter()
                                        .filter(|member_id| **member_id != party.leader)
                                        .count() as u32
                                })
                            })
                            .flatten()
                            .unwrap_or(0))
                        })?
                        .into_lua(lua),
                    "getSize" => lua
                        .create_function(|_, party: LuaTable| {
                            let party_id: u32 = party.get("_party_id")?;
                            Ok(with_world(|w| {
                                w.parties
                                    .get(&party_id)
                                    .map(|party| party.members.len() as u32)
                            })
                            .flatten()
                            .unwrap_or(0))
                        })?
                        .into_lua(lua),
                    "getUniqueVocationsCount" => lua
                        .create_function(|_, party: LuaTable| {
                            let party_id: u32 = party.get("_party_id")?;
                            Ok(with_world(|w| {
                                let party = w.parties.get(&party_id)?;
                                let mut vocations = std::collections::BTreeSet::new();
                                for member_id in &party.members {
                                    if let Some(player) = w.players.get(member_id) {
                                        vocations.insert(base_vocation_id(player.vocation as u16));
                                    }
                                }
                                Some(vocations.len() as u32)
                            })
                            .flatten()
                            .unwrap_or(0))
                        })?
                        .into_lua(lua),
                    "isSharedExperienceActive" => lua
                        .create_function(|_, party: LuaTable| {
                            let party_id: u32 = party.get("_party_id")?;
                            Ok(with_world(|w| {
                                w.parties
                                    .get(&party_id)
                                    .map(|party| party.shared_experience_active)
                            })
                            .flatten()
                            .unwrap_or(false))
                        })?
                        .into_lua(lua),
                    "isSharedExperienceEnabled" => lua
                        .create_function(|_, party: LuaTable| {
                            let party_id: u32 = party.get("_party_id")?;
                            Ok(with_world(|w| {
                                w.parties
                                    .get(&party_id)
                                    .map(|party| party.shared_experience)
                            })
                            .flatten()
                            .unwrap_or(false))
                        })?
                        .into_lua(lua),
                    "isMember" => lua
                        .create_function(|_, (party, player): (LuaTable, LuaValue)| {
                            let party_id: u32 = party.get("_party_id")?;
                            let Some(player_id) = party_player_id(&player) else {
                                return Ok(false);
                            };
                            Ok(with_world(|w| {
                                w.parties.get(&party_id).map(|party| {
                                    party.members.iter().any(|member_id| {
                                        *member_id == player_id && *member_id != party.leader
                                    })
                                })
                            })
                            .flatten()
                            .unwrap_or(false))
                        })?
                        .into_lua(lua),
                    "isLeader" => lua
                        .create_function(|_, (party, player): (LuaTable, LuaValue)| {
                            let party_id: u32 = party.get("_party_id")?;
                            let Some(player_id) = party_player_id(&player) else {
                                return Ok(false);
                            };
                            Ok(with_world(|w| {
                                w.parties
                                    .get(&party_id)
                                    .map(|party| party.leader == player_id)
                            })
                            .flatten()
                            .unwrap_or(false))
                        })?
                        .into_lua(lua),
                    "disband" => lua
                        .create_function(|lua, party: LuaTable| {
                            let Some(id) = living_party(&party)? else {
                                return Ok(None);
                            };
                            game_party::disband(&mut Script(lua), id);
                            Ok(Some(true))
                        })?
                        .into_lua(lua),
                    "setLeader" => party_player_method(lua, |_, party, player| {
                        with_world_mut(|w| game_party::pass_leadership(w, party, player))
                    })?
                    .into_lua(lua),
                    "addInvite" => party_player_method(lua, |_, party, player| {
                        with_world_mut(|w| game_party::invite(w, party, player))
                    })?
                    .into_lua(lua),
                    "removeInvite" => party_player_method(lua, |lua, party, player| {
                        Some(game_party::remove_invite(&mut Script(lua), party, player))
                    })?
                    .into_lua(lua),
                    "addMember" => party_player_method(lua, |lua, party, player| {
                        Some(game_party::join(&mut Script(lua), party, player))
                    })?
                    .into_lua(lua),
                    "removeMember" => party_player_method(lua, |lua, party, player| {
                        Some(game_party::leave(&mut Script(lua), party, player, false))
                    })?
                    .into_lua(lua),
                    "getInvitees" => lua
                        .create_function(|lua, party: LuaTable| {
                            let id: u32 = party.get("_party_id")?;
                            let Some(invites) =
                                with_world(|w| w.parties.get(&id).map(|p| p.invites.clone()))
                                    .flatten()
                            else {
                                return Ok(None);
                            };
                            let refs = invites.into_iter().map(LuaPlayerRef);
                            lua.create_sequence_from(refs).map(Some)
                        })?
                        .into_lua(lua),
                    "getInviteeCount" => lua
                        .create_function(|_, party: LuaTable| {
                            let id: u32 = party.get("_party_id")?;
                            Ok(with_world(|w| w.parties.get(&id).map(|p| p.invites.len()))
                                .flatten())
                        })?
                        .into_lua(lua),
                    "getMinLevel" => lua
                        .create_function(|_, party: LuaTable| {
                            let id: u32 = party.get("_party_id")?;
                            Ok(with_world(|w| game_party::level_range(w, id))
                                .flatten()
                                .map(|range| range.0))
                        })?
                        .into_lua(lua),
                    "getMaxLevel" => lua
                        .create_function(|_, party: LuaTable| {
                            let id: u32 = party.get("_party_id")?;
                            Ok(with_world(|w| game_party::level_range(w, id))
                                .flatten()
                                .map(|range| range.1))
                        })?
                        .into_lua(lua),
                    "setSharedExperience" => lua
                        .create_function(|_, (party, active): (LuaTable, Option<bool>)| {
                            let Some(id) = living_party(&party)? else {
                                return Ok(None);
                            };
                            let active = active.unwrap_or(false);
                            Ok(with_world_mut(|w| {
                                game_party::set_shared_experience(w, id, active)
                            }))
                        })?
                        .into_lua(lua),
                    "shareExperience" => lua
                        .create_function(|lua, (party, amount): (LuaTable, f64)| {
                            let Some(id) = living_party(&party)? else {
                                return Ok(None);
                            };
                            rates::share_experience(&mut Script(lua), id, None, amount as u64);
                            Ok(Some(true))
                        })?
                        .into_lua(lua),
                    _ => match global_class_method(lua, "Party", key.as_str())? {
                        Some(value) => Ok(value),
                        None => Ok(LuaValue::Function(lua.create_function(
                            move |_, _args: mlua::Variadic<LuaValue>| -> LuaResult<LuaValue> {
                                tracing::warn!("Lua Party method '{}' is not implemented", key);
                                Err(LuaError::runtime(format!(
                                    "Lua Party method '{}' is not implemented",
                                    key
                                )))
                            },
                        )?)),
                    },
                }
            },
        )?,
    )?;
    lua.set_named_registry_value("__party_mt", party_ref_mt)?;

    // Guild() constructor + Guild.getById() static method
    let guild_meta = lua.create_table()?;
    guild_meta.set(
        "__call",
        lua.create_function(|lua, (_self, id): (LuaValue, u32)| lookup_guild_ref(lua, id))?,
    )?;
    let guild_table = lua.create_table()?;
    guild_table.set("getById", lua.create_function(lookup_guild_ref)?)?;
    guild_table.set_metatable(Some(guild_meta));
    lua.globals().set("Guild", guild_table)?;

    // Party() constructor + Party.getById()
    //
    // Canary C++ PartyFunctions::luaPartyCreate:
    //   Party(player) → if player has no party, CREATE a new one with
    //   that player as leader and return it. If player already has a
    //   party, return nil.
    //
    // Accepts a numeric party id as well (for backwards compat with
    // Party.getById-style callers).
    let party_meta = lua.create_table()?;
    party_meta.set(
        "__call",
        lua.create_function(|lua, (_self, value): (LuaValue, LuaValue)| {
            // Numeric id path → just look up the party.
            if let LuaValue::Integer(id) = &value {
                if *id > 0 {
                    return lookup_party_ref(lua, *id as u32);
                }
            }
            if let LuaValue::Number(id) = &value {
                if *id > 0.0 {
                    return lookup_party_ref(lua, *id as u32);
                }
            }

            // Userdata/table path → expect a Player.
            let Some(player_id) = party_player_id(&value) else {
                return Ok(LuaNil);
            };

            // Nil when the player already has a party.
            let new_party_id = with_world_mut(|w| game_party::create(w, player_id)).flatten();

            match new_party_id {
                Some(id) => lookup_party_ref(lua, id),
                None => Ok(LuaNil),
            }
        })?,
    )?;
    let party_table = lua.create_table()?;
    party_table.set("getById", lua.create_function(lookup_party_ref)?)?;
    party_table.set_metatable(Some(party_meta));
    lua.globals().set("Party", party_table)?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::lua::environment::create_lua_state;

    // ─────────────────────────────────────────────────────────────
    // Guild() constructor — returns nil without a populated world
    // ─────────────────────────────────────────────────────────────

    #[test]
    fn guild_constructor_returns_nil_without_world() {
        let lua = create_lua_state().unwrap();
        let is_nil: bool = lua.load("return Guild(1) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn guild_constructor_id_zero_returns_nil() {
        let lua = create_lua_state().unwrap();
        let is_nil: bool = lua.load("return Guild(0) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn guild_constructor_large_id_returns_nil() {
        let lua = create_lua_state().unwrap();
        let is_nil: bool = lua.load("return Guild(999999) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn guild_get_by_id_static_returns_nil_without_world() {
        let lua = create_lua_state().unwrap();
        let is_nil: bool = lua.load("return Guild.getById(1) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn guild_get_by_id_static_zero_returns_nil() {
        let lua = create_lua_state().unwrap();
        let is_nil: bool = lua.load("return Guild.getById(0) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn guild_table_exists_as_global() {
        let lua = create_lua_state().unwrap();
        let exists: bool = lua.load("return type(Guild) == 'table'").eval().unwrap();
        assert!(exists);
    }

    #[test]
    fn guild_table_has_get_by_id_method() {
        let lua = create_lua_state().unwrap();
        let exists: bool = lua
            .load("return type(Guild.getById) == 'function'")
            .eval()
            .unwrap();
        assert!(exists);
    }

    #[test]
    fn guild_callable_via_metatable() {
        let lua = create_lua_state().unwrap();
        // Should be callable without throwing — even if returns nil.
        let result: bool = lua
            .load("local ok, _ = pcall(function() return Guild(1) end); return ok")
            .eval()
            .unwrap();
        assert!(result);
    }

    // ─────────────────────────────────────────────────────────────
    // Party() constructor — numeric id path returns nil without world
    // ─────────────────────────────────────────────────────────────

    #[test]
    fn party_constructor_numeric_id_returns_nil_without_world() {
        let lua = create_lua_state().unwrap();
        let is_nil: bool = lua.load("return Party(1) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn party_constructor_id_zero_returns_nil() {
        let lua = create_lua_state().unwrap();
        let is_nil: bool = lua.load("return Party(0) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn party_constructor_negative_id_returns_nil() {
        let lua = create_lua_state().unwrap();
        let is_nil: bool = lua.load("return Party(-1) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn party_constructor_large_id_returns_nil() {
        let lua = create_lua_state().unwrap();
        let is_nil: bool = lua.load("return Party(99999) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn party_constructor_string_returns_nil() {
        let lua = create_lua_state().unwrap();
        // String falls through party_player_id() and returns nil.
        let is_nil: bool = lua.load("return Party('not_a_player') == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn party_constructor_nil_returns_nil() {
        let lua = create_lua_state().unwrap();
        let is_nil: bool = lua.load("return Party(nil) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn party_constructor_boolean_returns_nil() {
        let lua = create_lua_state().unwrap();
        let is_nil: bool = lua.load("return Party(true) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn party_constructor_table_with_cid_returns_nil_without_world() {
        let lua = create_lua_state().unwrap();
        // table with _cid is parsed but lookup against world fails (no world).
        let is_nil: bool = lua
            .load("return Party({_cid = 1}) == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn party_get_by_id_static_returns_nil_without_world() {
        let lua = create_lua_state().unwrap();
        let is_nil: bool = lua.load("return Party.getById(1) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn party_get_by_id_static_id_zero_returns_nil() {
        let lua = create_lua_state().unwrap();
        let is_nil: bool = lua.load("return Party.getById(0) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn party_table_exists_as_global() {
        let lua = create_lua_state().unwrap();
        let exists: bool = lua.load("return type(Party) == 'table'").eval().unwrap();
        assert!(exists);
    }

    #[test]
    fn party_table_has_get_by_id_method() {
        let lua = create_lua_state().unwrap();
        let exists: bool = lua
            .load("return type(Party.getById) == 'function'")
            .eval()
            .unwrap();
        assert!(exists);
    }

    #[test]
    fn party_callable_via_metatable() {
        let lua = create_lua_state().unwrap();
        let result: bool = lua
            .load("local ok, _ = pcall(function() return Party(1) end); return ok")
            .eval()
            .unwrap();
        assert!(result);
    }

    // ─────────────────────────────────────────────────────────────
    // Float/number conversions for Party()
    // ─────────────────────────────────────────────────────────────

    #[test]
    fn party_constructor_positive_float_returns_nil_without_world() {
        let lua = create_lua_state().unwrap();
        // float > 0 path: lookup id, no world → nil
        let is_nil: bool = lua.load("return Party(1.5) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn party_constructor_zero_float_returns_nil() {
        let lua = create_lua_state().unwrap();
        // 0.0 falls through (not > 0.0) and party_player_id can't extract id → nil
        let is_nil: bool = lua.load("return Party(0.0) == nil").eval().unwrap();
        assert!(is_nil);
    }

    // ─────────────────────────────────────────────────────────────
    // Registry-level metatables present
    // ─────────────────────────────────────────────────────────────

    #[test]
    fn registry_has_guild_metatable() {
        let lua = create_lua_state().unwrap();
        // Guild metatable must be registered in the named registry.
        let mt: mlua::Table = lua.named_registry_value("__guild_mt").unwrap();
        // Has __index
        let has_index: bool = mt
            .contains_key("__index")
            .map(|v: bool| v)
            .unwrap_or(false);
        assert!(has_index);
    }

    #[test]
    fn registry_has_party_metatable() {
        let lua = create_lua_state().unwrap();
        let mt: mlua::Table = lua.named_registry_value("__party_mt").unwrap();
        let has_index: bool = mt
            .contains_key("__index")
            .map(|v: bool| v)
            .unwrap_or(false);
        assert!(has_index);
    }

    #[test]
    fn class_metatables_registry_has_guild() {
        let lua = create_lua_state().unwrap();
        let registry: mlua::Table = lua.named_registry_value("__class_metatables").unwrap();
        let has_guild: bool = registry
            .contains_key("Guild")
            .map(|v: bool| v)
            .unwrap_or(false);
        assert!(has_guild);
    }

    #[test]
    fn class_metatables_registry_has_party() {
        let lua = create_lua_state().unwrap();
        let registry: mlua::Table = lua.named_registry_value("__class_metatables").unwrap();
        let has_party: bool = registry
            .contains_key("Party")
            .map(|v: bool| v)
            .unwrap_or(false);
        assert!(has_party);
    }

    // ─────────────────────────────────────────────────────────────
    // create_guild_ref / create_party_ref direct API tests
    // ─────────────────────────────────────────────────────────────

    #[test]
    fn create_guild_ref_carries_id() {
        let lua = create_lua_state().unwrap();
        let g_ref = super::create_guild_ref(&lua, 42).unwrap();
        let id: u32 = g_ref.get("_guild_id").unwrap();
        assert_eq!(id, 42);
    }

    #[test]
    fn create_guild_ref_has_type_marker() {
        let lua = create_lua_state().unwrap();
        let g_ref = super::create_guild_ref(&lua, 7).unwrap();
        let t: String = g_ref.get("_type").unwrap();
        assert_eq!(t, "Guild");
    }

    #[test]
    fn create_party_ref_carries_id() {
        let lua = create_lua_state().unwrap();
        let p_ref = super::create_party_ref(&lua, 99).unwrap();
        let id: u32 = p_ref.get("_party_id").unwrap();
        assert_eq!(id, 99);
    }

    #[test]
    fn create_party_ref_has_type_marker() {
        let lua = create_lua_state().unwrap();
        let p_ref = super::create_party_ref(&lua, 5).unwrap();
        let t: String = p_ref.get("_type").unwrap();
        assert_eq!(t, "Party");
    }

    // ─────────────────────────────────────────────────────────────
    // Guild ref metatable methods → return nil without world
    // ─────────────────────────────────────────────────────────────

    #[test]
    fn guild_ref_get_id_returns_local_id() {
        let lua = create_lua_state().unwrap();
        // create_guild_ref attaches metatable; getId reads _guild_id locally.
        lua.globals()
            .set("g", super::create_guild_ref(&lua, 11).unwrap())
            .unwrap();
        let id: u32 = lua.load("return g:getId()").eval().unwrap();
        assert_eq!(id, 11);
    }

    #[test]
    fn guild_ref_get_name_returns_nil_without_world() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("g", super::create_guild_ref(&lua, 11).unwrap())
            .unwrap();
        let is_nil: bool = lua.load("return g:getName() == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn guild_ref_get_motd_returns_nil_without_world() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("g", super::create_guild_ref(&lua, 11).unwrap())
            .unwrap();
        let is_nil: bool = lua.load("return g:getMotd() == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn guild_ref_get_owner_id_returns_nil_without_world() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("g", super::create_guild_ref(&lua, 11).unwrap())
            .unwrap();
        let is_nil: bool = lua.load("return g:getOwnerId() == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn guild_ref_get_owner_guid_returns_nil_without_world() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("g", super::create_guild_ref(&lua, 11).unwrap())
            .unwrap();
        let is_nil: bool = lua.load("return g:getOwnerGuid() == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn guild_ref_get_member_count_returns_nil_without_world() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("g", super::create_guild_ref(&lua, 11).unwrap())
            .unwrap();
        let is_nil: bool = lua.load("return g:getMemberCount() == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn guild_ref_is_member_returns_false_without_world() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("g", super::create_guild_ref(&lua, 11).unwrap())
            .unwrap();
        let v: bool = lua.load("return g:isMember(123)").eval().unwrap();
        assert!(!v);
    }

    #[test]
    fn guild_ref_get_members_online_returns_nil_without_world() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("g", super::create_guild_ref(&lua, 11).unwrap())
            .unwrap();
        let is_nil: bool = lua
            .load("return g:getMembersOnline() == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn guild_ref_get_ranks_returns_nil_without_world() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("g", super::create_guild_ref(&lua, 11).unwrap())
            .unwrap();
        let is_nil: bool = lua.load("return g:getRanks() == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn guild_ref_get_rank_by_id_returns_nil_without_world() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("g", super::create_guild_ref(&lua, 11).unwrap())
            .unwrap();
        let is_nil: bool = lua.load("return g:getRankById(1) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn guild_ref_get_rank_by_level_returns_nil_without_world() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("g", super::create_guild_ref(&lua, 11).unwrap())
            .unwrap();
        let is_nil: bool = lua
            .load("return g:getRankByLevel(2) == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn guild_ref_unknown_method_returns_nil() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("g", super::create_guild_ref(&lua, 11).unwrap())
            .unwrap();
        // Fallback dispatcher returns a function that returns nil when called.
        let is_nil: bool = lua
            .load("return g:someUnknownMethod() == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn guild_ref_eq_same_id_is_equal() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("a", super::create_guild_ref(&lua, 5).unwrap())
            .unwrap();
        lua.globals()
            .set("b", super::create_guild_ref(&lua, 5).unwrap())
            .unwrap();
        let eq: bool = lua.load("return a == b").eval().unwrap();
        assert!(eq);
    }

    #[test]
    fn guild_ref_eq_different_ids_not_equal() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("a", super::create_guild_ref(&lua, 5).unwrap())
            .unwrap();
        lua.globals()
            .set("b", super::create_guild_ref(&lua, 6).unwrap())
            .unwrap();
        let eq: bool = lua.load("return a == b").eval().unwrap();
        assert!(!eq);
    }

    // ─────────────────────────────────────────────────────────────
    // Party ref metatable methods → defaults without world
    // ─────────────────────────────────────────────────────────────

    #[test]
    fn party_ref_get_id_returns_local_id() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("p", super::create_party_ref(&lua, 7).unwrap())
            .unwrap();
        let id: u32 = lua.load("return p:getId()").eval().unwrap();
        assert_eq!(id, 7);
    }

    #[test]
    fn party_ref_get_leader_returns_nil_without_world() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("p", super::create_party_ref(&lua, 7).unwrap())
            .unwrap();
        let is_nil: bool = lua.load("return p:getLeader() == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn party_ref_get_members_returns_empty_table_without_world() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("p", super::create_party_ref(&lua, 7).unwrap())
            .unwrap();
        let count: usize = lua.load("return #(p:getMembers())").eval().unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn party_ref_get_member_count_returns_zero_without_world() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("p", super::create_party_ref(&lua, 7).unwrap())
            .unwrap();
        let v: u32 = lua.load("return p:getMemberCount()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn party_ref_get_size_returns_zero_without_world() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("p", super::create_party_ref(&lua, 7).unwrap())
            .unwrap();
        let v: u32 = lua.load("return p:getSize()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn party_ref_get_unique_vocations_count_returns_zero_without_world() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("p", super::create_party_ref(&lua, 7).unwrap())
            .unwrap();
        let v: u32 = lua.load("return p:getUniqueVocationsCount()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn party_ref_is_shared_experience_active_false_without_world() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("p", super::create_party_ref(&lua, 7).unwrap())
            .unwrap();
        let v: bool = lua.load("return p:isSharedExperienceActive()").eval().unwrap();
        assert!(!v);
    }

    #[test]
    fn party_ref_is_shared_experience_enabled_false_without_world() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("p", super::create_party_ref(&lua, 7).unwrap())
            .unwrap();
        let v: bool = lua.load("return p:isSharedExperienceEnabled()").eval().unwrap();
        assert!(!v);
    }

    #[test]
    fn party_ref_is_member_returns_false_without_world() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("p", super::create_party_ref(&lua, 7).unwrap())
            .unwrap();
        let v: bool = lua.load("return p:isMember(123)").eval().unwrap();
        assert!(!v);
    }

    #[test]
    fn party_ref_is_member_invalid_arg_returns_false() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("p", super::create_party_ref(&lua, 7).unwrap())
            .unwrap();
        // String → party_player_id returns None → false
        let v: bool = lua.load("return p:isMember('hello')").eval().unwrap();
        assert!(!v);
    }

    #[test]
    fn party_ref_is_leader_returns_false_without_world() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("p", super::create_party_ref(&lua, 7).unwrap())
            .unwrap();
        let v: bool = lua.load("return p:isLeader(123)").eval().unwrap();
        assert!(!v);
    }

    #[test]
    fn party_ref_is_leader_invalid_arg_returns_false() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("p", super::create_party_ref(&lua, 7).unwrap())
            .unwrap();
        let v: bool = lua.load("return p:isLeader(nil)").eval().unwrap();
        assert!(!v);
    }

    #[test]
    fn party_ref_eq_same_id_is_equal() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("a", super::create_party_ref(&lua, 3).unwrap())
            .unwrap();
        lua.globals()
            .set("b", super::create_party_ref(&lua, 3).unwrap())
            .unwrap();
        let eq: bool = lua.load("return a == b").eval().unwrap();
        assert!(eq);
    }

    #[test]
    fn party_ref_eq_different_ids_not_equal() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("a", super::create_party_ref(&lua, 3).unwrap())
            .unwrap();
        lua.globals()
            .set("b", super::create_party_ref(&lua, 4).unwrap())
            .unwrap();
        let eq: bool = lua.load("return a == b").eval().unwrap();
        assert!(!eq);
    }

    #[test]
    fn party_ref_unknown_method_raises_error() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("p", super::create_party_ref(&lua, 7).unwrap())
            .unwrap();
        // Unknown methods return a function that errors when invoked
        // (mirrors C++ default behavior + warn log).
        let ok: bool = lua
            .load("local ok, _ = pcall(function() return p:totallyUnknownXYZ() end); return ok")
            .eval()
            .unwrap();
        assert!(!ok);
    }

    // ─────────────────────────────────────────────────────────────
    // party_player_id helper: indirect path coverage via ref methods
    // ─────────────────────────────────────────────────────────────

    #[test]
    fn party_ref_is_member_table_with_cid_returns_false_no_world() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("p", super::create_party_ref(&lua, 7).unwrap())
            .unwrap();
        // Table with _cid is a valid id → world lookup fails → false.
        let v: bool = lua
            .load("return p:isMember({_cid = 42})")
            .eval()
            .unwrap();
        assert!(!v);
    }

    #[test]
    fn party_ref_is_leader_integer_returns_false_no_world() {
        let lua = create_lua_state().unwrap();
        lua.globals()
            .set("p", super::create_party_ref(&lua, 7).unwrap())
            .unwrap();
        // Integer id resolves but world lookup fails → false.
        let v: bool = lua.load("return p:isLeader(42)").eval().unwrap();
        assert!(!v);
    }

    #[test]
    fn a_script_runs_a_party_from_the_invitation_to_the_end() {
        use crate::creatures::creature::Creature;
        use crate::creatures::player::Player;
        use crate::enums::creature::CreatureType;
        use crate::lua::world_bridge::{clear_world, set_world};

        let lua = create_lua_state().unwrap();
        let mut world = crate::game::game::GameWorld::default();
        for (id, level) in [(1, 60), (2, 90)] {
            let mut player = Player::new(id, id);
            player.level = level;
            world.players.insert(id, player);
            world.add_creature(Creature::new(id, format!("P{id}"), CreatureType::Player));
            lua.globals().set(format!("p{id}"), crate::lua::refs::LuaPlayerRef(id)).unwrap();
        }
        set_world(&mut world);
        let result = lua
            .load(
                "local party = Party(p1)
                assert(Party(p1) == nil)
                assert(party:addMember(p2) == false)
                assert(party:addInvite(p2) == true and party:getInviteeCount() == 1)
                assert(party:addInvite(p2) == false)
                assert(#party:getInvitees() == 1)
                assert(party:addMember(p2) == true and party:getInviteeCount() == 0)
                assert(party:getMinLevel() == 60 and party:getMaxLevel() == 90)
                assert(party:setLeader(p1) == false and party:setLeader(p2) == true)
                assert(party:setSharedExperience(true) and party:isSharedExperienceActive())
                assert(party:shareExperience(1000) == true)
                assert(party:removeMember(p1) == true)
                assert(party:disband() == nil and party:getMinLevel() == nil)",
            )
            .exec();
        clear_world();
        result.unwrap();
        assert!(world.parties.is_empty());
        assert!(world.players[&1].experience > 0 && world.players[&2].experience > 0);
    }
}
