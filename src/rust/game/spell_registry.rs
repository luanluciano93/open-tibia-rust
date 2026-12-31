//! Instant spells and runes registered by the scripts (`Spell():register()`).
//!
//! Maps to C++ `Spells` and the data of `Spell`, `InstantSpell` and
//! `RuneSpell` (`creatures/combat/spells.cpp`). [`crate::game::spell_cast`]
//! checks and casts them.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use parking_lot::RwLock;

/// Cooldown groups of the client (C++ `SpellGroup_t`).
pub const GROUP_ATTACK: u8 = 1;
pub const GROUP_FOCUS: u8 = 7;

/// Rules a script gives to a spell. The defaults are the ones of C++ `Spell`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpellData {
    /// Id the client knows; 0 when the script gives none.
    pub spell_id: u16,
    pub name: String,
    /// Lowercase words of an instant spell, empty for a rune.
    pub words: String,
    /// Item of a rune, 0 for an instant spell.
    pub rune_id: u16,
    pub level: u32,
    pub magic_level: u32,
    pub mana: u32,
    pub mana_percent: u32,
    pub soul: u32,
    pub cooldown: u32,
    pub group: u8,
    pub group_cooldown: u32,
    pub secondary_group: u8,
    pub secondary_group_cooldown: u32,
    /// Base power of the 15.25 formulas (`spell:basePower()`).
    pub base_power: u16,
    pub range: Option<i32>,
    pub enabled: bool,
    pub premium: bool,
    pub need_learn: bool,
    pub need_weapon: bool,
    /// Vocations allowed to cast it; empty means every one.
    pub vocations: Vec<String>,
    /// The vocations that have it in their list of spells.
    pub listed_for: Vec<String>,
    /// The spell spends the harmony of the monk.
    pub harmony: bool,
    pub aggressive: bool,
    pub pz_locked: bool,
    pub self_target: bool,
    pub need_target: bool,
    pub allow_on_self: bool,
    pub blocking_solid: bool,
    pub blocking_creature: bool,
    /// C++ `SPELL_OR_RUNE` when the script does not say.
    pub cast_sound: u16,
    pub impact_sound: u16,

    // Instant spells
    pub need_direction: bool,
    /// Cast on the tile aimed by the client (`spell:needPosition()`).
    pub need_position: bool,
    pub caster_target_or_direction: bool,
    pub has_params: bool,
    pub has_player_name_param: bool,

    /// The target has to be in sight.
    pub line_of_sight: bool,

    // Runes
    pub charges: u32,
    pub remove_on_use: bool,
    pub allow_far_use: bool,
    pub check_floor: bool,
}

impl Default for SpellData {
    fn default() -> Self {
        Self {
            spell_id: 0,
            name: String::new(),
            words: String::new(),
            rune_id: 0,
            level: 0,
            magic_level: 0,
            mana: 0,
            mana_percent: 0,
            soul: 0,
            cooldown: 1000,
            group: 0,
            group_cooldown: 1000,
            secondary_group: 0,
            secondary_group_cooldown: 0,
            base_power: 0,
            range: None,
            enabled: true,
            premium: false,
            need_learn: false,
            need_weapon: false,
            vocations: Vec::new(),
            listed_for: Vec::new(),
            harmony: false,
            aggressive: true,
            pz_locked: false,
            self_target: false,
            need_target: false,
            allow_on_self: true,
            blocking_solid: false,
            blocking_creature: false,
            cast_sound: 10,
            impact_sound: 0,
            need_direction: false,
            need_position: false,
            caster_target_or_direction: false,
            has_params: false,
            has_player_name_param: false,
            line_of_sight: true,
            charges: 0,
            remove_on_use: false,
            allow_far_use: false,
            check_floor: true,
        }
    }
}

impl SpellData {
    pub fn is_rune(&self) -> bool {
        self.rune_id != 0
    }

    pub fn is_attack(&self) -> bool {
        self.group == GROUP_ATTACK
    }

    pub fn has_secondary_group(&self) -> bool {
        self.secondary_group != 0
    }

    pub fn accepts_vocation(&self, vocation: &str) -> bool {
        self.vocations.is_empty()
            || self.vocations.iter().any(|name| name.eq_ignore_ascii_case(vocation))
    }
}

#[derive(Default)]
struct Registry {
    instants: HashMap<String, Arc<SpellData>>,
    /// The same spells, by the name in lower case.
    instants_by_name: HashMap<String, Arc<SpellData>>,
    runes: HashMap<u16, Arc<SpellData>>,
}

static REGISTRY: LazyLock<RwLock<Registry>> = LazyLock::new(RwLock::default);

