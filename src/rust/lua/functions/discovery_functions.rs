//! Lua methods that came with protocol 15.30: the Cyclopedia map discovery,
//! Echo Wardens, the boss difficulty window and a few single packets.

use crate::game::discovery::ImprovedRespawnZone;
use crate::lua::world_bridge::{with_world, with_world_mut};
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send::{
    self, BossDifficultyWindow, DiscoveryData, DiscoveryDonation, DiscoveryMainArea,
};
use crate::utils::definitions::Position;
use mlua::prelude::*;

/// Send a packet to the player. False when it is not online.
fn send_to(player_id: u32, write: impl FnOnce(&mut OutputMessage)) -> bool {
    with_world(|world| {
        let online = world.players.contains_key(&player_id);
        if online {
            let mut msg = OutputMessage::new();
            write(&mut msg);
            world.send_raw(player_id, &msg);
        }
        online
    })
    .unwrap_or(false)
}

/// Values of a table in any order, as `lua_next` gives them to C++.
fn values<T: FromLua>(table: &LuaTable) -> LuaResult<Vec<T>> {
    table
        .pairs::<LuaValue, T>()
        .map(|pair| pair.map(|(_, value)| value))
        .collect()
}

/// Id of a creature given as an object of any of the creature classes.
fn creature_id(creature: &LuaValue) -> Option<u32> {
    match creature {
        LuaValue::UserData(object) => object
            .call_method::<u32>("getId", ())
            .ok()
            .filter(|&id| id != 0),
        LuaValue::Integer(id) => u32::try_from(*id).ok(),
        _ => None,
    }
}

fn boss_window(
    selected: u8,
    numbers: Vec<u32>,
    banners: Vec<String>,
    drawbacks: Vec<String>,
    benefits: Vec<String>,
) -> BossDifficultyWindow {
    let number = |index: usize| numbers.get(index).copied().unwrap_or(0);
    let mut banners = banners.into_iter();
    BossDifficultyWindow {
        selected,
        field1: number(0),
        field2: number(1) as u8,
        race_id: number(2) as u16,
        field4: number(3) as u16,
        group_highest: number(4) as u16,
        personal_highest: number(5) as u16,
        bad_luck: number(6),
        banners: std::array::from_fn(|_| banners.next().unwrap_or_default()),
        drawbacks,
        benefits,
    }
}

type Texts = Option<Vec<String>>;

