//! Lua bindings for NPC class and NpcType configuration.
//!
//! NpcType: tabela global com metodos getter/setter (outfit, name, health, etc.)
//! usados por register_npc_type.lua e revscriptsys.lua (createFunctions).
//!
//! Shop: classe auxiliar para configurar itens de loja de NPCs.
//!
//! Npc: userdata de instancia com metodos chamados pelo npclib (say, turnToCreature, etc.)

use crate::creatures::npc::npc::Npc;
use mlua::prelude::*;

pub fn register_npc(lua: &Lua) -> LuaResult<()> {
    // Ordem importa: NpcType e Shop antes do Npc (scripts dependem)
    register_npc_type_class(lua)?;
    register_shop_class(lua)?;
    register_npc_instance(lua)?;
    register_npc_constructor(lua)?;
    Ok(())
}

// ── NpcType global ─────────────────────────────────────────────────────────
// Todos os setters aceitam LuaValue e funcionam como getter/setter.
// revscriptsys.lua cria wrappers getName()/setName() que chamam name(self)
// sem segundo argumento — por isso val precisa ser Option/LuaValue.
fn register_npc_type_class(lua: &Lua) -> LuaResult<()> {
    let nt = lua.create_table()?;

    // Default register — copia campos do mask para self.
    // register_npc_type.lua sobrescreve com parsers individuais.
    nt.set(
        "register",
        lua.create_function(|_, (this, mask): (LuaTable, Option<LuaTable>)| {
            if let Some(data) = mask {
                for pair in data.pairs::<LuaValue, LuaValue>() {
                    if let Ok((k, v)) = pair {
                        let _ = this.raw_set(k, v);
                    }
                }
            }
            Ok(true)
        })?,
    )?;

    // ── Getter/setter methods ──
    // Padrao: se val == nil -> retorna valor armazenado (getter)
    //         se val != nil -> armazena valor (setter)

    // name: campo especial com fallback para _name (set em createNpcType)
    nt.set(
        "name",
        lua.create_function(|_, (this, val): (LuaTable, LuaValue)| {
            if val == LuaNil {
                Ok(this
                    .raw_get::<LuaValue>("name")
                    .or_else(|_| this.raw_get::<LuaValue>("_name"))
                    .unwrap_or(LuaNil))
            } else {
                this.raw_set("name", val)?;
                Ok(LuaNil)
            }
        })?,
    )?;

    // getName dedicado (antes de createFunctions sobrescrever)
    nt.set(
        "getName",
        lua.create_function(|_, this: LuaTable| {
            let name: String = this
                .raw_get::<String>("name")
                .or_else(|_| this.raw_get::<String>("_name"))
                .unwrap_or_default();
            Ok(name)
        })?,
    )?;

    // Macro-like pattern para setters simples (1 campo, 1 valor)
    // IMPORTANTE: field_name usa prefixo "_" para nao sobrescrever o metodo
    // quando o setter e chamado (ex: npcType:speechBubble(val) armazena em _speechBubble)
    let simple_setters: Vec<(&str, &str)> = vec![
        ("nameDescription", "_nameDescription"),
        ("health", "_health"),
        ("maxHealth", "_maxHealth"),
        ("baseSpeed", "_baseSpeed"),
        ("walkInterval", "_walkInterval"),
        ("walkRadius", "_walkRadius"),
        ("race", "_race"),
        ("floorChange", "_floorChange"),
        ("canPushCreatures", "_canPushCreatures"),
        ("canPushItems", "_canPushItems"),
        ("isPushable", "_isPushable"),
        ("speechBubble", "_speechBubble"),
        ("respawnTypePeriod", "_respawnTypePeriod"),
        ("respawnTypeIsUnderground", "_respawnTypeIsUnderground"),
        ("soundSpeedTicks", "_soundSpeedTicks"),
        ("soundChance", "_soundChance"),
        ("currency", "_currency"),
    ];
    for (method_name, field_name) in simple_setters {
        let field = field_name.to_string();
        nt.set(
            method_name,
            lua.create_function(move |_, (this, val): (LuaTable, LuaValue)| {
                if val == LuaNil {
                    Ok(this.raw_get::<LuaValue>(field.as_str()).unwrap_or(LuaNil))
                } else {
                    this.raw_set(field.as_str(), val)?;
                    Ok(LuaNil)
                }
            })?,
        )?;
    }

    // outfit: getter/setter (valor e uma tabela)
    nt.set(
        "outfit",
        lua.create_function(|_, (this, val): (LuaTable, LuaValue)| {
            if val == LuaNil {
                Ok(this.raw_get::<LuaValue>("outfit").unwrap_or(LuaNil))
            } else {
                this.raw_set("outfit", val)?;
                Ok(LuaNil)
            }
        })?,
    )?;

    // light(color, level): multi-arg setter, getter retorna nil
    nt.set(
        "light",
        lua.create_function(|_, (this, color, level): (LuaTable, LuaValue, LuaValue)| {
            if color == LuaNil && level == LuaNil {
                // Getter — retorna tabela com color/level
                let c = this.raw_get::<LuaValue>("lightColor").unwrap_or(LuaNil);
                let l = this.raw_get::<LuaValue>("lightLevel").unwrap_or(LuaNil);
                // Se chamado sem args, retorna primeiro valor
                if c != LuaNil {
                    return Ok(c);
                }
                return Ok(l);
            }
            this.raw_set("lightColor", color)?;
            this.raw_set("lightLevel", level)?;
            Ok(LuaNil)
        })?,
    )?;

    // ── Metodos acumuladores (prefixo "add" — excluidos do createFunctions) ──

    nt.set(
        "addSound",
        lua.create_function(|lua, (this, sound_id): (LuaTable, LuaValue)| {
            let sounds: LuaTable = this
                .raw_get::<LuaTable>("_sounds")
                .unwrap_or_else(|_| lua.create_table().unwrap());
            sounds.raw_set(sounds.raw_len() + 1, sound_id)?;
            this.raw_set("_sounds", sounds)?;
            Ok(())
        })?,
    )?;

    nt.set(
        "addVoice",
        lua.create_function(
            |lua,
             (this, text, interval, chance, yell): (
                LuaTable,
                LuaValue,
                LuaValue,
                LuaValue,
                LuaValue,
            )| {
                let voices: LuaTable = this
                    .raw_get::<LuaTable>("_voices")
                    .unwrap_or_else(|_| lua.create_table().unwrap());
                let v = lua.create_table()?;
                v.set("text", text)?;
                v.set("interval", interval)?;
                v.set("chance", chance)?;
                v.set("yell", yell)?;
                voices.raw_set(voices.raw_len() + 1, v)?;
                this.raw_set("_voices", voices)?;
                Ok(())
            },
        )?,
    )?;

    nt.set(
        "registerEvent",
        lua.create_function(|lua, (this, evt): (LuaTable, LuaValue)| {
            if evt == LuaNil {
                return Ok(());
            }
            let events: LuaTable = this
                .raw_get::<LuaTable>("_events")
                .unwrap_or_else(|_| lua.create_table().unwrap());
            events.raw_set(events.raw_len() + 1, evt)?;
            this.raw_set("_events", events)?;
            Ok(())
        })?,
    )?;

    nt.set(
        "addShopItem",
        lua.create_function(|lua, (this, shop_item): (LuaTable, LuaTable)| {
            let items: LuaTable = this
                .raw_get::<LuaTable>("_shopItems")
                .unwrap_or_else(|_| lua.create_table().unwrap());
            items.raw_set(items.raw_len() + 1, shop_item)?;
            this.raw_set("_shopItems", items)?;
            Ok(())
        })?,
    )?;

    // ── NpcType getter/setter methods (less common but used by some scripts) ──
    // addDialogOptions — stores dialog data on NpcType table
    nt.set(
        "addDialogOptions",
        lua.create_function(|lua, (this, options): (LuaTable, LuaValue)| {
            let dialogs: LuaTable = this
                .raw_get::<LuaTable>("_dialogOptions")
                .unwrap_or_else(|_| lua.create_table().unwrap());
            dialogs.raw_set(dialogs.raw_len() + 1, options)?;
            this.raw_set("_dialogOptions", dialogs)?;
            Ok(LuaNil)
        })?,
    )?;
    // attack — getter/setter for attack config
    nt.set(
        "attack",
        lua.create_function(|_, (this, val): (LuaTable, LuaValue)| {
            if val == LuaNil {
                Ok(this.raw_get::<LuaValue>("_attack").unwrap_or(LuaNil))
            } else {
                this.raw_set("_attack", val)?;
                Ok(LuaNil)
            }
        })?,
    )?;
    // setDescription — stores description on NpcType table
    nt.set(
        "setDescription",
        lua.create_function(|_, (this, desc): (LuaTable, LuaValue)| {
            this.raw_set("_description", desc)?;
            Ok(LuaNil)
        })?,
    )?;
    // range — getter/setter for interaction range
    nt.set(
        "range",
        lua.create_function(|_, (this, val): (LuaTable, LuaValue)| {
            if val == LuaNil {
                Ok(this.raw_get::<LuaValue>("_range").unwrap_or(LuaNil))
            } else {
                this.raw_set("_range", val)?;
                Ok(LuaNil)
            }
        })?,
    )?;
    // time — getter/setter for time-based availability
    nt.set(
        "time",
        lua.create_function(|_, (this, val): (LuaTable, LuaValue)| {
            if val == LuaNil {
                Ok(this.raw_get::<LuaValue>("_time").unwrap_or(LuaNil))
            } else {
                this.raw_set("_time", val)?;
                Ok(LuaNil)
            }
        })?,
    )?;

    // Registrar como global
    lua.globals().set("NpcType", nt)?;

    // Metatable em __class_metatables para rawgetmetatable("NpcType")
    let class_reg: LuaTable = lua.named_registry_value("__class_metatables")?;
    let ntype_mt = lua.create_table()?;
    ntype_mt.set("__index", ntype_mt.clone())?;
    class_reg.set("NpcType", ntype_mt)?;

    Ok(())
}

