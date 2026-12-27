//! test_harness — record golden traces from Canary, replay against Rust.
//!
//! Usage:
//!   test_harness record --script scripts/door_crash.yaml --output goldens/door_crash.golden \
//!       --login-url http://127.0.0.1:7777/login.php --game-port 7175 \
//!       --account god@example.com --password pw --character "GOD Summer"
//!
//!   test_harness replay --script scripts/door_crash.yaml --golden goldens/door_crash.golden \
//!       --login-url http://127.0.0.1/login.php --game-port 7173 \
//!       --account god@example.com --password pw --character "GOD Summer"

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use clap::{Args, Parser, Subcommand};
use tracing::{error, info, warn};

use test_harness::action::{
    Action, ActorSpec, SayChannel, Script, ScriptStep, DEFAULT_ACTOR_ID,
};
use test_harness::connection::{Connection, ServerConfig, ServerPacket};
use test_harness::diff::{diff, format_report, DiffResult, NormalizedStream};
use test_harness::golden::{
    ActorLoginBurst, Golden, GoldenActionRecord, GoldenPacket,
};

/// Sentinel mapping (applies to both single-conn and multi-conn scripts):
///
/// - `900001` — on single-conn cases: cid captured from
///   `/test_spawn_rat_near` (legacy back-compat); on multi-conn cases:
///   cid of the 1st declared actor (leader/buyer) from `/test_whoami`.
/// - `900002` — cid of the 2nd declared actor (invitee/seller).
/// - `900003` — cid of the 3rd declared actor (rare).
/// - `900100` — cid of the spawned monster, explicit.
const SENTINEL_ACTOR_1: u32 = 900001;
const SENTINEL_ACTOR_2: u32 = 900002;
const SENTINEL_ACTOR_3: u32 = 900003;
const SENTINEL_SPAWN: u32 = 900100;

// =============================================================================
// Connection pool
// =============================================================================

/// Wrapper that owns one connection per actor. In legacy mode there is a
/// single entry keyed by `DEFAULT_ACTOR_ID`.
struct ConnectionPool {
    /// Insertion order — first entry is the "default" actor when an action
    /// omits the `actor:` field.
    order: Vec<String>,
    conns: HashMap<String, Connection>,
}

impl ConnectionPool {
    fn new() -> Self {
        Self { order: Vec::new(), conns: HashMap::new() }
    }

    fn insert(&mut self, id: String, conn: Connection) {
        if !self.conns.contains_key(&id) {
            self.order.push(id.clone());
        }
        self.conns.insert(id, conn);
    }

    fn get_mut(&mut self, id: &str) -> Result<&mut Connection> {
        self.conns
            .get_mut(id)
            .ok_or_else(|| anyhow!("no connection for actor '{}'", id))
    }

    fn first_id(&self) -> Option<&str> {
        self.order.first().map(|s| s.as_str())
    }

    fn ids(&self) -> impl Iterator<Item = &str> {
        self.order.iter().map(|s| s.as_str())
    }
}

/// Send the `/test_teleport x,y,z` talkaction and drop the response packets.
/// Used as a bootstrap step when `Script::start_at` is set, so every case
/// runs from a deterministic character position regardless of where the
/// previous case left the char.
async fn bootstrap_start_at(
    conn: &mut Connection,
    pos: [u16; 3],
    quiet: Duration,
) -> Result<()> {
    let teleport = Action::Say {
        channel: Some(SayChannel::Name("local".to_string())),
        target: None,
        text: format!("/test_teleport {},{},{}", pos[0], pos[1], pos[2]),
    };
    let payload = teleport
        .to_payload()?
        .ok_or_else(|| anyhow::anyhow!("bootstrap teleport produced no payload"))?;
    conn.send_raw(&payload)
        .await
        .context("send bootstrap /test_teleport")?;
    // Drain whatever the server sent in response (full map redraw + magic
    // effects + echoed say) — none of that is diffed.
    let drained = conn.drain_packets(quiet).await?;
    info!(
        "start_at bootstrap: teleport -> ({}, {}, {}), drained {} packets",
        pos[0], pos[1], pos[2], drained.len()
    );

    // Clean up monsters left behind by previous tests. Without this,
    // lingering monster AI generates continuous 0x6D/0x83 packets that
    // prevent drain_packets from quiescing in subsequent actions.
    let cleanup = Action::Say {
        channel: Some(SayChannel::Name("local".to_string())),
        target: None,
        text: "/test_cleanup_monsters 15".to_string(),
    };
    if let Some(payload) = cleanup.to_payload()? {
        conn.send_raw(&payload).await.context("send bootstrap /test_cleanup_monsters")?;
        let drained = conn.drain_packets(quiet).await?;
        info!("start_at bootstrap: cleanup monsters, drained {} packets", drained.len());
    }

    Ok(())
}

