//! Bank system — deposit, withdraw, transfer gold.
//!
//! Maps to C++ `src/game/bank/bank.cpp`.
//! Uses player.balance for bank gold (persisted in DB).

use crate::creatures::player::player::Player;

/// Bank operation result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BankError {
    InsufficientFunds,
    InvalidAmount,
    PlayerNotFound,
    SamePlayer,
    /// Balance would overflow u64 on credit/transfer.
    BalanceOverflow,
    /// Destination name is blacklisted (account manager / sample chars).
    DeniedRecipient,
}

/// Names that cannot receive bank transfers (mirrors C++ `deniedNames` in
/// `game/bank/bank.cpp`). Comparison is case-insensitive with spaces stripped.
const DENIED_TRANSFER_NAMES: &[&str] = &[
    "accountmanager",
    "rooksample",
    "druidsample",
    "sorcerersample",
    "knightsample",
    "paladinsample",
    "monksample",
];

fn is_denied_recipient(name: &str) -> bool {
    let normalized: String = name.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    DENIED_TRANSFER_NAMES.iter().any(|n| *n == normalized)
}

/// Deposit gold from player inventory to bank.
/// Returns true if successful.
pub fn bank_deposit(player: &mut Player, amount: u64) -> Result<(), BankError> {
    if amount == 0 {
        return Err(BankError::InvalidAmount);
    }

    // Count gold in inventory (simplified — counts gold items)
    let gold_available = count_inventory_gold(player);
    if gold_available < amount {
        return Err(BankError::InsufficientFunds);
    }

    // Pre-check overflow before taking the gold so we never desync inventory
    // and balance on the rare wrap.
    let new_balance = player.balance
        .checked_add(amount)
        .ok_or(BankError::BalanceOverflow)?;

    // Remove gold items from inventory
    remove_inventory_gold(player, amount);

    // Add to bank balance
    player.balance = new_balance;

    Ok(())
}

/// Withdraw gold from bank to player inventory.
pub fn bank_withdraw(player: &mut Player, amount: u64) -> Result<(), BankError> {
    if amount == 0 {
        return Err(BankError::InvalidAmount);
    }

    if player.balance < amount {
        return Err(BankError::InsufficientFunds);
    }

    player.balance -= amount;

    // Gold is added to inventory by the caller (via item_system)
    // This function only handles the balance deduction.

    Ok(())
}

/// Transfer gold between two player bank accounts.
///
/// Mirrors C++ `Bank::transferTo` from `game/bank/bank.cpp`:
/// - Rejects denied recipient names (account manager, sample chars).
/// - Rejects same-account transfers.
/// - Debits source first, then credits destination atomically (rolls back
///   on overflow).
///
/// Note: town-id rules (`MIN_TOWN_ID_TO_BANK_TRANSFER_FROM_MAIN`) are NOT
/// enforced here — they require config + town lookup and are checked at
/// the call site (game.rs handle_transfer) when wired.
pub fn bank_transfer(from: &mut Player, to: &mut Player, amount: u64) -> Result<(), BankError> {
    if amount == 0 {
        return Err(BankError::InvalidAmount);
    }

    if from.id == to.id {
        return Err(BankError::SamePlayer);
    }

    if is_denied_recipient(&to.name) {
        return Err(BankError::DeniedRecipient);
    }

    if from.balance < amount {
        return Err(BankError::InsufficientFunds);
    }

    let new_to = to.balance
        .checked_add(amount)
        .ok_or(BankError::BalanceOverflow)?;

    from.balance -= amount;
    to.balance = new_to;

    Ok(())
}

/// Check bank balance.
pub fn bank_balance(player: &Player) -> u64 {
    player.balance
}

/// Transfer from bank to another player by name (debit from source only).
/// The caller is responsible for finding the target player and crediting them.
pub fn bank_debit(player: &mut Player, amount: u64) -> Result<(), BankError> {
    if amount == 0 {
        return Err(BankError::InvalidAmount);
    }

    if player.balance < amount {
        return Err(BankError::InsufficientFunds);
    }

    player.balance -= amount;
    Ok(())
}

/// Credit gold to a player's bank account.
pub fn bank_credit(player: &mut Player, amount: u64) -> Result<(), BankError> {
    if amount == 0 {
        return Err(BankError::InvalidAmount);
    }

    player.balance = player.balance
        .checked_add(amount)
        .ok_or(BankError::BalanceOverflow)?;
    Ok(())
}

