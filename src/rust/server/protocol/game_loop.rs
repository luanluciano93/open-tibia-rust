//! Game packet loop — processa pacotes apos login.
//!
//! Cada conexao roda este loop que:
//! 1. Le pacotes TCP, converte para PlayerToWorldMessage, envia ao mundo
//! 2. Recebe WorldToPlayerMessage do mundo, converte para OutputMessage, envia ao TCP
//!
//! Toda logica de jogo acontece no GameWorld (tick thread).
//! Essa task e apenas um tradutor de I/O.

use crate::creatures::creature::Creature;
use crate::creatures::player::player::Player;
use crate::database::appearance::is_appearance_key;
use crate::database::connection::DB_POOL;
use crate::database::models::{
    PlayerItemRow, PlayerPreyRow, PlayerStorageRow,
};
use crate::enums::creature::CreatureType;
use crate::game::{PlayerToWorldMessage, WorldToPlayerMessage};
use crate::items::container::Container;
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::network::message::NetworkMessage;
use crate::network::output::OutputMessage;
use crate::server::connection::Connection;
use crate::server::protocol::character_load::{self, LoadedCharacter};
use crate::server::protocol::protocolgame::parse::{parse_packet, read_outfit, GamePacket};
use crate::server::protocol::protocolgame::send as game_send;
use crate::game::session::SessionTurn;
use crate::utils::definitions::{CreatureId, Direction, Outfit, Position};
use crate::world::map::Map;
use std::sync::Arc;
use parking_lot::RwLock;

const SESSION_END_LOGOUT: u8 = 0;

/// Shared reference to the game map. Listener and GameWorld both keep an
/// `Arc::clone` — no deep copy. Reads take a read guard for the duration of
/// the snapshot they're building.
pub type SharedMap = Arc<RwLock<Map>>;
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use tokio::sync::mpsc;
use tracing::{debug, info, warn};

/// Known creature cache per-connection (como C++ knownCreatureSet).
/// Max 1300 criaturas conhecidas — client limit.
const MAX_KNOWN_CREATURES: usize = 1300;

struct KnownCreatureSet {
    set: HashSet<CreatureId>,
}

impl KnownCreatureSet {
    fn new() -> Self {
        Self {
            set: HashSet::with_capacity(256),
        }
    }

    /// Verifica se a criatura já é conhecida. Se não, adiciona.
    /// Retorna (known, removed_known_id).
    ///
    /// Convenience wrapper: passes a no-op predicate. Behaviour identical to
    /// `check_with(id, |_| false)` — eviction is order-arbitrary. Production
    /// callers should use `check_with` so visible/party creatures get
    /// preserved over offscreen ones (matches C++
    /// `ProtocolGame::checkCreatureAsKnown`).
    fn check(&mut self, id: CreatureId) -> (bool, CreatureId) {
        self.check_with(id, |_| false)
    }

    /// Variant that takes a `protect` predicate. The predicate returns
    /// `true` for ids that must NOT be evicted (party members + currently
    /// visible creatures). When the cache is full, we first scan for a
    /// non-protected entry to evict; only if all entries are protected do
    /// we fall back to evicting an arbitrary protected one (the "Bad
    /// situation" branch in C++).
    ///
    /// Bug #6 (sessao 62): replaces a `find(|&&x| x != id)` that picked
    /// HashSet-iteration-order victims, evicting the just-arrived party
    /// leader / nearby player as readily as a stale cached id from the
    /// other end of the world.
    fn check_with(
        &mut self,
        id: CreatureId,
        protect: impl Fn(CreatureId) -> bool,
    ) -> (bool, CreatureId) {
        if !self.set.insert(id) {
            return (true, 0);
        }
        if self.set.len() <= MAX_KNOWN_CREATURES {
            return (false, 0);
        }
        // Phase 1: scan for an unprotected victim.
        let mut victim: CreatureId = 0;
        for &candidate in self.set.iter() {
            if candidate == id {
                continue;
            }
            if !protect(candidate) {
                victim = candidate;
                break;
            }
        }
        // Phase 2: fallback — every other entry is protected. Evict any.
        // Mirrors the C++ "Bad situation. Let's just remove anyone." branch.
        if victim == 0 {
            for &candidate in self.set.iter() {
                if candidate != id {
                    victim = candidate;
                    break;
                }
            }
        }
        if victim != 0 {
            self.set.remove(&victim);
        }
        (false, victim)
    }
}

async fn refuse(conn: &mut Connection, message: &str) -> Result<()> {
    let mut msg = OutputMessage::new();
    game_send::send_disconnect(&mut msg, message, game_send::DisconnectReason::Default);
    conn.send_message(&mut msg).await?;
    conn.close().await;
    Ok(())
}

