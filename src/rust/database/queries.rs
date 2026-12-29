//! Database queries for player, account, guild data.
//!
//! Uses sqlx async MySQL (runtime queries, no compile-time macros).
//! Maps to C++ `src/io/iologindata.cpp`.

use crate::game::coins::Coins;
use crate::config::world_id;
use crate::database::appearance::PlayerAppearance;
use crate::database::models::{
    CharacterListEntry, GuildMemberRow, GuildRow, HouseListRow, HouseRow,
    PlayerItemRow, PlayerPreyRow, PlayerRow, PlayerStorageRow,
};
use crate::game::guild_system::{Guild, GuildMember, GuildRank};
use crate::game::vip::{VipEdit, VipEntry, VipList};
use anyhow::Result;
use sqlx::mysql::MySqlRow;
use sqlx::{MySqlPool, Row};
use std::collections::BTreeSet;

// ─────────────────────────────────────────────────────────────────────────────
// Robust integer column readers — handle any signed/unsigned variant in MySQL.
//
// OTServBR schemas vary: some columns are TINYINT, others TINYINT UNSIGNED,
// SMALLINT, INT, INT UNSIGNED, etc. The Canary C++ code uses fixed types
// (uint8_t, int32_t, etc.) but the actual schema may differ across forks.
// These helpers try multiple types and coerce to the target.
//
// On TOTAL decode failure (column NULL or genuinely incompatible type), the
// helpers return 0 to keep the connection thread alive — but they also emit
// a `tracing::warn!` carrying the column name and a hint of the underlying
// error. Operators see the WHY in the log; the player save still completes.
// We deliberately don't change the return type to Option<T>: it would force
// rewriting 80+ callsites and lose the resilience that lets logins succeed
// when one column has a mismatched type.
// ─────────────────────────────────────────────────────────────────────────────

#[cold]
#[inline(never)]
fn warn_col_decode_failed(col: &str, target: &'static str, last_err: &sqlx::Error) {
    tracing::warn!(
        "col_{} decode failed for column '{}' (returning 0 fallback): {}",
        target,
        col,
        last_err
    );
}

#[inline]
fn col_i32(r: &MySqlRow, col: &str) -> i32 {
    if let Ok(v) = r.try_get::<i32, _>(col) { return v; }
    if let Ok(v) = r.try_get::<u32, _>(col) { return v as i32; }
    if let Ok(v) = r.try_get::<i16, _>(col) { return v as i32; }
    if let Ok(v) = r.try_get::<u16, _>(col) { return v as i32; }
    if let Ok(v) = r.try_get::<i8, _>(col)  { return v as i32; }
    if let Ok(v) = r.try_get::<u8, _>(col)  { return v as i32; }
    if let Ok(v) = r.try_get::<i64, _>(col) { return v as i32; }
    if let Ok(v) = r.try_get::<u64, _>(col) { return v as i32; }
    if let Err(e) = r.try_get::<i32, _>(col) {
        warn_col_decode_failed(col, "i32", &e);
    }
    0
}

#[inline]
fn col_u32(r: &MySqlRow, col: &str) -> u32 {
    if let Ok(v) = r.try_get::<u32, _>(col) { return v; }
    if let Ok(v) = r.try_get::<i32, _>(col) { return v.max(0) as u32; }
    if let Ok(v) = r.try_get::<u16, _>(col) { return v as u32; }
    if let Ok(v) = r.try_get::<i16, _>(col) { return v.max(0) as u32; }
    if let Ok(v) = r.try_get::<u8, _>(col)  { return v as u32; }
    if let Ok(v) = r.try_get::<i8, _>(col)  { return v.max(0) as u32; }
    if let Ok(v) = r.try_get::<u64, _>(col) { return v as u32; }
    if let Ok(v) = r.try_get::<i64, _>(col) { return v.max(0) as u32; }
    if let Err(e) = r.try_get::<u32, _>(col) {
        warn_col_decode_failed(col, "u32", &e);
    }
    0
}

#[inline]
#[allow(dead_code)]
fn col_u8(r: &MySqlRow, col: &str) -> u8 {
    if let Ok(v) = r.try_get::<u8, _>(col)  { return v; }
    if let Ok(v) = r.try_get::<i8, _>(col)  { return v.max(0) as u8; }
    if let Ok(v) = r.try_get::<u16, _>(col) { return v as u8; }
    if let Ok(v) = r.try_get::<i16, _>(col) { return v.max(0).min(255) as u8; }
    if let Ok(v) = r.try_get::<u32, _>(col) { return v.min(255) as u8; }
    if let Ok(v) = r.try_get::<i32, _>(col) { return v.max(0).min(255) as u8; }
    if let Err(e) = r.try_get::<u8, _>(col) {
        warn_col_decode_failed(col, "u8", &e);
    }
    0
}

#[inline]
fn col_i8(r: &MySqlRow, col: &str) -> i8 {
    if let Ok(v) = r.try_get::<i8, _>(col)  { return v; }
    if let Ok(v) = r.try_get::<u8, _>(col)  { return v.min(127) as i8; }
    if let Ok(v) = r.try_get::<i16, _>(col) { return v.max(-128).min(127) as i8; }
    if let Ok(v) = r.try_get::<u16, _>(col) { return v.min(127) as i8; }
    if let Ok(v) = r.try_get::<i32, _>(col) { return v.max(-128).min(127) as i8; }
    if let Ok(v) = r.try_get::<u32, _>(col) { return v.min(127) as i8; }
    if let Err(e) = r.try_get::<i8, _>(col) {
        warn_col_decode_failed(col, "i8", &e);
    }
    0
}

#[inline]
fn col_u16(r: &MySqlRow, col: &str) -> u16 {
    if matches!(r.try_get::<Option<u16>, _>(col), Ok(None)) { return 0; }
    if let Ok(v) = r.try_get::<u16, _>(col) { return v; }
    if let Ok(v) = r.try_get::<i16, _>(col) { return v.max(0) as u16; }
    if let Ok(v) = r.try_get::<u8, _>(col)  { return v as u16; }
    if let Ok(v) = r.try_get::<i8, _>(col)  { return v.max(0) as u16; }
    if let Ok(v) = r.try_get::<u32, _>(col) { return v.min(65535) as u16; }
    if let Ok(v) = r.try_get::<i32, _>(col) { return v.max(0).min(65535) as u16; }
    if let Err(e) = r.try_get::<u16, _>(col) {
        warn_col_decode_failed(col, "u16", &e);
    }
    0
}

#[inline]
fn col_i64(r: &MySqlRow, col: &str) -> i64 {
    if let Ok(v) = r.try_get::<i64, _>(col) { return v; }
    if let Ok(v) = r.try_get::<u64, _>(col) { return v as i64; }
    if let Ok(v) = r.try_get::<i32, _>(col) { return v as i64; }
    if let Ok(v) = r.try_get::<u32, _>(col) { return v as i64; }
    if let Ok(v) = r.try_get::<i16, _>(col) { return v as i64; }
    if let Ok(v) = r.try_get::<u16, _>(col) { return v as i64; }
    if let Ok(v) = r.try_get::<i8, _>(col)  { return v as i64; }
    if let Ok(v) = r.try_get::<u8, _>(col)  { return v as i64; }
    if let Err(e) = r.try_get::<i64, _>(col) {
        warn_col_decode_failed(col, "i64", &e);
    }
    0
}

#[inline]
fn col_u64(r: &MySqlRow, col: &str) -> u64 {
    if let Ok(v) = r.try_get::<u64, _>(col) { return v; }
    if let Ok(v) = r.try_get::<i64, _>(col) { return v.max(0) as u64; }
    if let Ok(v) = r.try_get::<u32, _>(col) { return v as u64; }
    if let Ok(v) = r.try_get::<i32, _>(col) { return v.max(0) as u64; }
    if let Ok(v) = r.try_get::<u16, _>(col) { return v as u64; }
    if let Ok(v) = r.try_get::<i16, _>(col) { return v.max(0) as u64; }
    if let Ok(v) = r.try_get::<u8, _>(col)  { return v as u64; }
    if let Ok(v) = r.try_get::<i8, _>(col)  { return v.max(0) as u64; }
    if let Err(e) = r.try_get::<u64, _>(col) {
        warn_col_decode_failed(col, "u64", &e);
    }
    0
}

/// When the premium of an account ends, in Unix seconds (0 = no premium).
pub async fn load_account_premium_end(pool: &MySqlPool, account_id: u32) -> Result<i64> {
    let end: Option<i64> =
        sqlx::query_scalar("SELECT CAST(lastday AS SIGNED) FROM accounts WHERE id = ?")
            .bind(account_id)
            .fetch_optional(pool)
            .await?;
    Ok(end.unwrap_or(0))
}

/// Find account by email or name + validate password (SHA1).
/// Used during game login to validate the session key from Znote AAC.
/// Znote session key format: "email\npassword"
pub async fn authenticate_session(
    pool: &MySqlPool,
    account_descriptor: &str,
    password_plain: &str,
    character_name: &str,
) -> Result<Option<(u32, u32)>> {
    // Try email first, then account name
    let account = {
        let by_email = sqlx::query("SELECT id, password FROM accounts WHERE email = ?")
            .bind(account_descriptor)
            .fetch_optional(pool)
            .await?;

        if by_email.is_some() {
            by_email
        } else {
            sqlx::query("SELECT id, password FROM accounts WHERE name = ?")
                .bind(account_descriptor)
                .fetch_optional(pool)
                .await?
        }
    };

    let account = match account {
        Some(row) => row,
        None => return Ok(None),
    };

    // Validate password — formato detectado pelo conteudo armazenado:
    //   - SHA1 hex (40 chars)         : padrao canonico (Znote / Falcon C++ /
    //                                   NexusAAC pos-padronizacao SHA1).
    //   - $argon2id$... (PHC format)  : leitura legacy de contas criadas pelo
    //                                   NexusAAC ou nexus-login-server antes
    //                                   da unificacao em SHA1. Mantido pra
    //                                   nao forcar reset de senha em massa.
    let stored_hash: String = account.get("password");
    let password_ok = if stored_hash.starts_with("$argon2id$") {
        crate::crypto::argon::verify_phc(password_plain, &stored_hash).unwrap_or(false)
    } else {
        // SHA1 path: comparacao direta (nao-constant-time aceita aqui pelo
        // mesmo motivo do Znote AAC: o hash nao e secreto e o lookup ja foi
        // feito por email/name). Se quiser CT-compare, plugar `subtle::ct_eq`.
        stored_hash == sha1_hex(password_plain)
    };
    if !password_ok {
        return Ok(None);
    }

    // OTServBR schema uses INT (signed) for id columns; read as i32 then cast.
    // Reject negative IDs explicitly: a -1 (or any negative) cast naively to
    // u32 wraps to a huge value and would later index into accounts that
    // don't exist (auth bypass risk if anything downstream resolves by id
    // without re-checking ownership). 0 is also invalid — accounts.id is
    // AUTO_INCREMENT starting at 1.
    let account_id_signed: i32 = account
        .try_get::<i32, _>("id")
        .or_else(|_| account.try_get::<u32, _>("id").map(|v| v as i32))
        .map_err(|e| anyhow::anyhow!("decode account.id: {e}"))?;
    if account_id_signed <= 0 {
        return Err(anyhow::anyhow!(
            "invalid account_id={} (expected > 0)",
            account_id_signed
        ));
    }
    let account_id: u32 = account_id_signed as u32;

    let player_id = character_of_account(pool, account_id, character_name).await?;
    Ok(player_id.map(|player_id| (account_id, player_id)))
}

/// `authType = "session"`: the website keeps the SHA1 of the session key and
/// until when it counts. C++ `AccountRepositoryDB::loadBySession`.
pub async fn authenticate_by_session(
    pool: &MySqlPool,
    session_key: &str,
    character_name: &str,
) -> Result<Option<(u32, u32)>> {
    let account: Option<u32> = sqlx::query_scalar(
        "SELECT accounts.id FROM accounts \
         INNER JOIN account_sessions ON account_sessions.account_id = accounts.id \
         WHERE account_sessions.id = ? AND account_sessions.expires >= UNIX_TIMESTAMP()",
    )
    .bind(sha1_hex(session_key))
    .fetch_optional(pool)
    .await?;
    let Some(account_id) = account else { return Ok(None) };
    let player_id = character_of_account(pool, account_id, character_name).await?;
    Ok(player_id.map(|player_id| (account_id, player_id)))
}

/// Id of the character, when it belongs to the account.
async fn character_of_account(pool: &MySqlPool, account_id: u32, character_name: &str) -> Result<Option<u32>> {
    let player =
        sqlx::query("SELECT id FROM players WHERE account_id = ? AND name = ? AND deletion = 0 AND world_id = ?")
            .bind(account_id)
            .bind(character_name)
            .bind(world_id())
            .fetch_optional(pool)
            .await?;

    match player {
        Some(row) => {
            let player_id: u32 = row
                .try_get::<i32, _>("id")
                .map(|v| v as u32)
                .or_else(|_| row.try_get::<u32, _>("id"))
                .map_err(|e| anyhow::anyhow!("decode player.id: {e}"))?;
            Ok(Some(player_id))
        }
        None => Ok(None),
    }
}

/// SHA1 hex hash (matches Znote's PHP SHA1() function).
fn sha1_hex(input: &str) -> String {
    use std::fmt::Write;
    let hash = ring_compat_sha1(input.as_bytes());
    let mut hex = String::with_capacity(40);
    for byte in hash {
        write!(hex, "{:02x}", byte).unwrap();
    }
    hex
}

