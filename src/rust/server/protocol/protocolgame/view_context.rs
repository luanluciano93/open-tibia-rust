//! Per-viewer context for send helpers.
//!
//! Muitos `sendXxx` do C++ (`protocolgame.cpp`) usam `player->...` dentro do
//! serializer: `isAccessPlayer()` para overrides de luz dos GMs, support outfit
//! check para strip de mount, `g_game().getWorldType()` para gate do skull em
//! PvP worlds, `knownCreatureSet` para inline full-update, etc.
//!
//! O Rust usa helpers livres (`send_creature_light(msg, ...)`) sem acesso ao
//! player — isso causa divergencias subtis vs C++ (ver
//! `tools/test_harness/audit_send_helpers_4a.md`).
//!
//! `PlayerViewContext` reune os valores **do viewer** que varios helpers
//! precisam, evitando passar 4-5 args extras em cada chamada. Os campos sao
//! cached/borrowed do listener state (game_loop.rs) — nao precisamos de uma
//! referencia `&Player` viva dentro do loop.
//!
//! Equivalente aproximado ao parametro `Player* player` implicito dos sends
//! C++.

use crate::utils::definitions::CreatureId;

/// World type (C++ `WorldType_t`).
///
/// - `Pvp` = 0 (default, world tipo Optional-PvP)
/// - `NoPvp` = 1
/// - `PvpEnforced` = 2 (hardcore)
///
/// Valor default e `Pvp` para nao quebrar fallback quando config nao foi lido.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WorldType {
    #[default]
    Pvp,
    NoPvp,
    PvpEnforced,
}

impl WorldType {
    /// Resolve world type do `config_manager::current_config()`.
    /// Nunca falha — fallback `Pvp` se config nao foi carregado.
    pub fn from_config() -> Self {
        use crate::config::config_manager;
        let Some(cfg) = config_manager::current_config() else {
            return Self::Pvp;
        };
        match cfg.world_type.to_lowercase().as_str() {
            "pvp" | "0" => Self::Pvp,
            "no-pvp" | "nopvp" | "1" => Self::NoPvp,
            "pvp-enforced" | "pvpenforced" | "2" => Self::PvpEnforced,
            _ => Self::Pvp,
        }
    }

    pub fn as_u8(self) -> u8 {
        match self {
            Self::Pvp => 0,
            Self::NoPvp => 1,
            Self::PvpEnforced => 2,
        }
    }
}

/// Contexto do viewer passado aos `send_*` helpers que precisam de branches
/// relativas ao player que esta recebendo o packet.
///
/// Construido uma vez por tick no dispatch (`convert_to_protocol`) e emprestado
/// aos helpers. Todos os campos sao snapshots — nao acessam `Arc<Mutex<...>>`
/// dentro do send (que seria hot path).
///
/// Fields:
/// - `viewer_id`: creature id do player que recebe o packet (self).
/// - `group_id`: `player.group_id` cacheado. `>=3` = access player (GM/god).
/// - `world_type`: resultado de `WorldType::from_config()` no startup do tick.
/// - `is_ot_client`: `player.is_ot_client`. Nao usado hoje nos helpers aqui
///   refatorados mas reservado para o bloco OTCR do `add_creature` (sessao
///   futura).
///
/// Notas:
/// - NAO carrega `&Player` por referencia — o listener loop nao tem o Player
///   vivo no stack (so `creature` + valores extraidos do db_player row). Se
///   precisar de mais campos no futuro, cachear no construtor.
/// - `knownCreatureSet`, `bounty_targets`, `weekly_task_target`: planejados
///   para residuos 4 e 5 do audit 4a; nao incluidos nesta sessao (POC).
#[derive(Debug, Clone, Copy)]
pub struct PlayerViewContext {
    pub viewer_id: CreatureId,
    pub group_id: u8,
    pub world_type: WorldType,
    pub is_ot_client: bool,
    /// `look_type` da outfit do viewer. Usado para detectar support outfit
    /// (GM outfits 75, 266, 302) e zerar mount do target em
    /// `send_creature_outfit`.
    pub viewer_look_type: u16,
}