#[derive(Debug, Parser)]
#[command(name = "test_harness", about = "Record goldens from Canary, replay against Rust")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Connect to a server, execute a script, save captured packets as a golden file.
    /// Typically run against Canary C++ (the oracle).
    Record(RecordArgs),

    /// Connect to a server, execute a script, diff each action against a golden file.
    /// Typically run against the Rust server under test.
    Replay(ReplayArgs),
}

#[derive(Debug, Parser)]
struct RecordArgs {
    #[arg(short, long)]
    script: PathBuf,

    #[arg(short, long)]
    output: PathBuf,

    #[arg(long)]
    json_debug: bool,

    #[arg(long, default_value = "canary")]
    server_label: String,

    #[command(flatten)]
    server: ServerArgs,

    #[arg(long, default_value = "400")]
    quiet_ms: u64,

    #[arg(long, default_value = "2000")]
    login_drain_ms: u64,
}

#[derive(Debug, Parser)]
struct ReplayArgs {
    #[arg(short, long)]
    script: PathBuf,

    #[arg(short, long)]
    golden: PathBuf,

    #[arg(long, default_value = "rust")]
    server_label: String,

    #[command(flatten)]
    server: ServerArgs,

    #[arg(long, default_value = "400")]
    quiet_ms: u64,

    #[arg(long, default_value = "2000")]
    login_drain_ms: u64,

    #[arg(long)]
    continue_on_diff: bool,

    /// Absolute max wall-clock for the entire replay (HTTP login → final
    /// diff). If exceeded, the process exits with rc=3 (WALL_CLOCK_TIMEOUT).
    ///
    /// Why: on Windows, `subprocess.run(timeout=...)` in `replay_all.py`
    /// can leave the spawned harness running when the parent process is
    /// killed via TerminateProcess. That zombie continues to hold a TCP
    /// connection open, triggering "Duplicate login detected" on the
    /// NEXT case and cascading false-negative DIVERGEs/ERRORs (the
    /// server kicks the NEW session mid-action).
    ///
    /// Defaulting to 45s — comfortably above any real case runtime
    /// (~20s worst case) and below the cross-val script's 60s timeout.
    #[arg(long, default_value = "45000")]
    max_run_ms: u64,
}

#[derive(Debug, Args)]
struct ServerArgs {
    #[arg(long)]
    login_url: String,

    #[arg(long, default_value = "127.0.0.1")]
    game_host: String,

    #[arg(long)]
    game_port: u16,

    #[arg(long)]
    account: String,

    #[arg(long)]
    password: String,

    /// Character name. Optional — if the YAML script has a `character:` field,
    /// it overrides this. Must be set if the script doesn't specify one.
    #[arg(long, default_value = "")]
    character: String,
}