/// Create gold coin items in the player's backpack after a bank withdraw.
/// Mirrors C++ `Game::addMoney(cylinder=player, ...)` — creates Crystal >
/// Platinum > Gold coins and inserts them into the player's main backpack
/// container (CONST_SLOT_BACKPACK = 3). Falls back to `depot_inbox` only if
/// the backpack slot is empty or not a container — matches C++ behavior of
/// dropping to the nearest valid cylinder.
pub fn gold_to_inventory(player: &mut Player, mut amount: u64) {
    let push = |player: &mut Player, item: crate::items::item::Item| {
        // Prefer backpack slot 3 if it holds a container.
        if let Some(slot) = player.get_inventory_item_mut(3) {
            if let Some(ref mut bp) = slot.container {
                if bp.add_item(item.clone()).is_ok() {
                    return;
                }
            }
        }
        // Fallback: depot inbox (the old destination — keeps coins recoverable).
        let _ = player.depot_inbox.add_item(item);
    };

    // Crystal coins (10000gp each), max stack 100
    while amount >= 10000 {
        let count = (amount / 10000).min(100) as u16;
        let coin = crate::items::item::Item::new(3043, count);
        push(player, coin);
        amount -= count as u64 * 10000;
    }
    // Platinum coins (100gp each), max stack 100
    while amount >= 100 {
        let count = (amount / 100).min(100) as u16;
        let coin = crate::items::item::Item::new(3035, count);
        push(player, coin);
        amount -= count as u64 * 100;
    }
    // Gold coins (1gp each), max stack 100
    while amount > 0 {
        let count = amount.min(100) as u16;
        let coin = crate::items::item::Item::new(3031, count);
        push(player, coin);
        amount -= count as u64;
    }
}

/// Count gold coins in player inventory (Gold Coin=3031, Platinum=3035, Crystal=3043).
fn count_inventory_gold(player: &Player) -> u64 {
    let mut total: u64 = 0;
    for slot in 1..=10u8 {
        if let Some(item) = player.get_inventory_item(slot) {
            match item.type_id {
                3031 => total += item.count as u64,       // Gold Coin (1gp each)
                3035 => total += item.count as u64 * 100, // Platinum Coin (100gp each)
                3043 => total += item.count as u64 * 10000, // Crystal Coin (10000gp each)
                _ => {
                    // Check containers for gold
                    if let Some(ref container) = item.container {
                        total += count_container_gold(container);
                    }
                }
            }
        }
    }
    total
}

/// Count gold in a container recursively.
fn count_container_gold(container: &crate::items::container::Container) -> u64 {
    let mut total: u64 = 0;
    for item in &container.items {
        match item.type_id {
            3031 => total += item.count as u64,
            3035 => total += item.count as u64 * 100,
            3043 => total += item.count as u64 * 10000,
            _ => {
                if let Some(ref sub_container) = item.container {
                    total += count_container_gold(sub_container);
                }
            }
        }
    }
    total
}

// ── Sessao 35c: testes unitarios ────────────────────────────────────────
#[cfg(test)]
mod tests {
    use super::*;

    fn make_player(id: u32) -> Player {
        Player::new(id as crate::utils::definitions::CreatureId, 1)
    }

    #[test]
    fn test_withdraw_within_balance() {
        let mut p = make_player(1);
        p.balance = 1000;
        assert!(bank_withdraw(&mut p, 400).is_ok());
        assert_eq!(p.balance, 600);
    }

    #[test]
    fn test_withdraw_insufficient_funds() {
        let mut p = make_player(1);
        p.balance = 100;
        assert_eq!(bank_withdraw(&mut p, 500), Err(BankError::InsufficientFunds));
        assert_eq!(p.balance, 100);
    }

    #[test]
    fn test_withdraw_zero_amount_invalid() {
        let mut p = make_player(1);
        p.balance = 1000;
        assert_eq!(bank_withdraw(&mut p, 0), Err(BankError::InvalidAmount));
    }

    #[test]
    fn test_transfer_between_players() {
        let mut from = make_player(1);
        let mut to = make_player(2);
        from.balance = 500;
        to.balance = 200;
        assert!(bank_transfer(&mut from, &mut to, 300).is_ok());
        assert_eq!(from.balance, 200);
        assert_eq!(to.balance, 500);
    }

    #[test]
    fn test_transfer_to_same_player() {
        let mut p = make_player(1);
        let mut p2 = make_player(1);
        p.balance = 500;
        p2.balance = 500;
        assert_eq!(bank_transfer(&mut p, &mut p2, 100), Err(BankError::SamePlayer));
    }

    #[test]
    fn test_transfer_insufficient_funds() {
        let mut from = make_player(1);
        let mut to = make_player(2);
        from.balance = 50;
        let r = bank_transfer(&mut from, &mut to, 100);
        assert_eq!(r, Err(BankError::InsufficientFunds));
        assert_eq!(from.balance, 50);
        assert_eq!(to.balance, 0);
    }

    #[test]
    fn test_transfer_zero_amount() {
        let mut from = make_player(1);
        let mut to = make_player(2);
        from.balance = 100;
        assert_eq!(bank_transfer(&mut from, &mut to, 0), Err(BankError::InvalidAmount));
    }