/// Register a spell. False, keeping the first one, when its words or its rune
/// are taken.
pub fn register(mut spell: SpellData) -> bool {
    use std::collections::hash_map::Entry;
    let mut registry = REGISTRY.write();
    if spell.is_rune() {
        match registry.runes.entry(spell.rune_id) {
            Entry::Occupied(_) => return false,
            Entry::Vacant(free) => free.insert(Arc::new(spell)),
        };
        return true;
    }
    spell.words = normalize_words(&spell.words);
    if spell.words.is_empty() {
        return false;
    }
    let spell = Arc::new(spell);
    match registry.instants.entry(spell.words.clone()) {
        Entry::Occupied(_) => return false,
        Entry::Vacant(free) => free.insert(Arc::clone(&spell)),
    };
    registry.instants_by_name.entry(spell.name.to_ascii_lowercase()).or_insert(spell);
    true
}

/// Number of instant spells and of runes.
pub fn counts() -> (usize, usize) {
    let registry = REGISTRY.read();
    (registry.instants.len(), registry.runes.len())
}

/// Every instant spell, by its words.
pub fn instants() -> Vec<Arc<SpellData>> {
    let mut spells: Vec<_> = REGISTRY.read().instants.values().cloned().collect();
    spells.sort_by(|a, b| a.words.cmp(&b.words));
    spells
}

/// Instant spell with these words.
pub fn find_spell(words: &str) -> Option<Arc<SpellData>> {
    REGISTRY.read().instants.get(&normalize_words(words)).cloned()
}

/// Rune of an item.
pub fn find_rune(item_id: u16) -> Option<Arc<SpellData>> {
    REGISTRY.read().runes.get(&item_id).cloned()
}

/// Instant spell with this name (case-insensitive).
pub fn find_spell_by_name(name: &str) -> Option<Arc<SpellData>> {
    REGISTRY.read().instants_by_name.get(&name.to_ascii_lowercase()).cloned()
}

/// What a monster casts with this name: a rune comes before the spell that makes
/// it (C++ `Spells::getSpellByName`).
pub fn find_monster_spell(name: &str) -> Option<Arc<SpellData>> {
    find_rune_by_name(name).or_else(|| find_spell_by_name(name))
}

/// Rune with this name (case-insensitive).
pub fn find_rune_by_name(name: &str) -> Option<Arc<SpellData>> {
    REGISTRY.read().runes.values().find(|rune| rune.name.eq_ignore_ascii_case(name)).cloned()
}

/// Secondary cooldown group of a spell, when it has one.
pub fn secondary_group_of(spell_id: u16) -> Option<u8> {
    let registry = REGISTRY.read();
    let spell = registry.instants.values().find(|spell| spell.spell_id == spell_id)?;
    Some(spell.secondary_group).filter(|group| *group > 0)
}

/// Split `words "param"`, and find the spell. Nothing when the text gives a
/// parameter the spell does not take, or lacks the one it needs.
pub fn find_spell_with_param(text: &str) -> Option<(Arc<SpellData>, Option<&str>)> {
    let text = text.trim();
    let quoted = text
        .split_once('"')
        .filter(|(words, _)| text.len() >= 4 && words.ends_with(' '))
        .map(|(words, param)| (words, param.strip_suffix('"').unwrap_or(param)));
    let (words, param) = match quoted {
        Some((words, param)) => (words, Some(param).filter(|param| !param.is_empty())),
        None => (text, None),
    };
    let spell = find_spell(words).filter(|spell| spell.has_params == param.is_some())?;
    Some((spell, param))
}

/// The instant spells of a vocation that the client knows, by id (C++
/// `Spells::getSpellsByVocation`).
pub fn spells_of_vocation(vocation: &str) -> Vec<Arc<SpellData>> {
    let registry = REGISTRY.read();
    let mut spells: Vec<_> = registry
        .instants
        .values()
        .filter(|spell| spell.spell_id != 0 && spell.listed_for.iter().any(|name| name.eq_ignore_ascii_case(vocation)))
        .cloned()
        .collect();
    spells.sort_unstable_by_key(|spell| spell.spell_id);
    spells
}

/// Ids of the spells `vocation` can cast at (level, magic level) `new` but
/// could not at `old`, leaving out the ones that have to be learned.
pub fn spells_unlocked_between(vocation: &str, old: (u32, u32), new: (u32, u32)) -> Vec<u16> {
    let registry = REGISTRY.read();
    unlocked_between(registry.instants.values().map(Arc::as_ref), vocation, old, new)
}

fn unlocked_between<'a>(
    spells: impl Iterator<Item = &'a SpellData>,
    vocation: &str,
    old: (u32, u32),
    new: (u32, u32),
) -> Vec<u16> {
    let mut ids: Vec<u16> = spells
        .filter(|spell| {
            let castable = |(level, magic_level): (u32, u32)| {
                level >= spell.level && magic_level >= spell.magic_level
            };
            spell.spell_id != 0
                && !spell.need_learn
                && !spell.vocations.is_empty()
                && spell.accepts_vocation(vocation)
                && castable(new)
                && !castable(old)
        })
        .map(|spell| spell.spell_id)
        .collect();
    ids.sort_unstable();
    ids
}

