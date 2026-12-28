//! `player:` methods of the task board. Most of them set what the
//! `/taskboard` command of the datapack wants to show.
//! C++ side: `player_functions.cpp`.

use mlua::prelude::*;

use crate::creatures::player::bestiary::race_index;
use crate::creatures::player::systems::task_board::{
    BountyState, BountyTask, BountyTasks, WeeklyTasks, LAST_DIFFICULTY, TALISMAN_PATHS,
};
use crate::game::game::GameWorld;
use crate::lua::refs::LuaPlayerRef;
use crate::lua::world_bridge::{with_world, with_world_mut};
use crate::utils::definitions::CreatureId;

type Hunt = (u16, u16, Option<u16>, Option<u32>, Option<u8>);

fn change<R>(
    id: CreatureId,
    change: impl FnOnce(&mut BountyTasks, &mut WeeklyTasks) -> R,
) -> Option<R> {
    with_world_mut(|world| {
        let player = world.players.get_mut(&id)?;
        Some(change(&mut player.bounty_tasks, &mut player.weekly_tasks))
    })
    .flatten()
}

fn act(id: CreatureId, act: impl FnOnce(&mut GameWorld)) -> Option<bool> {
    with_world_mut(|world| {
        world.players.contains_key(&id).then(|| {
            act(world);
            true
        })
    })
    .flatten()
}

/// Something of the bounty hunt, from one number.
fn set_bounty<M, A>(methods: &mut M, name: &str, set: fn(&mut BountyTasks, A))
where
    M: LuaUserDataMethods<LuaPlayerRef>,
    A: FromLuaMulti + 'static,
{
    methods.add_method(name, move |_, this, value: A| {
        Ok(change(this.0, |bounty, _| {
            set(bounty, value);
            true
        }))
    });
}

/// Something of the week; `false` when it has no such task.
fn set_weekly<M, A>(methods: &mut M, name: &str, set: fn(&mut WeeklyTasks, A) -> bool)
where
    M: LuaUserDataMethods<LuaPlayerRef>,
    A: FromLuaMulti + 'static,
{
    methods
        .add_method(name, move |_, this, value: A| Ok(change(this.0, |_, weekly| set(weekly, value))));
}

fn hunt(values: Hunt) -> BountyTask {
    let (race_id, required_kills, kills, reward_exp, reward_points) = values;
    BountyTask {
        race_id,
        required_kills,
        kills: kills.unwrap_or(0),
        reward_exp: reward_exp.unwrap_or(0),
        reward_points: reward_points.unwrap_or(0),
        ..BountyTask::default()
    }
}

