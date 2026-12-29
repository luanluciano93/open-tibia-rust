//! Player groups of `data/XML/groups.xml`: who is staff and what each group
//! may do. Maps to C++ `creatures/players/grouping/groups.cpp`.

use std::collections::HashMap;
use std::path::Path;
use std::sync::LazyLock;

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

use super::player::Player;

/// Flags in the order of C++ `PlayerFlags_t`: the index is the bit.
const FLAGS: [&str; 47] = [
    "cannotusecombat",
    "cannotattackplayer",
    "cannotattackmonster",
    "cannotbeattacked",
    "canconvinceall",
    "cansummonall",
    "canillusionall",
    "cansenseinvisibility",
    "ignoredbymonsters",
    "notgaininfight",
    "hasinfinitemana",
    "hasinfiniteharmony",
    "hasinfinitesoul",
    "hasnoexhaustion",
    "cannotusespells",
    "cannotpickupitem",
    "canalwayslogin",
    "canbroadcast",
    "canedithouses",
    "cannotbebanned",
    "cannotbepushed",
    "hasinfinitecapacity",
    "canpushallcreatures",
    "cantalkredprivate",
    "cantalkredchannel",
    "talkorangehelpchannel",
    "notgainexperience",
    "notgainmana",
    "notgainhealth",
    "notgainskill",
    "setmaxspeed",
    "specialvip",
    "notgenerateloot",
    "cantalkredchannelanonymous",
    "ignoreprotectionzone",
    "ignorespellcheck",
    "ignoreweaponcheck",
    "cannotbemuted",
    "isalwayspremium",
    "canmapclickteleport",
    "ignoredbynpcs",
    "isgametester",
    "canmovefromfar",
    "hasfulllight",
    "allowidle",
    "notgainunjustified",
    "canwearallmounts",
];

pub const FLAG_COUNT: u32 = FLAGS.len() as u32;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Group {
    pub id: u8,
    pub name: String,
    /// Staff.
    pub access: bool,
    pub flags: u64,
    pub max_depot_items: u32,
    pub max_vip_entries: u32,
    /// Look type of its members, whatever they chose. Zero leaves it to them.
    pub outfit: u16,
}

static GROUPS: LazyLock<HashMap<u8, Group>> = LazyLock::new(|| {
    let folder = if cfg!(test) {
        concat!(env!("CARGO_MANIFEST_DIR"), "/data").to_string()
    } else {
        crate::config::get_string("coreDirectory")
    };
    let path = Path::new(&folder).join("XML/groups.xml");
    match std::fs::read_to_string(&path) {
        Ok(xml) => parse(&xml),
        Err(e) => {
            tracing::error!("{}: {e}", path.display());
            HashMap::new()
        }
    }
});

pub fn group(id: u8) -> Option<&'static Group> {
    GROUPS.get(&id)
}

fn is_on(value: &str) -> bool {
    matches!(value, "1" | "true" | "yes")
}

fn parse(xml: &str) -> HashMap<u8, Group> {
    let mut reader = Reader::from_str(xml);
    let mut groups: HashMap<u8, Group> = HashMap::new();
    let mut current = 0;
    loop {
        match reader.read_event() {
            Ok(Event::Start(tag) | Event::Empty(tag)) => match tag.name().as_ref() {
                b"group" => {
                    let group = read_group(&tag);
                    current = group.id;
                    groups.insert(current, group);
                }
                b"flag" => {
                    if let Some(group) = groups.get_mut(&current) {
                        group.flags |= read_flag(&tag);
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(e) => {
                tracing::error!("groups.xml: {e}");
                break;
            }
            _ => {}
        }
    }
    groups
}

fn attributes<'a>(tag: &'a BytesStart) -> impl Iterator<Item = (String, String)> + 'a {
    tag.attributes().flatten().map(|attribute| {
        (
            String::from_utf8_lossy(attribute.key.as_ref()).to_lowercase(),
            String::from_utf8_lossy(&attribute.value).into_owned(),
        )
    })
}

fn read_group(tag: &BytesStart) -> Group {
    let mut group = Group::default();
    for (key, value) in attributes(tag) {
        match key.as_str() {
            "id" => group.id = value.parse().unwrap_or(0),
            "name" => group.name = value,
            "access" => group.access = is_on(&value),
            "maxdepotitems" => group.max_depot_items = value.parse().unwrap_or(0),
            "outfit" => group.outfit = value.parse().unwrap_or(0),
            "maxvipentries" => group.max_vip_entries = value.parse().unwrap_or(0),
            _ => {}
        }
    }
    group
}

/// `<flag cannotusecombat="1" />`, as a bit.
fn read_flag(tag: &BytesStart) -> u64 {
    attributes(tag)
        .next()
        .filter(|(_, value)| is_on(value))
        .and_then(|(name, _)| FLAGS.iter().position(|flag| *flag == name))
        .map_or(0, |bit| 1 << bit)
}

impl Player {
    pub fn group(&self) -> Option<&'static Group> {
        group(self.group_id)
    }

    /// Staff (C++ `isAccessPlayer`); tutors are not.
    pub fn is_access(&self) -> bool {
        self.group().is_some_and(|group| group.access)
    }

    pub fn set_group(&mut self, id: u8) {
        self.group_id = id;
        self.group_flags = self.group().map_or(0, |group| group.flags);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::player::combat_state::{
        FLAG_CANNOT_USE_COMBAT, FLAG_CAN_SENSE_INVISIBILITY, FLAG_IGNORE_WEAPON_CHECK, FLAG_IS_GAME_TESTER,
        FLAG_NOT_GAIN_UNJUSTIFIED,
    };

    #[test]
    fn staff_starts_at_gamemaster() {
        let access = |id| {
            let mut player = Player::new(1, 1);
            player.set_group(id);
            player.is_access()
        };
        assert_eq!([1, 2, 3, 4, 5, 6].map(access), [false, false, false, true, true, true]);
    }

    #[test]
    fn flags_come_from_the_xml() {
        let mut player = Player::new(1, 1);
        assert_eq!(player.group_flags, 0);
        player.set_group(4);
        assert!(player.has_flag(FLAG_CANNOT_USE_COMBAT));
        player.set_group(1);
        assert_eq!(player.group_flags, 0);
    }

    #[test]
    fn names_match_the_bits_the_combat_reads() {
        let bit = |name| 1u64 << FLAGS.iter().position(|flag| *flag == name).unwrap();
        assert_eq!(bit("cansenseinvisibility"), FLAG_CAN_SENSE_INVISIBILITY);
        assert_eq!(bit("isgametester"), FLAG_IS_GAME_TESTER);
        assert_eq!(bit("ignoreweaponcheck"), FLAG_IGNORE_WEAPON_CHECK);
        assert_eq!(bit("notgainunjustified"), FLAG_NOT_GAIN_UNJUSTIFIED);
        let groups = parse("<groups><group id=\"9\" access=\"1\"><flags>\
            <flag cannotusecombat=\"0\"/><flag setmaxspeed=\"1\"/></flags></group></groups>");
        assert_eq!(groups[&9].flags, bit("setmaxspeed"));
    }
}
