//! `Tile` methods of the scripts (C++ `tile_functions.cpp`).

use mlua::prelude::*;

use crate::creatures::creature::Creature;
use crate::creatures::monster::monster::get_monster_type;
use crate::creatures::player::combat_state::FLAG_CAN_SENSE_INVISIBILITY;
use crate::game::condition_system::ConditionType;
use crate::game::game::GameWorld;
use crate::game::house_system::HouseAccessLevel;
use crate::io::appearances::{get_appearance_flags, is_item_on_top};
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::lua::creature_events::creature_value;
use crate::lua::functions::house_functions::push_house_ref;
use crate::lua::functions::item_methods::id_or_name;
use crate::lua::functions::item_ref;
use crate::lua::functions::position_functions::make_position_table;
use crate::lua::refs::{creature_id_of, LuaPlayerRef, LuaTileRef};
use crate::lua::world_bridge::{with_world, with_world_mut};
use crate::utils::definitions::{CreatureId, Position};
use crate::world::map::Map;
use crate::world::tile::{ReturnValue, Tile, TileItem};

/// A thing of a tile, by its place there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Thing {
    Floor,
    Item(usize),
    Creature(CreatureId),
}

impl LuaTileRef {
    fn position(&self) -> Position {
        Position::new(self.x, self.y, self.z)
    }

    fn read<R>(&self, read: impl FnOnce(&Tile) -> R) -> Option<R> {
        with_world(|world| world.map.read().get_tile(&self.position()).map(read)).flatten()
    }

    fn push(&self, lua: &Lua, thing: Option<Thing>) -> LuaResult<LuaValue> {
        match thing {
            Some(Thing::Floor) => item_ref::push_floor(lua, self.position()),
            Some(Thing::Item(index)) => item_ref::push_ground(lua, self.position(), index),
            Some(Thing::Creature(id)) => Ok(creature_value(lua, Some(id))),
            None => Ok(LuaNil),
        }
    }

    /// The thing a reference stands for, when it is on this tile.
    fn find(&self, thing: &LuaValue) -> Option<Thing> {
        let LuaValue::Table(item) = thing else {
            let id = thing.as_userdata().and_then(|_| creature_id_of(thing))?;
            return self.read(|tile| tile.creatures.contains(&id))?.then_some(Thing::Creature(id));
        };
        let type_id = item.raw_get("_item_type_id").ok()?;
        match item_ref::place(item)? {
            item_ref::Place::Floor(position) if position == self.position() => Some(Thing::Floor),
            item_ref::Place::Ground { position, stack } if position == self.position() => {
                let index = with_world(|world| {
                    item_ref::index_on_tile(&world.map.read(), &position, type_id, stack)
                });
                index.flatten().map(Thing::Item)
            }
            _ => None,
        }
    }
}

/// C++ order of `Tile::getThing`: ground, top items, creatures, the rest.
fn things(tile: &Tile) -> Vec<Thing> {
    let on_top = |top: bool| {
        let items = tile.items.iter().enumerate();
        items.filter(move |(_, item)| is_item_on_top(item.type_id) == top)
            .map(|(index, _)| Thing::Item(index))
    };
    let floor = tile.ground.map(|_| Thing::Floor);
    let creatures = tile.creatures.iter().map(|id| Thing::Creature(*id));
    floor.into_iter().chain(on_top(true)).chain(creatures).chain(on_top(false)).collect()
}

fn type_of(tile: &Tile, thing: Thing) -> Option<u16> {
    match thing {
        Thing::Floor => tile.ground.map(|ground| ground as u16),
        Thing::Item(index) => tile.items.get(index).map(|item| item.type_id),
        Thing::Creature(_) => None,
    }
}

fn top_item(tile: &Tile) -> Option<usize> {
    tile.items.iter().rposition(|item| is_item_on_top(item.type_id))
}

/// 1: borders, 2: ladders and signs, 3: doors, as C++ `alwaysOnTopOrder`.
fn top_order(item: &TileItem) -> i64 {
    match get_appearance_flags(item.type_id) {
        Some(flags) if flags.clip => 1,
        Some(flags) if flags.bottom => 2,
        Some(flags) if flags.top => 3,
        _ => 0,
    }
}

