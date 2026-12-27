//! House system.
//!
//! Maps to C++ `src/map/house/house.hpp`.

use crate::utils::definitions::{CreatureId, HouseId, Position};

/// Access level for house doors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum HouseAccessLevel {
    None = 0,
    Guest = 1,
    SubOwner = 2,
    Owner = 3,
}

/// House definition.
#[derive(Debug, Clone)]
pub struct House {
    pub id: HouseId,
    pub name: String,
    pub owner_id: CreatureId,
    pub entry_position: Position,
    /// Optional exit position. When `Some`, used by `house:getExitPosition()`
    /// in Lua to teleport the leaving player. When `None`, the caller falls
    /// back to the house's town temple position. Mirrors C++
    /// `House::getExitPosition()` which returns the configured exit override
    /// or the town temple as fallback.
    ///
    /// NOTE (sessao 71): the runtime House actually used at game time is
    /// `game::house_system::House`, which now also carries an `exit_pos:
    /// Option<Position>` populated by `HouseSystem::apply_xml_overrides`
    /// from `houses.xml` (`<house exit_x exit_y exit_z>` attrs). This
    /// struct (`world::house::House`) remains an alternative shape from
    /// earlier iterations; merging both is tracked outside this gap.
    pub exit_pos: Option<Position>,
    pub rent: u32,
    pub size: u32, // Number of SQMs
    pub beds: u8,
    pub town_id: u32,
    pub guild_hall: bool,

    /// Unix timestamp (seconds) when the next rent is due. `0` means "rent not
    /// yet computed" (e.g. freshly loaded or `rent == 0`). Mirrors C++
    /// `House::paidUntil`. Compared against `now()` by [`House::is_overdue`].
    pub paid_until: u64,

    /// Players with access (sub-owners, guests).
    pub access_list: Vec<HouseAccess>,

    /// Tile positions that belong to this house.
    pub tiles: Vec<Position>,
}

/// House access entry.
#[derive(Debug, Clone)]
pub struct HouseAccess {
    pub player_id: CreatureId,
    pub level: HouseAccessLevel,
}

impl House {
    pub fn new(id: HouseId, name: String) -> Self {
        Self {
            id,
            name,
            owner_id: 0,
            entry_position: Position::default(),
            exit_pos: None,
            rent: 0,
            size: 0,
            beds: 0,
            town_id: 0,
            guild_hall: false,
            paid_until: 0,
            access_list: Vec::new(),
            tiles: Vec::new(),
        }
    }

    /// Returns true when the house has rent due and `now` is past the
    /// `paid_until` deadline. Mirrors C++ `House::isOverdue` (used by the
    /// rent timer to evict the owner). A house with `rent == 0` is never
    /// overdue regardless of `paid_until`.
    pub fn is_overdue(&self, now: u64) -> bool {
        self.rent > 0 && self.paid_until > 0 && now > self.paid_until
    }

    /// Collect the tile positions whose contents must be cleaned out when the
    /// owner loses the house (eviction or transfer). The actual tile mutation
    /// is done by the caller (typically `game/house_system.rs`) — this
    /// helper just exposes the canonical list, mirroring C++
    /// `House::removeLoseItems` which iterates `houseTiles` and clears
    /// player-dropped items. Returns a clone of `self.tiles` for ergonomics.
    pub fn collect_tiles_for_cleanup(&self) -> Vec<Position> {
        self.tiles.clone()
    }

    pub fn is_owned(&self) -> bool {
        self.owner_id != 0
    }

    pub fn has_access(&self, player_id: CreatureId) -> bool {
        // player_id=0 (anonymous/no player) must NEVER match a default-owned
        // (owner_id=0) house. Mirrors C++ House::getHouseAccessLevel which
        // requires a valid player and is gated by Player::getGUID().
        if player_id != 0 && player_id == self.owner_id {
            return true;
        }
        if player_id == 0 {
            return false;
        }
        self.access_list.iter().any(|a| a.player_id == player_id)
    }