/// Simple SHA1 implementation (matching PHP's sha1()).
/// Tested against PHP: sha1("test") = "a94a8fe5ccb19ba61c4c0873d391e987982fbbd3"
fn ring_compat_sha1(data: &[u8]) -> [u8; 20] {
    use std::num::Wrapping;

    let mut h0 = Wrapping(0x67452301u32);
    let mut h1 = Wrapping(0xEFCDAB89u32);
    let mut h2 = Wrapping(0x98BADCFEu32);
    let mut h3 = Wrapping(0x10325476u32);
    let mut h4 = Wrapping(0xC3D2E1F0u32);

    let bit_len = (data.len() as u64) * 8;
    let mut padded = data.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0x00);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks(64) {
        let mut w = [Wrapping(0u32); 80];
        for i in 0..16 {
            w[i] = Wrapping(u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]));
        }
        for i in 16..80 {
            w[i] = Wrapping(
                (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16])
                    .0
                    .rotate_left(1),
            );
        }

        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);

        for i in 0..80 {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), Wrapping(0x5A827999u32)),
                20..=39 => (b ^ c ^ d, Wrapping(0x6ED9EBA1u32)),
                40..=59 => ((b & c) | (b & d) | (c & d), Wrapping(0x8F1BBCDCu32)),
                _ => (b ^ c ^ d, Wrapping(0xCA62C1D6u32)),
            };

            let temp = Wrapping(a.0.rotate_left(5)) + f + e + k + w[i];
            e = d;
            d = c;
            c = Wrapping(b.0.rotate_left(30));
            b = a;
            a = temp;
        }

        h0 += a;
        h1 += b;
        h2 += c;
        h3 += d;
        h4 += e;
    }

    let mut result = [0u8; 20];
    result[0..4].copy_from_slice(&h0.0.to_be_bytes());
    result[4..8].copy_from_slice(&h1.0.to_be_bytes());
    result[8..12].copy_from_slice(&h2.0.to_be_bytes());
    result[12..16].copy_from_slice(&h3.0.to_be_bytes());
    result[16..20].copy_from_slice(&h4.0.to_be_bytes());
    result
}

/// Get character list for an account.
pub async fn get_characters(
    pool: &MySqlPool,
    account_id: u32,
    server_name: &str,
    server_ip: &str,
    game_port: u16,
) -> Result<Vec<CharacterListEntry>> {
    let rows =
        sqlx::query("SELECT name FROM players WHERE account_id = ? AND deletion = 0 AND world_id = ? ORDER BY name")
            .bind(account_id)
            .bind(world_id())
            .fetch_all(pool)
            .await?;

    let characters = rows
        .into_iter()
        .map(|r| CharacterListEntry {
            name: r.get("name"),
            world_name: server_name.to_string(),
            world_ip: server_ip.to_string(),
            world_port: game_port,
        })
        .collect();

    Ok(characters)
}

/// Load player data by name.
pub async fn load_player(pool: &MySqlPool, name: &str) -> Result<Option<PlayerRow>> {
    let row = sqlx::query(
        "SELECT p.id, p.name, p.account_id, p.group_id, p.vocation, p.health, p.healthmax,
                p.mana, p.manamax, p.experience, p.level, p.maglevel, p.manaspent, p.soul,
                p.stamina, p.blessings, p.blessings1, p.blessings2, p.blessings3, p.blessings4,
                p.blessings5, p.blessings6, p.blessings7, p.blessings8,
                p.lookbody, p.lookfeet, p.lookhead, p.looklegs, p.looktype, p.lookaddons,
                p.posx, p.posy, p.posz, p.cap, p.sex, p.pronoun, p.town_id,
                p.balance,
                gm.guild_id AS guild_id,
                gr.level AS guild_rank,
                gm.nick AS guild_nick,
                p.skill_fist, p.skill_fist_tries,
                p.skill_club, p.skill_club_tries,
                p.skill_sword, p.skill_sword_tries,
                p.skill_axe, p.skill_axe_tries,
                p.skill_dist, p.skill_dist_tries,
                p.skill_shielding, p.skill_shielding_tries,
                p.skill_fishing, p.skill_fishing_tries,
                p.skill_critical_hit_chance, p.skill_critical_hit_chance_tries,
                p.skill_critical_hit_damage, p.skill_critical_hit_damage_tries,
                p.skill_life_leech_chance, p.skill_life_leech_chance_tries,
                p.skill_life_leech_amount, p.skill_life_leech_amount_tries,
                p.skill_mana_leech_chance, p.skill_mana_leech_chance_tries,
                p.skill_mana_leech_amount, p.skill_mana_leech_amount_tries,
                p.lastlogin, p.lastlogout, p.lastip, p.onlinetime,
                p.skull, p.skulltime,
                p.offlinetraining_time, p.offlinetraining_skill,
                p.manashield, p.max_manashield,
                p.xpboost_value, p.xpboost_stamina,
                p.quickloot_fallback,
                p.lookmounthead, p.lookmountbody, p.lookmountlegs, p.lookmountfeet,
                p.lookfamiliarstype, p.randomize_mount,
                p.prey_wildcard, p.task_points, p.boss_points,
                p.forge_dusts, p.forge_dust_level, p.weapon_proficiencies,
                p.isreward, p.save
         FROM players p
         LEFT JOIN guild_membership gm ON gm.player_id = p.id
         LEFT JOIN guild_ranks gr ON gr.id = gm.rank_id
         WHERE p.name = ? AND p.world_id = ?",
    )
    .bind(name)
    .bind(world_id())
    .fetch_optional(pool)
    .await?;

    Ok(row.map(|r| PlayerRow {
        id: col_i32(&r, "id"),
        name: r.get("name"),
        account_id: col_u32(&r, "account_id"),
        group_id: col_i32(&r, "group_id"),
        vocation: col_i32(&r, "vocation"),
        health: col_i32(&r, "health"),
        healthmax: col_i32(&r, "healthmax"),
        mana: col_i32(&r, "mana"),
        manamax: col_i32(&r, "manamax"),
        experience: col_i64(&r, "experience"),
        level: col_i32(&r, "level"),
        maglevel: col_i32(&r, "maglevel"),
        manaspent: col_u64(&r, "manaspent"),
        soul: col_u32(&r, "soul"),
        stamina: col_u16(&r, "stamina"),
        blessings: col_i8(&r, "blessings"),
        blessings1: col_i8(&r, "blessings1"),
        blessings2: col_i8(&r, "blessings2"),
        blessings3: col_i8(&r, "blessings3"),
        blessings4: col_i8(&r, "blessings4"),
        blessings5: col_i8(&r, "blessings5"),
        blessings6: col_i8(&r, "blessings6"),
        blessings7: col_i8(&r, "blessings7"),
        blessings8: col_i8(&r, "blessings8"),
        lookbody: col_i32(&r, "lookbody"),
        lookfeet: col_i32(&r, "lookfeet"),
        lookhead: col_i32(&r, "lookhead"),
        looklegs: col_i32(&r, "looklegs"),
        looktype: col_i32(&r, "looktype"),
        lookaddons: col_i32(&r, "lookaddons"),
        posx: col_i32(&r, "posx"),
        posy: col_i32(&r, "posy"),
        posz: col_i32(&r, "posz"),
        cap: col_i32(&r, "cap"),
        sex: col_i32(&r, "sex"),
        pronoun: col_i32(&r, "pronoun"),
        town_id: col_i32(&r, "town_id"),
        balance: col_u64(&r, "balance"),
        guild_id: r
            .try_get::<Option<i32>, _>("guild_id")
            .ok()
            .flatten()
            .map(|id| id.max(0) as u32),
        guild_rank: r
            .try_get::<Option<i32>, _>("guild_rank")
            .ok()
            .flatten()
            .map(|level| level.max(0) as u32),
        guild_nick: r.try_get::<Option<String>, _>("guild_nick").ok().flatten(),
        skill_fist: col_u32(&r, "skill_fist"),
        skill_fist_tries: col_u64(&r, "skill_fist_tries"),
        skill_club: col_u32(&r, "skill_club"),
        skill_club_tries: col_u64(&r, "skill_club_tries"),
        skill_sword: col_u32(&r, "skill_sword"),
        skill_sword_tries: col_u64(&r, "skill_sword_tries"),
        skill_axe: col_u32(&r, "skill_axe"),
        skill_axe_tries: col_u64(&r, "skill_axe_tries"),
        skill_dist: col_u32(&r, "skill_dist"),
        skill_dist_tries: col_u64(&r, "skill_dist_tries"),
        skill_shielding: col_u32(&r, "skill_shielding"),
        skill_shielding_tries: col_u64(&r, "skill_shielding_tries"),
        skill_fishing: col_u32(&r, "skill_fishing"),
        skill_fishing_tries: col_u64(&r, "skill_fishing_tries"),
        skill_critical_hit_chance: col_u32(&r, "skill_critical_hit_chance"),
        skill_critical_hit_chance_tries: col_u64(&r, "skill_critical_hit_chance_tries"),
        skill_critical_hit_damage: col_u32(&r, "skill_critical_hit_damage"),
        skill_critical_hit_damage_tries: col_u64(&r, "skill_critical_hit_damage_tries"),
        skill_life_leech_chance: col_u32(&r, "skill_life_leech_chance"),
        skill_life_leech_chance_tries: col_u64(&r, "skill_life_leech_chance_tries"),
        skill_life_leech_amount: col_u32(&r, "skill_life_leech_amount"),
        skill_life_leech_amount_tries: col_u64(&r, "skill_life_leech_amount_tries"),
        skill_mana_leech_chance: col_u32(&r, "skill_mana_leech_chance"),
        skill_mana_leech_chance_tries: col_u64(&r, "skill_mana_leech_chance_tries"),
        skill_mana_leech_amount: col_u32(&r, "skill_mana_leech_amount"),
        skill_mana_leech_amount_tries: col_u64(&r, "skill_mana_leech_amount_tries"),
        lastlogin: col_u64(&r, "lastlogin"),
        lastlogout: col_u64(&r, "lastlogout"),
        lastip: col_u32(&r, "lastip"),
        onlinetime: col_i32(&r, "onlinetime"),
        skull: col_i32(&r, "skull"),
        skulltime: col_i64(&r, "skulltime"),
        offlinetraining_time: col_u16(&r, "offlinetraining_time"),
        offlinetraining_skill: col_i32(&r, "offlinetraining_skill"),
        manashield: col_u32(&r, "manashield"),
        max_manashield: col_u32(&r, "max_manashield"),
        xpboost_value: col_u16(&r, "xpboost_value"),
        xpboost_stamina: col_u16(&r, "xpboost_stamina"),
        quickloot_fallback: col_i32(&r, "quickloot_fallback"),
        lookmounthead: col_i32(&r, "lookmounthead"),
        lookmountbody: col_i32(&r, "lookmountbody"),
        lookmountlegs: col_i32(&r, "lookmountlegs"),
        lookmountfeet: col_i32(&r, "lookmountfeet"),
        lookfamiliarstype: col_i32(&r, "lookfamiliarstype"),
        randomize_mount: col_i8(&r, "randomize_mount"),
        prey_wildcard: col_i32(&r, "prey_wildcard"),
        task_points: col_u64(&r, "task_points"),
        boss_points: col_i32(&r, "boss_points"),
        forge_dusts: col_u64(&r, "forge_dusts"),
        forge_dust_level: col_u64(&r, "forge_dust_level"),
        weapon_proficiencies: r
            .try_get::<Option<Vec<u8>>, _>("weapon_proficiencies")
            .ok()
            .flatten()
            .unwrap_or_default(),
        isreward: col_i8(&r, "isreward"),
        save: col_u8(&r, "save"),
    }))
}

/// Light save: only `lastlogin` + `lastip`.
///
/// C++ `IOLoginData::savePlayer` short-circuits when `players.save = 0`
/// (sample/template characters used by GMs to seed new players). All
/// inventory/skills/storage are NOT persisted; only the timestamp + IP get
/// updated so the loop tracking sample-character usage still works.
pub async fn save_player_lastlogin_only(
    pool: &MySqlPool,
    player_id: i32,
    lastlogin: u64,
    lastip: u32,
) -> Result<()> {
    sqlx::query("UPDATE players SET lastlogin = ?, lastip = ? WHERE id = ?")
        .bind(lastlogin)
        .bind(lastip)
        .bind(player_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Save all 13 player skills (7 classic + 6 leech/crit) plus tries.
pub async fn save_player_skills(pool: &MySqlPool, player: &PlayerRow) -> Result<()> {
    sqlx::query(
        "UPDATE players SET
            skill_fist = ?, skill_fist_tries = ?,
            skill_club = ?, skill_club_tries = ?,
            skill_sword = ?, skill_sword_tries = ?,
            skill_axe = ?, skill_axe_tries = ?,
            skill_dist = ?, skill_dist_tries = ?,
            skill_shielding = ?, skill_shielding_tries = ?,
            skill_fishing = ?, skill_fishing_tries = ?,
            skill_critical_hit_chance = ?, skill_critical_hit_chance_tries = ?,
            skill_critical_hit_damage = ?, skill_critical_hit_damage_tries = ?,
            skill_life_leech_chance = ?, skill_life_leech_chance_tries = ?,
            skill_life_leech_amount = ?, skill_life_leech_amount_tries = ?,
            skill_mana_leech_chance = ?, skill_mana_leech_chance_tries = ?,
            skill_mana_leech_amount = ?, skill_mana_leech_amount_tries = ?
         WHERE id = ?",
    )
    .bind(player.skill_fist)
    .bind(player.skill_fist_tries)
    .bind(player.skill_club)
    .bind(player.skill_club_tries)
    .bind(player.skill_sword)
    .bind(player.skill_sword_tries)
    .bind(player.skill_axe)
    .bind(player.skill_axe_tries)
    .bind(player.skill_dist)
    .bind(player.skill_dist_tries)
    .bind(player.skill_shielding)
    .bind(player.skill_shielding_tries)
    .bind(player.skill_fishing)
    .bind(player.skill_fishing_tries)
    .bind(player.skill_critical_hit_chance)
    .bind(player.skill_critical_hit_chance_tries)
    .bind(player.skill_critical_hit_damage)
    .bind(player.skill_critical_hit_damage_tries)
    .bind(player.skill_life_leech_chance)
    .bind(player.skill_life_leech_chance_tries)
    .bind(player.skill_life_leech_amount)
    .bind(player.skill_life_leech_amount_tries)
    .bind(player.skill_mana_leech_chance)
    .bind(player.skill_mana_leech_chance_tries)
    .bind(player.skill_mana_leech_amount)
    .bind(player.skill_mana_leech_amount_tries)
    .bind(player.id)
    .execute(pool)
    .await?;

    Ok(())
}

/// Marca o jogador como online ou offline em `players_online`. C++ `IOLoginData::updateOnlineStatus`.
pub async fn set_player_online(pool: &MySqlPool, player_id: u32, online: bool) -> Result<()> {
    let sql = if online {
        "INSERT IGNORE INTO players_online (player_id, world_id) VALUES (?, ?)"
    } else {
        "DELETE FROM players_online WHERE player_id = ? AND world_id = ?"
    };
    sqlx::query(sql)
        .bind(player_id)
        .bind(world_id())
        .execute(pool)
        .await?;

    Ok(())
}

/// Motivo do bloqueio, se o personagem esta preso por uma transacao do site ou do mercado.
/// Depois de `timeout` segundos o bloqueio vale como abandonado. C++ `IOLoginDataLoad::preLoadPlayer`.
pub async fn active_player_lock(
    pool: &MySqlPool,
    player_id: u32,
    timeout: u32,
) -> Result<Option<String>> {
    let row = sqlx::query(
        "SELECT lock_reason FROM players
         WHERE id = ? AND is_locked = 1 AND locked_at > UNIX_TIMESTAMP() - ?
           AND locked_at <= UNIX_TIMESTAMP() + ?",
    )
    .bind(player_id)
    .bind(timeout.max(1))
    .bind(timeout.max(1))
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| r.get("lock_reason")))
}