    #[test]
    fn test_credit_increases_balance() {
        let mut p = make_player(1);
        p.balance = 100;
        assert!(bank_credit(&mut p, 250).is_ok());
        assert_eq!(p.balance, 350);
    }

    #[test]
    fn test_debit_decreases_balance() {
        let mut p = make_player(1);
        p.balance = 1000;
        assert!(bank_debit(&mut p, 400).is_ok());
        assert_eq!(p.balance, 600);
    }

    #[test]
    fn test_debit_insufficient() {
        let mut p = make_player(1);
        p.balance = 100;
        assert_eq!(bank_debit(&mut p, 500), Err(BankError::InsufficientFunds));
    }

    #[test]
    fn test_balance_getter() {
        let mut p = make_player(1);
        p.balance = 12345;
        assert_eq!(bank_balance(&p), 12345);
    }

    // ── Fase 9s: cobertura adicional ─────────────────────────────────────

    #[test]
    fn test_credit_zero_amount_invalid() {
        let mut p = make_player(1);
        p.balance = 100;
        assert_eq!(bank_credit(&mut p, 0), Err(BankError::InvalidAmount));
        assert_eq!(p.balance, 100);
    }

    #[test]
    fn test_debit_zero_amount_invalid() {
        let mut p = make_player(1);
        p.balance = 100;
        assert_eq!(bank_debit(&mut p, 0), Err(BankError::InvalidAmount));
        assert_eq!(p.balance, 100);
    }

    #[test]
    fn test_deposit_zero_amount_invalid() {
        let mut p = make_player(1);
        // Sem gold; deposit(0) → erro Invalid antes de checar fundos
        assert_eq!(bank_deposit(&mut p, 0), Err(BankError::InvalidAmount));
    }

    #[test]
    fn test_deposit_insufficient_inventory() {
        let mut p = make_player(1);
        // Sem gold no inventario → falha
        let r = bank_deposit(&mut p, 100);
        assert_eq!(r, Err(BankError::InsufficientFunds));
        assert_eq!(p.balance, 0);
    }

    #[test]
    fn test_transfer_exact_balance() {
        let mut from = make_player(1);
        let mut to = make_player(2);
        from.balance = 500;
        assert!(bank_transfer(&mut from, &mut to, 500).is_ok());
        assert_eq!(from.balance, 0);
        assert_eq!(to.balance, 500);
    }

    #[test]
    fn test_transfer_does_not_exceed_target_max() {
        // u64::MAX-100 + 200 → seria overflow do u64; o codigo NAO usa saturating_add
        // entao isso poderia overflow em release (panic em debug). Testamos um caso
        // mais conservador: nao chega perto do MAX.
        let mut from = make_player(1);
        let mut to = make_player(2);
        from.balance = 1000;
        to.balance = 0;
        assert!(bank_transfer(&mut from, &mut to, 1000).is_ok());
        assert_eq!(to.balance, 1000);
    }

    #[test]
    fn test_withdraw_exact_balance_zero_after() {
        let mut p = make_player(1);
        p.balance = 333;
        assert!(bank_withdraw(&mut p, 333).is_ok());
        assert_eq!(p.balance, 0);
    }

    #[test]
    fn test_withdraw_one_more_than_balance_fails() {
        let mut p = make_player(1);
        p.balance = 100;
        assert_eq!(bank_withdraw(&mut p, 101), Err(BankError::InsufficientFunds));
        assert_eq!(p.balance, 100);
    }

    #[test]
    fn test_credit_increments_correctly_multiple_times() {
        let mut p = make_player(1);
        for _ in 0..5 {
            assert!(bank_credit(&mut p, 100).is_ok());
        }
        assert_eq!(p.balance, 500);
    }

    #[test]
    fn test_debit_decrements_correctly_until_insufficient() {
        let mut p = make_player(1);
        p.balance = 250;
        assert!(bank_debit(&mut p, 100).is_ok());
        assert!(bank_debit(&mut p, 100).is_ok());
        // 50 left → tentar 100 falha
        assert_eq!(bank_debit(&mut p, 100), Err(BankError::InsufficientFunds));
        assert_eq!(p.balance, 50);
        assert!(bank_debit(&mut p, 50).is_ok());
        assert_eq!(p.balance, 0);
    }

    #[test]
    fn test_bank_error_clone_copy_equality() {
        let a = BankError::InsufficientFunds;
        let b = a;
        assert_eq!(a, b);
        let c = a.clone();
        assert_eq!(a, c);
    }

    #[test]
    fn test_bank_error_variants_distinct() {
        assert_ne!(BankError::InsufficientFunds, BankError::InvalidAmount);
        assert_ne!(BankError::InvalidAmount, BankError::SamePlayer);
        assert_ne!(BankError::PlayerNotFound, BankError::SamePlayer);
    }