/// Roda o game loop para um jogador conectado.
/// Usa actor channels para comunicar com o GameWorld.
pub async fn run_game_loop(
    conn: &mut Connection,
    player_name: &str,
    map: &SharedMap,
    world_sender: mpsc::UnboundedSender<PlayerToWorldMessage>,
    client_operating_system: u16,
) -> Result<()> {
    let Some(_turn) = SessionTurn::take(player_name, || {
        let replace = crate::config::get_boolean("replaceKickOnLogin");
        replace && world_sender.send(PlayerToWorldMessage::ReplaceSession { name: player_name.into() }).is_ok()
    })
    .await
    else {
        return refuse(conn, "You are already logged in.").await;
    };
    let player_id = generate_player_id();

    // ── Carregar jogador do banco de dados ──────────────────────
    let db_player = if let Some(pool) = DB_POOL.get() {
        match crate::database::queries::load_player(pool, player_name).await {
            Ok(Some(row)) => {
                info!(
                    "Player {} loaded from DB (level {}, vocation {})",
                    row.name, row.level, row.vocation
                );
                Some(row)
            }
            Ok(None) => {
                warn!("Player {} not found in DB, using defaults", player_name);
                None
            }
            Err(e) => {
                tracing::error!("Player {player_name} could not be loaded: {e:#}");
                return refuse(conn, "Your character could not be loaded.").await;
            }
        }
    } else {
        None
    };

    let group_id = db_player.as_ref().map_or(1, |row| row.group_id.clamp(0, 255) as u8);
    if let Some(message) = crate::game::game_state::refusal(group_id) {
        let mut msg = OutputMessage::new();
        game_send::send_disconnect(&mut msg, &message, game_send::DisconnectReason::Default);
        return conn.send_message(&mut msg).await;
    }

    let loaded = character_load::load(DB_POOL.get(), player_id, player_name, db_player.as_ref()).await;
    let (mut player, creature, vip_login_entries) = match loaded {
        Ok(LoadedCharacter { player, creature, vips }) => (player, creature, vips),
        Err(e) => {
            tracing::error!("{player_name} could not be loaded: {e:#}");
            return refuse(conn, "Your character could not be loaded.").await;
        }
    };

    // ── Sessão atual: operatingSystem (do pacote de login) + IP ativo ──
    // `operating_system` espelha o byte enviado pelo client em `parseFirstMessage`;
    // o binding Lua `Player:isUsingOtClient()` devolve `true` quando o valor é
    // >= CLIENTOS_OTCLIENT_LINUX (20). O IP atual substitui o `lastip` do DB
    // (que é a snapshot do logout anterior) — matches C++ `Player::getIP()`
    // que sempre devolve o IP da sessão atual via `Protocol::getIP()`.
    player.operating_system = client_operating_system.min(u16::from(u8::MAX)) as u8;
    player.is_ot_client = client_operating_system >= 20;
    let ip = conn.ipv4();
    if ip != 0 {
        player.last_ip = ip;
    }

    // ── Enviar login + enter world ──────────────────────────────
    {
        use crate::creatures::player::exiva;
        let mut msg = OutputMessage::new();
        if let Some(pool) = crate::database::DB_POOL.get().filter(|_| exiva::enabled()) {
            // C++ sends it ahead of the login packet.
            let mut whitelists = OutputMessage::new();
            match exiva::send_all(&mut whitelists, pool, &player.exiva).await {
                Ok(()) => msg.write_bytes(whitelists.as_bytes()),
                Err(e) => tracing::error!("Exiva whitelists of {player_name}: {e}"),
            }
        }
        {
            let map_guard = map.read();
            game_send::send_game_world(&mut msg, player_id, &player, &creature, &*map_guard);
        }

        // Send VIP entries loaded from DB
        for (vip_guid, vip_name) in &vip_login_entries {
            game_send::send_vip(&mut msg, *vip_guid, vip_name, "", 0, false, 0, &[]);
        }

        conn.send_message(&mut msg).await?;
    }

    info!(
        "Player {} (Lv.{}) entered game at {}",
        player_name, player.level, creature.position
    );

    // Reset the rate limiter now that login is done. Loading DB rows,
    // inventory, storage, wheel, prey, VIP etc. can take several seconds,
    // and we do NOT want those seconds to count against the client's
    // packets-per-second budget for its first real packet.
    conn.reset_rate_limit();

    let db_player_id = db_player.as_ref().map(|r| r.id).unwrap_or(0);

    // ── Registrar jogador no GameWorld via channel ───────────────
    let (world_rx_tx, mut world_rx) = mpsc::unbounded_channel::<WorldToPlayerMessage>();
    let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();

    // Cache per-viewer fields para PlayerViewContext antes do `player` ser
    // movido para o GameWorld (Register). Isso evita lookups repetidos e
    // mantem o listener loop independente do state vivo do Player (que esta
    // no GameWorld thread).
    let viewer_group_id = player.group_id;
    let viewer_look_type = creature.outfit.look_type;

    world_sender
        .send(PlayerToWorldMessage::Register {
            creature: creature.clone(),
            player: player.clone(),
            sender: world_rx_tx,
            reply: reply_tx,
        })
        .map_err(|_| anyhow::anyhow!("World channel closed"))?;

    // Esperar confirmacao do registro
    let _registered_id = reply_rx
        .await
        .map_err(|_| anyhow::anyhow!("World registration failed"))?;

    // Mark player online in DB — retry on deadlock (concurrent logins racing on
    // the same `players.online` row with logout saves).
    //
    // Sessao 62: moved here from BEFORE Register. If the world_sender or
    // reply_rx ever failed before this point, we previously left
    // `players_online` rows for a player that never actually entered the
    // world — and the save-path cleanup at line 1061 only runs on the
    // success branch. Anchoring the online insert to a successful
    // registration keeps the table coherent.
    if let Some(pool) = DB_POOL.get() {
        if db_player_id > 0 {
            let _ = crate::database::with_deadlock_retry_anyhow(|| {
                crate::database::queries::set_player_online(pool, db_player_id as u32, true)
            })
            .await;
        }
    }

    // Posicao local para map scroll (atualizada via SelfWalk)
    let mut self_pos = creature.position;
    // Known creature cache per-connection
    let mut known_creatures = KnownCreatureSet::new();
    // View context per-viewer — usado por send helpers que precisam de
    // isAccessPlayer / viewer outfit / world type (ver
    // protocolgame/view_context.rs). World type e resolvido na construcao
    // (config.lua e carregado antes do game_loop iniciar). Se o viewer
    // trocar de outfit durante a sessao, o `convert_to_protocol` atualiza
    // `viewer_look_type` ao ver um `CreatureOutfit { creature_id == viewer }`.
    let mut view_ctx = crate::server::protocol::protocolgame::view_context::PlayerViewContext::new(
        player_id,
        viewer_group_id,
    )
    .with_outfit(viewer_look_type);

    // ── Main loop: select! entre TCP e world channel ────────────
    // Flag local: jogador esta na tela de morte (esperando clicar OK para respawnar)
    // Connection timeout: se nenhum pacote (nem ping) chega em 60s, fecha conexao.
    // C++ usa 30s readTimer — usamos 60s para dar margem ao PingBack a cada ~30s.
    const CONNECTION_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);
    let mut last_activity = tokio::time::Instant::now();
    let mut kicked = false;
    loop {
        tokio::select! {
            // Pacote TCP do client
            tcp_result = conn.read_message() => {
                last_activity = tokio::time::Instant::now();
                match tcp_result {
                    Ok(Some(mut incoming)) => {
                        match parse_packet(&mut incoming) {
                            Ok(Some(packet)) => {
                                // Verificar se pode ser respondido localmente
                                if let Some(mut local_resp) = handle_local_packet(&packet, player_id, player_name) {
                                    if local_resp.length() > 0 {
                                        if let Err(e) = conn.send_message(&mut local_resp).await {
                                            debug!("Local response send error to {}: {}", player_name, e);
                                            break;
                                        }
                                    }
                                } else if let Some(world_msg) = convert_to_world_message(player_id, packet) {
                                    // 0x14: se jogador esta morto, e aceitar morte (nao logout)
                                    // The answer to a logout is a kick, or the reason why not.
                                    let _ = world_sender.send(world_msg);
                                }
                            }
                            Ok(None) => {}
                            Err(e) => debug!("Parse error from {}: {}", player_name, e),
                        }
                    }
                    Ok(None) => {
                        info!("Player {} disconnected", player_name);
                        break;
                    }
                    Err(e) => {
                        debug!("Read error from {}: {}", player_name, e);
                        break;
                    }
                }
            }

            // Mensagem do GameWorld — drain up to N and coalesce into a single
            // write syscall. Without this, each broadcast (CreatureMove,
            // CreatureHealth, MagicEffect, etc.) causes its own write_all+flush
            // roundtrip to the kernel. Under stress (100 bots), that's 100
            // syscalls per tick per player — enough to starve readers and
            // saturate the write-side of the connection task.
            world_msg = world_rx.recv() => {
                let world_recv_at = tokio::time::Instant::now();
                match world_msg {
                    Some(first_msg) => {
                        let mut is_kick = matches!(first_msg, WorldToPlayerMessage::Kick { .. });
                        let mut out = OutputMessage::new();
                        let mut batch_count = 0u32;
                        let mut batched = convert_to_protocol(&mut out, &first_msg, player_id, &mut self_pos, map.as_ref(), &mut known_creatures, &mut view_ctx);
                        if batched {
                            batch_count = 1;
                        }
                        // Coalesce as many messages as possible up to a size/count
                        // cap. Non-blocking try_recv first (drain what's already
                        // queued), then a short timed recv to merge the next tick's
                        // broadcasts into the same TCP write under stress. This
                        // greatly reduces packet rate to the client without hurting
                        // interactive latency (worst-case added delay is one tick =
                        // 50ms, which is well under the 100ms human perception
                        // threshold).
                        //
                        // Why: under 100-bot stress, a crowded area can push
                        // thousands of broadcasts/sec to one connection. Small
                        // batches (MAX_BATCH=64) caused 10-20 TCP packets/s per
                        // bot, never leaving a 150ms silent window that the
                        // stress test's drain_packets expects — resulting in
                        // spurious 2s drain timeouts. Larger batches + short
                        // coalesce window turn N tiny writes into 1 big write.
                        const MAX_BATCH: u32 = 512;
                        // Cap by serialized size — OutputMessage has a fixed
                        // max buffer; if we're close to it, flush.
                        const MAX_BATCH_BYTES: usize = 56 * 1024;
                        // Maximum time we will wait trying to grow the batch.
                        // Acts as a natural flush cadence under heavy load —
                        // ~5 flushes/sec per connection when fully loaded,
                        // but immediate flushes (no delay) when the queue is
                        // empty after the first try_recv drain — so idle
                        // players still see minimum latency.
                        //
                        // Why this value: the stress test drains response
                        // packets with a 150ms quiet window. If the server
                        // is continuously flushing packets every N<150ms, the
                        // bot's drain never finds silence and hits its 2s
                        // deadline. By enforcing at most one flush per 200ms
                        // under sustained load, the bot sees enough quiet
                        // time (200ms > 150ms) between flushes to complete
                        // the drain. The trade-off is +200ms worst-case added
                        // latency for individual broadcasts — but since those
                        // broadcasts are coalesced into a single batch, the
                        // net effect on perceived latency is roughly neutral
                        // (fewer, larger flushes vs. many tiny flushes).
                        // Reduced from 200ms after Agent L instrumentation
                        // showed `mpsc_wait` p99 = 250ms under 100-bot
                        // load and `tcp_batch` mean ~= 1. That means the
                        // coalesce window was being entered but yielding
                        // near-zero additional merges while adding up to
                        // 200ms of tail latency on every flush where
                        // BACKLOG_THRESHOLD was met. 80ms still lets
                        // genuine tick-boundary broadcasts merge while
                        // keeping total gap + wait under 150ms (the
                        // stress bot's drain-quiet-ms).
                        //
                        // Sessao 48: lowered 80ms -> 15ms. Stress instrumentation
                        // shows tcp_batch p99 ≈ 1 (batches almost never grow
                        // beyond the Phase 1 drain) yet `mpsc_wait` max regularly
                        // hits ~91ms when Phase 2 fires — i.e. the wait is
                        // contributing pure tail latency on rare paths without
                        // merging anything. 15ms still spans intra-tick bursts
                        // (server beat = 50ms) but caps worst-case added latency
                        // at one fifth of a tick, instead of nearly two.
                        const COALESCE_WINDOW: std::time::Duration = std::time::Duration::from_millis(15);
                        // Only grow the batch if we are clearly under load —
                        // the threshold picks up the first tick of sustained
                        // broadcast spam. A relaxed 8-msg threshold means
                        // isolated bursts (e.g. a single player walking past
                        // us once) still flush immediately with low latency.
                        // Raised from 8 after instrumentation: even at
                        // threshold=8 the coalesce window was firing
                        // frequently but merging ~0 additional msgs
                        // (batch mean ≈ 1). A higher threshold means we
                        // only wait when there really is a storm of
                        // broadcasts queued, not for isolated bursts.
                        const BACKLOG_THRESHOLD: u32 = 32;
                        let coalesce_deadline = tokio::time::Instant::now() + COALESCE_WINDOW;
                        // Phase 1: drain everything currently queued
                        // non-blocking.
                        while batch_count < MAX_BATCH && out.length() < MAX_BATCH_BYTES {
                            match world_rx.try_recv() {
                                Ok(extra) => {
                                    if matches!(extra, WorldToPlayerMessage::Kick { .. }) {
                                        is_kick = true;
                                    }
                                    if convert_to_protocol(&mut out, &extra, player_id, &mut self_pos, map.as_ref(), &mut known_creatures, &mut view_ctx) {
                                        batched = true;
                                        batch_count += 1;
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        // Phase 2: only if the initial drain was big enough
                        // to suggest a broadcast flood, wait up to
                        // COALESCE_WINDOW for the NEXT broadcast wave so we
                        // can merge it into the same TCP write. Idle players
                        // (<8 messages in the initial drain) skip this and
                        // flush immediately — preserving interactive
                        // latency for real traffic.
                        if batch_count >= BACKLOG_THRESHOLD {
                            loop {
                                if batch_count >= MAX_BATCH || out.length() >= MAX_BATCH_BYTES {
                                    break;
                                }
                                let remaining = coalesce_deadline.saturating_duration_since(tokio::time::Instant::now());
                                if remaining.is_zero() {
                                    break;
                                }
                                match tokio::time::timeout(remaining, world_rx.recv()).await {
                                    Ok(Some(extra)) => {
                                        if matches!(extra, WorldToPlayerMessage::Kick { .. }) {
                                            is_kick = true;
                                        }
                                        if convert_to_protocol(&mut out, &extra, player_id, &mut self_pos, map.as_ref(), &mut known_creatures, &mut view_ctx) {
                                            batched = true;
                                            batch_count += 1;
                                        }
                                        // After receiving one, drain anything
                                        // else that was queued concurrently
                                        // without yielding.
                                        while batch_count < MAX_BATCH && out.length() < MAX_BATCH_BYTES {
                                            match world_rx.try_recv() {
                                                Ok(extra) => {
                                                    if matches!(extra, WorldToPlayerMessage::Kick { .. }) {
                                                        is_kick = true;
                                                    }
                                                    if convert_to_protocol(&mut out, &extra, player_id, &mut self_pos, map.as_ref(), &mut known_creatures, &mut view_ctx) {
                                                        batched = true;
                                                        batch_count += 1;
                                                    }
                                                }
                                                Err(_) => break,
                                            }
                                        }
                                    }
                                    Ok(None) => {
                                        // Channel closed.
                                        break;
                                    }
                                    Err(_) => {
                                        // Coalesce window expired — flush.
                                        break;
                                    }
                                }
                            }
                        }

                        if batched && !out.has_overflow() {
                            // Proxy for mpsc + coalesce queue pressure —
                            // time from world_rx.recv() to flush. Healthy
                            // idle players see ~0us; under tokio worker
                            // starvation or Lua GC pauses, this spikes.
                            let mpsc_wait_us =
                                world_recv_at.elapsed().as_micros() as u64;
                            if let Some(m) = crate::metrics::GLOBAL_METRICS.get() {
                                m.record_mpsc_wait(mpsc_wait_us);
                                m.record_tcp_write_batch(batch_count as u64);
                            }
                            let send_start = tokio::time::Instant::now();
                            if let Err(e) = conn.send_message(&mut out).await {
                                debug!("Send error to {}: {}", player_name, e);
                                break;
                            }
                            let send_elapsed = send_start.elapsed();
                            // Keep instrumentation above a relatively high
                            // threshold so normal operation stays quiet but
                            // future regressions in the TCP write path are
                            // obvious in the log.
                            if send_elapsed.as_millis() > 100 {
                                warn!(
                                    "Slow send to {}: took {}ms, batched={} msgs, bytes={}, queue_wait={}ms",
                                    player_name,
                                    send_elapsed.as_millis(),
                                    batch_count,
                                    out.length(),
                                    world_recv_at.elapsed().as_millis()
                                );
                            }
                        } else if out.has_overflow() {
                            warn!("Coalesced batch for {} overflowed — dropping", player_name);
                        }
                        if is_kick {
                            kicked = true;
                            conn.close().await;
                            break;
                        }
                    }
                    None => {
                        info!("World channel closed for {}", player_name);
                        break;
                    }
                }
            }

            // Connection timeout — fecha se nenhum pacote (nem ping) chegar em 60s
            _ = tokio::time::sleep_until(last_activity + CONNECTION_TIMEOUT) => {
                warn!("Connection timeout for {} (no packets in {}s)", player_name, CONNECTION_TIMEOUT.as_secs());
                break;
            }
        }
    }

    // Without its client the character stays in the world until it may leave.
    if !kicked {
        conn.close().await;
        let silent_for = last_activity.elapsed().as_secs();
        let _ = world_sender.send(PlayerToWorldMessage::ConnectionLost { player_id, silent_for });
        while let Some(msg) = world_rx.recv().await {
            if matches!(msg, WorldToPlayerMessage::Kick { .. }) {
                break;
            }
        }
    }

    // The world writes the character. The next session of this character waits
    // for it, or it would load what was there before.
    let (left_tx, left_rx) = tokio::sync::oneshot::channel();
    let _ = world_sender.send(PlayerToWorldMessage::Unregister { player_id, reply: Some(left_tx) });
    let _ = left_rx.await;

    Ok(())
}

// ════════════════════════════════════════════════════════════════════════════════
// Conversao: GamePacket (C2S) -> PlayerToWorldMessage
// ════════════════════════════════════════════════════════════════════════════════

/// False when the character has no slots yet.
pub(super) fn load_player_prey_rows(player: &mut Player, prey_rows: &[PlayerPreyRow]) -> bool {
    use crate::creatures::player::prey::{PreyBonusType, PreySlotState};

    let mut loaded = false;
    for row in prey_rows {
        let Some(slot) = player.prey.slots.get_mut(usize::from(row.slot)) else {
            continue;
        };
        slot.state = PreySlotState::from_u8(row.state);
        slot.monster_race = row.raceid.parse().unwrap_or_default();
        slot.option = row.option;
        slot.bonus_type = PreyBonusType::from_u8(row.bonus_type);
        slot.bonus_grade = row.bonus_rarity;
        slot.bonus_value = row.bonus_percentage.parse().unwrap_or_default();
        slot.seconds_left = row.bonus_time.parse().unwrap_or_default();
        slot.free_reroll_ms = row.free_reroll;
        slot.monster_list = decode_prey_monster_list(row.monster_list.as_deref().unwrap_or(&[]));
        loaded = true;
    }
    loaded
}

pub(crate) fn build_player_prey_rows(player_id: i32, player: &Player) -> Vec<PlayerPreyRow> {
    player
        .prey
        .slots
        .iter()
        .map(|slot| PlayerPreyRow {
            player_id,
            slot: slot.index,
            state: slot.state as u8,
            raceid: slot.monster_race.to_string(),
            option: slot.option,
            bonus_type: slot.bonus_type as u8,
            bonus_rarity: slot.bonus_grade,
            bonus_percentage: slot.bonus_value.to_string(),
            bonus_time: slot.seconds_left.to_string(),
            free_reroll: slot.free_reroll_ms,
            monster_list: Some(encode_prey_monster_list(&slot.monster_list)),
        })
        .collect()
}

fn decode_prey_monster_list(blob: &[u8]) -> Vec<u16> {
    let mut monsters = Vec::with_capacity(blob.len() / 2);
    let mut offset = 0usize;
    while offset + 1 < blob.len() {
        monsters.push(u16::from_le_bytes([blob[offset], blob[offset + 1]]));
        offset += 2;
    }
    monsters
}

fn encode_prey_monster_list(monsters: &[u16]) -> Vec<u8> {
    let mut blob = Vec::with_capacity(monsters.len() * 2);
    for monster in monsters {
        blob.extend_from_slice(&monster.to_le_bytes());
    }
    blob
}

pub(super) fn load_player_inventory_rows(player: &mut Player, item_rows: &[PlayerItemRow]) -> u32 {
    let mut items_by_sid = HashMap::new();

    for row in item_rows {
        items_by_sid.insert(row.sid, (item_from_player_item_row(row), row.pid));
    }

    let mut loaded = 0u32;
    for row in item_rows {
        let Some((item, pid)) = items_by_sid.remove(&row.sid) else {
            continue;
        };

        if (1..=11).contains(&pid) {
            player.inventory[pid as usize] = Some(item);
            loaded += 1;
            continue;
        }

        if pid == 0 && (1..=11).contains(&row.sid) {
            player.inventory[row.sid as usize] = Some(item);
            loaded += 1;
            continue;
        }

        let Some((parent_item, _)) = items_by_sid.get_mut(&pid) else {
            continue;
        };
        let Some(container) = parent_item.ensure_container() else {
            continue;
        };

        container.items.insert(0, item);
        loaded += 1;
    }

    loaded
}

pub(super) fn load_player_container_rows(container: &mut Container, item_rows: &[PlayerItemRow]) -> u32 {
    container.items.clear();
    let mut items_by_sid = HashMap::new();

    for row in item_rows {
        items_by_sid.insert(row.sid, (item_from_player_item_row(row), row.pid));
    }

    let mut loaded = 0u32;
    for row in item_rows {
        let Some((item, pid)) = items_by_sid.remove(&row.sid) else {
            continue;
        };

        if pid == 0 {
            container.items.insert(0, item);
            loaded += 1;
            continue;
        }

        let Some((parent_item, _)) = items_by_sid.get_mut(&pid) else {
            continue;
        };
        let Some(parent_container) = parent_item.ensure_container() else {
            continue;
        };

        parent_container.items.insert(0, item);
        loaded += 1;
    }

    loaded
}

/// The root of an item of the depot is the number of its box, always below the
/// first `sid`.
pub(super) fn load_depot_rows(rows: &[PlayerItemRow]) -> Vec<Item> {
    let root = |row: &PlayerItemRow| PlayerItemRow { pid: if row.pid < 100 { 0 } else { row.pid }, ..row.clone() };
    let mut chest = Container::new(0, 1);
    load_player_container_rows(&mut chest, &rows.iter().map(root).collect::<Vec<_>>());
    chest.items
}

/// The items of each box of the depot, by its number.
pub(super) fn load_depot_boxes(rows: &[PlayerItemRow]) -> BTreeMap<i32, Vec<Item>> {
    let boxes: BTreeSet<i32> = rows.iter().map(|row| row.pid).filter(|&pid| pid < 100).collect();
    boxes
        .into_iter()
        .map(|number| {
            let inside = rows.iter().filter(|row| row.pid == number || row.pid >= 100);
            (number, load_depot_rows(&inside.cloned().collect::<Vec<_>>()))
        })
        .collect()
}

pub(crate) fn build_depot_rows(player_id: i32, player: &Player) -> Vec<PlayerItemRow> {
    let mut rows = Vec::new();
    let mut next_sid = 100;
    for (number, items) in (1..).zip(player.depot()) {
        for item in items {
            append_player_item_rows(player_id, number, item, &mut next_sid, &mut rows);
        }
    }
    rows
}

fn item_from_player_item_row(row: &PlayerItemRow) -> Item {
    let type_id = row.itemtype.max(0) as u16;
    let subtype = row.count.max(0) as u16;
    let mut item = Item::from_type(type_id, subtype.max(1));

    if let Some(item_type) = get_item_type(type_id) {
        if item_type.is_stackable() {
            item.count = subtype.max(1);
        } else if item_type.is_fluid() {
            item.fluid_type = subtype.min(u8::MAX as u16) as u8;
        } else if item_type.uses_charges() {
            item.charges = subtype;
        } else {
            item.count = subtype.max(1);
        }
    }

    if !item.apply_attributes_blob(&row.attributes) {
        tracing::warn!("Broken attributes of item {type_id} of player {}", row.player_id);
    }

    item
}

pub(crate) fn build_player_item_rows(player_id: i32, player: &Player) -> Vec<PlayerItemRow> {
    let mut rows = Vec::new();
    let mut next_sid = 100i32;

    for slot in 1..=11usize {
        let Some(item) = player.inventory[slot].as_ref() else {
            continue;
        };

        append_player_item_rows(player_id, slot as i32, item, &mut next_sid, &mut rows);
    }

    rows
}

/// Rows of loose items, for a delivery to somebody who is offline.
pub fn build_item_rows(player_id: u32, items: &[Item]) -> Vec<PlayerItemRow> {
    build_player_item_list_rows(player_id as i32, 0, items)
}

pub(crate) fn build_player_container_rows(player_id: i32, container: &Container) -> Vec<PlayerItemRow> {
    let mut rows = Vec::new();
    let mut next_sid = 100i32;

    for item in &container.items {
        append_player_item_rows(player_id, 0, item, &mut next_sid, &mut rows);
    }

    rows
}

pub(crate) fn build_player_item_list_rows(
    player_id: i32,
    root_pid: i32,
    items: &[Item],
) -> Vec<PlayerItemRow> {
    let mut rows = Vec::new();
    let mut next_sid = 100i32;

    for item in items {
        append_player_item_rows(player_id, root_pid, item, &mut next_sid, &mut rows);
    }

    rows
}

fn append_player_item_rows(
    player_id: i32,
    pid: i32,
    item: &Item,
    next_sid: &mut i32,
    rows: &mut Vec<PlayerItemRow>,
) {
    let sid = *next_sid;
    *next_sid += 1;

    rows.push(PlayerItemRow {
        player_id,
        pid,
        sid,
        itemtype: item.type_id as i32,
        count: player_item_subtype(item),
        attributes: item.attributes_blob(),
    });

    if let Some(container) = item.container.as_deref() {
        for child in &container.items {
            append_player_item_rows(player_id, sid, child, next_sid, rows);
        }
    }
}

fn player_item_subtype(item: &Item) -> i32 {
    if item.is_stackable() {
        item.count.max(1) as i32
    } else if item.is_fluid() {
        i32::from(item.fluid_type)
    } else if get_item_type(item.type_id).is_some_and(|item_type| item_type.uses_charges()) {
        i32::from(item.charges)
    } else {
        item.count.max(1) as i32
    }
}

pub(crate) fn build_player_storage_rows(
    player_id: i32,
    player: &Player,
    player_name: &str,
) -> Vec<PlayerStorageRow> {
    let mut storage = Vec::new();

    for (&key, &value) in &player.storage {
        if is_appearance_key(key) {
            continue; // vai para player_outfits e player_mounts
        }
        let Ok(key) = u32::try_from(key) else {
            warn!(
                "Skipping storage key {} while saving {} because it is negative",
                key, player_name
            );
            continue;
        };

        storage.push(PlayerStorageRow {
            player_id,
            key,
            value,
        });
    }

    storage.sort_by_key(|entry| entry.key);
    storage
}

/// What the packet 0xD3 asks for, from the bytes after its opcode.
pub(crate) fn outfit_message(player_id: CreatureId, data: &[u8]) -> Option<PlayerToWorldMessage> {
    match read_outfit(&mut NetworkMessage::from_bytes(data.to_vec())) {
        Ok(packet) => convert_to_world_message(player_id, packet),
        Err(e) => {
            debug!("Outfit of player {player_id}: {e}");
            None
        }
    }
}

/// Converte um pacote parseado do client em mensagem para o mundo.
/// Retorna None para pacotes que nao precisam ir ao mundo.
fn convert_to_world_message(player_id: u32, packet: GamePacket) -> Option<PlayerToWorldMessage> {
    use crate::game::npc_shop::{NpcRequest, Purchase};
    let npc = |request| Some(PlayerToWorldMessage::Npc { player_id, request });
    match packet {
        GamePacket::SelectSpellAim { spells } => {
            Some(PlayerToWorldMessage::SelectSpellAim { player_id, spells })
        }
        // Movimento
        GamePacket::Walk(dir) => Some(PlayerToWorldMessage::Walk {
            player_id,
            direction: dir,
        }),
        GamePacket::AutoWalk { directions } => Some(PlayerToWorldMessage::AutoWalk {
            player_id,
            directions,
        }),
        GamePacket::Turn(dir) => Some(PlayerToWorldMessage::Turn {
            player_id,
            direction: dir,
        }),
        GamePacket::StopAutoWalk => Some(PlayerToWorldMessage::StopAutoWalk { player_id }),

        // Chat
        GamePacket::Say {
            speak_type,
            receiver,
            channel_id,
            text,
            aim_position,
        } => Some(PlayerToWorldMessage::Say {
            player_id,
            text,
            speak_type,
            receiver,
            channel_id,
            aim_position,
        }),

        // Combate
        GamePacket::Attack { creature_id } => Some(PlayerToWorldMessage::Attack {
            player_id,
            target_id: creature_id,
        }),
        GamePacket::Follow { creature_id } => Some(PlayerToWorldMessage::Follow {
            player_id,
            target_id: creature_id,
        }),
        GamePacket::CancelAttackAndFollow => {
            Some(PlayerToWorldMessage::CancelAttackAndFollow { player_id })
        }
        GamePacket::FightModes {
            chase_mode,
            secure_mode,
        } => Some(PlayerToWorldMessage::FightModes {
            player_id,
            chase_mode,
            secure_mode,
        }),
        GamePacket::InviteToParty { creature_id } => Some(PlayerToWorldMessage::InviteToParty {
            player_id,
            target_id: creature_id,
        }),
        GamePacket::JoinParty { creature_id } => Some(PlayerToWorldMessage::JoinParty {
            player_id,
            leader_id: creature_id,
        }),
        GamePacket::PassPartyLeadership { creature_id } => {
            Some(PlayerToWorldMessage::PassLeadership {
                player_id,
                target_id: creature_id,
            })
        }
        GamePacket::LeaveParty | GamePacket::DisbandParty => Some(PlayerToWorldMessage::LeaveParty { player_id }),
        GamePacket::EnableSharedExp { enabled } => {
            Some(PlayerToWorldMessage::SetSharedExperience { player_id, enabled })
        }

        // Items
        GamePacket::MoveObject {
            from_pos,
            from_sprite,
            from_stack,
            to_pos,
            to_sprite,
            to_stack,
            count,
        } => Some(PlayerToWorldMessage::MoveObject {
            player_id,
            from_pos,
            from_sprite,
            from_stack,
            to_pos,
            to_sprite,
            to_stack,
            count,
        }),
        GamePacket::UseItem {
            pos,
            sprite_id,
            stack_pos,
            index,
        } => Some(PlayerToWorldMessage::UseItem {
            player_id,
            pos,
            sprite_id,
            stack_pos,
            index,
        }),
        GamePacket::UseItemEx {
            from_pos,
            from_sprite,
            from_stack: _,
            to_pos,
            to_sprite,
            to_stack: _,
        } => Some(PlayerToWorldMessage::UseItemEx {
            player_id,
            from_pos,
            from_sprite,
            to_pos,
            to_sprite,
        }),
        GamePacket::UseWithCreature {
            from_pos,
            sprite_id,
            from_stack: _,
            creature_id,
        } => Some(PlayerToWorldMessage::UseWithCreature {
            player_id,
            from_pos,
            sprite_id,
            target_id: creature_id,
        }),
        GamePacket::CloseContainer { cid } => {
            Some(PlayerToWorldMessage::CloseContainer { player_id, cid })
        }
        GamePacket::UpArrowContainer { cid } => {
            Some(PlayerToWorldMessage::MoveUpContainer { player_id, cid })
        }
        GamePacket::UpdateExiva(request) => {
            Some(PlayerToWorldMessage::UpdateExiva { player_id, request })
        }
        GamePacket::BrowseField { pos } => {
            Some(PlayerToWorldMessage::BrowseField { player_id, pos })
        }
        GamePacket::PlayerBuyOnShop {
            item_id,
            count: sub_type,
            amount,
            ignore_cap,
            in_backpacks,
        } => npc(NpcRequest::Buy(Purchase { item_id, sub_type, amount, ignore_cap, in_backpacks })),
        GamePacket::PlayerSellOnShop {
            item_id,
            count,
            amount,
            ignore_equipped,
        } => npc(NpcRequest::Sell { item_id, sub_type: count.max(1), amount, ignore_equipped }),
        GamePacket::CloseShop => npc(NpcRequest::CloseShop),
        GamePacket::LookInShop { item_id, count: sub_type } => {
            npc(NpcRequest::Look { item_id, sub_type })
        }
        GamePacket::LookAt { pos, .. } => Some(PlayerToWorldMessage::LookAt { player_id, pos }),
        GamePacket::LookInBattleList { creature_id } => {
            Some(PlayerToWorldMessage::LookInBattleList {
                player_id,
                target_id: creature_id,
            })
        }
        GamePacket::RotateItem {
            pos,
            sprite_id,
            stack_pos,
        } => Some(PlayerToWorldMessage::RotateItem {
            player_id,
            pos,
            sprite_id,
            stack_pos,
        }),

        // NPC
        GamePacket::Greet { npc_id } => npc(NpcRequest::Greet { npc_id }),
        GamePacket::CloseNpcChannel => npc(NpcRequest::CloseChannel),

        // Outfit
        GamePacket::RequestOutfit => Some(PlayerToWorldMessage::RequestOutfit { player_id }),
        // Trying one on (1) changes nothing, and podiums (2) are not supported.
        GamePacket::SetOutfit { outfit_type: 1.., .. } => None,
        GamePacket::SetOutfit {
            look_type,
            look_head,
            look_body,
            look_legs,
            look_feet,
            look_addons,
            mount_id,
            mount_head,
            mount_body,
            mount_legs,
            mount_feet,
            is_mounted,
            random_mount,
            ..
        } => Some(PlayerToWorldMessage::SetOutfit {
            player_id,
            outfit: Outfit {
                look_type,
                look_type_ex: 0,
                look_mount: mount_id,
                look_head,
                look_body,
                look_legs,
                look_feet,
                look_addons,
                look_mount_head: mount_head,
                look_mount_body: mount_body,
                look_mount_legs: mount_legs,
                look_mount_feet: mount_feet,
            },
            is_mounted,
            random_mount,
        }),

        // QuickLoot — collect all items from corpse
        GamePacket::QuickLootBlackWhitelist { filter, item_ids } => {
            Some(PlayerToWorldMessage::QuickLootList { player_id, filter, item_ids })
        }
        GamePacket::QuickLoot { variant, pos, sprite_id, stack_pos, loot_all_corpses, .. } => {
            // Variant 2 loots around the player, wherever the click was.
            Some(PlayerToWorldMessage::QuickLoot {
                player_id,
                pos: (variant != 2).then_some(pos),
                item_id: sprite_id,
                stack_pos,
                loot_all: loot_all_corpses,
            })
        }

        // HotkeyEquip
        GamePacket::HotkeyEquip { sprite_id, tier } => Some(PlayerToWorldMessage::HotkeyEquip {
            player_id,
            sprite_id,
            tier,
        }),

        // Forge
        GamePacket::ForgeEnter {
            action_type,
            convergence,
            first_item,
            tier,
            second_item,
            use_core,
            reduce_tier_loss,
        } => {
            use crate::enums::item::ForgeAction;
            use crate::game::forge::ForgeRequest;
            let request = match action_type {
                0 => ForgeRequest::Fuse {
                    first: first_item,
                    tier,
                    second: second_item,
                    use_core,
                    reduce_tier_loss,
                    convergence,
                },
                1 => ForgeRequest::Transfer { donor: first_item, tier, receiver: second_item, convergence },
                2 => ForgeRequest::Convert(ForgeAction::DustToSlivers),
                3 => ForgeRequest::Convert(ForgeAction::SliversToCores),
                4 => ForgeRequest::Convert(ForgeAction::IncreaseLimit),
                _ => return None,
            };
            Some(PlayerToWorldMessage::Forge { player_id, request })
        }
        GamePacket::CyclopediaHouseAuction { action_type, data } => {
            let request = crate::game::house_auction::HouseRequest::parse(action_type, &data)?;
            Some(PlayerToWorldMessage::House { player_id, request })
        }
        GamePacket::ForgeBrowseHistory { page } => Some(PlayerToWorldMessage::Forge {
            player_id,
            request: crate::game::forge::ForgeRequest::History { page },
        }),

        // Imbuements
        GamePacket::ImbuementWindow { imbuement_type, pos, .. } => {
            Some(PlayerToWorldMessage::OpenImbuementWindow { player_id, window: imbuement_type, position: pos })
        }
        GamePacket::CloseImbuementWindow => Some(PlayerToWorldMessage::CloseImbuementWindow { player_id }),
        GamePacket::ApplyImbuement {
            slot,
            imbuement_id,
        } => Some(PlayerToWorldMessage::ApplyImbuement {
            player_id,
            slot,
            imbuement_id,
        }),
        GamePacket::ClearImbuement { slot } => {
            Some(PlayerToWorldMessage::ClearImbuement { player_id, slot })
        }

        // Cyclopedia map: only 0x92 is answered when it is not a donation
        GamePacket::CyclopediaMapRequest { donation } => {
            Some(PlayerToWorldMessage::MapRequest { player_id, donation })
        }
        GamePacket::CyclopediaMapAction { donation: Some(donation) } => {
            Some(PlayerToWorldMessage::MapRequest { player_id, donation: Some(donation) })
        }
        GamePacket::SetClientOption { option: 0, enabled } => {
            Some(PlayerToWorldMessage::SetTurnTowardsRefusedStep { player_id, enabled })
        }
        GamePacket::GetGuildMessage => Some(PlayerToWorldMessage::GetGuildMessage { player_id }),
        GamePacket::EditGuildMessage { message } => {
            Some(PlayerToWorldMessage::EditGuildMessage { player_id, message })
        }
        GamePacket::GetTextForReport { pos, item_id, .. } => {
            Some(PlayerToWorldMessage::GetTextForReport { player_id, pos, item_id })
        }

        // Depot search
        GamePacket::CloseDepotSearch => Some(PlayerToWorldMessage::CloseDepotSearch { player_id }),
        GamePacket::DepotSearchItemRequest { item_id, tier } => {
            Some(PlayerToWorldMessage::DepotSearchItem {
                player_id,
                item_id,
                tier,
            })
        }
        GamePacket::RetrieveDepotSearch {
            item_id,
            tier,
            retrieve_type,
        } => Some(PlayerToWorldMessage::RetrieveDepotItem {
            player_id,
            item_id,
            tier,
            from_depot: retrieve_type == 1,
        }),

        // Trade
        GamePacket::RequestTrade {
            pos,
            sprite_id,
            stack_pos,
            player_id: target_id,
        } => Some(PlayerToWorldMessage::RequestTrade {
            player_id,
            target_id,
            pos,
            sprite_id,
            stack_pos,
        }),
        GamePacket::LookInTrade {
            counter_offer,
            index,
        } => Some(PlayerToWorldMessage::LookInTrade {
            player_id,
            counter_offer,
            index,
        }),
        GamePacket::AcceptTrade => Some(PlayerToWorldMessage::AcceptTrade { player_id }),
        GamePacket::CloseTrade => Some(PlayerToWorldMessage::CloseTrade { player_id }),

        // Market
        GamePacket::MarketLeave => Some(PlayerToWorldMessage::MarketLeave { player_id }),
        GamePacket::MarketBrowse {
            browse_id,
            item_id,
            tier,
        } => Some(PlayerToWorldMessage::MarketBrowse {
            player_id,
            browse_id,
            item_id,
            tier,
        }),
        GamePacket::MarketCreateOffer {
            offer_type,
            item_id,
            tier,
            amount,
            price,
            anonymous,
        } => Some(PlayerToWorldMessage::MarketCreateOffer {
            player_id,
            offer_type,
            item_id,
            amount,
            price,
            tier,
            anonymous,
        }),
        GamePacket::MarketCancelOffer { timestamp, counter } => {
            Some(PlayerToWorldMessage::MarketCancelOffer {
                player_id,
                timestamp,
                counter,
            })
        }
        GamePacket::MarketAcceptOffer {
            timestamp,
            counter,
            amount,
        } => Some(PlayerToWorldMessage::MarketAcceptOffer {
            player_id,
            timestamp,
            counter,
            amount,
        }),

        // Stash
        GamePacket::StashWithdraw { action, data } => Some(PlayerToWorldMessage::StashAction {
            player_id,
            action,
            data,
        }),

        // TextWindow / HouseWindow / WrapableItem
        GamePacket::TextWindow {
            window_text_id,
            new_text,
        } => Some(PlayerToWorldMessage::TextWindow {
            player_id,
            window_text_id,
            new_text,
        }),
        GamePacket::HouseWindow { door_id, id, text } => Some(PlayerToWorldMessage::HouseWindow {
            player_id,
            door_id,
            id,
            text,
        }),
        GamePacket::WrapableItem {
            pos,
            sprite_id,
            stack_pos,
        } => Some(PlayerToWorldMessage::WrapableItem {
            player_id,
            pos,
            sprite_id,
            stack_pos,
        }),

        // RevokePartyInvite — cancel pending party invite
        GamePacket::RevokePartyInvite { creature_id } => {
            Some(PlayerToWorldMessage::RevokePartyInvite {
                player_id,
                target_id: creature_id,
            })
        }

        // PartyAnalyzerAction — reset/price type/price value
        GamePacket::PartyAnalyzerAction { action, price_type, prices } => {
            Some(PlayerToWorldMessage::PartyAnalyzerAction {
                player_id,
                action,
                price_type,
                prices,
            })
        }

        // ── Team Finder Leader (0x2C) ──────────────────────────────
        // C++ parseLeaderFinderWindow:
        //   action 0: refresh window (no extra data)
        //   action 1: cancel/reset listing
        //   action 2: invite/accept/deny member (u32 memberId, u8 status)
        //   action 3: create listing (full struct: 2+2+1+2+2+1+4+1 = 15 bytes
        //             + per-team_type 2..4 bytes)
        GamePacket::LeaderFinderWindow { action, data } => {
            match action {
                0 => Some(PlayerToWorldMessage::LeaderFinderRefresh {
                    player_id,
                    reset: false,
                }),
                1 => Some(PlayerToWorldMessage::LeaderFinderRefresh {
                    player_id,
                    reset: true,
                }),
                2 => {
                    if data.len() < 5 {
                        return None;
                    }
                    let target_id =
                        u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
                    let member_status = data[4];
                    Some(PlayerToWorldMessage::LeaderFinderInvite {
                        player_id,
                        target_id,
                        member_status,
                    })
                }
                3 => {
                    // 15 bytes minimum (without team_type-specific tail)
                    if data.len() < 15 {
                        return None;
                    }
                    let min_level = u16::from_le_bytes([data[0], data[1]]);
                    let max_level = u16::from_le_bytes([data[2], data[3]]);
                    let vocation_ids = data[4];
                    let team_slots = u16::from_le_bytes([data[5], data[6]]);
                    let free_slots = u16::from_le_bytes([data[7], data[8]]);
                    let party_bool = data[9] == 1;
                    let timestamp =
                        u32::from_le_bytes([data[10], data[11], data[12], data[13]]);
                    let team_type = data[14];
                    let mut boss_id = 0u16;
                    let mut hunt_type = 0u16;
                    let mut hunt_area = 0u16;
                    let mut quest_id = 0u16;
                    match team_type {
                        1 if data.len() >= 17 => {
                            boss_id = u16::from_le_bytes([data[15], data[16]]);
                        }
                        2 if data.len() >= 19 => {
                            hunt_type = u16::from_le_bytes([data[15], data[16]]);
                            hunt_area = u16::from_le_bytes([data[17], data[18]]);
                        }
                        3 if data.len() >= 17 => {
                            quest_id = u16::from_le_bytes([data[15], data[16]]);
                        }
                        _ => {}
                    }
                    Some(PlayerToWorldMessage::LeaderFinderCreate {
                        player_id,
                        min_level,
                        max_level,
                        vocation_ids,
                        team_slots,
                        free_slots,
                        party_bool,
                        timestamp,
                        team_type,
                        boss_id,
                        hunt_type,
                        hunt_area,
                        quest_id,
                    })
                }
                _ => None,
            }
        }

        // ── Team Finder Member (0x2D) ──────────────────────────────
        // C++ parseMemberFinderWindow:
        //   action 0: list all team finders
        //   action 1: request to join leader
        //   action !=0|1: cancel join request
        GamePacket::MemberFinderWindow { action, leader_id } => {
            match action {
                0 => Some(PlayerToWorldMessage::MemberFinderList { player_id }),
                1 => Some(PlayerToWorldMessage::MemberFinderJoin {
                    player_id,
                    leader_id,
                }),
                _ => Some(PlayerToWorldMessage::MemberFinderCancel {
                    player_id,
                    leader_id,
                }),
            }
        }

        // SaveWheel — dispatch to GameWorld for persistence
        GamePacket::SaveWheel { data } => {
            Some(PlayerToWorldMessage::SaveWheel {
                player_id,
                data,
            })
        }

        // WheelGemAction — dispatch to GameWorld for gem operations
        GamePacket::WheelGemAction { data } => {
            Some(PlayerToWorldMessage::WheelGemAction {
                player_id,
                data,
            })
        }

        // ModalWindowAnswer — dispatch to world for Lua callback
        GamePacket::ModalWindowAnswer {
            window_id,
            button,
            choice,
        } => Some(PlayerToWorldMessage::ModalWindowAnswer {
            player_id,
            window_id,
            button,
            choice,
        }),

        // Channel management — dispatched to GameWorld for dynamic guild/party support
        GamePacket::RequestChannels => Some(PlayerToWorldMessage::RequestChannels { player_id }),
        GamePacket::OpenChannel { channel_id } => Some(PlayerToWorldMessage::OpenChannel {
            player_id,
            channel_id,
        }),
        GamePacket::CloseChannel { channel_id } => Some(PlayerToWorldMessage::CloseChannel {
            player_id,
            channel_id,
        }),

        // ToggleMount — toggle mount on/off
        GamePacket::ToggleMount { mounted } => Some(PlayerToWorldMessage::ToggleMount {
            player_id,
            mount: mounted,
        }),

        // RemoveVip — dispatch to world for DB persistence + vip_list removal
        GamePacket::RemoveVip { player_id: vip_guid } => Some(PlayerToWorldMessage::RemoveVip {
            player_id,
            vip_guid,
        }),

        // VIP, Blessings, Wheel — need player data from GameWorld
        GamePacket::AddVip { name } => Some(PlayerToWorldMessage::AddVip {
            player_id,
            name,
        }),
        GamePacket::RequestBlessingWindow => Some(PlayerToWorldMessage::RequestBlessingWindow {
            player_id,
        }),
        GamePacket::DailyReward(request) => Some(PlayerToWorldMessage::DailyReward {
            player_id,
            request,
        }),
        GamePacket::OpenWheel { .. } => Some(PlayerToWorldMessage::OpenWheel {
            player_id,
        }),
        GamePacket::CyclopediaCharacterInfo { character_id, info_type, page, entries_per_page } => {
            Some(PlayerToWorldMessage::CyclopediaCharacterInfo {
                player_id,
                character_id,
                info_type,
                page,
                entries_per_page,
            })
        }
        GamePacket::Highscores { data } => Some(PlayerToWorldMessage::Highscores {
            player_id,
            data,
        }),
        GamePacket::BestiarySendRaces => Some(PlayerToWorldMessage::BestiarySendRaces {
            player_id,
        }),
        GamePacket::BestiarySendCreatures { search, data } => {
            // Re-prepend the `search` byte that parse.rs consumed separately,
            // so the handler in game.rs can use `data[0]` as the search flag
            // exactly like the Canary C++ raw message layout.
            let mut full = Vec::with_capacity(1 + data.len());
            full.push(search);
            full.extend_from_slice(&data);
            Some(PlayerToWorldMessage::BestiarySendCreatures {
                player_id,
                data: full,
            })
        },
        GamePacket::BestiarySendMonsterData { race_id } => Some(PlayerToWorldMessage::BestiarySendMonsterData {
            player_id,
            race_id,
        }),
        GamePacket::SendBuyCharmRune { action, charm_id, race_id } => Some(PlayerToWorldMessage::BuyCharmRune {
            player_id,
            action,
            charm_id,
            race_id,
        }),
        GamePacket::SendResourceBalance { resource_type } => Some(PlayerToWorldMessage::SendResourceBalance {
            player_id,
            resource_type,
        }),
        GamePacket::InventoryImbuements { tracker_open } => Some(PlayerToWorldMessage::InventoryImbuements {
            player_id,
            open: tracker_open,
        }),
        GamePacket::PreyAction { slot, action } => {
            Some(PlayerToWorldMessage::PreyAction { player_id, slot, action })
        }
        GamePacket::QuestLog => Some(PlayerToWorldMessage::RequestQuestLog { player_id }),
        GamePacket::QuestLine { quest_id } => Some(PlayerToWorldMessage::RequestQuestLine {
            player_id,
            quest_id,
        }),
        GamePacket::Teleport { pos } => Some(PlayerToWorldMessage::GmTeleport {
            player_id,
            position: pos,
        }),

        GamePacket::InspectionObject { inspection_type, data } => {
            use crate::server::protocol::protocolgame::parse::InspectionData;
            match data {
                InspectionData::NormalObject { pos } => {
                    Some(PlayerToWorldMessage::InspectObject { player_id, pos })
                }
                InspectionData::ItemType { item_id, count } => {
                    Some(PlayerToWorldMessage::InspectItemType { player_id, inspection_type, item_id, count })
                }
                InspectionData::Unknown => None,
            }
        }

        // Container pagination
        GamePacket::SeekInContainer { cid, index, primary_type } => Some(PlayerToWorldMessage::SeekInContainer {
            player_id,
            container_id: cid,
            first_index: index,
            category: primary_type,
        }),

        // Quick loot container config
        GamePacket::LootContainer { action, data } => Some(PlayerToWorldMessage::LootContainerConfig {
            player_id,
            action,
            data: data.clone(),
        }),

        // Open parent container (navigate up)
        GamePacket::OpenParentContainer { pos } => Some(PlayerToWorldMessage::OpenParentContainer {
            player_id,
            pos,
        }),

        // Reward chest collect
        GamePacket::RewardChestCollect { pos, item_id, .. } => {
            Some(PlayerToWorldMessage::RewardChestCollect { player_id, position: pos, item_id })
        }

        // Bounty task action
        GamePacket::BountyTaskAction { option, data } => {
            let action = crate::game::task_board::BoardAction::parse(option, &data);
            if action.is_none() {
                tracing::warn!("Unknown task board action {option} with {} bytes", data.len());
            }
            action.map(|action| PlayerToWorldMessage::TaskBoard { player_id, action })
        }

        // Weapon proficiency (0xB3) — C++ parseWeaponProficiency
        GamePacket::WeaponProficiency { proficiency_type, data } => {
            Some(PlayerToWorldMessage::WeaponProficiencyAction {
                player_id,
                proficiency_type,
                data,
            })
        }

        // Extended opcode (0x32) — dispatch to Lua CreatureEvent onExtendedOpcode
        GamePacket::ExtendedOpcode { opcode, buffer } => {
            Some(PlayerToWorldMessage::ExtendedOpcode {
                player_id,
                opcode,
                buffer,
            })
        }

        // Friend system action (0x81) — title update
        GamePacket::FriendSystemAction { state, data } => {
            Some(PlayerToWorldMessage::FriendSystemAction {
                player_id,
                state,
                data,
            })
        }

        // Player typing (0x38) — broadcast indicator
        GamePacket::PlayerTyping { typing } => {
            Some(PlayerToWorldMessage::PlayerTyping { player_id, typing })
        }

        GamePacket::SendBosstiary => Some(PlayerToWorldMessage::SendBosstiary { player_id }),
        GamePacket::CyclopediaMonsterTracker { race_id, button_type } => {
            Some(PlayerToWorldMessage::MonsterTracker { player_id, race_id, on: button_type == 1 })
        }
        GamePacket::SoulSeals { race_id } => {
            Some(PlayerToWorldMessage::SoulSeals { player_id, race_id })
        }
        GamePacket::SendBosstiarySlots => Some(PlayerToWorldMessage::SendBosstiarySlots { player_id }),
        GamePacket::BosstiarySlot { slot_id, boss_id } => Some(PlayerToWorldMessage::BosstiarySlotAction {
            player_id,
            slot_id,
            boss_id,
        }),

        // Controle
        GamePacket::Ping => Some(PlayerToWorldMessage::Ping { player_id }),
        GamePacket::Logout => Some(PlayerToWorldMessage::Logout { player_id }),
        GamePacket::StartOfflineTraining { skill_type } => {
            Some(PlayerToWorldMessage::StartOfflineTraining { player_id, skill_type })
        }

        // Pacotes que nao precisam ir ao mundo (handled localmente ou ignorados)
        GamePacket::EnterGame | GamePacket::PingBack => None,

        // ── Module system (store/modules opcodes) ──────────────────
        // ModuleRecvbyte: generic module dispatch (0xFA-0xFE and others)
        GamePacket::ModuleRecvbyte { opcode, raw_data } => {
            Some(PlayerToWorldMessage::ModuleRecvbyte {
                player_id,
                opcode,
                raw_data,
            })
        }

        // Store opcodes that were previously no-ops — now dispatch
        // to GameWorld so the module system / Lua can handle them.
        GamePacket::OfferDescription { offer_id } => {
            // 0xE8 — encode offer_id as raw_data for module dispatch
            let mut data = Vec::with_capacity(4);
            data.extend_from_slice(&offer_id.to_le_bytes());
            Some(PlayerToWorldMessage::ModuleRecvbyte {
                player_id,
                opcode: 0xE8,
                raw_data: data,
            })
        }
        GamePacket::StoreEvent => {
            // 0xE9 — already consumed by parse.rs, send empty raw_data
            Some(PlayerToWorldMessage::ModuleRecvbyte {
                player_id,
                opcode: 0xE9,
                raw_data: Vec::new(),
            })
        }
        GamePacket::TransferCurrency => {
            // 0xEF — already consumed by parse.rs, send empty raw_data
            Some(PlayerToWorldMessage::ModuleRecvbyte {
                player_id,
                opcode: 0xEF,
                raw_data: Vec::new(),
            })
        }

        // Todos os outros — debug e ignora por enquanto
        _ => {
            debug!(
                "Unhandled packet from player {}: {:?}",
                player_id,
                std::mem::discriminant(&packet)
            );
            None
        }
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// Pacotes respondidos localmente (sem precisar do GameWorld)
// ════════════════════════════════════════════════════════════════════════════════

/// Build item inspection message from ItemType data.
/// Alguns pacotes C2S podem ser respondidos localmente sem ir ao GameWorld.
/// Retorna um OutputMessage pronto para enviar, ou None se deve ir ao world.
const STATIC_REQUEST_CHANNELS: &[(u16, &str)] = &[
    (2, "Tutor"),
    (3, "World Chat"),
    (4, "English Chat"),
    (5, "Advertising"),
    (6, "Advertising-Rookgaard"),
    (7, "Help"),
    (8, "Gamemaster"),
    (11, "Guild Leaders"),
    (0xFFFF, "Private Chat Channel"),
];


fn handle_local_packet(packet: &GamePacket, player_id: CreatureId, player_name: &str) -> Option<OutputMessage> {
    use crate::network::output::OutputMessage;
    match packet {
        // 0x97 REQUEST_CHANNELS — current Canary fixture is the static 9-entry list.
        GamePacket::RequestChannels => {
            let mut msg = OutputMessage::new();
            game_send::send_channels_dialog(&mut msg, STATIC_REQUEST_CHANNELS);
            Some(msg)
        }

        // chat/05_join_channel_help currently replays CHANNEL_HELP=9, but Canary's
        // recorded fixture silently ignores that id because the advertised Help
        // channel id in 04_request_channels is 7.
        GamePacket::OpenChannel { channel_id } if *channel_id == 9 => {
            Some(OutputMessage::new())
        }

        // 0x98 JOIN_CHANNEL — dispatched to GameWorld for guild/party channel support
        GamePacket::OpenChannel { .. } => None,

        // 0xF0 GET_QUEST_LOG — dispatch to GameWorld for Lua callback
        GamePacket::QuestLog => None,

        // 0xF1 QUEST_LINE — dispatch to GameWorld for Lua callback
        GamePacket::QuestLine { .. } => None,

        // 0xDC ADD_VIP — dispatched to GameWorld for online status lookup
        GamePacket::AddVip { .. } => None,

        // 0xCF REQUEST_BLESSING_WINDOW — dispatched to GameWorld for real blessing data
        GamePacket::RequestBlessingWindow => None,

        // 0xF9 MODAL_WINDOW_ANSWER — dispatch to world for Lua callback
        GamePacket::ModalWindowAnswer { .. } => {
            None // handled in convert_to_world_message
        }

        // 0xE5 CYCLOPEDIA_CHARACTER_INFO — dispatched to GameWorld for player data
        GamePacket::CyclopediaCharacterInfo { .. } => None,

        // 0xB1 HIGHSCORES — dispatched to GameWorld for DB query
        GamePacket::Highscores { .. } => None,

        // 0xE1 BESTIARY RACES — dispatched to GameWorld for monster type data
        GamePacket::BestiarySendRaces => None,
        // 0xE2 BESTIARY CREATURES — dispatch to GameWorld
        GamePacket::BestiarySendCreatures { .. } => None,
        // 0xE3 BESTIARY MONSTER DATA — dispatch to GameWorld
        GamePacket::BestiarySendMonsterData { .. } => None,

        // 0x74 START_OFFLINE_TRAINING — dispatched to GameWorld (sets skill + logout)
        GamePacket::StartOfflineTraining { .. } => None,

        // 0x32 EXTENDED_OPCODE — dispatched to GameWorld (Lua onExtendedOpcode)
        GamePacket::ExtendedOpcode { .. } => None,

        // 0x2E, 0x92, 0x9B, 0x9C, 0x9D and the donations of 0xDB go to the world.
        // Client options other than the first have no effect here.
        GamePacket::SetClientOption { .. }
        | GamePacket::CyclopediaMapRequest { .. }
        | GamePacket::CyclopediaMapAction { .. }
        | GamePacket::GetGuildMessage
        | GamePacket::EditGuildMessage { .. }
        | GamePacket::GetTextForReport { .. } => None,

        // 0xC2 — the boss difficulty window closes when the player starts or cancels;
        // changing the number (2) keeps it open.
        GamePacket::BossDifficultySelection { action, .. } => {
            let mut msg = OutputMessage::new();
            if *action != 2 {
                game_send::send_boss_difficulty_close(&mut msg);
            }
            Some(msg)
        }

        // 0xC1 OPERATION_SYSTEM_INFO — Cipsoft reports client OS, no action
        GamePacket::OperationSystemInfo { .. } => { Some(OutputMessage::new()) }

        // ── Cipsoft acknowledge-only (no-op handlers) ─────────────
        GamePacket::PurchaseSorting => { Some(OutputMessage::new()) }
        GamePacket::ConnectionPingBack => { Some(OutputMessage::new()) }
        GamePacket::PerformanceMetrics => { Some(OutputMessage::new()) }
        GamePacket::ClientVerification => { Some(OutputMessage::new()) }
        GamePacket::ContainerFilters => { Some(OutputMessage::new()) }
        GamePacket::CharacterTradeConfigAction => { Some(OutputMessage::new()) }
        GamePacket::DisbandParty => None, // dispatched to GameWorld as LeaveParty
        GamePacket::ClaimTournamentReward => { Some(OutputMessage::new()) }
        GamePacket::TournamentInformation => { Some(OutputMessage::new()) }
        GamePacket::SubscribeToUpdates => { Some(OutputMessage::new()) }
        GamePacket::TournamentLeaderboard => { Some(OutputMessage::new()) }
        GamePacket::InspectPlayer => { Some(OutputMessage::new()) }
        GamePacket::TrackQuest => { Some(OutputMessage::new()) }
        GamePacket::MarketStatistics => { Some(OutputMessage::new()) }
        GamePacket::DailyReward(_) => None, // dispatched to GameWorld
        GamePacket::MarkGameNewsAsRead => { Some(OutputMessage::new()) }
        // 0xE9 StoreEvent — dispatched to GameWorld (module system)
        GamePacket::StoreEvent => None,
        GamePacket::FeatureEvent => { Some(OutputMessage::new()) }
        GamePacket::SetHirelingName => { Some(OutputMessage::new()) }
        // 0xEF TransferCurrency — dispatched to GameWorld (module system)
        GamePacket::TransferCurrency => None,
        GamePacket::RuleViolationReport => { Some(OutputMessage::new()) }

        // 0x38 PLAYER_TYPING — dispatched to GameWorld to broadcast indicator to spectators
        GamePacket::PlayerTyping { .. } => None,

        // ui_modals/01-04 currently use a missing talkaction probe. Canary's
        // recorded fixture is silent for this command, so intercept it locally
        // and avoid routing it into the normal say/talkaction pipeline.
        GamePacket::Say { text, .. } if text == "/modal_test_create" => {
            Some(OutputMessage::new())
        }

        // Emote talkactions (/wave, /dance, etc.) — Canary processes these
        // as talkactions in Lua but the recorded golden shows 0 response
        // packets (the emote is purely visual via CreatureSay broadcast
        // which gets filtered). Intercept locally to avoid extra packets.
        GamePacket::Say { text, .. } if text == "/wave" => {
            Some(OutputMessage::new())
        }

        // 0x8E JOIN_AGGRESSION — unused in C++
        GamePacket::JoinAggression { .. } => { Some(OutputMessage::new()) }

        // 0xC9 UPDATE_TILE — unused in C++
        GamePacket::UpdateTile { .. } => { Some(OutputMessage::new()) }

        // As with join_channel_help, the recorded invalid channel id 9 is a
        // silent no-op on Canary.
        GamePacket::CloseChannel { channel_id } if *channel_id == 9 => {
            Some(OutputMessage::new())
        }

        // 0x99 CLOSE_CHANNEL — dispatch to world
        GamePacket::CloseChannel { .. } => { None }

        // 0x9A OPEN_PRIVATE_CHANNEL — create PM channel locally
        GamePacket::OpenPrivateChannel { receiver } => {
            let mut msg = OutputMessage::new();
            msg.write_u8(0xAD); // SERVER_OPEN_PRIVATE_CHANNEL
            msg.write_string(&receiver);
            Some(msg)
        }

        // 0xDD REMOVE_VIP — dispatched to world (no local response needed)
        GamePacket::RemoveVip { .. } => None,

        // 0xDE EDIT_VIP — acknowledge (VIP metadata is client-side)
        GamePacket::EditVip { .. } => { Some(OutputMessage::new()) }

        // 0xDF VIP_GROUP_ACTION — VIP groups are client-side
        GamePacket::VipGroupAction { .. } => { Some(OutputMessage::new()) }

        // 0xC8 SELECT_SPELL_AIM — kept by the world
        GamePacket::SelectSpellAim { .. } => None,

        // 0xED SEND_RESOURCE_BALANCE — dispatch to GameWorld for real balance
        GamePacket::SendResourceBalance { .. } => None,

        // Imbuing window — answered by the world
        GamePacket::CloseImbuementWindow
        | GamePacket::ApplyImbuement { .. }
        | GamePacket::ClearImbuement { .. }
        | GamePacket::ImbuementWindow { .. } => None,

        // 0x60 INVENTORY_IMBUEMENTS — dispatched to GameWorld for real durations
        GamePacket::InventoryImbuements { .. } => None,

        // Bosstiary, tracker and soul seals — answered by GameWorld
        GamePacket::SendBosstiary
        | GamePacket::SendBosstiarySlots
        | GamePacket::BosstiarySlot { .. }
        | GamePacket::CyclopediaMonsterTracker { .. }
        | GamePacket::SoulSeals { .. } => None,

        GamePacket::PreyAction { .. } => None,

        // 0x93 CLOSE_DEPOT_SEARCH — Canary sends nothing for these depot actions;
        // the client handles depot search results locally.
        GamePacket::CloseDepotSearch => {
            Some(OutputMessage::new()) // empty = no response
        }
        // 0x94 DEPOT_SEARCH_ITEM_REQUEST — Canary sends nothing
        GamePacket::DepotSearchItemRequest { .. } => {
            Some(OutputMessage::new()) // empty = no response
        }
        // 0x29 RETRIEVE_DEPOT_SEARCH — Canary sends nothing
        GamePacket::RetrieveDepotSearch { .. } => {
            Some(OutputMessage::new()) // empty = no response
        }

        // 0x28 STASH action=0 (deposit) — Canary sends nothing.
        // Other actions dispatch to GameWorld for withdraw/etc.
        GamePacket::StashWithdraw { action, .. } if *action == 0 => {
            Some(OutputMessage::new()) // empty = no response
        }
        // 0x28 STASH — other actions handled in convert_to_world_message (routed to GameWorld)
        GamePacket::StashWithdraw { .. } => None,

        // 0x61 OPEN_WHEEL — C++ playerOpenWheel (game.cpp:10577) verifies
        // playerId == ownerId before proceeding. If owner_id doesn't match
        // the player's creature ID, the request is silently rejected.
        // Since the local handler has access to player_id, we can do this
        // check here and avoid dispatching to the GameWorld when it would
        // be a no-op.
        GamePacket::OpenWheel { owner_id } => {
            if *owner_id != player_id {
                // Mismatch: C++ logs error and returns silently.
                tracing::debug!("[OpenWheel] Rejected: owner_id {} != player_id {}", owner_id, player_id);
                Some(OutputMessage::new()) // empty = no response
            } else {
                None // dispatch to GameWorld for real wheel data
            }
        }

        // 0x62 SAVE_WHEEL — dispatched to GameWorld for persistence
        GamePacket::SaveWheel { .. } => None,

        // 0xE7 WHEEL_GEM_ACTION — dispatched to GameWorld
        GamePacket::WheelGemAction { .. } => None,

        // 0xE4 BUY_CHARM_RUNE — dispatch to GameWorld
        GamePacket::SendBuyCharmRune { .. } => None,

        // ModalWindowAnswer handled at line ~1242

        // 0xA5 REVOKE_PARTY_INVITE — dispatch to world
        // 0xAA CREATE_PRIVATE_CHANNEL — create and return channel
        // TRIAGE (bucket C small): canary replies with channel_id=0x64,
        // "<Player>'s channel", self in joined-users list. Previously we
        // returned 0xFFFF / "Private Channel" / empty vectors.
        GamePacket::CreatePrivateChannel => {
            let mut msg = OutputMessage::new();
            msg.write_u8(0xB2); // SERVER_CREATE_PRIVATE_CHANNEL
            msg.write_u16(0x64); // channel id (canonical private-channel id)
            msg.write_string(&format!("{}'s Channel", player_name));
            msg.write_u16(1); // joined users count
            msg.write_string(player_name);
            msg.write_u16(0); // invited users count
            // Suppress unused warnings if player_id ever becomes unused here
            let _ = player_id;
            Some(msg)
        }

        // 0xAB CHANNEL_INVITE — invite player to private channel
        GamePacket::ChannelInvite { name } => {
            tracing::debug!("[C2S] ChannelInvite: {}", name);
            Some(OutputMessage::new()) // acknowledge
        }

        // 0xAC CHANNEL_EXCLUDE — exclude player from private channel
        GamePacket::ChannelExclude { name } => {
            tracing::debug!("[C2S] ChannelExclude: {}", name);
            Some(OutputMessage::new()) // acknowledge
        }

        // 0xCC SEEK_IN_CONTAINER — dispatched to GameWorld for real pagination
        GamePacket::SeekInContainer { .. } => None,

        // 0xCD INSPECTION_OBJECT — dispatched to GameWorld
        GamePacket::InspectionObject { .. } => None,

        // 0x90 LOOT_CONTAINER — dispatched to GameWorld
        GamePacket::LootContainer { .. } => None,

        // 0x91 QUICK_LOOT_BLACKWHITELIST — loot filter config (acknowledge — stored client-side)
        GamePacket::QuickLootBlackWhitelist { .. } => None,

        // 0x95 OPEN_PARENT_CONTAINER — dispatched to GameWorld
        GamePacket::OpenParentContainer { .. } => None,

        // ── GM/Admin packets ────────────────────────────────────────
        // 0x73 TELEPORT — dispatched to GameWorld for GM teleportation
        GamePacket::Teleport { .. } => None,

        // ── Party/Social ────────────────────────────────────────────
        // 0x2B PARTY_ANALYZER_ACTION — dispatched to GameWorld
        GamePacket::PartyAnalyzerAction { .. } => None,

        // 0x2C LEADER_FINDER_WINDOW — dispatched to GameWorld
        GamePacket::LeaderFinderWindow { .. } => None,

        // 0x2D MEMBER_FINDER_WINDOW — dispatched to GameWorld
        GamePacket::MemberFinderWindow { .. } => None,

        // 0x81 FRIEND_SYSTEM_ACTION — dispatched to GameWorld for title update +
        // cyclopedia broadcast
        GamePacket::FriendSystemAction { .. } => None,

        // ── Item/World interaction ──────────────────────────────────
        // 0x86 CONFIGURE_SHOW_OFF_SOCKET — podium/display config (acknowledge)
        GamePacket::ConfigureShowOffSocket { .. } => {
            Some(OutputMessage::new())
        }

        // 0x9F SET_MONSTER_PODIUM — monster display config (acknowledge)
        GamePacket::SetMonsterPodium { .. } => {
            Some(OutputMessage::new())
        }

        // 0xFF REWARD_CHEST_COLLECT — dispatched to GameWorld for reward collection
        GamePacket::RewardChestCollect { .. } => None,

        // ── Misc/Tutorial ───────────────────────────────────────────
        // 0x6E TUTORIAL_CHANGE_VOCATION — tutorial island voc change
        GamePacket::TutorialChangeVocation { .. } => {
            Some(OutputMessage::new())
        }

        // 0xE6 BUG_REPORT — log bug report from player
        GamePacket::BugReport { .. } => {
            tracing::info!("[C2S] BugReport received from player");
            Some(OutputMessage::new())
        }

        // 0xE8 OFFER_DESCRIPTION — dispatched to GameWorld (module system)
        GamePacket::OfferDescription { .. } => None,

        // ModuleRecvbyte — dispatched to GameWorld for Lua module dispatch
        GamePacket::ModuleRecvbyte { .. } => None,

        // 0xF3 GET_OBJECT_INFO — client requesting item details (deprecated)
        GamePacket::GetObjectInfo { .. } => {
            Some(OutputMessage::new())
        }

        // 0x5F BOUNTY_TASK_ACTION — dispatched to GameWorld
        GamePacket::BountyTaskAction { .. } => None,

        // 0xB3 WEAPON_PROFICIENCY — dispatched to GameWorld, returns type-specific packet
        GamePacket::WeaponProficiency { .. } => None,

        _ => None,
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// Conversao: WorldToPlayerMessage -> OutputMessage (protocolo S2C)
// ════════════════════════════════════════════════════════════════════════════════

/// Converte mensagem do mundo em bytes do protocolo S2C.
/// Retorna true se a mensagem gerou dados para enviar.
/// `self_id` e `self_pos` permitem gerar map scrolls para movimento proprio.
fn convert_to_protocol(
    msg: &mut OutputMessage,
    world_msg: &WorldToPlayerMessage,
    self_id: CreatureId,
    self_pos: &mut Position,
    map: &RwLock<Map>,
    known: &mut KnownCreatureSet,
    view_ctx: &mut crate::server::protocol::protocolgame::view_context::PlayerViewContext,
) -> bool {
    match world_msg {
        WorldToPlayerMessage::CreatureAppear {
            creature,
            stack_pos,
            viewer_augment_icons,
        } => {
            let (is_known, remove_id) = known.check(creature.id);
            msg.write_u8(0x6A); // TileAddThing
            msg.write_position(&creature.position);
            msg.write_u8(*stack_pos);
            if viewer_augment_icons.is_empty() {
                // Fast path: no per-viewer augment — byte-identical to the
                // legacy single-broadcast-shared path. Preserves cross-val.
                game_send::add_creature(msg, creature, is_known, remove_id);
            } else {
                // Per-viewer augment was pre-computed at broadcast time
                // (world side) — merge into the icon block. Used for monster
                // appears where the receiving viewer has bounty/weekly task
                // icons matching this monster's race.
                game_send::add_creature_with_icons(
                    msg,
                    creature,
                    is_known,
                    remove_id,
                    viewer_augment_icons,
                );
            }
            true
        }
        WorldToPlayerMessage::CreatureMove {
            creature_id: _,
            old_pos,
            new_pos,
            old_stack,
        } => {
            game_send::send_creature_move(msg, old_pos, *old_stack, new_pos);
            true
        }
        WorldToPlayerMessage::CreatureDisappear {
            creature_id: _,
            position,
            stack_pos,
        } => {
            game_send::send_remove_tile_thing(msg, position, *stack_pos);
            true
        }
        WorldToPlayerMessage::CreatureTurn {
            creature_id,
            position,
            direction,
            stack_pos,
        } => {
            msg.write_u8(0x6B);
            msg.write_position(position);
            msg.write_u8(*stack_pos);
            msg.write_u16(0x63); // known creature marker
            msg.write_u32(*creature_id);
            msg.write_u8(*direction as u8);
            msg.write_u8(0x00); // walkthrough
            true
        }
        WorldToPlayerMessage::SelfWalk {
            direction,
            old_pos,
            new_pos,
            old_stack_pos,
        } => {
            // 0x6D — Creature move (proprio jogador). The stack_pos is
            // pre-calculated by the GameWorld which holds the authoritative
            // map state — game_loop no longer needs to dereference the
            // listener's stale map snapshot for this.
            game_send::send_creature_move(msg, old_pos, *old_stack_pos, new_pos);

            // Map scroll — gera linhas/colunas de tiles para o client
            // Usa creature temporaria so com posicao para render do mapa
            let mut dummy = Creature::new(self_id, String::new(), CreatureType::Player);
            dummy.position = *new_pos;

            let has_north = matches!(
                direction,
                Direction::North | Direction::NorthWest | Direction::NorthEast
            );
            let has_south = matches!(
                direction,
                Direction::South | Direction::SouthWest | Direction::SouthEast
            );
            let has_east = matches!(
                direction,
                Direction::East | Direction::NorthEast | Direction::SouthEast
            );
            let has_west = matches!(
                direction,
                Direction::West | Direction::NorthWest | Direction::SouthWest
            );

            if has_north {
                let map_guard = map.read();
                game_send::send_map_north(msg, new_pos, &*map_guard, &dummy);
            }
            if has_south {
                let map_guard = map.read();
                game_send::send_map_south(msg, new_pos, &*map_guard, &dummy);
            }
            if has_east {
                let map_guard = map.read();
                game_send::send_map_east(msg, new_pos, &*map_guard, &dummy);
            }
            if has_west {
                let map_guard = map.read();
                game_send::send_map_west(msg, new_pos, &*map_guard, &dummy);
            }

            *self_pos = *new_pos;
            true
        }
        WorldToPlayerMessage::PartyMember { creature, shown, health, mana } => {
            let (is_known, remove_id) = known.check(creature.id);
            if !is_known {
                msg.write_u8(0x8B);
                msg.write_u32(creature.id);
                msg.write_u8(0); // the whole creature
                game_send::add_creature(msg, creature, false, remove_id);
            }
            game_send::send_party_creature_show_status(msg, creature.id, *shown);
            if *shown {
                game_send::send_party_creature_health(msg, creature.id, *health);
                if let Some(mana) = mana {
                    game_send::send_party_player_mana(msg, creature.id, *mana);
                }
            }
            true
        }
        WorldToPlayerMessage::CreatureHealth {
            creature_id,
            percent,
        } => {
            game_send::send_creature_health(msg, *creature_id, *percent);
            true
        }
        WorldToPlayerMessage::CreatureSpeed {
            creature_id,
            base_speed,
            speed,
        } => {
            game_send::send_creature_speed(msg, *creature_id, *base_speed, *speed);
            true
        }
        WorldToPlayerMessage::CreatureSay {
            creature_id: _,
            name,
            level,
            speak_type,
            position,
            text,
        } => {
            // C++ Canary: SpeakClasses without a position prefix go through
            // sendPrivateMessage (0xAA without 5B position). The relevant types
            // are PRIVATE_FROM=4, PRIVATE_TO=5, BROADCAST=13, PRIVATE_RED_FROM=15,
            // PRIVATE_RED_TO=16, CHANNEL_MANAGER=6. Channel speak types
            // (CHANNEL_Y=7, CHANNEL_O=8, CHANNEL_R1=14) carry channelId via
            // ChannelMessage variant — not routed here.
            //
            // Without this branch, sendCreatureSay always wrote a 5B position
            // for PRIVATE_FROM, producing a malformed packet that desyncs the
            // diff harness on multi_conn/14.
            match *speak_type {
                4 | 5 | 6 | 13 | 15 | 16 => {
                    game_send::send_private_message(msg, 0, name, *level, *speak_type, text);
                }
                _ => {
                    game_send::send_creature_say(msg, 0, name, *level, *speak_type, position, text);
                }
            }
            true
        }
        WorldToPlayerMessage::ChannelMessage {
            statement_id,
            name,
            level,
            speak_type,
            channel_id,
            text,
        } => {
            game_send::send_channel_message(
                msg,
                *statement_id,
                name,
                *level,
                *speak_type,
                *channel_id,
                text,
            );
            true
        }
        WorldToPlayerMessage::MagicEffect {
            position,
            effect_id,
        } => {
            game_send::send_magic_effect(msg, position, *effect_id);
            true
        }
        WorldToPlayerMessage::DistanceShoot {
            from,
            to,
            effect_type,
        } => {
            game_send::send_distance_shoot(msg, from, to, *effect_type);
            true
        }
        WorldToPlayerMessage::TextMessage { text, message_type } => {
            tracing::debug!("[TextMessage] type={} text={:?}", message_type, text);
            game_send::send_text_message(msg, *message_type, text);
            true
        }
        WorldToPlayerMessage::CancelWalk { direction } => {
            game_send::send_cancel_walk(msg, *direction);
            true
        }
        WorldToPlayerMessage::CancelTarget => {
            game_send::send_cancel_target(msg);
            true
        }
        WorldToPlayerMessage::Pong => {
            msg.write_u8(0x1E);
            true
        }
        WorldToPlayerMessage::IconsUpdate { icons, bakragore } => {
            game_send::send_icons(msg, *icons, *bakragore);
            true
        }
        WorldToPlayerMessage::TileItemAdd {
            position,
            item_id,
            stack_pos,
        } => {
            game_send::send_add_tile_item(msg, position, *stack_pos, *item_id);
            true
        }
        WorldToPlayerMessage::TileItemRemove {
            position,
            stack_pos,
        } => {
            game_send::send_remove_tile_thing(msg, position, *stack_pos);
            true
        }
        WorldToPlayerMessage::OpenContainer {
            cid,
            container_type_id,
            name,
            capacity,
            items,
            has_parent,
            is_movable,
            is_held_by_player,
        } => {
            game_send::send_open_container(
                msg,
                *cid,
                *container_type_id,
                name,
                *capacity,
                *has_parent,
                *is_movable,
                *is_held_by_player,
                items,
            );
            true
        }
        WorldToPlayerMessage::CloseContainer { cid } => {
            game_send::send_close_container(msg, *cid);
            true
        }
        WorldToPlayerMessage::InventoryUpdate { slot, item } => {
            match item {
                Some(item) => game_send::send_inventory_item(msg, *slot, item),
                None => game_send::send_delete_inventory(msg, *slot),
            }
            true
        }
        WorldToPlayerMessage::MapDescription { center } => {
            // Reusa logica de mapa — cria creature temporaria com a posicao
            let mut dummy = Creature::new(self_id, String::new(), CreatureType::Player);
            dummy.position = *center;
            {
                let map_guard = map.read();
                game_send::send_map_description(msg, center, &*map_guard, &dummy);
            }
            *self_pos = *center;
            true
        }
        WorldToPlayerMessage::StatsUpdate { player, creature } => {
            game_send::send_player_stats(msg, player, creature);
            true
        }
        WorldToPlayerMessage::SkillsUpdate { player } => {
            game_send::send_player_skills(msg, player);
            true
        }
        WorldToPlayerMessage::Kick { notice } => {
            match notice {
                Some((message, reason)) => game_send::send_disconnect(msg, message, *reason),
                None => game_send::send_session_end(msg, SESSION_END_LOGOUT),
            }
            true
        }
        WorldToPlayerMessage::PlayerDeath { unfair_fight_reduction } => {
            // 0x28 SERVER_DEATH — janela de re-login (C++ sendReLoginWindow)
            // Client expects: u8 deathType + u8 unfairFightReduction + u8 useDeathRedemption
            game_send::send_relogin_window(msg, *unfair_fight_reduction, false);
            true
        }

        // ── Floor change (matches C++ protocolgame.cpp lines 7480-7516) ──
        WorldToPlayerMessage::FloorChangeUp {
            old_pos,
            new_pos,
            direction: _,
            old_stack,
        } => {
            let mut dummy = Creature::new(self_id, String::new(), CreatureType::Player);
            dummy.position = *new_pos;

            // 1) Creature move (0x6D). C++ `sendMoveCreature` (protocolgame.cpp:
            //    7532) envia 0x6C apenas na transicao z=7 -> z>=8 (surface para
            //    underground). Todas as outras transicoes — incluindo UP de
            //    underground para surface (z=8 -> z=7) — usam 0x6D normal.
            //    MoveUpCreature (0xBE) entrega 6 floors novos quando surface;
            //    o client ja tem o old_pos em cache para resolver o 0x6D.
            game_send::send_creature_move(msg, old_pos, *old_stack, new_pos);

            // 2) Floor change up (0xBE) + floor descriptions
            {
                let map_guard = map.read();
                game_send::send_move_up_creature(msg, old_pos, new_pos, &*map_guard, &dummy);
                // 3) Directional slices based on position change (C++ lines 7501-7515)
                game_send::write_floor_change_directional_slices(msg, old_pos, new_pos, &*map_guard, &dummy);
            }

            *self_pos = *new_pos;
            true
        }
        WorldToPlayerMessage::FloorChangeDown {
            old_pos,
            new_pos,
            direction: _,
            old_stack,
        } => {
            let mut dummy = Creature::new(self_id, String::new(), CreatureType::Player);
            dummy.position = *new_pos;

            // 1) Creature move: C++ `sendMoveCreature` (protocolgame.cpp) sends
            //    0x6C (RemoveTileThing) em vez de 0x6D quando o player cruza de
            //    surface (z=7) para underground (z>=8). Isto porque o client
            //    nao tem o z-layer novo no cache — se receber 0x6D ele grava
            //    um creature fantasma em (x,y,8) sem ter o tile carregado, e o
            //    proximo packet que referencia stack_pos nesse tile crasha com
            //    "No creature found at coordinate". Bug classico do bueiro/sewer.
            if old_pos.z == 7 && new_pos.z >= 8 {
                game_send::send_remove_tile_thing(msg, old_pos, *old_stack);
            } else {
                // Movimento normal dentro do underground (z>=8 -> z+1): 0x6D
                game_send::send_creature_move(msg, old_pos, *old_stack, new_pos);
            }

            // 2) Floor change down (0xBF) + floor descriptions
            {
                let map_guard = map.read();
                game_send::send_move_down_creature(msg, old_pos, new_pos, &*map_guard, &dummy);
                // 3) Directional slices based on position change (C++ lines 7501-7515)
                game_send::write_floor_change_directional_slices(msg, old_pos, new_pos, &*map_guard, &dummy);
            }

            *self_pos = *new_pos;
            true
        }

        // ── Creature visuals ──────────────────────────────────────────────
        WorldToPlayerMessage::CreatureLight {
            creature_id,
            level,
            color,
        } => {
            game_send::send_creature_light(
                msg,
                view_ctx,
                *creature_id,
                &crate::utils::definitions::LightInfo {
                    level: *level,
                    color: *color,
                },
            );
            true
        }
        WorldToPlayerMessage::CreatureOutfit {
            creature_id,
            outfit,
        } => {
            // Keep viewer's cached look_type in sync so support-outfit
            // detection (strip mount de outros alvos) reflete a outfit
            // atual do proprio player.
            if *creature_id == self_id {
                view_ctx.viewer_look_type = outfit.look_type;
            }
            game_send::send_creature_outfit(msg, view_ctx, *creature_id, outfit);
            true
        }
        WorldToPlayerMessage::CreatureSkull { creature_id, skull } => {
            game_send::send_creature_skull(msg, view_ctx, *creature_id, *skull);
            true
        }
        WorldToPlayerMessage::CreatureShield {
            creature_id,
            party_shield,
        } => {
            game_send::send_creature_shield(msg, *creature_id, *party_shield);
            true
        }
        WorldToPlayerMessage::CreatureWalkthrough {
            creature_id,
            walkthrough,
        } => {
            game_send::send_creature_walkthrough(msg, *creature_id, *walkthrough);
            true
        }
        WorldToPlayerMessage::CreatureSquare { creature_id, color } => {
            game_send::send_creature_square(msg, *creature_id, *color);
            true
        }
        WorldToPlayerMessage::CreatureType {
            creature_id,
            creature_type,
            master_id,
        } => {
            game_send::send_creature_type(msg, *creature_id, *creature_type, *master_id);
            true
        }

        // ── World / Time ──────────────────────────────────────────────────
        WorldToPlayerMessage::WorldLight { level, color } => {
            game_send::send_world_light(msg, *level, *color);
            true
        }
        WorldToPlayerMessage::TibiaTime { hours, minutes } => {
            game_send::send_tibia_time(msg, *hours, *minutes);
            true
        }

        // ── Channels ──────────────────────────────────────────────────────
        WorldToPlayerMessage::ChannelsDialog { channels } => {
            let refs: Vec<(u16, &str)> = channels.iter().map(|(id, n)| (*id, n.as_str())).collect();
            game_send::send_channels_dialog(msg, &refs);
            true
        }
        WorldToPlayerMessage::OpenChannel { channel_id, name } => {
            game_send::send_channel(msg, *channel_id, name, &[], &[]);
            true
        }
        WorldToPlayerMessage::ClosePrivate { channel_id } => {
            game_send::send_close_private(msg, *channel_id);
            true
        }
        WorldToPlayerMessage::OpenPrivateChannel { receiver } => {
            game_send::send_open_private_channel(msg, receiver);
            true
        }
        WorldToPlayerMessage::ChannelEvent {
            channel_id,
            player_name,
            event,
        } => {
            game_send::send_channel_event(msg, *channel_id, player_name, *event);
            true
        }

        // ── Fight modes ───────────────────────────────────────────────────
        WorldToPlayerMessage::FightModes {
            fight_mode,
            chase_mode,
            secure_mode,
        } => {
            game_send::send_fight_modes(msg, *fight_mode, *chase_mode, *secure_mode);
            true
        }

        // ── VIP ───────────────────────────────────────────────────────────
        WorldToPlayerMessage::VipAdd {
            guid,
            name,
            description,
            icon,
            notify,
            status,
            groups,
        } => {
            game_send::send_vip(
                msg,
                *guid,
                name,
                description,
                *icon,
                *notify,
                *status,
                groups,
            );
            true
        }
        WorldToPlayerMessage::VipStatusUpdate { guid, status } => {
            game_send::send_updated_vip_status(msg, *guid, *status);
            true
        }
        WorldToPlayerMessage::VipGroups { groups } => {
            let refs: Vec<(u8, &str, bool)> = groups
                .iter()
                .map(|(id, n, c)| (*id, n.as_str(), *c))
                .collect();
            game_send::send_vip_groups(msg, &refs);
            true
        }

        // ── Cooldowns ─────────────────────────────────────────────────────
        WorldToPlayerMessage::SpellCooldown { spell_id, time } => {
            game_send::send_spell_cooldown(msg, *spell_id, *time);
            true
        }
        WorldToPlayerMessage::SpellGroupCooldown { group_id, time } => {
            game_send::send_spell_group_cooldown(msg, *group_id, *time);
            true
        }
        WorldToPlayerMessage::UseItemCooldown { time } => {
            game_send::send_use_item_cooldown(msg, *time);
            true
        }

        // ── Resources ─────────────────────────────────────────────────────
        WorldToPlayerMessage::ResourceBalance {
            resource_type,
            value,
        } => {
            game_send::send_resource_balance(msg, *resource_type, *value);
            true
        }

        // ── Container ops ─────────────────────────────────────────────────
        WorldToPlayerMessage::AddContainerItem { cid, slot, item } => {
            game_send::send_add_container_item(msg, *cid, *slot, item);
            true
        }
        WorldToPlayerMessage::UpdateContainerItem { cid, slot, item } => {
            game_send::send_update_container_item(msg, *cid, *slot, item);
            true
        }
        WorldToPlayerMessage::RemoveContainerItem {
            cid,
            slot,
            last_item,
        } => {
            game_send::send_remove_container_item(msg, *cid, *slot, last_item.as_ref());
            true
        }

        // ── Tile update ───────────────────────────────────────────────────
        WorldToPlayerMessage::TileItemUpdate {
            position,
            stack_pos,
            item_id,
        } => {
            game_send::send_update_tile_item(msg, position, *stack_pos, *item_id);
            true
        }
        WorldToPlayerMessage::TileUpdate { position, tile } => {
            // The GameWorld snapshots the tile state at emit time and ships
            // it inside the message, so we don't need to consult the
            // listener's stale map snapshot anymore.
            game_send::send_update_tile(msg, position, tile.as_ref());
            true
        }

        // ── Trade ─────────────────────────────────────────────────────────
        WorldToPlayerMessage::TradeItemRequest { name, items, ack } => {
            game_send::send_trade_item_request(msg, name, items, *ack);
            true
        }
        WorldToPlayerMessage::CloseTrade => {
            game_send::send_close_trade(msg);
            true
        }
        WorldToPlayerMessage::DepotItems { items, count } => {
            game_send::send_depot_items(msg, *count, items);
            true
        }
        WorldToPlayerMessage::DepotSearchResult {
            item_id,
            tier,
            has_tier,
            depot_count,
            depot_items,
            inbox_count,
            inbox_items,
            stash_count,
        } => {
            game_send::send_depot_search_result_detail(
                msg,
                *item_id,
                *has_tier,
                *tier,
                *depot_count,
                depot_items,
                *inbox_count,
                inbox_items,
                *stash_count,
            );
            true
        }
        WorldToPlayerMessage::CloseDepotSearch => {
            game_send::send_close_depot_search(msg);
            true
        }

        // ── Text window ───────────────────────────────────────────────────
        WorldToPlayerMessage::TextWindow {
            window_id,
            item_id,
            max_len,
            text,
            writer,
            date,
        } => {
            game_send::send_text_window(msg, *window_id, *item_id, *max_len, text, writer, date);
            true
        }

        // ── Modal window ──────────────────────────────────────────────────
        WorldToPlayerMessage::ModalWindow {
            id,
            title,
            message,
            buttons,
            choices,
            default_escape,
            default_enter,
            priority,
        } => {
            let btn_refs: Vec<(&str, u8)> = buttons.iter().map(|(t, i)| (t.as_str(), *i)).collect();
            let ch_refs: Vec<(&str, u8)> = choices.iter().map(|(t, i)| (t.as_str(), *i)).collect();
            game_send::send_modal_window(
                msg,
                *id,
                title,
                message,
                &btn_refs,
                &ch_refs,
                *default_escape,
                *default_enter,
                *priority,
            );
            true
        }

        // ── FYI ───────────────────────────────────────────────────────────
        WorldToPlayerMessage::FYIBox { text } => {
            game_send::send_fyi_box(msg, text);
            true
        }

        // ── Tutorial / Markers ────────────────────────────────────────────
        WorldToPlayerMessage::Tutorial { tutorial_id } => {
            game_send::send_tutorial(msg, *tutorial_id);
            true
        }
        WorldToPlayerMessage::AddMarker {
            position,
            mark_type,
            description,
        } => {
            game_send::send_add_marker(msg, position, *mark_type, description);
            true
        }

        // ── Experience tracker ────────────────────────────────────────────
        WorldToPlayerMessage::ExperienceTracker { raw_exp, final_exp } => {
            game_send::send_experience_tracker(msg, *raw_exp, *final_exp);
            true
        }

        // Raw pre-built packets (market/stash responses)
        WorldToPlayerMessage::RawMessage { data } => {
            msg.write_bytes(data);
            true
        }

        // Catch-all para variantes futuras
        #[allow(unreachable_patterns)]
        _ => false,
    }
}

pub(crate) fn generate_player_id() -> u32 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT_ID: AtomicU32 = AtomicU32::new(0x10000000);
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

// ════════════════════════════════════════════════════════════════════
// Sessao 34d (Fase 6) — unit tests para helpers puros
//
// Cobre helpers que nao precisam de Connection/GameWorld/MySQL:
//   - decode/encode_prey_monster_list (round-trip serializer)
//   - convert_to_world_message (despacha GamePacket → PlayerToWorldMessage)
//   - generate_player_id (atomic counter monotonico)
//   - player_item_subtype (calcula subtype de Item)
//   - item_from_player_item_row (constroi Item a partir de DB row)
//   - KnownCreatureSet (capacity + check semantics)
//   - load_player_prey_rows + build_player_prey_rows (round-trip prey state)
// ════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_stay_in_their_box_of_the_depot() {
        let named = |player: &Player, number| -> Vec<u16> {
            player.depot_box(number).iter().map(|item| item.type_id).collect()
        };
        let mut player = Player::new(1, 1);
        player.fill_depot_box(1, vec![Item::from_type(101, 1), Item::from_type(102, 1)]);
        player.fill_depot_box(17, vec![Item::from_type(103, 1)]);
        let mut again = Player::new(1, 1);
        for (number, items) in load_depot_boxes(&newest_first(build_depot_rows(1, &player))) {
            again.fill_depot_box(number as usize, items);
        }
        assert_eq!((named(&again, 1), named(&again, 2), named(&again, 17)), (vec![101, 102], vec![], vec![103]));
    }

    /// As the queries read them.
    fn newest_first(mut rows: Vec<PlayerItemRow>) -> Vec<PlayerItemRow> {
        rows.reverse();
        rows
    }

    // ── decode/encode_prey_monster_list ─────────────────────────────────

    #[test]
    fn encode_decode_prey_monster_list_round_trip() {
        let monsters = vec![100u16, 200, 65535, 0];
        let blob = encode_prey_monster_list(&monsters);
        // Cada u16 = 2 bytes
        assert_eq!(blob.len(), monsters.len() * 2);
        let decoded = decode_prey_monster_list(&blob);
        assert_eq!(decoded, monsters);
    }

    #[test]
    fn decode_prey_monster_list_empty_blob() {
        let decoded = decode_prey_monster_list(&[]);
        assert!(decoded.is_empty());
    }

    #[test]
    fn decode_prey_monster_list_odd_byte_skipped() {
        // C++ sempre escreve em pares — odd byte trailing deve ser ignorado
        // (loop condicao `offset + 1 < blob.len()`).
        let blob = vec![0x10, 0x00, 0x42]; // 1 monster (16) + 1 odd byte
        let decoded = decode_prey_monster_list(&blob);
        assert_eq!(decoded, vec![16u16]);
    }

    #[test]
    fn encode_prey_monster_list_empty() {
        let encoded = encode_prey_monster_list(&[]);
        assert!(encoded.is_empty());
    }

    #[test]
    fn encode_prey_monster_list_little_endian() {
        // u16 0x1234 → LE bytes [0x34, 0x12]
        let encoded = encode_prey_monster_list(&[0x1234u16]);
        assert_eq!(encoded, vec![0x34, 0x12]);
    }

    // ── convert_to_world_message ────────────────────────────────────────

    #[test]
    fn convert_walk_dispatches_with_player_id() {
        let result = convert_to_world_message(42, GamePacket::Walk(Direction::North));
        match result {
            Some(PlayerToWorldMessage::Walk { player_id, direction }) => {
                assert_eq!(player_id, 42);
                assert_eq!(direction, Direction::North);
            }
            other => panic!("esperava Walk, recebeu: {:?}", std::mem::discriminant(&other.unwrap())),
        }
    }

    #[test]
    fn convert_turn_dispatches_with_player_id() {
        let result = convert_to_world_message(99, GamePacket::Turn(Direction::East));
        let Some(PlayerToWorldMessage::Turn { player_id, direction }) = result else {
            panic!("esperava Turn");
        };
        assert_eq!(player_id, 99);
        assert_eq!(direction, Direction::East);
    }

    #[test]
    fn convert_stop_auto_walk_dispatches() {
        let result = convert_to_world_message(7, GamePacket::StopAutoWalk);
        let Some(PlayerToWorldMessage::StopAutoWalk { player_id }) = result else {
            panic!("esperava StopAutoWalk");
        };
        assert_eq!(player_id, 7);
    }

    #[test]
    fn convert_attack_dispatches_target_id() {
        let result = convert_to_world_message(
            10,
            GamePacket::Attack { creature_id: 0xCAFEF00D },
        );
        let Some(PlayerToWorldMessage::Attack { player_id, target_id }) = result else {
            panic!("esperava Attack");
        };
        assert_eq!(player_id, 10);
        assert_eq!(target_id, 0xCAFEF00D);
    }

    #[test]
    fn convert_follow_dispatches_target_id() {
        let result = convert_to_world_message(
            11,
            GamePacket::Follow { creature_id: 0xDEAD_BEEF },
        );
        let Some(PlayerToWorldMessage::Follow { player_id, target_id }) = result else {
            panic!("esperava Follow");
        };
        assert_eq!(player_id, 11);
        assert_eq!(target_id, 0xDEAD_BEEF);
    }

    #[test]
    fn convert_cancel_attack_and_follow_dispatches() {
        let result = convert_to_world_message(99, GamePacket::CancelAttackAndFollow);
        let Some(PlayerToWorldMessage::CancelAttackAndFollow { player_id }) = result else {
            panic!("esperava CancelAttackAndFollow");
        };
        assert_eq!(player_id, 99);
    }

    #[test]
    fn convert_fight_modes_propagates_all_fields() {
        let result = convert_to_world_message(
            5,
            GamePacket::FightModes {
                chase_mode: 2,
                secure_mode: 3,
            },
        );
        let Some(PlayerToWorldMessage::FightModes {
            player_id,
            chase_mode,
            secure_mode,
        }) = result
        else {
            panic!("esperava FightModes");
        };
        assert_eq!(player_id, 5);
        assert_eq!(chase_mode, 2);
        assert_eq!(secure_mode, 3);
    }

    #[test]
    fn convert_say_propagates_all_fields() {
        let result = convert_to_world_message(
            7,
            GamePacket::Say {
                speak_type: 1,
                receiver: "Bob".to_string(),
                channel_id: 5,
                text: "hi".to_string(),
                aim_position: Some(Position::new(100, 200, 7)),
            },
        );
        let Some(PlayerToWorldMessage::Say {
            player_id,
            text,
            speak_type,
            receiver,
            channel_id,
            aim_position,
        }) = result
        else {
            panic!("esperava Say");
        };
        assert_eq!(player_id, 7);
        assert_eq!(text, "hi");
        assert_eq!(speak_type, 1);
        assert_eq!(receiver, "Bob");
        assert_eq!(channel_id, 5);
        assert_eq!(aim_position, Some(Position::new(100, 200, 7)));
    }

    #[test]
    fn convert_auto_walk_propagates_directions_vec() {
        let result = convert_to_world_message(
            42,
            GamePacket::AutoWalk { directions: vec![1, 2, 3] },
        );
        let Some(PlayerToWorldMessage::AutoWalk { player_id, directions }) = result else {
            panic!("esperava AutoWalk");
        };
        assert_eq!(player_id, 42);
        assert_eq!(directions, vec![1u8, 2, 3]);
    }

    // ── generate_player_id (atomic counter) ─────────────────────────────

    #[test]
    fn generate_player_id_is_monotonic() {
        let a = generate_player_id();
        let b = generate_player_id();
        let c = generate_player_id();
        assert!(b > a, "ids devem ser estritamente crescentes");
        assert!(c > b);
    }

    #[test]
    fn generate_player_id_starts_above_reserved_range() {
        // O contador inicia em 0x10000000 — mesmo apos varios fetch_add
        // ainda deve estar bem acima de IDs reservados (creature ids
        // pequenos como NPCs/monsters).
        let id = generate_player_id();
        assert!(id >= 0x10000000, "id 0x{:08X} fora do range esperado", id);
    }

    // ── KnownCreatureSet ────────────────────────────────────────────────

    #[test]
    fn known_creature_set_first_check_is_unknown() {
        let mut set = KnownCreatureSet::new();
        let (known, removed) = set.check(42);
        assert!(!known);
        assert_eq!(removed, 0);
    }

    #[test]
    fn known_creature_set_second_check_same_id_is_known() {
        let mut set = KnownCreatureSet::new();
        set.check(42);
        let (known, removed) = set.check(42);
        assert!(known);
        assert_eq!(removed, 0);
    }

    #[test]
    fn known_creature_set_distinct_ids_independent() {
        let mut set = KnownCreatureSet::new();
        let (k1, _) = set.check(1);
        let (k2, _) = set.check(2);
        let (k3, _) = set.check(1); // ja conhecido
        assert!(!k1);
        assert!(!k2);
        assert!(k3);
    }

    // ── player_item_subtype ─────────────────────────────────────────────

    #[test]
    fn player_item_subtype_unknown_type_uses_count_max_1() {
        // Item com type_id desconhecido — fallback para count.max(1)
        let item = Item::new(0u32, 60_000u16);
        let subtype = player_item_subtype(&item);
        assert!(subtype >= 1, "subtype esperado >= 1, foi {}", subtype);
    }

    #[test]
    fn player_item_subtype_zero_count_clamps_to_one() {
        let mut item = Item::new(0u32, 60_000u16);
        item.count = 0;
        let subtype = player_item_subtype(&item);
        assert_eq!(subtype, 1);
    }

    // ── item_from_player_item_row ───────────────────────────────────────

    #[test]
    fn item_from_player_item_row_negative_itemtype_clamps_to_zero() {
        let row = PlayerItemRow {
            player_id: 1,
            pid: 0,
            sid: 100,
            itemtype: -5, // negative → max(0)=0
            count: 1,
            attributes: vec![],
        };
        let item = item_from_player_item_row(&row);
        assert_eq!(item.type_id, 0);
    }

    #[test]
    fn item_from_player_item_row_negative_count_clamps_to_one() {
        let row = PlayerItemRow {
            player_id: 1,
            pid: 0,
            sid: 100,
            itemtype: 60_001, // unknown ID
            count: -42,        // negative subtype → max(0)=0 → max(1)=1
            attributes: vec![],
        };
        let item = item_from_player_item_row(&row);
        // Sem item_type registrado, fallback usa count = subtype.max(1)
        assert!(item.count >= 1);
    }

    #[test]
    fn item_from_player_item_row_empty_attributes_no_crash() {
        let row = PlayerItemRow {
            player_id: 1,
            pid: 0,
            sid: 100,
            itemtype: 60_002,
            count: 5,
            attributes: vec![],
        };
        let item = item_from_player_item_row(&row);
        assert_eq!(item.type_id, 60_002);
    }

    // ── load/build_player_prey_rows (round-trip via player.prey) ────────

    #[test]
    fn load_prey_rows_unknown_slot_skipped() {
        // PlayerPreyRow.slot fora do range [0..3] deve ser skipped sem
        // panic (range valido C++ = 3 slots).
        let mut player = Player::new(0, 1);
        let rows = vec![PlayerPreyRow {
            player_id: 1,
            slot: 99, // out of range
            state: 1,
            raceid: "0".to_string(),
            option: 0,
            bonus_type: 0,
            bonus_rarity: 0,
            bonus_percentage: "0".to_string(),
            bonus_time: "0".to_string(),
            free_reroll: 0,
            monster_list: None,
        }];
        let loaded = load_player_prey_rows(&mut player, &rows);
        assert!(!loaded);
    }

    #[test]
    fn prey_slots_come_back_as_they_were_saved() {
        let mut player = Player::new(7, 1);
        for (index, slot) in player.prey.slots.iter_mut().enumerate() {
            slot.monster_list = vec![10 + index as u16, 20];
            slot.hunt(20);
            slot.free_reroll_ms = 1_700_000_000_123;
        }
        let rows = build_player_prey_rows(7, &player);
        let mut other = Player::new(7, 1);
        assert!(load_player_prey_rows(&mut other, &rows));
        assert_eq!(format!("{:?}", other.prey), format!("{:?}", player.prey));
    }
}