pub fn add_methods<M: LuaUserDataMethods<LuaPlayerRef>>(methods: &mut M) {
    methods.add_method("sendBountyTaskData", |_, this, ()| {
        Ok(act(this.0, |world| world.send_bounty_tasks(this.0)))
    });
    methods.add_method("sendWeeklyTaskData", |_, this, ()| {
        Ok(act(this.0, |world| world.send_weekly_tasks(this.0)))
    });
    methods.add_method("sendHuntingTaskShopData", |_, this, ()| {
        Ok(act(this.0, |world| world.send_task_shop(this.0)))
    });
    methods.add_method("sendTaskBoardResourceBalance", |_, this, ()| {
        Ok(act(this.0, |world| world.send_task_balances(this.0)))
    });

    methods.add_method("getBountyPoints", |_, this, ()| {
        Ok(change(this.0, |bounty, _| bounty.points))
    });
    methods.add_method("getRerollTasks", |_, this, ()| {
        Ok(change(this.0, |bounty, _| bounty.rerolls))
    });
    let balances: [(&str, fn(&mut BountyTasks, u32)); 4] = [
        ("addBountyPoints", |bounty, amount| bounty.points = bounty.points.saturating_add(amount)),
        ("removeBountyPoints", |bounty, amount| bounty.points = bounty.points.saturating_sub(amount)),
        ("addRerollTasks", |bounty, amount| {
            bounty.rerolls = u32::from(bounty.rerolls).saturating_add(amount).min(255) as u8;
        }),
        ("removeRerollTasks", |bounty, amount| {
            bounty.rerolls = u32::from(bounty.rerolls).saturating_sub(amount) as u8;
        }),
    ];
    for (name, set) in balances {
        methods.add_method(name, move |_, this, amount: u32| {
            let changed = change(this.0, |bounty, _| set(bounty, amount));
            Ok(changed.and_then(|()| act(this.0, |world| world.send_bounty_tasks(this.0))))
        });
    }

    set_bounty(methods, "setBountyTaskState", |bounty, state: u8| {
        bounty.state = BountyState::from_u8(state);
    });
    set_bounty(methods, "setBountyTaskDifficulty", |bounty, difficulty: u8| {
        bounty.difficulty = difficulty.min(LAST_DIFFICULTY);
    });
    set_bounty(methods, "clearBountyCreatureList", |bounty, ()| bounty.offers.clear());
    set_bounty(methods, "setBountyRerollTokens", |bounty, tokens: u8| bounty.rerolls = tokens);
    set_bounty(methods, "setBountyRerollTimestamp", |bounty, at: i64| bounty.free_reroll_at = at);
    methods.add_method(
        "setBountyActiveTask",
        |_, this, (race, required, kills, exp, points, grade, difficulty): (u16, u16, Option<u16>, Option<u32>, Option<u8>, Option<u8>, Option<u8>)| {
            Ok(change(this.0, |bounty, _| {
                bounty.active = BountyTask {
                    grade: grade.unwrap_or(0),
                    difficulty: difficulty.unwrap_or(0),
                    index: bounty.active.index,
                    ..hunt((race, required, kills, exp, points))
                };
                true
            }))
        },
    );
    methods.add_method(
        "addBountyCreature",
        |_, this, (race, required, kills, exp, points, claim, grade): (u16, u16, Option<u16>, Option<u32>, Option<u8>, Option<u8>, Option<u8>)| {
            Ok(change(this.0, |bounty, _| {
                bounty.offers.push(BountyTask {
                    claim: claim.unwrap_or(0),
                    grade: grade.unwrap_or(0),
                    difficulty: bounty.difficulty,
                    index: bounty.offers.len() as u8,
                    ..hunt((race, required, kills, exp, points))
                });
                true
            }))
        },
    );
    methods.add_method("generateBountyCreatureList", |_, this, difficulty: Option<u8>| {
        let drawn = change(this.0, |bounty, _| {
            bounty.difficulty = difficulty.unwrap_or(0).min(LAST_DIFFICULTY);
            bounty.draw_offers(&race_index().creatures, &mut rand::thread_rng());
        });
        Ok(drawn.and_then(|()| act(this.0, |world| world.send_bounty_tasks(this.0))))
    });
    methods.add_method("setBountyTalismanLevel", |_, this, (path, level): (usize, u8)| {
        Ok(change(this.0, |bounty, _| {
            bounty.talisman.get_mut(path).map(|talisman| *talisman = level).is_some()
        }))
    });
    methods.add_method("getBountyTalismanLevel", |_, this, path: usize| {
        Ok(change(this.0, |bounty, _| {
            if path < TALISMAN_PATHS { bounty.talisman[path] } else { 0 }
        }))
    });
    methods.add_method("isBountyTalismanEquipped", |_, this, ()| {
        Ok(with_world(|world| {
            world.players.get(&this.0).map(|player| player.is_bounty_talisman_equipped())
        })
        .flatten())
    });

    methods.add_method("weeklyTaskExpansion", |_, this, unlocked: Option<bool>| {
        Ok(change(this.0, |_, weekly| match unlocked {
            Some(unlocked) => {
                weekly.expansion = unlocked;
                true
            }
            None => weekly.expansion,
        }))
    });
    methods.add_method("resetWeeklyTasks", |_, this, ()| {
        let reset = change(this.0, |_, weekly| weekly.finished = 1);
        Ok(reset.and_then(|()| act(this.0, |world| world.send_weekly_tasks(this.0))))
    });
    methods.add_method("performWeeklyReset", |_, this, ()| {
        Ok(act(this.0, |world| {
            world.perform_weekly_reset(this.0);
            world.send_weekly_tasks(this.0);
        }))
    });
    methods.add_method("generateWeeklyTasks", |_, this, difficulty: Option<u8>| {
        Ok(act(this.0, |world| world.start_week(this.0, difficulty.unwrap_or(0))))
    });
    set_weekly(methods, "setWeeklyDifficulty", |weekly, difficulty: u8| {
        weekly.difficulty = difficulty;
        weekly.multiplier = difficulty.min(LAST_DIFFICULTY);
        true
    });
    set_weekly(methods, "setWeeklyDifficultyMultiplier", |weekly, value: Option<u8>| {
        weekly.multiplier = value.unwrap_or(0);
        true
    });
    set_weekly(methods, "setWeeklyKillTaskProgress", |weekly, (index, kills): (usize, u16)| {
        weekly.kills.get_mut(index).map(|task| task.kills = kills).is_some()
    });
    set_weekly(
        methods,
        "setWeeklyDeliveryTaskProgress",
        |weekly, (index, collected, delivered): (usize, u32, Option<u8>)| {
            let task = weekly.deliveries.get_mut(index);
            task.map(|task| {
                task.collected = collected;
                task.delivered = delivered.unwrap_or(0);
            })
            .is_some()
        },
    );
    set_weekly(
        methods,
        "setWeeklyDeliveryUnknowns",
        |weekly, (index, first, second): (usize, Option<u8>, Option<u8>)| {
            let task = weekly.deliveries.get_mut(index);
            task.map(|task| task.unknown = [first.unwrap_or(0), second.unwrap_or(0)]).is_some()
        },
    );
    set_weekly(methods, "setWeeklyAnyCreatureProgress", |weekly, kills: u16| {
        weekly.any_kills = kills;
        true
    });
    set_weekly(
        methods,
        "setWeeklyCompletedTasks",
        |weekly, (kills, deliveries): (u8, Option<u8>)| {
            weekly.kills_done = kills;
            weekly.deliveries_done = deliveries.unwrap_or(0);
            true
        },
    );
    set_weekly(methods, "setWeeklyProgressFinished", |weekly, value: Option<u8>| {
        weekly.finished = value.unwrap_or(0);
        true
    });
    set_weekly(
        methods,
        "setWeeklyRewards",
        |weekly, (points, soul_seals): (Option<u32>, Option<u32>)| {
            weekly.reward_points = points.unwrap_or(0);
            weekly.reward_soul_seals = soul_seals.unwrap_or(0);
            true
        },
    );
    set_weekly(
        methods,
        "setWeeklyRewardExp",
        |weekly, (kill, delivery): (Option<u32>, Option<u32>)| {
            weekly.kill_exp = kill.unwrap_or(0);
            weekly.delivery_exp = delivery.unwrap_or(0);
            true
        },
    );
}
