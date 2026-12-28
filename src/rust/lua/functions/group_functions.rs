//! Lua class `Group`, over `data/XML/groups.xml`.
//!
//! Maps to C++ `src/lua/functions/creatures/player/group_functions.cpp`.

use mlua::prelude::*;

use crate::creatures::player::groups::{group, Group, FLAG_COUNT};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct LuaGroup(pub u8);

impl LuaGroup {
    /// The group, or nil in Lua when there is none with this id.
    pub fn new(id: u8) -> Option<Self> {
        group(id).map(|_| Self(id))
    }

    fn data(self) -> Option<&'static Group> {
        group(self.0)
    }
}

impl LuaUserData for LuaGroup {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(LuaMetaMethod::Eq, |_, this, other: LuaUserDataRef<Self>| {
            Ok(*this == *other)
        });
        methods.add_method("getId", |_, this, ()| Ok(this.0));
        methods.add_method("getName", |_, this, ()| Ok(this.data().map(|group| group.name.as_str())));
        methods.add_method("getAccess", |_, this, ()| Ok(this.data().map(|group| group.access)));
        methods.add_method("getFlags", |_, this, ()| {
            Ok(this.data().map(|group| group.flags as f64))
        });
        methods.add_method("getMaxDepotItems", |_, this, ()| {
            Ok(this.data().map(|group| group.max_depot_items))
        });
        methods.add_method("getMaxVipEntries", |_, this, ()| {
            Ok(this.data().map(|group| group.max_vip_entries))
        });
        methods.add_method("hasFlag", |_, this, flag: u32| {
            Ok(this.data().map(|group| flag < FLAG_COUNT && group.flags & (1 << flag) != 0))
        });
    }
}

/// `Group(id)`.
pub fn register_group(lua: &Lua) -> LuaResult<()> {
    let class = lua.create_table()?;
    let meta = lua.create_table()?;
    meta.set("__call", lua.create_function(|_, (_, id): (LuaValue, u8)| Ok(LuaGroup::new(id)))?)?;
    class.set_metatable(Some(meta));
    lua.globals().set("Group", class)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_reads_the_xml() {
        let lua = Lua::new();
        register_group(&lua).unwrap();
        lua.load(
            "local god = Group(6)
             assert(god:getName() == 'god' and god:getAccess() and god:getMaxVipEntries() == 200)
             assert(god == Group(6) and god ~= Group(1))
             assert(not Group(1):getAccess() and not Group(1):hasFlag(0))
             assert(Group(4):hasFlag(0) and not Group(4):hasFlag(200))
             assert(Group(99) == nil)",
        )
        .exec()
        .unwrap();
    }
}
