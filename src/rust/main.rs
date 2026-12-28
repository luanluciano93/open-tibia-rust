use anyhow::Result;
use clap::Parser;
use mimalloc::MiMalloc;
use std::sync::{Arc, Mutex};
use tracing::info;

#[global_allocator]
static ALLOC: MiMalloc = MiMalloc;

/// Open Tibia Rust — High-performance Open Tibia Server
#[derive(Parser, Debug)]
#[command(name = "open-tibia-rust", version, about)]
struct Args {
    /// Path to the server configuration file
    #[arg(short, long, default_value = "config.lua")]
    config: String,

    /// Log level (trace, debug, info, warn, error)
    #[arg(short, long, default_value = "info")]
    log_level: String,

    /// Run in dry-run mode (start and exit immediately for testing)
    #[arg(long)]
    dry_run: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();

    // Initialize logging
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(&args.log_level)),
        )
        .init();

    info!("Open Tibia Rust v{}", env!("CARGO_PKG_VERSION"));
    info!("Global allocator: mimalloc");

    // ── Panic hook with full backtrace ──────────────────────────
    // SIGABRT crashes on the game-tick thread under load (soak-v10) produced
    // no visible Rust panic in container logs — only the WSL kernel "fatal
    // signal 6" line. The default panic hook writes to stderr (which Docker
    // captures), but without RUST_BACKTRACE the trace is omitted. We force
    // backtrace=1 process-wide and route panic output through tracing so it
    // lands in the same log stream as everything else, with thread name +
    // location prefix for postmortem.
    if std::env::var_os("RUST_BACKTRACE").is_none() {
        // SAFETY: process startup, single-threaded.
        unsafe { std::env::set_var("RUST_BACKTRACE", "1"); }
    }
    std::panic::set_hook(Box::new(|info| {
        let thread = std::thread::current();
        let thread_name = thread.name().unwrap_or("<unnamed>");
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "<unknown>".to_string());
        let payload = info
            .payload()
            .downcast_ref::<&'static str>()
            .copied()
            .or_else(|| info.payload().downcast_ref::<String>().map(|s| s.as_str()))
            .unwrap_or("<non-string panic payload>");
        let backtrace = std::backtrace::Backtrace::force_capture();
        tracing::error!(
            target: "panic",
            thread = thread_name,
            location = %location,
            "PANIC: {}\n--- Backtrace ---\n{}\n--- End backtrace ---",
            payload,
            backtrace
        );
        // Also write to stderr in case tracing is gone (e.g. during shutdown).
        eprintln!(
            "\n[PANIC] thread '{}' at {}\nmessage: {}\n{}",
            thread_name, location, payload, backtrace
        );
    }));

    // Store tokio handle for non-tokio threads (game-tick thread DB queries)
    let _ = open_tibia_rust::database::connection::TOKIO_HANDLE.set(tokio::runtime::Handle::current());

    // ── Phase 1: Load configuration ─────────────────────────────
    let config_path = std::path::Path::new(&args.config);
    if config_path.exists() {
        let config = open_tibia_rust::config::load_config(config_path)?;
        open_tibia_rust::config::set_config(config.clone());
        info!(
            "Config loaded: {} ({}:{})",
            config.server_name, config.ip, config.game_port
        );
    } else {
        info!("No config file found, using defaults");
        open_tibia_rust::config::set_config(open_tibia_rust::config::ServerConfig::default());
    }
    let config = open_tibia_rust::config::current_config().expect("config should be initialized");

    // ── Phase 2: Initialize Database ─────────────────────────────
    let db_pool = open_tibia_rust::database::init_pool(
        &config.mysql_host,
        config.mysql_port,
        &config.mysql_user,
        &config.mysql_pass,
        &config.mysql_db,
    )
    .await;

    let db_pool = match db_pool {
        Ok(pool) => {
            info!(
                "Database connected: {}:{}/{}",
                config.mysql_host, config.mysql_port, config.mysql_db
            );
            pool
        }
        Err(e) => {
            tracing::error!("FATAL: Database not available: {}", e);
            tracing::error!("O servidor requer MySQL para funcionar. Verifique se o MySQL esta rodando na porta {}.", config.mysql_port);
            return Err(anyhow::anyhow!("Database connection failed: {}", e));
        }
    };

    // As consultas do servidor contam com a ultima versao do schema.
    let migrations_dir = std::path::Path::new(&config.core_directory).join("migrations");
    let db_version = open_tibia_rust::database::migrations::run(&db_pool, &migrations_dir).await?;
    info!("Database schema at version {}", db_version);
    open_tibia_rust::database::worlds::ensure_current_world(&db_pool, &config).await?;

    let _ = open_tibia_rust::database::DB_POOL.set(db_pool.clone());
    open_tibia_rust::game::kv_store::init();
    let kv_rows = open_tibia_rust::database::queries::load_global_kv(&db_pool).await?;
    let kv_count = open_tibia_rust::game::kv_store::load_from_rows(&kv_rows);
    info!("Global KV store loaded: {} keys", kv_count);

    // ── Phase 2b: Pre-warm MySQL connection pool ────────────────
    // sqlx lazy-creates connections on first use. During a login burst
    // (100 bots in <2s) the cold connection establishment dominates the
    // first ~25s of latency: each new login waits for a 3-way TCP handshake
    // + MySQL auth handshake + `test_before_acquire` SELECT 1 round-trip.
    // Sessao 46 measured 11 INCOMING SLOW + 25 OVERRUNs concentrated in the
    // login burst window with the pool cold; steady-state was healthy.
    //
    // Open N connections in parallel here so the pool is hot before the
    // listener starts accepting. We cap at 20 (instead of full 50) to avoid
    // hammering MySQL at startup — 20 is enough to absorb a burst of ~20
    // simultaneous logins, after which the pool will lazy-grow to 50 if
    // sustained pressure demands it.
    {
        let warmup_count: usize = 20;
        let warmup_start = std::time::Instant::now();
        let handles: Vec<_> = (0..warmup_count)
            .map(|_| {
                let pool = db_pool.clone();
                tokio::spawn(async move {
                    let _: Result<(i32,), _> =
                        sqlx::query_as("SELECT 1").fetch_one(&pool).await;
                })
            })
            .collect();
        let mut ok = 0u32;
        for h in handles {
            if h.await.is_ok() {
                ok += 1;
            }
        }
        info!(
            "MySQL pool pre-warmed: {}/{} connections opened in {}ms",
            ok,
            warmup_count,
            warmup_start.elapsed().as_millis()
        );
    }

    // ── Phase 3: Initialize RSA ───────────────────────────────────
    let rsa = Arc::new(open_tibia_rust::crypto::RsaManager::default_canary()?);
    info!("RSA key loaded (1024-bit)");

    // ── Phase 4: Initialize Lua environment + load datapack ─────
    let lua = open_tibia_rust::lua::create_lua_state()?;
    // Switch GC to incremental low-pause mode before any dispatch load
    // hits the VM. See `environment.rs::tune_lua_gc_incremental` for
    // rationale; directly motivated by the 16 stress-test outliers.
    open_tibia_rust::lua::environment::tune_lua_gc_incremental(&lua);
    info!("Lua VM initialized (GC incremental-tuned)");

    // Set directory globals for Lua scripts
    // Canary C++: DATA_DIRECTORY aponta para o datapack e CORE_DIRECTORY para os scripts base.
    // global.lua usa DATA_DIRECTORY para carregar DATA_DIRECTORY/lib/lib.lua que inclui
    // storages.lua (GlobalStorage), constants.lua (FLUID_*, etc) e quests.
    lua.globals()
        .set("DATA_DIRECTORY", config.data_pack_directory.clone())
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    lua.globals()
        .set("CORE_DIRECTORY", config.core_directory.clone())
        .map_err(|e| anyhow::anyhow!("{e}"))?;

    let core_dir = std::path::Path::new(&config.core_directory);
    let data_dir = std::path::Path::new(&config.data_pack_directory);

    // Load config.lua into Lua state so all config variables are available as globals.
    // Canary C++ carrega config.lua no estado Lua para que configManager.getString(configKeys.XXX)
    // funcione lendo direto os globais (ex: globalServerSaveTime, serverName, etc.)
    {
        let config_path = std::path::Path::new(&args.config);
        if config_path.exists() {
            match std::fs::read_to_string(config_path) {
                Ok(src) => match lua.load(&src).set_name("config.lua").exec() {
                    Ok(()) => info!("config.lua carregado no estado Lua"),
                    Err(e) => tracing::warn!("Erro ao carregar config.lua no Lua: {}", e),
                },
                Err(e) => tracing::warn!("Nao foi possivel ler config.lua: {}", e),
            }
        }
    }

    // Pre-set globals needed by lib scripts before global.lua reaches those lines.
    // global.lua sets SERVER_NAME at line 50, but lib/player.lua is loaded at line 3
    // and uses SERVER_NAME at module level — causing global.lua to abort before line 50.
    {
        let snippet = r#"
            SERVER_NAME = serverName or ""
            SERVER_MOTD = serverMotd or motd or ""
            AUTH_TYPE = authType or "password"
            SAVE_INTERVAL_TYPE = saveIntervalType or "minute"
            SAVE_INTERVAL_CONFIG_TIME = saveIntervalTime or 10
        "#;
        if let Err(e) = lua.load(snippet).set_name("pre-globals").exec() {
            tracing::warn!("pre-globals snippet: {}", e);
        }
    }

    // Pre-scan items.xml for ladder/door IDs BEFORE Lua scripts load.
    // Lua scripts like `ladder_up.lua` call `Game.getLadderIds()` at load time,
    // so the ladder registry must be populated before scripts run.
    {
        let items_path = core_dir.join("items").join("items.xml");
        if items_path.exists() {
            match open_tibia_rust::io::xml::prescan_items_types(&items_path) {
                Ok((ladders, doors)) => {
                    info!(
                        "Pre-scan items.xml: {} ladders, {} doors registered",
                        ladders, doors
                    );
                }
                Err(e) => tracing::warn!("Failed to pre-scan items.xml: {}", e),
            }
        }
    }

    // Load datapack scripts (same order as Canary C++)
    {
        let start = std::time::Instant::now();
        let mut total_scripts = 0u32;
        let mut errors = 0u32;

        // 1) Core library (data/global.lua loads data/lib/lib.lua)
        let global_lua = core_dir.join("global.lua");
        if global_lua.exists() {
            match lua
                .load(&std::fs::read_to_string(&global_lua)?)
                .set_name(global_lua.to_string_lossy().as_ref())
                .exec()
            {
                Ok(()) => {
                    total_scripts += 1;
                    info!("Loaded data/global.lua");
                }
                Err(e) => {
                    tracing::warn!("Error in global.lua: {}", e);
                    errors += 1;
                }
            }
        }

        // 2) Utility libraries (data/libs/)
        let libs_dir = core_dir.join("libs");
        if libs_dir.exists() {
            match open_tibia_rust::lua::load_scripts(&lua, &libs_dir) {
                Ok((n, e)) => {
                    total_scripts += n;
                    errors += e;
                }
                Err(e) => {
                    tracing::warn!("Error loading libs: {}", e);
                    errors += 1;
                }
            }
        }

        // 3) Game scripts (data/scripts/ — spells, actions, events, etc.)
        let scripts_dir = core_dir.join("scripts");
        if scripts_dir.exists() {
            match open_tibia_rust::lua::load_scripts(&lua, &scripts_dir) {
                Ok((n, e)) => {
                    total_scripts += n;
                    errors += e;
                }
                Err(e) => {
                    tracing::warn!("Error loading scripts: {}", e);
                    errors += 1;
                }
            }
        }

        // 4) OTServBR datapack scripts (data-otservbr-global/scripts/)
        let otservbr_scripts = data_dir.join("scripts");
        if otservbr_scripts.exists() {
            match open_tibia_rust::lua::load_scripts(&lua, &otservbr_scripts) {
                Ok((n, e)) => {
                    total_scripts += n;
                    errors += e;
                }
                Err(e) => {
                    tracing::warn!("Error loading OTServBR scripts: {}", e);
                    errors += 1;
                }
            }
        }

        // 5) Monster type definitions (data-otservbr-global/monster/)
        let monster_scripts = data_dir.join("monster");
        if monster_scripts.exists() {
            match open_tibia_rust::lua::load_scripts(&lua, &monster_scripts) {
                Ok((n, e)) => {
                    total_scripts += n;
                    errors += e;
                    info!("Monster scripts: {} loaded ({} errors)", n, e);
                }
                Err(e) => {
                    tracing::warn!("Error loading monster scripts: {}", e);
                    errors += 1;
                }
            }
        }

        // 6) NPC library (deve ser carregada ANTES dos scripts de NPC)
        let npclib_load = core_dir.join("npclib").join("load.lua");
        if npclib_load.exists() {
            match lua
                .load(&std::fs::read_to_string(&npclib_load).unwrap_or_default())
                .set_name(npclib_load.to_string_lossy().as_ref())
                .exec()
            {
                Ok(()) => {
                    total_scripts += 1;
                    info!("NPC library loaded");
                }
                Err(e) => {
                    tracing::warn!("Error loading npclib: {}", e);
                    errors += 1;
                }
            }
        }

        // 7) NPC type definitions (data-otservbr-global/npc/)
        let npc_scripts = data_dir.join("npc");
        if npc_scripts.exists() {
            match open_tibia_rust::lua::load_scripts(&lua, &npc_scripts) {
                Ok((n, e)) => {
                    total_scripts += n;
                    errors += e;
                    info!("NPC scripts: {} loaded ({} errors)", n, e);
                }
                Err(e) => {
                    tracing::warn!("Error loading NPC scripts: {}", e);
                    errors += 1;
                }
            }
        }

        // 8) Modules system (data/modules/modules.xml — Store, Daily Reward, etc.)
        {
            let modules_dir = std::path::Path::new("data").join("modules");
            let modules_lib = modules_dir.join("lib").join("modules.lua");
            if modules_lib.exists() {
                if let Ok(src) = std::fs::read_to_string(&modules_lib) {
                    if let Err(e) = lua
                        .load(&src)
                        .set_name(modules_lib.to_string_lossy().as_ref())
                        .exec()
                    {
                        tracing::warn!("Error loading modules lib: {}", e);
                    } else {
                        total_scripts += 1;
                    }
                }
            }
            let modules_xml = modules_dir.join("modules.xml");
            if modules_xml.exists() {
                match open_tibia_rust::lua::load_modules(&lua, &modules_xml) {
                    Ok(count) => {
                        total_scripts += count;
                        info!("Modules loaded: {} opcode handlers", count);
                    }
                    Err(e) => {
                        tracing::warn!("Failed to load modules: {}", e);
                        errors += 1;
                    }
                }
            }
        }

        info!(
            "Lua datapack loaded in {:.2}s: {} scripts ({} errors)",
            start.elapsed().as_secs_f64(),
            total_scripts,
            errors
        );

        // ── Defensive type-check overrides ──────────────────────────
        // data/libs/functions/creature.lua defines defaults like
        // `Creature.isPlayer = return false` intended only for the
        // base Creature class. If scripts ever call `Player.isX(self)`
        // or `Monster.isX(self)` as a class function (not method),
        // they would hit the Creature default via Lua inheritance and
        // get the WRONG answer. Define explicit overrides here, after
        // the datapack loads but before any runtime use.
        let type_overrides = r#"
            if Player then
                function Player.isPlayer(self) return true end
                function Player.isMonster(self) return false end
                function Player.isNpc(self) return false end
                function Player.isItem(self) return false end
                function Player.isContainer(self) return false end
                function Player.isTeleport(self) return false end
                function Player.isTile(self) return false end
            end
            if Monster then
                function Monster.isMonster(self) return true end
                function Monster.isPlayer(self) return false end
                function Monster.isNpc(self) return false end
                function Monster.isItem(self) return false end
                function Monster.isContainer(self) return false end
                function Monster.isTeleport(self) return false end
                function Monster.isTile(self) return false end
            end
            if Npc then
                function Npc.isNpc(self) return true end
                function Npc.isPlayer(self) return false end
                function Npc.isMonster(self) return false end
                function Npc.isItem(self) return false end
                function Npc.isContainer(self) return false end
                function Npc.isTeleport(self) return false end
                function Npc.isTile(self) return false end
            end
        "#;
        if let Err(e) = lua.load(type_overrides).set_name("type-overrides").exec() {
            tracing::warn!("type-overrides snippet: {}", e);
        }

        info!("[startup] extraindo spells do Lua...");
        // Extrair spells registrados do Lua para HashMap Rust
        if let Ok(spells_table) = lua.globals().get::<mlua::Table>("__spells") {
            let mut count = 0u32;
            for pair in spells_table.pairs::<String, mlua::Table>() {
                if let Ok((words, spell)) = pair {
                    let name = spell.get::<String>("_name").unwrap_or_default();
                    let mana = spell.get::<u32>("_mana").unwrap_or(0);
                    let level = spell.get::<u32>("_level").unwrap_or(0);
                    let cooldown = spell.get::<u32>("_cooldown").unwrap_or(1000);
                    // Guardar no OnceLock global
                    open_tibia_rust::game::spell_registry::register_spell(
                        words.clone(),
                        name,
                        mana,
                        level,
                        cooldown,
                    );
                    count += 1;
                }
            }
            info!("Spells registered: {}", count);
        }
        open_tibia_rust::game::spell_registry::finalize();
        open_tibia_rust::game::spell_registry::classify_spells();
        info!("[startup] spells ok");
    }

    info!("[startup] extraindo monster types do Lua...");
    // Extract monster type data from Lua before moving the state
    // Tuple: (lookType, head, body, legs, feet, addons, lookTypeEx, health, speed)
    let monster_type_data: std::collections::HashMap<
        String,
        (u16, u8, u8, u8, u8, u8, u16, i32, u16),
    > = {
        let mut data = std::collections::HashMap::new();
        if let Ok(registry) = lua.globals().get::<mlua::Table>("__monsterTypes") {
            for pair in registry.pairs::<String, mlua::Table>() {
                if let Ok((name, mtype)) = pair {
                    // Read outfit table (lookType + lookTypeEx para trap monsters)
                    let (look_type, head, body, legs, feet, addons, look_type_ex) =
                        if let Ok(outfit) = mtype.get::<mlua::Table>("outfit") {
                            (
                                outfit.get::<u16>("lookType").unwrap_or(0),
                                outfit.get::<u8>("lookHead").unwrap_or(0),
                                outfit.get::<u8>("lookBody").unwrap_or(0),
                                outfit.get::<u8>("lookLegs").unwrap_or(0),
                                outfit.get::<u8>("lookFeet").unwrap_or(0),
                                outfit.get::<u8>("lookAddons").unwrap_or(0),
                                outfit.get::<u16>("lookTypeEx").unwrap_or(0),
                            )
                        } else {
                            (0, 0, 0, 0, 0, 0, 0)
                        };
                    let health = mtype.get::<i32>("maxHealth").unwrap_or(100);
                    let speed = mtype.get::<u16>("speed").unwrap_or(200);
                    data.insert(
                        name.to_lowercase(),
                        (
                            look_type,
                            head,
                            body,
                            legs,
                            feet,
                            addons,
                            look_type_ex,
                            health,
                            speed,
                        ),
                    );
                }
            }
        }
        if !data.is_empty() {
            info!(
                "Extracted {} monster types with outfits from Lua",
                data.len()
            );
        }
        data
    };

    let runtime_monster_types = open_tibia_rust::creatures::monster::monster::extract_monster_types(&lua);
    if !runtime_monster_types.is_empty() {
        let count = runtime_monster_types.len();
        match open_tibia_rust::creatures::monster::monster::MONSTER_TYPES.set(runtime_monster_types) {
            Ok(()) => info!("Monster runtime data extracted: {} types", count),
            Err(_) => tracing::warn!("MONSTER_TYPES was already initialized"),
        }
    }

    info!("[startup] monster types ok, extraindo NPC types...");
    // Extrair NPC type data do Lua (outfit, name)
    let npc_type_data: std::collections::HashMap<String, (u16, u8, u8, u8, u8, u8)> = {
        let mut data = std::collections::HashMap::new();
        if let Ok(registry) = lua.globals().get::<mlua::Table>("__npcTypes") {
            for pair in registry.pairs::<String, mlua::Table>() {
                if let Ok((name, ntype)) = pair {
                    let (look_type, head, body, legs, feet, addons) =
                        if let Ok(outfit) = ntype.get::<mlua::Table>("outfit") {
                            (
                                outfit.get::<u16>("lookType").unwrap_or(0),
                                outfit.get::<u8>("lookHead").unwrap_or(0),
                                outfit.get::<u8>("lookBody").unwrap_or(0),
                                outfit.get::<u8>("lookLegs").unwrap_or(0),
                                outfit.get::<u8>("lookFeet").unwrap_or(0),
                                outfit.get::<u8>("lookAddons").unwrap_or(0),
                            )
                        } else {
                            (0, 0, 0, 0, 0, 0)
                        };
                    data.insert(
                        name.to_lowercase(),
                        (look_type, head, body, legs, feet, addons),
                    );
                }
            }
        }
        if !data.is_empty() {
            info!("Extracted {} NPC types with outfits from Lua", data.len());
        }
        data
    };

    info!("[startup] NPC types ok");
    // Lua state será movido para GameWorld após criação do world

    // ── Phase 4b: Load vocations ────────────────────────────────
    {
        let voc_path = core_dir.join("XML").join("vocations.xml");
        if voc_path.exists() {
            match open_tibia_rust::io::xml::load_vocations(&voc_path) {
                Ok(vocations) => {
                    info!("Vocations loaded: {}", vocations.len());
                    let _ = open_tibia_rust::io::xml::VOCATIONS.set(vocations);
                }
                Err(e) => tracing::warn!("Failed to load vocations: {}", e),
            }
        } else {
            tracing::warn!("vocations.xml not found at {}", voc_path.display());
        }
    }

    // ── Phase 4c: Load appearances (item flags from client protobuf) ──
    {
        let path = core_dir.join("items").join("appearances.dat");
        if path.exists() {
            match open_tibia_rust::io::load_appearances(&path) {
                Ok(count) => info!("Appearances loaded: {} items with flags", count),
                Err(e) => tracing::warn!("Failed to load appearances: {}", e),
            }
        } else {
            tracing::warn!("appearances.dat not found (items on map will be invisible)");
        }
    }

    // ── Phase 4d: Load item types (names/weights from items.xml) ──
    {
        let items_path = core_dir.join("items").join("items.xml");
        if items_path.exists() {
            match open_tibia_rust::io::xml::load_items_xml(&items_path) {
                Ok(count) => info!("Item types loaded: {}", count),
                Err(e) => tracing::warn!("Failed to load items.xml: {}", e),
            }
        } else {
            tracing::warn!("items.xml not found at {}", items_path.display());
        }
    }

    // ── Phase 4d2: Load outfits.xml and mounts.xml ──────────────────
    {
        let outfits_path = core_dir.join("XML").join("outfits.xml");
        if outfits_path.exists() {
            match open_tibia_rust::io::load_outfits(&outfits_path) {
                Ok(outfits) => {
                    let count = outfits.len();
                    let _ = open_tibia_rust::io::OUTFITS.set(outfits);
                    info!("Outfits loaded: {}", count);
                }
                Err(e) => tracing::warn!("Failed to load outfits.xml: {}", e),
            }
        }
        let mounts_path = core_dir.join("XML").join("mounts.xml");
        if mounts_path.exists() {
            match open_tibia_rust::io::load_mounts(&mounts_path) {
                Ok(mounts) => {
                    let count = mounts.len();
                    let _ = open_tibia_rust::io::MOUNTS.set(mounts);
                    info!("Mounts loaded: {}", count);
                }
                Err(e) => tracing::warn!("Failed to load mounts.xml: {}", e),
            }
        }
        // Sessao 71: imbuements.xml registry. Populates the global
        // `IMBUEMENTS` OnceLock used by the inventory imbuement display
        // (0x5D), stats_extended icons, and the imbuement system runtime.
        let imbuements_path = core_dir.join("XML").join("imbuements.xml");
        if imbuements_path.exists() {
            match open_tibia_rust::io::xml::load_imbuements_xml(&imbuements_path) {
                Ok(count) => info!("Imbuements loaded: {}", count),
                Err(e) => tracing::warn!("Failed to load imbuements.xml: {}", e),
            }
        }
    }

    // ── Phase 4e: Extract monster loot + corpse data from Lua ──────
    // (items.xml ja esta carregado; get_item_id_by_name funciona aqui)
    let monster_loot_data: std::collections::HashMap<
        String,
        (
            u16,
            u64,
            Vec<open_tibia_rust::creatures::monster::monster::LootEntry>,
        ),
    > = {
        let mut data = std::collections::HashMap::new();
        if let Ok(registry) = lua.globals().get::<mlua::Table>("__monsterTypes") {
            for pair in registry.pairs::<String, mlua::Table>() {
                if let Ok((name, mtype)) = pair {
                    let corpse_id = mtype.get::<u16>("corpse").unwrap_or(0);
                    let experience = mtype.get::<u64>("experience").unwrap_or(0);
                    let loot_entries = if let Ok(loot_table) = mtype.get::<mlua::Table>("loot") {
                        let mut entries = Vec::new();
                        for item in loot_table.sequence_values::<mlua::Table>() {
                            if let Ok(entry) = item {
                                let item_id: u16 = if let Ok(id) = entry.get::<u16>("id") {
                                    id
                                } else if let Ok(iname) = entry.get::<String>("name") {
                                    open_tibia_rust::items::item_type::get_item_id_by_name(&iname)
                                        .unwrap_or(0)
                                } else {
                                    0
                                };
                                if item_id == 0 {
                                    continue;
                                }
                                let chance = entry.get::<u32>("chance").unwrap_or(0);
                                let count_max = entry.get::<u16>("maxCount").unwrap_or(1).max(1);
                                entries.push(open_tibia_rust::creatures::monster::monster::LootEntry {
                                    item_id,
                                    count_max,
                                    chance,
                                    sub_type: 1,
                                });
                            }
                        }
                        entries
                    } else {
                        Vec::new()
                    };
                    data.insert(name.to_lowercase(), (corpse_id, experience, loot_entries));
                }
            }
        }
        info!(
            "Monster loot data extracted: {} types with loot tables",
            data.len()
        );
        data
    };

    // ── Phase 5: Initialize game world (actor channels) ────────
    let (world_sender, world_receiver) = tokio::sync::mpsc::unbounded_channel();
    let loaded_guilds = match open_tibia_rust::database::queries::load_guilds(&db_pool).await {
        Ok(guilds) => {
            info!("Loaded {} guilds from database", guilds.len());
            guilds
        }
        Err(e) => {
            tracing::warn!("Failed to load guilds from database: {}", e);
            Vec::new()
        }
    };
    let mut world = open_tibia_rust::game::GameWorld::new(world_receiver);
    world.guild_system = open_tibia_rust::game::guild_system::GuildSystem::from_guilds(loaded_guilds);
    world.monster_loot = monster_loot_data;
    world.monster_spawn_data = monster_type_data.clone();
    world.lua = Some(open_tibia_rust::game::SendLua::new(lua)); // Lua VM wrapped para Send (single-thread access)
    let scheduler = Arc::new(Mutex::new(open_tibia_rust::game::Scheduler::new()));
    let metrics = Arc::new(open_tibia_rust::metrics::ServerMetrics::new());
    // Publish globally so game.rs and other modules can record phase timings
    // without plumbing Arc<ServerMetrics> through every call.
    let _ = open_tibia_rust::metrics::GLOBAL_METRICS.set(metrics.clone());
    // Periodic metrics dumper — prints a compact snapshot every 5s
    // (tcp write histograms, Lua GC pauses, mpsc queue wait, tokio
    // runtime stats) and resets windowed histograms. Logs under target
    // `open_tibia_rust::metrics`; use `RUST_LOG=warn,open_tibia_rust::metrics=info` to
    // isolate during a stress run.
    let _metrics_dumper = open_tibia_rust::metrics::spawn_dumper(
        metrics.clone(),
        std::time::Duration::from_secs(5),
    );
    info!("Game world initialized (metrics dumper every 5s)");

    // Optional: Prometheus exporter (HTTP /metrics). Enable by setting
    // CANARY_PROMETHEUS_BIND=host:port (e.g. 127.0.0.1:9090). Not started
    // when unset to keep production deployments minimal-by-default.
    if let Ok(bind) = std::env::var("CANARY_PROMETHEUS_BIND") {
        tokio::spawn(async move {
            if let Err(e) = open_tibia_rust::metrics::prometheus::serve(bind).await {
                tracing::warn!("[prometheus] exporter exited: {}", e);
            }
        });
    }

    // ── Phase 5b: Load OTBM map ──────────────────────────────────
    let (shared_map, all_towns) = {
        let map_path = data_dir
            .join("world")
            .join(format!("{}.otbm", config.map_name));

        let mut map = open_tibia_rust::world::Map::new();
        let mut all_towns: Vec<open_tibia_rust::io::otbm::Town> = Vec::new();
        let mut all_waypoints: Vec<open_tibia_rust::io::otbm::Waypoint> = Vec::new();
        let start = std::time::Instant::now();

        // 1) Main map
        if map_path.exists() {
            info!("Loading main map: {}", map_path.display());
            match open_tibia_rust::io::load_otbm(&map_path, &mut map) {
                Ok((towns, waypoints)) => {
                    info!(
                        "Main map loaded: {} tiles, {} towns, {} waypoints",
                        map.tile_count(),
                        towns.len(),
                        waypoints.len(),
                    );
                    all_towns.extend(towns);
                    all_waypoints.extend(waypoints);
                }
                Err(e) => {
                    tracing::warn!("Failed to load main OTBM: {}", e);
                }
            }
        } else {
            tracing::warn!("Main map not found: {}", map_path.display());
        }

        // 2) Custom maps — overlay on top of main map (tiles overwrite existing positions)
        //    Town IDs from custom maps are renumbered sequentially after the last main map town.
        let custom_dir = data_dir.join("world").join("custom");
        if custom_dir.exists() {
            let mut custom_count = 0u32;
            let mut next_town_id = all_towns.iter().map(|t| t.id).max().unwrap_or(0) + 1;
            let main_name = format!("{}.otbm", config.map_name);
            if let Ok(entries) = std::fs::read_dir(custom_dir) {
                let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
                paths.sort(); // deterministic load order
                for path in paths {
                    if let Some(ext) = path.extension() {
                        if ext == "otbm" {
                            let fname = path.file_name().unwrap_or_default().to_string_lossy();
                            if fname == main_name {
                                continue;
                            }
                            if fname.starts_with('#') {
                                continue;
                            }

                            let tiles_before = map.tile_count();
                            match open_tibia_rust::io::load_otbm(&path, &mut map) {
                                Ok((mut towns, waypoints)) => {
                                    let new_tiles = map.tile_count() - tiles_before;
                                    // Renumber town IDs sequentially
                                    for town in &mut towns {
                                        town.id = next_town_id;
                                        next_town_id += 1;
                                    }
                                    if !towns.is_empty() {
                                        info!(
                                            "Custom map loaded: {} (+{} tiles, {} towns)",
                                            fname,
                                            new_tiles,
                                            towns.len()
                                        );
                                    } else {
                                        info!(
                                            "Custom map loaded: {} (+{} tiles)",
                                            fname, new_tiles
                                        );
                                    }
                                    all_towns.extend(towns);
                                    all_waypoints.extend(waypoints);
                                    custom_count += 1;
                                }
                                Err(e) => {
                                    tracing::warn!("Failed to load custom map {}: {}", fname, e);
                                }
                            }
                        }
                    }
                }
            }
            if custom_count > 0 {
                info!("Loaded {} custom maps", custom_count);
            }
        }

        match open_tibia_rust::database::queries::load_all_tile_store_rows(&db_pool).await {
            Ok(tile_store_rows) => {
                if !tile_store_rows.is_empty() {
                    match open_tibia_rust::io::map_serialize::apply_house_tile_store_rows(
                        &mut map,
                        &tile_store_rows,
                    ) {
                        Ok(applied) => info!(
                            "House tile store loaded: {} rows applied from {} blobs",
                            applied,
                            tile_store_rows.len()
                        ),
                        Err(e) => tracing::warn!("Failed to apply house tile store: {}", e),
                    }
                }
            }
            Err(e) => tracing::warn!("Failed to load tile_store rows: {}", e),
        }

        info!(
            "All maps loaded in {:.2}s: {} tiles, {} towns, {} waypoints",
            start.elapsed().as_secs_f64(),
            map.tile_count(),
            all_towns.len(),
            all_waypoints.len(),
        );

        // Pre-warm the house-tile position cache so the first autosave at
        // tick 12000 (10 min in) doesn't pay the cost of scanning all ~18M
        // tiles. Without this, `collect_house_tile_store_rows` would trigger
        // the lazy `OnceLock::get_or_init` inside the tick loop, blocking
        // for tens to hundreds of milliseconds on a warm filesystem.
        let warmup_start = std::time::Instant::now();
        let house_tile_count = map.house_tile_positions().len();
        info!(
            "House tile cache warmed: {} tiles indexed in {}ms",
            house_tile_count,
            warmup_start.elapsed().as_millis()
        );

        (Arc::new(parking_lot::RwLock::new(map)), all_towns)
    };

    // ── Phase 5c: Load monster/NPC spawns ──────────────────────
    let spawn_data = {
        let mut monster_spawns = Vec::new();
        let mut npc_spawns = Vec::new();

        // Main map spawns
        let monster_path = data_dir
            .join("world")
            .join(format!("{}-monster.xml", config.map_name));
        let npc_path = data_dir
            .join("world")
            .join(format!("{}-npc.xml", config.map_name));

        if monster_path.exists() {
            match open_tibia_rust::io::spawns::load_monster_spawns(&monster_path) {
                Ok(areas) => {
                    let total: u32 = areas.iter().map(|a| a.entries.len() as u32).sum();
                    info!(
                        "Monster spawns loaded: {} areas, {} monsters",
                        areas.len(),
                        total
                    );
                    monster_spawns.extend(areas);
                }
                Err(e) => tracing::warn!("Failed to load monster spawns: {}", e),
            }
        }

        if npc_path.exists() {
            match open_tibia_rust::io::spawns::load_npc_spawns(&npc_path) {
                Ok(areas) => {
                    let total: u32 = areas.iter().map(|a| a.entries.len() as u32).sum();
                    info!("NPC spawns loaded: {} areas, {} NPCs", areas.len(), total);
                    npc_spawns.extend(areas);
                }
                Err(e) => tracing::warn!("Failed to load NPC spawns: {}", e),
            }
        }

        // Custom map spawns
        let custom_dir = data_dir.join("world").join("custom");
        if custom_dir.exists() {
            if let Ok(entries) = std::fs::read_dir(custom_dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    let fname = path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string();
                    if fname.ends_with("-monster.xml") {
                        if let Ok(areas) = open_tibia_rust::io::spawns::load_monster_spawns(&path) {
                            monster_spawns.extend(areas);
                        }
                    } else if fname.ends_with("-npc.xml") {
                        if let Ok(areas) = open_tibia_rust::io::spawns::load_npc_spawns(&path) {
                            npc_spawns.extend(areas);
                        }
                    }
                }
            }
        }

        (monster_spawns, npc_spawns)
    };

    info!(
        "Total spawns: {} monster areas, {} NPC areas",
        spawn_data.0.len(),
        spawn_data.1.len()
    );

    // ── Phase 5d: Instantiate creatures from spawns (direto no GameWorld) ──
    {
        use open_tibia_rust::creatures::creature::Creature;
        use open_tibia_rust::creatures::monster::monster::Monster;
        use open_tibia_rust::enums::creature::CreatureType;

        let mut next_id = 0x40000000u32; // monstros comecam em range alto, separado dos players
        let mut with_outfit = 0u32;
        let mut monster_count = 0u32;

        // Spawn monsters — aplicar outfit/health/speed dos Lua monster types
        for area in &spawn_data.0 {
            for entry in &area.entries {
                let id = next_id;
                next_id += 1;
                let mut creature = Creature::new(id, entry.name.clone(), CreatureType::Monster);
                creature.position = entry.position;

                if let Some(&(
                    look_type,
                    head,
                    body,
                    legs,
                    feet,
                    addons,
                    look_type_ex,
                    health,
                    speed,
                )) = monster_type_data.get(&entry.name.to_lowercase())
                {
                    creature.outfit.look_type = look_type;
                    creature.outfit.look_head = head;
                    creature.outfit.look_body = body;
                    creature.outfit.look_legs = legs;
                    creature.outfit.look_feet = feet;
                    creature.outfit.look_addons = addons;
                    creature.outfit.look_type_ex = look_type_ex;
                    creature.health = health;
                    creature.health_max = health;
                    creature.speed = speed;
                    creature.base_speed = speed;
                    if look_type > 0 || look_type_ex > 0 {
                        with_outfit += 1;
                    }
                } else {
                    creature.health = 100;
                    creature.health_max = 100;
                    creature.speed = 200;
                    creature.base_speed = 200;
                }

                if let Some(monster_type) =
                    open_tibia_rust::creatures::monster::monster::get_monster_type(&entry.name)
                {
                    creature.attack_speed = monster_type.attack_speed_ms();
                    creature.armor = monster_type.armor.max(0) as u16;
                    creature.defense = monster_type.defense.max(0) as u16;
                    creature.light.level = monster_type.light_level;
                    creature.light.color = monster_type.light_color;
                }

                let mut monster = Monster::new(id, entry.name.clone());
                monster.spawn_position = entry.position;
                monster.respawn_time = entry.spawntime.max(1);
                world.monsters.insert(id, monster);

                world.add_creature(creature);
                monster_count += 1;
            }
        }

        // Spawn NPCs — aplicar outfit dos Lua NPC types
        let mut npc_count = 0u32;
        let mut npc_with_outfit = 0u32;
        for area in &spawn_data.1 {
            for entry in &area.entries {
                let id = next_id;
                next_id += 1;
                let mut creature = Creature::new(id, entry.name.clone(), CreatureType::Npc);
                creature.position = entry.position;
                creature.health = 100;
                creature.health_max = 100;
                creature.speed = 0;
                creature.base_speed = 0;
                creature.speech_bubble = 1;

                // Aplicar outfit do NPC type Lua
                if let Some(&(look_type, head, body, legs, feet, addons)) =
                    npc_type_data.get(&entry.name.to_lowercase())
                {
                    creature.outfit.look_type = look_type;
                    creature.outfit.look_head = head;
                    creature.outfit.look_body = body;
                    creature.outfit.look_legs = legs;
                    creature.outfit.look_feet = feet;
                    creature.outfit.look_addons = addons;
                    if look_type > 0 {
                        npc_with_outfit += 1;
                    }
                }

                world.add_creature(creature);
                npc_count += 1;
            }
        }

        info!(
            "Creatures in GameWorld: {} monsters ({} with outfits), {} NPCs ({} with outfits)",
            monster_count, with_outfit, npc_count, npc_with_outfit
        );
    }

    // ── Phase 5e: Compartilhar o mapa com o GameWorld ───────────
    // Arc::clone baratíssimo — GameWorld e listener apontam para o MESMO
    // Arc<RwLock<Map>>. Sem deep copy: os 18.2M tiles existem uma única vez.
    info!(
        "[startup] compartilhando mapa com GameWorld ({} tiles)...",
        shared_map.read().tile_count()
    );
    world.map = shared_map.clone();
    info!("[startup] mapa compartilhado ok");
    match (
        open_tibia_rust::database::queries::load_houses(&db_pool).await,
        open_tibia_rust::database::queries::load_house_lists(&db_pool).await,
    ) {
        (Ok(house_rows), Ok(house_list_rows)) => {
            let map_guard = world.map.read();
            world.house_system = open_tibia_rust::game::HouseSystem::from_rows(
                &*map_guard,
                &all_towns,
                house_rows,
                house_list_rows,
            );
            drop(map_guard);
            info!(
                "House system loaded: {} houses, {} towns",
                world.house_system.house_count(),
                world.house_system.town_count()
            );

            // Sessao 71: overlay the optional XML exit override on top of the
            // DB-loaded houses. Mirrors C++ `Houses::loadHousesXML` (called
            // after `IOMapSerialize::loadHouseInfo`). Tries the standard
            // datapack location (`<dataPackDirectory>/world/otservbr-house.xml`)
            // first, then the legacy `data/world/houses.xml` fallback.
            let candidate_xml_paths = [
                std::path::PathBuf::from(&config.data_pack_directory)
                    .join("world")
                    .join("otservbr-house.xml"),
                std::path::PathBuf::from(&config.data_pack_directory)
                    .join("world")
                    .join("houses.xml"),
                std::path::PathBuf::from("data").join("world").join("houses.xml"),
            ];
            let xml_path = candidate_xml_paths
                .iter()
                .find(|p| p.exists())
                .cloned();
            match xml_path {
                Some(path) => match open_tibia_rust::io::xml::load_houses_xml(&path) {
                    Ok(entries) => {
                        let total = entries.len();
                        let with_exit = entries
                            .iter()
                            .filter(|e| e.exit_position.is_some())
                            .count();
                        let (applied, missing) =
                            world.house_system.apply_xml_overrides(entries);
                        info!(
                            "Houses XML overlay loaded from {}: {} entries ({} with exit), \
                             {} exit overrides applied, {} XML ids not in DB",
                            path.display(),
                            total,
                            with_exit,
                            applied,
                            missing.len()
                        );
                        if !missing.is_empty() {
                            // Cap log length to avoid flooding when XML and DB
                            // diverge significantly. The first 16 ids cover the
                            // common "missed migration" case.
                            let preview: Vec<String> = missing
                                .iter()
                                .take(16)
                                .map(|id| id.to_string())
                                .collect();
                            tracing::warn!(
                                "Houses XML defines {} houseid(s) not present in the \
                                 runtime HouseSystem; first ids: [{}]",
                                missing.len(),
                                preview.join(", ")
                            );
                        }
                        if total > 0 && with_exit == 0 {
                            info!(
                                "Houses XML has no `exit_x`/`exit_y`/`exit_z` attrs; \
                                 all houses fall back to town temple as before."
                            );
                        }
                    }
                    Err(e) => tracing::warn!(
                        "Failed to parse houses XML at {}: {}",
                        path.display(),
                        e
                    ),
                },
                None => tracing::warn!(
                    "No houses XML found in any of: {:?} — exit_pos will fall back to town temple",
                    candidate_xml_paths
                        .iter()
                        .map(|p| p.display().to_string())
                        .collect::<Vec<_>>()
                ),
            }
        }
        (Err(e), _) => tracing::warn!("Failed to load houses: {}", e),
        (_, Err(e)) => tracing::warn!("Failed to load house access lists: {}", e),
    }

    // ── Phase 5: Dry run check ──────────────────────────────────
    if args.dry_run {
        info!("Dry run mode — all systems initialized, exiting");
        return Ok(());
    }

    // ── Phase 6: Start game tick loop (GameWorld owned by tick thread) ──
    let (shutdown_tx, shutdown_rx) = tokio::sync::mpsc::channel(1);
    let scheduler_tick = scheduler.clone();
    let metrics_tick = metrics.clone();

    let tick_handle = std::thread::Builder::new()
        .name("game-tick".into())
        .spawn(move || {
            open_tibia_rust::game::tick::run_tick_loop(
                world, // ownership movido para tick thread — sem Arc/Mutex
                scheduler_tick,
                metrics_tick,
                shutdown_rx,
            );
        })?;

    info!("Game tick loop started on dedicated thread (owns GameWorld)");

    // ── Phase 7a: Start status protocol listener (port 7171) ────
    open_tibia_rust::server::protocol::status::init_start_time();
    let status_addr = format!("{}:{}", config.ip, config.status_port);
    let status_config = config.clone();
    let status_listener = tokio::spawn(async move {
        let listener = match tokio::net::TcpListener::bind(&status_addr).await {
            Ok(l) => l,
            Err(e) => {
                tracing::warn!(
                    "Failed to bind status port {}: {} (status protocol disabled)",
                    status_addr,
                    e
                );
                return;
            }
        };
        info!("Status protocol listening on {}", status_addr);

        loop {
            match listener.accept().await {
                Ok((stream, addr)) => {
                    let cfg = status_config.clone();
                    tokio::spawn(async move {
                        open_tibia_rust::server::protocol::status::handle_status(stream, addr, &cfg).await;
                    });
                }
                Err(e) => {
                    tracing::warn!("Status accept error: {}", e);
                }
            }
        }
    });

    // ── Phase 7b: Start TCP game listener (tokio) ───────────────
    // Login is handled externally by Znote AAC (PHP/HTTP).
    // The OTClient POSTs to login.php which returns session + game server IP:port.
    // We only need the game protocol listener on port 7172.
    let game_addr = format!("{}:{}", config.ip, config.game_port);

    let rsa_game = rsa.clone();
    let map_for_listener = shared_map.clone();
    let game_listener = tokio::spawn(async move {
        let listener = match tokio::net::TcpListener::bind(&game_addr).await {
            Ok(l) => l,
            Err(e) => {
                tracing::error!("Failed to bind game port {}: {}", game_addr, e);
                return;
            }
        };
        info!("Game server listening on {}", game_addr);

        loop {
            match listener.accept().await {
                Ok((stream, addr)) => {
                    // Disable Nagle (small interactive packets) — same as
                    // server/tcp_listener.rs::start_listener. Without this
                    // every walk/look/cancel pays a 40-200ms coalesce hit.
                    if let Err(e) = stream.set_nodelay(true) {
                        tracing::warn!("Failed to set TCP_NODELAY on {}: {}", addr, e);
                    }
                    let rsa = rsa_game.clone();
                    let map = map_for_listener.clone();
                    let ws = world_sender.clone();
                    tokio::spawn(async move {
                        let mut conn = open_tibia_rust::server::connection::Connection::new(stream, addr);
                        match open_tibia_rust::server::protocol::game::handle_game_login(&mut conn, &rsa)
                            .await
                        {
                            Ok(login) => {
                                info!(
                                    "Player {} connected from {} (account {}, player {})",
                                    login.character_name, addr, login.account_id, login.player_id
                                );
                                if let Err(e) = open_tibia_rust::server::protocol::game_loop::run_game_loop(
                                    &mut conn,
                                    &login.character_name,
                                    &map,
                                    ws,
                                    login.operating_system,
                                )
                                .await
                                {
                                    tracing::debug!(
                                        "Game loop error for {}: {}",
                                        login.character_name,
                                        e
                                    );
                                }
                            }
                            Err(e) => {
                                tracing::debug!("Game login error from {}: {}", addr, e);
                            }
                        }
                        // Explicit shutdown of the TCP write half. On Windows,
                        // simply dropping a `TcpStream` does NOT call
                        // `shutdown(SD_BOTH)`; the kernel then keeps the
                        // socket in CLOSE_WAIT until the process exits.
                        // After ~hundreds of sequential logins this exhausts
                        // the per-process handle table on the OT host —
                        // exactly the symptom reported on cross-val
                        // replay_all.py at iteration ~100. Calling
                        // `conn.close()` here is idempotent (Connection
                        // tracks its own state) and ensures the FIN is
                        // sent immediately on every error/normal exit
                        // path of the spawned task.
                        conn.close().await;
                    });
                }
                Err(e) => {
                    tracing::warn!("Accept error: {}", e);
                    // Defensive backoff on accept errors (e.g. EMFILE — too
                    // many open files): a tight `accept()` loop on EMFILE
                    // burns 100% CPU and starves the rest of the runtime.
                    // 100ms is enough to let the kernel recover handles
                    // without noticeably delaying legitimate connections
                    // (which arrive at most a few per second).
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
            }
        }
    });

    info!("Server startup complete — accepting connections");

    // ── Wait for shutdown (Ctrl+C) ──────────────────────────────
    tokio::signal::ctrl_c().await?;
    info!("Shutdown signal received...");

    // Signal game tick loop to stop
    let _ = shutdown_tx.send(()).await;

    // Wait for game tick thread
    let _ = tick_handle.join();

    // Abort listeners
    game_listener.abort();
    status_listener.abort();

    info!("Server shutdown complete");
    Ok(())
}
