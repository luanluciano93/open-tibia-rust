//! Pages of the character in the cyclopedia. C++: `playerCyclopediaCharacterInfo`
//! and `PlayerCyclopedia`.

use crate::database::deaths;
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::kv_store::{self, KvValue};
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::lua::functions::achievement_functions as achievements;
use crate::network::OutputMessage;
use crate::server::protocol::protocolgame::character_pages::{
    self as pages, ItemCounts, StoreSummary, Unlocked,
};
use crate::server::protocol::protocolgame::send::{self, ContainerMark};
use crate::creatures::player::Player;
use crate::utils::definitions::CreatureId;

const SLOT_STORE_INBOX: u8 = 11;

/// Info kinds of the client (`CyclopediaCharacterInfoType_t`).
pub(super) mod kind {
    pub const BASE: u8 = 0;
    pub const GENERAL: u8 = 1;
    pub const DEATHS: u8 = 3;
    pub const KILLS: u8 = 4;
    pub const ACHIEVEMENTS: u8 = 5;
    pub const ITEMS: u8 = 6;
    pub const LOOKS: u8 = 7;
    pub const STORE: u8 = 8;
    pub const INSPECTION: u8 = 9;
    pub const BADGES: u8 = 10;
    pub const TITLES: u8 = 11;
    pub const WHEEL: u8 = 12;
    pub const OFFENCE: u8 = 13;
    pub const DEFENCE: u8 = 14;
    pub const MISC: u8 = 15;
}

/// `player.<guid>.summary.<key>`: what was bought in the store.
pub(crate) fn summary_scope(player: &Player, key: &str) -> kv_store::KvScope {
    kv_store::scoped("player").scoped(&player.id.to_string()).scoped("summary").scoped(key)
}

pub(crate) fn summary_amount(scope: &kv_store::KvScope) -> u32 {
    match scope.get("amount") {
        Some(KvValue::Int(amount)) => amount.max(0) as u32,
        Some(KvValue::Double(amount)) => amount as u32,
        _ => 0,
    }
}

fn count<'a>(items: impl IntoIterator<Item = &'a Item>) -> ItemCounts {
    let mut counts = ItemCounts::new();
    for item in items {
        pages::count_items(&mut counts, item);
    }
    counts
}

fn write_items(msg: &mut OutputMessage, player: &Player) {
    let worn = (1..SLOT_STORE_INBOX).filter_map(|slot| player.get_inventory_item(slot));
    let store = player.get_inventory_item(SLOT_STORE_INBOX).and_then(|item| item.container.as_ref());
    let stash = player.stash_items.iter().map(|(&id, &amount)| ((id, 0), amount)).collect();
    pages::item_summary(
        msg,
        [
            &count(worn),
            &count(store.iter().flat_map(|inbox| &inbox.items)),
            &stash,
            &count(player.depot().flatten()),
            &count(&player.depot_inbox.items),
        ],
    );
}

fn write_store(msg: &mut OutputMessage, player: &Player) {
    const HIRELING_SKILLS: [(u8, &str); 4] =
        [(1, "banker"), (2, "cooker"), (3, "steward"), (4, "trader")];
    let own = kv_store::scoped("player").scoped(&player.id.to_string());
    let bought = |key: &str| summary_amount(&summary_scope(player, key)) as u8;
    let skills = own.scoped("hireling-skills");
    let house = summary_scope(player, "house-items");
    let mut house_items: Vec<_> = house
        .keys()
        .iter()
        .filter_map(|key| key.split_once('.')?.0.parse::<u16>().ok())
        .filter_map(|id| {
            let amount = summary_amount(&house.scoped(&id.to_string())) as u8;
            Some((id, get_item_type(id)?.name.as_str(), amount))
        })
        .collect();
    house_items.sort_unstable();
    let boost = own.get("daily-reward-xp-boost").and_then(|left| left.as_f64());
    let summary = StoreSummary {
        daily_boost: boost.unwrap_or(0.0) as u32,
        prey_cards: bought("prey-cards"),
        instant_rewards: bought("instant-rewards"),
        hirelings: bought("hirelings"),
        hireling_skills: HIRELING_SKILLS
            .into_iter()
            .filter(|(_, name)| skills.get(name).is_some())
            .map(|(id, _)| id)
            .collect(),
        house_items,
    };
    pages::store_summary(msg, player, &summary);
}

impl GameWorld {
    pub(crate) fn handle_cyclopedia_character_info(
        &mut self,
        id: CreatureId,
        character: u32,
        info: u8,
        page: u16,
        per_page: u16,
    ) {
        const NO_DATA: u8 = 1;
        const NOT_ALLOWED: u8 = 2;
        let Some(player) = self.players.get(&id) else { return };
        let mut msg = OutputMessage::new();
        if character != 0 && character != id && character != player.id {
            if info == kind::INSPECTION {
                return self.inspect_social_character(id, character);
            }
            send::send_cyclopedia_character_no_data(&mut msg, info, NOT_ALLOWED);
            return self.send_raw(id, &msg);
        }
        match info {
            kind::BASE => return self.send_cyclopedia_character_base_information(id),
            kind::GENERAL => {
                let Some(creature) = self.creatures.get(&id) else { return };
                pages::general_stats(&mut msg, player, creature);
            }
            kind::DEATHS | kind::KILLS => return self.send_death_page(id, info, page, per_page),
            kind::ACHIEVEMENTS => self.write_achievements(&mut msg, player),
            kind::ITEMS => write_items(&mut msg, player),
            kind::LOOKS => send::send_cyclopedia_character_outfits_mounts(&mut msg, player),
            kind::STORE => write_store(&mut msg, player),
            kind::INSPECTION => return self.send_character_inspection(id, player),
            kind::BADGES => pages::badges(&mut msg, player),
            kind::TITLES => pages::titles(&mut msg, player),
            kind::WHEEL => return self.handle_open_wheel(id),
            kind::OFFENCE => pages::offence_stats(&mut msg, player),
            kind::DEFENCE => pages::defence_stats(&mut msg, player),
            kind::MISC => pages::misc_stats(&mut msg, player),
            _ => send::send_cyclopedia_character_no_data(&mut msg, info, NO_DATA),
        }
        self.send_raw(id, &msg);
    }