impl PlayerViewContext {
    /// Construtor basico usado pelo listener loop.
    pub fn new(viewer_id: CreatureId, group_id: u8) -> Self {
        Self {
            viewer_id,
            group_id,
            world_type: WorldType::from_config(),
            is_ot_client: false,
            viewer_look_type: 0,
        }
    }

    /// Construtor com outfit look_type cacheado do Player.
    pub fn with_outfit(mut self, look_type: u16) -> Self {
        self.viewer_look_type = look_type;
        self
    }

    /// Equivalente a C++ `Player::isAccessPlayer()` — GMs e gods recebem
    /// privilegios visuais (luz plena 0xFF mesmo no escuro, bypass de PZ,
    /// etc.).
    ///
    /// No C++: `group_id >= GROUP_TYPE_GAMEMASTER (3)`.
    #[inline]
    pub fn is_access_player(&self) -> bool {
        self.group_id >= 3
    }

    /// Equivalente a C++ `Creature::isWearingSupportOutfit()` — outfits
    /// 75, 266, 302 sao reservadas para GM/tutor. Quando o viewer esta
    /// vestindo uma delas, mount dos alvos visualizados sao ocultados
    /// (replica comportamento C++).
    #[inline]
    pub fn viewer_wearing_support_outfit(&self) -> bool {
        matches!(self.viewer_look_type, 75 | 266 | 302)
    }

