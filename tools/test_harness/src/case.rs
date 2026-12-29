//! Test cases: the characters each one needs and what they send.

use std::collections::HashMap;
use std::fmt::Write;
use std::path::Path;

use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;

use crate::connection::push_string;
use crate::packet::hex;

pub const PASSWORD: &str = "test";
const PASSWORD_SHA1: &str = "a94a8fe5ccb19ba61c4c0873d391e987982fbbd3";
/// Ids of the first account and character. Each case takes the next ones.
const FIRST_ID: u32 = 5000;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    pub name: String,
    /// The first one acts when a step does not say who does.
    #[serde(default)]
    pub players: Vec<Character>,
    /// Compare the packets of the login too.
    #[serde(default)]
    pub login: bool,
    pub steps: Vec<Step>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Character {
    pub name: String,
    pub level: Option<u32>,
    pub vocation: Option<u32>,
    pub group: Option<u32>,
    pub pos: Option<[u16; 3]>,
    /// What it has besides the backpack of `KIT`.
    pub items: Vec<ItemRow>,
    /// Without the items of `KIT`.
    pub bare: bool,
    /// Other columns of `players`.
    pub set: HashMap<String, serde_yaml::Value>,
    /// Statements that run after the character exists. `{id}` and `{account}` are its ids.
    pub sql: Vec<String>,
}

/// `[pid, sid, item, count]` of `player_items`.
#[derive(Debug, Deserialize)]
pub struct ItemRow(u32, u32, u16, u16);

/// The backpack that every character has, with coins, potions, a rope, a sword and a vial.
const KIT: [ItemRow; 7] = [
    ItemRow(3, 101, 2854, 1),
    ItemRow(101, 102, 3035, 50),
    ItemRow(101, 103, 266, 10),
    ItemRow(101, 104, 3003, 1),
    ItemRow(101, 105, 3264, 1),
    ItemRow(101, 106, 3031, 100),
    ItemRow(101, 107, 2874, 1),
];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// What it checks, for the report.
    #[serde(rename = "do")]
    pub what: String,
    /// Number of the character, from 1. The first one when it is missing.
    pub by: Option<usize>,
    /// The packet; see `encode`.
    pub send: Option<String>,
    /// Say this in the default channel.
    pub say: Option<String>,
    /// Extra time before the step, in ms.
    #[serde(default)]
    pub wait: u64,
    /// How long nothing arrives before the step ends, in ms, when the answer comes in parts.
    pub quiet: Option<u64>,
    /// The next step comes right after: what the servers answer is counted there.
    #[serde(default)]
    pub at_once: bool,
    /// Prepares the case: what the servers answer is not compared.
    #[serde(default)]
    pub setup: bool,
}

impl Case {
    /// Whether the packets of a step are compared. Step 0 is the login.
    pub fn compares(&self, step: usize) -> bool {
        step.checked_sub(1).map_or(self.login, |step| !self.steps[step].setup)
    }
}

/// Every case of the files, in order, with the ids of its characters.
pub fn load(directory: &Path) -> Result<Vec<Case>> {
    let mut files: Vec<_> = std::fs::read_dir(directory)?.map(|entry| Ok(entry?.path())).collect::<Result<_>>()?;
    files.retain(|path| path.extension().is_some_and(|extension| extension == "yaml"));
    files.sort();
    let mut cases = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(&file)?;
        let mut group: Vec<Case> = serde_yaml::from_str(&text).with_context(|| file.display().to_string())?;
        let prefix = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        for case in &mut group {
            case.name = format!("{prefix}/{}", case.name);
            if case.players.is_empty() {
                case.players.push(Character::default());
            }
        }
        cases.append(&mut group);
    }
    // Names are what the servers show, so they depend on the case only.
    for case in &mut cases {
        let words: Vec<String> = case.name.split(|c: char| !c.is_ascii_alphabetic()).filter(|word| !word.is_empty()).map(capitalized).collect();
        for (index, player) in case.players.iter_mut().enumerate() {
            if player.name.is_empty() {
                player.name = format!("{} {}", words.join(" "), ["One", "Two", "Three", "Four"][index]);
            }
        }
    }
    Ok(cases)
}

fn capitalized(word: &str) -> String {
    let mut letters = word.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().collect::<String>() + letters.as_str())
}

