//! Tabela `worlds`: o mundo que este processo atende (`worldId` do `config.lua`).
//!
//! No Crystal a tabela manda e o `config.lua` so cria o primeiro mundo. Aqui o `config.lua`
//! continua mandando em nome, tipo, IP e portas, e a tabela serve as chaves estrangeiras e quem
//! le o banco por fora (site, login). A linha que o `schema.sql` cria recebe os valores do
//! `config.lua`; uma linha editada por alguem nunca e alterada.

use crate::config::ServerConfig;
use anyhow::{bail, Result};
use sqlx::{MySqlPool, Row};
use tracing::{info, warn};

const LOCATIONS: [&str; 4] = ["Europe", "North America", "South America", "Oceania"];

/// Linha de `worlds` montada a partir do `config.lua`.
#[derive(Debug, PartialEq, Eq)]
struct WorldRow {
    name: String,
    world_type: &'static str,
    motd: String,
    location: &'static str,
    ip: String,
    port: u16,
    port_status: u16,
}

impl WorldRow {
    fn from_config(config: &ServerConfig) -> Self {
        let location = config.get_string("worldLocation").unwrap_or_default();
        let ip = if config.ip.len() <= 15 {
            config.ip.clone()
        } else {
            warn!("ip '{}' does not fit in the worlds table, storing 127.0.0.1", config.ip);
            "127.0.0.1".into()
        };
        Self {
            name: config.server_name.chars().take(80).collect(),
            world_type: world_type_key(&config.world_type),
            motd: config.motd.chars().take(255).collect(),
            location: LOCATIONS
                .into_iter()
                .find(|known| known.eq_ignore_ascii_case(location))
                .unwrap_or("South America"),
            ip,
            port: config.game_port,
            port_status: config.status_port,
        }
    }
}

/// Mesmos nomes aceitos por `Worlds::getWorldTypeIdByKey`, no valor que a coluna `type` guarda.
fn world_type_key(world_type: &str) -> &'static str {
    match world_type.to_lowercase().as_str() {
        "no-pvp" | "non-pvp" | "nopvp" | "optional" | "1" => "no-pvp",
        "pvp-enforced" | "pvpenforced" | "hardcore" | "2" => "pvp-enforced",
        "retro-pvp" | "retropvp" => "retro-pvp",
        "retro-pvp-enforced" | "retrohardcore" | "retro-hardcore" => "retro-hardcore",
        _ => "pvp",
    }
}

/// Garante que o mundo do `config.lua` existe. Um `worldId` desconhecido e erro: com ele, nenhum
/// personagem do banco apareceria.
pub async fn ensure_current_world(pool: &MySqlPool, config: &ServerConfig) -> Result<()> {
    let id = crate::config::world_id();
    let world = WorldRow::from_config(config);

    let current = sqlx::query("SELECT name, CAST(type AS CHAR) AS type, ip, port FROM worlds WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await?;
    let Some(current) = current else {
        let total: i64 = sqlx::query("SELECT COUNT(*) FROM worlds").fetch_one(pool).await?.get(0);
        if total > 0 {
            bail!("worldId = {id} no config.lua, mas a tabela worlds nao tem esse mundo");
        }
        sqlx::query(
            "INSERT INTO worlds (id, name, type, motd, location, ip, port, port_status, creation)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, UNIX_TIMESTAMP())",
        )
        .bind(id)
        .bind(&world.name)
        .bind(world.world_type)
        .bind(&world.motd)
        .bind(world.location)
        .bind(&world.ip)
        .bind(world.port)
        .bind(world.port_status)
        .execute(pool)
        .await?;
        info!("World {id} created: {}", world.name);
        return Ok(());
    };

    // A linha de fabrica do schema.sql e da migracao 64.
    let updated = sqlx::query(
        "UPDATE worlds SET name = ?, type = ?, motd = ?, location = ?, ip = ?, port = ?, port_status = ?,
                creation = IF(creation = 0, UNIX_TIMESTAMP(), creation)
         WHERE id = ? AND name = 'Crystal' AND type = 'pvp' AND location = 'South America'
           AND ip = '127.0.0.1' AND port = 7172 AND port_status = 7173",
    )
    .bind(&world.name)
    .bind(world.world_type)
    .bind(&world.motd)
    .bind(world.location)
    .bind(&world.ip)
    .bind(world.port)
    .bind(world.port_status)
    .bind(id)
    .execute(pool)
    .await?
    .rows_affected();

    if updated == 0 {
        let name: String = current.get("name");
        let world_type: String = current.get("type");
        if name != world.name || world_type != world.world_type {
            warn!(
                "World {id} is '{name}' ({world_type}) in the worlds table and '{}' ({}) in config.lua; \
                 the server uses config.lua",
                world.name, world.world_type
            );
        }
    }
    info!("World {id}: {} ({}, {})", world.name, world.world_type, world.location);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_types_become_column_values() {
        for (key, expected) in [
            ("pvp", "pvp"),
            ("Open", "pvp"),
            ("no-pvp", "no-pvp"),
            ("optional", "no-pvp"),
            ("pvp-enforced", "pvp-enforced"),
            ("retropvp", "retro-pvp"),
            ("retro-hardcore", "retro-hardcore"),
            ("???", "pvp"),
        ] {
            assert_eq!(world_type_key(key), expected, "{key}");
        }
    }

    #[test]
    fn long_values_fit_in_the_columns() {
        let mut config = ServerConfig::default();
        config.server_name = "n".repeat(200);
        config.motd = "é".repeat(300);
        config.ip = "servidor.exemplo.com.br".into();
        let world = WorldRow::from_config(&config);
        assert_eq!(world.name.len(), 80);
        assert_eq!(world.motd.chars().count(), 255);
        assert_eq!(world.ip, "127.0.0.1");
        assert_eq!(world.location, "South America");
    }
}