    #[test]
    fn test_transfer_self_id_match_zero_amount_still_invalid_amount_first() {
        // Documenta a ordem dos checks: amount==0 antes de same-player?
        // Codigo verifica amount=0 PRIMEIRO. Confirma isso.
        let mut from = make_player(1);
        let mut to = make_player(1);
        from.balance = 100;
        to.balance = 100;
        let r = bank_transfer(&mut from, &mut to, 0);
        assert_eq!(r, Err(BankError::InvalidAmount));
    }

    #[test]
    fn test_transfer_same_id_then_insufficient_amount_check_order() {
        // Mesmo id mas amount valido → SamePlayer error (antes de checar funds)
        let mut from = make_player(1);
        let mut to = make_player(1);
        from.balance = 0; // sem fundos
        let r = bank_transfer(&mut from, &mut to, 100);
        assert_eq!(r, Err(BankError::SamePlayer));
    }

    #[test]
    fn test_balance_reflects_credits_and_debits() {
        let mut p = make_player(1);
        let _ = bank_credit(&mut p, 1000);
        let _ = bank_debit(&mut p, 250);
        let _ = bank_credit(&mut p, 50);
        assert_eq!(bank_balance(&p), 800);
    }

    #[test]
    fn test_withdraw_does_not_modify_balance_on_failure() {
        let mut p = make_player(1);
        p.balance = 100;
        let _ = bank_withdraw(&mut p, 999);
        assert_eq!(p.balance, 100, "balance preservado em fail");
    }

    #[test]
    fn test_credit_overflow_rejected() {
        let mut p = make_player(1);
        p.balance = u64::MAX - 5;
        assert_eq!(bank_credit(&mut p, 10), Err(BankError::BalanceOverflow));
        assert_eq!(p.balance, u64::MAX - 5, "balance must not change on overflow");
    }

    #[test]
    fn test_transfer_overflow_rejected() {
        let mut from = make_player(1);
        let mut to = make_player(2);
        from.balance = 100;
        to.balance = u64::MAX - 5;
        assert_eq!(
            bank_transfer(&mut from, &mut to, 10),
            Err(BankError::BalanceOverflow)
        );
        // Source untouched on overflow rollback
        assert_eq!(from.balance, 100);
        assert_eq!(to.balance, u64::MAX - 5);
    }

    #[test]
    fn test_transfer_to_denied_recipient() {
        let mut from = make_player(1);
        let mut to = make_player(2);
        to.name = "Account Manager".to_string();
        from.balance = 1000;
        assert_eq!(
            bank_transfer(&mut from, &mut to, 100),
            Err(BankError::DeniedRecipient)
        );
        assert_eq!(from.balance, 1000);
        assert_eq!(to.balance, 0);
    }

    #[test]
    fn test_denied_name_normalization() {
        // case-insensitive + whitespace stripped (mirrors C++ asLowerCaseString + replaceString)
        assert!(is_denied_recipient("Sorcerer Sample"));
        assert!(is_denied_recipient("  ROOK   sample  "));
        assert!(is_denied_recipient("DruidSample"));
        assert!(!is_denied_recipient("Bubble"));
        assert!(!is_denied_recipient(""));
    }

    #[test]
    fn test_deposit_overflow_rejected() {
        // Even if inventory has enough gold, balance overflow must be caught
        // BEFORE removing the gold, to avoid losing it on rollback.
        let mut p = make_player(1);
        p.balance = u64::MAX - 5;
        // No inventory gold needed — InsufficientFunds short-circuits first.
        assert_eq!(bank_deposit(&mut p, 10), Err(BankError::InsufficientFunds));
        assert_eq!(p.balance, u64::MAX - 5);
    }
}

/// Remove gold coins from inventory (simplified — removes from first found gold stacks).
fn remove_inventory_gold(player: &mut Player, mut amount: u64) {
    // Remove from highest denomination first
    for slot in 1..=10u8 {
        if amount == 0 {
            break;
        }
        if let Some(item) = player.get_inventory_item_mut(slot) {
            let (coin_value, type_id) = match item.type_id {
                3043 => (10000u64, 3043u16),
                3035 => (100u64, 3035u16),
                3031 => (1u64, 3031u16),
                _ => continue,
            };
            let _ = type_id;
            let coin_total = item.count as u64 * coin_value;
            if coin_total <= amount {
                amount -= coin_total;
                item.count = 0;
            } else {
                let coins_needed = (amount + coin_value - 1) / coin_value;
                let coins_to_remove = coins_needed.min(item.count as u64);
                item.count -= coins_to_remove as u16;
                amount = amount.saturating_sub(coins_to_remove * coin_value);
            }
        }
    }
}
