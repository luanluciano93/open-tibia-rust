//! Database row models.
//!
//! Structs that map directly to MySQL table rows.
//! Maps to C++ `src/io/iologindata.hpp` and `src/account/account.hpp`.

/// Account row from `accounts` table.
#[derive(Debug, Clone)]
pub struct AccountRow {
    pub id: u32,
    pub name: String,
    pub password: String,
    pub email: String,
    pub premium_ends_at: i64,
    pub account_type: u8,
}

/// Player row from `players` table.
/// Types match MySQL schema.sql exactly:
///   int(11)           → i32
///   int(11) UNSIGNED  → u32
///   int(10) UNSIGNED  → u32
///   bigint(20)        → i64
///   bigint(20) UNSIGNED → u64
#[derive(Debug, Clone)]
pub struct PlayerRow {
    pub id: i32, // int(11) AUTO_INCREMENT
    pub name: String,
    pub account_id: u32,            // int(11) UNSIGNED
    pub group_id: i32,              // int(11)
    pub vocation: i32,              // int(11)
    pub health: i32,                // int(11)
    pub healthmax: i32,             // int(11)
    pub mana: i32,                  // int(11)
    pub manamax: i32,               // int(11)
    pub experience: i64,            // bigint(20)
    pub level: i32,                 // int(11)
    pub maglevel: i32,              // int(11)
    pub manaspent: u64,             // bigint(20) UNSIGNED
    pub soul: u32,                  // int(10) UNSIGNED
    pub stamina: u16,               // smallint(5) UNSIGNED
    pub blessings: i8,              // tinyint(2)
    pub blessings1: i8,             // tinyint(4)
    pub blessings2: i8,             // tinyint(4)
    pub blessings3: i8,             // tinyint(4)
    pub blessings4: i8,             // tinyint(4)
    pub blessings5: i8,             // tinyint(4)
    pub blessings6: i8,             // tinyint(4)
    pub blessings7: i8,             // tinyint(4)
    pub blessings8: i8,             // tinyint(4)
    pub lookbody: i32,              // int(11)
    pub lookfeet: i32,              // int(11)
    pub lookhead: i32,              // int(11)
    pub looklegs: i32,              // int(11)
    pub looktype: i32,              // int(11)
    pub lookaddons: i32,            // int(11)
    pub posx: i32,                  // int(11)
    pub posy: i32,                  // int(11)
    pub posz: i32,                  // int(11)
    pub cap: i32,                   // int(11)
    pub sex: i32,                   // int(11)
    pub pronoun: i32,               // int(11)
    pub town_id: i32,               // int(11)
    pub balance: u64,               // bigint(20) UNSIGNED
    pub guild_id: Option<u32>,      // guild_membership.guild_id
    pub guild_rank: Option<u32>,    // guild_ranks.level
    pub guild_nick: Option<String>, // guild_membership.nick
    pub skill_fist: u32,            // int(10) UNSIGNED
    pub skill_fist_tries: u64,      // bigint(20) UNSIGNED
    pub skill_club: u32,            // int(10) UNSIGNED
    pub skill_club_tries: u64,      // bigint(20) UNSIGNED
    pub skill_sword: u32,           // int(10) UNSIGNED
    pub skill_sword_tries: u64,     // bigint(20) UNSIGNED
    pub skill_axe: u32,             // int(10) UNSIGNED
    pub skill_axe_tries: u64,       // bigint(20) UNSIGNED
    pub skill_dist: u32,            // int(10) UNSIGNED
    pub skill_dist_tries: u64,      // bigint(20) UNSIGNED
    pub skill_shielding: u32,       // int(10) UNSIGNED
    pub skill_shielding_tries: u64, // bigint(20) UNSIGNED
    pub skill_fishing: u32,         // int(10) UNSIGNED
    pub skill_fishing_tries: u64,   // bigint(20) UNSIGNED

    // Skills 7-12: critical hit, life leech, mana leech
    pub skill_critical_hit_chance: u32,       // int(10) UNSIGNED
    pub skill_critical_hit_chance_tries: u64, // bigint(20) UNSIGNED
    pub skill_critical_hit_damage: u32,       // int(10) UNSIGNED
    pub skill_critical_hit_damage_tries: u64, // bigint(20) UNSIGNED
    pub skill_life_leech_chance: u32,         // int(10) UNSIGNED
    pub skill_life_leech_chance_tries: u64,   // bigint(20) UNSIGNED
    pub skill_life_leech_amount: u32,         // int(10) UNSIGNED
    pub skill_life_leech_amount_tries: u64,   // bigint(20) UNSIGNED
    pub skill_mana_leech_chance: u32,         // int(10) UNSIGNED
    pub skill_mana_leech_chance_tries: u64,   // bigint(20) UNSIGNED
    pub skill_mana_leech_amount: u32,         // int(10) UNSIGNED
    pub skill_mana_leech_amount_tries: u64,   // bigint(20) UNSIGNED

