//! Lua methods of titles, badges and loyalty.

use crate::creatures::player::player::Player;
use crate::creatures::player::systems::titles::{title_by_id, TITLES};
use crate::lua::refs::LuaPlayerRef;
use crate::lua::world_bridge::{with_world, with_world_mut};
use mlua::prelude::*;

fn read<R>(this: &LuaPlayerRef, get: impl FnOnce(&Player) -> R) -> Option<R> {
    with_world(|world| world.players.get(&this.0).map(get)).flatten()
}

fn write<R>(this: &LuaPlayerRef, change: impl FnOnce(&mut Player) -> R) -> Option<R> {
    with_world_mut(|world| world.players.get_mut(&this.0).map(change)).flatten()
}

pub fn add_player_methods<M: LuaUserDataMethods<LuaPlayerRef>>(methods: &mut M) {
    methods.add_method("addTitle", |_, this, id: u8| {
        Ok(write(this, |player| player.add_title(id)).is_some())
    });
    methods.add_method("getTitles", |lua, this, ()| {
        let owned = read(this, |player| (player.sex, player.progress.titles.clone()));
        let list = lua.create_table()?;
        let Some((sex, ids)) = owned else { return Ok(list) };
        for title in ids.iter().filter_map(|id| title_by_id(*id)) {
            let entry = lua.create_table()?;
            entry.set("id", title.id)?;
            entry.set("name", title.name_for(sex))?;
            entry.set("description", title.description)?;
            list.push(entry)?;
        }
        Ok(list)
    });
    methods.add_method("setCurrentTitle", |_, this, id: u8| {
        if title_by_id(id).is_none() {
            return Ok(false);
        }
        Ok(write(this, |player| player.set_current_title(id)).is_some())
    });
    methods.add_method("checkNewTitles", |_, this, ()| {
        Ok(write(this, Player::check_new_titles).is_some())
    });
    methods.add_method("addBadge", |_, this, id: u8| {
        Ok(write(this, |player| player.add_badge(id)).is_some())
    });

    methods.add_method("getLoyaltyPoints", |_, this, ()| {
        Ok(read(this, |player| player.progress.loyalty_points).unwrap_or(0))
    });
    methods.add_method("getLoyaltyBonus", |_, this, ()| {
        Ok(read(this, |player| player.progress.loyalty_bonus).unwrap_or(0))
    });
    methods.add_method("setLoyaltyBonus", |_, this, bonus: f64| {
        let known = write(this, |player| player.progress.loyalty_bonus = bonus as u16).is_some();
        with_world(|world| world.send_skills_update(this.0));
        Ok(known)
    });
    methods.add_method("getLoyaltyTitle", |_, this, ()| {
        Ok(read(this, |player| player.progress.loyalty_title.clone()).unwrap_or_default())
    });
    methods.add_method("setLoyaltyTitle", |_, this, title: String| {
        Ok(write(this, |player| player.progress.loyalty_title = title).is_some())
    });
}

/// `Game.getTitleByName(name)`.
pub fn register_game_functions(lua: &Lua, game: &LuaTable) -> LuaResult<()> {
    game.set(
        "getTitleByName",
        lua.create_function(|lua, name: String| {
            let Some(title) = TITLES.iter().find(|title| title.name == name) else {
                return Ok(None);
            };
            let entry = lua.create_table()?;
            entry.set("id", title.id)?;
            entry.set("maleName", title.name)?;
            entry.set("femaleName", title.female_name)?;
            Ok(Some(entry))
        })?,
    )
}