/// Grava uma fala do jogador. C++ `IOLoginDataSave::savePlayerStatement`.
pub async fn save_player_statement(
    pool: &MySqlPool,
    player_id: u32,
    receiver: &str,
    channel_id: u16,
    text: &str,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO player_statements (player_id, receiver, channel_id, text, date)
         VALUES (?, ?, ?, ?, UNIX_TIMESTAMP())",
    )
    .bind(player_id)
    .bind(receiver)
    .bind(channel_id)
    .bind(text.chars().take(255).collect::<String>())
    .execute(pool)
    .await?;
    Ok(())
}

/// Outfits, montarias e montaria em uso.
pub async fn load_player_appearance(pool: &MySqlPool, player_id: i32) -> Result<PlayerAppearance> {
    let outfits = sqlx::query("SELECT outfit_id, addons FROM player_outfits WHERE player_id = ?")
        .bind(player_id)
        .fetch_all(pool)
        .await?;
    let mounts = sqlx::query("SELECT mount_id FROM player_mounts WHERE player_id = ?")
        .bind(player_id)
        .fetch_all(pool)
        .await?;
    let current = sqlx::query("SELECT currentmount FROM players WHERE id = ?")
        .bind(player_id)
        .fetch_optional(pool)
        .await?;
    Ok(PlayerAppearance {
        outfits: outfits.iter().map(|r| (col_u16(r, "outfit_id"), col_u8(r, "addons"))).collect(),
        mounts: mounts.iter().map(|r| col_u16(r, "mount_id")).collect(),
        current_mount: current.map_or(0, |r| col_u16(&r, "currentmount")),
    })
}

/// Busca um personagem deste mundo pelo nome.
pub async fn find_player_id(pool: &MySqlPool, name: &str) -> Result<Option<u32>> {
    let row = sqlx::query("SELECT id FROM players WHERE name = ? AND world_id = ?")
        .bind(name)
        .bind(world_id())
        .fetch_optional(pool)
        .await?;
    Ok(row.map(|r| col_u32(&r, "id")))
}

/// Count online players.
pub async fn count_online_players(pool: &MySqlPool) -> Result<u32> {
    let row = sqlx::query("SELECT COUNT(*) as count FROM players_online WHERE world_id = ?")
        .bind(world_id())
        .fetch_one(pool)
        .await?;

    Ok(row.get::<i64, _>("count") as u32)
}

// ---------------------------------------------------------------------------
// Player Items
// ---------------------------------------------------------------------------

/// Carrega itens do inventario do player (tabela player_items).
/// Retorna ordenado por sid DESC (mesmo padrao do Canary C++).
pub async fn load_player_items(pool: &MySqlPool, player_id: i32) -> Result<Vec<PlayerItemRow>> {
    let rows = sqlx::query(
        "SELECT player_id, pid, sid, itemtype, count, attributes
         FROM player_items WHERE player_id = ? ORDER BY sid DESC",
    )
    .bind(player_id)
    .fetch_all(pool)
    .await?;

    let items = rows
        .into_iter()
        .map(|r| PlayerItemRow {
            player_id: r.get("player_id"),
            pid: r.get("pid"),
            sid: r.get("sid"),
            itemtype: r.get("itemtype"),
            count: r.get("count"),
            attributes: r.get("attributes"),
        })
        .collect();

    Ok(items)
}

