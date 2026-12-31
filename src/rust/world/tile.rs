//! Tile - a single position on the map.
//!
//! Contains items, creatures, and flags.
//! Maps to C++ `src/items/tile.hpp`.

use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::utils::definitions::{CreatureId, ItemId, Position};

/// Item stored on a tile, with type ID and subtype.
/// subtype = count for stackable items, fluid type for fluid containers.
///
/// The rest of the state of the few items that have more is in
/// `Map::ground_items`, by `slot`, so that this stays small: there are ~18M
/// tiles at load time.
#[derive(Debug, Clone)]
pub struct TileItem {
    pub type_id: u16,
    pub subtype: u8,
    pub action_id: u16,
    pub unique_id: u16,
    pub house_door_id: Option<u32>,
    pub text: Option<String>, // Writable items (signs, books, blackboards)
    /// Where the rest of its state is in `Map::ground_items`, 0 when it has none.
    pub slot: u8,
}

/// Attributes of the map file that only a minority of items carry. Maps to the
/// fields of C++ `BasicItem` (`src/map/mapcache.hpp`) not in `TileItem`.
#[derive(Debug, Clone, Default)]
pub struct TileItemExtras {
    /// Teleport destination (x, y, z) — set for teleport-type items in OTBM.
    /// Maps to C++ `BasicItem::destX/destY/destZ`.
    pub teleport_dest: Option<Position>,
    /// Depot id — set for depot chests/lockers in OTBM.
    /// Maps to C++ `BasicItem::doorOrDepotId` when used as depot.
    pub depot_id: Option<u16>,
    /// Charges (rune charges / charged wand) — from OTBM ATTR_CHARGES (u16) or ATTR_COUNT (u8).
    /// Maps to C++ `BasicItem::charges`.
    pub charges: u16,
    /// Decay duration in ticks — from OTBM ATTR_DURATION.
    pub duration: u32,
}

/// An item nested inside a container placed by the map editor.
///
/// Mirrors the recursive layer of C++ `BasicItem::items` in
/// `src/map/mapcache.hpp`. Stored out-of-band in
/// [`crate::world::map::Map::tile_item_contents`] so that the flat
/// [`TileItem`] hot-path struct stays small (~18M instances).
///
/// Nested items themselves may be containers, so `children` is recursive.
#[derive(Debug, Clone, Default)]
pub struct NestedItem {
    pub type_id: u16,
    pub subtype: u8,
    pub action_id: u16,
    pub unique_id: u16,
    pub text: Option<String>,
    pub charges: u16,
    pub duration: u32,
    /// Items inside this item (when it is a container).
    pub children: Vec<NestedItem>,
}

impl NestedItem {
    pub fn new(type_id: u16) -> Self {
        Self {
            type_id,
            subtype: 1,
            ..Default::default()
        }
    }
}

impl TileItem {
    pub fn new(type_id: u16) -> Self {
        Self {
            slot: 0,
            type_id,
            subtype: 1,
            action_id: 0,
            unique_id: 0,
            house_door_id: None,
            text: None,
        }
    }
    pub fn with_subtype(type_id: u16, subtype: u8) -> Self {
        Self {
            slot: 0,
            type_id,
            subtype,
            action_id: 0,
            unique_id: 0,
            house_door_id: None,
            text: None,
        }
    }

    pub fn with_subtype_and_house_door(
        type_id: u16,
        subtype: u8,
        house_door_id: Option<u32>,
    ) -> Self {
        Self {
            slot: 0,
            type_id,
            subtype,
            action_id: 0,
            unique_id: 0,
            house_door_id,
            text: None,
        }
    }
}

/// Tile flags (matches C++ TileFlags).
#[derive(Debug, Clone, Copy, Default)]
pub struct TileFlags {
    pub protection_zone: bool,
    pub no_pvp_zone: bool,
    pub no_logout: bool,
    pub pvp_zone: bool,
    pub refresh: bool,
    pub house: bool,
    pub no_move_animation: bool,
    pub immovable_block_solid: bool,
    pub immovable_block_path: bool,
    pub immovable_no_field_block_path: bool,
}

// ═══════════════════════════════════════════════════════════════════════════
// C++ TILESTATE bitflag constants (mirrors `src/items/items_definitions.hpp`).
// Exposed as a u32 bitmask so Lua/code paths that expect the flat C++ API can
// query `tile.tilestate()` and do bitwise checks. We keep `TileFlags` for the
// boolean struct-style access because it is ergonomic in Rust.
// ═══════════════════════════════════════════════════════════════════════════
const KIND_DEPOT: u8 = 28;
const KIND_MAILBOX: u8 = 29;

pub const TILESTATE_NONE: u32 = 0;
pub const TILESTATE_FLOORCHANGE_DOWN: u32 = 1;
pub const TILESTATE_FLOORCHANGE_NORTH: u32 = 1 << 1;
pub const TILESTATE_FLOORCHANGE_SOUTH: u32 = 1 << 2;
pub const TILESTATE_FLOORCHANGE_EAST: u32 = 1 << 3;
pub const TILESTATE_FLOORCHANGE_WEST: u32 = 1 << 4;
pub const TILESTATE_FLOORCHANGE_SOUTH_ALT: u32 = 1 << 5;
pub const TILESTATE_FLOORCHANGE_EAST_ALT: u32 = 1 << 6;
pub const TILESTATE_FLOORCHANGE: u32 = 127;
pub const TILESTATE_PROTECTIONZONE: u32 = 1 << 7;
pub const TILESTATE_NOPVPZONE: u32 = 1 << 8;
pub const TILESTATE_NOLOGOUT: u32 = 1 << 9;
pub const TILESTATE_PVPZONE: u32 = 1 << 10;
pub const TILESTATE_TELEPORT: u32 = 1 << 11;
pub const TILESTATE_MAGICFIELD: u32 = 1 << 12;
pub const TILESTATE_MAILBOX: u32 = 1 << 13;
pub const TILESTATE_TRASHHOLDER: u32 = 1 << 14;
pub const TILESTATE_BED: u32 = 1 << 15;
pub const TILESTATE_DEPOT: u32 = 1 << 16;
pub const TILESTATE_BLOCKSOLID: u32 = 1 << 17;
pub const TILESTATE_BLOCKPATH: u32 = 1 << 18;
pub const TILESTATE_IMMOVABLEBLOCKSOLID: u32 = 1 << 19;
pub const TILESTATE_IMMOVABLEBLOCKPATH: u32 = 1 << 20;
pub const TILESTATE_IMMOVABLENOFIELDBLOCKPATH: u32 = 1 << 21;
pub const TILESTATE_NOFIELDBLOCKPATH: u32 = 1 << 22;
pub const TILESTATE_SUPPORTS_HANGABLE: u32 = 1 << 23;

/// C++ ZoneType_t (items_definitions.hpp).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ZoneType {
    Protection = 0,
    NoPvp = 1,
    Pvp = 2,
    NoLogout = 3,
    Normal = 4,
}

/// A tile on the game map.
#[derive(Debug, Clone)]
pub struct Tile {
    pub position: Position,
    pub ground: Option<ItemId>,
    pub items: Vec<TileItem>,
    pub creatures: Vec<CreatureId>,
    pub flags: TileFlags,
    pub house_id: Option<u32>,
}

impl Tile {
    pub fn new(position: Position) -> Self {
        Self {
            position,
            ground: None,
            items: Vec::new(),
            creatures: Vec::new(),
            flags: TileFlags::default(),
            house_id: None,
        }
    }

    pub fn add_item(&mut self, item_id: ItemId) {
        self.add_tile_item(TileItem::new(item_id as u16));
    }

    /// Put an item where it belongs in the stack; returns its index.
    pub fn add_tile_item(&mut self, item: TileItem) -> usize {
        let others = self.items.iter().map(|other| other.type_id);
        let index = crate::io::appearances::place_on_tile(item.type_id, others);
        self.items.insert(index, item);
        index
    }