// ── Shop class ─────────────────────────────────────────────────────────────
// Shop() retorna tabela com setters; register_npc_type.lua usa para shop items.
fn register_shop_class(lua: &Lua) -> LuaResult<()> {
    let shop_class = lua.create_table()?;
    let shop_meta = lua.create_table()?;
    shop_meta.set(
        "__call",
        lua.create_function(|lua, _args: mlua::Variadic<LuaValue>| {
            let s = lua.create_table()?;

            s.set(
                "setNameItem",
                lua.create_function(|_, (t, v): (LuaTable, LuaValue)| {
                    t.raw_set("itemName", v)?;
                    Ok(())
                })?,
            )?;

            s.set(
                "setId",
                lua.create_function(|_, (t, v): (LuaTable, LuaValue)| {
                    t.raw_set("clientId", v)?;
                    Ok(())
                })?,
            )?;

            s.set(
                "setCount",
                lua.create_function(|_, (t, v): (LuaTable, LuaValue)| {
                    t.raw_set("subType", v)?;
                    Ok(())
                })?,
            )?;

            s.set(
                "setBuyPrice",
                lua.create_function(|_, (t, v): (LuaTable, LuaValue)| {
                    t.raw_set("buyPrice", v)?;
                    Ok(())
                })?,
            )?;

            s.set(
                "setSellPrice",
                lua.create_function(|_, (t, v): (LuaTable, LuaValue)| {
                    t.raw_set("sellPrice", v)?;
                    Ok(())
                })?,
            )?;

            s.set(
                "setStorageKey",
                lua.create_function(|_, (t, v): (LuaTable, LuaValue)| {
                    t.raw_set("storageKey", v)?;
                    Ok(())
                })?,
            )?;

            s.set(
                "setStorageValue",
                lua.create_function(|_, (t, v): (LuaTable, LuaValue)| {
                    t.raw_set("storageValue", v)?;
                    Ok(())
                })?,
            )?;

            s.set(
                "addChildShop",
                lua.create_function(|lua, (t, child): (LuaTable, LuaTable)| {
                    let children: LuaTable = t
                        .raw_get::<LuaTable>("_children")
                        .unwrap_or_else(|_| lua.create_table().unwrap());
                    children.raw_set(children.raw_len() + 1, child)?;
                    t.raw_set("_children", children)?;
                    Ok(())
                })?,
            )?;

            Ok(s)
        })?,
    )?;
    shop_class.set_metatable(Some(shop_meta));
    lua.globals().set("Shop", shop_class)?;
    Ok(())
}

