//! Testes com banco de verdade: migracoes e consultas que dependem do schema.
//!
//! So rodam com `OTR_TEST_DATABASES`, uma lista de servidores separados por espaco
//! (`mysql://root:senha@127.0.0.1:3306`). Cada teste cria e apaga os proprios bancos
//! (`otr_test_*`, ou o prefixo de `OTR_TEST_PREFIX`), e nao toca em nenhum outro.

use crate::database::highscores::{HighscoreQuery, Place};
use crate::game::highscores::CATEGORIES;
use crate::game::coins::Coins;
use super::appearance::PlayerAppearance;
use super::socials::{self, Change};
use super::{guilds, migrations, queries, worlds};
use crate::config::ServerConfig;
use sqlx::mysql::{MySqlConnectOptions, MySqlPoolOptions};
use sqlx::{Connection, Executor, MySqlConnection, MySqlPool, Row};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::str::FromStr;

const SCHEMA: &str = include_str!("../../../schema.sql");
const CANARY_56: &str = include_str!("fixtures/canary_56.sql");
const CRYSTAL_46: &str = include_str!("fixtures/crystal_46.sql");
const CRYSTAL_63: &str = include_str!("fixtures/crystal_63.sql");

fn migrations_dir() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/data/migrations"))
}

/// Roda `test` em cada servidor de `OTR_TEST_DATABASES`.
fn on_each_server<F, Fut>(test: F)
where
    F: Fn(MySqlConnectOptions) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let Ok(servers) = std::env::var("OTR_TEST_DATABASES") else {
        eprintln!("OTR_TEST_DATABASES vazio: teste com banco pulado");
        return;
    };
    let runtime = tokio::runtime::Runtime::new().unwrap();
    for server in servers.split_whitespace() {
        eprintln!("--- {}", server.rsplit('@').next().unwrap_or_default());
        runtime.block_on(test(MySqlConnectOptions::from_str(server).unwrap()));
    }
}

/// Separa um dump em comandos, respeitando `DELIMITER`.
fn split_sql(dump: &str) -> Vec<String> {
    let mut delimiter = ";".to_string();
    let mut statements = Vec::new();
    let mut current = String::new();
    for line in dump.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("--") {
            continue;
        }
        if let Some(new_delimiter) = trimmed.strip_prefix("DELIMITER ") {
            delimiter = new_delimiter.trim().to_string();
            continue;
        }
        current.push_str(line);
        current.push('\n');
        if let Some(statement) = current.trim_end().strip_suffix(&delimiter) {
            if !statement.trim().is_empty() {
                statements.push(statement.to_string());
            }
            current.clear();
        }
    }
    assert!(current.trim().is_empty(), "comando sem fim: {current}");
    statements
}

struct TestDatabase {
    pool: MySqlPool,
    server: MySqlConnectOptions,
    name: String,
}

impl TestDatabase {
    async fn create(server: &MySqlConnectOptions, name: &str, dump: &str) -> Self {
        let prefix = std::env::var("OTR_TEST_PREFIX").unwrap_or_else(|_| "otr_test".into());
        let name = format!("{prefix}_{name}");
        let mut admin = MySqlConnection::connect_with(server).await.unwrap();
        for sql in [
            format!("DROP DATABASE IF EXISTS `{name}`"),
            format!("CREATE DATABASE `{name}`"),
        ] {
            admin.execute(sql.as_str()).await.unwrap();
        }
        let pool = MySqlPoolOptions::new()
            .max_connections(4)
            .connect_with(server.clone().database(&name))
            .await
            .unwrap();
        let database = Self { pool, server: server.clone(), name };
        database.run(dump).await;
        database
    }

    async fn run(&self, dump: &str) {
        for sql in split_sql(dump) {
            if let Err(e) = self.pool.execute(sql.as_str()).await {
                panic!("{e}\n{sql}");
            }
        }
    }

    async fn migrate(&self) {
        assert_eq!(migrations::run(&self.pool, migrations_dir()).await.unwrap(), latest_version());
    }

    /// Linhas como texto, uma coluna por `|`.
    async fn rows(&self, columns: &str, from: &str) -> Vec<String> {
        let sql = format!("SELECT CONCAT_WS('|', {columns}) FROM {from}");
        let rows = sqlx::query(&sql).fetch_all(&self.pool).await.unwrap_or_else(|e| panic!("{e}\n{sql}"));
        rows.iter()
            .map(|row| {
                row.try_get::<String, _>(0)
                    .unwrap_or_else(|_| String::from_utf8_lossy(&row.get::<Vec<u8>, _>(0)).into_owned())
            })
            .collect()
    }

    /// Colunas, indices, chaves estrangeiras e triggers. Os nomes de indices e chaves ficam de
    /// fora: nao mudam o comportamento, e as migracoes do proprio Crystal geram outros.
    async fn structure(&self) -> BTreeSet<String> {
        let mut all = BTreeSet::new();
        for (kind, columns, from) in [
            (
                "coluna",
                "TABLE_NAME, COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, COALESCE(COLUMN_DEFAULT, '-'), EXTRA",
                "information_schema.COLUMNS WHERE TABLE_SCHEMA = DATABASE()",
            ),
            (
                "indice",
                "TABLE_NAME, GROUP_CONCAT(COLUMN_NAME ORDER BY SEQ_IN_INDEX), NON_UNIQUE",
                "information_schema.STATISTICS WHERE TABLE_SCHEMA = DATABASE() GROUP BY TABLE_NAME, INDEX_NAME, NON_UNIQUE",
            ),
            (
                "chave",
                "k.TABLE_NAME, k.COLUMN_NAME, k.REFERENCED_TABLE_NAME, k.REFERENCED_COLUMN_NAME, r.DELETE_RULE",
                "information_schema.KEY_COLUMN_USAGE k JOIN information_schema.REFERENTIAL_CONSTRAINTS r
                 ON r.CONSTRAINT_SCHEMA = k.CONSTRAINT_SCHEMA AND r.TABLE_NAME = k.TABLE_NAME AND r.CONSTRAINT_NAME = k.CONSTRAINT_NAME
                 WHERE k.TABLE_SCHEMA = DATABASE()",
            ),
            (
                "trigger",
                "TRIGGER_NAME, EVENT_OBJECT_TABLE, ACTION_TIMING, EVENT_MANIPULATION, ACTION_STATEMENT",
                "information_schema.TRIGGERS WHERE TRIGGER_SCHEMA = DATABASE()",
            ),
        ] {
            for row in self.rows(columns, from).await {
                let row = row.split_whitespace().collect::<Vec<_>>().join(" ");
                all.insert(format!("{kind} {row}"));
            }
        }
        all
    }