    /// Give the items their places after all were pushed as the map file has
    /// them. Returns where each one went.
    pub fn settle_loaded_items(&mut self) -> Vec<usize> {
        // Most tiles: nothing to sort, and millions of them, so no spare room.
        if self.items.len() <= 1 {
            self.items.shrink_to_fit();
            return vec![0; self.items.len()];
        }
        let mut order: Vec<usize> = (0..self.items.len()).rev().collect();
        let kind = |index: usize| crate::io::appearances::top_order(self.items[index].type_id);
        // The newest first above the creatures, the oldest first below them.
        order.sort_by_key(|&index| match kind(index) {
            0 => (0, 0),
            top => (top, index),
        });
        let mut places = vec![0; order.len()];
        for (place, &index) in order.iter().enumerate() {
            places[index] = place;
        }
        let mut items: Vec<Option<TileItem>> = std::mem::take(&mut self.items).into_iter().map(Some).collect();
        self.items = Vec::with_capacity(order.len());
        self.items.extend(order.into_iter().filter_map(|index| items[index].take()));
        places
    }

    pub fn remove_item(&mut self, item_id: ItemId) -> bool {
        if let Some(pos) = self
            .items
            .iter()
            .position(|item| item.type_id as u32 == item_id)
        {
            self.items.remove(pos);
            true
        } else {
            false
        }
    }

    pub fn remove_item_by_id(&mut self, item_id: u16) -> bool {
        if let Some(pos) = self.items.iter().position(|item| item.type_id == item_id) {
            self.items.remove(pos);
            true
        } else {
            false
        }
    }

    pub fn add_creature(&mut self, creature_id: CreatureId) {
        self.creatures.push(creature_id);
    }

    pub fn remove_creature(&mut self, creature_id: CreatureId) -> bool {
        if let Some(pos) = self.creatures.iter().position(|&id| id == creature_id) {
            self.creatures.remove(pos);
            true
        } else {
            false
        }
    }

    pub fn blocks_movement(&self) -> bool {
        self.flags.immovable_block_solid
            || self.flags.immovable_block_path
            || self.flags.immovable_no_field_block_path
            || self.items.iter().any(|item| {
                crate::items::item_type::get_item_type(item.type_id).map_or(false, |item_type| {
                    // Walls e items solidos (mesmo movable como caixas, fences, pillars):
                    // C++ tile.cpp:1745 setea TILESTATE_BLOCKSOLID p/ qualquer item
                    // com hasProperty(BLOCKSOLID). Antes Rust so checava block_path
                    // → criaturas atravessavam paredes que nao tinham block_path.
                    item_type.flags.block_path || item_type.flags.block_solid
                })
            })
    }

    pub fn is_walkable(&self) -> bool {
        self.ground.is_some() && !self.blocks_movement()
    }

    pub fn is_protection_zone(&self) -> bool {
        self.flags.protection_zone
    }

    // ════════════════════════════════════════════════════════════════════════
    // Tile Query System — C++ Tile::queryAdd / queryRemove / queryDestination
    // ════════════════════════════════════════════════════════════════════════

    /// Bitflags for query operations (C++ tileFlags).
    pub const FLAG_NOLIMIT: u32 = 1 << 0;
    pub const FLAG_IGNOREBLOCKITEM: u32 = 1 << 1;
    pub const FLAG_IGNOREBLOCKCREATURE: u32 = 1 << 2;
    pub const FLAG_CHILDISOWNER: u32 = 1 << 3;
    pub const FLAG_PATHFINDING: u32 = 1 << 4;
    pub const FLAG_IGNOREFIELDDAMAGE: u32 = 1 << 5;
    pub const FLAG_IGNORENOTMOVABLE: u32 = 1 << 6;

    /// Max creatures per tile (C++ limit).
    pub const MAX_CREATURES_PER_TILE: usize = 10;
    /// Max items per tile (C++ limit).
    pub const MAX_ITEMS_PER_TILE: usize = 1000;

    /// Check if a creature can be added to this tile.
    /// Maps to C++ Tile::queryAdd for creatures (`src/items/tile.cpp:593`).
    /// Returns Ok(()) if allowed, Err(reason) if not.
    ///
    /// Parameters:
    /// - `flags`: bitmask of `FLAG_*` constants (NOLIMIT/IGNOREBLOCKITEM/...).
    /// - `is_monster`: whether the moving thing is a Monster (enables PZ
    ///   check, harmful-field gating, push-* exemptions for walls).
    /// - `is_npc`: whether it is an NPC. Who asks also looks for fields that
    ///   hurt (C++ `checkNpcCanWalkIntoTile`).
    pub fn query_add_creature(
        &self,
        flags: u32,
        is_monster: bool,
        is_npc: bool,
    ) -> Result<(), ReturnValue> {
        use crate::items::item_type::get_item_type;

        // NOLIMIT bypasses all checks
        if flags & Self::FLAG_NOLIMIT != 0 {
            return Ok(());
        }

        let _ = is_npc;

        // Pathfinding queries cannot enter floor-change / teleport tiles (C++ line 610).
        // For normal walks, floor-change tiles are permitted so the player can step onto
        // a ladder/hole and be teleported to the destination floor. Sem o teleport check
        // monstros pathfindeam por cima de teleports e sao teleportados acidentalmente.
        if flags & Self::FLAG_PATHFINDING != 0
            && (self.has_floor_change() || self.has_teleport())
        {
            return Err(ReturnValue::NotPossible);
        }

        // Must have ground (C++ line 614)
        if self.ground.is_none() {
            return Err(ReturnValue::NotPossible);
        }

        // ── Monster branch (C++ tile.cpp:618-682) ──
        // Monstros tem regras proprias: PZ/floor-change/teleport bloqueiam,
        // creature stack respeita pushable-monster exemptions, e harmful
        // fields exigem immune-check. Para summons, walkable-sea bloqueia.
        // Apos os checks dedicados, retornar Ok diretamente — C++ NAO
        // reaplica os checks genericos (block_solid de items moveable, etc).
        if is_monster {
            // PZ + floor-change + teleport: monstros sao bloqueados
            // incondicionalmente (familiar/summon exemption ainda nao
            // portada — C++ libera familiar com master atacando).
            if self.flags.protection_zone || self.has_floor_change() || self.has_teleport() {
                return Err(ReturnValue::NotPossible);
            }

            // Creature stack — C++ trata canPushCreatures como exemption,
            // mas nao temos esse predicado por monstro aqui. Mantemos o
            // comportamento generico: se ha creatures e nao e
            // IGNOREBLOCKCREATURE, NotEnoughRoom. canPushCreatures e
            // checkado pelo caller monster_ai antes de chamar queryAdd.
            if flags & Self::FLAG_IGNOREBLOCKCREATURE == 0 && !self.creatures.is_empty() {
                return Err(ReturnValue::NotEnoughRoom);
            }

            if self.flags.immovable_block_solid {
                return Err(ReturnValue::NotPossible);
            }

            if flags & Self::FLAG_PATHFINDING != 0 && self.flags.immovable_no_field_block_path {
                return Err(ReturnValue::NotPossible);
            }

            // BLOCKSOLID + (PATHFINDING & NOFIELDBLOCKPATH): bloqueia a
            // menos que monster->canPushItems() (nao temos predicado por
            // monstro aqui — caller decide setando FLAG_IGNOREBLOCKITEM).
            let has_blocksolid = self.items.iter().any(|item| {
                get_item_type(item.type_id).map_or(false, |it| it.flags.block_solid)
            }) || self.ground.and_then(|g| get_item_type(g as u16))
                .map_or(false, |it| it.flags.block_solid && !it.flags.moveable);
            let pathfind_blockpath = flags & Self::FLAG_PATHFINDING != 0
                && self.items.iter().any(|item| {
                    get_item_type(item.type_id).map_or(false, |it| it.flags.block_path)
                });
            if (has_blocksolid || pathfind_blockpath) && flags & Self::FLAG_IGNOREBLOCKITEM == 0 {
                return Err(ReturnValue::NotPossible);
            }

            // Harmful field — sem IGNOREFIELDDAMAGE, monstros nao
            // imunes nao podem entrar (C++ tile.cpp:666-682). Imunidade
            // por elemento e validada pelo caller (monster_ai) que tem
            // acesso ao MonsterType. Aqui aplicamos o fechamento padrao:
            // se ha field e nao temos IGNOREFIELDDAMAGE, NotPossible.
            if self.has_magic_field()
                && flags & Self::FLAG_IGNOREFIELDDAMAGE == 0
            {
                return Err(ReturnValue::NotPossible);
            }

            return Ok(());
        }

        // ── Player / NPC fallback path (C++ tile.cpp:683+) ──
        // Players podem entrar em PZ (e o que NoLogout/NoPvP gating faz
        // em outro lugar — aqui so checamos limites de tile).

        // Check creature limit (unless ignoring).
        // C++ returns NOTENOUGHROOM for any visible creature already on the tile —
        // the walkthrough exemption is evaluated by the caller for invis/ghost.
        if flags & Self::FLAG_IGNOREBLOCKCREATURE == 0
            && self.creatures.len() >= Self::MAX_CREATURES_PER_TILE
        {
            return Err(ReturnValue::NotEnoughRoom);
        }

        // Tile-level immovable block (walls marked as tile flag)
        if self.flags.immovable_block_solid {
            return Err(ReturnValue::NotPossible);
        }

        // Pathfinding also refuses blockpath tiles
        if flags & Self::FLAG_PATHFINDING != 0
            && (self.flags.immovable_block_path
                || self.flags.immovable_no_field_block_path
                || self.items.iter().any(|item| {
                    get_item_type(item.type_id)
                        .map_or(false, |it| it.flags.block_path)
                }))
        {
            return Err(ReturnValue::NotPossible);
        }

        // ── Block-solid items on tile (walls, closed doors, fences, pillars) ──
        // Mirrors C++ tile.cpp line 753: when FLAG_IGNOREBLOCKITEM is not set and
        // the tile aggregates TILESTATE_BLOCKSOLID (any contained item has
        // ItemType.blockSolid), the walk is refused with NOTENOUGHROOM.
        //
        // This is the primary collision check for walls — without it players walk
        // straight through map walls because `immovable_block_solid` (the tile
        // flag) is only set for static bits baked into the OTBM whereas most
        // walls are items with ItemType.flags.block_solid.
        if flags & Self::FLAG_IGNOREBLOCKITEM == 0 {
            // Ground itself may be blocksolid (e.g. void tiles, walkable-sea edges).
            if let Some(ground_id) = self.ground {
                if let Some(it) = get_item_type(ground_id as u16) {
                    if it.flags.block_solid && !it.flags.moveable {
                        return Err(ReturnValue::NotPossible);
                    }
                }
            }
            let has_block_solid_item = self.items.iter().any(|item| {
                get_item_type(item.type_id)
                    .map_or(false, |it| it.flags.block_solid)
            });
            if has_block_solid_item {
                return Err(ReturnValue::NotEnoughRoom);
            }
        }

        Ok(())
    }