// ── Npc userdata (metodos de instancia) ────────────────────────────────────
fn register_npc_instance(lua: &Lua) -> LuaResult<()> {
    lua.register_userdata_type::<Npc>(|reg| {
        reg.add_method("getId", |_, npc, ()| Ok(npc.creature_id));
        reg.add_method("getName", |_, npc, ()| Ok(npc.type_name.clone()));
        reg.add_method("getType", |_, npc, ()| Ok(npc.type_name.clone()));
        reg.add_method("getSpawnPosition", |lua, npc, ()| {
            let pos = lua.create_table()?;
            pos.set("x", npc.spawn_position.x)?;
            pos.set("y", npc.spawn_position.y)?;
            pos.set("z", npc.spawn_position.z)?;
            Ok(pos)
        });
        reg.add_method("getPosition", |lua, npc, ()| {
            let pos = lua.create_table()?;
            pos.set("x", npc.spawn_position.x)?;
            pos.set("y", npc.spawn_position.y)?;
            pos.set("z", npc.spawn_position.z)?;
            Ok(pos)
        });
        reg.add_method("getFocus", |_, npc, ()| Ok(npc.focus_creature));
        reg.add_method("getShopItemCount", |_, npc, ()| Ok(npc.shop_items.len()));

        // Metodos de interacao NPC-Player (usados pelo npclib)
        // C++: Npc::say(text, talkType, target?) -> Spectators::find with
        // Map::maxClientViewportX/Y (default 8x6 → 9x7 visible) for normal
        // talk, but YELL uses a 18-tile radius (Map::maxViewportX*2).
        reg.add_method("say", |_, npc, args: mlua::Variadic<LuaValue>| {
            use crate::lua::world_bridge::with_world_mut;

            let text = args
                .first()
                .and_then(|v| match v {
                    LuaValue::String(s) => s.to_str().ok().map(|s| s.to_string()),
                    _ => None,
                })
                .unwrap_or_default();

            // Bug fix: previously hardcoded TALKTYPE_NPC (0x0E) and ignored the
            // optional messageType / target args — Lua scripts using TALKTYPE_
            // _MONSTER_YELL or private NPC channels were silently downgraded.
            let speak_type = args
                .get(1)
                .and_then(|v| match v {
                    LuaValue::Integer(n) => Some(*n as u8),
                    LuaValue::Number(n) => Some(*n as u8),
                    _ => None,
                })
                .unwrap_or(0x0E); // TALKTYPE_NPC default

            let _target_id = args.get(2).and_then(|v| match v {
                LuaValue::Integer(n) => Some(*n as u32),
                LuaValue::Number(n) => Some(*n as u32),
                _ => None,
            });

            // YELL range: 18 tiles (C++ Map::maxViewportX = 8 * 2 = 16+; clamps
            // around 18). Normal NPC talk = 9x7 viewport.
            const TALKTYPE_MONSTER_YELL: u8 = 0x18;
            let (range_x, range_y) = if speak_type == TALKTYPE_MONSTER_YELL {
                (18, 18)
            } else {
                (9, 7)
            };

            let cid = npc.creature_id;
            let name = npc.type_name.clone();
            with_world_mut(|w| {
                if let Some(cr) = w.creatures.get(&cid) {
                    let pos = cr.position;
                    w.broadcast_in_range(
                        &pos,
                        range_x,
                        range_y,
                        crate::game::game::WorldToPlayerMessage::CreatureSay {
                            creature_id: cid,
                            name: name.clone(),
                            level: 0,
                            speak_type,
                            position: pos,
                            text: text.clone(),
                        },
                    );
                }
            });
            Ok(())
        });
        reg.add_method("isInteractingWithPlayer", |_, npc, player: LuaValue| {
            let player_id = match &player {
                LuaValue::Integer(n) => Some(*n as u32),
                LuaValue::Number(n) => Some(*n as u32),
                _ => None,
            };
            Ok(player_id
                .map(|pid| npc.player_interactions.contains_key(&pid))
                .unwrap_or(false))
        });
        reg.add_method_mut(
            "setPlayerInteraction",
            |_, npc, (player, event): (LuaValue, LuaValue)| {
                let player_id = match &player {
                    LuaValue::Integer(n) => Some(*n as u32),
                    LuaValue::Number(n) => Some(*n as u32),
                    _ => None,
                };
                let topic = match &event {
                    LuaValue::Integer(n) => *n as u16,
                    LuaValue::Number(n) => *n as u16,
                    _ => 0,
                };
                if let Some(pid) = player_id {
                    npc.set_player_interaction(pid, topic);
                }
                Ok(())
            },
        );
        reg.add_method_mut("removePlayerInteraction", |_, npc, player: LuaValue| {
            let player_id = match &player {
                LuaValue::Integer(n) => Some(*n as u32),
                LuaValue::Number(n) => Some(*n as u32),
                _ => None,
            };
            if let Some(pid) = player_id {
                npc.remove_player_interaction(pid);
            }
            Ok(())
        });
        // turnToCreature — calculate direction toward creature and broadcast turn.
        // Mirrors C++ Creature::turnToCreature (creature.cpp:1755).
        // Bug fix: previously the calculated `_dir` was discarded (dead code)
        // and no broadcast was issued, so NPC never visibly turned to face the
        // player.
        reg.add_method_mut(
            "turnToCreature",
            |_, npc, (creature_arg, _complete): (LuaValue, Option<bool>)| {
                use crate::lua::world_bridge::{with_world, with_world_mut};
                use crate::utils::definitions::Direction;

                // Extract target position from creature userdata, table, or id.
                let target_pos = match &creature_arg {
                    LuaValue::Table(t) => Some(crate::utils::definitions::Position::new(
                        t.get::<u16>("x").unwrap_or(0),
                        t.get::<u16>("y").unwrap_or(0),
                        t.get::<u8>("z").unwrap_or(7),
                    )),
                    _ => {
                        let cid = match &creature_arg {
                            LuaValue::Integer(n) => Some(*n as u32),
                            LuaValue::Number(n) => Some(*n as u32),
                            _ => None,
                        };
                        cid.and_then(|id| {
                            with_world(|w| w.creatures.get(&id).map(|c| c.position)).flatten()
                        })
                    }
                };

                let Some(target) = target_pos else {
                    return Ok(true);
                };

                let npc_pos = npc.current_position;
                // C++: dx = Position::getOffsetX(position, creaturePos) = pos.x - creaturePos.x.
                let dx = npc_pos.x as i32 - target.x as i32;
                let dy = npc_pos.y as i32 - target.y as i32;
                if dx == 0 && dy == 0 {
                    return Ok(true);
                }

                // C++ Creature::turnToCreature: tan = dy / dx (with dx==0 → 10).
                let tan = if dx != 0 {
                    dy as f32 / dx as f32
                } else {
                    10.0
                };
                let dir = if tan.abs() < 1.0 {
                    if dx > 0 {
                        Direction::West
                    } else {
                        Direction::East
                    }
                } else if dy > 0 {
                    Direction::North
                } else {
                    Direction::South
                };

                let cid = npc.creature_id;
                // Apply direction to underlying Creature (Npc struct itself does
                // not own direction — the shared Creature in world.creatures does).
                with_world_mut(|w| {
                    if let Some(creature) = w.creatures.get_mut(&cid) {
                        creature.direction = dir;
                    }
                    // Broadcast 0x6D CreatureTurn to spectators in 9x7 range.
                    w.broadcast_in_range(
                        &npc_pos,
                        9,
                        7,
                        crate::game::game::WorldToPlayerMessage::CreatureTurn {
                            creature_id: cid,
                            position: npc_pos,
                            direction: dir,
                            stack_pos: 1,
                        },
                    );
                });
                Ok(true)
            },
        );
        reg.add_method("isMerchant", |_, npc, ()| Ok(!npc.shop_items.is_empty()));
        reg.add_method(
            "isInTalkRange",
            |_, npc, (pos_arg, range): (LuaValue, Option<u32>)| {
                let range = range.unwrap_or(4);
                let target_pos = match pos_arg {
                    LuaValue::Table(t) => crate::utils::definitions::Position::new(
                        t.get::<u16>("x").unwrap_or(0),
                        t.get::<u16>("y").unwrap_or(0),
                        t.get::<u8>("z").unwrap_or(7),
                    ),
                    _ => return Ok(true),
                };
                let npc_pos = npc.current_position;
                if npc_pos.z != target_pos.z {
                    return Ok(false);
                }
                let dx = (npc_pos.x as i32 - target_pos.x as i32).unsigned_abs();
                let dy = (npc_pos.y as i32 - target_pos.y as i32).unsigned_abs();
                Ok(dx <= range && dy <= range)
            },
        );
        // openShopWindow — delegates to world via LuaNpcRef (this path rarely used)
        reg.add_method("openShopWindow", |_, npc, _player: LuaValue| {
            tracing::debug!("[Npc:openShopWindow] npc={} (direct Npc userdata path)", npc.creature_id);
            Ok(())
        });
        // closeShopWindow — delegates to world via LuaNpcRef
        reg.add_method("closeShopWindow", |_, npc, _player: LuaValue| {
            tracing::debug!("[Npc:closeShopWindow] npc={}", npc.creature_id);
            Ok(())
        });
        // sellItem — handled by NPC shop system via LuaNpcRef
        reg.add_method("sellItem", |_, _npc, _args: mlua::Variadic<LuaValue>| {
            Ok(true)
        });
        // openShopWindowTable — Lua table-based shop (delegates to LuaNpcRef)
        reg.add_method(
            "openShopWindowTable",
            |_, npc, (_player, _items): (LuaValue, LuaValue)| {
                tracing::debug!("[Npc:openShopWindowTable] npc={}", npc.creature_id);
                Ok(())
            },
        );
        reg.add_method("getCurrency", |_, npc, ()| {
            Ok(npc
                .get_shop()
                .map(|s| s.currency_id as u32)
                .unwrap_or(0))
        });
        reg.add_method_mut("setSpeechBubble", |_, npc, bubble: u8| {
            npc.speech_bubble = bubble;
            Ok(())
        });
        reg.add_method("getSpeechBubble", |_, npc, ()| Ok(npc.speech_bubble));
        reg.add_method_mut("setMasterPos", |_, npc, pos_arg: LuaValue| {
            let pos = match pos_arg {
                LuaValue::Table(t) => crate::utils::definitions::Position::new(
                    t.get::<u16>("x").unwrap_or(0),
                    t.get::<u16>("y").unwrap_or(0),
                    t.get::<u8>("z").unwrap_or(7),
                ),
                _ => return Ok(()),
            };
            npc.master_pos = pos;
            npc.spawn_position = pos;
            Ok(())
        });
    })?;

    // Metatable em __class_metatables para rawgetmetatable("Npc")
    let class_reg: LuaTable = lua.named_registry_value("__class_metatables")?;
    let npc_mt = lua.create_table()?;
    npc_mt.set("__index", npc_mt.clone())?;
    class_reg.set("Npc", npc_mt)?;

    Ok(())
}