/// The account name and the database id of each character, by the order of the cases.
pub fn account_of(cases: &[Case], case: usize, player: usize) -> (String, u32) {
    let before: usize = cases[..case].iter().map(|case| case.players.len()).sum();
    let id = FIRST_ID + (before + player) as u32;
    (format!("harness{id}"), id)
}

/// The statements that create the characters of every case.
pub fn seed(cases: &[Case]) -> Result<String> {
    let mut sql = String::new();
    for (c, case) in cases.iter().enumerate() {
        for (p, player) in case.players.iter().enumerate() {
            let (account, id) = account_of(cases, c, p);
            let level = player.level.unwrap_or(100);
            let experience = experience_for(u64::from(level));
            let [x, y, z] = player.pos.unwrap_or([32369, 32241, 7]);
            let mut columns: HashMap<String, String> = [
                ("name", format!("'{}'", player.name)),
                ("id", id.to_string()),
                ("account_id", id.to_string()),
                ("group_id", player.group.unwrap_or(1).to_string()),
                ("level", level.to_string()),
                ("experience", experience.to_string()),
                ("vocation", player.vocation.unwrap_or(4).to_string()),
                ("health", "1000".into()),
                ("healthmax", "1000".into()),
                ("mana", "1000".into()),
                ("manamax", "1000".into()),
                ("looktype", "128".into()),
                ("lookhead", "78".into()),
                ("lookbody", "68".into()),
                ("looklegs", "58".into()),
                ("lookfeet", "76".into()),
                ("sex", "1".into()),
                ("cap", "2000".into()),
                ("soul", "100".into()),
                ("town_id", "8".into()),
                ("posx", x.to_string()),
                ("posy", y.to_string()),
                ("posz", z.to_string()),
                ("conditions", "''".into()),
                ("lastlogin", "1700000000".into()),
                ("lastlogout", "1700000100".into()),
            ]
            .map(|(name, value)| (name.to_owned(), value))
            .into();
            for (name, value) in &player.set {
                let value = match value {
                    serde_yaml::Value::String(text) => format!("'{text}'"),
                    other => serde_yaml::to_string(other)?.trim().to_owned(),
                };
                columns.insert(name.clone(), value);
            }
            let mut columns: Vec<_> = columns.into_iter().collect();
            columns.sort();
            let (names, values): (Vec<_>, Vec<_>) = columns.into_iter().unzip();
            writeln!(sql, "INSERT INTO accounts (id, name, email, password, type, premdays, lastday, creation, coins, coins_transferable) VALUES ({id}, '{account}', '{account}', '{PASSWORD_SHA1}', 1, 60, UNIX_TIMESTAMP() + 60 * 86400, 1600000000, 5000, 5000);")?;
            writeln!(sql, "INSERT INTO players (`{}`) VALUES ({});", names.join("`, `"), values.join(", "))?;
            for ItemRow(pid, sid, item, count) in KIT.iter().filter(|_| !player.bare).chain(&player.items) {
                writeln!(sql, "INSERT INTO player_items (player_id, pid, sid, itemtype, count, attributes) VALUES ({id}, {pid}, {sid}, {item}, {count}, '');")?;
            }
            // The servers draw these lists when a character has none. Rat, spider and seven more.
            let list: String = [21u16, 30, 56, 16, 43, 2, 5, 15, 27].iter().map(|race| hex(&race.to_le_bytes())).collect();
            for (slot, state) in [(0, 3), (1, 3), (2, 0)] {
                let list = if state == 3 { format!("x'{list}'") } else { "''".into() };
                writeln!(sql, "INSERT INTO player_prey VALUES ({id}, {slot}, {state}, '0', 0, 0, 0, '0', '0', 0, {list});")?;
            }
            for statement in &player.sql {
                writeln!(sql, "{};", statement.replace("{id}", &id.to_string()).replace("{account}", &id.to_string()))?;
            }
        }
    }
    Ok(sql)
}

fn experience_for(level: u64) -> u64 {
    let n = level.saturating_sub(1);
    // 50/3 * (L^3 - 6L^2 + 17L - 12), as `Player::getExpForLevel`.
    ((n + 1).pow(3) + 17 * (n + 1) - 6 * (n + 1).pow(2) - 12) * 50 / 3
}

