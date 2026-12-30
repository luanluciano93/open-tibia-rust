//! Looking at things and inspecting items.
//!
//! C++ `Game::playerLookAt`, `playerLookInBattleList`, `playerLookInTrade`,
//! `playerInspectItem` and the `getDescription` of the creatures. The text the
//! player reads is put together by the scripts, from those descriptions.

use mlua::prelude::*;

use crate::creatures::monster::monster::get_monster_type;
use crate::creatures::player::combat_state::{FLAG_CAN_SENSE_INVISIBILITY, FLAG_IS_GAME_TESTER};
use crate::creatures::player::player::Player;
use crate::game::game::GameWorld;
use crate::game::trade::flattened;
use crate::game::player_death::subject_pronoun;
use crate::enums::creature::{PlayerPronoun, VocationType};
use crate::io::appearances::{get_appearance_flags, is_item_on_top};
use crate::items::description::{self, capitalized};
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::lua::creature_events::creature_value;
use crate::lua::event_dispatch::dispatch_event_callback;
use crate::lua::events_xml;
use crate::lua::functions::item_functions::push_item_ref;
use crate::lua::functions::item_ref;
use crate::lua::functions::position_functions::make_position_table;
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send::{self, ContainerMark};
use crate::utils::definitions::{CreatureId, Position};
use crate::world::map::Map;

const MESSAGE_FAILURE: u8 = 21;
/// `x` of the positions inside the inventory and the windows.
const HELD: u16 = 0xFFFF;
/// Distance the scripts receive when somebody looks at themself.
const SELF: i32 = -1;
const ANOTHER_FLOOR: i32 = 15;

const INSPECT_CYCLOPEDIA: u8 = 3;
const INSPECT_PROFICIENCY: u8 = 4;

enum Seen {
    Creature(CreatureId),
    Item { item: Item, index: Option<usize>, position: Position },
}

/// C++ `internalGetThing` leaves out what hangs on the other side of a wall.
fn is_behind_wall(map: &Map, tile: Position, from: Position, item: &Item) -> bool {
    let hangs = get_item_type(item.type_id).is_some_and(|it| it.flags.hangable)
        || get_appearance_flags(item.type_id).is_some_and(|flags| flags.hangable);
    if !hangs {
        return false;
    }
    let Some(entry) = map.get_tile(&tile) else {
        return false;
    };
    let mut walls = entry.items.iter().filter_map(|item| get_item_type(item.type_id));
    let Some(wall) = walls.find(|it| it.is_vertical || it.is_horizontal) else {
        return false;
    };
    if wall.is_vertical { from.x + 1 == tile.x } else { from.y + 1 == tile.y }
}

/// Top item one does not look through, or the ground.
fn item_on_tile(map: &Map, position: Position) -> Option<(Item, Option<usize>)> {
    let tile = map.get_tile(&position)?;
    let solid = |id| get_appearance_flags(id).is_none_or(|flags| !flags.look_through);
    let find = |on_top: bool| {
        tile.items
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, item)| Some(u32::from(item.type_id)) != tile.ground)
            .find(|(_, item)| is_item_on_top(item.type_id) == on_top && solid(item.type_id))
    };
    match find(false).or_else(|| find(true)) {
        Some((index, entry)) => Some((map.full_item(&position, entry), Some(index))),
        None => Some((Item::from_type(tile.ground? as u16, 1), None)),
    }
}

impl GameWorld {
    fn position_of(&self, id: CreatureId) -> Option<Position> {
        self.creatures.get(&id).map(|creature| creature.position)
    }

    /// C++ `Player::canSeeCreature`.
    pub(crate) fn can_see_creature(&self, player_id: CreatureId, id: CreatureId) -> bool {
        if player_id == id {
            return true;
        }
        let Some(player) = self.players.get(&player_id) else {
            return false;
        };
        let staff = player.is_access();
        match self.players.get(&id) {
            Some(other) => staff || !other.ghost_mode,
            None => {
                staff
                    || player.has_flag(FLAG_CAN_SENSE_INVISIBILITY)
                    || self.creatures.get(&id).is_some_and(|creature| !creature.is_invisible())
            }
        }
    }

