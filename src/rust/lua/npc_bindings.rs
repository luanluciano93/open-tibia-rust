//! Methods of the Lua class `Npc` besides the ones of `Creature`.
//! C++ `lua/functions/creatures/npc/npc_functions.cpp`.

use std::sync::Arc;

use mlua::prelude::*;

use crate::creatures::npc::npc::Npc;
use crate::creatures::npc::ShopBlock;
use crate::game::creature_control as control;
use crate::game::game::GameWorld;
use crate::game::npc_events::{position_to_lua, TALKTYPE_PRIVATE_NP};
use crate::lua::creature_bindings::{add_creature_base_methods, inherited, say, SayArgs};
use crate::lua::refs::{creature_id_of, lua_value_to_pos, LuaNpcRef};
use crate::lua::world_bridge::{with_world, with_world_mut};
use crate::utils::definitions::{CreatureId, Direction};
use crate::world::tile::Tile;

fn read<R>(id: CreatureId, get: impl FnOnce(&Npc) -> R) -> Option<R> {
    with_world(|world| world.npcs.get(&id).map(get)).flatten()
}

fn act<R>(id: CreatureId, run: impl FnOnce(&mut GameWorld) -> R) -> Option<R> {
    with_world_mut(|world| world.npcs.contains_key(&id).then(|| run(world))).flatten()
}

fn add_conversation<M: LuaUserDataMethods<LuaNpcRef>>(methods: &mut M) {
    methods.add_method("say", |_, this, mut args: SayArgs| {
        args.1 = args.1.or(Some(TALKTYPE_PRIVATE_NP));
        Ok(say(this.0, args))
    });
    methods.add_method(
        "setPlayerInteraction",
        |_, this, (player, topic): (LuaValue, Option<u16>)| {
            let topic = topic.unwrap_or(0);
            Ok(creature_id_of(&player).and_then(|player| {
                act(this.0, |world| world.set_npc_interaction(this.0, player, topic))?;
                Some(true)
            }))
        },
    );
    methods.add_method("removePlayerInteraction", |_, this, player: LuaValue| {
        Ok(creature_id_of(&player).and_then(|player| {
            act(this.0, |world| world.remove_npc_interaction(this.0, player))?;
            Some(true)
        }))
    });
    methods.add_method("isInteractingWithPlayer", |_, this, player: LuaValue| {
        Ok(creature_id_of(&player)
            .and_then(|player| read(this.0, |npc| npc.is_interacting_with(player))))
    });
    methods.add_method(
        "isPlayerInteractingOnTopic",
        |_, this, (player, topic): (LuaValue, Option<u16>)| {
            let topic = topic.unwrap_or(0);
            Ok(creature_id_of(&player)
                .and_then(|player| read(this.0, |npc| npc.is_on_topic(player, topic))))
        },
    );
    methods.add_method("isInTalkRange", |_, this, (at, range): (LuaValue, Option<u32>)| {
        let at = lua_value_to_pos(&at).unwrap_or_default();
        Ok(act(this.0, |world| world.npc_can_interact(this.0, at, range.unwrap_or(4)))
            .unwrap_or(false))
    });
    methods.add_method("turnToCreature", |_, this, (other, _stop): (LuaValue, Option<bool>)| {
        let other = creature_id_of(&other)
            .filter(|other| with_world(|w| w.creatures.contains_key(other)).unwrap_or(false));
        Ok(other.and_then(|other| {
            act(this.0, |world| world.turn_npc_to(this.0, other))?;
            Some(true)
        }))
    });
}

fn add_shop<M: LuaUserDataMethods<LuaNpcRef>>(methods: &mut M) {
    methods.add_method("openShopWindow", |_, this, player: LuaValue| {
        let Some(player) = creature_id_of(&player) else {
            return Ok(false);
        };
        let opened = act(this.0, |world| world.open_shop_window(this.0, player, Vec::new()));
        Ok(opened.unwrap_or(false))
    });
    methods.add_method("openShopWindowTable", |_, this, (player, items): (LuaValue, LuaTable)| {
        let Some(player) = creature_id_of(&player) else {
            return Ok(false);
        };
        let mut lines = Vec::new();
        for pair in items.pairs::<LuaValue, LuaTable>() {
            lines.push(ShopBlock::from_lua(&pair?.1));
        }
        let opened = act(this.0, |world| world.open_shop_window(this.0, player, lines));
        Ok(opened.unwrap_or(false))
    });
    methods.add_method("closeShopWindow", |_, this, player: LuaValue| {
        let Some(player) = creature_id_of(&player) else {
            return Ok(false);
        };
        act(this.0, |world| {
            if world.players.get(&player).is_some_and(|p| p.shop_owner == Some(this.0)) {
                world.close_shop_window(player);
            }
        });
        Ok(true)
    });
    methods.add_method("isMerchant", |_, this, guid: Option<u32>| {
        let guid = guid.unwrap_or(0);
        Ok(read(this.0, |npc| !npc.shop_for(guid).is_empty()).unwrap_or(false))
    });
    methods.add_method("getShopItem", |lua, this, guid: Option<u32>| {
        let shop = read(this.0, |npc| npc.shop_for(guid.unwrap_or(0)).to_vec());
        let list = lua.create_table()?;
        for line in shop.unwrap_or_default() {
            let table = lua.create_table()?;
            table.set("id", line.item_id)?;
            table.set("name", line.name)?;
            table.set("subType", line.sub_type)?;
            table.set("buyPrice", line.buy_price)?;
            table.set("sellPrice", line.sell_price)?;
            table.set("storageKey", line.storage_key)?;
            table.set("storageValue", line.storage_value)?;
            list.push(table)?;
        }
        Ok(list)
    });
    methods.add_method("getCurrency", |_, this, ()| {
        Ok(read(this.0, |npc| npc.currency()).unwrap_or(0))
    });
    methods.add_method("setCurrency", |_, this, currency: u16| {
        with_world_mut(|world| {
            if let Some(npc) = world.npcs.get_mut(&this.0) {
                Arc::make_mut(&mut npc.kind).currency = currency;
            }
        });
        Ok(())
    });
    // sellItem(player, itemId, amount, subType, actionId, ignoreCap, inBackpacks)
    type SellArgs =
        (LuaValue, u16, f64, Option<u16>, LuaValue, Option<bool>, Option<bool>);
    methods.add_method("sellItem", |_, this, args: SellArgs| {
        let (player, item_id, amount, sub_type, _action_id, ignore_cap, in_backpacks) = args;
        let Some(player) = creature_id_of(&player) else {
            return Ok(false);
        };
        if !(1.0..=f64::from(u32::MAX)).contains(&amount) {
            return Ok(false);
        }
        let sold = act(this.0, |world| {
            world.npc_sell_item(
                this.0,
                player,
                item_id,
                amount as u32,
                sub_type.unwrap_or(1),
                ignore_cap.unwrap_or(false),
                in_backpacks.unwrap_or(false),
            )
        });
        Ok(sold.unwrap_or(false))
    });
}