/// Salva itens do inventario do player.
/// Padrao DELETE + INSERT (substitui tudo, mesmo do Canary C++).
pub async fn save_player_items(
    pool: &MySqlPool,
    player_id: i32,
    items: &[PlayerItemRow],
) -> Result<()> {
    sqlx::query("DELETE FROM player_items WHERE player_id = ?")
        .bind(player_id)
        .execute(pool)
        .await?;

    for item in items {
        sqlx::query(
            "INSERT INTO player_items (player_id, pid, sid, itemtype, count, attributes)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(player_id)
        .bind(item.pid)
        .bind(item.sid)
        .bind(item.itemtype)
        .bind(item.count)
        .bind(&item.attributes)
        .execute(pool)
        .await?;
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Player Storage
// ---------------------------------------------------------------------------

/// Carrega storage values do player (tabela player_storage).
pub async fn load_player_storage(
    pool: &MySqlPool,
    player_id: i32,
) -> Result<Vec<PlayerStorageRow>> {
    let rows =
        sqlx::query("SELECT player_id, `key`, value FROM player_storage WHERE player_id = ?")
            .bind(player_id)
            .fetch_all(pool)
            .await?;

    let storage = rows
        .into_iter()
        .map(|r| PlayerStorageRow {
            player_id: r.get("player_id"),
            key: r.get("key"),
            value: r.get("value"),
        })
        .collect();

    Ok(storage)
}

/// Salva storage values do player.
/// Padrao DELETE + INSERT (substitui tudo).
pub async fn save_player_storage(
    pool: &MySqlPool,
    player_id: i32,
    storage: &[PlayerStorageRow],
) -> Result<()> {
    sqlx::query("DELETE FROM player_storage WHERE player_id = ?")
        .bind(player_id)
        .execute(pool)
        .await?;

    for entry in storage {
        sqlx::query("INSERT INTO player_storage (player_id, `key`, value) VALUES (?, ?, ?)")
            .bind(player_id)
            .bind(entry.key)
            .bind(entry.value)
            .execute(pool)
            .await?;
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Player Spells
// ---------------------------------------------------------------------------

/// Carrega spells aprendidas do player (tabela player_spells).
pub async fn load_player_spells(pool: &MySqlPool, player_id: i32) -> Result<Vec<String>> {
    let rows = sqlx::query("SELECT name FROM player_spells WHERE player_id = ? ORDER BY name")
        .bind(player_id)
        .fetch_all(pool)
        .await?;

    Ok(rows.into_iter().map(|r| r.get("name")).collect())
}

/// Salva spells aprendidas do player.
/// Padrao DELETE + INSERT (substitui tudo, como no Canary C++).
pub async fn save_player_spells(pool: &MySqlPool, player_id: i32, spells: &[String]) -> Result<()> {
    sqlx::query("DELETE FROM player_spells WHERE player_id = ?")
        .bind(player_id)
        .execute(pool)
        .await?;

    for spell in spells {
        sqlx::query("INSERT INTO player_spells (player_id, name) VALUES (?, ?)")
            .bind(player_id)
            .bind(spell)
            .execute(pool)
            .await?;
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Player Conditions
// ---------------------------------------------------------------------------

/// Salva conditions ativas do player no blob `players.conditions`.
pub async fn save_player_conditions(
    pool: &MySqlPool,
    player_id: i32,
    conditions: &[u8],
) -> Result<()> {
    sqlx::query("UPDATE players SET conditions = ? WHERE id = ?")
        .bind(conditions)
        .bind(player_id)
        .execute(pool)
        .await?;

    Ok(())
}

/// Load wheel of destiny slot blob for a player.
pub async fn load_player_wheeldata(pool: &MySqlPool, player_id: i32) -> Result<Vec<u8>> {
    let row = sqlx::query("SELECT slot FROM player_wheeldata WHERE player_id = ?")
        .bind(player_id)
        .fetch_optional(pool)
        .await;

    match row {
        Ok(Some(row)) => Ok(row.get("slot")),
        Ok(None) => Ok(Vec::new()),
        Err(_) => Ok(Vec::new()),
    }
}

/// MySQL takes 65535 values in a statement.
const ROWS_PER_INSERT: usize = 1000;

async fn replace_items(
    tx: &mut sqlx::MySqlConnection,
    table: &str,
    player_id: i32,
    items: &[PlayerItemRow],
) -> Result<()> {
    sqlx::query(&format!("DELETE FROM {table} WHERE player_id = ?"))
        .bind(player_id)
        .execute(&mut *tx)
        .await?;
    for part in items.chunks(ROWS_PER_INSERT) {
        let mut insert =
            sqlx::QueryBuilder::new(format!("INSERT INTO {table} (player_id, pid, sid, itemtype, count, attributes) "));
        insert.push_values(part, |mut row, item| {
            row.push_bind(player_id)
                .push_bind(item.pid)
                .push_bind(item.sid)
                .push_bind(item.itemtype)
                .push_bind(item.count)
                .push_bind(&item.attributes);
        });
        insert.build().execute(&mut *tx).await?;
    }
    Ok(())
}

/// Write a character. The caller commits, so that nothing is half written.
#[allow(clippy::too_many_arguments)]
pub async fn save_player_all(
    tx: &mut sqlx::MySqlConnection,
    player: &PlayerRow,
    items: &[PlayerItemRow],
    inbox_items: &[PlayerItemRow],
    storage: &[PlayerStorageRow],
    spells: &[String],
    conditions: &[u8],
    depot_items: &[PlayerItemRow],
    rewards: &[PlayerItemRow],
    wheel_data: &[u8],
    prey_rows: &[PlayerPreyRow],
    appearance: &PlayerAppearance,
) -> Result<()> {
    // 1. Update player row (all fields including new ones)
    sqlx::query(
        "UPDATE players SET
            group_id = ?, vocation = ?,
            health = ?, healthmax = ?, mana = ?, manamax = ?,
            experience = ?, level = ?, maglevel = ?, manaspent = ?, soul = ?, stamina = ?,
            blessings = ?,
            blessings1 = ?, blessings2 = ?, blessings3 = ?, blessings4 = ?,
            blessings5 = ?, blessings6 = ?, blessings7 = ?, blessings8 = ?,
            lookbody = ?, lookfeet = ?, lookhead = ?, looklegs = ?,
            looktype = COALESCE(NULLIF(?, 0), looktype), lookaddons = ?,
            lookmounthead = ?, lookmountbody = ?, lookmountlegs = ?, lookmountfeet = ?,
            lookfamiliarstype = ?, randomize_mount = ?,
            posx = ?, posy = ?, posz = ?, cap = ?,
            sex = ?, pronoun = ?, town_id = ?,
            balance = ?,
            lastlogin = COALESCE(NULLIF(?, 0), lastlogin), lastlogout = ?,
            lastip = COALESCE(NULLIF(?, 0), lastip),
            onlinetime = onlinetime + ?,
            skull = ?, skulltime = ?,
            offlinetraining_time = ?, offlinetraining_skill = ?,
            manashield = ?, max_manashield = ?,
            xpboost_value = ?, xpboost_stamina = ?,
            quickloot_fallback = ?,
            prey_wildcard = ?, task_points = ?, boss_points = ?,
            forge_dusts = ?, forge_dust_level = ?, weapon_proficiencies = ?,
            isreward = ?
         WHERE id = ?",
    )
    .bind(player.group_id)
    .bind(player.vocation)
    .bind(player.health)
    .bind(player.healthmax)
    .bind(player.mana)
    .bind(player.manamax)
    .bind(player.experience)
    .bind(player.level)
    .bind(player.maglevel)
    .bind(player.manaspent)
    .bind(player.soul)
    .bind(player.stamina)
    .bind(player.blessings)
    .bind(player.blessings1)
    .bind(player.blessings2)
    .bind(player.blessings3)
    .bind(player.blessings4)
    .bind(player.blessings5)
    .bind(player.blessings6)
    .bind(player.blessings7)
    .bind(player.blessings8)
    .bind(player.lookbody)
    .bind(player.lookfeet)
    .bind(player.lookhead)
    .bind(player.looklegs)
    .bind(player.looktype)
    .bind(player.lookaddons)
    .bind(player.lookmounthead)
    .bind(player.lookmountbody)
    .bind(player.lookmountlegs)
    .bind(player.lookmountfeet)
    .bind(player.lookfamiliarstype)
    .bind(player.randomize_mount)
    .bind(player.posx)
    .bind(player.posy)
    .bind(player.posz)
    .bind(player.cap)
    .bind(player.sex)
    .bind(player.pronoun)
    .bind(player.town_id)
    .bind(player.balance)
    .bind(player.lastlogin)
    .bind(player.lastlogout)
    .bind(player.lastip)
    .bind(player.onlinetime)
    .bind(player.skull)
    .bind(player.skulltime)
    .bind(player.offlinetraining_time)
    .bind(player.offlinetraining_skill)
    .bind(player.manashield)
    .bind(player.max_manashield)
    .bind(player.xpboost_value)
    .bind(player.xpboost_stamina)
    .bind(player.quickloot_fallback)
    .bind(player.prey_wildcard)
    .bind(player.task_points)
    .bind(player.boss_points)
    .bind(player.forge_dusts)
    .bind(player.forge_dust_level)
    .bind(&player.weapon_proficiencies)
    .bind(player.isreward)
    .bind(player.id)
    .execute(&mut *tx)
    .await?;

    // 2. Skills (all 13: 7 classic + 6 leech/crit)
    sqlx::query(
        "UPDATE players SET
            skill_fist = ?, skill_fist_tries = ?,
            skill_club = ?, skill_club_tries = ?,
            skill_sword = ?, skill_sword_tries = ?,
            skill_axe = ?, skill_axe_tries = ?,
            skill_dist = ?, skill_dist_tries = ?,
            skill_shielding = ?, skill_shielding_tries = ?,
            skill_fishing = ?, skill_fishing_tries = ?,
            skill_critical_hit_chance = ?, skill_critical_hit_chance_tries = ?,
            skill_critical_hit_damage = ?, skill_critical_hit_damage_tries = ?,
            skill_life_leech_chance = ?, skill_life_leech_chance_tries = ?,
            skill_life_leech_amount = ?, skill_life_leech_amount_tries = ?,
            skill_mana_leech_chance = ?, skill_mana_leech_chance_tries = ?,
            skill_mana_leech_amount = ?, skill_mana_leech_amount_tries = ?
         WHERE id = ?",
    )
    .bind(player.skill_fist)
    .bind(player.skill_fist_tries)
    .bind(player.skill_club)
    .bind(player.skill_club_tries)
    .bind(player.skill_sword)
    .bind(player.skill_sword_tries)
    .bind(player.skill_axe)
    .bind(player.skill_axe_tries)
    .bind(player.skill_dist)
    .bind(player.skill_dist_tries)
    .bind(player.skill_shielding)
    .bind(player.skill_shielding_tries)
    .bind(player.skill_fishing)
    .bind(player.skill_fishing_tries)
    .bind(player.skill_critical_hit_chance)
    .bind(player.skill_critical_hit_chance_tries)
    .bind(player.skill_critical_hit_damage)
    .bind(player.skill_critical_hit_damage_tries)
    .bind(player.skill_life_leech_chance)
    .bind(player.skill_life_leech_chance_tries)
    .bind(player.skill_life_leech_amount)
    .bind(player.skill_life_leech_amount_tries)
    .bind(player.skill_mana_leech_chance)
    .bind(player.skill_mana_leech_chance_tries)
    .bind(player.skill_mana_leech_amount)
    .bind(player.skill_mana_leech_amount_tries)
    .bind(player.id)
    .execute(&mut *tx)
    .await?;

    // 3. Conditions (UPDATE blob on players row)
    sqlx::query("UPDATE players SET conditions = ? WHERE id = ?")
        .bind(conditions)
        .bind(player.id)
        .execute(&mut *tx)
        .await?;

    // 4. What the character has and knows
    replace_items(&mut *tx, "player_items", player.id, items).await?;
    replace_items(&mut *tx, "player_inboxitems", player.id, inbox_items).await?;
    replace_items(&mut *tx, "player_depotitems", player.id, depot_items).await?;
    replace_items(&mut *tx, "player_rewards", player.id, rewards).await?;

    sqlx::query("DELETE FROM player_storage WHERE player_id = ?")
        .bind(player.id)
        .execute(&mut *tx)
        .await?;
    for part in storage.chunks(ROWS_PER_INSERT) {
        let mut insert = sqlx::QueryBuilder::new("INSERT INTO player_storage (player_id, `key`, value) ");
        insert.push_values(part, |mut row, entry| {
            row.push_bind(player.id).push_bind(entry.key).push_bind(entry.value);
        });
        insert.build().execute(&mut *tx).await?;
    }

    sqlx::query("DELETE FROM player_spells WHERE player_id = ?")
        .bind(player.id)
        .execute(&mut *tx)
        .await?;
    for part in spells.chunks(ROWS_PER_INSERT) {
        let mut insert = sqlx::QueryBuilder::new("INSERT INTO player_spells (player_id, name) ");
        insert.push_values(part, |mut row, spell| {
            row.push_bind(player.id).push_bind(spell);
        });
        insert.build().execute(&mut *tx).await?;
    }

    // 5. Wheel of Destiny blob (upsert). Empty when it failed to load: what is
    // in the database stays.
    if !wheel_data.is_empty() {
        sqlx::query(
            "INSERT INTO player_wheeldata (player_id, slot) VALUES (?, ?)
             ON DUPLICATE KEY UPDATE slot = VALUES(slot)",
        )
        .bind(player.id)
        .bind(wheel_data)
        .execute(&mut *tx)
        .await?;
    }

    // 6. Prey slots (DELETE + INSERT)
    sqlx::query("DELETE FROM player_prey WHERE player_id = ?")
        .bind(player.id)
        .execute(&mut *tx)
        .await?;

    for prey in prey_rows {
        sqlx::query(
            "INSERT INTO player_prey (
                player_id, slot, state, raceid, `option`, bonus_type,
                bonus_rarity, bonus_percentage, bonus_time, free_reroll, monster_list
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(prey.player_id)
        .bind(prey.slot as i32)
        .bind(prey.state as i32)
        .bind(&prey.raceid)
        .bind(prey.option as i32)
        .bind(prey.bonus_type as i32)
        .bind(prey.bonus_rarity as i32)
        .bind(&prey.bonus_percentage)
        .bind(&prey.bonus_time)
        .bind(prey.free_reroll)
        .bind(prey.monster_list.clone())
        .execute(&mut *tx)
        .await?;
    }

    // 7. Outfits, montarias e montaria em uso
    sqlx::query("UPDATE players SET currentmount = ? WHERE id = ?")
        .bind(appearance.current_mount)
        .bind(player.id)
        .execute(&mut *tx)
        .await?;
    for table in ["player_outfits", "player_mounts"] {
        sqlx::query(&format!("DELETE FROM {table} WHERE player_id = ?"))
            .bind(player.id)
            .execute(&mut *tx)
            .await?;
    }
    if !appearance.outfits.is_empty() {
        let mut insert =
            sqlx::QueryBuilder::new("INSERT INTO player_outfits (player_id, outfit_id, addons) ");
        insert.push_values(&appearance.outfits, |mut row, (outfit_id, addons)| {
            row.push_bind(player.id).push_bind(*outfit_id).push_bind(*addons);
        });
        insert.build().execute(&mut *tx).await?;
    }
    if !appearance.mounts.is_empty() {
        let mut insert = sqlx::QueryBuilder::new("INSERT INTO player_mounts (player_id, mount_id) ");
        insert.push_values(&appearance.mounts, |mut row, mount_id| {
            row.push_bind(player.id).push_bind(*mount_id);
        });
        insert.build().execute(&mut *tx).await?;
    }
    Ok(())
}

/// Load player conditions blob from DB.
pub async fn load_player_conditions(
    pool: &MySqlPool,
    player_id: i32,
) -> Result<Vec<u8>> {
    let row = sqlx::query("SELECT conditions FROM players WHERE id = ?")
        .bind(player_id)
        .fetch_optional(pool)
        .await?;

    Ok(row.map_or_else(Vec::new, |row| row.get("conditions")))
}

// ---------------------------------------------------------------------------
// Guilds
// ---------------------------------------------------------------------------

/// Carrega todas as guilds com ranks e membros em um snapshot de inicializacao.
pub async fn load_guilds(pool: &MySqlPool) -> Result<Vec<Guild>> {
    read_guilds(pool, None).await
}

/// Uma guild so, como esta no banco agora.
pub async fn load_guild_state(pool: &MySqlPool, guild_id: u32) -> Result<Option<Guild>> {
    Ok(read_guilds(pool, Some(guild_id)).await?.pop())
}

async fn read_guilds(pool: &MySqlPool, only: Option<u32>) -> Result<Vec<Guild>> {
    let guild_rows = sqlx::query("SELECT id, name, ownerid, motd, balance FROM guilds WHERE world_id = ? AND id = COALESCE(?, id) ORDER BY id ASC")
        .bind(world_id())
        .bind(only)
        .fetch_all(pool)
        .await?;

    let mut guilds = std::collections::HashMap::<u32, Guild>::with_capacity(guild_rows.len());
    for row in guild_rows {
        let guild_id = row.get::<i32, _>("id").max(0) as u32;
        guilds.insert(
            guild_id,
            Guild {
                id: guild_id,
                name: row.get("name"),
                owner_id: row.get::<i32, _>("ownerid").max(0) as u32,
                motd: row.get("motd"),
                ranks: Vec::new(),
                members: Vec::new(),
                bank_balance: col_u64(&row, "balance"),
                members_online: Vec::new(),
                active_wars: Vec::new(),
                member_count_total: 0, // populated abaixo apos load membros
            },
        );
    }

    if guilds.is_empty() {
        return Ok(Vec::new());
    }

    let rank_rows = sqlx::query(
        "SELECT id, guild_id, name, level
         FROM guild_ranks
         WHERE guild_id = COALESCE(?, guild_id)
         ORDER BY guild_id ASC, level DESC, id ASC",
    )
    .bind(only)
    .fetch_all(pool)
    .await?;

    for row in rank_rows {
        let guild_id = row.get::<i32, _>("guild_id").max(0) as u32;
        let Some(guild) = guilds.get_mut(&guild_id) else {
            continue;
        };

        guild.ranks.push(GuildRank {
            id: row.get::<i32, _>("id").max(0) as u32,
            name: row.get("name"),
            level: row.get::<i32, _>("level").max(0) as u32,
        });
    }

    let member_rows = sqlx::query(
        "SELECT gm.player_id, gm.guild_id, gm.rank_id, gm.nick, p.name AS player_name
         FROM guild_membership gm
         INNER JOIN players p ON p.id = gm.player_id
         WHERE gm.guild_id = COALESCE(?, gm.guild_id)
         ORDER BY gm.guild_id ASC, p.name ASC",
    )
    .bind(only)
    .fetch_all(pool)
    .await?;

    for row in member_rows {
        let guild_id = row.get::<i32, _>("guild_id").max(0) as u32;
        let Some(guild) = guilds.get_mut(&guild_id) else {
            continue;
        };

        guild.members.push(GuildMember {
            player_id: row.get::<i32, _>("player_id").max(0) as u32,
            name: row.get("player_name"),
            rank_id: row.get::<i32, _>("rank_id").max(0) as u32,
            nick: row.get("nick"),
        });
    }

    // Popular member_count_total (total de membros — distinto do snapshot online)
    for guild in guilds.values_mut() {
        guild.member_count_total = guild.members.len() as u32;
    }

    // Carregar wars ativas (status=1). Cada war eh bidirecional: guild1<->guild2.
    let war_rows = sqlx::query(
        "SELECT guild1, guild2 FROM guild_wars WHERE status = 1",
    )
    .fetch_all(pool)
    .await?;

    for row in war_rows {
        let g1 = row.try_get::<i32, _>("guild1").unwrap_or(0).max(0) as u32;
        let g2 = row.try_get::<i32, _>("guild2").unwrap_or(0).max(0) as u32;
        if g1 == 0 || g2 == 0 {
            continue;
        }
        if let Some(g) = guilds.get_mut(&g1) {
            if !g.active_wars.contains(&g2) {
                g.active_wars.push(g2);
            }
        }
        if let Some(g) = guilds.get_mut(&g2) {
            if !g.active_wars.contains(&g1) {
                g.active_wars.push(g1);
            }
        }
    }

    let mut guilds = guilds.into_values().collect::<Vec<_>>();
    guilds.sort_by_key(|guild| guild.id);
    Ok(guilds)
}

/// Atualiza o MOTD da guild no banco. C++ `IOGuild::saveGuild`.
pub async fn update_guild_motd(pool: &MySqlPool, guild_id: u32, motd: &str) -> Result<()> {
    sqlx::query("UPDATE guilds SET motd = ? WHERE id = ?")
        .bind(motd)
        .bind(guild_id as i32)
        .execute(pool)
        .await?;
    Ok(())
}

/// Atualiza o balance (bank_balance) da guild no banco.
pub async fn update_guild_balance(pool: &MySqlPool, guild_id: u32, balance: u64) -> Result<()> {
    sqlx::query("UPDATE guilds SET balance = ? WHERE id = ?")
        .bind(balance as i64)
        .bind(guild_id as i32)
        .execute(pool)
        .await?;
    Ok(())
}

/// Apaga uma guild e suas dependencias do banco.
/// guildwar_kills tem ON DELETE CASCADE via FK warid → guild_wars.
pub async fn delete_guild_cascade(pool: &MySqlPool, guild_id: u32) -> Result<()> {
    let gid = guild_id as i32;
    sqlx::query("DELETE FROM guild_membership WHERE guild_id = ?")
        .bind(gid)
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM guild_ranks WHERE guild_id = ?")
        .bind(gid)
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM guild_wars WHERE guild1 = ? OR guild2 = ?")
        .bind(gid)
        .bind(gid)
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM guilds WHERE id = ?")
        .bind(gid)
        .execute(pool)
        .await?;
    Ok(())
}

/// Carrega dados de uma guild pelo id.
pub async fn load_guild(pool: &MySqlPool, guild_id: i32) -> Result<Option<GuildRow>> {
    let row = sqlx::query(
        "SELECT id, level, name, ownerid, creationdata, motd, residence, balance, points
         FROM guilds WHERE id = ?",
    )
    .bind(guild_id)
    .fetch_optional(pool)
    .await?;

    Ok(row.map(|r| GuildRow {
        id: r.get("id"),
        level: r.get("level"),
        name: r.get("name"),
        ownerid: r.get("ownerid"),
        creationdata: r.get("creationdata"),
        motd: r.get("motd"),
        residence: r.get("residence"),
        balance: r.get("balance"),
        points: r.get("points"),
    }))
}

/// Carrega membros de uma guild (JOIN membership + players + ranks).
pub async fn load_guild_members(pool: &MySqlPool, guild_id: i32) -> Result<Vec<GuildMemberRow>> {
    let rows = sqlx::query(
        "SELECT gm.player_id, p.name AS player_name, gm.guild_id,
                gm.rank_id, gr.name AS rank_name, gr.level AS rank_level, gm.nick
         FROM guild_membership gm
         INNER JOIN players p ON p.id = gm.player_id
         INNER JOIN guild_ranks gr ON gr.id = gm.rank_id
         WHERE gm.guild_id = ?
         ORDER BY gr.level DESC, p.name ASC",
    )
    .bind(guild_id)
    .fetch_all(pool)
    .await?;

    let members = rows
        .into_iter()
        .map(|r| GuildMemberRow {
            player_id: r.get("player_id"),
            player_name: r.get("player_name"),
            guild_id: r.get("guild_id"),
            rank_id: r.get("rank_id"),
            rank_name: r.get("rank_name"),
            rank_level: r.get("rank_level"),
            nick: r.get("nick"),
        })
        .collect();

    Ok(members)
}

// ---------------------------------------------------------------------------
// Houses
// ---------------------------------------------------------------------------

/// Carrega todas as houses do banco (tabela houses).
/// Mesmo padrao do Canary C++ em iomapserialize.cpp.
pub async fn load_houses(pool: &MySqlPool) -> Result<Vec<HouseRow>> {
    let rows = sqlx::query(
        "SELECT h.id, h.owner, h.new_owner, h.paid, h.warnings, h.name, h.rent, h.town_id, h.size,
                h.guildid, h.beds, h.bidder, h.bidder_name, h.highest_bid, h.internal_bid,
                h.bid_end_date, h.state, h.transfer_status,
                p.name AS owner_name, CAST(p.account_id AS SIGNED) AS owner_account
         FROM houses h LEFT JOIN players p ON p.id = h.owner WHERE h.world_id = ?",
    )
    .bind(world_id())
    .fetch_all(pool)
    .await?;

    let houses = rows
        .into_iter()
        .map(|r| HouseRow {
            id: r.get("id"),
            owner: r.get("owner"),
            new_owner: r.get("new_owner"),
            paid: r.get("paid"),
            warnings: r.get("warnings"),
            name: r.get("name"),
            rent: r.get("rent"),
            town_id: r.get("town_id"),
            size: r.get("size"),
            guildid: r.get("guildid"),
            beds: r.get("beds"),
            bidder: r.get("bidder"),
            bidder_name: r.get("bidder_name"),
            highest_bid: col_u64(&r, "highest_bid"),
            internal_bid: col_u64(&r, "internal_bid"),
            bid_end_date: r.get("bid_end_date"),
            state: r.get("state"),
            transfer_status: r.get::<Option<i8>, _>("transfer_status").unwrap_or(0),
            owner_name: r.get("owner_name"),
            owner_account: r.get::<Option<i64>, _>("owner_account").map(|id| id as u32),
        })
        .collect();

    Ok(houses)
}

/// Carrega listas de acesso das houses (guest/subowner/doors).
pub async fn load_house_lists(pool: &MySqlPool) -> Result<Vec<HouseListRow>> {
    let rows = sqlx::query("SELECT house_id, listid, list FROM house_lists WHERE world_id = ?")
        .bind(world_id())
        .fetch_all(pool)
        .await?;

    let lists = rows
        .into_iter()
        .map(|r| HouseListRow {
            house_id: r.get("house_id"),
            listid: r.get("listid"),
            list: r.get("list"),
        })
        .collect();

    Ok(lists)
}

/// Salva (upsert) uma access list de house (guest, subowner, ou door).
pub async fn save_house_access_list(
    pool: &MySqlPool,
    house_id: u32,
    list_id: u32,
    text: &str,
) -> Result<()> {
    sqlx::query("REPLACE INTO house_lists (house_id, listid, list, world_id) VALUES (?, ?, ?, ?)")
        .bind(house_id as i32)
        .bind(list_id as i32)
        .bind(text)
        .bind(world_id())
        .execute(pool)
        .await?;
    Ok(())
}

/// Write the rows of these houses (C++ `IOMapSerialize::saveHouseInfo`).
pub async fn save_houses(pool: &MySqlPool, houses: &[&crate::game::house_system::House]) -> Result<()> {
    let world = world_id();
    let mut tx = pool.begin().await?;
    for some in houses.chunks(500) {
        let mut insert = sqlx::QueryBuilder::new(
            "INSERT INTO houses (id, owner, new_owner, paid, warnings, name, town_id, rent, size, beds, bidder,
                                 bidder_name, highest_bid, internal_bid, bid_end_date, state, transfer_status,
                                 world_id) ",
        );
        insert.push_values(some, |mut row, house| {
            row.push_bind(house.id)
                .push_bind(house.owner_guid)
                .push_bind(house.new_owner)
                .push_bind(house.paid_until)
                .push_bind(house.warnings)
                .push_bind(&house.name)
                .push_bind(house.town_id)
                .push_bind(house.rent)
                .push_bind(house.size)
                .push_bind(house.bed_count)
                .push_bind(house.bidder)
                .push_bind(&house.bidder_name)
                .push_bind(house.highest_bid)
                .push_bind(house.internal_bid)
                .push_bind(house.bid_end_date)
                .push_bind(house.state as u16)
                .push_bind(house.transfer_accepted)
                .push_bind(world);
        });
        insert.push(
            " ON DUPLICATE KEY UPDATE owner = VALUES(owner), new_owner = VALUES(new_owner), paid = VALUES(paid),
              warnings = VALUES(warnings), name = VALUES(name), town_id = VALUES(town_id), rent = VALUES(rent),
              size = VALUES(size), beds = VALUES(beds), bidder = VALUES(bidder), bidder_name = VALUES(bidder_name),
              highest_bid = VALUES(highest_bid), internal_bid = VALUES(internal_bid),
              bid_end_date = VALUES(bid_end_date), state = VALUES(state), transfer_status = VALUES(transfer_status)",
        );
        insert.build().execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// C++ `savePlayerNamesAndChangeName`: the first name stays in every line.
pub async fn rename_player(pool: &MySqlPool, player_id: u32, name: &str, old_name: &str) -> Result<()> {
    let mut tx = pool.begin().await?;
    let former: Option<String> =
        sqlx::query_scalar("SELECT former_name FROM player_oldnames WHERE player_id = ? LIMIT 1")
            .bind(player_id)
            .fetch_optional(&mut *tx)
            .await?;
    sqlx::query(
        "INSERT INTO player_oldnames (player_id, former_name, name, old_name, date)
         VALUES (?, ?, ?, ?, UNIX_TIMESTAMP())",
    )
    .bind(player_id)
    .bind(former.as_deref().unwrap_or(old_name))
    .bind(name)
    .bind(old_name)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE players SET name = ? WHERE id = ?")
        .bind(name)
        .bind(player_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn delete_house_lists(pool: &MySqlPool, house_id: u32) -> Result<()> {
    sqlx::query("DELETE FROM house_lists WHERE house_id = ? AND world_id = ?")
        .bind(house_id)
        .bind(world_id())
        .execute(pool)
        .await?;
    Ok(())
}

/// What the houses need to know about a character.
#[derive(Debug, Clone)]
pub struct HouseCandidate {
    pub id: u32,
    pub name: String,
    pub account_id: u32,
    pub vocation: u32,
    /// Unix seconds.
    pub premium_ends: i64,
    pub last_login: i64,
}

/// `bought` can be negative, when days are taken back.
pub async fn save_premium(pool: &MySqlPool, account_id: u32, days: u32, ends: i64, bought: i32) -> Result<()> {
    sqlx::query(
        "UPDATE accounts SET premdays = ?, lastday = ?,
                premdays_purchased = GREATEST(CAST(premdays_purchased AS SIGNED) + ?, 0) WHERE id = ?",
    )
    .bind(days)
    .bind(ends)
    .bind(bought)
    .bind(account_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn load_house_candidate(pool: &MySqlPool, player_id: u32) -> Result<Option<HouseCandidate>> {
    let row = sqlx::query(
        "SELECT p.name, p.account_id, p.vocation, CAST(a.lastday AS SIGNED) AS premium_ends,
                CAST(p.lastlogin AS SIGNED) AS last_login
         FROM players p INNER JOIN accounts a ON a.id = p.account_id WHERE p.id = ?",
    )
    .bind(player_id)
    .fetch_optional(pool)
    .await?;
    row.map(|row| {
        Ok(HouseCandidate {
            id: player_id,
            name: row.try_get("name")?,
            account_id: col_u32(&row, "account_id"),
            vocation: col_u32(&row, "vocation"),
            premium_ends: row.try_get("premium_ends")?,
            last_login: row.try_get("last_login")?,
        })
    })
    .transpose()
}

/// Items for the inbox of a character that is offline.
pub async fn append_inbox_items(pool: &MySqlPool, player_id: u32, items: &[PlayerItemRow]) -> Result<()> {
    let mut tx = pool.begin().await?;
    deliver_offline(&mut tx, player_id, items, 0).await?;
    tx.commit().await?;
    Ok(())
}

/// `false`, and nothing taken, when the balance is not enough.
pub async fn debit_bank_balance(pool: &MySqlPool, player_id: u32, amount: u64) -> Result<bool> {
    let done = sqlx::query("UPDATE players SET balance = balance - ? WHERE id = ? AND balance >= ?")
        .bind(amount)
        .bind(player_id)
        .bind(amount)
        .execute(pool)
        .await?;
    Ok(done.rows_affected() == 1)
}

/// Carrega todos os blobs serializados de houses (tile_store).
pub async fn load_all_tile_store_rows(pool: &MySqlPool) -> Result<Vec<(u32, Vec<u8>)>> {
    let rows = sqlx::query("SELECT house_id, data FROM tile_store WHERE world_id = ? ORDER BY house_id")
        .bind(world_id())
        .fetch_all(pool)
        .await?;

    Ok(rows
        .into_iter()
        .map(|row| {
            (
                row.get::<i32, _>("house_id").max(0) as u32,
                row.get::<Vec<u8>, _>("data"),
            )
        })
        .collect())
}

/// Carrega todos os blobs serializados de uma house.
pub async fn load_tile_store(pool: &MySqlPool, house_id: u32) -> Result<Vec<Vec<u8>>> {
    let rows = sqlx::query("SELECT data FROM tile_store WHERE house_id = ? AND world_id = ?")
        .bind(house_id as i32)
        .bind(world_id())
        .fetch_all(pool)
        .await?;

    Ok(rows
        .into_iter()
        .map(|row| row.get::<Vec<u8>, _>("data"))
        .collect())
}

/// Substitui o snapshot inteiro de tile_store.
pub async fn replace_all_tile_store_rows(pool: &MySqlPool, rows: &[(u32, Vec<u8>)]) -> Result<()> {
    let mut tx = pool.begin().await?;

    sqlx::query("DELETE FROM tile_store WHERE world_id = ?")
        .bind(world_id())
        .execute(&mut *tx)
        .await?;

    for (house_id, data) in rows {
        sqlx::query("INSERT INTO tile_store (house_id, data, world_id) VALUES (?, ?, ?)")
            .bind(*house_id as i32)
            .bind(data)
            .bind(world_id())
            .execute(&mut *tx)
            .await?;
    }

    tx.commit().await?;
    Ok(())
}

/// Salva itens serializados de uma house (tile_store).
pub async fn save_tile_store(pool: &MySqlPool, house_id: u32, rows: &[Vec<u8>]) -> Result<()> {
    let mut tx = pool.begin().await?;

    sqlx::query("DELETE FROM tile_store WHERE house_id = ? AND world_id = ?")
        .bind(house_id as i32)
        .bind(world_id())
        .execute(&mut *tx)
        .await?;

    for data in rows {
        sqlx::query("INSERT INTO tile_store (house_id, data, world_id) VALUES (?, ?, ?)")
            .bind(house_id as i32)
            .bind(data)
            .bind(world_id())
            .execute(&mut *tx)
            .await?;
    }

    tx.commit().await?;
    Ok(())
}

/// Remove itens serializados de uma house (ao perder a casa).
pub async fn delete_tile_store(pool: &MySqlPool, house_id: u32) -> Result<()> {
    sqlx::query("DELETE FROM tile_store WHERE house_id = ? AND world_id = ?")
        .bind(house_id as i32)
        .bind(world_id())
        .execute(pool)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sha1_matches_php() {
        // PHP: sha1("test") = "a94a8fe5ccb19ba61c4c0873d391e987982fbbd3"
        assert_eq!(sha1_hex("test"), "a94a8fe5ccb19ba61c4c0873d391e987982fbbd3");

        // PHP: sha1("") = "da39a3ee5e6b4b0d3255bfef95601890afd80709"
        assert_eq!(sha1_hex(""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");

        // PHP: sha1("password123") = "cbfdac6008f9cab4083784cbd1874f76618d2a97"
        assert_eq!(
            sha1_hex("password123"),
            "cbfdac6008f9cab4083784cbd1874f76618d2a97"
        );
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9e: extended SHA1 + helper tests (sem hit no DB real)
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn sha1_hex_length_is_always_40() {
        // SHA1 always produces 160 bits = 20 bytes = 40 hex chars.
        assert_eq!(sha1_hex("a").len(), 40);
        assert_eq!(sha1_hex("abc").len(), 40);
        assert_eq!(sha1_hex(&"x".repeat(1000)).len(), 40);
    }

    #[test]
    fn sha1_hex_only_lowercase_hex_chars() {
        let h = sha1_hex("HelloWorld!");
        for c in h.chars() {
            assert!(
                c.is_ascii_digit() || ('a'..='f').contains(&c),
                "non-lowercase-hex char: {c:?}"
            );
        }
    }

    #[test]
    fn sha1_hex_abc_canonical_value() {
        // RFC 3174 canonical: sha1("abc") = a9993e364706816aba3e25717850c26c9cd0d89d
        assert_eq!(
            sha1_hex("abc"),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
    }

    #[test]
    fn sha1_hex_unicode_input_treats_as_bytes() {
        // sha1 operates on bytes; UTF-8 encoded "café" should hash deterministically.
        let h1 = sha1_hex("café");
        let h2 = sha1_hex("café");
        assert_eq!(h1, h2, "same input must produce same hash");
        assert_eq!(h1.len(), 40);
    }

    #[test]
    fn sha1_hex_long_input_pads_correctly() {
        // 56 bytes is the SHA1 padding boundary (64 - 8 = 56).
        // Verifies our impl handles the pad-overflow path.
        let h = sha1_hex(&"a".repeat(55));
        assert_eq!(h.len(), 40);
        let h = sha1_hex(&"a".repeat(56));
        assert_eq!(h.len(), 40);
        let h = sha1_hex(&"a".repeat(64));
        assert_eq!(h.len(), 40);
    }

    #[test]
    fn ring_compat_sha1_byte_array_consistent_with_hex() {
        // The byte array form should match the hex form bytewise.
        let bytes = ring_compat_sha1(b"test");
        let hex = sha1_hex("test");
        let mut from_bytes = String::with_capacity(40);
        for b in bytes {
            use std::fmt::Write;
            write!(from_bytes, "{:02x}", b).unwrap();
        }
        assert_eq!(from_bytes, hex);
    }

    #[test]
    fn sha1_different_inputs_produce_different_hashes() {
        // Avalanche: tiny input change produces wildly different hash.
        let h1 = sha1_hex("password");
        let h2 = sha1_hex("Password");
        let h3 = sha1_hex("password ");
        assert_ne!(h1, h2);
        assert_ne!(h1, h3);
        assert_ne!(h2, h3);
    }

}

// ---------------------------------------------------------------------------
// Depot Items
// ---------------------------------------------------------------------------

/// Load depot items for a player (table player_depotitems).
pub async fn load_player_depot_items(
    pool: &MySqlPool,
    player_id: i32,
) -> Result<Vec<PlayerItemRow>> {
    let rows = sqlx::query(
        "SELECT pid, sid, itemtype, count, attributes FROM player_depotitems WHERE player_id = ? ORDER BY sid DESC",
    )
    .bind(player_id)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|r| PlayerItemRow {
            player_id,
            pid: r.get("pid"),
            sid: r.get("sid"),
            itemtype: r.get("itemtype"),
            count: r.get("count"),
            attributes: r.get("attributes"),
        })
        .collect())
}

/// Save depot items for a player.
pub async fn save_player_depot_items(
    pool: &MySqlPool,
    player_id: i32,
    items: &[(u16, u16, u16, u16)], // (pid, sid, itemtype, count)
) -> Result<()> {
    sqlx::query("DELETE FROM player_depotitems WHERE player_id = ?")
        .bind(player_id)
        .execute(pool)
        .await?;

    for &(pid, sid, item_type, count) in items {
        sqlx::query(
            "INSERT INTO player_depotitems (player_id, pid, sid, itemtype, count, attributes) VALUES (?, ?, ?, ?, ?, '')",
        )
        .bind(player_id)
        .bind(pid as i32)
        .bind(sid as i32)
        .bind(item_type as i32)
        .bind(count as i32)
        .execute(pool)
        .await?;
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Inbox Items
// ---------------------------------------------------------------------------

/// Load inbox items for a player.
pub async fn load_player_inbox_items(
    pool: &MySqlPool,
    player_id: i32,
) -> Result<Vec<PlayerItemRow>> {
    let rows = sqlx::query(
        "SELECT pid, sid, itemtype, count, attributes FROM player_inboxitems WHERE player_id = ? ORDER BY sid DESC",
    )
    .bind(player_id)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|r| PlayerItemRow {
            player_id,
            pid: r.get("pid"),
            sid: r.get("sid"),
            itemtype: r.get("itemtype"),
            count: r.get("count"),
            attributes: r.get("attributes"),
        })
        .collect())
}

/// What a player has in the reward chest.
pub async fn load_player_reward_items(
    pool: &MySqlPool,
    player_id: i32,
) -> Result<Vec<PlayerItemRow>> {
    let rows = sqlx::query(
        "SELECT pid, sid, itemtype, count, attributes FROM player_rewards WHERE player_id = ? ORDER BY sid DESC",
    )
    .bind(player_id)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|r| PlayerItemRow {
            player_id,
            pid: r.get("pid"),
            sid: r.get("sid"),
            itemtype: r.get("itemtype"),
            count: r.get("count"),
            attributes: r.get("attributes"),
        })
        .collect())
}

// ---------------------------------------------------------------------------
// Market Offers
// ---------------------------------------------------------------------------

/// Linha de `market_offers` com o nome do dono. As colunas sao `UNSIGNED`, e `get::<i64>` nelas
/// derruba a thread do mundo: use sempre os helpers `col_*`.
fn market_offer_from_row(r: &MySqlRow) -> MarketOfferRow {
    MarketOfferRow {
        id: col_u32(r, "id"),
        player_id: col_u32(r, "player_id"),
        sale: col_u8(r, "sale") != 0,
        item_type: col_u16(r, "itemtype"),
        amount: col_u16(r, "amount"),
        price: col_u64(r, "price"),
        created: col_u64(r, "created"),
        anonymous: col_u8(r, "anonymous") != 0,
        tier: col_u8(r, "tier"),
        player_name: r.try_get::<String, _>("player_name").unwrap_or_default(),
    }
}

/// Ofertas criadas ate `expire_before` (epoch) neste mundo.
pub async fn load_expired_market_offers(
    pool: &MySqlPool,
    expire_before: u64,
) -> Result<Vec<MarketOfferRow>> {
    let rows = sqlx::query("SELECT * FROM market_offers WHERE created <= ? AND world_id = ?")
        .bind(expire_before)
        .bind(world_id())
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(market_offer_from_row).collect())
}

/// Load active market offers for browsing (filtered by item + tier).
pub async fn load_market_offers(pool: &MySqlPool, item_id: u16, tier: u8) -> Result<Vec<MarketOfferRow>> {
    let rows = sqlx::query(
        "SELECT mo.id, mo.player_id, mo.sale, mo.itemtype, mo.amount, mo.price, mo.created, mo.anonymous, mo.tier, p.name as player_name
         FROM market_offers mo
         LEFT JOIN players p ON mo.player_id = p.id
         WHERE mo.itemtype = ? AND mo.tier = ? AND mo.world_id = ?
         ORDER BY mo.id DESC
         LIMIT ?",
    )
    .bind(item_id as i32)
    .bind(tier as i32)
    .bind(world_id())
    .bind(MAX_LISTED_MARKET_OFFERS)
    .fetch_all(pool)
    .await?;

    Ok(rows.iter().map(market_offer_from_row).collect())
}

// ---------------------------------------------------------------------------
// Stash Items
// ---------------------------------------------------------------------------

/// Load stash items for a player.
pub async fn load_player_stash(pool: &MySqlPool, player_id: i32) -> Result<Vec<(u16, u32)>> {
    let rows = sqlx::query("SELECT item_id, item_count FROM player_stash WHERE player_id = ?")
        .bind(player_id)
        .fetch_all(pool)
        .await?;

    Ok(rows
        .into_iter()
        .map(|r| {
            (
                r.get::<i32, _>("item_id") as u16,
                r.get::<i32, _>("item_count") as u32,
            )
        })
        .collect())
}

/// Market offer row returned from database.
#[derive(Debug, Clone)]
pub struct MarketOfferRow {
    pub id: u32,
    pub player_id: u32,
    pub sale: bool,
    pub item_type: u16,
    pub amount: u16,
    pub price: u64,
    pub created: u64,
    pub anonymous: bool,
    pub tier: u8,
    pub player_name: String,
}

/// Market history row returned from database.
#[derive(Debug, Clone)]
pub struct MarketHistoryRow {
    pub sale: bool,
    pub item_type: u16,
    pub amount: u16,
    pub price: u64,
    pub expires_at: u64,
    pub state: u8,
    pub tier: u8,
}

/// For how many seconds an offer of the market stands (`marketOfferDuration`).
pub fn market_offer_duration() -> u64 {
    crate::config::get_unsigned("marketOfferDuration")
}

/// The most offers that one list of the market shows.
const MAX_LISTED_MARKET_OFFERS: u32 = 1500;

const MARKET_COUNTER_MASK: u32 = 0xABCDEF;

/// The client names an offer by its end time and this number.
pub fn market_offer_counter(id: u32) -> u16 {
    ((id ^ MARKET_COUNTER_MASK) & 0xFFFF) as u16
}

/// Load active market offers filtered by player_id (own offers).
pub async fn load_market_offers_by_player(
    pool: &MySqlPool,
    player_id: u32,
) -> Result<Vec<MarketOfferRow>> {
    let rows = sqlx::query(
        "SELECT mo.id, mo.player_id, mo.sale, mo.itemtype, mo.amount, mo.price, mo.created, mo.anonymous, mo.tier, p.name as player_name
         FROM market_offers mo
         LEFT JOIN players p ON mo.player_id = p.id
         WHERE mo.player_id = ? AND mo.world_id = ?
         ORDER BY mo.id DESC
         LIMIT ?",
    )
    .bind(player_id as i32)
    .bind(world_id())
    .bind(MAX_LISTED_MARKET_OFFERS)
    .fetch_all(pool)
    .await?;

    Ok(rows.iter().map(market_offer_from_row).collect())
}

/// What the items are worth in the market (C++ `Game::loadItemsPrice`): the mean
/// of the purchases, or the best open purchase offer when it is higher.
pub async fn load_market_prices(pool: &MySqlPool) -> Result<crate::game::item_prices::Prices> {
    const PURCHASE: u8 = 0;
    const ACCEPTED: u8 = 3;
    let mut prices = crate::game::item_prices::Prices::new();
    let bought = sqlx::query(
        "SELECT itemtype, tier, CAST(SUM(price) DIV COUNT(price) AS UNSIGNED) AS price
         FROM market_history WHERE sale = ? AND state = ? AND world_id = ?
         GROUP BY itemtype, tier",
    )
    .bind(PURCHASE)
    .bind(ACCEPTED)
    .bind(world_id())
    .fetch_all(pool)
    .await?;
    let wanted = sqlx::query(
        "SELECT itemtype, tier, MAX(price) AS price FROM market_offers
         WHERE sale = ? AND world_id = ? GROUP BY itemtype, tier",
    )
    .bind(PURCHASE)
    .bind(world_id())
    .fetch_all(pool)
    .await?;
    for row in bought.iter().chain(&wanted) {
        let price = prices.entry((col_u16(row, "itemtype"), col_u8(row, "tier"))).or_default();
        *price = col_u64(row, "price").max(*price);
    }
    Ok(prices)
}

/// Load own market history for a player.
pub async fn load_market_history(
    pool: &MySqlPool,
    player_id: u32,
) -> Result<Vec<MarketHistoryRow>> {
    let rows = sqlx::query(
        "SELECT sale, itemtype, amount, price, expires_at, state, tier
         FROM market_history
         WHERE player_id = ? AND world_id = ?
         ORDER BY inserted DESC
         LIMIT 1620",
    )
    .bind(player_id as i32)
    .bind(world_id())
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|r| MarketHistoryRow {
            sale: col_u8(&r, "sale") != 0,
            item_type: col_u16(&r, "itemtype"),
            amount: col_u16(&r, "amount"),
            price: col_u64(&r, "price"),
            expires_at: col_u64(&r, "expires_at"),
            state: match col_u8(&r, "state") {
                255 => 3, // ACCEPTEDEX -> ACCEPTED
                state => state,
            },
            tier: col_u8(&r, "tier"),
        })
        .collect())
}

/// C++ `IOMarket::getOfferByCounter`.
pub async fn get_market_offer_by_counter(
    pool: &MySqlPool,
    timestamp: u32,
    counter: u16,
) -> Result<Option<MarketOfferRow>> {
    let created = u64::from(timestamp).saturating_sub(market_offer_duration());
    let row = sqlx::query(
        "SELECT mo.id, mo.player_id, mo.sale, mo.itemtype, mo.amount, mo.price, mo.created, mo.anonymous, mo.tier, p.name as player_name
         FROM market_offers mo
         LEFT JOIN players p ON mo.player_id = p.id
         WHERE mo.created = ? AND mo.world_id = ? AND ((mo.id ^ ?) & 65535) = ?
         LIMIT 1",
    )
    .bind(created)
    .bind(world_id())
    .bind(MARKET_COUNTER_MASK)
    .bind(counter)
    .fetch_optional(pool)
    .await?;
    Ok(row.as_ref().map(market_offer_from_row))
}

/// Count active offers for a player.
pub async fn get_player_offer_count(pool: &MySqlPool, player_id: u32) -> Result<u32> {
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM market_offers WHERE player_id = ? AND world_id = ?")
            .bind(player_id)
            .bind(world_id())
            .fetch_one(pool)
            .await?;
    Ok(count as u32)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarketOfferCounts {
    /// Offers of the player, on both sides.
    pub own: u32,
    /// Offers of the player on the side asked for.
    pub own_side: u32,
    /// Offers of anybody for the item and tier on that side.
    pub item_side: u32,
}

pub async fn count_market_offers(
    pool: &MySqlPool,
    player_id: u32,
    item_id: u16,
    tier: u8,
    sale: bool,
) -> Result<MarketOfferCounts> {
    let own_side: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM market_offers WHERE player_id = ? AND sale = ? AND world_id = ?",
    )
    .bind(player_id)
    .bind(sale)
    .bind(world_id())
    .fetch_one(pool)
    .await?;
    let item_side: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM market_offers WHERE itemtype = ? AND tier = ? AND sale = ? AND world_id = ?",
    )
    .bind(item_id)
    .bind(tier)
    .bind(sale)
    .bind(world_id())
    .fetch_one(pool)
    .await?;
    Ok(MarketOfferCounts {
        own: get_player_offer_count(pool, player_id).await?,
        own_side: own_side as u32,
        item_side: item_side as u32,
    })
}

pub async fn load_player_account(pool: &MySqlPool, player_id: u32) -> Result<Option<u32>> {
    let account: Option<i64> =
        sqlx::query_scalar("SELECT CAST(account_id AS SIGNED) FROM players WHERE id = ?")
            .bind(player_id)
            .fetch_optional(pool)
            .await?;
    Ok(account.map(|id| id as u32))
}

/// Row of `market_web_orders`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebOrder {
    pub id: u64,
    pub offer_id: u32,
    pub buyer_id: u32,
    pub buyer_account_id: u32,
    pub seller_id: u32,
    pub seller_account_id: u32,
    /// 0, like the amount, when the row has a value that does not fit.
    pub item_type: u16,
    pub amount: u16,
    /// Of the whole order.
    pub price: u64,
    pub tier: u8,
    pub currency: String,
}

impl WebOrder {
    pub fn in_gold(&self) -> bool {
        self.currency == "gold"
    }

    fn in_coins(&self) -> bool {
        self.currency == "tibia_coin"
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebOrderOutcome {
    Completed,
    /// Somebody else took it, or the site cancelled it.
    Taken,
    Failed(String),
}

pub async fn load_web_orders(pool: &MySqlPool) -> Result<Vec<WebOrder>> {
    let rows = sqlx::query(
        "SELECT id, offer_id, buyer_id, buyer_account_id, seller_id, seller_account_id, itemtype, amount, price,
                tier, currency_type
         FROM market_web_orders WHERE status = 'PENDING' AND world_id = ? ORDER BY id LIMIT 20",
    )
    .bind(world_id())
    .fetch_all(pool)
    .await?;
    rows.iter()
        .map(|row| {
            let short = |column| row.try_get::<i32, _>(column).map(|value| u16::try_from(value).unwrap_or(0));
            Ok(WebOrder {
                id: row.try_get("id")?,
                offer_id: col_u32(row, "offer_id"),
                buyer_id: col_u32(row, "buyer_id"),
                buyer_account_id: col_u32(row, "buyer_account_id"),
                seller_id: col_u32(row, "seller_id"),
                seller_account_id: col_u32(row, "seller_account_id"),
                item_type: short("itemtype")?,
                amount: short("amount")?,
                price: row.try_get("price")?,
                tier: row.try_get("tier")?,
                currency: row.try_get("currency_type")?,
            })
        })
        .collect()
}

/// C++ `CoinType`.
const COIN_NORMAL: u8 = 1;
const COIN_TRANSFERABLE: u8 = 3;
const COINS_ADDED: u8 = 1;
const COINS_REMOVED: u8 = 2;

async fn log_coins(
    tx: &mut sqlx::Transaction<'_, sqlx::MySql>,
    account_id: u32,
    coin: u8,
    action: u8,
    amount: u64,
    description: &str,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO coins_transactions (account_id, type, coin_type, amount, description) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(account_id)
    .bind(action)
    .bind(coin)
    .bind(amount)
    .bind(description)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

fn coins_from_row(row: &MySqlRow) -> Coins {
    Coins {
        normal: u64::from(col_u32(row, "coins")),
        transferable: u64::from(col_u32(row, "coins_transferable")),
    }
}

pub async fn load_coins(pool: &MySqlPool, account_id: u32) -> Result<Coins> {
    let row = sqlx::query("SELECT coins, coins_transferable FROM accounts WHERE id = ?")
        .bind(account_id)
        .fetch_optional(pool)
        .await?;
    Ok(row.as_ref().map(coins_from_row).unwrap_or_default())
}

/// `None`, and nothing changed, when `change` refuses or the account is gone.
pub async fn change_coins(
    pool: &MySqlPool,
    account_id: u32,
    detail: &str,
    change: impl Fn(Coins) -> Option<Coins>,
) -> Result<Option<Coins>> {
    let mut tx = pool.begin().await?;
    let row = sqlx::query("SELECT coins, coins_transferable FROM accounts WHERE id = ? FOR UPDATE")
        .bind(account_id)
        .fetch_optional(&mut *tx)
        .await?;
    let Some(before) = row.as_ref().map(coins_from_row) else { return Ok(None) };
    let Some(after) = change(before) else { return Ok(None) };
    sqlx::query("UPDATE accounts SET coins = ?, coins_transferable = ? WHERE id = ?")
        .bind(after.normal)
        .bind(after.transferable)
        .bind(account_id)
        .execute(&mut *tx)
        .await?;
    let changes = [
        (COIN_TRANSFERABLE, before.transferable, after.transferable),
        (COIN_NORMAL, before.normal, after.normal),
    ];
    for (coin, before, after) in changes {
        if before != after && !detail.is_empty() {
            let action = if after > before { COINS_ADDED } else { COINS_REMOVED };
            log_coins(&mut tx, account_id, coin, action, after.abs_diff(before), detail).await?;
        }
    }
    tx.commit().await?;
    Ok(Some(after))
}

/// Take the coins of a web order: transferable ones first, else the normal ones.
async fn charge_coins(tx: &mut sqlx::Transaction<'_, sqlx::MySql>, order: &WebOrder, account: u32) -> Result<bool> {
    let transferable = sqlx::query(
        "UPDATE accounts SET coins_transferable = coins_transferable - ? WHERE id = ? AND coins_transferable >= ?",
    )
    .bind(order.price)
    .bind(account)
    .bind(order.price)
    .execute(&mut **tx)
    .await?;
    if transferable.rows_affected() == 1 {
        log_coins(tx, account, COIN_TRANSFERABLE, COINS_REMOVED, order.price, "Web Market Purchase").await?;
        return Ok(true);
    }
    let normal = sqlx::query("UPDATE accounts SET coins = coins - ? WHERE id = ? AND coins >= ?")
        .bind(order.price)
        .bind(order.buyer_account_id)
        .bind(order.price)
        .execute(&mut **tx)
        .await?;
    Ok(normal.rows_affected() == 1)
}

/// Settle an order at once: the offer, both sides and the history (C++
/// `IOMarket::processWebOrders`). `buyer_balance` is the one of a buyer who is
/// online; the caller charges and delivers to who is online after it completes.
pub async fn settle_web_order(
    pool: &MySqlPool,
    order: &WebOrder,
    valid_item: bool,
    buyer_balance: Option<u64>,
    seller_online: bool,
    items: &[PlayerItemRow],
) -> Result<WebOrderOutcome> {
    let mut tx = pool.begin().await?;
    let claimed = sqlx::query("UPDATE market_web_orders SET status = 'PROCESSING' WHERE id = ? AND status = 'PENDING'")
        .bind(order.id)
        .execute(&mut *tx)
        .await?;
    if claimed.rows_affected() != 1 {
        return Ok(WebOrderOutcome::Taken);
    }
    let refused = match exchange_web_order(&mut tx, order, valid_item, buyer_balance, seller_online, items).await? {
        None => {
            sqlx::query(
                "UPDATE market_web_orders SET status = 'COMPLETED', processed_at = UNIX_TIMESTAMP() WHERE id = ?",
            )
            .bind(order.id)
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            return Ok(WebOrderOutcome::Completed);
        }
        Some(reason) => reason,
    };
    tx.rollback().await?;
    fail_web_order(pool, order.id, &refused).await?;
    Ok(WebOrderOutcome::Failed(refused))
}

pub async fn fail_web_order(pool: &MySqlPool, order_id: u64, reason: &str) -> Result<()> {
    sqlx::query(
        "UPDATE market_web_orders SET status = 'FAILED', fail_reason = ?, processed_at = UNIX_TIMESTAMP()
         WHERE id = ? AND status = 'PENDING'",
    )
    .bind(reason)
    .bind(order_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// `Some` with the reason when the order is refused.
async fn exchange_web_order(
    tx: &mut sqlx::Transaction<'_, sqlx::MySql>,
    order: &WebOrder,
    valid_item: bool,
    buyer_balance: Option<u64>,
    seller_online: bool,
    items: &[PlayerItemRow],
) -> Result<Option<String>> {
    let refuse = |reason: &str| Ok(Some(reason.to_string()));
    if order.item_type == 0 || (order.amount > 0 && !valid_item) {
        return refuse("Invalid item type id");
    }
    let offer = sqlx::query("SELECT * FROM market_offers WHERE id = ? AND world_id = ? FOR UPDATE")
        .bind(order.offer_id)
        .bind(world_id())
        .fetch_optional(&mut **tx)
        .await?;
    let Some(offer) = offer.as_ref().map(market_offer_from_row) else {
        return refuse("Market offer no longer available on market");
    };
    // The C++ trusts the site about the side and the owner of the offer.
    if (offer.item_type, offer.tier, offer.sale, offer.player_id)
        != (order.item_type, order.tier, true, order.seller_id)
        || order.amount == 0
        || offer.amount < order.amount
    {
        return refuse("Market offer quantity, item or tier mismatch");
    }
    let account: Option<i64> = sqlx::query_scalar("SELECT CAST(account_id AS SIGNED) FROM players WHERE id = ?")
        .bind(order.buyer_id)
        .fetch_optional(&mut **tx)
        .await?;
    let Some(account) = account else { return refuse("Buyer character not found") };

    let charged = if order.in_coins() {
        charge_coins(tx, order, account as u32).await?
    } else if !order.in_gold() {
        return Ok(Some(format!("Unsupported currency type: {}", order.currency)));
    } else if let Some(balance) = buyer_balance {
        balance >= order.price
    } else {
        let paid = sqlx::query("UPDATE players SET balance = balance - ? WHERE id = ? AND balance >= ?")
            .bind(order.price)
            .bind(order.buyer_id)
            .bind(order.price)
            .execute(&mut **tx)
            .await?;
        // An update that changes nothing affects no row.
        paid.rows_affected() == 1 || order.price == 0
    };
    if !charged {
        return refuse("Buyer has insufficient balance/coins");
    }
    deliver_offline(tx, order.buyer_id, items, 0).await?;

    if order.in_gold() {
        let gold = if seller_online { 0 } else { order.price };
        deliver_offline(tx, order.seller_id, &[], gold).await?;
    } else {
        // Who is offline gets normal coins, as in the C++.
        let column = if seller_online { "coins_transferable" } else { "coins" };
        sqlx::query(&format!("UPDATE accounts SET {column} = {column} + ? WHERE id = ?"))
            .bind(order.price)
            .bind(order.seller_account_id)
            .execute(&mut **tx)
            .await?;
        if seller_online {
            let (account, coin) = (order.seller_account_id, COIN_TRANSFERABLE);
            log_coins(tx, account, coin, COINS_ADDED, order.price, "Web Market Sale").await?;
        }
    }

    sqlx::query("UPDATE market_offers SET amount = amount - ? WHERE id = ?")
        .bind(order.amount)
        .bind(offer.id)
        .execute(&mut **tx)
        .await?;
    sqlx::query("DELETE FROM market_offers WHERE id = ? AND amount = 0").bind(offer.id).execute(&mut **tx).await?;
    // The history of web orders has the total price.
    let sold = MarketOfferRow { price: order.price, ..offer };
    let now = now_seconds();
    append_market_history(tx, order.buyer_id, false, &sold, order.amount, now, 255).await?;
    append_market_history(tx, order.seller_id, true, &sold, order.amount, now, 3).await?;
    Ok(None)
}

/// What goes to a player who is offline, inside the transaction of the offer.
async fn deliver_offline(
    tx: &mut sqlx::Transaction<'_, sqlx::MySql>,
    player_id: u32,
    items: &[PlayerItemRow],
    gold: u64,
) -> Result<()> {
    if gold > 0 {
        sqlx::query("UPDATE players SET balance = balance + ? WHERE id = ?")
            .bind(gold)
            .bind(player_id)
            .execute(&mut **tx)
            .await?;
    }
    if items.is_empty() {
        return Ok(());
    }
    // `sid` is unique for each player: go on from the last one.
    let last: i64 = sqlx::query_scalar(
        "SELECT CAST(COALESCE(MAX(sid), 100) AS SIGNED) FROM player_inboxitems WHERE player_id = ? FOR UPDATE",
    )
    .bind(player_id)
    .fetch_one(&mut **tx)
    .await?;
    for (sid, item) in (last + 1..).zip(items) {
        sqlx::query(
            "INSERT INTO player_inboxitems (player_id, pid, sid, itemtype, count, attributes) VALUES (?, 0, ?, ?, ?, ?)",
        )
        .bind(player_id)
        .bind(sid)
        .bind(item.itemtype)
        .bind(item.count)
        .bind(&item.attributes)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

/// Cancel or expire an offer and return what it held to an owner who is offline.
/// `false` when the offer changed meanwhile; then nothing is written.
pub async fn close_market_offer(
    pool: &MySqlPool,
    offer: &MarketOfferRow,
    state: u8,
    items: &[PlayerItemRow],
    gold: u64,
) -> Result<bool> {
    let mut tx = pool.begin().await?;
    let closed = sqlx::query("DELETE FROM market_offers WHERE id = ? AND amount = ?")
        .bind(offer.id)
        .bind(offer.amount)
        .execute(&mut *tx)
        .await?;
    if closed.rows_affected() != 1 {
        return Ok(false);
    }
    append_market_history(
        &mut tx,
        offer.player_id,
        offer.sale,
        offer,
        offer.amount,
        offer.created + market_offer_duration(),
        state,
    )
    .await?;
    deliver_offline(&mut tx, offer.player_id, items, gold).await?;
    tx.commit().await?;
    Ok(true)
}

/// Take `amount` out of an offer. `states` are the ones of who accepted and of
/// the owner; `items` and `gold` go to an owner who is offline. `false` when
/// the offer no longer has that much; then nothing is written.
pub async fn accept_market_offer(
    pool: &MySqlPool,
    offer: &MarketOfferRow,
    amount: u16,
    accepted_by: u32,
    states: (u8, u8),
    items: &[PlayerItemRow],
    gold: u64,
) -> Result<bool> {
    let mut tx = pool.begin().await?;
    let claimed = sqlx::query("UPDATE market_offers SET amount = amount - ? WHERE id = ? AND amount >= ?")
        .bind(amount)
        .bind(offer.id)
        .bind(amount)
        .execute(&mut *tx)
        .await?;
    if claimed.rows_affected() != 1 {
        return Ok(false);
    }
    sqlx::query("DELETE FROM market_offers WHERE id = ? AND amount = 0")
        .bind(offer.id)
        .execute(&mut *tx)
        .await?;
    let now = now_seconds();
    append_market_history(&mut tx, accepted_by, !offer.sale, offer, amount, now, states.0).await?;
    append_market_history(&mut tx, offer.player_id, offer.sale, offer, amount, now, states.1).await?;
    deliver_offline(&mut tx, offer.player_id, items, gold).await?;
    tx.commit().await?;
    Ok(true)
}

fn now_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

async fn append_market_history(
    tx: &mut sqlx::Transaction<'_, sqlx::MySql>,
    player_id: u32,
    sale: bool,
    offer: &MarketOfferRow,
    amount: u16,
    expires_at: u64,
    state: u8,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO market_history (player_id, sale, itemtype, amount, price, expires_at, inserted, state, tier, world_id)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(player_id)
    .bind(sale)
    .bind(offer.item_type)
    .bind(amount)
    .bind(offer.price)
    .bind(expires_at)
    .bind(now_seconds())
    .bind(state)
    .bind(offer.tier)
    .bind(world_id())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Create a market offer with tier and anonymous fields.
pub async fn create_market_offer_full(
    pool: &MySqlPool,
    player_id: u32,
    sale: bool,
    item_type: u16,
    amount: u16,
    price: u64,
    tier: u8,
    anonymous: bool,
) -> Result<()> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    sqlx::query(
        "INSERT INTO market_offers (player_id, sale, itemtype, amount, price, created, anonymous, tier, world_id)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(player_id as i32)
    .bind(if sale { 1i32 } else { 0 })
    .bind(item_type as i32)
    .bind(amount as i32)
    .bind(price as i64)
    .bind(now as i64)
    .bind(if anonymous { 1i32 } else { 0 })
    .bind(tier as i32)
    .bind(world_id())
    .execute(pool)
    .await?;
    Ok(())
}

/// Oldest first.
pub async fn load_forge_history(
    pool: &MySqlPool,
    player_id: u32,
) -> Result<Vec<crate::creatures::player::forge::ForgeRecord>> {
    use crate::enums::item::ForgeAction;
    let rows = sqlx::query(
        "SELECT action_type, description, done_at, is_success FROM forge_history WHERE player_id = ? ORDER BY id",
    )
    .bind(player_id)
    .fetch_all(pool)
    .await?;
    let record = |row: &sqlx::mysql::MySqlRow| -> Result<_> {
        Ok(crate::creatures::player::forge::ForgeRecord {
            action: match row.try_get::<i32, _>("action_type")? {
                0 => ForgeAction::Fusion,
                1 => ForgeAction::Transfer,
                _ => ForgeAction::DustToSlivers,
            },
            description: row.try_get("description")?,
            created_at: row.try_get::<i64, _>("done_at")?.max(0) as u64,
            success: row.try_get::<i8, _>("is_success")? != 0,
            bonus: 0,
        })
    };
    rows.iter().map(record).collect()
}

pub async fn insert_forge_history(
    pool: &MySqlPool,
    player_id: u32,
    record: &crate::creatures::player::forge::ForgeRecord,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO forge_history (player_id, action_type, description, done_at, is_success) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(player_id)
    .bind(record.action as u8)
    .bind(&record.description)
    .bind(record.created_at)
    .bind(record.success)
    .execute(pool)
    .await?;
    Ok(())
}

/// Id of a character of this world, for the bank.
pub async fn find_bank_account(pool: &MySqlPool, name: &str) -> Result<Option<u32>> {
    let row = sqlx::query("SELECT id FROM players WHERE name = ? AND world_id = ? AND deletion = 0")
        .bind(name)
        .bind(world_id())
        .fetch_optional(pool)
        .await?;
    Ok(row.map(|row| col_u32(&row, "id")))
}

/// Balance, name and town of a character.
pub async fn load_bank_account(pool: &MySqlPool, player_id: u32) -> Result<Option<(u64, String, u32)>> {
    let row = sqlx::query("SELECT balance, name, town_id FROM players WHERE id = ?")
        .bind(player_id)
        .fetch_optional(pool)
        .await?;
    row.map(|row| Ok((col_u64(&row, "balance"), row.try_get("name")?, col_u32(&row, "town_id")))).transpose()
}

pub async fn set_bank_balance(pool: &MySqlPool, player_id: u32, balance: u64) -> Result<()> {
    sqlx::query("UPDATE players SET balance = ? WHERE id = ?")
        .bind(balance)
        .bind(player_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Increase bank balance for an offline player.
pub async fn increase_bank_balance(pool: &MySqlPool, player_id: u32, amount: u64) -> Result<()> {
    sqlx::query("UPDATE players SET balance = balance + ? WHERE id = ?")
        .bind(amount as i64)
        .bind(player_id as i32)
        .execute(pool)
        .await?;
    Ok(())
}

/// Get player name by GUID.
pub async fn get_player_name(pool: &MySqlPool, player_id: u32) -> Result<Option<String>> {
    let row = sqlx::query("SELECT name FROM players WHERE id = ?")
        .bind(player_id as i32)
        .fetch_optional(pool)
        .await?;
    Ok(row.map(|r| r.get::<String, _>("name")))
}

pub async fn save_player_stash(
    tx: &mut sqlx::MySqlConnection,
    player_id: i32,
    stash_items: &[(u16, u32)],
) -> Result<()> {
    sqlx::query("DELETE FROM player_stash WHERE player_id = ?")
        .bind(player_id)
        .execute(&mut *tx)
        .await?;
    for part in stash_items.chunks(ROWS_PER_INSERT) {
        let mut insert = sqlx::QueryBuilder::new("INSERT INTO player_stash (player_id, item_id, item_count) ");
        insert.push_values(part, |mut row, &(item_id, count)| {
            row.push_bind(player_id).push_bind(i32::from(item_id)).push_bind(count as i32);
        });
        insert.build().execute(&mut *tx).await?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Global KV Store (table: kv_store)
// ---------------------------------------------------------------------------

/// Load global KV store entries.
pub async fn load_global_kv(pool: &MySqlPool) -> Result<Vec<(String, u64, Vec<u8>)>> {
    let rows = sqlx::query("SELECT `key_name`, `timestamp`, `value` FROM kv_store")
        .fetch_all(pool)
        .await;
    match rows {
        Ok(rows) => Ok(rows
            .into_iter()
            .map(|r| {
                (
                    r.get::<String, _>("key_name"),
                    r.get::<i64, _>("timestamp").max(0) as u64,
                    r.get::<Vec<u8>, _>("value"),
                )
            })
            .collect()),
        Err(_) => Ok(Vec::new()), // Table may not exist
    }
}

/// Write global KV entries: key, time and value.
pub async fn save_global_kv(pool: &MySqlPool, entries: &[(&str, u64, &[u8])]) -> Result<()> {
    if entries.is_empty() {
        return Ok(());
    }
    let mut query = sqlx::QueryBuilder::new("INSERT INTO kv_store (`key_name`, `timestamp`, `value`) ");
    query.push_values(entries, |mut row, (key, time, value)| {
        row.push_bind(*key).push_bind(*time as i64).push_bind(*value);
    });
    query.push(" ON DUPLICATE KEY UPDATE `timestamp` = VALUES(`timestamp`), `value` = VALUES(`value`)");
    query.build().execute(pool).await?;
    Ok(())
}

/// Delete global KV entries.
pub async fn delete_global_kv(pool: &MySqlPool, keys: &[&str]) -> Result<()> {
    if keys.is_empty() {
        return Ok(());
    }
    let mut query = sqlx::QueryBuilder::new("DELETE FROM kv_store WHERE `key_name` IN (");
    let mut list = query.separated(", ");
    for key in keys {
        list.push_bind(*key);
    }
    query.push(")").build().execute(pool).await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Global Storage (table: global_storage)
// ---------------------------------------------------------------------------

/// Load global storage values.
pub async fn load_global_storage(pool: &MySqlPool) -> Result<Vec<(i32, i32)>> {
    let rows = sqlx::query("SELECT `key`, `value` FROM global_storage")
        .fetch_all(pool)
        .await;
    match rows {
        Ok(rows) => Ok(rows
            .into_iter()
            .map(|r| (r.get::<i32, _>("key"), r.get::<i32, _>("value")))
            .collect()),
        Err(_) => Ok(Vec::new()),
    }
}

// ---------------------------------------------------------------------------
// Player Prey (table: player_prey)
// ---------------------------------------------------------------------------

/// Load player prey slots.
pub async fn load_player_prey(pool: &MySqlPool, player_id: i32) -> Result<Vec<PlayerPreyRow>> {
    let rows = sqlx::query(
        "SELECT slot, state, raceid, `option`, bonus_type,
                bonus_rarity, bonus_percentage, bonus_time, free_reroll, monster_list
         FROM player_prey
         WHERE player_id = ?
         ORDER BY slot ASC",
    )
    .bind(player_id)
    .fetch_all(pool)
    .await;

    match rows {
        Ok(rows) => Ok(rows
            .into_iter()
            .map(|r| PlayerPreyRow {
                player_id,
                slot: r.get::<i32, _>("slot").max(0) as u8,
                state: r.get::<i32, _>("state").max(0) as u8,
                raceid: r.get("raceid"),
                option: r.get::<i32, _>("option").max(0) as u8,
                bonus_type: r.get::<i32, _>("bonus_type").max(0) as u8,
                bonus_rarity: r.get::<i32, _>("bonus_rarity").max(0) as u8,
                bonus_percentage: r.get("bonus_percentage"),
                bonus_time: r.get("bonus_time"),
                free_reroll: r.get("free_reroll"),
                monster_list: r.get("monster_list"),
            })
            .collect()),
        Err(_) => Ok(Vec::new()),
    }
}

// ---------------------------------------------------------------------------
// Account VIP List (table: account_viplist)
// ---------------------------------------------------------------------------

/// VIP list and groups of an account.
pub async fn load_vip(pool: &MySqlPool, account_id: u32) -> Result<VipList> {
    let mut vip = VipList::default();
    let entries = "SELECT v.player_id, p.name, v.description, v.icon, v.notify FROM account_viplist v \
                   JOIN players p ON v.player_id = p.id WHERE v.account_id = ? AND v.world_id = ?";
    for row in sqlx::query(entries).bind(account_id).bind(world_id()).fetch_all(pool).await? {
        let entry = VipEntry {
            name: row.try_get("name")?,
            description: row.try_get("description")?,
            icon: row.try_get::<u8, _>("icon")?.into(),
            notify: row.try_get::<i8, _>("notify")? != 0,
        };
        vip.entries.insert(col_u32(&row, "player_id"), entry);
    }
    let groups = "SELECT id, name, customizable FROM account_vipgroups WHERE account_id = ? ORDER BY id";
    let mut members = std::collections::HashMap::<u32, BTreeSet<u32>>::new();
    let rows = sqlx::query("SELECT player_id, vipgroup_id FROM account_vipgrouplist WHERE account_id = ?");
    for row in rows.bind(account_id).fetch_all(pool).await? {
        members.entry(col_u32(&row, "vipgroup_id")).or_default().insert(col_u32(&row, "player_id"));
    }
    for row in sqlx::query(groups).bind(account_id).fetch_all(pool).await? {
        let name: String = row.try_get("name")?;
        if let Some(group) = vip.add_group(&name, row.try_get::<i8, _>("customizable")? != 0) {
            group.members = members.remove(&col_u32(&row, "id")).unwrap_or_default();
        }
    }
    Ok(vip)
}

/// Id, name as written in the database and group of a player.
pub async fn find_player_for_vip(pool: &MySqlPool, name: &str) -> Result<Option<(u32, String, u8)>> {
    let row = sqlx::query("SELECT id, name, group_id FROM players WHERE name = ? AND world_id = ?")
        .bind(name)
        .bind(world_id())
        .fetch_optional(pool)
        .await?;
    row.map(|row| Ok((col_u32(&row, "id"), row.try_get("name")?, col_u32(&row, "group_id") as u8))).transpose()
}

/// What the player wrote about an entry, and the groups it is in now.
pub async fn edit_vip(pool: &MySqlPool, account_id: u32, edit: &VipEdit, groups: &[String]) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        "UPDATE account_viplist SET description = ?, icon = ?, notify = ? \
         WHERE account_id = ? AND player_id = ? AND world_id = ?",
    )
    .bind(&edit.description)
    .bind(edit.icon)
    .bind(edit.notify)
    .bind(account_id)
    .bind(edit.guid)
    .bind(world_id())
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM account_vipgrouplist WHERE account_id = ? AND player_id = ?")
        .bind(account_id)
        .bind(edit.guid)
        .execute(&mut *tx)
        .await?;
    for group in groups {
        sqlx::query(
            "INSERT IGNORE INTO account_vipgrouplist (account_id, player_id, vipgroup_id) \
             SELECT account_id, ?, id FROM account_vipgroups WHERE account_id = ? AND name = ?",
        )
        .bind(edit.guid)
        .bind(account_id)
        .bind(group)
        .execute(&mut *tx)
        .await?;
    }
    Ok(tx.commit().await?)
}

pub async fn add_vip_group(pool: &MySqlPool, account_id: u32, name: &str) -> Result<()> {
    sqlx::query("INSERT INTO account_vipgroups (account_id, name, customizable) VALUES (?, ?, 1)")
        .bind(account_id)
        .bind(name)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn rename_vip_group(pool: &MySqlPool, account_id: u32, old: &str, new: &str) -> Result<()> {
    sqlx::query("UPDATE account_vipgroups SET name = ?, customizable = 1 WHERE account_id = ? AND name = ?")
        .bind(new)
        .bind(account_id)
        .bind(old)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn remove_vip_group(pool: &MySqlPool, account_id: u32, name: &str) -> Result<()> {
    sqlx::query("DELETE FROM account_vipgroups WHERE account_id = ? AND name = ?")
        .bind(account_id)
        .bind(name)
        .execute(pool)
        .await?;
    Ok(())
}

/// Add player to VIP list.
pub async fn add_vip(pool: &MySqlPool, account_id: i32, player_id: i32) -> Result<()> {
    sqlx::query("INSERT IGNORE INTO account_viplist (account_id, player_id, world_id, description, icon, notify) VALUES (?, ?, ?, '', 0, 0)")
        .bind(account_id)
        .bind(player_id)
        .bind(world_id())
        .execute(pool)
        .await?;
    Ok(())
}

/// Remove player from VIP list.
pub async fn remove_vip(pool: &MySqlPool, account_id: i32, player_id: i32) -> Result<()> {
    sqlx::query("DELETE FROM account_viplist WHERE account_id = ? AND player_id = ? AND world_id = ?")
        .bind(account_id)
        .bind(player_id)
        .bind(world_id())
        .execute(pool)
        .await?;
    Ok(())
}

/// The most players there have been in this world.
pub async fn load_players_record(pool: &MySqlPool) -> Result<u32> {
    let value: Option<String> = sqlx::query_scalar(
        "SELECT `value` FROM `server_config` WHERE `config` = 'players_record' AND `world_id` = ?",
    )
    .bind(world_id())
    .fetch_optional(pool)
    .await?;
    Ok(value.and_then(|value| value.parse().ok()).unwrap_or(0))
}

pub async fn save_players_record(pool: &MySqlPool, record: u32) -> Result<()> {
    sqlx::query("REPLACE INTO `server_config` (`world_id`, `config`, `value`) VALUES (?, 'players_record', ?)")
        .bind(world_id())
        .bind(record.to_string())
        .execute(pool)
        .await?;
    Ok(())
}