    fn thing_at(&mut self, player_id: CreatureId, position: Position, creatures: bool) -> Option<Seen> {
        let from = self.position_of(player_id)?;
        if position.x == HELD {
            return self.held_thing(player_id, position, from);
        }
        let map = self.map.read();
        if creatures {
            let there = map.get_tile(&position)?.creatures.iter().rev();
            if let Some(id) = there.copied().find(|id| self.can_see_creature(player_id, *id)) {
                return Some(Seen::Creature(id));
            }
        }
        let (item, index) = item_on_tile(&map, position)?;
        let hidden = is_behind_wall(&map, position, from, &item);
        (!hidden).then_some(Seen::Item { item, index, position })
    }

    fn held_thing(&mut self, player_id: CreatureId, position: Position, from: Position) -> Option<Seen> {
        let player = self.players.get(&player_id)?;
        let (item, place) = match position.window() {
            None => (player.inventory.get(usize::from(position.y))?.as_ref()?, from),
            Some(cid) => {
                let window = player.open_containers.get(&cid)?;
                let item = window.items.get(window.index_of_slot(position.z))?;
                (item, window.position.unwrap_or(from))
            }
        };
        Some(Seen::Item { item: item.clone(), index: None, position: place })
    }

    fn look_distance(&self, player_id: CreatureId, target: Position) -> Option<i32> {
        let from = self.position_of(player_id)?;
        if !Self::can_see_position(&from, &target) {
            return None;
        }
        let distance = from.x.abs_diff(target.x).max(from.y.abs_diff(target.y));
        let floor = if from.z == target.z { 0 } else { ANOTHER_FLOOR };
        Some(i32::from(distance) + floor)
    }

    /// The event of `events.xml` and the callbacks of the same name.
    fn fire_look(&self, event: &str, callback: &str, args: impl FnOnce(&Lua) -> LuaResult<Vec<LuaValue>>) {
        let Some(lua) = self.lua.as_ref() else {
            return;
        };
        let args = match args(lua) {
            Ok(args) => args,
            Err(e) => return tracing::error!("{callback}: {e:?}"),
        };
        if let Some(event_function) = events_xml::event(lua, event) {
            if let Err(e) = event_function.call::<()>(LuaMultiValue::from_vec(args.clone())) {
                tracing::error!("{event}: {e:?}");
            }
        }
        dispatch_event_callback(lua, callback, &args);
    }

    pub(crate) fn look_at(&mut self, player_id: CreatureId, position: Position) {
        let seen = self.thing_at(player_id, position, true).and_then(|seen| {
            let distance = match &seen {
                Seen::Creature(id) if *id == player_id => SELF,
                Seen::Creature(_) => self.look_distance(player_id, position)?,
                Seen::Item { position, .. } => self.look_distance(player_id, *position)?,
            };
            Some((seen, distance))
        });
        let Some((seen, distance)) = seen else {
            return self.send_text_message(player_id, MESSAGE_FAILURE, "Sorry, not possible.");
        };
        let held = match &seen {
            Seen::Item { item, .. } if position.x == HELD => self.path_of_held(player_id, position, item.type_id),
            _ => None,
        };
        self.fire_look("Player:onLook", "playerOnLook", |lua| {
            let thing = match &seen {
                Seen::Creature(id) => creature_value(lua, Some(*id)),
                Seen::Item { item, .. } if position.x == HELD => match &held {
                    Some(path) => item_ref::push_held(lua, player_id, path)?,
                    None => item_ref::push_loose(lua, item.clone())?,
                },
                Seen::Item { item, index, .. } => {
                    push_item_ref(lua, None, item.type_id, Some(position), *index, item.count)?
                }
            };
            Ok(vec![
                creature_value(lua, Some(player_id)),
                thing,
                LuaValue::Table(make_position_table(lua, position)?),
                LuaValue::Integer(distance.into()),
            ])
        });
    }

    /// Where the item of a slot or of a window is among what the player carries.
    fn path_of_held(&mut self, player_id: CreatureId, position: Position, type_id: u16) -> Option<Vec<u16>> {
        let player = self.players.get_mut(&player_id)?;
        player.store_open_windows();
        player.held_path(position).filter(|path| player.held_item(path, type_id).is_some())
    }