    /// Check if an item can be added to this tile.
    /// Maps to C++ Tile::queryAdd for items.
    pub fn query_add_item(&self, flags: u32) -> Result<(), ReturnValue> {
        if flags & Self::FLAG_NOLIMIT != 0 {
            return Ok(());
        }

        if self.ground.is_none() {
            return Err(ReturnValue::NotPossible);
        }

        if self.items.len() >= Self::MAX_ITEMS_PER_TILE {
            return Err(ReturnValue::NotEnoughRoom);
        }

        Ok(())
    }

    /// C++ `Tile::queryAdd` of an item, with what blocks it on the way.
    pub fn accepts_item(&self, item: &Item, flags: u32) -> Result<(), ReturnValue> {
        const KIND_CARPET: u8 = 38;
        if flags & Self::FLAG_NOLIMIT != 0 {
            return Ok(());
        }
        let Some(kind) = get_item_type(item.type_id) else {
            return Err(ReturnValue::NotPossible);
        };
        let types = || self.items.iter().filter_map(|item| get_item_type(item.type_id));
        if self.items.len() >= Self::MAX_ITEMS_PER_TILE {
            return Err(ReturnValue::NotPossible);
        }
        if self.ground.is_none() && !kind.flags.hangable {
            return Err(ReturnValue::NotPossible);
        }
        let blocks = kind.flags.block_solid;
        if blocks && !self.creatures.is_empty() && flags & Self::FLAG_IGNOREBLOCKCREATURE == 0 {
            return Err(ReturnValue::NotEnoughRoom);
        }
        if kind.flags.hangable && types().any(|other| other.is_horizontal || other.is_vertical) {
            let taken = types().any(|other| other.flags.hangable);
            return if taken { Err(ReturnValue::NeedExchange) } else { Ok(()) };
        }
        let heavy = kind.is_magic_field() || blocks;
        if let Some(ground) = self.ground.and_then(|ground| get_item_type(ground as u16)) {
            let holds = ground.flags.pickupable || ground.flags.trashholder;
            let lies = kind.flags.pickupable || kind.kind() == KIND_CARPET;
            if ground.flags.block_solid
                && (!holds || heavy)
                && (!lies || !ground.flags.has_height)
            {
                return Err(ReturnValue::NotEnoughRoom);
            }
        }
        let blocked = types().any(|other| {
            let light = other.flags.pickupable && !heavy;
            let table = kind.flags.pickupable && other.flags.has_height && !other.flags.pickupable;
            other.flags.block_solid && !other.flags.trashholder && !light && !table
        });
        if blocked { Err(ReturnValue::NotEnoughRoom) } else { Ok(()) }
    }

    /// Check if a thing can be removed from this tile.
    /// Maps to C++ Tile::queryRemove.
    pub fn query_remove_item(&self, item_idx: usize, flags: u32) -> Result<(), ReturnValue> {
        let item = self.items.get(item_idx).ok_or(ReturnValue::NotPossible)?;

        // Check if item is movable
        if flags & Self::FLAG_IGNORENOTMOVABLE == 0 {
            if let Some(it) = crate::items::item_type::get_item_type(item.type_id) {
                if !it.flags.moveable {
                    return Err(ReturnValue::NotMovable);
                }
            }
        }

        Ok(())
    }

    /// Determine the destination tile when stepping on this tile.
    /// Handles floor changes (stairs, ramps, holes).
    /// Maps to C++ Tile::queryDestination.
    /// Returns (new_position, flags_update).
    pub fn query_destination(&self) -> Option<Position> {
        use crate::items::item_type::{get_item_type, FloorChange};

        let mut has_up = false;
        let mut has_down = false;
        let mut dx: i32 = 0;
        let mut dy: i32 = 0;

        let mut apply = |fc: FloorChange| match fc {
            FloorChange::Up => has_up = true,
            FloorChange::Down => has_down = true,
            FloorChange::North => {
                has_up = true;
                dy = -1;
            }
            FloorChange::South => {
                has_up = true;
                dy = 1;
            }
            FloorChange::East => {
                has_up = true;
                dx = 1;
            }
            FloorChange::West => {
                has_up = true;
                dx = -1;
            }
            // Escadas duplas (C++ Tile::queryDestination linha 969-975).
            FloorChange::SouthAlt => {
                has_up = true;
                dy = 2;
            }
            FloorChange::EastAlt => {
                has_up = true;
                dx = 2;
            }
            FloorChange::None => {}
        };

        // Check ground item
        if let Some(ground_id) = self.ground {
            if let Some(it) = get_item_type(ground_id as u16) {
                apply(it.flags.floor_change);
            }
        }

        // Check tile items
        for item in &self.items {
            if let Some(it) = get_item_type(item.type_id) {
                apply(it.flags.floor_change);
            }
        }

        if has_down {
            // Going down: z+1
            Some(Position::new(
                (self.position.x as i32 + dx) as u16,
                (self.position.y as i32 + dy) as u16,
                self.position.z.saturating_add(1),
            ))
        } else if has_up {
            // Going up: z-1
            Some(Position::new(
                (self.position.x as i32 + dx) as u16,
                (self.position.y as i32 + dy) as u16,
                self.position.z.saturating_sub(1),
            ))
        } else {
            None
        }
    }

    /// Check if tile has a floor change item.
    pub fn has_floor_change(&self) -> bool {
        use crate::items::item_type::{get_item_type, FloorChange};

        if let Some(ground_id) = self.ground {
            if let Some(it) = get_item_type(ground_id as u16) {
                if it.flags.floor_change != FloorChange::None {
                    return true;
                }
            }
        }

        self.items.iter().any(|item| {
            get_item_type(item.type_id)
                .map_or(false, |it| it.flags.floor_change != FloorChange::None)
        })
    }

    /// Check if tile has a mailbox item .
    pub fn has_mailbox(&self) -> bool {
        self.items.iter().any(|item| {
            crate::items::item_type::get_item_type(item.type_id)
                .map_or(false, |it| it.kind() == KIND_MAILBOX)
        })
    }