    /// Context "vazio" para callers internos que constroem packets sem
    /// viewer conhecido (e.g. `send_creature_emblem` que apenas repassa
    /// `add_creature`). Usa group_id=0 + world_type=Pvp (defaults seguros).
    pub fn neutral(viewer_id: CreatureId) -> Self {
        Self {
            viewer_id,
            group_id: 0,
            world_type: WorldType::Pvp,
            is_ot_client: false,
            viewer_look_type: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_player_threshold() {
        let normal = PlayerViewContext::new(1, 1);
        assert!(!normal.is_access_player());

        let tutor = PlayerViewContext::new(1, 2);
        assert!(!tutor.is_access_player(), "tutor (2) nao e access");

        let gm = PlayerViewContext::new(1, 3);
        assert!(gm.is_access_player(), "GM (3) e access");

        let god = PlayerViewContext::new(1, 6);
        assert!(god.is_access_player(), "god (6) e access");
    }

    #[test]
    fn world_type_as_u8() {
        assert_eq!(WorldType::Pvp.as_u8(), 0);
        assert_eq!(WorldType::NoPvp.as_u8(), 1);
        assert_eq!(WorldType::PvpEnforced.as_u8(), 2);
    }

    #[test]
    fn support_outfit_detect() {
        let plain = PlayerViewContext::new(1, 1).with_outfit(128);
        assert!(!plain.viewer_wearing_support_outfit());

        for lt in [75u16, 266, 302] {
            let ctx = PlayerViewContext::new(1, 3).with_outfit(lt);
            assert!(ctx.viewer_wearing_support_outfit(), "look_type {lt}");
        }
    }

    // ════════════════════════════════════════════════════════════════════════
    // Sessao 34c — Fase 5 expand
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn world_type_default_is_pvp() {
        // Spec: Pvp e o tipo padrao quando config nao foi carregado.
        let wt: WorldType = Default::default();
        assert_eq!(wt, WorldType::Pvp);
        assert_eq!(wt.as_u8(), 0);
    }

    #[test]
    fn world_type_all_variants_distinct() {
        // Garantia que as_u8 retorna valores unicos para cada variante.
        let pvp = WorldType::Pvp.as_u8();
        let no_pvp = WorldType::NoPvp.as_u8();
        let enforced = WorldType::PvpEnforced.as_u8();
        assert_ne!(pvp, no_pvp);
        assert_ne!(no_pvp, enforced);
        assert_ne!(pvp, enforced);
        // Valores especificos do C++ WorldType_t enum
        assert_eq!(pvp, 0);
        assert_eq!(no_pvp, 1);
        assert_eq!(enforced, 2);
    }

    #[test]
    fn world_type_partial_eq_and_copy() {
        // Sanity dos derives.
        let a = WorldType::PvpEnforced;
        let b = a; // Copy
        assert_eq!(a, b);
        let c: WorldType = WorldType::NoPvp;
        assert_ne!(a, c);
    }

    #[test]
    fn access_player_thresholds_full_range() {
        // C++ GROUP_TYPE_GAMEMASTER = 3. group_id < 3 = jogador comum/tutor.
        // group_id >= 3 = access (GM, sr god, god, etc).
        for gid in 0u8..=2 {
            let ctx = PlayerViewContext::new(100, gid);
            assert!(
                !ctx.is_access_player(),
                "group_id {gid} NAO deveria ser access player"
            );
        }
        for gid in 3u8..=6 {
            let ctx = PlayerViewContext::new(100, gid);
            assert!(
                ctx.is_access_player(),
                "group_id {gid} deveria ser access player"
            );
        }
    }

    #[test]
    fn neutral_constructor_has_safe_defaults() {
        // Caller que nao tem viewer real (e.g. emit por sistema interno) usa
        // neutral() — group=0, world=Pvp, no support outfit.
        let ctx = PlayerViewContext::neutral(42);
        assert_eq!(ctx.viewer_id, 42);
        assert_eq!(ctx.group_id, 0);
        assert_eq!(ctx.world_type, WorldType::Pvp);
        assert!(!ctx.is_access_player(), "neutral nao deve ser access player");
        assert!(
            !ctx.viewer_wearing_support_outfit(),
            "neutral nao deve estar com support outfit"
        );
        assert!(!ctx.is_ot_client);
        assert_eq!(ctx.viewer_look_type, 0);
    }

    #[test]
    fn with_outfit_builder_is_chainable() {
        // with_outfit(...) deve preservar o restante do contexto.
        let ctx = PlayerViewContext::new(7, 3).with_outfit(266);
        assert_eq!(ctx.viewer_id, 7);
        assert_eq!(ctx.group_id, 3);
        assert!(ctx.is_access_player());
        assert_eq!(ctx.viewer_look_type, 266);
        assert!(ctx.viewer_wearing_support_outfit());
    }

    #[test]
    fn support_outfit_negative_cases() {
        // Outfits comuns (nao-support) NAO devem ativar a detec.
        let common_outfits = [0u16, 1, 74, 76, 128, 265, 267, 301, 303, 1500, 65535];
        for lt in common_outfits {
            let ctx = PlayerViewContext::new(1, 1).with_outfit(lt);
            assert!(
                !ctx.viewer_wearing_support_outfit(),
                "look_type {lt} (nao-support) NAO deveria ser detectado"
            );
        }
    }

    #[test]
    fn context_is_copy_and_clone() {
        // PlayerViewContext deve ser Copy/Clone para ser passado a multiplos
        // helpers no mesmo tick sem realocacao.
        let ctx = PlayerViewContext::new(1, 3).with_outfit(128);
        let copy = ctx;
        let clone = ctx;
        assert_eq!(ctx.viewer_id, copy.viewer_id);
        assert_eq!(ctx.viewer_id, clone.viewer_id);
        assert_eq!(ctx.viewer_look_type, 128);
    }

    #[test]
    fn new_constructor_defaults_no_support_no_otc() {
        // new() deve inicializar look_type=0, is_ot_client=false (Cipsoft default).
        let ctx = PlayerViewContext::new(99, 1);
        assert_eq!(ctx.viewer_id, 99);
        assert_eq!(ctx.group_id, 1);
        assert!(!ctx.is_ot_client);
        assert_eq!(ctx.viewer_look_type, 0);
        assert!(!ctx.viewer_wearing_support_outfit());
    }

    // ── Fase 9r: ampliacao de coverage ─────────────────────────────────

    #[test]
    fn world_type_as_u8_bijective() {
        // Cada variante mapeia para valor unico em 0..=2.
        let map = [
            (WorldType::Pvp, 0u8),
            (WorldType::NoPvp, 1),
            (WorldType::PvpEnforced, 2),
        ];
        for (wt, expected) in map {
            assert_eq!(wt.as_u8(), expected);
        }
    }

    #[test]
    fn world_type_debug_format_works() {
        // Sanity Debug derive.
        let s = format!("{:?}", WorldType::PvpEnforced);
        assert!(s.contains("PvpEnforced"));
    }

    #[test]
    fn player_view_context_debug_format_works() {
        let ctx = PlayerViewContext::new(42, 3);
        let s = format!("{:?}", ctx);
        assert!(s.contains("viewer_id"));
    }

    #[test]
    fn access_player_boundary_3_is_access_2_is_not() {
        // GROUP_TYPE_GAMEMASTER = 3 e o threshold exato.
        assert!(!PlayerViewContext::new(1, 2).is_access_player());
        assert!(PlayerViewContext::new(1, 3).is_access_player());
    }

    #[test]
    fn access_player_max_group_id_255() {
        // u8 range completo. group=255 ainda e access.
        let ctx = PlayerViewContext::new(1, 255);
        assert!(ctx.is_access_player());
    }

    #[test]
    fn neutral_uses_safe_world_type_pvp() {
        // neutral() nao tenta ler config — usa Pvp diretamente.
        let ctx = PlayerViewContext::neutral(1);
        assert_eq!(ctx.world_type, WorldType::Pvp);
    }

    #[test]
    fn neutral_preserves_passed_viewer_id() {
        for vid in [0u32, 1, 100, u32::MAX] {
            let ctx = PlayerViewContext::neutral(vid);
            assert_eq!(ctx.viewer_id, vid);
        }
    }

    #[test]
    fn support_outfit_75_tutor() {
        // 75 = tutor outfit — sempre detectado.
        let ctx = PlayerViewContext::new(1, 1).with_outfit(75);
        assert!(ctx.viewer_wearing_support_outfit());
    }

    #[test]
    fn support_outfit_266_gm() {
        let ctx = PlayerViewContext::new(1, 3).with_outfit(266);
        assert!(ctx.viewer_wearing_support_outfit());
    }

    #[test]
    fn support_outfit_302_god() {
        let ctx = PlayerViewContext::new(1, 6).with_outfit(302);
        assert!(ctx.viewer_wearing_support_outfit());
    }

    #[test]
    fn support_outfit_zero_not_detected() {
        let ctx = PlayerViewContext::new(1, 1).with_outfit(0);
        assert!(!ctx.viewer_wearing_support_outfit());
    }

    #[test]
    fn support_outfit_max_u16_not_detected() {
        let ctx = PlayerViewContext::new(1, 1).with_outfit(u16::MAX);
        assert!(!ctx.viewer_wearing_support_outfit());
    }

    #[test]
    fn with_outfit_overwrites_previous() {
        // chamadas encadeadas substituem o valor.
        let ctx = PlayerViewContext::new(1, 1).with_outfit(128).with_outfit(75);
        assert_eq!(ctx.viewer_look_type, 75);
        assert!(ctx.viewer_wearing_support_outfit());
    }

    #[test]
    fn world_type_default_via_default_trait() {
        let wt: WorldType = WorldType::default();
        assert_eq!(wt, WorldType::Pvp);
    }

    #[test]
    fn world_type_eq_reflexive() {
        let a = WorldType::NoPvp;
        assert_eq!(a, a);
        let b = WorldType::NoPvp;
        assert_eq!(a, b);
    }

    #[test]
    fn world_type_hash_via_eq() {
        // PartialEq + Eq derivados — safe para set membership manual.
        let pvp = WorldType::Pvp;
        let pvp2 = WorldType::Pvp;
        assert_eq!(pvp, pvp2);
        assert_ne!(pvp, WorldType::PvpEnforced);
    }

    #[test]
    fn neutral_viewer_look_type_zero() {
        let ctx = PlayerViewContext::neutral(7);
        assert_eq!(ctx.viewer_look_type, 0);
    }

    #[test]
    fn neutral_is_ot_client_false() {
        let ctx = PlayerViewContext::neutral(7);
        assert!(!ctx.is_ot_client);
    }

    #[test]
    fn group_id_zero_is_not_access() {
        let ctx = PlayerViewContext::new(1, 0);
        assert!(!ctx.is_access_player());
    }

    #[test]
    fn full_byte_range_group_ids_thresholds() {
        // Sweep completo do range u8 — boundary verificada exhaustively.
        for gid in 0u8..=255 {
            let ctx = PlayerViewContext::new(1, gid);
            assert_eq!(ctx.is_access_player(), gid >= 3);
        }
    }

    #[test]
    fn with_outfit_does_not_change_other_fields() {
        // Builder pattern preserva tudo exceto viewer_look_type.
        let base = PlayerViewContext::new(7, 4);
        let with = base.with_outfit(128);
        assert_eq!(with.viewer_id, base.viewer_id);
        assert_eq!(with.group_id, base.group_id);
        assert_eq!(with.world_type, base.world_type);
        assert_eq!(with.is_ot_client, base.is_ot_client);
        // So o look_type muda
        assert_ne!(with.viewer_look_type, base.viewer_look_type);
    }

    #[test]
    fn support_outfit_off_by_one_below_75() {
        // Outfit 74 (off-by-one para 75 tutor).
        let ctx = PlayerViewContext::new(1, 1).with_outfit(74);
        assert!(!ctx.viewer_wearing_support_outfit());
    }

    #[test]
    fn support_outfit_off_by_one_above_75() {
        let ctx = PlayerViewContext::new(1, 1).with_outfit(76);
        assert!(!ctx.viewer_wearing_support_outfit());
    }

    #[test]
    fn support_outfit_off_by_one_below_266() {
        let ctx = PlayerViewContext::new(1, 1).with_outfit(265);
        assert!(!ctx.viewer_wearing_support_outfit());
    }

    #[test]
    fn support_outfit_off_by_one_above_266() {
        let ctx = PlayerViewContext::new(1, 1).with_outfit(267);
        assert!(!ctx.viewer_wearing_support_outfit());
    }

    #[test]
    fn support_outfit_off_by_one_below_302() {
        let ctx = PlayerViewContext::new(1, 1).with_outfit(301);
        assert!(!ctx.viewer_wearing_support_outfit());
    }

    #[test]
    fn support_outfit_off_by_one_above_302() {
        let ctx = PlayerViewContext::new(1, 1).with_outfit(303);
        assert!(!ctx.viewer_wearing_support_outfit());
    }

    #[test]
    fn neutral_viewer_id_extreme_values() {
        let ctx_zero = PlayerViewContext::neutral(0);
        let ctx_max = PlayerViewContext::neutral(u32::MAX);
        assert_eq!(ctx_zero.viewer_id, 0);
        assert_eq!(ctx_max.viewer_id, u32::MAX);
        // Ambos defaults sao consistentes
        assert_eq!(ctx_zero.world_type, ctx_max.world_type);
        assert_eq!(ctx_zero.group_id, ctx_max.group_id);
    }

    #[test]
    fn world_type_from_config_returns_pvp_when_no_config() {
        // Sem config carregado, deve devolver Pvp (fallback seguro).
        // Em tests, config_manager::current_config() retorna None.
        let wt = WorldType::from_config();
        // Aceitar Pvp como default safe — nao ha config carregada nos unit tests.
        assert_eq!(wt, WorldType::Pvp);
    }

    #[test]
    fn player_view_context_clone_independent_of_original() {
        // Clone produz copia independente (Copy trait).
        let original = PlayerViewContext::new(7, 3).with_outfit(266);
        let cloned = original;
        // Modificar cloned via with_outfit deve nao afetar original
        let modified = cloned.with_outfit(0);
        assert_eq!(original.viewer_look_type, 266);
        assert_eq!(modified.viewer_look_type, 0);
    }

    #[test]
    fn access_player_threshold_is_exact() {
        // Boundary explicito nos vizinhos imediatos.
        let below = PlayerViewContext::new(1, 2);
        let exact = PlayerViewContext::new(1, 3);
        let above = PlayerViewContext::new(1, 4);
        assert!(!below.is_access_player());
        assert!(exact.is_access_player());
        assert!(above.is_access_player());
    }
}