impl LuaUserData for LuaNpcRef {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        add_creature_base_methods(methods, |this: &Self| this.0);
        methods.add_method("isNpc", |_, _, ()| Ok(true));
        add_conversation(methods);
        add_shop(methods);

        methods.add_method("setName", |_, this, name: String| {
            with_world_mut(|world| {
                if let Some(creature) = world.creatures.get_mut(&this.0) {
                    creature.name = name;
                }
            });
            Ok(())
        });
        methods.add_method("getMasterPos", |lua, this, ()| {
            match read(this.0, |npc| npc.master_pos) {
                Some(position) => position_to_lua(lua, position),
                None => Ok(LuaNil),
            }
        });
        methods.add_method("setMasterPos", |_, this, position: LuaValue| {
            let position = lua_value_to_pos(&position).unwrap_or_default();
            let changed = with_world_mut(|world| {
                let npc = world.npcs.get_mut(&this.0)?;
                npc.master_pos = position;
                npc.spawn_position = position;
                Some(true)
            });
            Ok(changed.flatten().unwrap_or(false))
        });
        methods.add_method("getSpeechBubble", |_, this, ()| {
            Ok(read(this.0, |npc| npc.speech_bubble))
        });
        methods.add_method("setSpeechBubble", |_, this, bubble: u8| {
            act(this.0, |world| {
                if let Some(npc) = world.npcs.get_mut(&this.0) {
                    npc.speech_bubble = bubble;
                }
                if let Some(creature) = world.creatures.get_mut(&this.0) {
                    creature.speech_bubble = bubble;
                }
            });
            Ok(())
        });

        // Only for the ones of `Game.generateNpc`, which are nowhere yet.
        methods.add_method(
            "place",
            |lua, this, (to, _extended, force): (LuaValue, Option<bool>, Option<bool>)| {
                let to = lua_value_to_pos(&to).unwrap_or_default();
                let placed =
                    act(this.0, |world| world.place_npc(this.0, to, Direction::South, force.unwrap_or(true)));
                if placed.unwrap_or(false) {
                    lua.create_userdata(Self(this.0)).map(LuaValue::UserData)
                } else {
                    Ok(LuaNil)
                }
            },
        );
        methods.add_method("move", |_, this, direction: u8| {
            act(this.0, |world| {
                let from = world.creatures.get(&this.0)?.position;
                let to = from + Direction::from_u8(direction)?;
                Some(control::step_to(world, this.0, to, Tile::FLAG_NOLIMIT))
            });
            Ok(())
        });
        methods.add_method("turn", |_, this, direction: u8| {
            if let Some(direction) = Direction::from_u8(direction) {
                act(this.0, |world| world.turn_creature_for_spectators(this.0, direction));
            }
            Ok(())
        });
        methods.add_method("follow", |_, this, player: LuaValue| {
            let followed = act(this.0, |world| {
                let player = creature_id_of(&player).filter(|id| world.players.contains_key(id))?;
                Some(control::set_follow(world, this.0, Some(player)))
            });
            Ok(followed.unwrap_or(Some(false)))
        });
        // -1 on another floor.
        methods.add_method("getDistanceTo", |_, this, other: LuaValue| {
            let distance = with_world(|world| {
                let from = world.creatures.get(&this.0)?.position;
                let to = world.creatures.get(&creature_id_of(&other)?)?.position;
                Some(if from.z == to.z { from.distance_to(&to) } else { -1 })
            });
            Ok(distance.flatten())
        });

        methods.add_meta_method(LuaMetaMethod::Index, |lua, this, key: String| {
            inherited(lua, "Npc", this.0, &key)
        });
    }
}