// ── Npc() constructor + static methods ─────────────────────────────────────
fn register_npc_constructor(lua: &Lua) -> LuaResult<()> {
    let npc_meta = lua.create_table()?;
    npc_meta.set(
        "__call",
        lua.create_function(|lua, (_self, id): (LuaValue, LuaValue)| {
            use crate::lua::world_bridge::with_world;
            let cid = match id {
                LuaValue::Integer(i) => Some(i as u32),
                LuaValue::Number(n) => Some(n as u32),
                _ => None,
            };
            if let Some(cid) = cid {
                let is_npc = with_world(|w| w.npcs.contains_key(&cid)).unwrap_or(false);
                if is_npc {
                    return Ok(LuaValue::UserData(
                        lua.create_userdata(crate::lua::refs::LuaNpcRef(cid))?,
                    ));
                }
            }
            Ok(LuaNil)
        })?,
    )?;
    npc_meta.set(
        "__index",
        lua.create_function(|lua, (_self, _key): (LuaValue, String)| {
            Ok(lua
                .create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(LuaNil))?
                .into_lua(lua)?)
        })?,
    )?;

    let npc_table = lua.create_table()?;
    npc_table.set(
        "getById",
        lua.create_function(|lua, id: u32| {
            use crate::lua::world_bridge::with_world;
            let is_npc = with_world(|w| w.npcs.contains_key(&id)).unwrap_or(false);
            if is_npc {
                Ok(LuaValue::UserData(
                    lua.create_userdata(crate::lua::refs::LuaNpcRef(id))?,
                ))
            } else {
                Ok(LuaNil)
            }
        })?,
    )?;
    npc_table.set(
        "getByName",
        lua.create_function(|lua, name: String| {
            use crate::lua::world_bridge::with_world;
            let id = with_world(|w| {
                w.creatures
                    .iter()
                    .find(|(id, c)| c.name.eq_ignore_ascii_case(&name) && w.npcs.contains_key(id))
                    .map(|(&id, _)| id)
            })
            .flatten();
            if let Some(id) = id {
                Ok(LuaValue::UserData(
                    lua.create_userdata(crate::lua::refs::LuaNpcRef(id))?,
                ))
            } else {
                Ok(LuaNil)
            }
        })?,
    )?;
    npc_table.set_metatable(Some(npc_meta));
    lua.globals().set("Npc", npc_table)?;

    Ok(())
}