fn is_access(world: &GameWorld, id: CreatureId) -> bool {
    world.players.get(&id).is_some_and(|player| player.is_access())
}

/// C++ `canSeeCreature`; without a viewer, what everybody sees.
pub(crate) fn can_see(world: &GameWorld, viewer: Option<CreatureId>, id: CreatureId) -> bool {
    if viewer == Some(id) {
        return true;
    }
    let target = world.players.get(&id);
    let access = viewer.is_some_and(|viewer| is_access(world, viewer));
    if target.is_some_and(|player| player.ghost_mode) && !access {
        return false;
    }
    let invisible = world.creatures.get(&id).is_some_and(Creature::is_invisible);
    let Some(viewer) = viewer.filter(|_| invisible) else {
        return !invisible;
    };
    match world.players.get(&viewer) {
        Some(player) => target.is_some() || player.has_flag(FLAG_CAN_SENSE_INVISIBILITY),
        None => world
            .monsters
            .get(&viewer)
            .and_then(|monster| get_monster_type(&monster.type_name))
            .is_some_and(|kind| kind.condition_immunities.contains(&ConditionType::Invisible)),
    }
}

/// The first creature of the tile that the viewer sees, or the last one.
fn visible_creature(tile: &LuaTileRef, viewer: Option<CreatureId>, bottom: bool) -> Option<Thing> {
    let found = with_world(|world| {
        let map = world.map.read();
        let creatures = &map.get_tile(&tile.position())?.creatures;
        let mut visible = creatures.iter().filter(|id| can_see(world, viewer, **id));
        if bottom { visible.next_back() } else { visible.next() }.copied()
    });
    found.flatten().map(Thing::Creature)
}

/// C++ `Tile::getTopVisibleThing`.
fn top_visible_thing(tile: &LuaTileRef, viewer: Option<CreatureId>) -> Option<Thing> {
    if let Some(creature) = visible_creature(tile, viewer, false) {
        return Some(creature);
    }
    tile.read(|tile| {
        let shown = |item: &TileItem| {
            !get_appearance_flags(item.type_id).is_some_and(|flags| flags.look_through)
        };
        let down = |item: &TileItem| !is_item_on_top(item.type_id) && shown(item);
        let top = |item: &TileItem| is_item_on_top(item.type_id) && shown(item);
        let item = tile.items.iter().position(down).or_else(|| tile.items.iter().rposition(top));
        item.map(Thing::Item).or_else(|| tile.ground.map(|_| Thing::Floor))
    })
    .flatten()
}

/// tile:getItemById(itemId | name[, subType = -1])
fn item_by_id(
    lua: &Lua,
    this: &LuaTileRef,
    (id, sub_type): (LuaValue, Option<f64>),
) -> LuaResult<LuaValue> {
    let Some(id) = id_or_name(&id) else {
        return Ok(LuaNil);
    };
    let sub_type = sub_type.map_or(-1, |sub_type| sub_type as i64);
    let position = this.position();
    let found = with_world(|world| {
        let map = world.map.read();
        let tile = map.get_tile(&position)?;
        things(tile).into_iter().find(|thing| {
            type_of(tile, *thing) == Some(id)
                && (sub_type == -1
                    || item_at(&map, &position, tile, *thing)
                        .is_some_and(|item| i64::from(item.get_sub_type()) == sub_type))
        })
    });
    this.push(lua, found.flatten())
}

fn item_at(map: &Map, position: &Position, tile: &Tile, thing: Thing) -> Option<Item> {
    match thing {
        Thing::Floor => map.floor(position),
        Thing::Item(index) => Some(map.full_item(position, tile.items.get(index)?)),
        Thing::Creature(_) => None,
    }
}