impl ServerArgs {
    fn to_config(&self, label: &str) -> ServerConfig {
        ServerConfig {
            label: label.to_string(),
            login_url: self.login_url.clone(),
            game_host: self.game_host.clone(),
            game_port: self.game_port,
            account_name: self.account.clone(),
            password: self.password.clone(),
            character_name: self.character.clone(),
            ..Default::default()
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();
    match cli.command {
        Command::Record(args) => run_record(args).await,
        Command::Replay(args) => {
            // Wrap replay in a hard wall-clock timeout so the harness
            // self-terminates instead of relying on the caller
            // (replay_all.py / subprocess.run(timeout=...)) to kill it.
            // On Windows, parent-driven kills can leave the child alive;
            // a zombie harness holding a TCP connection triggers
            // "Duplicate login detected" on the NEXT case and cascades
            // false-negative DIVERGEs/ERRORs. See ReplayArgs::max_run_ms.
            let max_run = Duration::from_millis(args.max_run_ms);
            match tokio::time::timeout(max_run, run_replay(args)).await {
                Ok(res) => res,
                Err(_) => {
                    error!(
                        "replay wall-clock timeout ({}ms) exceeded — exiting \
                         with rc=3 to avoid leaking this process into the next \
                         cross-val case",
                        max_run.as_millis()
                    );
                    std::process::exit(3);
                }
            }
        }
    }
}

// =============================================================================
// Actor resolution
// =============================================================================

/// Build the list of actors to log in for a script, combining YAML and CLI
/// flags. In legacy mode (no `actors:` in the YAML), produces a single
/// actor with id `DEFAULT_ACTOR_ID`.
fn resolve_actors(script: &Script, base: &ServerConfig) -> Vec<(String, ServerConfig)> {
    if script.actors.is_empty() {
        // Legacy single-conn — use top-level `character:` when present.
        let mut cfg = base.clone();
        if let Some(ref c) = script.character {
            cfg.character_name = c.clone();
        }
        return vec![(DEFAULT_ACTOR_ID.to_string(), cfg)];
    }

    // Multi-actor path. Top-level `character:` is ignored; warn if both set.
    if script.character.is_some() {
        warn!(
            "script '{}' declares both top-level `character:` and `actors:`; \
            `actors:` wins",
            script.name
        );
    }

    let mut out = Vec::with_capacity(script.actors.len());
    for ActorSpec { id, character, account, password } in &script.actors {
        let mut cfg = base.clone();
        cfg.character_name = character.clone();
        if let Some(acc) = account {
            cfg.account_name = acc.clone();
        }
        if let Some(pw) = password {
            cfg.password = pw.clone();
        }
        // Label each actor distinctly for log readability.
        cfg.label = format!("{}:{}", base.label, id);
        out.push((id.clone(), cfg));
    }
    out
}

// =============================================================================
// Dynamic creature_id capture
// =============================================================================

/// Scan server response packets for a `<MARKER><decimal>` text message
/// (opcode 0xB4 — sendCancelMessage / status console).
///
/// Packet layout: `B4 <u8 msg_type> <u16le string_len> <string bytes>`.
fn scan_cid_marker(packets: &[ServerPacket], marker: &[u8]) -> Option<u32> {
    for pkt in packets {
        if pkt.bytes.len() < 4 || pkt.bytes[0] != 0xB4 {
            continue;
        }
        let str_len = u16::from_le_bytes([pkt.bytes[2], pkt.bytes[3]]) as usize;
        if pkt.bytes.len() < 4 + str_len {
            continue;
        }
        let text = &pkt.bytes[4..4 + str_len];
        if let Some(offset) = text
            .windows(marker.len())
            .position(|w| w == marker)
        {
            let after = &text[offset + marker.len()..];
            let digits: String = after
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .map(|b| *b as char)
                .collect();
            if let Ok(cid) = digits.parse::<u32>() {
                return Some(cid);
            }
        }
    }
    None
}

/// Convenience wrapper: scan for `SPAWNED_CID:<n>` (from `/test_spawn_rat_near`).
fn scan_spawned_cid(packets: &[ServerPacket]) -> Option<u32> {
    scan_cid_marker(packets, b"SPAWNED_CID:")
}

/// Convenience wrapper: scan for `MY_CID:<n>` (from `/test_whoami`).
fn scan_my_cid(packets: &[ServerPacket]) -> Option<u32> {
    scan_cid_marker(packets, b"MY_CID:")
}

/// Send `/test_whoami` on the given connection, drain the response, and
/// return the player's runtime creature_id.
async fn capture_actor_cid(
    conn: &mut Connection,
    quiet: Duration,
) -> Result<u32> {
    let whoami = Action::Say {
        channel: Some(SayChannel::Name("local".to_string())),
        target: None,
        text: "/test_whoami".to_string(),
    };
    let payload = whoami
        .to_payload()?
        .ok_or_else(|| anyhow!("/test_whoami produced no payload"))?;
    conn.send_raw(&payload)
        .await
        .context("send /test_whoami")?;
    let packets = conn.drain_packets(quiet).await?;
    scan_my_cid(&packets)
        .ok_or_else(|| anyhow!("/test_whoami response missing MY_CID marker ({} packets drained)", packets.len()))
}

/// Build `actor_cids: HashMap<String, u32>` by running `/test_whoami` on
/// each connection in pool insertion order. Returns an empty map if the
/// script is single-actor (single-conn cases don't need cross-actor
/// resolution — they keep using the spawned-cid path).
async fn capture_actor_cids(
    pool: &mut ConnectionPool,
    script: &Script,
    quiet: Duration,
) -> Result<HashMap<String, u32>> {
    let mut map = HashMap::new();
    if !script.is_multi_actor() {
        return Ok(map);
    }
    let ids: Vec<String> = pool.ids().map(|s| s.to_string()).collect();
    for id in ids {
        let conn = pool.get_mut(&id)?;
        match capture_actor_cid(conn, quiet).await {
            Ok(cid) => {
                info!("[{}] /test_whoami -> cid={}", id, cid);
                map.insert(id, cid);
            }
            Err(e) => {
                // Fail loud: the caller relies on the map to resolve
                // sentinels; silent failure produces garbled payloads.
                return Err(e.context(format!("capture_actor_cid for actor '{}'", id)));
            }
        }
    }
    Ok(map)
}

/// Lookup table of sentinel creature_id -> real captured creature_id.
///
/// Built by [`build_cid_resolver`] from:
///   * `actor_cids` (from `/test_whoami`, populated on multi-conn bootstrap)
///   * `spawned_cid` (from `/test_spawn_rat_near`, populated at runtime)
///
/// Sentinel convention:
///   * `900001` -> 1st actor's cid (or spawned_cid on single-conn scripts)
///   * `900002` -> 2nd actor's cid
///   * `900003` -> 3rd actor's cid
///   * `900100` -> spawned_cid (monsters, explicit)
type CidResolver = HashMap<u32, u32>;

/// Build a sentinel-to-cid resolver by combining actor cids (from
/// /test_whoami) with the spawned-cid runtime capture.
fn build_cid_resolver(
    script: &Script,
    actor_cids: &HashMap<String, u32>,
    spawned_cid: Option<u32>,
) -> CidResolver {
    let mut resolver = HashMap::new();

    // Multi-conn: 900001/900002/900003 -> actor cids in declaration order.
    if script.is_multi_actor() {
        for (idx, spec) in script.actors.iter().enumerate() {
            if let Some(&cid) = actor_cids.get(&spec.id) {
                let sentinel = match idx {
                    0 => SENTINEL_ACTOR_1,
                    1 => SENTINEL_ACTOR_2,
                    2 => SENTINEL_ACTOR_3,
                    _ => continue, // no sentinel reserved for 4+
                };
                resolver.insert(sentinel, cid);
            }
        }
    }

    // Spawned monster (explicit sentinel).
    if let Some(cid) = spawned_cid {
        resolver.insert(SENTINEL_SPAWN, cid);
        // Single-conn back-compat: also bind SENTINEL_ACTOR_1 to the
        // spawned cid UNLESS multi-conn has already claimed it for actor 1.
        if !script.is_multi_actor() {
            resolver.insert(SENTINEL_ACTOR_1, cid);
        }
    }

    resolver
}

/// Clone an action, replacing any sentinel creature_id with the real
/// captured creature_id from `resolver`. Returns a new action with the
/// substituted ids (or the original if no substitution applies).
fn resolve_action_creature_id(act: &Action, resolver: &CidResolver) -> Action {
    if resolver.is_empty() {
        return act.clone();
    }
    // Helper: substitute if key present, else pass through.
    let sub = |cid: u32| -> u32 { resolver.get(&cid).copied().unwrap_or(cid) };

    match act {
        Action::Attack { creature_id } => {
            Action::Attack { creature_id: sub(*creature_id) }
        }
        Action::Follow { creature_id } => {
            Action::Follow { creature_id: sub(*creature_id) }
        }
        Action::PartyInvite { creature_id } => {
            Action::PartyInvite { creature_id: sub(*creature_id) }
        }
        Action::PartyJoin { creature_id } => {
            Action::PartyJoin { creature_id: sub(*creature_id) }
        }
        Action::PartyRevoke { creature_id } => {
            Action::PartyRevoke { creature_id: sub(*creature_id) }
        }
        Action::PartyPassLeadership { creature_id } => {
            Action::PartyPassLeadership { creature_id: sub(*creature_id) }
        }
        Action::TradeRequest { pos, sprite_id, stack_pos, target_creature_id } => {
            Action::TradeRequest {
                pos: *pos,
                sprite_id: *sprite_id,
                stack_pos: *stack_pos,
                target_creature_id: sub(*target_creature_id),
            }
        }
        Action::LookInBattleList { creature_id: Some(cid), target } => {
            Action::LookInBattleList {
                creature_id: Some(sub(*cid)),
                target: target.clone(),
            }
        }
        _ => act.clone(),
    }
}

/// `""` and `DEFAULT_ACTOR_ID` are interchangeable for matching purposes —
/// legacy goldens left the field empty, new writers use `"default"`. This
/// lets a V2 harness replay a V1 golden without spurious mismatches.
fn normalize_actor_id(raw: &str) -> &str {
    if raw.is_empty() {
        DEFAULT_ACTOR_ID
    } else {
        raw
    }
}

// =============================================================================
// Record mode
// =============================================================================

async fn run_record(args: RecordArgs) -> Result<()> {
    let script = load_script(&args.script)?;
    info!(
        "record: script={} actors={} actions={}",
        script.name,
        if script.actors.is_empty() { 1 } else { script.actors.len() },
        script.actions.len()
    );

    let base_cfg = args.server.to_config(&args.server_label);
    let actors = resolve_actors(&script, &base_cfg);

    let mut pool = ConnectionPool::new();
    for (id, cfg) in &actors {
        info!(
            "[{}] connecting to {}:{} as '{}'",
            id, cfg.game_host, cfg.game_port, cfg.character_name
        );
        let conn = Connection::connect(cfg)
            .await
            .with_context(|| format!("connect actor '{}'", id))?;
        pool.insert(id.clone(), conn);
    }

    let mut golden = Golden::new(&script.name, &args.server_label);

    // Drain per-actor login bursts.
    for id in pool.ids().map(|s| s.to_string()).collect::<Vec<_>>() {
        let conn = pool.get_mut(&id)?;
        let login_packets = conn
            .drain_packets(Duration::from_millis(args.login_drain_ms))
            .await
            .with_context(|| format!("drain login burst for actor '{}'", id))?;
        info!("[{}] login burst: {} packets", id, login_packets.len());
        let pkts: Vec<GoldenPacket> = login_packets.iter().map(GoldenPacket::from).collect();
        // Mirror the first actor's burst into the legacy field so older
        // tooling still sees something meaningful.
        if golden.login_burst.is_empty() {
            golden.login_burst = pkts.clone();
        }
        golden.login_burst_by_actor.push(ActorLoginBurst {
            actor: id.clone(),
            packets: pkts,
        });
    }

    let quiet = Duration::from_millis(args.quiet_ms);

    // Multi-conn: /test_whoami on each actor to learn their runtime cids
    // BEFORE bootstrap_start_at (teleport drains packets that could
    // otherwise contain the MY_CID marker and confuse the capture).
    let actor_cids = capture_actor_cids(&mut pool, &script, quiet).await?;

    // Bootstrap start_at: only applies to the first actor.
    if let Some(pos) = script.start_at {
        let first_id = pool
            .first_id()
            .ok_or_else(|| anyhow!("no actors in pool"))?
            .to_string();
        let conn = pool.get_mut(&first_id)?;
        bootstrap_start_at(conn, pos, quiet).await?;
    }

    // Runtime state for dynamic creature_id capture from /test_spawn_rat_near.
    let mut spawned_cid: Option<u32> = None;

    for (idx, step) in script.actions.iter().enumerate() {
        let actor_id = script.resolve_actor(step).to_string();
        let act = &step.action;

        // Use the YAML description (pre-resolution) as stable matching key.
        // This stays "Attack(cid=900001)" regardless of runtime creature_id.
        let match_desc = act.describe();

        // Resolve placeholder creature_ids before serializing.
        let resolver = build_cid_resolver(&script, &actor_cids, spawned_cid);
        let resolved = resolve_action_creature_id(act, &resolver);
        let resolved_desc = resolved.describe();
        info!("[{:03}] [{}] {}", idx, actor_id, resolved_desc);

        if let Action::Wait { ms } = &resolved {
            tokio::time::sleep(Duration::from_millis(*ms)).await;
            continue;
        }

        let payload = match resolved.to_payload()? {
            Some(p) => p,
            None => continue,
        };

        let conn = pool.get_mut(&actor_id)?;
        conn.send_raw(&payload)
            .await
            .with_context(|| format!("send action {} (actor {})", idx, actor_id))?;
        let packets: Vec<ServerPacket> = conn.drain_packets(quiet).await?;
        info!("       captured {} packets", packets.len());

        // Scan for SPAWNED_CID in response (from /test_spawn_rat_near).
        if let Some(cid) = scan_spawned_cid(&packets) {
            info!("       >>> captured creature_id={} from spawn response", cid);
            spawned_cid = Some(cid);
        }

        golden.actions.push(GoldenActionRecord {
            index: idx as u32,
            description: match_desc,
            actor: actor_id,
            sent_payload: payload,
            response_packets: packets.iter().map(GoldenPacket::from).collect(),
        });
    }

    golden
        .save(&args.output)
        .with_context(|| format!("save golden {}", args.output.display()))?;
    info!("saved golden: {}", args.output.display());
    if args.json_debug {
        golden.save_json_debug(&args.output)?;
        info!("saved JSON debug view");
    }
    Ok(())
}

// =============================================================================
// Replay mode
// =============================================================================

async fn run_replay(args: ReplayArgs) -> Result<()> {
    let script = load_script(&args.script)?;
    let golden = Golden::load(&args.golden)
        .with_context(|| format!("load golden {}", args.golden.display()))?;

    if golden.script_name != script.name {
        warn!(
            "golden was recorded for script '{}' but replaying '{}'",
            golden.script_name, script.name
        );
    }

    info!(
        "replay: script={} actions={} golden_actions={}",
        script.name,
        script.actions.len(),
        golden.actions.len()
    );

    let base_cfg = args.server.to_config(&args.server_label);
    let actors = resolve_actors(&script, &base_cfg);

    let mut pool = ConnectionPool::new();
    for (id, cfg) in &actors {
        info!(
            "[{}] connecting to {}:{} as '{}'",
            id, cfg.game_host, cfg.game_port, cfg.character_name
        );
        let conn = Connection::connect(cfg)
            .await
            .with_context(|| format!("connect actor '{}'", id))?;
        pool.insert(id.clone(), conn);
    }

    // Drain per-actor login bursts (not diffed).
    for id in pool.ids().map(|s| s.to_string()).collect::<Vec<_>>() {
        let conn = pool.get_mut(&id)?;
        let login_packets = conn
            .drain_packets(Duration::from_millis(args.login_drain_ms))
            .await?;
        info!(
            "[{}] login drained: {} packets (not diffed)",
            id,
            login_packets.len()
        );
    }

    let quiet = Duration::from_millis(args.quiet_ms);

    // Multi-conn: /test_whoami on each actor BEFORE bootstrap_start_at so
    // the teleport drain doesn't swallow the MY_CID status messages.
    let actor_cids = capture_actor_cids(&mut pool, &script, quiet).await?;

    if let Some(pos) = script.start_at {
        let first_id = pool
            .first_id()
            .ok_or_else(|| anyhow!("no actors in pool"))?
            .to_string();
        let conn = pool.get_mut(&first_id)?;
        bootstrap_start_at(conn, pos, quiet).await?;
    }

    let mut total_divergences = 0usize;

    // Runtime state for dynamic creature_id capture from /test_spawn_rat_near.
    let mut spawned_cid: Option<u32> = None;

    // Track which golden actions have already been consumed during replay so
    // that YAMLs with REPEATED actions (e.g. two PartyInvite(cid=900002) calls
    // in multi_conn/02 — invite, leave, re-invite) match the Nth golden entry
    // on the Nth occurrence rather than always re-matching the first one.
    // Keyed by golden action index. Without this guard the diff for the 2nd
    // invite would compare against the 1st invite's golden burst, which is
    // the wrong canary baseline (sessao 34).
    let mut golden_used: std::collections::HashSet<usize> = std::collections::HashSet::new();

    for (idx, step) in script.actions.iter().enumerate() {
        let actor_id = script.resolve_actor(step).to_string();
        let act = &step.action;

        // Use the YAML description (pre-resolution) as stable matching key.
        let match_desc = act.describe();

        // Resolve placeholder creature_ids before serializing.
        let resolver = build_cid_resolver(&script, &actor_cids, spawned_cid);
        let resolved = resolve_action_creature_id(act, &resolver);
        let resolved_desc = resolved.describe();
        info!("[{:03}] [{}] {}", idx, actor_id, resolved_desc);

        if let Action::Wait { ms } = &resolved {
            tokio::time::sleep(Duration::from_millis(*ms)).await;
            continue;
        }

        let payload = match resolved.to_payload()? {
            Some(p) => p,
            None => continue,
        };

        let conn = pool.get_mut(&actor_id)?;
        conn.send_raw(&payload).await?;
        let packets: Vec<ServerPacket> = conn.drain_packets(quiet).await?;

        // Scan for SPAWNED_CID in response (from /test_spawn_rat_near).
        if let Some(cid) = scan_spawned_cid(&packets) {
            info!("       >>> captured creature_id={} from spawn response", cid);
            spawned_cid = Some(cid);
        }

        // Match golden action by (actor, description). `""` from V1 goldens is
        // treated as DEFAULT_ACTOR_ID so legacy goldens keep replaying cleanly.
        // For repeated actions, advance to the next unused golden entry — this
        // is what enables multi_conn/02's invite→leave→re-invite cycle to diff
        // against the second PartyInvite golden, not the first.
        let wanted_actor = normalize_actor_id(&actor_id);
        let golden_record_idx = golden
            .actions
            .iter()
            .enumerate()
            .find(|(gi, g)| {
                !golden_used.contains(gi)
                    && g.description == match_desc
                    && normalize_actor_id(&g.actor) == wanted_actor
            })
            .map(|(gi, _)| gi);
        let golden_record = match golden_record_idx {
            Some(gi) => {
                golden_used.insert(gi);
                &golden.actions[gi]
            }
            None => {
                info!(
                    "       skip (no golden entry matching '{}' for actor '{}') — {} packets drained",
                    match_desc,
                    actor_id,
                    packets.len()
                );
                continue;
            }
        };

        let rust_stream = NormalizedStream::from_packets(&packets);
        let canary_stream = stream_from_golden(&golden_record.response_packets);
        let result = diff(&canary_stream, &rust_stream);

        match result {
            DiffResult::Match => {
                info!(
                    "       match ✓  {} packets, {} bytes",
                    packets.len(),
                    rust_stream.bytes.len()
                );
            }
            _ => {
                total_divergences += 1;
                let report = format_report(&resolved_desc, &canary_stream, &rust_stream, &result);
                error!("\n{}", report);
                if !args.continue_on_diff {
                    error!("aborting at first divergence");
                    std::process::exit(2);
                }
            }
        }
    }

    if total_divergences == 0 {
        info!("✓ all {} actions matched golden", script.actions.len());
        Ok(())
    } else {
        warn!("✗ {} divergences detected", total_divergences);
        std::process::exit(2);
    }
}

// =============================================================================
// Helpers
// =============================================================================

fn load_script(path: &PathBuf) -> Result<Script> {
    let source = std::fs::read_to_string(path)
        .with_context(|| format!("reading script {}", path.display()))?;
    Script::from_yaml(&source).context("parsing script YAML")
}

/// Rebuild a NormalizedStream from a golden's recorded packets.
/// Per-packet field normalization was already done when the golden was recorded,
/// but we re-run the background-noise filter here so older goldens (recorded
/// before the filter existed) still replay cleanly against newer captures.
fn stream_from_golden(packets: &[GoldenPacket]) -> NormalizedStream {
    let mut synthetic = Vec::with_capacity(packets.len());
    for p in packets {
        synthetic.push(ServerPacket {
            bytes: p.bytes.clone(),
            recv_instant_ms: 0,
        });
    }
    NormalizedStream::from_packets(&synthetic)
}

// Re-export ScriptStep so lib consumers can still look it up if they want.
// (Prevents "unused import" warnings if we start depending on it elsewhere.)
#[allow(dead_code)]
fn _assert_step_ty(_: &ScriptStep) {}
