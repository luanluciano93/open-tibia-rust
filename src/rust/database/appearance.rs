//! Outfits, montarias e montaria em uso: tabelas `player_outfits` e `player_mounts` e a coluna
//! `players.currentmount`, como no Crystal.
//!
//! Em memoria o jogador continua guardando tudo nas storages reservadas do Canary
//! (`PSTRG_OUTFITS_*` e `PSTRG_MOUNTS_*`). A conversao acontece so ao carregar e ao salvar.

use crate::utils::constants::{
    PSTRG_MOUNTS_CURRENTMOUNT, PSTRG_MOUNTS_RANGE_SIZE, PSTRG_MOUNTS_RANGE_START,
    PSTRG_OUTFITS_RANGE_SIZE, PSTRG_OUTFITS_RANGE_START,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Montarias por storage, uma por bit. O bit 31 e o sinal do `i32`.
const MOUNTS_PER_STORAGE: i32 = 31;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlayerAppearance {
    /// looktype -> addons
    pub outfits: BTreeMap<u16, u8>,
    pub mounts: BTreeSet<u16>,
    pub current_mount: u16,
}

/// Storages que vao para as tabelas proprias, e nao para `player_storage`.
pub fn is_appearance_key(key: i32) -> bool {
    (PSTRG_OUTFITS_RANGE_START..PSTRG_OUTFITS_RANGE_START + PSTRG_OUTFITS_RANGE_SIZE).contains(&key)
        || (PSTRG_MOUNTS_RANGE_START..PSTRG_MOUNTS_RANGE_START + PSTRG_MOUNTS_RANGE_SIZE)
            .contains(&key)
        || key == PSTRG_MOUNTS_CURRENTMOUNT
}

impl PlayerAppearance {
    pub fn from_storage(storage: &HashMap<i32, i32>) -> Self {
        let mut appearance = Self::default();
        for (&key, &value) in storage.iter().filter(|(&key, &value)| value > 0 && is_appearance_key(key)) {
            if key == PSTRG_MOUNTS_CURRENTMOUNT {
                appearance.current_mount = u16::try_from(value).unwrap_or(0);
            } else if key >= PSTRG_MOUNTS_RANGE_START {
                let first = (key - PSTRG_MOUNTS_RANGE_START) * MOUNTS_PER_STORAGE + 1;
                appearance.mounts.extend(
                    (0..MOUNTS_PER_STORAGE)
                        .filter(|bit| value & (1 << bit) != 0)
                        .map(|bit| (first + bit) as u16),
                );
            } else if value >> 16 != 0 {
                *appearance.outfits.entry((value >> 16) as u16).or_default() |= (value & 0xFF) as u8;
            }
        }
        appearance
    }

    pub fn to_storage(&self) -> Vec<(i32, i32)> {
        let mut storage = Vec::new();
        for (offset, (&look_type, &addons)) in
            (0..PSTRG_OUTFITS_RANGE_SIZE).zip(&self.outfits)
        {
            let value = (i32::from(look_type) << 16) | i32::from(addons);
            storage.push((PSTRG_OUTFITS_RANGE_START + offset, value));
        }

        let mut masks = BTreeMap::<i32, i32>::new();
        for index in self.mounts.iter().filter_map(|&id| i32::from(id).checked_sub(1)) {
            let offset = index / MOUNTS_PER_STORAGE;
            if index >= 0 && offset < PSTRG_MOUNTS_RANGE_SIZE {
                *masks.entry(PSTRG_MOUNTS_RANGE_START + offset).or_default() |=
                    1 << (index % MOUNTS_PER_STORAGE);
            }
        }
        storage.extend(masks);

        if self.current_mount > 0 {
            storage.push((PSTRG_MOUNTS_CURRENTMOUNT, i32::from(self.current_mount)));
        }
        storage
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_round_trip_keeps_everything() {
        let appearance = PlayerAppearance {
            outfits: BTreeMap::from([(128, 0), (136, 3), (1824, 1)]),
            // Primeira e ultima de cada storage, onde a conta erra mais facil.
            mounts: BTreeSet::from([1, 31, 32, 62, 63, 310]),
            current_mount: 32,
        };
        let storage: HashMap<i32, i32> = appearance.to_storage().into_iter().collect();
        assert!(storage.keys().all(|&key| is_appearance_key(key)));
        assert_eq!(PlayerAppearance::from_storage(&storage), appearance);
    }

    #[test]
    fn repeated_outfit_joins_the_addons() {
        let storage = HashMap::from([
            (PSTRG_OUTFITS_RANGE_START, (128 << 16) | 1),
            (PSTRG_OUTFITS_RANGE_START + 7, (128 << 16) | 2),
        ]);
        let appearance = PlayerAppearance::from_storage(&storage);
        assert_eq!(appearance.outfits, BTreeMap::from([(128, 3)]));
    }

    #[test]
    fn other_storages_and_empty_values_are_ignored() {
        let storage = HashMap::from([
            (PSTRG_OUTFITS_RANGE_START, -1),
            (PSTRG_MOUNTS_RANGE_START, 0),
            (PSTRG_MOUNTS_CURRENTMOUNT, 0),
            (30_008, 5),
        ]);
        assert_eq!(PlayerAppearance::from_storage(&storage), PlayerAppearance::default());
        assert!(!is_appearance_key(30_008));
        assert!(!is_appearance_key(PSTRG_OUTFITS_RANGE_START + PSTRG_OUTFITS_RANGE_SIZE));
    }
}