    pub fn get_access_level(&self, player_id: CreatureId) -> HouseAccessLevel {
        // Same invariant as has_access: id=0 is never owner of an unowned house.
        if player_id != 0 && player_id == self.owner_id {
            return HouseAccessLevel::Owner;
        }
        if player_id == 0 {
            return HouseAccessLevel::None;
        }
        self.access_list
            .iter()
            .find(|a| a.player_id == player_id)
            .map(|a| a.level)
            .unwrap_or(HouseAccessLevel::None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_house() -> House {
        House::new(7, "Test Hut".to_string())
    }

    #[test]
    fn test_house_new_defaults() {
        let h = make_house();
        assert_eq!(h.id, 7);
        assert_eq!(h.name, "Test Hut");
        assert_eq!(h.owner_id, 0);
        assert_eq!(h.rent, 0);
        assert!(!h.is_owned());
        assert!(h.access_list.is_empty());
        assert!(h.tiles.is_empty());
    }

    #[test]
    fn test_house_is_owned_after_set() {
        let mut h = make_house();
        assert!(!h.is_owned());
        h.owner_id = 100;
        assert!(h.is_owned());
    }

    #[test]
    fn test_house_owner_has_access_implicitly() {
        let mut h = make_house();
        h.owner_id = 500;
        assert!(h.has_access(500));
        assert_eq!(h.get_access_level(500), HouseAccessLevel::Owner);
    }

    #[test]
    fn test_house_access_list_grants_guest() {
        let mut h = make_house();
        h.owner_id = 1;
        h.access_list.push(HouseAccess {
            player_id: 100,
            level: HouseAccessLevel::Guest,
        });
        h.access_list.push(HouseAccess {
            player_id: 200,
            level: HouseAccessLevel::SubOwner,
        });

        assert!(h.has_access(100));
        assert!(h.has_access(200));
        assert!(!h.has_access(999));

        assert_eq!(h.get_access_level(100), HouseAccessLevel::Guest);
        assert_eq!(h.get_access_level(200), HouseAccessLevel::SubOwner);
        assert_eq!(h.get_access_level(999), HouseAccessLevel::None);
    }

    #[test]
    fn test_house_access_levels_repr() {
        // Os enum values devem casar com o C++ HouseAccessLevel_t.
        assert_eq!(HouseAccessLevel::None as u8, 0);
        assert_eq!(HouseAccessLevel::Guest as u8, 1);
        assert_eq!(HouseAccessLevel::SubOwner as u8, 2);
        assert_eq!(HouseAccessLevel::Owner as u8, 3);
    }

    #[test]
    fn test_house_owner_overrides_access_list_lookup() {
        // Se um access_list entry casa com o owner_id, o has_access trata como
        // owner — e get_access_level retorna Owner antes de varrer a lista.
        let mut h = make_house();
        h.owner_id = 100;
        // Mesmo player como guest na lista por engano.
        h.access_list.push(HouseAccess {
            player_id: 100,
            level: HouseAccessLevel::Guest,
        });
        assert_eq!(h.get_access_level(100), HouseAccessLevel::Owner);
    }

    #[test]
    fn test_house_size_and_beds_assignable() {
        let mut h = make_house();
        h.size = 25;
        h.beds = 3;
        h.town_id = 4;
        h.guild_hall = true;
        h.entry_position = Position::new(100, 200, 7);

        assert_eq!(h.size, 25);
        assert_eq!(h.beds, 3);
        assert_eq!(h.town_id, 4);
        assert!(h.guild_hall);
        assert_eq!(h.entry_position, Position::new(100, 200, 7));
    }

    #[test]
    fn test_house_owner_id_zero_not_owner_lookup() {
        // Player com id 0 (npc/inexistente) nao deve virar owner por engano.
        let h = make_house();
        // owner_id = 0 (default). Player com id 0 NAO conta como dono.
        assert!(!h.is_owned());
        // Regression: anonymous (player_id=0) must NOT match unowned house.
        // Mirrors C++ House::getHouseAccessLevel: requires valid Player ptr +
        // a real GUID. Antes do fix, has_access(0) retornava true porque
        // 0 == owner_id padrao.
        assert!(!h.has_access(0));
        assert_eq!(h.get_access_level(0), HouseAccessLevel::None);
    }

    #[test]
    fn test_house_anonymous_id_zero_never_grants_access() {
        // Mesmo com a casa pertencendo a alguem, id=0 nunca deve ter acesso
        // (a menos que esteja explicitamente na access_list, o que nao deve
        // acontecer porque o C++ usa GUIDs validos).
        let mut h = make_house();
        h.owner_id = 500;
        assert!(!h.has_access(0));
        assert_eq!(h.get_access_level(0), HouseAccessLevel::None);
    }

    // ════════════════════════════════════════════════════════════════════
    // Sessao 45 — Fase 9o: cobertura adicional para House
    // ════════════════════════════════════════════════════════════════════

    #[test]
    fn test_house_clone_preserves_all_fields() {
        let mut h = House::new(99, "Cloneable".to_string());
        h.owner_id = 42;
        h.entry_position = Position::new(10, 20, 7);
        h.exit_pos = Some(Position::new(15, 25, 7));
        h.rent = 5000;
        h.size = 30;
        h.beds = 4;
        h.town_id = 5;
        h.guild_hall = true;
        h.access_list.push(HouseAccess { player_id: 1, level: HouseAccessLevel::Guest });
        h.tiles.push(Position::new(11, 20, 7));

        let c = h.clone();
        assert_eq!(c.id, 99);
        assert_eq!(c.name, "Cloneable");
        assert_eq!(c.owner_id, 42);
        assert_eq!(c.entry_position, Position::new(10, 20, 7));
        assert_eq!(c.exit_pos, Some(Position::new(15, 25, 7)));
        assert_eq!(c.rent, 5000);
        assert_eq!(c.size, 30);
        assert_eq!(c.beds, 4);
        assert_eq!(c.town_id, 5);
        assert!(c.guild_hall);
        assert_eq!(c.access_list.len(), 1);
        assert_eq!(c.tiles.len(), 1);
    }

    #[test]
    fn test_house_access_clone_preserves_fields() {
        let a = HouseAccess { player_id: 7, level: HouseAccessLevel::SubOwner };
        let b = a.clone();
        assert_eq!(b.player_id, 7);
        assert_eq!(b.level, HouseAccessLevel::SubOwner);
    }

    #[test]
    fn test_house_access_level_partial_eq() {
        assert_eq!(HouseAccessLevel::Owner, HouseAccessLevel::Owner);
        assert_ne!(HouseAccessLevel::Guest, HouseAccessLevel::SubOwner);
        assert_ne!(HouseAccessLevel::None, HouseAccessLevel::Owner);
    }

    #[test]
    fn test_house_access_level_copy_trait() {
        let a = HouseAccessLevel::Owner;
        let b = a;
        assert_eq!(a, b);
    }

    #[test]
    fn test_house_has_access_no_owner_no_list() {
        let h = make_house();
        // FIXED sessao 57: id=0 (anonymous/no-player) NAO ganha mais owner access
        // em casas unowned (owner_id=0). Veja test_house_anonymous_id_zero_never_grants_access.
        assert!(!h.has_access(0));
        assert!(!h.has_access(1));
        assert!(!h.has_access(u32::MAX));
    }

    /// **FIX sessao 57**: quando player_id=0 (anonymous/inexistente),
    /// `has_access` retorna `false` mesmo se owner_id=0 (default). Antes da
    /// fix, `0 == owner_id` granted owner access — vulneravel a abuse.
    #[test]
    fn test_house_has_access_player_zero_returns_true_default_owner() {
        let h = make_house();
        assert!(!h.has_access(0), "id=0 anonymous nunca grants access (post-fix sessao 57)");
    }

    #[test]
    fn test_house_owner_cannot_be_in_subowner_list_no_dup_lookup() {
        let mut h = make_house();
        h.owner_id = 100;
        h.access_list.push(HouseAccess { player_id: 100, level: HouseAccessLevel::Guest });
        // Owner short-circuit garante Owner level mesmo com entrada Guest.
        assert_eq!(h.get_access_level(100), HouseAccessLevel::Owner);
        assert!(h.has_access(100));
    }

    #[test]
    fn test_house_get_access_level_for_unknown_player() {
        let mut h = make_house();
        h.owner_id = 1;
        h.access_list.push(HouseAccess { player_id: 100, level: HouseAccessLevel::Guest });
        assert_eq!(h.get_access_level(999), HouseAccessLevel::None);
        assert_eq!(h.get_access_level(2), HouseAccessLevel::None);
    }

    #[test]
    fn test_house_multiple_access_entries_each_resolved_correctly() {
        let mut h = make_house();
        h.owner_id = 1;
        for i in 10..20u32 {
            let level = match i % 3 {
                0 => HouseAccessLevel::Guest,
                1 => HouseAccessLevel::SubOwner,
                _ => HouseAccessLevel::Guest,
            };
            h.access_list.push(HouseAccess { player_id: i, level });
        }
        assert_eq!(h.access_list.len(), 10);
        for i in 10..20u32 {
            let expected = match i % 3 {
                0 => HouseAccessLevel::Guest,
                1 => HouseAccessLevel::SubOwner,
                _ => HouseAccessLevel::Guest,
            };
            assert_eq!(h.get_access_level(i), expected);
        }
    }

    #[test]
    fn test_house_tiles_can_span_multiple_floors() {
        let mut h = make_house();
        h.tiles.push(Position::new(100, 100, 7));
        h.tiles.push(Position::new(100, 100, 6));
        h.tiles.push(Position::new(100, 100, 5));
        assert_eq!(h.tiles.len(), 3);
        let zs: Vec<u8> = h.tiles.iter().map(|p| p.z).collect();
        assert_eq!(zs, vec![7, 6, 5]);
    }

    #[test]
    fn test_house_id_zero_is_valid_struct_state() {
        // House::new(0, ...) cria uma casa com id=0 — o sistema usa id=0 como
        // sentinel "no house". Ainda assim a struct deve ser construivel.
        let h = House::new(0, "Sentinel".to_string());
        assert_eq!(h.id, 0);
        assert!(!h.is_owned());
    }

    #[test]
    fn test_house_max_field_values_storable() {
        let mut h = House::new(u32::MAX, "Big".to_string());
        h.owner_id = u32::MAX;
        h.rent = u32::MAX;
        h.size = u32::MAX;
        h.beds = u8::MAX;
        h.town_id = u32::MAX;

        assert_eq!(h.id, u32::MAX);
        assert_eq!(h.owner_id, u32::MAX);
        assert_eq!(h.rent, u32::MAX);
        assert_eq!(h.size, u32::MAX);
        assert_eq!(h.beds, u8::MAX);
        assert_eq!(h.town_id, u32::MAX);
    }

    #[test]
    fn test_house_guild_hall_default_false() {
        let h = make_house();
        assert!(!h.guild_hall);
    }

    #[test]
    fn test_house_entry_position_default_origin() {
        let h = make_house();
        assert_eq!(h.entry_position, Position::default());
        assert_eq!(h.entry_position.x, 0);
        assert_eq!(h.entry_position.y, 0);
        assert_eq!(h.entry_position.z, 0);
    }

    #[test]
    fn test_house_exit_pos_default_none() {
        // exit_pos is None by default (caller falls back to town temple).
        let h = make_house();
        assert_eq!(h.exit_pos, None);
    }

    #[test]
    fn test_house_exit_pos_assignable() {
        let mut h = make_house();
        h.exit_pos = Some(Position::new(150, 75, 7));
        assert_eq!(h.exit_pos, Some(Position::new(150, 75, 7)));
    }

    #[test]
    fn test_house_access_first_match_wins_in_get_access_level() {
        // Se houver entries duplicadas, o primeiro match na ordem do vec ganha.
        let mut h = make_house();
        h.owner_id = 1;
        h.access_list.push(HouseAccess { player_id: 50, level: HouseAccessLevel::SubOwner });
        h.access_list.push(HouseAccess { player_id: 50, level: HouseAccessLevel::Guest });
        // O primeiro entry (SubOwner) vence porque .find() retorna o primeiro.
        assert_eq!(h.get_access_level(50), HouseAccessLevel::SubOwner);
    }

    #[test]
    fn test_house_remove_owner_revokes_access() {
        let mut h = make_house();
        h.owner_id = 50;
        assert!(h.has_access(50));
        h.owner_id = 0;
        // Owner=0 default -> agora id=50 nao e' mais owner.
        // Mas surpresa: id=0 ainda passa por has_access (documentado acima).
        assert!(!h.has_access(50));
    }

    #[test]
    fn test_house_access_level_distinct_values_have_distinct_repr() {
        let levels = [
            HouseAccessLevel::None,
            HouseAccessLevel::Guest,
            HouseAccessLevel::SubOwner,
            HouseAccessLevel::Owner,
        ];
        let mut reprs: Vec<u8> = levels.iter().map(|l| *l as u8).collect();
        reprs.sort_unstable();
        reprs.dedup();
        assert_eq!(reprs.len(), 4, "todos repr distintos");
    }

    #[test]
    fn test_house_access_list_can_grow_unbounded() {
        let mut h = make_house();
        h.owner_id = 1;
        for i in 10..1010u32 {
            h.access_list.push(HouseAccess { player_id: i, level: HouseAccessLevel::Guest });
        }
        assert_eq!(h.access_list.len(), 1000);
        assert_eq!(h.get_access_level(500), HouseAccessLevel::Guest);
        assert_eq!(h.get_access_level(2000), HouseAccessLevel::None);
    }

    #[test]
    fn test_house_name_unicode_preserved() {
        let h = House::new(1, "Casa do João — Vila Nova".to_string());
        assert_eq!(h.name, "Casa do João — Vila Nova");
    }

    #[test]
    fn test_house_name_empty_allowed() {
        let h = House::new(1, String::new());
        assert!(h.name.is_empty());
    }

    #[test]
    fn test_house_set_size_via_field_no_validation() {
        // size e' u32 sem validacao de upper bound — caller decide.
        let mut h = make_house();
        h.size = 1_000_000;
        assert_eq!(h.size, 1_000_000);
    }

    #[test]
    fn test_house_beds_field_independent_of_size() {
        let mut h = make_house();
        h.beds = 0;
        h.size = 100;
        assert_eq!(h.beds, 0);
        h.beds = 5;
        assert_eq!(h.beds, 5);
    }

    #[test]
    fn test_house_access_level_debug_format() {
        // Sanity: os derives funcionam (Debug).
        let s = format!("{:?}", HouseAccessLevel::Owner);
        assert!(s.contains("Owner"));
    }

    #[test]
    fn test_house_struct_debug_format_includes_id() {
        let h = House::new(123, "Test".to_string());
        let s = format!("{:?}", h);
        assert!(s.contains("123"));
    }

    #[test]
    fn test_house_has_access_owner_overrides_empty_list() {
        let mut h = make_house();
        h.owner_id = 99;
        // sem nenhum access_list, owner ainda tem acesso
        assert!(h.has_access(99));
        assert_eq!(h.get_access_level(99), HouseAccessLevel::Owner);
    }

    #[test]
    fn test_house_subowner_distinguished_from_guest() {
        let mut h = make_house();
        h.owner_id = 1;
        h.access_list.push(HouseAccess { player_id: 10, level: HouseAccessLevel::Guest });
        h.access_list.push(HouseAccess { player_id: 20, level: HouseAccessLevel::SubOwner });
        assert_ne!(h.get_access_level(10), h.get_access_level(20));
    }

    #[test]
    fn test_house_tile_count_independent_of_access_count() {
        let mut h = make_house();
        for _ in 0..100 {
            h.tiles.push(Position::new(0, 0, 0));
        }
        for i in 1..50u32 {
            h.access_list.push(HouseAccess { player_id: i, level: HouseAccessLevel::Guest });
        }
        assert_eq!(h.tiles.len(), 100);
        assert_eq!(h.access_list.len(), 49);
    }

    #[test]
    fn test_house_fields_have_independent_assignment() {
        let mut h = make_house();
        h.owner_id = 1;
        h.rent = 100;
        h.size = 10;
        h.beds = 1;
        h.town_id = 2;
        h.guild_hall = true;

        // Modifica um campo, todos os outros mantem.
        h.owner_id = 99;
        assert_eq!(h.rent, 100);
        assert_eq!(h.size, 10);
        assert_eq!(h.beds, 1);
        assert_eq!(h.town_id, 2);
        assert!(h.guild_hall);
    }

    #[test]
    fn test_house_get_access_level_owner_short_circuits_before_iter() {
        // Se owner check passa, iteracao no access_list nao acontece —
        // sanity: testar com lista cheia de garbage entries.
        let mut h = make_house();
        h.owner_id = 5;
        for i in 10..1000u32 {
            h.access_list.push(HouseAccess { player_id: i, level: HouseAccessLevel::SubOwner });
        }
        // Mesmo com 990 entries, owner sempre ganha.
        assert_eq!(h.get_access_level(5), HouseAccessLevel::Owner);
    }

    #[test]
    fn test_house_new_name_owned_string() {
        let name = String::from("MyHouse");
        let h = House::new(1, name.clone());
        assert_eq!(h.name, name);
    }

    #[test]
    fn test_house_access_level_none_is_not_access() {
        let mut h = make_house();
        h.owner_id = 1;
        // Player que nao esta na lista tem level = None
        let lvl = h.get_access_level(42);
        assert_eq!(lvl, HouseAccessLevel::None);
    }

    #[test]
    fn test_house_rent_zero_default() {
        let h = make_house();
        assert_eq!(h.rent, 0);
    }

    #[test]
    fn test_house_size_zero_default() {
        let h = make_house();
        assert_eq!(h.size, 0);
    }

    #[test]
    fn test_house_can_store_diagonal_tile_layout() {
        let mut h = make_house();
        for i in 0..10u16 {
            h.tiles.push(Position::new(100 + i, 100 + i, 7));
        }
        assert_eq!(h.tiles.len(), 10);
        assert_eq!(h.tiles.first().unwrap().x, 100);
        assert_eq!(h.tiles.last().unwrap().x, 109);
    }

    #[test]
    fn test_house_owner_change_triggers_access_loss_for_old_owner() {
        let mut h = make_house();
        h.owner_id = 100;
        assert!(h.has_access(100));
        h.owner_id = 200;
        // Old owner perde acesso (nao esta na access list).
        assert!(!h.has_access(100));
        assert!(h.has_access(200));
    }

    #[test]
    fn test_house_access_list_chain_lookup_skips_other_levels() {
        let mut h = make_house();
        h.owner_id = 1;
        h.access_list.push(HouseAccess { player_id: 10, level: HouseAccessLevel::Guest });
        h.access_list.push(HouseAccess { player_id: 11, level: HouseAccessLevel::Guest });
        h.access_list.push(HouseAccess { player_id: 12, level: HouseAccessLevel::Guest });
        // Lookup de id=11 deve retornar Guest (no meio da lista).
        assert_eq!(h.get_access_level(11), HouseAccessLevel::Guest);
    }
}
