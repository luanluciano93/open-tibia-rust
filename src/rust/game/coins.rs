//! Tibia coins. They belong to the account and the website changes them too, so
//! the database always has the last word (C++ `Account::getCoins`).

use crate::database::queries;
use crate::game::game::GameWorld;
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::CreatureId;

/// Coins of an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Coins {
    pub normal: u64,
    pub transferable: u64,
}

impl Coins {
    pub fn total(self) -> u64 {
        self.normal.saturating_add(self.transferable)
    }

    pub fn without_normal(self, amount: u64) -> Option<Self> {
        Some(Self { normal: self.normal.checked_sub(amount)?, ..self })
    }

    pub fn without_transferable(self, amount: u64) -> Option<Self> {
        Some(Self { transferable: self.transferable.checked_sub(amount)?, ..self })
    }

    /// Transferable coins first, then the others.
    pub fn without_any(self, amount: u64) -> Option<Self> {
        let transferable = amount.min(self.transferable);
        self.without_transferable(transferable)?.without_normal(amount - transferable)
    }

    /// The columns are 32 bits wide.
    pub fn plus(self, normal: u64, transferable: u64) -> Option<Self> {
        let within = |own: u64, more: u64| own.checked_add(more).filter(|&sum| sum <= u64::from(u32::MAX));
        Some(Self {
            normal: within(self.normal, normal)?,
            transferable: within(self.transferable, transferable)?,
        })
    }
}

impl GameWorld {
    pub(crate) fn coins(&self, player_id: CreatureId) -> Coins {
        let Some(player) = self.players.get(&player_id) else { return Coins::default() };
        if let Some((pool, handle)) = Self::db_context() {
            match handle.block_on(queries::load_coins(pool, player.account_id)) {
                Ok(coins) => return coins,
                Err(e) => tracing::warn!("Coins of account {}: {e}", player.account_id),
            }
        }
        Coins { normal: player.tibia_coins, transferable: player.transferable_coins }
    }

    /// `false`, and nothing changed, when `change` refuses. A `detail` goes to
    /// the history of the account.
    pub(crate) fn change_coins(
        &mut self,
        player_id: CreatureId,
        detail: &str,
        change: impl Fn(Coins) -> Option<Coins>,
    ) -> bool {
        let Some(player) = self.players.get_mut(&player_id) else { return false };
        let changed = match Self::db_context() {
            Some((pool, handle)) => {
                let account = player.account_id;
                handle.block_on(queries::change_coins(pool, account, detail, change)).unwrap_or_else(|e| {
                    tracing::warn!("Coins of account {account} were not changed: {e}");
                    None
                })
            }
            None => change(Coins { normal: player.tibia_coins, transferable: player.transferable_coins }),
        };
        if let Some(coins) = changed {
            (player.tibia_coins, player.transferable_coins) = (coins.normal, coins.transferable);
        }
        changed.is_some()
    }

    /// C++ `ProtocolGame::updateCoinBalance`: 0xF2, 0xDF and the two resources.
    pub(crate) fn send_update_coin_balance(&self, player_id: CreatureId) {
        if !self.players.contains_key(&player_id) {
            return;
        }
        let coins = self.coins(player_id);
        let [total, transferable] = [coins.total(), coins.transferable].map(|sum| sum.min(u64::from(u32::MAX)) as u32);

        let mut msg = OutputMessage::new();
        send::send_coin_balance_updating(&mut msg);
        self.send_raw(player_id, &msg);
        let mut msg = OutputMessage::new();
        send::send_coin_balance_data(&mut msg, total, transferable, total);
        self.send_raw(player_id, &msg);
        // The 15.x market reads how many coins can be offered from these
        // resources, not from 0xDF.
        let mut msg = OutputMessage::new();
        send::send_coin_resources(&mut msg, total, transferable);
        self.send_raw(player_id, &msg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paying_takes_the_transferable_coins_first_or_nothing() {
        let coins = Coins { normal: 10, transferable: 5 };
        assert_eq!(coins.without_any(12), Some(Coins { normal: 3, transferable: 0 }));
        assert_eq!(coins.without_any(16), None);
        assert_eq!(coins.without_normal(11), None);
        assert_eq!(coins.without_transferable(6), None);
        assert_eq!(coins.plus(u64::from(u32::MAX), 0), None);
    }
}