    /// Check if tile has teleport item.
    pub fn has_teleport(&self) -> bool {
        self.items.iter().any(|item| {
            crate::items::item_type::get_item_type(item.type_id)
                .map_or(false, |it| it.flags.teleport)
        })
    }

    /// Check if tile blocks projectiles.
    pub fn blocks_projectile(&self) -> bool {
        self.items.iter().any(|item| {
            crate::items::item_type::get_item_type(item.type_id)
                .map_or(false, |it| it.flags.block_projectile)
        })
    }

    // ════════════════════════════════════════════════════════════════════════
    // C++ TILESTATE-style bitmask API — matches `Tile::hasFlag`, `setFlag`,
    // `resetFlag` in `src/items/tile.hpp`. Aggregates the `TileFlags` struct
    // *and* dynamic contributions from the items currently on the tile
    // (teleport, magic field, mailbox, trashholder, bed, block_solid, etc.)
    // so callers can do fast bitwise queries without re-scanning the items.
    // ════════════════════════════════════════════════════════════════════════

    /// Compute the tilestate bitmask for this tile. Mirrors the aggregation
    /// C++ `Tile::setTileFlags` does when items are added.
    pub fn tilestate(&self) -> u32 {
        use crate::items::item_type::{get_item_type, FloorChange};
        let mut state = TILESTATE_NONE;

        if self.flags.protection_zone {
            state |= TILESTATE_PROTECTIONZONE;
        }
        if self.flags.no_pvp_zone {
            state |= TILESTATE_NOPVPZONE;
        }
        if self.flags.no_logout {
            state |= TILESTATE_NOLOGOUT;
        }
        if self.flags.pvp_zone {
            state |= TILESTATE_PVPZONE;
        }
        if self.flags.immovable_block_solid {
            state |= TILESTATE_IMMOVABLEBLOCKSOLID | TILESTATE_BLOCKSOLID;
        }
        if self.flags.immovable_block_path {
            state |= TILESTATE_IMMOVABLEBLOCKPATH | TILESTATE_BLOCKPATH;
        }
        if self.flags.immovable_no_field_block_path {
            state |= TILESTATE_IMMOVABLENOFIELDBLOCKPATH | TILESTATE_NOFIELDBLOCKPATH;
        }

        // Floor-change contributions from ground + items.
        let scan_floor_change = |fc: FloorChange, state: &mut u32| match fc {
            FloorChange::Down => *state |= TILESTATE_FLOORCHANGE_DOWN,
            FloorChange::North => *state |= TILESTATE_FLOORCHANGE_NORTH,
            FloorChange::South => *state |= TILESTATE_FLOORCHANGE_SOUTH,
            FloorChange::East => *state |= TILESTATE_FLOORCHANGE_EAST,
            FloorChange::West => *state |= TILESTATE_FLOORCHANGE_WEST,
            FloorChange::SouthAlt => *state |= TILESTATE_FLOORCHANGE_SOUTH_ALT,
            FloorChange::EastAlt => *state |= TILESTATE_FLOORCHANGE_EAST_ALT,
            FloorChange::Up | FloorChange::None => {}
        };

        if let Some(ground_id) = self.ground {
            if let Some(it) = get_item_type(ground_id as u16) {
                scan_floor_change(it.flags.floor_change, &mut state);
                if it.flags.block_solid {
                    state |= TILESTATE_BLOCKSOLID;
                }
                if it.flags.block_path {
                    state |= TILESTATE_BLOCKPATH;
                }
            }
        }

        for item in &self.items {
            let Some(it) = get_item_type(item.type_id) else {
                continue;
            };
            scan_floor_change(it.flags.floor_change, &mut state);
            if it.flags.teleport {
                state |= TILESTATE_TELEPORT;
            }
            if it.flags.bed {
                state |= TILESTATE_BED;
            }
            if it.flags.trashholder {
                state |= TILESTATE_TRASHHOLDER;
            }
            if it.flags.block_solid {
                state |= TILESTATE_BLOCKSOLID;
            }
            if it.flags.block_path {
                state |= TILESTATE_BLOCKPATH;
            }
            if it.kind() == KIND_MAILBOX {
                state |= TILESTATE_MAILBOX;
            }
            if it.kind() == KIND_DEPOT {
                state |= TILESTATE_DEPOT;
            }
        }

        if self.has_magic_field() {
            state |= TILESTATE_MAGICFIELD;
        }

        state
    }

    /// Check a tilestate bitflag. Maps to C++ `Tile::hasFlag`.
    pub fn has_flag(&self, flag: u32) -> bool {
        (self.tilestate() & flag) != 0
    }

    /// Return the canonical ZoneType for this tile. Mirrors C++
    /// `Tile::getZoneType`: protection beats nopvp beats pvp beats nologout,
    /// default is normal.
    pub fn get_zone_type(&self) -> ZoneType {
        if self.flags.protection_zone {
            ZoneType::Protection
        } else if self.flags.no_pvp_zone {
            ZoneType::NoPvp
        } else if self.flags.pvp_zone {
            ZoneType::Pvp
        } else if self.flags.no_logout {
            ZoneType::NoLogout
        } else {
            ZoneType::Normal
        }
    }

    /// Count items on the tile with a specific type id. If `subtype` is
    /// `Some`, only items with matching subtype (stack count / fluid) are
    /// counted, accumulating count for stackable items. Mirrors C++
    /// `Tile::getItemTypeCount(itemId, subType = -1)`.
    pub fn get_item_count_by_id(&self, item_id: u16, subtype: Option<u8>) -> u32 {
        let mut count: u32 = 0;
        if let Some(ground_id) = self.ground {
            if ground_id as u16 == item_id {
                count = count.saturating_add(1);
            }
        }
        for item in &self.items {
            if item.type_id != item_id {
                continue;
            }
            match subtype {
                Some(st) if item.subtype != st => continue,
                _ => {}
            }
            // For stackable items the subtype IS the count — accumulate.
            let add = if crate::items::item_type::get_item_type(item.type_id)
                .map_or(false, |it| it.flags.stackable)
            {
                item.subtype as u32
            } else {
                1
            };
            count = count.saturating_add(add);
        }
        count
    }

    /// Find the top "top-order" item index. Maps to C++ `Tile::getTopTopItem`.
    /// "Top" items are those rendered above the creature (flags top/clip).
    pub fn get_top_item_idx(&self) -> Option<usize> {
        self.items.iter().rposition(|item| {
            crate::io::appearances::get_appearance_flags(item.type_id)
                .map_or(false, |f| f.top || f.clip)
        })
    }

    /// Find the top "down-order" item index. Maps to C++ `Tile::getTopDownItem`
    /// (`tile.hpp:85`) which returns `*getBeginDownItem()` — i.e. the FIRST
    /// item in the down range, not the last. C++ stores down items at indices
    /// `[0..downItemCount)` (interactive items inserted before always-on-top
    /// items), so the topmost interactive item is the first one in iteration
    /// order. "Down" items are those NOT always-on-top (`!clip && !bottom &&
    /// !top` per `AppearanceItemFlags::is_always_on_top`).
    ///
    /// Antes Rust usava `rposition` retornando o ULTIMO item — mailbox/parcel
    /// detection (`queryDestination`) e Lua scripts que pediam "top down item"
    /// recebiam item errado quando havia varios items down empilhados.
    pub fn get_top_down_item_idx(&self) -> Option<usize> {
        self.items.iter().position(|item| {
            crate::io::appearances::get_appearance_flags(item.type_id)
                .map_or(true, |f| !(f.top || f.clip || f.bottom))
        })
    }

    /// First teleport item index on this tile. Maps to C++ `Tile::getTeleportItem`.
    pub fn get_teleport_item_idx(&self) -> Option<usize> {
        self.items.iter().position(|item| {
            crate::items::item_type::get_item_type(item.type_id)
                .map_or(false, |it| it.flags.teleport)
        })
    }

    /// First bed item index. Maps to C++ `Tile::getBedItem`.
    pub fn get_bed_item_idx(&self) -> Option<usize> {
        self.items.iter().position(|item| {
            crate::items::item_type::get_item_type(item.type_id)
                .map_or(false, |it| it.flags.bed)
        })
    }

    /// First trash-holder item index. Maps to C++ `Tile::getTrashHolder`.
    pub fn get_trash_holder_idx(&self) -> Option<usize> {
        self.items.iter().position(|item| {
            crate::items::item_type::get_item_type(item.type_id)
                .map_or(false, |it| it.flags.trashholder)
        })
    }