    fn write_achievements(&self, msg: &mut OutputMessage, player: &Player) {
        let unlocked = self.lua.as_ref().map(|lua| achievements::unlocked(lua, player.id));
        let unlocked = unlocked.transpose().unwrap_or_else(|error| {
            tracing::error!("Achievements of {}: {error}", player.name);
            None
        });
        let unlocked = unlocked.unwrap_or_default();
        let lines: Vec<_> = unlocked
            .iter()
            .map(|(achievement, time)| Unlocked {
                id: achievement.id,
                time: *time,
                secret: achievement.secret,
                name: &achievement.name,
                description: &achievement.description,
                grade: achievement.grade,
            })
            .collect();
        pages::achievements(msg, achievements::points(player.id), &lines);
    }

    /// Reads a page of the deaths or kills without holding the game.
    fn send_death_page(&self, id: CreatureId, info: u8, page: u16, per_page: u16) {
        let page = page.max(1);
        let per_page = per_page.clamp(5, 30);
        let Some(player) = self.players.get(&id) else { return };
        let Some(sender) = self.player_senders.get(&id).cloned() else { return };
        let (guid, name) = (player.id, player.name.clone());
        let write = move |deaths, kills| {
            let mut msg = OutputMessage::new();
            if info == kind::DEATHS {
                let (pages, lines): (u16, Vec<_>) = deaths;
                pages::recent_deaths(&mut msg, page, pages, &lines);
            } else {
                let (pages, lines): (u16, Vec<_>) = kills;
                pages::recent_kills(&mut msg, page, pages, &lines);
            }
            let _ = sender.send(WorldToPlayerMessage::RawMessage { data: msg.to_raw() });
        };
        let Some((pool, handle)) = Self::db_context() else {
            return write(Default::default(), Default::default());
        };
        handle.spawn(async move {
            let (mut own, mut kills) = Default::default();
            let read = if info == kind::DEATHS {
                deaths::recent_deaths(pool, guid, page, per_page).await.map(|read| own = read)
            } else {
                deaths::recent_kills(pool, &name, page, per_page).await.map(|read| kills = read)
            };
            if let Err(error) = read {
                tracing::error!("Cyclopedia deaths of {name}: {error}");
            }
            write(own, kills);
        });
    }

    /// Equipment, outfit, level and vocation of `subject`.
    pub(crate) fn send_character_inspection(&self, player_id: CreatureId, subject: &Player) {
        use crate::server::protocol::protocolgame::send::{
            send_cyclopedia_character_inspection, InspectionItem,
        };
        let Some(creature) = self.creatures.get(&subject.creature_id) else { return };
        let equipped: Vec<InspectionItem<'_>> = (1..=SLOT_STORE_INBOX)
            .filter_map(|slot| Some((slot, subject.inventory[usize::from(slot)].as_ref()?)))
            .map(|(slot, item)| InspectionItem {
                slot,
                item,
                mark: if subject.creature_id == player_id {
                    subject.container_mark(item)
                } else {
                    ContainerMark::None
                },
                imbuement_icons: (0..item.imbuement_slot_count())
                    .filter_map(|slot| item.get_imbuement(slot))
                    .filter_map(|(id, _)| crate::game::imbuement_system::get_imbuement(id.into()))
                    .map(|imbuement| imbuement.icon_id)
                    .collect(),
                descriptions: crate::items::description::inspect(item),
            })
            .collect();
        let extra = if subject.creature_id == player_id {
            subject.own_inspection_lines()
        } else {
            Vec::new()
        };
        let mut msg = crate::network::output::OutputMessage::new();
        send_cyclopedia_character_inspection(
            &mut msg,
            &subject.name,
            &creature.outfit,
            subject.level as u16,
            subject.vocation_name(),
            &equipped,
            subject.current_title_name(),
            &extra,
        );
        self.send_raw(player_id, &msg);
    }

    /// Send 0xDA cyclopedia character base info for `player_id`.
    /// Used after friend-system title updates so the UI reflects the change.
    pub(crate) fn send_cyclopedia_character_base_information(&mut self, player_id: CreatureId) {
        let Some(player) = self.players.get(&player_id) else { return };
        let Some(creature) = self.creatures.get(&player_id) else { return };
        let voc_name = player.vocation_name();
        let mut msg = crate::network::output::OutputMessage::new();
        crate::server::protocol::protocolgame::send::send_cyclopedia_character_base_info(
            &mut msg,
            &player.name,
            voc_name,
            player.level as u16,
            &creature.outfit,
            player.current_title_name(),
        );
        self.send_to_player(
            player_id,
            WorldToPlayerMessage::RawMessage {
                data: msg.to_raw(),
            },
        );
    }
}
