//! Testes com banco de verdade: migracoes e consultas que dependem do schema.
//!
//! So rodam com `OTR_TEST_DATABASES`, uma lista de servidores separados por espaco
//! (`mysql://root:senha@127.0.0.1:3306`). Cada teste cria e apaga os proprios bancos
//! (`otr_test_*`), e nao toca em nenhum outro.

use super::appearance::PlayerAppearance;
use super::socials::{self, Change};
use super::{migrations, queries, worlds};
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
        let name = format!("otr_test_{name}");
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
        let counts = queries::count_market_offers(pool, 100, 3031, 2, true).await.unwrap();
        assert_eq!((counts.own, counts.own_side, counts.item_side), (2, 1, 1));
        assert_eq!(queries::load_player_account(pool, 100).await.unwrap(), Some(10));
        let counter = queries::market_offer_counter(8);
        let timestamp = (1_700_000_000 + queries::MARKET_OFFER_DURATION) as u32;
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
        queries::clear_house_owner(pool, 5).await.unwrap();
        assert_eq!(db.rows("owner", "houses WHERE id = 5 ORDER BY world_id").await, ["0", "200"]);

        // Guildas e VIP
        assert_eq!(queries::load_guilds(pool).await.unwrap()[0].bank_balance, 9_000_000_000);
        assert_eq!(queries::load_account_viplist(pool, 10).await.unwrap(), [(101, "Bia".to_string())]);
        queries::add_vip(pool, 10, 100).await.unwrap();
        queries::remove_vip(pool, 10, 101).await.unwrap();
        assert_eq!(queries::load_account_viplist(pool, 10).await.unwrap(), [(100, "Ana".to_string())]);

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
            queries::save_player_all(pool, &player, &[], &[], &[], &[], &[], &[], &[], &[], &appearance)
                .await
                .unwrap();
            assert_eq!(queries::load_player_appearance(pool, 100).await.unwrap(), appearance);
        }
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