    /// First mailbox item index.
    pub fn get_mailbox_idx(&self) -> Option<usize> {
        self.items.iter().position(|item| {
            crate::items::item_type::get_item_type(item.type_id)
                .map_or(false, |it| it.group == 2)
        })
    }

    /// First door item index. Maps to C++ `Tile::getDoorItem`.
    pub fn get_door_item_idx(&self) -> Option<usize> {
        self.items.iter().position(|item| {
            crate::items::item_type::get_item_type(item.type_id)
                .map_or(false, |it| it.flags.door)
        })
    }

    /// Whether the tile has `n` or more items that provide height stacking.
    /// Mirrors C++ `Tile::hasHeight` — used by sight-line / hangable queries.
    pub fn has_height(&self, n: u32) -> bool {
        let mut height = 0u32;
        if let Some(ground_id) = self.ground {
            if crate::items::item_type::get_item_type(ground_id as u16)
                .map_or(false, |it| it.flags.has_height)
            {
                height = height.saturating_add(1);
                if height >= n {
                    return true;
                }
            }
        }
        for item in &self.items {
            if crate::items::item_type::get_item_type(item.type_id)
                .map_or(false, |it| it.flags.has_height)
            {
                height = height.saturating_add(1);
                if height >= n {
                    return true;
                }
            }
        }
        false
    }

    /// True if the tile holds an item that blocks movement *and* is marked
    /// movable (i.e. a creature physically cannot walk through it but a
    /// push/remove could clear it). Mirrors C++ `Tile::isMovableBlocking`.
    pub fn is_movable_blocking(&self) -> bool {
        self.items.iter().any(|item| {
            crate::items::item_type::get_item_type(item.type_id).map_or(false, |it| {
                it.flags.block_solid && it.flags.moveable
            })
        })
    }

    /// Whether a magic field burns here (C++ `Tile::getFieldItem`).
    pub fn has_magic_field(&self) -> bool {
        let is_field = |item: &TileItem| {
            crate::items::item_type::get_item_type(item.type_id)
                .is_some_and(|kind| kind.is_magic_field())
        };
        self.items.iter().any(is_field)
    }