/// tile:getItemByType(ITEM_TYPE_*): the ground and then the items.
fn item_by_kind(lua: &Lua, this: &LuaTileRef, kind: u8) -> LuaResult<LuaValue> {
    let is_kind = |id: u16| get_item_type(id).is_some_and(|item| item.kind() == kind);
    let found = this.read(|tile| {
        if tile.ground.is_some_and(|ground| is_kind(ground as u16)) {
            return Some(Thing::Floor);
        }
        tile.items.iter().position(|item| is_kind(item.type_id)).map(Thing::Item)
    });
    this.push(lua, found.flatten())
}

fn count_by_id(
    this: &LuaTileRef,
    (id, sub_type): (LuaValue, Option<f64>),
) -> LuaResult<Option<u32>> {
    let Some(id) = id_or_name(&id) else {
        return Ok(None);
    };
    let sub_type = sub_type.map_or(-1, |sub_type| sub_type as i32);
    let position = this.position();
    let count = with_world(|world| {
        let map = world.map.read();
        let tile = map.get_tile(&position)?;
        let things = things(tile).into_iter().filter(|thing| type_of(tile, *thing) == Some(id));
        let items = things.filter_map(|thing| item_at(&map, &position, tile, thing));
        Some(items.map(|item| item.count_by_type(sub_type)).sum())
    });
    Ok(Some(count.flatten().unwrap_or(0)))
}

/// tile:hasProperty(property[, item]): of any item but that one.
fn has_property(
    this: &LuaTileRef,
    (property, except): (u8, Option<LuaValue>),
) -> LuaResult<bool> {
    let except = except.and_then(|item| this.find(&item));
    let position = this.position();
    let has = with_world(|world| {
        let map = world.map.read();
        let tile = map.get_tile(&position)?;
        let others = things(tile).into_iter().filter(|thing| Some(*thing) != except);
        let mut items = others.filter_map(|thing| item_at(&map, &position, tile, thing));
        Some(items.any(|item| item.has_property(property)))
    });
    Ok(has.flatten().unwrap_or(false))
}

fn code(result: Result<(), ReturnValue>) -> u32 {
    result.map_or_else(ReturnValue::code, |()| ReturnValue::NoError.code())
}

/// tile:queryAdd(thing[, flags = 0]): a `RETURNVALUE_*`.
fn query_add(
    this: &LuaTileRef,
    (thing, flags): (LuaValue, Option<u32>),
) -> LuaResult<Option<u32>> {
    let flags = flags.unwrap_or(0);
    let answer = match &thing {
        LuaValue::Table(item) => {
            let item = item_ref::snapshot(item);
            this.read(|tile| tile.accepts_item(&item, flags))
        }
        LuaValue::UserData(_) => creature_id_of(&thing).and_then(|id| creature_fits(this, id, flags)),
        _ => None,
    };
    Ok(answer.map(code))
}

fn creature_fits(
    this: &LuaTileRef,
    id: CreatureId,
    flags: u32,
) -> Option<Result<(), ReturnValue>> {
    with_world(|world| {
        let map = world.map.read();
        let tile = map.get_tile(&this.position())?;
        let is_player = world.players.contains_key(&id);
        let is_monster = world.monsters.contains_key(&id);
        let ignores = flags & (Tile::FLAG_NOLIMIT | Tile::FLAG_IGNOREBLOCKCREATURE) != 0;
        if !ignores && !is_player && tile.creatures.iter().any(|id| can_see(world, None, *id)) {
            return Some(Err(ReturnValue::NotEnoughRoom));
        }
        Some(tile.query_add_creature(flags, is_monster, !is_player && !is_monster))
    })
    .flatten()
}

/// tile:addItem(itemId | name[, subType = 1[, flags = 0]])
fn add_item(
    lua: &Lua,
    this: &LuaTileRef,
    (id, sub_type, flags): (LuaValue, Option<f64>, Option<u32>),
) -> LuaResult<LuaValue> {
    let Some(kind) = id_or_name(&id).and_then(get_item_type) else {
        return Ok(LuaNil);
    };
    let mut sub_type = sub_type.unwrap_or(1.0).clamp(0.0, u16::MAX.into()) as u16;
    if kind.is_stackable() {
        sub_type = sub_type.min(kind.max_stack_size());
    }
    let mut item = Item::from_type(kind.id, sub_type);
    if kind.is_fluid() {
        item.set_sub_type(sub_type);
    }
    let accepted = this.read(|tile| tile.accepts_item(&item, flags.unwrap_or(0)));
    if accepted != Some(Ok(())) {
        return Ok(LuaNil);
    }
    let table = item_ref::new_table(lua, item.type_id, item.count)?;
    item_ref::drop_on(&table, this.position(), &item)?;
    Ok(LuaValue::Table(table))
}