    pub(crate) fn look_in_battle_list(&mut self, player_id: CreatureId, target_id: CreatureId) {
        let Some(target) = self.position_of(target_id) else {
            return;
        };
        if !self.can_see_creature(player_id, target_id) {
            return;
        }
        let Some(distance) = self.look_distance(player_id, target) else {
            return;
        };
        let distance = if player_id == target_id { SELF } else { distance };
        self.fire_look("Player:onLookInBattleList", "playerOnLookInBattleList", |lua| {
            Ok(vec![
                creature_value(lua, Some(player_id)),
                creature_value(lua, Some(target_id)),
                LuaValue::Integer(distance.into()),
            ])
        });
    }

    pub(crate) fn look_in_trade(&mut self, player_id: CreatureId, counter_offer: bool, index: u8) {
        let Some(trade) = self.active_trades.get(&player_id) else {
            return;
        };
        let partner_id = trade.partner_id;
        let owner = if counter_offer { partner_id } else { player_id };
        // 0 is what is offered, and the next ones are inside it.
        let offer = self.active_trades.get(&owner).and_then(|trade| trade.offer.as_ref());
        let offered = offer.and_then(|offer| flattened(&offer.item).get(usize::from(index)).copied().cloned());
        let (Some(item), Some(from), Some(to)) =
            (offered, self.position_of(player_id), self.position_of(owner))
        else {
            return;
        };
        let distance = from.x.abs_diff(to.x).max(from.y.abs_diff(to.y));
        self.fire_look("Player:onLookInTrade", "playerOnLookInTrade", |lua| {
            Ok(vec![
                creature_value(lua, Some(player_id)),
                creature_value(lua, Some(partner_id)),
                item_ref::push_loose(lua, item.clone())?,
                LuaValue::Integer(distance.into()),
            ])
        });
    }

    /// What a creature is called when looked at, after "You see ".
    pub fn describe_creature(&self, id: CreatureId, distance: i32) -> String {
        if let Some(player) = self.players.get(&id) {
            return self.describe_player(player, distance == SELF);
        }
        let name = if let Some(npc) = self.npcs.get(&id) {
            npc.kind.description.clone()
        } else if let Some(kind) = self.monsters.get(&id).and_then(|m| get_monster_type(&m.type_name)) {
            kind.name_description.clone()
        } else {
            self.creatures.get(&id).map(|creature| creature.name.clone()).unwrap_or_default()
        };
        format!("{name}.")
    }

    fn describe_player(&self, player: &Player, own: bool) -> String {
        let pronoun = capitalized(subject_pronoun(player));
        let verb = match player.pronoun {
            PlayerPronoun::They => "are",
            _ => "is",
        };
        // Beginning of every sentence: "You are" or "She is".
        let is = if own { "You are".to_string() } else { format!("{pronoun} {verb}") };
        let title = match player.current_title_name() {
            "" => String::new(),
            title => format!(", {title}"),
        };
        let mut text = match (own, player.is_access()) {
            (true, _) => format!("yourself{title}."),
            (false, true) => format!("{}{title}.", player.name),
            (false, false) => format!("{} (Level {}){title}.", player.name, player.level),
        };

        let group = player.group().map_or("", |group| group.name.as_str());
        text += &if player.is_access() {
            format!(" {is} {group}.")
        } else if player.has_flag(FLAG_IS_GAME_TESTER) {
            format!(" {is} a {group}.")
        } else if player.vocation == VocationType::None {
            format!(" {} no vocation.", if own { "You have".into() } else { format!("{pronoun} has") })
        } else {
            let vocation = crate::io::xml::get_vocation(player.vocation as u16);
            format!(" {is} {}.", vocation.map_or("", |vocation| vocation.description.as_str()))
        };
        let loyalty = &player.progress.loyalty_title;
        if !loyalty.is_empty() {
            let vowel = !own && loyalty.starts_with(['A', 'E', 'I', 'O', 'U']);
            text += &format!(" {is} {} {loyalty}.", if vowel { "an" } else { "a" });
        }
        if player.is_vip() {
            text += &format!(" {is} VIP.");
        }
        if let Some(party) = player.party_id.and_then(|id| self.parties.get(&id)) {
            let start = if own { "Your party has".into() } else { format!("{is} in a party with") };
            text += &format!(
                " {start} {} and {}.",
                counted(party.members.len(), "member"),
                counted(party.invites.len(), "pending invitation"),
            );
        }
        text + &self.describe_guild(player, &is).unwrap_or_default()
    }