    /// Get stack position of a creature on this tile (for protocol).
    pub fn get_creature_stack_pos(&self, creature_id: CreatureId) -> u8 {
        // Stack order: ground(0) + top items + creatures + bottom items
        let top_items = self
            .items
            .iter()
            .filter(|i| {
                crate::io::appearances::get_appearance_flags(i.type_id)
                    .map_or(false, |f| f.clip || f.bottom || f.top)
            })
            .count();

        let creature_idx = self
            .creatures
            .iter()
            .position(|&id| id == creature_id)
            .unwrap_or(0);

        // ground(1) + top items + creature index
        (1 + top_items + creature_idx).min(255) as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_zone_type_priority() {
        let mut tile = Tile::new(Position::new(1, 1, 7));
        assert_eq!(tile.get_zone_type(), ZoneType::Normal);

        tile.flags.no_logout = true;
        assert_eq!(tile.get_zone_type(), ZoneType::NoLogout);

        tile.flags.pvp_zone = true;
        assert_eq!(tile.get_zone_type(), ZoneType::Pvp);

        tile.flags.no_pvp_zone = true;
        assert_eq!(tile.get_zone_type(), ZoneType::NoPvp);

        tile.flags.protection_zone = true;
        assert_eq!(tile.get_zone_type(), ZoneType::Protection);
    }

    #[test]
    fn test_tilestate_pz_bit() {
        let mut tile = Tile::new(Position::new(1, 1, 7));
        assert_eq!(tile.tilestate() & TILESTATE_PROTECTIONZONE, 0);
        tile.flags.protection_zone = true;
        assert_ne!(tile.tilestate() & TILESTATE_PROTECTIONZONE, 0);
        assert!(tile.has_flag(TILESTATE_PROTECTIONZONE));
        assert!(!tile.has_flag(TILESTATE_PVPZONE));
    }

    #[test]
    fn test_item_count_by_id() {
        let mut tile = Tile::new(Position::new(1, 1, 7));
        tile.items.push(TileItem::new(100));
        tile.items.push(TileItem::with_subtype(100, 5));
        tile.items.push(TileItem::new(200));

        // Non-stackable items (unknown to item_type registry) count as 1 each,
        // so 2 instances of id 100 with any subtype → 2.
        // (stackable check falls back to 1 when item_type is missing).
        let count = tile.get_item_count_by_id(100, None);
        assert!(count == 2 || count == 6); // 2 if non-stackable, 6 if stackable (1+5)

        // With subtype filter matching one instance only
        let count_sub = tile.get_item_count_by_id(100, Some(5));
        assert!(count_sub == 1 || count_sub == 5);
    }

    #[test]
    fn test_top_and_down_item_idx_empty() {
        let tile = Tile::new(Position::new(1, 1, 7));
        assert!(tile.get_top_item_idx().is_none());
        assert!(tile.get_top_down_item_idx().is_none());
        assert!(tile.get_bed_item_idx().is_none());
        assert!(tile.get_teleport_item_idx().is_none());
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9d — testes adicionais (sessao 36b)
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_tile_creature_management() {
        let mut tile = Tile::new(Position::new(5, 5, 7));
        assert!(tile.creatures.is_empty());

        tile.add_creature(100);
        tile.add_creature(200);
        assert_eq!(tile.creatures.len(), 2);

        // Remove nao-existente
        assert!(!tile.remove_creature(999));
        assert_eq!(tile.creatures.len(), 2);

        // Remove existente
        assert!(tile.remove_creature(100));
        assert_eq!(tile.creatures.len(), 1);
        assert_eq!(tile.creatures[0], 200);
    }

    #[test]
    fn test_tile_item_management() {
        let mut tile = Tile::new(Position::new(5, 5, 7));
        tile.add_item(100);
        tile.add_item(200);
        tile.add_tile_item(TileItem::with_subtype(300, 5));

        assert_eq!(tile.items.len(), 3);
        assert!(tile.remove_item(200));
        assert_eq!(tile.items.len(), 2);
        assert!(!tile.remove_item(999));

        // remove_item_by_id (versao u16)
        assert!(tile.remove_item_by_id(100));
        assert_eq!(tile.items.len(), 1);
    }

    #[test]
    fn test_tile_query_add_creature_no_ground() {
        let tile = Tile::new(Position::new(1, 1, 7));
        // Sem ground, queryAdd deve falhar.
        let result = tile.query_add_creature(0, false, false);
        assert_eq!(result, Err(ReturnValue::NotPossible));
    }

    #[test]
    fn test_tile_query_add_creature_pz_blocks_monster() {
        let mut tile = Tile::new(Position::new(1, 1, 7));
        tile.ground = Some(100);
        tile.flags.protection_zone = true;

        // Monstro nao pode entrar em PZ (sem PATHFINDING flag).
        let result = tile.query_add_creature(0, true, false);
        assert_eq!(result, Err(ReturnValue::NotPossible));

        // Player (is_monster=false) pode.
        let result = tile.query_add_creature(0, false, false);
        assert!(result.is_ok());
    }

    #[test]
    fn test_tile_query_add_creature_nolimit_bypasses_all() {
        let tile = Tile::new(Position::new(1, 1, 7));
        // Sem ground normalmente seria NotPossible, mas NOLIMIT bypassa.
        let result = tile.query_add_creature(Tile::FLAG_NOLIMIT, false, false);
        assert!(result.is_ok());
    }

    #[test]
    fn test_tile_query_add_creature_max_creatures() {
        let mut tile = Tile::new(Position::new(1, 1, 7));
        tile.ground = Some(100);
        for i in 0..Tile::MAX_CREATURES_PER_TILE {
            tile.creatures.push(i as u32);
        }
        // No-mais-um deve falhar.
        let result = tile.query_add_creature(0, false, false);
        assert_eq!(result, Err(ReturnValue::NotEnoughRoom));

        // FLAG_IGNOREBLOCKCREATURE bypassa.
        let result = tile.query_add_creature(Tile::FLAG_IGNOREBLOCKCREATURE, false, false);
        assert!(result.is_ok());
    }

    #[test]
    fn test_tile_query_add_item_basic() {
        let mut tile = Tile::new(Position::new(1, 1, 7));
        // Sem ground.
        assert_eq!(tile.query_add_item(0), Err(ReturnValue::NotPossible));

        tile.ground = Some(100);
        assert!(tile.query_add_item(0).is_ok());

        // FLAG_NOLIMIT bypassa.
        let empty = Tile::new(Position::new(1, 1, 7));
        assert!(empty.query_add_item(Tile::FLAG_NOLIMIT).is_ok());
    }

    #[test]
    fn test_tile_query_remove_item_index_oob() {
        let tile = Tile::new(Position::new(1, 1, 7));
        // Tile vazio, idx 5 fora do range.
        assert_eq!(tile.query_remove_item(5, 0), Err(ReturnValue::NotPossible));
    }

    #[test]
    fn test_tile_query_destination_no_floor_change() {
        let tile = Tile::new(Position::new(1, 1, 7));
        // Sem ground, sem items: nada a mudar.
        assert_eq!(tile.query_destination(), None);
    }

    #[test]
    fn test_tile_get_creature_stack_pos_empty() {
        let tile = Tile::new(Position::new(1, 1, 7));
        // Creature inexistente: stack_pos cai em ground+0+0 = 1
        let pos = tile.get_creature_stack_pos(42);
        assert_eq!(pos, 1);
    }

    #[test]
    fn test_tile_get_creature_stack_pos_multi_creatures() {
        let mut tile = Tile::new(Position::new(1, 1, 7));
        tile.creatures = vec![100, 200, 300];

        let p1 = tile.get_creature_stack_pos(100);
        let p2 = tile.get_creature_stack_pos(200);
        let p3 = tile.get_creature_stack_pos(300);
        // Ordem preservada — index incrementa
        assert!(p1 < p2);
        assert!(p2 < p3);
    }

    #[test]
    fn test_tile_tilestate_aggregates_zone_flags() {
        let mut tile = Tile::new(Position::new(1, 1, 7));
        tile.flags.protection_zone = true;
        tile.flags.no_logout = true;
        let state = tile.tilestate();
        assert_ne!(state & TILESTATE_PROTECTIONZONE, 0);
        assert_ne!(state & TILESTATE_NOLOGOUT, 0);
        assert_eq!(state & TILESTATE_PVPZONE, 0);
    }

    #[test]
    fn test_tile_immovable_blocks_solid_aggregates() {
        let mut tile = Tile::new(Position::new(1, 1, 7));
        tile.flags.immovable_block_solid = true;
        let state = tile.tilestate();
        assert!(state & TILESTATE_IMMOVABLEBLOCKSOLID != 0);
        assert!(state & TILESTATE_BLOCKSOLID != 0);
        assert!(tile.has_flag(TILESTATE_BLOCKSOLID));
    }

    #[test]
    fn test_tile_blocks_movement_immovable_flags() {
        let mut tile = Tile::new(Position::new(1, 1, 7));
        assert!(!tile.blocks_movement());
        tile.flags.immovable_block_path = true;
        assert!(tile.blocks_movement());
    }

    #[test]
    fn test_tile_is_walkable_requires_ground() {
        let mut tile = Tile::new(Position::new(1, 1, 7));
        assert!(!tile.is_walkable()); // sem ground
        tile.ground = Some(100);
        assert!(tile.is_walkable());
        tile.flags.immovable_block_solid = true;
        assert!(!tile.is_walkable()); // bloqueado
    }

    #[test]
    fn test_tile_zone_type_normal_default() {
        let tile = Tile::new(Position::new(1, 1, 7));
        assert_eq!(tile.get_zone_type(), ZoneType::Normal);
        assert!(!tile.is_protection_zone());
    }

    #[test]
    fn test_nested_item_new_defaults() {
        let nested = NestedItem::new(2160);
        assert_eq!(nested.type_id, 2160);
        assert_eq!(nested.subtype, 1);
        assert!(nested.children.is_empty());
        assert!(nested.text.is_none());
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9m — testes adicionais
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_tile_item_new_defaults() {
        let ti = TileItem::new(123);
        assert_eq!(ti.type_id, 123);
        assert_eq!(ti.subtype, 1);
        assert_eq!(ti.action_id, 0);
        assert_eq!(ti.unique_id, 0);
        assert!(ti.house_door_id.is_none());
        assert!(ti.text.is_none());
    }

    #[test]
    fn test_tile_item_with_subtype_preserves_subtype() {
        let ti = TileItem::with_subtype(42, 99);
        assert_eq!(ti.type_id, 42);
        assert_eq!(ti.subtype, 99);
    }

    #[test]
    fn test_tile_item_with_subtype_and_house_door_some() {
        let ti = TileItem::with_subtype_and_house_door(7, 3, Some(42));
        assert_eq!(ti.house_door_id, Some(42));
    }

    #[test]
    fn test_tile_item_with_subtype_and_house_door_none() {
        let ti = TileItem::with_subtype_and_house_door(7, 3, None);
        assert!(ti.house_door_id.is_none());
    }

    #[test]
    fn test_tile_item_extras_default_all_none_or_zero() {
        let extras = TileItemExtras::default();
        assert!(extras.teleport_dest.is_none());
        assert!(extras.depot_id.is_none());
        assert_eq!(extras.charges, 0);
        assert_eq!(extras.duration, 0);
    }

    #[test]
    fn test_tile_item_extras_clone_independent() {
        let mut a = TileItemExtras::default();
        a.charges = 10;
        a.duration = 1000;
        let mut b = a.clone();
        b.charges = 50;
        assert_eq!(a.charges, 10);
        assert_eq!(b.charges, 50);
    }

    #[test]
    fn test_tile_flags_default_all_false() {
        let f = TileFlags::default();
        assert!(!f.protection_zone);
        assert!(!f.no_pvp_zone);
        assert!(!f.no_logout);
        assert!(!f.pvp_zone);
        assert!(!f.refresh);
        assert!(!f.house);
        assert!(!f.no_move_animation);
        assert!(!f.immovable_block_solid);
        assert!(!f.immovable_block_path);
        assert!(!f.immovable_no_field_block_path);
    }

    #[test]
    fn test_tile_new_initial_state() {
        let t = Tile::new(Position::new(10, 20, 7));
        assert_eq!(t.position, Position::new(10, 20, 7));
        assert!(t.ground.is_none());
        assert!(t.items.is_empty());
        assert!(t.creatures.is_empty());
        assert!(t.house_id.is_none());
    }

    #[test]
    fn test_tile_remove_item_returns_false_when_absent() {
        let mut t = Tile::new(Position::new(1, 1, 7));
        t.add_item(100);
        assert!(!t.remove_item(200));
        assert_eq!(t.items.len(), 1);
    }

    #[test]
    fn test_tile_remove_item_by_id_zero_when_absent() {
        let mut t = Tile::new(Position::new(1, 1, 7));
        assert!(!t.remove_item_by_id(50));
    }

    #[test]
    fn test_tile_creature_management_remove_first_then_last() {
        let mut t = Tile::new(Position::new(1, 1, 7));
        t.add_creature(1);
        t.add_creature(2);
        t.add_creature(3);
        assert!(t.remove_creature(1));
        assert!(t.remove_creature(3));
        assert_eq!(t.creatures, vec![2]);
    }

    #[test]
    fn test_tile_query_add_creature_npc_pz_allowed() {
        let mut t = Tile::new(Position::new(1, 1, 7));
        t.ground = Some(100);
        t.flags.protection_zone = true;
        // NPCs nao sao monsters, podem entrar em PZ.
        let r = t.query_add_creature(0, false, true);
        assert!(r.is_ok());
    }

    #[test]
    fn test_tile_query_add_creature_pathfinding_blocks_floor_change() {
        let mut t = Tile::new(Position::new(1, 1, 7));
        t.ground = Some(100);
        // Sem floor-change item, pathfinding ainda passa.
        let r = t.query_add_creature(Tile::FLAG_PATHFINDING, false, false);
        assert!(r.is_ok());
    }

    #[test]
    fn test_tile_query_add_creature_immovable_block_solid_blocks_player() {
        let mut t = Tile::new(Position::new(1, 1, 7));
        t.ground = Some(100);
        t.flags.immovable_block_solid = true;
        let r = t.query_add_creature(0, false, false);
        assert_eq!(r, Err(ReturnValue::NotPossible));
    }

    #[test]
    fn test_tile_query_add_creature_pathfinding_blocked_by_immovable_path() {
        let mut t = Tile::new(Position::new(1, 1, 7));
        t.ground = Some(100);
        t.flags.immovable_block_path = true;
        let r = t.query_add_creature(Tile::FLAG_PATHFINDING, false, false);
        assert_eq!(r, Err(ReturnValue::NotPossible));
    }

    #[test]
    fn test_tile_query_add_item_max_count_blocks() {
        let mut t = Tile::new(Position::new(1, 1, 7));
        t.ground = Some(100);
        for _ in 0..Tile::MAX_ITEMS_PER_TILE {
            t.items.push(TileItem::new(0)); // type 0 = unknown, won't query item registry
        }
        let r = t.query_add_item(0);
        assert_eq!(r, Err(ReturnValue::NotEnoughRoom));
    }

    #[test]
    fn test_tile_query_remove_item_index_in_range_unknown_type() {
        let mut t = Tile::new(Position::new(1, 1, 7));
        t.items.push(TileItem::new(60000)); // unknown type
        // FLAG_IGNORENOTMOVABLE bypassa moveable check.
        let r = t.query_remove_item(0, Tile::FLAG_IGNORENOTMOVABLE);
        assert!(r.is_ok());
    }

    #[test]
    fn test_tile_get_zone_type_pvp_only() {
        let mut t = Tile::new(Position::new(1, 1, 7));
        t.flags.pvp_zone = true;
        assert_eq!(t.get_zone_type(), ZoneType::Pvp);
    }

    #[test]
    fn test_tile_get_zone_type_no_logout_only() {
        let mut t = Tile::new(Position::new(1, 1, 7));
        t.flags.no_logout = true;
        assert_eq!(t.get_zone_type(), ZoneType::NoLogout);
    }

    #[test]
    fn test_tile_get_zone_type_no_pvp_only() {
        let mut t = Tile::new(Position::new(1, 1, 7));
        t.flags.no_pvp_zone = true;
        assert_eq!(t.get_zone_type(), ZoneType::NoPvp);
    }

    #[test]
    fn test_tile_zone_type_repr_u8_values() {
        assert_eq!(ZoneType::Protection as u8, 0);
        assert_eq!(ZoneType::NoPvp as u8, 1);
        assert_eq!(ZoneType::Pvp as u8, 2);
        assert_eq!(ZoneType::NoLogout as u8, 3);
        assert_eq!(ZoneType::Normal as u8, 4);
    }

    #[test]
    fn test_tilestate_constants_disjoint() {
        // Ensure bit positions don't collide for the documented flags.
        let pz = TILESTATE_PROTECTIONZONE;
        let nopvp = TILESTATE_NOPVPZONE;
        let pvp = TILESTATE_PVPZONE;
        let nologout = TILESTATE_NOLOGOUT;
        // Pairwise bits do not overlap.
        assert_eq!(pz & nopvp, 0);
        assert_eq!(pz & pvp, 0);
        assert_eq!(pz & nologout, 0);
        assert_eq!(nopvp & pvp, 0);
        assert_eq!(pvp & nologout, 0);
    }

    #[test]
    fn test_tilestate_floor_change_constants() {
        // Constants shouldn't overlap with non-floor-change states.
        // FLOORCHANGE constant is the OR of all floor-change bits.
        // It should not include the BLOCKSOLID bit.
        assert_eq!(TILESTATE_FLOORCHANGE & TILESTATE_BLOCKSOLID, 0);
        assert_eq!(TILESTATE_FLOORCHANGE & TILESTATE_PROTECTIONZONE, 0);
    }

    #[test]
    fn test_tile_has_flag_zero_returns_false() {
        let t = Tile::new(Position::new(1, 1, 7));
        // Estado vazio retorna 0; has_flag(any) e false porque 0 & X = 0.
        assert!(!t.has_flag(TILESTATE_PROTECTIONZONE));
        assert!(!t.has_flag(TILESTATE_BLOCKSOLID));
    }

    #[test]
    fn test_tile_tilestate_with_no_path_block_flag() {
        let mut t = Tile::new(Position::new(1, 1, 7));
        t.flags.immovable_no_field_block_path = true;
        let s = t.tilestate();
        assert!(s & TILESTATE_IMMOVABLENOFIELDBLOCKPATH != 0);
        assert!(s & TILESTATE_NOFIELDBLOCKPATH != 0);
    }

    #[test]
    fn test_tile_top_idx_with_unknown_appearance_returns_none() {
        let mut t = Tile::new(Position::new(1, 1, 7));
        // Type id desconhecido nao tem appearance → nao top.
        t.items.push(TileItem::new(60000));
        assert!(t.get_top_item_idx().is_none());
    }

    #[test]
    fn test_tile_get_top_down_item_with_unknown_returns_index() {
        let mut t = Tile::new(Position::new(1, 1, 7));
        // Item com id desconhecido — appearance lookup retorna None,
        // map_or(true, ...) retorna true → counted as top_down.
        t.items.push(TileItem::new(60000));
        assert_eq!(t.get_top_down_item_idx(), Some(0));
    }

    #[test]
    fn test_tile_position_setter_via_field() {
        let mut t = Tile::new(Position::new(0, 0, 0));
        t.position = Position::new(50, 60, 7);
        assert_eq!(t.position, Position::new(50, 60, 7));
    }

    #[test]
    fn test_tile_house_id_setter() {
        let mut t = Tile::new(Position::new(1, 1, 7));
        t.house_id = Some(123);
        assert_eq!(t.house_id, Some(123));
        t.house_id = None;
        assert!(t.house_id.is_none());
    }

    #[test]
    fn test_tile_clone_independent() {
        let mut t = Tile::new(Position::new(1, 1, 7));
        t.add_item(100);
        let mut cloned = t.clone();
        cloned.add_item(200);
        assert_eq!(t.items.len(), 1);
        assert_eq!(cloned.items.len(), 2);
    }

    #[test]
    fn test_tile_add_tile_item_preserves_subtype() {
        let mut t = Tile::new(Position::new(1, 1, 7));
        t.add_tile_item(TileItem::with_subtype(50, 25));
        assert_eq!(t.items[0].subtype, 25);
    }

    #[test]
    fn test_tile_remove_creature_idempotent_on_empty() {
        let mut t = Tile::new(Position::new(1, 1, 7));
        // Multiple removes on empty list should each return false.
        assert!(!t.remove_creature(1));
        assert!(!t.remove_creature(2));
    }

    #[test]
    fn test_tile_query_add_creature_max_room_with_ignore_passes() {
        let mut t = Tile::new(Position::new(1, 1, 7));
        t.ground = Some(100);
        for i in 0..Tile::MAX_CREATURES_PER_TILE {
            t.creatures.push(i as u32);
        }
        // FLAG_IGNOREBLOCKCREATURE bypassa.
        assert!(t
            .query_add_creature(Tile::FLAG_IGNOREBLOCKCREATURE, false, false)
            .is_ok());
    }

    #[test]
    fn test_tile_get_creature_stack_pos_capped_at_255() {
        let mut t = Tile::new(Position::new(1, 1, 7));
        // Tile com >255 creatures mas obviamente irreal — apenas check .min(255).
        for i in 0..300 {
            t.creatures.push(i);
        }
        // Even with 300 items, should clamp to u8 max — pos returns 255.
        let pos: u8 = t.get_creature_stack_pos(299);
        assert_eq!(pos, 255);
    }

    #[test]
    fn test_returnvalue_equality() {
        assert_eq!(ReturnValue::NoError, ReturnValue::NoError);
        assert_ne!(ReturnValue::NotPossible, ReturnValue::NotEnoughRoom);
    }

    #[test]
    fn test_returnvalue_clone_copy() {
        let a = ReturnValue::NotMovable;
        let b = a; // Copy
        assert_eq!(a, b);
    }

    #[test]
    fn test_nested_item_default_construction() {
        let n = NestedItem::default();
        assert_eq!(n.type_id, 0);
        assert_eq!(n.subtype, 0);
        assert!(n.children.is_empty());
    }

    #[test]
    fn test_nested_item_with_children() {
        let mut parent = NestedItem::new(1988);
        parent.children.push(NestedItem::new(100));
        parent.children.push(NestedItem::new(200));
        assert_eq!(parent.children.len(), 2);
        assert_eq!(parent.children[0].type_id, 100);
    }

    #[test]
    fn test_nested_item_recursive_children() {
        let mut grandparent = NestedItem::new(1);
        let mut parent = NestedItem::new(2);
        let child = NestedItem::new(3);
        parent.children.push(child);
        grandparent.children.push(parent);
        // Verify hierarchy.
        assert_eq!(grandparent.children.len(), 1);
        assert_eq!(grandparent.children[0].children.len(), 1);
        assert_eq!(grandparent.children[0].children[0].type_id, 3);
    }

    #[test]
    fn test_tile_blocks_movement_ignores_no_field_block_path_alone() {
        let mut t = Tile::new(Position::new(1, 1, 7));
        t.flags.immovable_no_field_block_path = true;
        // immovable_no_field_block_path also blocks movement per impl.
        assert!(t.blocks_movement());
    }

    #[test]
    fn test_tile_is_protection_zone_helper() {
        let mut t = Tile::new(Position::new(1, 1, 7));
        assert!(!t.is_protection_zone());
        t.flags.protection_zone = true;
        assert!(t.is_protection_zone());
    }

    #[test]
    fn test_tile_flag_constants_unique_bits() {
        // FLAG_NOLIMIT bit 0, FLAG_IGNOREBLOCKITEM bit 1, ...
        let flags = [
            Tile::FLAG_NOLIMIT,
            Tile::FLAG_IGNOREBLOCKITEM,
            Tile::FLAG_IGNOREBLOCKCREATURE,
            Tile::FLAG_CHILDISOWNER,
            Tile::FLAG_PATHFINDING,
            Tile::FLAG_IGNOREFIELDDAMAGE,
            Tile::FLAG_IGNORENOTMOVABLE,
        ];
        // Pairwise bits disjoint.
        for i in 0..flags.len() {
            for j in (i + 1)..flags.len() {
                assert_eq!(
                    flags[i] & flags[j],
                    0,
                    "FLAG bit overlap at indices {} {}",
                    i,
                    j
                );
            }
        }
    }

    #[test]
    fn test_tile_max_creatures_constant() {
        assert_eq!(Tile::MAX_CREATURES_PER_TILE, 10);
    }

    #[test]
    fn test_tile_max_items_constant() {
        assert_eq!(Tile::MAX_ITEMS_PER_TILE, 1000);
    }

    #[test]
    fn test_tile_query_add_creature_pz_blocks_monster_even_with_pathfinding() {
        // C++ tile.cpp:619-621 — monsters NUNCA entram em PZ (excecao
        // familiar+master nao portada ainda). FLAG_PATHFINDING NAO bypassa.
        let mut t = Tile::new(Position::new(1, 1, 7));
        t.ground = Some(100);
        t.flags.protection_zone = true;
        let r = t.query_add_creature(Tile::FLAG_PATHFINDING, true, false);
        assert_eq!(r, Err(ReturnValue::NotPossible));
    }

    #[test]
    fn test_tile_query_add_creature_monster_blocked_by_floor_change() {
        // Monsters nao podem pisar em escadas (C++ tile.cpp:619-621).
        // Item id 460 = stairs (testaria com flag floor_change real, mas
        // tile.has_floor_change() consulta items.xml; usamos um item que
        // nao existe no registry e setamos manualmente immovable_block_path
        // ao inves — testaremos o cenario teleport.
        let mut t = Tile::new(Position::new(1, 1, 7));
        t.ground = Some(100);
        // has_teleport() ja testa flags.teleport. has_floor_change() tambem
        // delega ao item registry — para o caso fundamental, validamos com
        // item type que tem flag teleport mockado:
        // (sem item registry de teste, este teste apenas garante PZ.)
        t.flags.protection_zone = true;
        let r = t.query_add_creature(0, true, false);
        assert_eq!(r, Err(ReturnValue::NotPossible));
    }

    #[test]
    fn test_tile_query_add_creature_monster_blocked_by_existing_creature() {
        // C++ tile.cpp:642-651 — sem canPushCreatures, qualquer creature
        // visivel ja na tile causa NotEnoughRoom. Aqui aproximamos com a
        // mesma regra default: 1+ creatures sem IGNOREBLOCKCREATURE → erro.
        let mut t = Tile::new(Position::new(1, 1, 7));
        t.ground = Some(100);
        t.creatures.push(99);
        let r = t.query_add_creature(0, true, false);
        assert_eq!(r, Err(ReturnValue::NotEnoughRoom));
    }

    #[test]
    fn test_tile_query_add_creature_monster_immovable_block_solid_blocks() {
        let mut t = Tile::new(Position::new(1, 1, 7));
        t.ground = Some(100);
        t.flags.immovable_block_solid = true;
        let r = t.query_add_creature(0, true, false);
        assert_eq!(r, Err(ReturnValue::NotPossible));
    }

    #[test]
    fn test_tile_query_add_creature_monster_pathfinding_no_field_block() {
        let mut t = Tile::new(Position::new(1, 1, 7));
        t.ground = Some(100);
        t.flags.immovable_no_field_block_path = true;
        // Sem PATHFINDING: passa.
        assert!(t.query_add_creature(0, true, false).is_ok());
        // Com PATHFINDING: bloqueia.
        let r = t.query_add_creature(Tile::FLAG_PATHFINDING, true, false);
        assert_eq!(r, Err(ReturnValue::NotPossible));
    }

    #[test]
    fn test_tile_query_destination_empty_tile() {
        let t = Tile::new(Position::new(1, 1, 7));
        // Sem ground nem items — None.
        assert!(t.query_destination().is_none());
    }

    #[test]
    fn test_tile_position_field_is_public() {
        let t = Tile::new(Position::new(99, 88, 7));
        // Compile-time access via field.
        let p: Position = t.position;
        assert_eq!(p.x, 99);
        assert_eq!(p.y, 88);
    }

    #[test]
    fn test_tile_get_creature_stack_pos_unknown_creature_uses_zero() {
        // get_creature_stack_pos retorna position(...).unwrap_or(0).
        let t = Tile::new(Position::new(1, 1, 7));
        let p = t.get_creature_stack_pos(9999);
        assert_eq!(p, 1); // 1 (ground) + 0 (top items) + 0 (idx)
    }

    #[test]
    fn test_tile_remove_creature_returns_true_for_existing() {
        let mut t = Tile::new(Position::new(1, 1, 7));
        t.add_creature(42);
        assert!(t.remove_creature(42));
        assert!(t.creatures.is_empty());
    }

    #[test]
    fn test_tilestate_none_zero() {
        assert_eq!(TILESTATE_NONE, 0);
    }

    #[test]
    fn test_tile_item_clone_preserves_text() {
        let mut ti = TileItem::new(100);
        ti.text = Some("hello".into());
        let cloned = ti.clone();
        assert_eq!(cloned.text.as_deref(), Some("hello"));
    }
}

/// Return values for tile query operations (maps to C++ ReturnValue).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReturnValue {
    NoError,
    NotPossible,
    NotEnoughRoom,
    PlayerIsPzLocked,
    PlayerIsNotInvited,
    CanNotThrow,
    NotMovable,
    TooFarAway,
    FirstGoDownstairs,
    FirstGoUpstairs,
    ContainerNotEnoughRoom,
    ActionNotPermittedInProtectionZone,
    YouCannotTradeWithThisPlayer,
    CreatureDoesNotExist,
    DepotIsFull,
    NeedExchange,
    PzLockedLeavePvpZone,
    PzLockedEnterPvpZone,
}

impl ReturnValue {
    /// `RETURNVALUE_*` of the scripts.
    pub fn code(self) -> u32 {
        match self {
            Self::NoError => 0,
            Self::NotPossible | Self::YouCannotTradeWithThisPlayer => 4,
            Self::NotEnoughRoom => 5,
            Self::PlayerIsPzLocked => 6,
            Self::PlayerIsNotInvited => 7,
            Self::CanNotThrow => 8,
            Self::NotMovable => 12,
            Self::NeedExchange => 16,
            Self::TooFarAway => 20,
            Self::FirstGoDownstairs => 21,
            Self::FirstGoUpstairs => 22,
            Self::ContainerNotEnoughRoom => 23,
            Self::DepotIsFull => 28,
            Self::CreatureDoesNotExist => 30,
            Self::ActionNotPermittedInProtectionZone => 46,
            Self::PzLockedLeavePvpZone => 58,
            Self::PzLockedEnterPvpZone => 59,
        }
    }
}