/// C++ `stringToSpellGroup`, which also takes the number of the group.
pub fn spell_group_id(group: &str) -> u8 {
    match group.trim().to_ascii_lowercase().as_str() {
        "attack" | "1" => GROUP_ATTACK,
        "healing" | "2" => 2,
        "support" | "3" => 3,
        "special" | "4" => 4,
        "crippling" | "6" => 6,
        "focus" | "7" => GROUP_FOCUS,
        "ultimatestrikes" | "8" => 8,
        "greatbeams" | "9" => 9,
        "burstsofnature" | "10" => 10,
        "stance" | "11" => 11,
        _ => 0,
    }
}

fn normalize_words(words: &str) -> String {
    words.trim().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instant(words: &str, name: &str) -> SpellData {
        SpellData { words: words.into(), name: name.into(), ..SpellData::default() }
    }

    #[test]
    fn spells_are_found_by_words_and_by_name() {
        assert!(register(instant(" UTReg Find ", "Registry Find")));
        let by_words = find_spell("utreg FIND").expect("palavras");
        assert_eq!(by_words.name, "Registry Find");
        assert_eq!(find_spell_by_name("registry find"), Some(by_words));
        assert_eq!(find_spell("utreg nada"), None);
        assert_eq!(find_spell(""), None);
    }

    #[test]
    fn the_first_spell_keeps_its_words() {
        assert!(register(instant("utreg twice", "First")));
        assert!(!register(instant("utreg twice", "Second")));
        assert_eq!(find_spell("utreg twice").unwrap().name, "First");
        assert!(!register(SpellData::default()), "sem palavras");
    }

    #[test]
    fn runes_are_found_by_item() {
        let rune = SpellData { rune_id: 60_123, name: "Registry Rune".into(), ..SpellData::default() };
        assert!(register(rune.clone()));
        assert!(!register(rune));
        assert_eq!(find_rune(60_123).unwrap().name, "Registry Rune");
        assert!(find_rune_by_name("registry rune").is_some());
        assert!(find_spell_by_name("registry rune").is_none(), "runa nao e magia instantanea");
    }

    #[test]
    fn a_monster_casts_the_rune_and_not_the_spell_that_makes_it() {
        register(instant("utreg make", "Registry Twin"));
        register(SpellData { rune_id: 60_124, name: "Registry Twin".into(), ..SpellData::default() });
        register(instant("utreg alone", "Registry Alone"));
        assert_eq!(find_monster_spell("registry twin").unwrap().rune_id, 60_124);
        assert_eq!(find_monster_spell("registry alone").unwrap().words, "utreg alone");
        assert_eq!(find_spell_by_name("REGISTRY TWIN").unwrap().words, "utreg make");
    }

    #[test]
    fn the_parameter_has_to_match_the_spell() {
        register(instant("utreg plain", "Registry Plain"));
        register(SpellData { has_params: true, ..instant("utreg sio", "Registry Sio") });
        let param = |text| find_spell_with_param(text).map(|(_, param)| param.map(str::to_string));
        assert_eq!(param("utreg plain"), Some(None));
        assert_eq!(param("utreg plain \"abc"), None);
        assert_eq!(param("utreg sio"), None, "falta o parametro");
        assert_eq!(param("utreg sio \"Some One\""), Some(Some("Some One".into())));
        assert_eq!(param("UTREG SIO \"Some One"), Some(Some("Some One".into())));
        assert_eq!(param("utreg sio\"Some One"), None, "o C++ exige o espaco");
    }

    #[test]
    fn unlock_ignores_learned_and_other_vocations() {
        let spell = |id, level, vocation: &str, need_learn| SpellData {
            spell_id: id,
            level,
            need_learn,
            vocations: vec![vocation.into()],
            ..SpellData::default()
        };
        let spells = [
            spell(1, 20, "Knight", false),
            spell(2, 20, "Druid", false),
            spell(3, 20, "Knight", true),
            spell(4, 30, "Knight", false),
            spell(0, 20, "Knight", false),
        ];
        assert_eq!(unlocked_between(spells.iter(), "knight", (19, 0), (20, 0)), vec![1]);
        assert_eq!(unlocked_between(spells.iter(), "knight", (19, 0), (30, 0)), vec![1, 4]);
    }

    #[test]
    fn spell_groups_match_the_client_ids() {
        assert_eq!(spell_group_id("attack"), 1);
        assert_eq!(spell_group_id("BurstsOfNature"), 10);
        assert_eq!(spell_group_id("3"), 3);
        assert_eq!(spell_group_id("nenhum"), 0);
    }
}