    // Campos que faltavam no save (25 campos criticos)
    pub lastlogin: u64,             // bigint(20) UNSIGNED
    pub lastlogout: u64,            // bigint(20) UNSIGNED
    pub lastip: u32,                // int(10) UNSIGNED
    pub onlinetime: i32,            // int(11)
    pub skull: i32,                 // int(11)
    pub skulltime: i64,             // bigint(20)
    pub offlinetraining_time: u16,  // smallint(5) UNSIGNED
    pub offlinetraining_skill: i32, // int(11)
    pub manashield: u32,            // int(10) UNSIGNED
    pub max_manashield: u32,        // int(10) UNSIGNED
    pub xpboost_value: u16,         // smallint(5) UNSIGNED
    pub xpboost_stamina: u16,       // smallint(5) UNSIGNED
    pub quickloot_fallback: i32,    // int(11)
    pub lookmounthead: i32,         // int(11)
    pub lookmountbody: i32,         // int(11)
    pub lookmountlegs: i32,         // int(11)
    pub lookmountfeet: i32,         // int(11)
    pub lookfamiliarstype: i32,     // int(11)
    pub randomize_mount: i8,        // tinyint(1)
    pub prey_wildcard: i32,         // int(11)
    pub task_points: i32,           // int(11)
    pub boss_points: i32,           // int(11)
    pub forge_dusts: u64,           // bigint(20) UNSIGNED
    pub forge_dust_level: u64,      // bigint(20) UNSIGNED
    pub weapon_proficiencies: Vec<u8>, // mediumblob
    pub isreward: i8,               // tinyint(1)
    pub save: u8,                   // tinyint(1) — 0 disables full save (sample chars)
}

/// Persisted active condition stored in `players.conditions`.
#[derive(Debug, Clone)]
pub struct PlayerConditionState {
    pub condition_type: u8,
    pub ticks_remaining: u32,
    pub tick_interval: u32,
    pub damage_per_tick: i32,
    pub ticks_until_next: u32,
}

/// Character list entry (for login protocol).
#[derive(Debug, Clone)]
pub struct CharacterListEntry {
    pub name: String,
    pub world_name: String,
    pub world_ip: String,
    pub world_port: u16,
}

/// Item row from `player_items` table.
/// Tambem usado para depot/inbox/reward items (mesma estrutura).
#[derive(Debug, Clone)]
pub struct PlayerItemRow {
    pub player_id: i32,      // int(11)
    pub pid: i32,            // int(11) - parent id (container hierarchy)
    pub sid: i32,            // int(11) - slot id
    pub itemtype: i32,       // int(11) - item type id
    pub count: i32,          // int(11) - stack count
    pub attributes: Vec<u8>, // blob - atributos serializados
}

/// Storage row from `player_storage` table.
#[derive(Debug, Clone)]
pub struct PlayerStorageRow {
    pub player_id: i32, // int(11)
    pub key: u32,       // int(10) UNSIGNED
    pub value: i32,     // int(11)
}

/// Prey row from `player_prey` table.
#[derive(Debug, Clone)]
pub struct PlayerPreyRow {
    pub player_id: i32,                // int(11)
    pub slot: u8,                      // tinyint(1)
    pub state: u8,                     // tinyint(1)
    pub raceid: String,                // varchar(250)
    pub option: u8,                    // tinyint(1)
    pub bonus_type: u8,                // tinyint(1)
    pub bonus_rarity: u8,              // tinyint(1)
    pub bonus_percentage: String,      // varchar(250)
    pub bonus_time: String,            // varchar(250)
    pub free_reroll: i64,              // bigint(20)
    pub monster_list: Option<Vec<u8>>, // blob
}

/// Guild row from `guilds` table.
#[derive(Debug, Clone)]
pub struct GuildRow {
    pub id: i32,           // int(11)
    pub level: i32,        // int(11)
    pub name: String,      // varchar(255)
    pub ownerid: i32,      // int(11)
    pub creationdata: i32, // int(11)
    pub motd: String,      // varchar(255)
    pub residence: i32,    // int(11)
    pub balance: u64,      // bigint(20) UNSIGNED
    pub points: i32,       // int(11)
}

/// Guild member row (JOIN guild_membership + players + guild_ranks).
#[derive(Debug, Clone)]
pub struct GuildMemberRow {
    pub player_id: i32,      // int(11) - players.id
    pub player_name: String, // players.name
    pub guild_id: i32,       // int(11)
    pub rank_id: i32,        // int(11)
    pub rank_name: String,   // guild_ranks.name
    pub rank_level: i32,     // guild_ranks.level
    pub nick: String,        // varchar(15)
}

/// House row from `houses` table.
#[derive(Debug, Clone)]
pub struct HouseRow {
    pub id: i32,              // int(11)
    pub owner: i32,           // int(11)
    pub new_owner: i32,       // int(11)
    pub paid: u32,            // int(10) UNSIGNED
    pub warnings: i32,        // int(11)
    pub name: String,         // varchar(255)
    pub rent: i32,            // int(11)
    pub town_id: i32,         // int(11)
    pub size: i32,            // int(11)
    pub guildid: Option<i32>, // int(11) nullable
    pub beds: i32,            // int(11)
    pub bidder: i32,          // int(11)
    pub bidder_name: String,  // varchar(255)
    pub highest_bid: u64,     // bigint(20) UNSIGNED
    pub internal_bid: u64,    // bigint(20) UNSIGNED
    pub bid_end_date: i32,    // int(11)
    pub state: u16,           // smallint(5) UNSIGNED
    pub transfer_status: i8,  // tinyint(1)
}

/// House access list row from `house_lists`.
#[derive(Debug, Clone)]
pub struct HouseListRow {
    pub house_id: i32, // int(11)
    pub listid: i32,   // int(11)
    pub list: String,  // text
}