    async fn drop(self) {
        self.pool.close().await;
        let mut admin = MySqlConnection::connect_with(&self.server).await.unwrap();
        admin.execute(format!("DROP DATABASE `{}`", self.name).as_str()).await.unwrap();
    }
}

fn latest_version() -> i32 {
    let start = SCHEMA.find("'db_version', '").unwrap() + "'db_version', '".len();
    SCHEMA[start..].split('\'').next().unwrap().parse().unwrap()
}

/// O que sobra de cada lado: `-` so no schema.sql, `+` so no banco migrado.
fn differences(schema: &BTreeSet<String>, migrated: &BTreeSet<String>) -> Vec<String> {
    let missing = schema.difference(migrated).map(|line| format!("- {line}"));
    let extra = migrated.difference(schema).map(|line| format!("+ {line}"));
    missing.chain(extra).collect()
}

/// Servidor em uso: contas com grupos repetidos (como a migracao 45 criava), outfits e montarias
/// nas storages, casa ocupada, mercado, forja em milissegundos e charms.
const CANARY_DATA: &str = "
INSERT INTO accounts (id, name, email, password, type) VALUES (10, 'ana', 'ana@exemplo', 'x', 1), (11, 'bia', 'bia@exemplo', 'y', 5);
DELETE FROM account_vipgroups WHERE account_id IN (10, 11);
INSERT INTO account_vipgroups (id, account_id, name, customizable) VALUES (1, 10, 'Friends', 0), (2, 10, 'Enemies', 0), (1, 11, 'Friends', 0), (2, 11, 'Enemies', 0);
INSERT INTO players (id, name, account_id, vocation, conditions) VALUES (100, 'Ana', 10, 5, ''), (101, 'Bia', 11, 1, '');
INSERT INTO account_viplist (account_id, player_id) VALUES (10, 101), (11, 100);
INSERT INTO account_vipgrouplist (account_id, player_id, vipgroup_id) VALUES (10, 101, 2), (11, 100, 1);
INSERT INTO player_storage (player_id, `key`, value) VALUES
 (100, 10001000, (128 << 16) | 3), (100, 10001001, (136 << 16) | 1), (100, 10001002, (136 << 16) | 2),
 (100, 10002001, 1 | (1 << 1) | (1 << 30)), (100, 10002002, 1 | (1 << 5)), (100, 10002010, 1 << 30), (100, 10002011, 37),
 (100, 30008, 7), (101, 10002001, -1), (101, 10001000, -1), (101, 48057, 1), (101, 48058, 1700000000);
INSERT INTO houses (id, owner, name, highest_bid, internal_bid) VALUES (5, 100, 'Casa', 1000, -1), (6, 101, 'Outra', 0, 0);
INSERT INTO house_lists (house_id, listid, list) VALUES (5, 256, 'Bia');
INSERT INTO tile_store (house_id, data) VALUES (5, x'0102');
INSERT INTO guilds (id, name, ownerid, creationdata, balance) VALUES (3, 'Guilda', 100, 0, 9000000000);
INSERT INTO market_offers (id, player_id, sale, itemtype, amount, created, price, tier) VALUES (8, 100, 1, 3031, 40000, 1700000000, 5000000000, 2);
INSERT INTO market_history (player_id, sale, itemtype, amount, price, expires_at, inserted, state) VALUES (100, 1, 3031, 1, 7, 1700000000, 1700000000, 255);
INSERT INTO forge_history (player_id, description, done_at) VALUES (100, 'a', 1700000000123), (100, 'b', 1700000000124);
INSERT INTO player_charms (player_id, charm_points, minor_charm_echoes, max_minor_charm_echoes, `tracker list`) VALUES (100, 32000, 55, 70, x'AA');
INSERT INTO player_deaths (player_id, time, level, killed_by, mostdamage_by, participants) VALUES (100, 1, 8, 'rato', 'rato', 'Name: rato');
";

async fn check_canary_data(db: &TestDatabase) {
    let rows = |columns, from| db.rows(columns, from);
    assert_eq!(
        rows("player_id, outfit_id, addons", "player_outfits ORDER BY 1").await,
        ["100|128|3", "100|136|3"]
    );
    assert_eq!(
        rows("player_id, mount_id", "player_mounts ORDER BY player_id, mount_id").await,
        ["100|1", "100|2", "100|31", "100|32", "100|37", "100|310"]
    );
    assert_eq!(rows("currentmount, world_id", "players WHERE id = 100").await, ["37|1"]);
    // Sobram as outras storages; a data da 48058 e o que a migracao 70 apaga.
    assert_eq!(
        rows("player_id, `key`, value", "player_storage ORDER BY player_id, `key`").await,
        ["100|30008|7", "101|48057|1"]
    );
    // Cada conta manteve os proprios grupos, agora com ids que nao se repetem.
    assert_eq!(
        rows(
            "l.account_id, l.player_id, g.account_id, g.name",
            "account_vipgrouplist l JOIN account_vipgroups g ON g.id = l.vipgroup_id ORDER BY l.account_id",
        )
        .await,
        ["10|101|10|Enemies", "11|100|11|Friends"]
    );
    assert_eq!(rows("COUNT(*), COUNT(DISTINCT id)", "account_vipgroups").await, ["7|7"]);
    // Conta tipo 5 e gerente de comunidade a partir da 54 do Canary: nao vira god.
    assert_eq!(rows("type", "accounts ORDER BY id").await, ["6", "1", "5"]);
    assert_eq!(
        rows("id, owner, highest_bid, internal_bid, world_id", "houses ORDER BY id").await,
        ["5|100|1000|0|1", "6|101|0|0|1"]
    );
    assert_eq!(rows("house_id, list, world_id", "house_lists").await, ["5|Bia|1"]);
    assert_eq!(rows("house_id, HEX(data), world_id", "tile_store").await, ["5|0102|1"]);
    assert_eq!(rows("done_at", "forge_history ORDER BY id").await, ["1700000000", "1700000000"]);
    assert_eq!(
        rows("charm_points, minor_charm_echoes, max_minor_charm_echoes, HEX(tracker_list)", "player_charms").await,
        ["32000|55|70|AA"]
    );
    assert_eq!(rows("participants", "player_deaths").await, ["Name: rato"]);
    assert_eq!(rows("COUNT(*)", "players").await, ["9"]);
}