/// Methods of `Player`; `id` takes the creature id out of the object.
pub fn add_player_methods<T, M>(methods: &mut M, id: fn(&T) -> u32)
where
    T: LuaUserData + 'static,
    M: LuaUserDataMethods<T>,
{
    // ── Echo Wardens ────────────────────────────────────────────────
    methods.add_method(
        "sendLeaderMonsterKilledBanner",
        move |_, this, args: (u16, u32)| {
            Ok(send_to(id(this), |msg| {
                send::send_banner_leader_monster(msg, args.0, args.1)
            }))
        },
    );
    methods.add_method("addLeaderMonsterKill", move |_, this, name: String| {
        let Some(monster) = crate::creatures::monster::monster::get_monster_type(&name) else {
            return Ok(false);
        };
        Ok(with_world_mut(|world| {
            world.add_warden_kill(
                id(this),
                &monster.name,
                monster.race_id,
                monster.bestiary_stars,
            )
        })
        .unwrap_or(false))
    });
    methods.add_method("hasKilledLeaderMonster", move |_, this, name: String| {
        Ok(with_world(|world| {
            world
                .players
                .get(&id(this))
                .is_some_and(|player| crate::game::echo_warden::has_killed_warden(player, &name))
        })
        .unwrap_or(false))
    });

    // ── Boss difficulty window ──────────────────────────────────────
    // (selected, numbers{}, banners{}, drawbacks{}, benefits{})
    methods.add_method(
        "sendBossDifficultySelection",
        move |_, this, args: (Option<u8>, Option<Vec<u32>>, Texts, Texts, Texts)| {
            let window = boss_window(
                args.0.unwrap_or(0),
                args.1.unwrap_or_default(),
                args.2.unwrap_or_default(),
                args.3.unwrap_or_default(),
                args.4.unwrap_or_default(),
            );
            Ok(send_to(id(this), |msg| {
                send::send_boss_difficulty_selection(msg, &window)
            }))
        },
    );

    // ── Cyclopedia map ──────────────────────────────────────────────
    // ({{areaId, status, progress}, ...}, {discovered}, {discoverable})
    methods.add_method(
        "sendDiscoveryData",
        move |_, this, (areas, discovered, discoverable): (LuaTable, LuaTable, LuaTable)| {
            let data = DiscoveryData {
                main_areas: values::<LuaTable>(&areas)?
                    .iter()
                    .map(|area| {
                        Ok(DiscoveryMainArea {
                            area_id: area.get(1)?,
                            status: area.get(2)?,
                            progress: area.get(3)?,
                        })
                    })
                    .collect::<LuaResult<_>>()?,
                discovered: values(&discovered)?,
                discoverable: values(&discoverable)?,
            };
            let sent = send_to(id(this), |msg| send::send_map_discovery_data(msg, &data));
            with_world_mut(|world| {
                if let Some(player) = world.players.get_mut(&id(this)) {
                    player.discovery = data;
                }
            });
            Ok(sent)
        },
    );
    methods.add_method(
        "sendDiscoveryCurrentArea",
        move |_, this, area: Option<u16>| {
            Ok(send_to(id(this), |msg| {
                send::send_map_current_area(msg, area.unwrap_or(0))
            }))
        },
    );
    methods.add_method(
        "sendDiscoveryExploring",
        move |_, this, area: Option<u16>| {
            Ok(send_to(id(this), |msg| {
                send::send_map_exploring_area(msg, area.unwrap_or(0))
            }))
        },
    );
    // (goal, {{areaId, improvedRespawnActive, donated}, ...})
    methods.add_method(
        "sendDiscoveryDonations",
        move |_, this, (goal, areas): (f64, LuaTable)| {
            let areas = values::<LuaTable>(&areas)?
                .iter()
                .map(|area| {
                    Ok(DiscoveryDonation {
                        area_id: area.get(1)?,
                        improved_respawn: area.get(2)?,
                        donated: area.get::<f64>(3)? as u64,
                    })
                })
                .collect::<LuaResult<Vec<_>>>()?;
            Ok(send_to(id(this), |msg| {
                send::send_map_donations(msg, goal as u64, &areas)
            }))
        },
    );
    // (subAreaId, active, poiTarget, {{x, y, z, state}, ...})
    methods.add_method(
        "sendDiscoveryArea",
        move |_,
              this,
              (area, active, target, points): (u16, Option<bool>, Option<u8>, LuaTable)| {
            let points = values::<LuaTable>(&points)?
                .iter()
                .map(|point| {
                    let position = Position::new(point.get(1)?, point.get(2)?, point.get(3)?);
                    Ok((position, point.get(4)?))
                })
                .collect::<LuaResult<Vec<(Position, u8)>>>()?;
            Ok(send_to(id(this), |msg| {
                let (active, target) = (active.unwrap_or(true), target.unwrap_or(7));
                send::send_map_discovery_area(msg, area, active, target, &points);
            }))
        },
    );

    // A small sample area around a position, for the `/discoverytest` command.
    methods.add_method(
        "sendCyclopediaDiscoveryTest",
        move |_,
              this,
              args: (
            Option<u16>,
            Option<u16>,
            Option<u16>,
            Option<u16>,
            Option<u8>,
        )| {
            let (main_area, area) = (args.0.unwrap_or(24), args.1.unwrap_or(28));
            let (x, y) = (args.2.unwrap_or(32369), args.3.unwrap_or(32214));
            let z = args.4.unwrap_or(7);
            let data = DiscoveryData {
                main_areas: vec![DiscoveryMainArea {
                    area_id: main_area,
                    status: 1,
                    progress: 14,
                }],
                discovered: Vec::new(),
                discoverable: vec![area],
            };
            let points: Vec<(Position, u8)> =
                [(0, 0), (2, 0), (-2, 0), (0, 2), (0, -2), (3, 3), (-3, -3)]
                    .iter()
                    .map(|&(dx, dy)| {
                        (
                            Position::new(x.wrapping_add_signed(dx), y.wrapping_add_signed(dy), z),
                            0,
                        )
                    })
                    .collect();
            Ok(send_to(id(this), |msg| {
                send::send_map_discovery_data(msg, &data);
                send::send_map_current_area(msg, area);
                send::send_map_discovery_area(msg, area, true, 7, &points);
            }))
        },
    );
    // The server does not unlock titles by itself yet, so there is nothing to run.
    methods.add_method("checkNewTitles", |_, _, ()| Ok(true));

    // ── Single packets ──────────────────────────────────────────────
    methods.add_method(
        "sendCreatureSquare",
        move |_, this, (creature, mark, weapon): (LuaValue, Option<u8>, Option<u8>)| {
            let Some(target) = creature_id(&creature) else {
                return Ok(false);
            };
            Ok(send_to(id(this), |msg| {
                send::send_creature_mark(msg, target, mark.unwrap_or(0), weapon);
            }))
        },
    );
    methods.add_method(
        "sendHirelingNameChange",
        move |_, this, args: (Option<u32>, Option<u32>)| {
            Ok(send_to(id(this), |msg| {
                send::send_hireling_name_change(msg, args.0.unwrap_or(0), args.1.unwrap_or(0));
            }))
        },
    );
}

/// `monster:applyEchoWarden(healthMultiplier[, attackMultiplier = 1.0])`
pub fn add_monster_methods<T, M>(methods: &mut M, id: fn(&T) -> u32)
where
    T: LuaUserData + 'static,
    M: LuaUserDataMethods<T>,
{
    methods.add_method(
        "applyEchoWarden",
        move |_, this, args: (f32, Option<f32>)| {
            let monster_id = id(this);
            let position = with_world_mut(|world| {
                world
                    .apply_echo_warden(monster_id, args.0, args.1.unwrap_or(1.0))
                    .then(|| world.creatures[&monster_id].position)
            })
            .flatten();
            if let Some(position) = position {
                crate::lua::refs::broadcast_creature_icon(monster_id, position);
            }
            Ok(position.is_some())
        },
    );
}

/// `Game.setImprovedRespawnZones({{x1, y1, x2, y2}, ...})` replaces them all.
pub fn register_game_functions(lua: &Lua, game: &LuaTable) -> LuaResult<()> {
    game.set(
        "setImprovedRespawnZones",
        lua.create_function(|_, zones: LuaTable| {
            let zones = values::<LuaTable>(&zones)?
                .iter()
                .map(|zone| {
                    Ok(ImprovedRespawnZone {
                        from: (zone.get(1)?, zone.get(2)?),
                        to: (zone.get(3)?, zone.get(4)?),
                    })
                })
                .collect::<LuaResult<Vec<_>>>()?;
            with_world_mut(|world| world.improved_respawn_zones = zones);
            Ok(true)
        })?,
    )
}
