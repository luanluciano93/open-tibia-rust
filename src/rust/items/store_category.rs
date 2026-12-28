//! Categories of the store inbox (C++ `ContainerCategory_t`), from the
//! `primarytype` of each item.

/// In the order of the enum: the index is what goes to the client.
const NAMES: [&str; 121] = [
    "All", "Ammunition", "AmuletsAndNecklaces", "Animals", "Annelids", "Arachnids", "Armors", "ArtificialTiles",
    "AstralShapers", "AttackRunes", "AxeWeapons", "Bats", "Bears", "Birds", "BlessingCharms", "Blobs", "Books",
    "Boots", "Bushes", "Cactuses", "Canines", "Casks", "Closets", "ClothingAccessories", "ClubWeapons",
    "Coffins", "Constructions", "Containers", "ContestPrizes", "CreatureProducts", "Decoration", "Demons",
    "DistanceWeapons", "DocumentsAndPapers", "DollsAndBears", "Doors", "Dragons", "Dreamhaunters", "Dropdowns",
    "EnchantedItems", "EventCreatures", "ExerciseWeapons", "FansiteItems", "Ferns", "Fields", "Flags",
    "FloorDecorations", "FloraAndMinerals", "Flowers", "FluidContainers", "Food", "Furniture", "GameTokens",
    "Ghosts", "Glires", "Grass", "HealingRunes", "Helmets", "HiveBorn", "Illumination", "Keys", "KitchenTools",
    "Ladders", "Legs", "LightSources", "Liquids", "MachinesObjects", "Machines", "MagicalItems", "Metals",
    "Mollusks", "Mushrooms", "MusicalInstruments", "NaturalProducts", "NaturalTiles", "OtherItems", "Outlaws",
    "PaintingEquipment", "PartyItems", "Pillars", "PlantsAndHerbs", "Plants", "Portals", "QuestItems",
    "QuestObjects", "Quivers", "Refuse", "Remains", "Rings", "Rocks", "Rods", "Rubbish", "Shields",
    "ShrinesAndAltars", "Signs", "Skeletons", "Spellbooks", "Stairs", "Statues", "SupportRunes", "SwordWeapons",
    "Tables", "TamingItems", "Teleporters", "ToolsObjects", "Tools", "TortureInstruments", "TournamentRewards",
    "TrainingWeapons", "Transportation", "Traps", "Trees", "Trophies", "UndeadHumanoids", "Ungulates",
    "Utilities", "Valuables", "WallHangings", "Walls", "Wands", "Windows",
];

pub const ALL: u8 = 0;

/// Category of a name as the database has it.
pub fn from_name(name: &str) -> Option<u8> {
    NAMES.iter().position(|known| *known == name).map(|index| index as u8)
}

/// Category of a `primarytype` of `items.xml`, such as "amulets and necklaces".
pub fn from_primary_type(text: &str) -> Option<u8> {
    let mut name = String::with_capacity(text.len());
    let mut capital = true;
    for ch in text.chars() {
        if ch == '_' || ch == '-' || ch.is_ascii_whitespace() {
            capital = true;
        } else {
            name.push(if capital { ch.to_ascii_uppercase() } else { ch });
            capital = false;
        }
    }
    from_name(&name)
}

/// What the client asked for; anything unknown shows the whole inbox.
pub fn requested(value: u8) -> u8 {
    if usize::from(value) < NAMES.len() { value } else { ALL }
}

pub fn name(category: u8) -> &'static str {
    NAMES.get(usize::from(category)).copied().unwrap_or(NAMES[0])
}

/// "AmuletsAndNecklaces" as "Amulets And Necklaces".
pub fn title(category: u8) -> String {
    let mut title = String::new();
    for ch in name(category).chars() {
        if ch.is_ascii_uppercase() && !title.is_empty() {
            title.push(' ');
        }
        title.push(ch);
    }
    title
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_types_name_categories() {
        assert_eq!(from_primary_type("amulets and necklaces"), Some(2));
        assert_eq!(from_primary_type("exercise weapons").map(title).as_deref(), Some("Exercise Weapons"));
        assert_eq!(from_primary_type("soulcores"), None);
        assert_eq!(title(2), "Amulets And Necklaces");
    }

    #[test]
    fn an_unknown_category_is_all() {
        assert_eq!((requested(120), requested(121), requested(255)), (120, ALL, ALL));
        assert_eq!((name(120), name(ALL)), ("Windows", "All"));
    }
}