#[test]
fn canary_database_becomes_the_crystal_schema() {
    on_each_server(|server| async move {
        let fresh = TestDatabase::create(&server, "canary_fresh", SCHEMA).await;
        let db = TestDatabase::create(&server, "canary", CANARY_56).await;
        db.run(CANARY_DATA).await;
        // Datapacks globais antigos ja tinham a coluna, com 0: ninguem pode sumir por isso.
        db.run(
            "ALTER TABLE players ADD world_id int(11) NOT NULL DEFAULT 0;
             ALTER TABLE guilds ADD world_id int(11) NOT NULL DEFAULT 0;",
        )
        .await;

        db.migrate().await;
        check_canary_data(&db).await;
        assert_eq!(db.rows("name, world_id", "guilds").await, ["Guilda|1"]);
        let schema = fresh.structure().await;
        assert_eq!(
            differences(&schema, &db.structure().await),
            // Os textos antigos ficam; ver canary.lua.
            [format!("+ coluna player_deaths|participants|text|YES|{}|", null_default(&schema))]
        );

        // Parar no meio e recomecar da 48 nao pode mudar nada.
        let before = db.structure().await;
        db.run("UPDATE server_config SET value = '47' WHERE config = 'db_version';").await;
        db.migrate().await;
        check_canary_data(&db).await;
        assert_eq!(differences(&before, &db.structure().await), Vec::<String>::new());

        db.drop().await;
        fresh.drop().await;
    });
}

/// MariaDB descreve "sem valor padrao" em coluna anulavel como `NULL`; o MySQL, como nulo mesmo.
fn null_default(schema: &BTreeSet<String>) -> &'static str {
    if schema.iter().any(|line| line.starts_with("coluna player_charms|charms|blob|YES|NULL|")) {
        "NULL"
    } else {
        "-"
    }
}

#[test]
fn older_crystal_databases_reach_the_schema() {
    on_each_server(|server| async move {
        let fresh = TestDatabase::create(&server, "crystal_fresh", SCHEMA).await;
        let schema = fresh.structure().await;
        for (name, dump) in [("crystal_46", CRYSTAL_46), ("crystal_63", CRYSTAL_63)] {
            let db = TestDatabase::create(&server, name, dump).await;
            db.migrate().await;
            assert_eq!(differences(&schema, &db.structure().await), Vec::<String>::new(), "{name}");
            db.drop().await;
        }
        fresh.drop().await;
    });
}

#[test]
fn socials_follow_two_accounts() {
    on_each_server(|server| async move {
        let db = TestDatabase::create(&server, "socials", SCHEMA).await;
        db.run(
            "INSERT INTO accounts (id, name, email, password, type) VALUES (10, 'ana', 'ana@exemplo', 'x', 1), (11, 'bia', 'bia@exemplo', 'y', 1);
             INSERT INTO players (id, name, account_id, level, vocation, conditions) VALUES
               (100, 'Ana', 10, 8, 5, ''), (101, 'Bia', 11, 20, 1, ''), (102, 'Bia Maior', 11, 300, 9, '');",
        )
        .await;
        let change = |change, account, other| socials::change(&db.pool, change, account, other, 500);
        let entries = |account| socials::entries(&db.pool, account);

        assert!(!change(Change::Invite { character: 100 }, 10, 77).await.unwrap(), "no such account");
        assert!(!change(Change::Invite { character: 100 }, 10, 10).await.unwrap(), "itself");
        assert!(change(Change::Invite { character: 101 }, 11, 10).await.unwrap());
        assert!(!change(Change::Invite { character: 100 }, 10, 11).await.unwrap(), "already invited");
        for (account, main) in [(10, "Bia Maior"), (11, "Ana")] {
            let [entry] = entries(account).await.unwrap().try_into().unwrap();
            assert_eq!(entry.character.name, main);
            assert_eq!(entry.inviter_name, "Bia");
            assert_eq!((entry.relation.inviter, entry.relation.invite_date), (11, 500));
        }

        assert!(change(Change::Accept { group: 3 }, 10, 11).await.unwrap());
        let relation = socials::relation(&db.pool, 11, 10).await.unwrap();
        assert!(relation.friends());
        assert_eq!((relation.side(10).group, relation.side(11).group), (3, 2));

        // The block is seen only by who made it.
        assert!(change(Change::Block, 10, 11).await.unwrap());
        assert_eq!(entries(10).await.unwrap().len(), 1);
        assert!(entries(11).await.unwrap().is_empty());
        assert!(change(Change::Unblock, 10, 11).await.unwrap());
        assert_eq!(db.rows("COUNT(*)", "account_socials").await, ["0"]);

        let found = socials::find_character(&db.pool, "bia").await.unwrap().unwrap();
        assert_eq!((found.id, found.account, found.level), (101, 11, 20));
        assert!(!found.world.is_empty());
        let characters = socials::account_characters(&db.pool, 11, 32).await.unwrap();
        assert_eq!(characters.iter().map(|c| c.id).collect::<Vec<_>>(), [102, 101]);
        db.drop().await;
    });
}

#[test]
fn unusable_databases_are_refused_untouched() {
    on_each_server(|server| async move {
        let empty = TestDatabase::create(&server, "empty", "").await;
        let error = migrations::run(&empty.pool, migrations_dir()).await.unwrap_err();
        assert!(error.to_string().contains("schema.sql"), "{error}");
        empty.drop().await;

        let db = TestDatabase::create(&server, "refused", CANARY_56).await;
        let before = db.structure().await;
        for (version, expected) in [("99", "Canary"), ("abc", "db_version")] {
            db.run(&format!("UPDATE server_config SET value = '{version}' WHERE config = 'db_version';")).await;
            let error = migrations::run(&db.pool, migrations_dir()).await.unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
        }
        assert_eq!(differences(&before, &db.structure().await), Vec::<String>::new());
        db.drop().await;
    });
}