/// tile:addItemEx(item[, flags = 0]): a `RETURNVALUE_*`.
fn add_item_ex(
    this: &LuaTileRef,
    (item, flags): (LuaTable, Option<u32>),
) -> LuaResult<Option<u32>> {
    if !item_ref::is_loose(&item) {
        tracing::error!("Tile.addItemEx: the item already has a parent");
        return Ok(None);
    }
    let candidate = item_ref::snapshot(&item);
    let answer = this.read(|tile| tile.accepts_item(&candidate, flags.unwrap_or(0)));
    if answer == Some(Ok(())) {
        if let Some(item_put) = item_ref::detach(&item) {
            item_ref::drop_on(&item, this.position(), &item_put)?;
        }
    }
    Ok(answer.map(code))
}

/// tile:sweep(player): the owner of the house sends what is on the tile to the
/// inbox. `None` when the player is not the owner.
fn sweep(this: &LuaTileRef, player: LuaValue) -> LuaResult<Option<bool>> {
    let player = player
        .as_userdata()
        .and_then(|player| player.borrow::<LuaPlayerRef>().ok().map(|player| player.0));
    let position = this.position();
    Ok(with_world_mut(|world| {
        let player = world.players.get(&player?)?;
        let guid = player.id;
        let house_id = world.map.read().get_tile(&position)?.house_id?;
        let house = world.house_system.get_house(house_id)?;
        if house.level_of(player) != HouseAccessLevel::Owner {
            return None;
        }
        Some(world.sweep_house_tile(house_id, guid, position))
    })
    .flatten())
}

impl LuaUserData for LuaTileRef {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("getPosition", |lua, this, ()| make_position_table(lua, this.position()));
        methods.add_method("getGround", |lua, this, ()| this.push(lua, Some(Thing::Floor)));
        methods.add_method("getThing", |lua, this, index: f64| {
            let thing = this.read(|tile| things(tile).get(index as usize).copied());
            this.push(lua, thing.flatten())
        });
        methods.add_method("getThingIndex", |_, this, thing: LuaValue| {
            if !matches!(thing, LuaValue::Table(_) | LuaValue::UserData(_)) {
                return Ok(None);
            }
            let thing = this.find(&thing);
            let index = this.read(|tile| things(tile).iter().position(|t| Some(*t) == thing));
            Ok(Some(index.flatten().map_or(-1, |index| index as i64)))
        });
        methods.add_method("getThingCount", |_, this, ()| {
            Ok(this.read(|tile| things(tile).len()).unwrap_or(0))
        });
        methods.add_method("getTopVisibleThing", |lua, this, viewer: LuaValue| {
            this.push(lua, top_visible_thing(this, creature_id_of(&viewer)))
        });
        add_item_methods(methods);
        add_creature_methods(methods);

        methods.add_method("hasProperty", |_, this, args| has_property(this, args));
        methods.add_method("hasFlag", |_, this, flag: Option<f64>| {
            let flag = flag.unwrap_or(0.0) as u32;
            Ok(this.read(|tile| tile.has_flag(flag)).unwrap_or(false))
        });
        methods.add_method("queryAdd", |_, this, args| query_add(this, args));
        methods.add_method("getHouse", |lua, this, ()| {
            match this.read(|tile| tile.house_id).flatten() {
                Some(house_id) => push_house_ref(lua, house_id),
                None => Ok(LuaNil),
            }
        });
        methods.add_method("sweep", |_, this, player: LuaValue| sweep(this, player));