/// Turns the text of a packet into its bytes. Words are separated by spaces:
///
/// | Word | Bytes |
/// | --- | --- |
/// | `82` | one byte, in hexadecimal |
/// | `u8:5` `u16:5` `u32:5` `u64:5` | a number |
/// | `"text"` | a string with its length; `_` stands for a space |
/// | `pos:32369,32241,7` | a position |
/// | `slot:3` | an inventory slot, as a position |
/// | `box:0,2` | place 2 of the open container 0, as a position |
/// | `id:Rat` | the creature last seen with this name; `id:2` is the second character of the case |
/// | `guid:2` | the database id of the second character |
/// | `name:2` | its name, as a string |
pub fn encode(text: &str, creature: impl Fn(&str) -> Option<u32>, players: &[(u32, &str)]) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    for word in text.split_whitespace() {
        let player = |number: &str| players.get(number.parse::<usize>()?.wrapping_sub(1)).copied().context("no such character");
        let numbers = |list: &str| -> Result<Vec<u64>> { list.split(',').map(|n| Ok(n.parse::<u64>()?)).collect() };
        let mut position = |x: u64, y: u64, z: u64| {
            bytes.extend((x as u16).to_le_bytes());
            bytes.extend((y as u16).to_le_bytes());
            bytes.push(z as u8);
        };
        if let Some(text) = word.strip_prefix('"') {
            push_string(&mut bytes, &text.trim_end_matches('"').replace('_', " "));
            continue;
        }
        let Some((kind, value)) = word.split_once(':') else {
            bytes.push(u8::from_str_radix(word, 16).with_context(|| format!("'{word}' is not a byte"))?);
            continue;
        };
        match (kind, value) {
            ("pos", value) => match numbers(value)?[..] {
                [x, y, z] => position(x, y, z),
                _ => bail!("position '{value}'"),
            },
            ("slot", value) => position(0xFFFF, value.parse()?, 0),
            ("box", value) => match numbers(value)?[..] {
                [container, place] => position(0xFFFF, 0x40 | container, place),
                _ => bail!("container place '{value}'"),
            },
            ("u8", value) => bytes.push(value.parse()?),
            ("u16", value) => bytes.extend(value.parse::<u16>()?.to_le_bytes()),
            ("u32", value) => bytes.extend(value.parse::<u32>()?.to_le_bytes()),
            ("u64", value) => bytes.extend(value.parse::<u64>()?.to_le_bytes()),
            ("id", name) => {
                let name = player(name).map_or_else(|_| name.replace('_', " "), |(_, name)| name.to_owned());
                bytes.extend(creature(&name).ok_or_else(|| anyhow!("no creature called {name} was seen"))?.to_le_bytes());
            }
            ("guid", number) => bytes.extend(player(number)?.0.to_le_bytes()),
            ("name", number) => push_string(&mut bytes, player(number)?.1),
            _ => bail!("'{word}'"),
        }
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_are_written_as_text() {
        let bytes = encode("82 pos:258,3,7 u16:5 \"a_b\" id:Old_Rat box:1,2 guid:1 name:1 id:1", |name| (name == "Old Rat" || name == "Bo").then_some(9), &[(7, "Bo")]).unwrap();
        assert_eq!(bytes, [0x82, 2, 1, 3, 0, 7, 5, 0, 3, 0, b'a', b' ', b'b', 9, 0, 0, 0, 0xFF, 0xFF, 0x41, 0, 2, 7, 0, 0, 0, 2, 0, b'B', b'o', 9, 0, 0, 0]);
        assert!(encode("id:Nobody", |_| None, &[]).is_err());
        assert!(encode("xyz", |_| None, &[]).is_err());
    }

    #[test]
    fn levels_have_the_experience_of_the_server() {
        assert_eq!([1, 2, 8, 100].map(experience_for), [0, 100, 4200, 15_694_800]);
    }

    #[test]
    fn the_cases_of_the_repository_are_valid() {
        let cases = load(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/cases"))).unwrap();
        let mut names: Vec<&str> = cases.iter().flat_map(|case| case.players.iter().map(|player| player.name.as_str())).collect();
        let total = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), total, "two characters with the same name");
        for case in &cases {
            for step in &case.steps {
                if let Some(send) = &step.send {
                    encode(send, |_| Some(1), &[(1, "a"); 4]).unwrap_or_else(|e| panic!("{}: {}: {e}", case.name, step.what));
                }
            }
        }
    }
}