#[test]
fn a_failing_migration_stops_and_keeps_the_version() {
    on_each_server(|server| async move {
        let db = TestDatabase::create(&server, "failing", SCHEMA).await;
        let dir = std::env::temp_dir().join(format!("otr_migrations_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("lib.lua"), "").unwrap();
        let write = |version: i32, sql: &str| {
            let file = dir.join(format!("{version}.lua"));
            std::fs::write(file, format!("function onUpdateDatabase() db.query([[{sql}]]) end")).unwrap();
        };
        let next = latest_version() + 1;
        write(next, "CREATE TABLE um (id int)");
        write(next + 1, "ALTER TABLE nao_existe ADD x int");
        write(next + 2, "CREATE TABLE tres (id int)");

        let error = format!("{:#}", migrations::run(&db.pool, &dir).await.unwrap_err());
        assert!(error.contains("nao_existe"), "{error}");
        let version = db.rows("value", "server_config WHERE config = 'db_version'").await;
        assert_eq!(version, [next.to_string()]);
        let tables = "information_schema.TABLES WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME IN ('um', 'tres')";
        assert_eq!(db.rows("TABLE_NAME", tables).await, ["um"]);

        std::fs::remove_dir_all(&dir).unwrap();
        db.drop().await;
    });
}

#[test]
fn two_servers_starting_together_migrate_once() {
    on_each_server(|server| async move {
        let db = TestDatabase::create(&server, "together", CANARY_56).await;
        let (first, second) = tokio::join!(
            migrations::run(&db.pool, migrations_dir()),
            migrations::run(&db.pool, migrations_dir()),
        );
        assert_eq!(first.unwrap(), latest_version());
        assert_eq!(second.unwrap(), latest_version());
        db.drop().await;
    });
}

#[test]
fn queries_work_on_the_migrated_database_and_see_only_their_world() {
    on_each_server(|server| async move {
        let db = TestDatabase::create(&server, "queries", CANARY_56).await;
        db.run(CANARY_DATA).await;
        db.migrate().await;
        // Um segundo mundo, com um personagem, uma oferta e uma casa de mesmo id.
        db.run(
            "INSERT INTO worlds (id, name, type, location, ip, port, port_status) VALUES (2, 'Outro', 'pvp', 'Europe', '127.0.0.1', 1, 2);
             INSERT INTO players (id, name, account_id, conditions, world_id) VALUES (200, 'Longe', 10, '', 2);
             INSERT INTO houses (id, owner, name, world_id) VALUES (5, 200, 'Casa', 2);
             INSERT INTO players_online (player_id, world_id) VALUES (200, 2);
             INSERT INTO market_offers (player_id, sale, itemtype, amount, created, price, tier, world_id) VALUES (200, 1, 3031, 1, 1700000000, 1, 2, 2);",
        )
        .await;
        let pool = &db.pool;

        assert!(queries::load_player(pool, "Longe").await.unwrap().is_none());
        assert_eq!(queries::find_player_id(pool, "Longe").await.unwrap(), None);
        assert_eq!(queries::find_player_id(pool, "Ana").await.unwrap(), Some(100));

        // Online
        queries::set_player_online(pool, 100, true).await.unwrap();
        queries::set_player_online(pool, 100, true).await.unwrap();
        assert_eq!(queries::count_online_players(pool).await.unwrap(), 1);
        queries::set_player_online(pool, 100, false).await.unwrap();
        assert_eq!(queries::count_online_players(pool).await.unwrap(), 0);

        // Mercado: valores acima de i32 e de i16
        let offers = queries::load_market_offers(pool, 3031, 2).await.unwrap();
        assert_eq!(offers.len(), 1);
        assert_eq!((offers[0].id, offers[0].amount, offers[0].price), (8, 40000, 5_000_000_000));
        assert_eq!((offers[0].sale, offers[0].tier, offers[0].player_name.as_str()), (true, 2, "Ana"));
        assert_eq!(queries::load_expired_market_offers(pool, 1_700_000_000).await.unwrap().len(), 1);
        assert_eq!(queries::load_market_offers_by_player(pool, 100).await.unwrap().len(), 1);
        let history = queries::load_market_history(pool, 100).await.unwrap();
        assert_eq!((history[0].price, history[0].state), (7, 3));
        queries::create_market_offer_full(pool, 100, false, 3035, 2, 10, 0, true).await.unwrap();
        assert_eq!(queries::get_player_offer_count(pool, 100).await.unwrap(), 2);
        db.run(
            "INSERT INTO market_history (player_id, sale, itemtype, amount, price, expires_at, inserted, state) VALUES
             (100, 0, 3043, 1, 7, 1, 1, 3), (100, 0, 3043, 1, 10, 1, 1, 3), (100, 0, 3043, 1, 999, 1, 1, 2);",
        )
        .await;
        let prices = queries::load_market_prices(pool).await.unwrap();
        assert_eq!((prices[&(3043, 0)], prices[&(3035, 0)], prices.len()), (8, 10, 2));
        let counts = queries::count_market_offers(pool, 100, 3031, 2, true).await.unwrap();
        assert_eq!((counts.own, counts.own_side, counts.item_side), (2, 1, 1));
        assert_eq!(queries::load_player_account(pool, 100).await.unwrap(), Some(10));
        let counter = queries::market_offer_counter(8);
        let timestamp = (1_700_000_000 + queries::market_offer_duration()) as u32;
        let found = queries::get_market_offer_by_counter(pool, timestamp, counter).await.unwrap();
        let offer = found.unwrap();
        assert_eq!(offer.id, 8);

        // Aceitar tira da oferta, paga o dono ausente e registra os dois lados.
        let accept = |amount| queries::accept_market_offer(pool, &offer, amount, 101, (255, 3), &[], 7);
        let before: u64 = db.rows("balance", "players WHERE id = 100").await[0].parse().unwrap();
        assert!(accept(1000).await.unwrap());
        assert!(!accept(39_001).await.unwrap());
        assert_eq!(db.rows("balance", "players WHERE id = 100").await, [(before + 7).to_string()]);
        assert_eq!(db.rows("amount", "market_offers WHERE id = 8").await, ["39000"]);
        assert_eq!(db.rows("player_id", "market_history WHERE amount = 1000 ORDER BY sale").await, ["101", "100"]);

        // Pedidos do site: 101 compra da oferta de 100
        db.run(
            "UPDATE players SET balance = 5000 WHERE id = 101;
             INSERT INTO market_web_orders (id, offer_id, buyer_id, buyer_account_id, seller_id, seller_account_id,
                                            itemtype, amount, price, tier, currency_type, world_id, created_at) VALUES
             (1, 8, 101, 10, 100, 10, 3031, 10, 3000, 2, 'gold', 1, 1),
             (2, 8, 101, 10, 100, 10, 3031, 10, 3000, 2, 'gold', 1, 1),
             (3, 8, 101, 11, 100, 10, 3031, 10, 4, 2, 'tibia_coin', 1, 1),
             (4, 8, 101, 10, 100, 10, 3031, 10, 3000, 1, 'gold', 1, 1),
             (5, 99, 101, 10, 100, 10, 3031, 10, 3000, 2, 'gold', 1, 1),
             (6, 8, 101, 10, 100, 10, 3031, 10, 3000, 2, 'beans', 1, 1),
             (7, 8, 101, 10, 100, 10, 3031, 10, 3000, 2, 'gold', 2, 1);
             UPDATE accounts SET coins = 0, coins_transferable = 6;",
        )
        .await;
        let orders = queries::load_web_orders(pool).await.unwrap();
        assert_eq!(orders.iter().map(|order| order.id).collect::<Vec<_>>(), [1, 2, 3, 4, 5, 6]);
        let mut outcomes = Vec::new();
        for order in &orders {
            outcomes.push(queries::settle_web_order(pool, order, true, None, false, &[]).await.unwrap());
        }
        let failed = |reason: &str| queries::WebOrderOutcome::Failed(reason.into());
        let expected = [
            queries::WebOrderOutcome::Completed,
            failed("Buyer has insufficient balance/coins"),
            queries::WebOrderOutcome::Completed,
            failed("Market offer quantity, item or tier mismatch"),
            failed("Market offer no longer available on market"),
            failed("Unsupported currency type: beans"),
        ];
        assert_eq!(outcomes, expected);
        let again = queries::settle_web_order(pool, &orders[0], true, None, false, &[]).await.unwrap();
        assert_eq!(again, queries::WebOrderOutcome::Taken);
        assert_eq!(db.rows("balance", "players WHERE id = 101").await, ["2000"]);
        assert_eq!(db.rows("balance", "players WHERE id = 100").await, [(before + 3007).to_string()]);
        assert_eq!(db.rows("coins_transferable", "accounts WHERE id = 11").await, ["2"]);
        assert_eq!(db.rows("coins", "accounts WHERE id = 10").await, ["4"]);
        assert_eq!(db.rows("amount", "market_offers WHERE id = 8").await, ["38980"]);
        assert_eq!(db.rows("status", "market_web_orders WHERE id = 2").await, ["FAILED"]);
        db.run(
            "UPDATE players SET balance = balance - 3000 WHERE id = 100;
             UPDATE market_offers SET amount = 39000 WHERE id = 8;",
        )
        .await;

        // Cancelar com a quantidade antiga nao vale; com a atual devolve tudo ao inbox.
        let item = |count| crate::database::models::PlayerItemRow {
            player_id: 100, pid: 0, sid: 100, itemtype: 3031, count, attributes: vec![1],
        };
        let items = [item(100), item(50)];
        assert!(!queries::close_market_offer(pool, &offer, 1, &items, 0).await.unwrap());
        let offer = queries::get_market_offer_by_counter(pool, timestamp, counter).await.unwrap().unwrap();
        let had = db.rows("sid", "player_inboxitems WHERE player_id = 100").await.len();
        assert!(queries::close_market_offer(pool, &offer, 1, &items, 0).await.unwrap());
        assert!(!queries::close_market_offer(pool, &offer, 1, &items, 0).await.unwrap());
        assert_eq!(db.rows("sid", "player_inboxitems WHERE player_id = 100").await.len(), had + 2);

        // Casas
        let houses = queries::load_houses(pool).await.unwrap();
        assert_eq!(houses.len(), 2);
        assert_eq!((houses[0].id, houses[0].owner, houses[0].highest_bid), (5, 100, 1000));
        queries::save_house_access_list(pool, 5, 256, "Ana").await.unwrap();
        assert_eq!(queries::load_house_lists(pool).await.unwrap()[0].list, "Ana");
        queries::replace_all_tile_store_rows(pool, &[(5, vec![9])]).await.unwrap();
        assert_eq!(queries::load_all_tile_store_rows(pool).await.unwrap(), [(5, vec![9])]);
        assert_eq!((houses[0].owner_name.as_deref(), houses[0].owner_account), (Some("Ana"), Some(10)));
        let house = |id, owner_guid, bidder_name: &str| crate::game::house_system::House {
            id,
            owner_guid,
            bidder_name: bidder_name.into(),
            highest_bid: 9_000_000_000,
            new_owner: -1,
            ..Default::default()
        };
        let (sold, unknown) = (house(5, 0, "Bia"), house(77, 0, ""));
        queries::save_houses(pool, &[&sold, &unknown]).await.unwrap();
        queries::delete_house_lists(pool, 5).await.unwrap();
        assert!(queries::load_house_lists(pool).await.unwrap().iter().all(|row| row.house_id != 5));
        assert_eq!(db.rows("owner", "houses WHERE id = 5 ORDER BY world_id").await, ["0", "200"]);
        assert_eq!(db.rows("bidder_name", "houses WHERE id = 5 AND world_id = 1").await, ["Bia"]);
        assert_eq!(db.rows("highest_bid", "houses WHERE id = 77").await, ["9000000000"]);
        let ana = queries::load_house_candidate(pool, 100).await.unwrap().unwrap();
        assert_eq!((ana.name.as_str(), ana.account_id), ("Ana", 10));
        assert!(queries::load_house_candidate(pool, 9999).await.unwrap().is_none());
        assert!(queries::debit_bank_balance(pool, 100, 7).await.unwrap());
        assert!(!queries::debit_bank_balance(pool, 100, u64::from(u32::MAX) * 100_000).await.unwrap());
        assert_eq!(db.rows("balance", "players WHERE id = 100").await, [before.to_string()]);
        queries::append_inbox_items(pool, 100, &items).await.unwrap();
        assert_eq!(db.rows("sid", "player_inboxitems WHERE player_id = 100").await.len(), had + 4);

        // Forja
        let known = queries::load_forge_history(pool, 100).await.unwrap();
        let record = crate::creatures::player::forge::ForgeRecord {
            action: crate::enums::item::ForgeAction::Transfer,
            description: "feito".into(),
            created_at: 1_700_000_500,
            success: true,
            bonus: 0,
        };
        queries::insert_forge_history(pool, 100, &record).await.unwrap();
        let history = queries::load_forge_history(pool, 100).await.unwrap();
        assert_eq!((history.len(), history.last()), (known.len() + 1, Some(&record)));

        // Guildas e VIP
        assert_eq!(queries::load_guilds(pool).await.unwrap()[0].bank_balance, 9_000_000_000);
        let friends = |vip: crate::game::vip::VipList| Vec::from_iter(vip.entries.into_iter().map(|(id, entry)| (id, entry.name)));
        assert_eq!(friends(queries::load_vip(pool, 10).await.unwrap()), [(101, "Bia".to_string())]);
        queries::add_vip(pool, 10, 100).await.unwrap();
        queries::remove_vip(pool, 10, 101).await.unwrap();
        assert_eq!(friends(queries::load_vip(pool, 10).await.unwrap()), [(100, "Ana".to_string())]);

        // Moedas da conta: tudo ou nada, com o extrato
        db.run("UPDATE accounts SET coins = 10, coins_transferable = 5 WHERE id = 10; DELETE FROM coins_transactions;").await;
        let paid = queries::change_coins(pool, 10, "REMOVE Coins", |coins| coins.without_any(12)).await.unwrap();
        assert_eq!(paid, Some(Coins { normal: 3, transferable: 0 }));
        assert_eq!(queries::change_coins(pool, 10, "", |coins| coins.without_any(4)).await.unwrap(), None);
        assert_eq!(queries::load_coins(pool, 10).await.unwrap(), Coins { normal: 3, transferable: 0 });
        assert_eq!(
            db.rows("type, coin_type, amount, description", "coins_transactions ORDER BY coin_type").await,
            ["2|1|7|REMOVE Coins", "2|3|5|REMOVE Coins"]
        );

        // Bloqueio do site
        assert_eq!(queries::active_player_lock(pool, 100, 60).await.unwrap(), None);
        db.run("UPDATE players SET is_locked = 1, locked_at = UNIX_TIMESTAMP() - 30, lock_reason = 'web' WHERE id = 100;").await;
        assert_eq!(queries::active_player_lock(pool, 100, 60).await.unwrap().as_deref(), Some("web"));
        assert_eq!(queries::active_player_lock(pool, 100, 10).await.unwrap(), None);

        // Falas
        queries::save_player_statement(pool, 100, "", 3, &"é".repeat(300)).await.unwrap();
        assert_eq!(db.rows("channel_id, CHAR_LENGTH(text)", "player_statements").await, ["3|255"]);

        // Salvar e carregar o personagem inteiro, trocando outfits e montarias
        let player = queries::load_player(pool, "Ana").await.unwrap().unwrap();
        let loaded = queries::load_player_appearance(pool, 100).await.unwrap();
        assert_eq!(loaded.outfits, BTreeMap::from([(128, 3), (136, 3)]));
        assert_eq!((loaded.mounts.len(), loaded.current_mount), (6, 37));
        for appearance in [
            PlayerAppearance {
                outfits: BTreeMap::from([(128, 1)]),
                mounts: BTreeSet::from([2, 250]),
                current_mount: 250,
            },
            PlayerAppearance::default(),
        ] {
            let mut tx = pool.begin().await.unwrap();
            queries::save_player_all(&mut tx, &player, &[], &[], &[], &[], &[], &[], &[], &[], &[], &appearance)
                .await
                .unwrap();
            tx.commit().await.unwrap();
            assert_eq!(queries::load_player_appearance(pool, 100).await.unwrap(), appearance);
        }
        db.drop().await;
    });
}

/// The same save for the logout, the periodic one and `player:save()`.
#[test]
fn an_online_character_is_saved_whole() {
    use crate::creatures::creature::Creature;
    use crate::creatures::player::player::Player;
    use crate::enums::creature::CreatureType;
    use crate::game::condition_blob;
    use crate::items::item_type::{use_item_types, ItemType};
    use crate::server::protocol::character_load;
    use crate::game::condition_system::{Condition, ConditionType};
    use crate::game::player_save::PlayerSave;
    use crate::items::item::Item;
    use crate::utils::definitions::Position;

    on_each_server(|server| async move {
        let db = TestDatabase::create(&server, "whole", SCHEMA).await;
        let pool = &db.pool;
        db.run("INSERT INTO accounts (id, name, email, password, type) VALUES (10, 'ana', 'ana@exemplo', 'x', 1);
                INSERT INTO players (id, name, account_id, conditions, looktype, lastlogin, lastip) VALUES (100, 'Ana', 10, '', 136, 7, 8);")
            .await;
        let mut reward = ItemType::new(19202);
        (reward.flags.container, reward.max_items) = (true, 32);
        use_item_types([reward, ItemType::new(2853), ItemType::new(3264)]);
        let mut creature = Creature::new(0x1000_0001, "Ana".into(), CreatureType::Player);
        let mut player = Player::new(0x1000_0001, 10);
        player.id = 100;
        player.save = 1;
        player.stash_items.insert(3031, 7);
        player.set_storage(50, 9);
        player.inventory[3] = Some(Item::from_type(2853, 1));
        creature.position = Position::new(100, 101, 7);
        creature.outfit.look_type = 0;
        (creature.health, creature.health_max) = (30, 200);
        creature.conditions = vec![Condition::new(ConditionType::Haste, 400)];
        let temple = Position::new(1, 2, 3);

        let before = PlayerSave::of(&mut player, &creature, temple);
        player.dead = true;
        player.inventory[3] = None;
        PlayerSave::of(&mut player, &creature, temple).write(pool).await.unwrap();
        let columns = "posx, posy, posz, health, looktype, lastlogin, lastip";
        assert_eq!(db.rows(columns, "players WHERE id = 100").await, ["1|2|3|200|136|7|8"]);
        // An older save that arrives late changes nothing.
        before.write(pool).await.unwrap();
        assert_eq!(db.rows(columns, "players WHERE id = 100").await, ["1|2|3|200|136|7|8"]);
        assert!(queries::load_player_items(pool, 100).await.unwrap().is_empty());

        player.dead = false;
        player.inventory[3] = Some(Item::from_type(2853, 1));
        let fight = crate::creatures::player::combat_state::now_ms();
        for (id, swords) in [(fight, 2), (fight - 1, 0), (fight - 2, 1)] {
            player.add_reward(id);
            let reward = player.reward_mut(id).unwrap().container.as_mut().unwrap();
            reward.items = (0..swords).map(|_| Item::from_type(3264, 1)).collect();
        }
        (player.session_started_at, player.last_ip) = (70, 80);
        PlayerSave::of(&mut player, &creature, temple).write(pool).await.unwrap();
        assert_eq!(db.rows(columns, "players WHERE id = 100").await, ["100|101|7|30|136|70|80"]);
        assert_eq!(db.rows("pid, itemtype", "player_items").await, ["3|2853"]);
        let row = queries::load_player(pool, &creature.name).await.unwrap().unwrap();
        let loaded = character_load::load(Some(pool), 1, &creature.name, Some(&row)).await.unwrap().player;
        let counts = |player: &Player| -> Vec<(i64, usize)> {
            let count = |item: &Item| item.container.as_ref().unwrap().items.len();
            player.rewards.iter().map(|item| (crate::game::rewards::id_of(item), count(item))).collect()
        };
        assert_eq!(counts(&loaded).into_iter().collect::<BTreeMap<_, _>>(), BTreeMap::from([(fight, 2), (fight - 2, 1)]));
        assert_eq!(db.rows("`key`, value", "player_storage").await, ["50|9"]);
        assert_eq!(db.rows("item_id, item_count", "player_stash").await, ["3031|7"]);
        let blob = queries::load_player_conditions(pool, 100).await.unwrap();
        assert_eq!(condition_blob::deserialize(&blob).len(), 1);

        // Sample characters stay as they are.
        player.save = 0;
        player.stash_items.clear();
        PlayerSave::of(&mut player, &creature, temple).write(pool).await.unwrap();
        assert_eq!(db.rows("item_id, item_count", "player_stash").await, ["3031|7"]);
        db.drop().await;
    });
}

#[test]
fn the_world_row_follows_the_config_until_someone_edits_it() {
    on_each_server(|server| async move {
        let db = TestDatabase::create(&server, "worlds", SCHEMA).await;
        let mut config = ServerConfig::default();
        config.server_name = "Meu Servidor".into();
        config.world_type = "no-pvp".into();
        let columns = "id, name, type, location, ip, port, port_status";

        worlds::ensure_current_world(&db.pool, &config).await.unwrap();
        let expected = format!(
            "1|Meu Servidor|no-pvp|South America|{}|{}|{}",
            config.ip, config.game_port, config.status_port
        );
        assert_eq!(db.rows(columns, "worlds").await, [expected.as_str()]);

        // Depois disso a linha e do administrador.
        config.server_name = "Outro Nome".into();
        worlds::ensure_current_world(&db.pool, &config).await.unwrap();
        assert_eq!(db.rows(columns, "worlds").await, [expected.as_str()]);

        // Tabela com outros mundos e sem o nosso: erro. Tabela vazia: cria.
        db.run("INSERT INTO worlds SELECT 9, 'Nove', type, motd, location, ip, port, port_status, creation FROM worlds;
                DELETE FROM worlds WHERE id = 1;").await;
        assert!(worlds::ensure_current_world(&db.pool, &config).await.is_err());
        db.run("DELETE FROM worlds;").await;
        worlds::ensure_current_world(&db.pool, &config).await.unwrap();
        assert_eq!(db.rows("id, name", "worlds").await, ["1|Outro Nome"]);
        db.drop().await;
    });
}

#[test]
fn highscores_rank_and_page() {
    on_each_server(|server| async move {
        let db = TestDatabase::create(&server, "highscores", SCHEMA).await;
        db.run("DELETE FROM players; UPDATE worlds SET name = 'Um';
                INSERT INTO worlds SELECT 2, 'Dois', type, motd, location, ip, port, port_status, creation FROM worlds;
                INSERT INTO accounts (id, name, email, password, type) VALUES (10, 'ana', 'ana@exemplo', 'x', 1);
                INSERT INTO players (id, name, account_id, conditions, world_id, vocation, experience, group_id) VALUES
                (101, 'A', 10, '', 1, 4, 500, 1), (102, 'B', 10, '', 1, 8, 500, 1), (103, 'C', 10, '', 1, 1, 400, 1),
                (104, 'D', 10, '', 2, 4, 900, 1), (105, 'Staff', 10, '', 1, 4, 999, 4), (106, 'F', 10, '', 1, 4, 300, 1);
                INSERT INTO player_bounty_tasks (player_id, bounty_points) VALUES (103, 7);
                INSERT INTO player_weekly_tasks (player_id, completed_kill_tasks, completed_delivery_tasks) VALUES (106, 3, 2);").await;
        let query = |category, vocations: &[u16], world: &str, place, per_page| HighscoreQuery {
            category,
            vocations: vocations.to_vec(),
            world: world.into(),
            place,
            per_page,
        };
        let show = |query: HighscoreQuery| {
            let pool = db.pool.clone();
            async move {
                let found = query.run(&pool).await.unwrap()?;
                let lines: Vec<_> =
                    found.entries.iter().map(|entry| format!("{} {} {}", entry.rank, entry.name, entry.points)).collect();
                Some((found.page, found.pages, lines.join(", ")))
            }
        };
        let page = |page, pages, lines: &str| Some((page, pages, lines.to_string()));
        assert_eq!(show(query(0, &[], "Um", Place::Page(1), 3)).await, page(1, 2, "1 A 500, 1 B 500, 2 C 400"));
        assert_eq!(show(query(0, &[], "Um", Place::Of(106), 3)).await, page(2, 2, "3 F 300"));
        assert_eq!(show(query(0, &[4, 8], "", Place::Page(1), 5)).await, page(1, 1, "1 D 900, 2 A 500, 2 B 500, 3 F 300"));
        assert_eq!(show(query(0, &[], "Um", Place::Page(9), 5)).await, None);
        assert_eq!(show(query(15, &[1], "", Place::Page(1), 5)).await, page(1, 1, "1 C 7"));
        assert_eq!(show(query(16, &[4], "Um", Place::Page(1), 5)).await, page(1, 1, "1 F 5, 2 A 0"));
        for (category, _) in CATEGORIES {
            assert!(show(query(category, &[], "", Place::Page(1), 5)).await.is_some(), "{category}");
        }
        db.drop().await;
    });
}

#[test]
fn guilds_are_managed_from_the_game() {
    on_each_server(|server| async move {
        let db = TestDatabase::create(&server, "guilds", SCHEMA).await;
        let pool = &db.pool;
        db.run("INSERT INTO accounts (id, name, email, password, type) VALUES (10, 'ana', 'ana@exemplo', 'x', 1);
                INSERT INTO players (id, name, account_id, conditions) VALUES (100, 'Ana', 10, ''), (101, 'Bia', 10, ''), (102, 'Cid', 10, '');")
            .await;

        let guild = guilds::create(pool, "Azul", "Ana").await.unwrap().unwrap();
        assert_eq!(guilds::create(pool, "azul", "Bia").await.unwrap(), None);
        assert_eq!(guilds::create(pool, "Verde", "Ana").await.unwrap(), None);
        assert_eq!(guilds::create(pool, "Verde", "Ninguem").await.unwrap(), None);
        assert_eq!(db.rows("level", "guild_ranks ORDER BY level").await, ["1", "2", "3"]);

        // So entra quem foi convidado, uma vez.
        assert_eq!(guilds::join(pool, "Azul", "Bia").await.unwrap(), None);
        assert!(guilds::invite(pool, guild, "Bia").await.unwrap());
        assert!(!guilds::invite(pool, guild, "Bia").await.unwrap());
        assert!(!guilds::invite(pool, guild, "Ana").await.unwrap());
        assert_eq!(guilds::join(pool, "Azul", "Bia").await.unwrap(), Some(guild));
        assert!(db.rows("player_id", "guild_invites").await.is_empty());

        // Promover para no vice, rebaixar para no membro.
        assert!(guilds::promote(pool, guild, "Bia").await.unwrap());
        assert!(!guilds::promote(pool, guild, "Bia").await.unwrap());
        assert!(guilds::demote(pool, guild, "Bia").await.unwrap());
        assert!(!guilds::demote(pool, guild, "Bia").await.unwrap());
        assert!(!guilds::promote(pool, guild, "Cid").await.unwrap());

        assert!(!guilds::pass_leadership(pool, guild, "Cid").await.unwrap());
        assert!(guilds::pass_leadership(pool, guild, "Bia").await.unwrap());
        guilds::set_nick(pool, guild, "Ana", "avo").await.unwrap();
        guilds::set_rank_name(pool, guild, 3, "Chefe").await.unwrap();
        let state = queries::load_guild_state(pool, guild).await.unwrap().unwrap();
        assert_eq!((state.name.as_str(), state.owner_id, state.members.len()), ("Azul", 101, 2));
        assert_eq!((state.member_rank_level(100), state.member_rank_level(101)), (Some(2), Some(3)));
        assert_eq!(state.get_member(100).unwrap().nick, "avo");
        assert_eq!(state.get_rank_by_level(3).unwrap().name, "Chefe");

        assert!(guilds::remove_member(pool, guild, "Ana").await.unwrap());
        guilds::disband(pool, guild).await.unwrap();
        assert!(queries::load_guild_state(pool, guild).await.unwrap().is_none());
        assert!(db.rows("player_id", "guild_membership").await.is_empty());
        db.drop().await;
    });
}

#[test]
fn daily_reward_keeps_its_history_and_the_last_server_save() {
    use crate::game::daily_reward::db as rewards;
    on_each_server(|server| async move {
        let db = TestDatabase::create(&server, "daily_reward", SCHEMA).await;
        let pool = &db.pool;
        db.run("INSERT INTO accounts (id, name, email, password, type) VALUES (10, 'ana', 'ana@exemplo', 'x', 1);
                INSERT INTO players (id, name, account_id, conditions) VALUES (100, 'Ana', 10, '');")
            .await;
        assert_eq!(rewards::server_save(pool).await.unwrap(), None);
        for timestamp in [1_700_000_000, 1_700_086_400] {
            rewards::save_server_save(pool, timestamp).await.unwrap();
            assert_eq!(rewards::server_save(pool).await.unwrap(), Some(timestamp));
        }
        assert!(rewards::history(pool, 100).await.unwrap().is_empty());
        rewards::add_history(pool, 100, 3, "Claimed reward no. 4.").await.unwrap();
        let rows = rewards::history(pool, 100).await.unwrap();
        assert_eq!((rows[0].0.as_deref(), rows[0].2), (Some("Claimed reward no. 4."), 3));
        db.drop().await;
    });
}

#[test]
fn kv_changes_are_written_in_batches() {
    use crate::game::kv_store::{write_changes, GLOBAL_KV_TEST_LOCK};
    let _guard = GLOBAL_KV_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    on_each_server(|server| async move {
        let db = TestDatabase::create(&server, "kv", SCHEMA).await;
        let value = |byte| Some((vec![byte], 7));
        // More than two batches, and a key the column has no room for.
        let mut changes: Vec<_> = (0..450).map(|i| (format!("a.{i:03}"), value(1))).collect();
        changes.push((format!("b.{}", "x".repeat(300)), value(1)));
        write_changes(&db.pool, changes).await;
        assert_eq!(db.rows("COUNT(*)", "kv_store").await, ["450"]);

        write_changes(&db.pool, vec![("a.000".into(), None), ("a.001".into(), value(2))]).await;
        assert_eq!(db.rows("COUNT(*)", "kv_store").await, ["449"]);
        assert_eq!(db.rows("key_name", "kv_store WHERE value = X'02'").await, ["a.001"]);
        assert_eq!(crate::game::kv_store::pending_writes_count(), 0);
        db.drop().await;
    });
}

#[test]
fn bans_hold_until_they_expire() {
    use super::bans;
    on_each_server(|server| async move {
        let db = TestDatabase::create(&server, "bans", SCHEMA).await;
        let pool = &db.pool;
        db.run("INSERT INTO accounts (id, name, email, password, type) VALUES (10, 'a', 'a@x', 'x', 1), (11, 'b', 'b@x', 'x', 1), (12, 'c', 'c@x', 'x', 1);
                INSERT INTO players (id, name, account_id, conditions, group_id) VALUES (100, 'Ana', 10, '', 1), (101, 'Bia', 11, '', 6);
                INSERT INTO account_bans VALUES (10, 'Bot', 5, 0, 101), (11, '', 5, UNIX_TIMESTAMP() + 1000, 101), (12, 'Velho', 5, 6, 101);
                INSERT INTO ip_bans VALUES (16777343, 'Spam', 5, 0, 101), (33554559, '', 5, 6, 101);
                INSERT INTO player_namelocks VALUES (100, 'Nome', 5, 101);
                INSERT INTO account_sessions VALUES (SHA1('chave'), 10, UNIX_TIMESTAMP() + 1000), (SHA1('velha'), 10, 5);")
            .await;

        let forever = bans::of_account(pool, 10).await.unwrap().unwrap();
        assert_eq!((forever.reason.as_str(), forever.expires_at, forever.banned_by.as_str()), ("Bot", 0, "Bia"));
        assert!(bans::of_account(pool, 11).await.unwrap().is_some());
        assert_eq!(bans::of_account(pool, 12).await.unwrap(), None);
        assert_eq!(db.rows("account_id, reason, expired_at", "account_ban_history").await, ["12|Velho|6"]);
        assert_eq!(db.rows("COUNT(*)", "account_bans").await, ["2"]);

        // 127.0.0.1 as C++ writes it: the first octet is the lowest byte.
        assert!(bans::of_ip(pool, u32::from_le_bytes([127, 0, 0, 1])).await.unwrap().is_some());
        assert_eq!(bans::of_ip(pool, u32::from_le_bytes([127, 0, 0, 2])).await.unwrap(), None);
        assert_eq!(db.rows("ip", "ip_bans").await, ["16777343"]);

        assert!(bans::is_name_locked(pool, 100).await.unwrap());
        assert!(!bans::is_name_locked(pool, 101).await.unwrap());
        assert!(!bans::is_exempt(pool, 100).await.unwrap());
        assert!(bans::is_exempt(pool, 101).await.unwrap());

        let login = |key: &'static str, name: &'static str| queries::authenticate_by_session(pool, key, name);
        assert_eq!(login("chave", "Ana").await.unwrap(), Some((10, 100)));
        assert_eq!(login("chave", "Bia").await.unwrap(), None);
        assert_eq!(login("velha", "Ana").await.unwrap(), None);
        db.drop().await;
    });
}