        methods.add_meta_method(LuaMetaMethod::Eq, |_, this, other: LuaAnyUserData| {
            Ok(other.borrow::<Self>().is_ok_and(|other| other.position() == this.position()))
        });
        // What the scripts add to the class.
        methods.add_meta_method(LuaMetaMethod::Index, |lua, _, key: LuaValue| {
            match lua.globals().get::<Option<LuaTable>>("Tile")? {
                Some(class) => class.raw_get(key),
                None => Ok(LuaNil),
            }
        });
    }
}

fn add_item_methods<M: LuaUserDataMethods<LuaTileRef>>(methods: &mut M) {
    methods.add_method("getItemById", item_by_id);
    methods.add_method("getItemByType", item_by_kind);
    methods.add_method("getItemByTopOrder", |lua, this, order: i64| {
        let found = this.read(|tile| tile.items.iter().rposition(|item| top_order(item) == order));
        this.push(lua, found.flatten().filter(|_| order != 0).map(Thing::Item))
    });
    methods.add_method("getItemCountById", |_, this, args| count_by_id(this, args));
    methods.add_method("getTopDownItem", |lua, this, ()| {
        this.push(lua, this.read(Tile::get_top_down_item_idx).flatten().map(Thing::Item))
    });
    methods.add_method("getTopTopItem", |lua, this, ()| {
        this.push(lua, this.read(top_item).flatten().map(Thing::Item))
    });
    methods.add_method("getFieldItem", |lua, this, ()| {
        let is_field = |id: u16| get_item_type(id).is_some_and(|item| item.is_magic_field());
        let found = this.read(|tile| {
            if tile.ground.is_some_and(|ground| is_field(ground as u16)) {
                return Some(Thing::Floor);
            }
            tile.items.iter().rposition(|item| is_field(item.type_id)).map(Thing::Item)
        });
        this.push(lua, found.flatten())
    });
    methods.add_method("getItems", |lua, this, ()| {
        let items = lua.create_table()?;
        for index in 0..this.read(|tile| tile.items.len()).unwrap_or(0) {
            items.push(this.push(lua, Some(Thing::Item(index)))?)?;
        }
        Ok(items)
    });
    methods.add_method("getItemCount", |_, this, ()| {
        Ok(this.read(|tile| tile.items.len()).unwrap_or(0))
    });
    let count = |this: &LuaTileRef, top: bool| {
        let of = |tile: &Tile| {
            tile.items.iter().filter(|item| is_item_on_top(item.type_id) == top).count()
        };
        Ok(this.read(of).unwrap_or(0))
    };
    methods.add_method("getTopItemCount", move |_, this, ()| count(this, true));
    methods.add_method("getDownItemCount", move |_, this, ()| count(this, false));
    methods.add_method("addItem", add_item);
    methods.add_method("addItemEx", |_, this, args| add_item_ex(this, args));
}

fn add_creature_methods<M: LuaUserDataMethods<LuaTileRef>>(methods: &mut M) {
    methods.add_method("getTopCreature", |lua, this, ()| {
        let id = this.read(|tile| tile.creatures.first().copied());
        Ok(creature_value(lua, id.flatten()))
    });
    methods.add_method("getBottomCreature", |lua, this, ()| {
        let id = this.read(|tile| tile.creatures.last().copied());
        Ok(creature_value(lua, id.flatten()))
    });
    for (name, bottom) in [("getTopVisibleCreature", false), ("getBottomVisibleCreature", true)] {
        methods.add_method(name, move |lua, this, viewer: LuaValue| {
            match creature_id_of(&viewer) {
                Some(viewer) => this.push(lua, visible_creature(this, Some(viewer), bottom)),
                None => Ok(LuaNil),
            }
        });
    }
    methods.add_method("getCreatures", |lua, this, ()| {
        let creatures = this.read(|tile| tile.creatures.clone()).unwrap_or_default();
        lua.create_sequence_from(creatures.into_iter().map(|id| creature_value(lua, Some(id))))
    });
    methods.add_method("getCreatureCount", |_, this, ()| {
        Ok(this.read(|tile| tile.creatures.len()).unwrap_or(0))
    });
}
