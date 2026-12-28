//! `Bank` table of the scripts, over the balance of players and guilds.
//!
//! C++ side: `src/game/bank/bank.cpp` and `bank_functions.cpp`.

use crate::database::queries;
use crate::game::game::GameWorld;
use crate::lua::refs::LuaPlayerRef;
use crate::lua::world_bridge::with_world_mut;
use crate::utils::definitions::CreatureId;
use mlua::prelude::*;
use mlua::Variadic;

/// Characters that never receive money.
const DENIED_NAMES: [&str; 7] = [
    "accountmanager",
    "rooksample",
    "druidsample",
    "sorcerersample",
    "knightsample",
    "paladinsample",
    "monksample",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Account {
    Online(CreatureId),
    /// Character that is not in the game, by its id in the database.
    Offline(u32),
    Guild(u32),
}

struct Details {
    balance: u64,
    /// Name and town, for players.
    owner: Option<(String, u32)>,
}

fn guild_id(value: &LuaValue) -> Option<u32> {
    let LuaValue::Table(table) = value else { return None };
    table.raw_get::<Option<u32>>("_guild_id").ok().flatten()
}

fn account(world: &GameWorld, value: &LuaValue) -> Option<Account> {
    if let Some(id) = guild_id(value) {
        return Some(Account::Guild(id));
    }
    match value {
        LuaValue::UserData(player) => Some(Account::Online(player.borrow::<LuaPlayerRef>().ok()?.0)),
        LuaValue::Integer(id) => {
            let id = u32::try_from(*id).ok()?;
            world.players.contains_key(&id).then_some(Account::Online(id))
        }
        LuaValue::String(name) => {
            let name = name.to_string_lossy();
            let online = world.logged_characters.get(&name.to_lowercase()).copied();
            if let Some(id) = online.filter(|id| world.players.contains_key(id)) {
                return Some(Account::Online(id));
            }
            let (pool, handle) = GameWorld::db_context()?;
            let found = handle.block_on(queries::find_bank_account(pool, &name));
            let found = found.inspect_err(|error| tracing::warn!("Bank account lookup: {error}"));
            found.ok().flatten().map(Account::Offline)
        }
        _ => None,
    }
}

fn details(world: &GameWorld, account: Account) -> Option<Details> {
    match account {
        Account::Online(id) => {
            let player = world.players.get(&id)?;
            let name = world.creatures.get(&id).map_or_else(String::new, |c| c.name.clone());
            Some(Details { balance: player.balance, owner: Some((name, player.town_id)) })
        }
        Account::Offline(guid) => {
            let (pool, handle) = GameWorld::db_context()?;
            let found = handle.block_on(queries::load_bank_account(pool, guid)).ok()??;
            Some(Details { balance: found.0, owner: Some((found.1, found.2)) })
        }
        Account::Guild(id) => {
            let guild = world.guild_system.get(id)?;
            Some(Details { balance: guild.bank_balance, owner: None })
        }
    }
}

fn balance(world: &GameWorld, account: Account) -> u64 {
    details(world, account).map_or(0, |details| details.balance)
}

fn set_balance(world: &mut GameWorld, account: Account, balance: u64) -> bool {
    match account {
        Account::Online(id) => {
            let Some(player) = world.players.get_mut(&id) else { return false };
            player.balance = balance;
            true
        }
        Account::Offline(guid) => GameWorld::db_context().is_some_and(|(pool, handle)| {
            let saved = handle.block_on(queries::set_bank_balance(pool, guid, balance));
            saved.inspect_err(|error| tracing::error!("Bank balance of {guid}: {error}")).is_ok()
        }),
        Account::Guild(id) => {
            if !world.guild_system.set_bank_balance(id, balance) {
                return false;
            }
            if let Some((pool, handle)) = GameWorld::db_context() {
                if let Err(error) = handle.block_on(queries::update_guild_balance(pool, id, balance)) {
                    tracing::error!("Bank balance of guild {id}: {error}");
                }
            }
            true
        }
    }
}

fn credit(world: &mut GameWorld, account: Account, amount: u64) -> bool {
    let Some(details) = details(world, account) else { return false };
    details.balance.checked_add(amount).is_some_and(|total| set_balance(world, account, total))
}

fn debit(world: &mut GameWorld, account: Account, amount: u64) -> bool {
    let left = balance(world, account).checked_sub(amount);
    left.is_some_and(|left| set_balance(world, account, left))
}

/// Money does not cross between the first towns and the mainland.
fn towns_allow(from: u32, to: u32, first_main_town: u32) -> bool {
    (from < first_main_town) == (to < first_main_town)
}

fn transfer(world: &mut GameWorld, from: Account, to: Account, amount: u64) -> bool {
    if amount == 0 {
        return false;
    }
    let (Some(source), Some(target)) = (details(world, from), details(world, to)) else { return false };
    if let (Some((_, from_town)), Some((name, to_town))) = (source.owner, target.owner) {
        let name = name.to_lowercase().replace(' ', "");
        let first_main_town = crate::config::get_unsigned("minTownIdToBankTransferFromMain") as u32;
        if DENIED_NAMES.contains(&name.as_str()) || !towns_allow(from_town, to_town, first_main_town) {
            return false;
        }
    }
    if !debit(world, from, amount) {
        return false;
    }
    if !credit(world, to, amount) {
        credit(world, from, amount);
        return false;
    }
    true
}

fn withdraw(world: &mut GameWorld, player_id: CreatureId, source: Account, amount: u64) -> bool {
    if !world.players.contains_key(&player_id) || !debit(world, source, amount) {
        return false;
    }
    world.change_carried(player_id, |player| {
        let left = player.add_carried_money(amount);
        player.floor_drops.extend(left);
    });
    true
}

/// `None` deposits everything the player carries.
fn deposit(world: &mut GameWorld, player_id: CreatureId, target: Account, amount: Option<u64>) -> bool {
    let Some(carried) = world.players.get(&player_id).map(|player| player.carried_money()) else {
        return false;
    };
    let amount = amount.unwrap_or(carried);
    if amount > carried || balance(world, target).checked_add(amount).is_none() {
        return false;
    }
    world.charge(player_id, amount) && credit(world, target, amount)
}

fn amount_at(args: &Variadic<LuaValue>, index: usize) -> Option<u64> {
    match args.get(index)? {
        LuaValue::Integer(amount) => u64::try_from(*amount).ok(),
        LuaValue::Number(amount) if *amount >= 0.0 => Some(*amount as u64),
        LuaValue::String(amount) => amount.to_string_lossy().trim().parse().ok(),
        _ => None,
    }
}

fn account_at(world: &GameWorld, args: &Variadic<LuaValue>, index: usize) -> Option<Account> {
    account(world, args.get(index)?)
}

pub(crate) fn register_bank(lua: &Lua) -> LuaResult<()> {
    let bank = lua.create_table()?;
    let add = |name: &str, run: fn(&mut GameWorld, &Variadic<LuaValue>) -> Option<LuaValue>| {
        let function = lua.create_function(move |_, args: Variadic<LuaValue>| {
            Ok(with_world_mut(|world| run(world, &args)).flatten().unwrap_or(LuaValue::Boolean(false)))
        })?;
        bank.set(name, function)
    };
    add("credit", |world, args| {
        let target = account_at(world, args, 0)?;
        Some(LuaValue::Boolean(credit(world, target, amount_at(args, 1)?)))
    })?;
    add("debit", |world, args| {
        let source = account_at(world, args, 0)?;
        Some(LuaValue::Boolean(debit(world, source, amount_at(args, 1)?)))
    })?;
    // With an amount it sets the balance.
    add("balance", |world, args| {
        let account = account_at(world, args, 0)?;
        if args.len() < 2 {
            return Some(LuaValue::Integer(i64::try_from(balance(world, account)).unwrap_or(i64::MAX)));
        }
        Some(LuaValue::Boolean(set_balance(world, account, amount_at(args, 1)?)))
    })?;
    add("hasBalance", |world, args| {
        let account = account_at(world, args, 0)?;
        Some(LuaValue::Boolean(balance(world, account) >= amount_at(args, 1)?))
    })?;
    add("transfer", |world, args| {
        let (from, to) = (account_at(world, args, 0)?, account_at(world, args, 1)?);
        Some(LuaValue::Boolean(transfer(world, from, to, amount_at(args, 2)?)))
    })?;
    add("transferToGuild", |world, args| {
        let (from, to) = (account_at(world, args, 0)?, account_at(world, args, 1)?);
        let Account::Guild(_) = to else { return None };
        Some(LuaValue::Boolean(transfer(world, from, to, amount_at(args, 2)?)))
    })?;
    // Bank.withdraw(player, amount[, source = player])
    add("withdraw", |world, args| {
        let own @ Account::Online(player_id) = account_at(world, args, 0)? else { return None };
        let source = if args.len() > 2 { account_at(world, args, 2)? } else { own };
        Some(LuaValue::Boolean(withdraw(world, player_id, source, amount_at(args, 1)?)))
    })?;
    // Bank.deposit(player, amount[, destination = player])
    add("deposit", |world, args| {
        let own @ Account::Online(player_id) = account_at(world, args, 0)? else { return None };
        let target = if args.len() > 2 { account_at(world, args, 2)? } else { own };
        let amount = match args.get(1) {
            None | Some(LuaValue::Nil) => None,
            Some(_) => Some(amount_at(args, 1)?),
        };
        Some(LuaValue::Boolean(deposit(world, player_id, target, amount)))
    })?;
    lua.globals().set("Bank", bank)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::player::Player;

    fn world_with(balances: [u64; 2]) -> GameWorld {
        let mut world = GameWorld::new(tokio::sync::mpsc::unbounded_channel().1);
        for (id, balance) in (1..).zip(balances) {
            let mut player = Player::new(id, 1);
            player.balance = balance;
            player.town_id = 8;
            world.players.insert(id, player);
        }
        world
    }

    #[test]
    fn transfers_move_the_money_once() {
        let mut world = world_with([100, u64::MAX - 10]);
        let (rich, poor) = (Account::Online(2), Account::Online(1));
        assert!(transfer(&mut world, rich, poor, 50));
        assert_eq!((world.players[&1].balance, world.players[&2].balance), (150, u64::MAX - 60));
        assert!(!transfer(&mut world, poor, rich, 151), "more than the balance");
        assert!(!transfer(&mut world, poor, rich, 100), "it would overflow");
        assert!(!transfer(&mut world, poor, rich, 0));
        assert_eq!(world.players[&1].balance, 150);
    }

    #[test]
    fn first_towns_and_mainland_do_not_mix() {
        assert!(towns_allow(8, 9, 4) && towns_allow(1, 2, 4));
        assert!(!towns_allow(1, 8, 4) && !towns_allow(8, 1, 4));
    }

    #[test]
    fn deposits_only_what_is_carried() {
        let mut world = world_with([100, 0]);
        assert!(!deposit(&mut world, 1, Account::Online(1), Some(50)));
        assert_eq!(world.players[&1].balance, 100);
    }
}