// ════════════════════════════════════════════════════════════════════════════════
// Tests — Fase 9e: unit tests Npc + NpcType bindings (sem GameWorld populado)
// ════════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use crate::lua::environment::create_lua_state;
    use mlua::{Table as LuaTable, Value as LuaValue};

    #[test]
    fn npc_global_is_table() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return type(Npc) == 'table'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn npctype_global_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return type(NpcType) == 'table'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn shop_global_exists() {
        let lua = create_lua_state().unwrap();
        // Shop class is registered for NPC shop config.
        let v: bool = lua
            .load("return Shop ~= nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn npc_get_by_id_no_world_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Npc.getById(1) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn npc_get_by_name_no_world_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Npc.getByName('Bob') == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn npctype_register_copies_mask_fields() {
        // NpcType.register(this, mask) raw_sets mask fields onto this.
        let lua = create_lua_state().unwrap();
        let (a, b): (i32, String) = lua
            .load(
                r#"
                local nt = {}
                NpcType.register(nt, {foo = 42, bar = "hello"})
                return nt.foo, nt.bar
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(a, 42);
        assert_eq!(b, "hello");
    }

    #[test]
    fn npctype_name_getter_setter_roundtrip() {
        let lua = create_lua_state().unwrap();
        let v: String = lua
            .load(
                r#"
                local nt = {}
                NpcType.name(nt, "Goblin")
                return NpcType.name(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, "Goblin");
    }

    #[test]
    fn npctype_get_name_with_underscore_fallback() {
        let lua = create_lua_state().unwrap();
        // getName falls back to _name if name not set.
        let v: String = lua
            .load(
                r#"
                local nt = {_name = "Fallback"}
                return NpcType.getName(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, "Fallback");
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9h additions — NpcType simple setters/getters, Shop class, helpers
    // ════════════════════════════════════════════════════════════════════════

    // ── NpcType.register edge cases ─────────────────────────────────────────

    #[test]
    fn npctype_register_with_nil_mask_returns_true() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                local nt = {}
                return NpcType.register(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn npctype_register_with_empty_table_returns_true() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                local nt = {}
                return NpcType.register(nt, {})
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn npctype_register_overwrites_existing_keys() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local nt = {x = 1}
                NpcType.register(nt, {x = 99})
                return nt.x
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 99);
    }

    // ── NpcType.name getter empty when no _name ─────────────────────────────

    #[test]
    fn npctype_name_getter_returns_nil_when_unset() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                local nt = {}
                return NpcType.name(nt) == nil
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn npctype_get_name_returns_empty_when_unset() {
        let lua = create_lua_state().unwrap();
        let v: String = lua
            .load(
                r#"
                local nt = {}
                return NpcType.getName(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, "");
    }

    #[test]
    fn npctype_name_prefers_name_over_underscore_name() {
        let lua = create_lua_state().unwrap();
        let v: String = lua
            .load(
                r#"
                local nt = {name = "Primary", _name = "Fallback"}
                return NpcType.name(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, "Primary");
    }

    // ── NpcType simple setters: round-trip getter/setter on prefixed field ──

    #[test]
    fn npctype_health_round_trip() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local nt = {}
                NpcType.health(nt, 250)
                return NpcType.health(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 250);
    }

    #[test]
    fn npctype_max_health_round_trip() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local nt = {}
                NpcType.maxHealth(nt, 500)
                return NpcType.maxHealth(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 500);
    }

    #[test]
    fn npctype_base_speed_round_trip() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local nt = {}
                NpcType.baseSpeed(nt, 200)
                return NpcType.baseSpeed(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 200);
    }

    #[test]
    fn npctype_walk_interval_round_trip() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local nt = {}
                NpcType.walkInterval(nt, 1500)
                return NpcType.walkInterval(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 1500);
    }

    #[test]
    fn npctype_walk_radius_round_trip() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local nt = {}
                NpcType.walkRadius(nt, 4)
                return NpcType.walkRadius(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 4);
    }

    #[test]
    fn npctype_race_round_trip() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local nt = {}
                NpcType.race(nt, 3)
                return NpcType.race(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 3);
    }

    #[test]
    fn npctype_floor_change_bool_round_trip() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                local nt = {}
                NpcType.floorChange(nt, true)
                return NpcType.floorChange(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn npctype_can_push_creatures_bool_round_trip() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                local nt = {}
                NpcType.canPushCreatures(nt, true)
                return NpcType.canPushCreatures(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn npctype_can_push_items_round_trip() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                local nt = {}
                NpcType.canPushItems(nt, false)
                return NpcType.canPushItems(nt) == false
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn npctype_is_pushable_round_trip() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                local nt = {}
                NpcType.isPushable(nt, true)
                return NpcType.isPushable(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn npctype_speech_bubble_round_trip() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local nt = {}
                NpcType.speechBubble(nt, 2)
                return NpcType.speechBubble(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 2);
    }

    #[test]
    fn npctype_respawn_type_period_round_trip() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local nt = {}
                NpcType.respawnTypePeriod(nt, 600)
                return NpcType.respawnTypePeriod(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 600);
    }

    #[test]
    fn npctype_respawn_type_is_underground_round_trip() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                local nt = {}
                NpcType.respawnTypeIsUnderground(nt, true)
                return NpcType.respawnTypeIsUnderground(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn npctype_sound_speed_ticks_round_trip() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local nt = {}
                NpcType.soundSpeedTicks(nt, 2000)
                return NpcType.soundSpeedTicks(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 2000);
    }

    #[test]
    fn npctype_sound_chance_round_trip() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local nt = {}
                NpcType.soundChance(nt, 75)
                return NpcType.soundChance(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 75);
    }

    #[test]
    fn npctype_currency_round_trip() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local nt = {}
                NpcType.currency(nt, 3031)
                return NpcType.currency(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 3031);
    }

    #[test]
    fn npctype_name_description_round_trip() {
        let lua = create_lua_state().unwrap();
        let v: String = lua
            .load(
                r#"
                local nt = {}
                NpcType.nameDescription(nt, "a friendly trader")
                return NpcType.nameDescription(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, "a friendly trader");
    }

    #[test]
    fn npctype_simple_setter_returns_nil_after_set() {
        // Setter call returns nil per impl — distinguishes from getter.
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                local nt = {}
                local ret = NpcType.health(nt, 100)
                return ret == nil
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn npctype_simple_getter_returns_nil_when_unset() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                local nt = {}
                return NpcType.health(nt) == nil
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn npctype_simple_setters_use_underscore_prefix_field() {
        // Setter stores in _health, NOT health (so calling NpcType.health stays callable)
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local nt = {}
                NpcType.health(nt, 75)
                return nt._health
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 75);
    }

    // ── NpcType.outfit (table getter/setter) ────────────────────────────────

    #[test]
    fn npctype_outfit_round_trip() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local nt = {}
                NpcType.outfit(nt, {lookType = 130, lookHead = 0})
                local r = NpcType.outfit(nt)
                return r.lookType
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 130);
    }

    #[test]
    fn npctype_outfit_getter_returns_nil_when_unset() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                local nt = {}
                return NpcType.outfit(nt) == nil
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    // ── NpcType.light (multi-arg) ───────────────────────────────────────────

    #[test]
    fn npctype_light_setter_stores_color_and_level() {
        let lua = create_lua_state().unwrap();
        let (c, l): (i32, i32) = lua
            .load(
                r#"
                local nt = {}
                NpcType.light(nt, 215, 7)
                return nt.lightColor, nt.lightLevel
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(c, 215);
        assert_eq!(l, 7);
    }

    #[test]
    fn npctype_light_getter_no_args_returns_color_when_set() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local nt = {}
                NpcType.light(nt, 100, 5)
                return NpcType.light(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 100);
    }

    #[test]
    fn npctype_light_getter_no_args_no_set_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                local nt = {}
                return NpcType.light(nt) == nil
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    // ── NpcType accumulators: addSound, addVoice, registerEvent, addShopItem

    #[test]
    fn npctype_add_sound_appends() {
        let lua = create_lua_state().unwrap();
        let n: i32 = lua
            .load(
                r#"
                local nt = {}
                NpcType.addSound(nt, 1)
                NpcType.addSound(nt, 2)
                NpcType.addSound(nt, 3)
                return #nt._sounds
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(n, 3);
    }

    #[test]
    fn npctype_add_sound_preserves_order() {
        let lua = create_lua_state().unwrap();
        let (a, b, c): (i32, i32, i32) = lua
            .load(
                r#"
                local nt = {}
                NpcType.addSound(nt, 100)
                NpcType.addSound(nt, 200)
                NpcType.addSound(nt, 300)
                return nt._sounds[1], nt._sounds[2], nt._sounds[3]
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(a, 100);
        assert_eq!(b, 200);
        assert_eq!(c, 300);
    }

    #[test]
    fn npctype_add_voice_stores_struct() {
        let lua = create_lua_state().unwrap();
        let (text, interval, chance, yell): (String, i32, i32, bool) = lua
            .load(
                r#"
                local nt = {}
                NpcType.addVoice(nt, "Hello there", 5000, 50, true)
                local v = nt._voices[1]
                return v.text, v.interval, v.chance, v.yell
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(text, "Hello there");
        assert_eq!(interval, 5000);
        assert_eq!(chance, 50);
        assert!(yell);
    }

    #[test]
    fn npctype_add_voice_appends_to_voices() {
        let lua = create_lua_state().unwrap();
        let n: i32 = lua
            .load(
                r#"
                local nt = {}
                NpcType.addVoice(nt, "a", 1, 1, false)
                NpcType.addVoice(nt, "b", 2, 2, true)
                return #nt._voices
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(n, 2);
    }

    #[test]
    fn npctype_register_event_appends() {
        let lua = create_lua_state().unwrap();
        let n: i32 = lua
            .load(
                r#"
                local nt = {}
                NpcType.registerEvent(nt, "OnDeath")
                NpcType.registerEvent(nt, "OnSay")
                return #nt._events
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(n, 2);
    }

    #[test]
    fn npctype_register_event_with_nil_no_op() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                local nt = {}
                NpcType.registerEvent(nt, nil)
                return nt._events == nil
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn npctype_add_shop_item_appends() {
        let lua = create_lua_state().unwrap();
        let n: i32 = lua
            .load(
                r#"
                local nt = {}
                NpcType.addShopItem(nt, {clientId = 100})
                NpcType.addShopItem(nt, {clientId = 200})
                return #nt._shopItems
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(n, 2);
    }

    #[test]
    fn npctype_add_shop_item_preserves_data() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local nt = {}
                NpcType.addShopItem(nt, {clientId = 1234, buyPrice = 50})
                return nt._shopItems[1].buyPrice
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 50);
    }

    #[test]
    fn npctype_add_dialog_options_appends() {
        let lua = create_lua_state().unwrap();
        let n: i32 = lua
            .load(
                r#"
                local nt = {}
                NpcType.addDialogOptions(nt, {topic = "trade"})
                NpcType.addDialogOptions(nt, {topic = "rumor"})
                return #nt._dialogOptions
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(n, 2);
    }

    // ── NpcType.attack/setDescription/range/time getters/setters ────────────

    #[test]
    fn npctype_attack_round_trip() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local nt = {}
                NpcType.attack(nt, 50)
                return NpcType.attack(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 50);
    }

    #[test]
    fn npctype_set_description_stores_field() {
        let lua = create_lua_state().unwrap();
        let v: String = lua
            .load(
                r#"
                local nt = {}
                NpcType.setDescription(nt, "test desc")
                return nt._description
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, "test desc");
    }

    #[test]
    fn npctype_range_round_trip() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local nt = {}
                NpcType.range(nt, 4)
                return NpcType.range(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 4);
    }

    #[test]
    fn npctype_time_round_trip() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local nt = {}
                NpcType.time(nt, 30000)
                return NpcType.time(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 30000);
    }

    // ── NpcType class metatable in registry ─────────────────────────────────

    #[test]
    fn npctype_metatable_registered() {
        let lua = create_lua_state().unwrap();
        let registry: LuaTable = lua.named_registry_value("__class_metatables").unwrap();
        assert!(registry.contains_key("NpcType").unwrap());
    }

    #[test]
    fn npctype_metatable_has_self_index() {
        let lua = create_lua_state().unwrap();
        let registry: LuaTable = lua.named_registry_value("__class_metatables").unwrap();
        let mt: LuaTable = registry.get("NpcType").unwrap();
        let idx: LuaValue = mt.get("__index").unwrap();
        assert!(matches!(idx, LuaValue::Table(_)));
    }

    #[test]
    fn npc_metatable_registered() {
        let lua = create_lua_state().unwrap();
        let registry: LuaTable = lua.named_registry_value("__class_metatables").unwrap();
        assert!(registry.contains_key("Npc").unwrap());
    }

    // ── Shop class ──────────────────────────────────────────────────────────

    #[test]
    fn shop_callable_returns_table() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return type(Shop()) == 'table'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn shop_set_name_item() {
        let lua = create_lua_state().unwrap();
        let v: String = lua
            .load(
                r#"
                local s = Shop()
                s:setNameItem("apple")
                return s.itemName
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, "apple");
    }

    #[test]
    fn shop_set_id_stores_client_id() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local s = Shop()
                s:setId(2160)
                return s.clientId
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 2160);
    }

    #[test]
    fn shop_set_count_stores_sub_type() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local s = Shop()
                s:setCount(50)
                return s.subType
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 50);
    }

    #[test]
    fn shop_set_buy_price() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local s = Shop()
                s:setBuyPrice(100)
                return s.buyPrice
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 100);
    }

    #[test]
    fn shop_set_sell_price() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local s = Shop()
                s:setSellPrice(50)
                return s.sellPrice
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 50);
    }

    #[test]
    fn shop_set_storage_key() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local s = Shop()
                s:setStorageKey(99999)
                return s.storageKey
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 99999);
    }

    #[test]
    fn shop_set_storage_value() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local s = Shop()
                s:setStorageValue(42)
                return s.storageValue
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 42);
    }

    #[test]
    fn shop_add_child_shop_appends() {
        let lua = create_lua_state().unwrap();
        let n: i32 = lua
            .load(
                r#"
                local s = Shop()
                local c1 = Shop()
                local c2 = Shop()
                s:addChildShop(c1)
                s:addChildShop(c2)
                return #s._children
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(n, 2);
    }

    #[test]
    fn shop_chain_multiple_setters() {
        let lua = create_lua_state().unwrap();
        let (id, sell, buy): (i32, i32, i32) = lua
            .load(
                r#"
                local s = Shop()
                s:setId(2160)
                s:setSellPrice(20)
                s:setBuyPrice(40)
                return s.clientId, s.sellPrice, s.buyPrice
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(id, 2160);
        assert_eq!(sell, 20);
        assert_eq!(buy, 40);
    }

    #[test]
    fn shop_two_instances_independent() {
        let lua = create_lua_state().unwrap();
        let (a, b): (i32, i32) = lua
            .load(
                r#"
                local s1 = Shop()
                local s2 = Shop()
                s1:setId(100)
                s2:setId(200)
                return s1.clientId, s2.clientId
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(a, 100);
        assert_eq!(b, 200);
    }

    // ── Npc() constructor without world: returns nil ────────────────────────

    #[test]
    fn npc_call_with_int_no_world_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Npc(123) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn npc_call_with_string_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Npc('foo') == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn npc_call_with_nil_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Npc(nil) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn npc_index_unknown_returns_function() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return type(Npc.foo) == 'function'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn npc_index_unknown_function_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Npc.foo() == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn npc_get_by_id_with_zero_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Npc.getById(0) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn npc_get_by_name_with_empty_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Npc.getByName('') == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    // ── NpcType numeric values: zero / negatives / large ────────────────────

    #[test]
    fn npctype_health_zero() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local nt = {}
                NpcType.health(nt, 0)
                return NpcType.health(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn npctype_speech_bubble_negative_value() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local nt = {}
                NpcType.speechBubble(nt, -1)
                return NpcType.speechBubble(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, -1);
    }

    #[test]
    fn npctype_max_health_large_value() {
        let lua = create_lua_state().unwrap();
        let v: i64 = lua
            .load(
                r#"
                local nt = {}
                NpcType.maxHealth(nt, 1000000)
                return NpcType.maxHealth(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 1_000_000);
    }

    // ── NpcType chained overwrites (set, set, get) ──────────────────────────

    #[test]
    fn npctype_setter_overwrite_returns_latest() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua
            .load(
                r#"
                local nt = {}
                NpcType.health(nt, 100)
                NpcType.health(nt, 200)
                NpcType.health(nt, 300)
                return NpcType.health(nt)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 300);
    }

    #[test]
    fn npctype_two_instances_independent() {
        let lua = create_lua_state().unwrap();
        let (a, b): (i32, i32) = lua
            .load(
                r#"
                local nt1 = {}
                local nt2 = {}
                NpcType.health(nt1, 50)
                NpcType.health(nt2, 100)
                return NpcType.health(nt1), NpcType.health(nt2)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(a, 50);
        assert_eq!(b, 100);
    }

    // ── NpcType.name setter returns nil ─────────────────────────────────────

    #[test]
    fn npctype_name_setter_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                local nt = {}
                local r = NpcType.name(nt, "X")
                return r == nil
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }
}