    fn describe_guild(&self, player: &Player, is: &str) -> Option<String> {
        const TOO_MANY: u32 = 1000;
        let guild = self.guild_system.get(player.guild_id?)?;
        let rank = guild.get_rank_by_level(player.guild_rank?)?;
        if guild.member_count_total >= TOO_MANY {
            return None;
        }
        let nick = match player.guild_nick.as_str() {
            "" => String::new(),
            nick => format!(" ({nick})"),
        };
        Some(format!(
            " {is} {} of the {}{nick}, which has {}, {} of them online.",
            rank.name,
            guild.name,
            counted(guild.member_count_total as usize, "member"),
            guild.members_online_count(),
        ))
    }

    /// C++ `Game::playerInspectItem` of something on the ground or carried.
    pub(crate) fn inspect_item_at(&mut self, player_id: CreatureId, position: Position) {
        let Some(Seen::Item { item, .. }) = self.thing_at(player_id, position, false) else {
            return self.send_text_message(player_id, MESSAGE_FAILURE, "Sorry, not possible.");
        };
        let own = position.x == HELD;
        let holder = self.players.get(&player_id).filter(|_| own);
        let mark = holder.map_or(ContainerMark::None, |player| player.container_mark(&item));
        let mut msg = OutputMessage::new();
        let seen = (&item, mark);
        send::send_item_inspection(&mut msg, player_id, 0, seen, &description::inspect(&item));
        self.send_raw(player_id, &msg);
    }

    /// The same for a type: a shop, the cyclopedia or the proficiency window.
    pub(crate) fn inspect_item_type(&self, player_id: CreatureId, inspection: u8, item_id: u16, count: u8) {
        let Some(it) = get_item_type(item_id) else {
            return;
        };
        let window = match inspection {
            INSPECT_CYCLOPEDIA => 1,
            INSPECT_PROFICIENCY => 2,
            _ => 0,
        };
        let item = Item::from_type(item_id, count.max(1).into());
        let mut msg = OutputMessage::new();
        send::send_item_inspection(&mut msg, player_id, window, (&item, ContainerMark::None), &description::inspect_type(it));
        self.send_raw(player_id, &msg);
    }
}

fn counted(amount: usize, what: &str) -> String {
    format!("{amount} {what}{}", if amount == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::enums::creature::CreatureType;
    use crate::creatures::player::party::Party;

    const VIEWER: CreatureId = 0x1000_0001;
    const OTHER: CreatureId = 0x1000_0002;

    fn world() -> GameWorld {
        let mut world = GameWorld::default();
        for (id, name) in [(VIEWER, "Ana"), (OTHER, "Bia")] {
            let mut player = Player::new(id, id);
            player.name = name.into();
            player.level = 20;
            player.pronoun = PlayerPronoun::They;
            world.players.insert(id, player);
            world.creatures.insert(id, Creature::new(id, name.into(), CreatureType::Player));
        }
        world
    }

    #[test]
    fn a_player_is_described_to_others_and_to_themself() {
        let mut world = world();
        assert_eq!(world.describe_creature(OTHER, 1), "Bia (Level 20). They has no vocation.");
        assert_eq!(world.describe_creature(OTHER, SELF), "yourself. You have no vocation.");
        let mut party = Party::new(OTHER);
        party.invites.push(VIEWER);
        world.parties.insert(1, party);
        world.players.get_mut(&OTHER).unwrap().party_id = Some(1);
        assert!(world
            .describe_creature(OTHER, 1)
            .ends_with(" They are in a party with 1 member and 1 pending invitation."));
    }

    #[test]
    fn a_ghost_is_seen_only_by_the_staff() {
        let mut world = world();
        world.players.get_mut(&OTHER).unwrap().ghost_mode = true;
        assert!(!world.can_see_creature(VIEWER, OTHER));
        assert!(world.can_see_creature(OTHER, OTHER));
        world.players.get_mut(&VIEWER).unwrap().set_group(6);
        assert!(world.can_see_creature(VIEWER, OTHER));
    }
}
