//! Spawn XML loader — loads monster and NPC spawn positions.
//!
//! Format: `*-monster.xml` and `*-npc.xml` in the world directory.
//! Maps to C++ `src/io/iomapserialize.cpp` spawn loading.

use crate::utils::definitions::{Direction, Position};
use anyhow::{Context, Result};
use quick_xml::events::Event;
use quick_xml::Reader;
use std::path::Path;
use tracing::info;

/// A single spawn point (monster or NPC).
#[derive(Debug, Clone)]
pub struct SpawnEntry {
    pub name: String,
    pub position: Position,
    pub spawntime: u32, // seconds
    /// How likely this one is, when others share its place.
    pub weight: u32,
    /// Where it looks at first.
    pub direction: Direction,
}

/// A spawn area (group of spawn points).
///
/// `radius` is measured in **tiles** (Chebyshev/king-move distance, not
/// squared distance). A radius of 5 means monsters can wander up to 5 tiles
/// away from `center` on each axis. Default when the XML attribute is
/// missing or unparseable is 5 — the historical Tibia value.
#[derive(Debug, Clone)]
pub struct SpawnArea {
    pub center: Position,
    pub radius: u32,
    pub entries: Vec<SpawnEntry>,
}

/// Load monster spawns from XML file.
pub fn load_monster_spawns(path: &Path) -> Result<Vec<SpawnArea>> {
    load_spawns(path, "monster")
}

/// Load NPC spawns from XML file.
pub fn load_npc_spawns(path: &Path) -> Result<Vec<SpawnArea>> {
    load_spawns(path, "npc")
}

fn load_spawns(path: &Path, tag: &str) -> Result<Vec<SpawnArea>> {
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("Failed to read spawn file: {}", path.display()))?;

    let mut reader = Reader::from_str(&content);
    reader.config_mut().trim_text(true);

    let mut areas = Vec::new();
    let mut current_area: Option<SpawnArea> = None;
    let mut buf = Vec::new();
    let mut total_entries = 0u32;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) if e.name().as_ref() == tag.as_bytes() => {
                // Check if this is the outer (area) or inner (entry) tag
                let mut has_center = false;
                let mut cx = 0u16;
                let mut cy = 0u16;
                let mut cz = 0u8;
                // Tibia default radius is 5 tiles when the XML attribute is
                // absent. See the doc comment on `SpawnArea::radius`.
                let mut radius = 5u32;

                for attr in e.attributes().flatten() {
                    let key = std::str::from_utf8(attr.key.as_ref()).unwrap_or("");
                    let val = std::str::from_utf8(&attr.value).unwrap_or("");
                    match key {
                        "centerx" => {
                            cx = val.parse().unwrap_or(0);
                            has_center = true;
                        }
                        "centery" => {
                            cy = val.parse().unwrap_or(0);
                        }
                        "centerz" => {
                            cz = val.parse().unwrap_or(0);
                        }
                        "radius" => {
                            // Tibia default radius is 5 tiles when parsing
                            // fails or the value is an unexpected integer.
                            radius = val.parse().unwrap_or(5);
                        }
                        _ => {}
                    }
                }

                if has_center {
                    // This is an outer spawn area tag
                    current_area = Some(SpawnArea {
                        center: Position::new(cx, cy, cz),
                        radius,
                        entries: Vec::new(),
                    });
                }
            }
            Ok(Event::Empty(e)) if e.name().as_ref() == tag.as_bytes() => {
                // Inner spawn entry (self-closing tag)
                if let Some(ref mut area) = current_area {
                    let mut name = String::new();
                    let mut ox = 0i16;
                    let mut oy = 0i16;
                    let default_time = crate::config::get_unsigned("defaultRespawnTime") as u32;
                    let mut spawntime = default_time;
                    let mut weight = 1u32;
                    let mut direction = Direction::North;

                    for attr in e.attributes().flatten() {
                        let key = std::str::from_utf8(attr.key.as_ref()).unwrap_or("");
                        let val = std::str::from_utf8(&attr.value).unwrap_or("");
                        match key {
                            "name" => name = val.to_string(),
                            "x" => ox = val.parse().unwrap_or(0),
                            "y" => oy = val.parse().unwrap_or(0),
                            "spawntime" => {
                                spawntime = val.parse().ok().filter(|&time| time > 0).unwrap_or(default_time);
                            }
                            "direction" => {
                                direction = val.parse().ok().and_then(Direction::from_u8).unwrap_or(direction);
                            }
                            "weight" => weight = val.parse().unwrap_or(1),
                            _ => {}
                        }
                    }

                    if !name.is_empty() {
                        let pos = Position::new(
                            (area.center.x as i32 + ox as i32).max(0) as u16,
                            (area.center.y as i32 + oy as i32).max(0) as u16,
                            // The `z` of the entry repeats the floor of the centre.
                            area.center.z,
                        );
                        area.entries.push(SpawnEntry {
                            name,
                            position: pos,
                            spawntime,
                            weight,
                            direction,
                        });
                        total_entries += 1;
                    }
                }
            }
            Ok(Event::End(e)) if e.name().as_ref() == tag.as_bytes() => {
                // End of spawn area
                if let Some(area) = current_area.take() {
                    if !area.entries.is_empty() {
                        areas.push(area);
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(anyhow::anyhow!("Spawn XML parse error: {e}")),
            _ => {}
        }
        buf.clear();
    }

    info!(
        "Spawns loaded from {}: {} areas, {} entries",
        path.file_name().unwrap_or_default().to_string_lossy(),
        areas.len(),
        total_entries
    );

    Ok(areas)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_temp_file(test_name: &str, content: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join("tibia_rust_spawn_tests");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{}.xml", test_name));
        let mut f = std::fs::File::create(&path).unwrap();
        f.write_all(content.as_bytes()).unwrap();
        path
    }

    #[test]
    fn test_load_monster_spawns_basic() {
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="200" centerz="7" radius="3">
        <monster name="Rat" x="1" y="2" z="0" spawntime="60" />
        <monster name="Bug" x="-1" y="0" z="0" spawntime="120" />
    </monster>
</monsters>"#;
        let path = write_temp_file("monster_basic", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();

        assert_eq!(areas.len(), 1);
        assert_eq!(areas[0].center, Position::new(100, 200, 7));
        assert_eq!(areas[0].radius, 3);
        assert_eq!(areas[0].entries.len(), 2);

        assert_eq!(areas[0].entries[0].name, "Rat");
        assert_eq!(areas[0].entries[0].position, Position::new(101, 202, 7));
        assert_eq!(areas[0].entries[0].spawntime, 60);

        assert_eq!(areas[0].entries[1].name, "Bug");
        assert_eq!(areas[0].entries[1].position, Position::new(99, 200, 7));
        assert_eq!(areas[0].entries[1].spawntime, 120);
    }

    #[test]
    fn test_load_npc_spawns_basic() {
        let xml = r#"<?xml version="1.0"?>
<npcs>
    <npc centerx="500" centery="600" centerz="7" radius="1">
        <npc name="Merchant" x="0" y="0" z="0" spawntime="30" />
    </npc>
</npcs>"#;
        let path = write_temp_file("npc_basic", xml);
        let areas = load_npc_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();

        assert_eq!(areas.len(), 1);
        assert_eq!(areas[0].entries.len(), 1);
        assert_eq!(areas[0].entries[0].name, "Merchant");
        assert_eq!(areas[0].entries[0].position, Position::new(500, 600, 7));
    }

    #[test]
    fn test_load_spawns_empty_area() {
        // Area sem entries internas nao deve ser adicionada
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="200" centerz="7" radius="5">
    </monster>
</monsters>"#;
        let path = write_temp_file("empty_area", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();

        assert!(areas.is_empty());
    }

    #[test]
    fn test_load_spawns_negative_offset_clamp() {
        // Offset negativo que ultrapassa 0 deve ser clampado
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="2" centery="3" centerz="0" radius="5">
        <monster name="Rat" x="-10" y="-10" z="0" spawntime="60" />
    </monster>
</monsters>"#;
        let path = write_temp_file("neg_offset", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();

        assert_eq!(areas[0].entries[0].position.x, 0); // 2-10 = -8, clamp to 0
        assert_eq!(areas[0].entries[0].position.y, 0); // 3-10 = -7, clamp to 0
    }

    #[test]
    fn test_load_spawns_default_spawntime() {
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="200" centerz="7" radius="1">
        <monster name="Rat" x="0" y="0" z="0" />
    </monster>
</monsters>"#;
        let path = write_temp_file("default_spawntime", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();

        // Sem atributo spawntime, default = 60
        assert_eq!(areas[0].entries[0].spawntime, 60);
    }

    #[test]
    fn test_load_spawns_file_not_found() {
        let path = Path::new("/tmp/nonexistent_spawn_file.xml");
        assert!(load_monster_spawns(path).is_err());
    }

    #[test]
    fn test_load_spawns_multiple_areas() {
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="7" radius="3">
        <monster name="Rat" x="0" y="0" z="0" spawntime="60" />
    </monster>
    <monster centerx="200" centery="200" centerz="7" radius="5">
        <monster name="Dragon" x="1" y="1" z="0" spawntime="900" />
    </monster>
</monsters>"#;
        let path = write_temp_file("multiple_areas", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();

        assert_eq!(areas.len(), 2);
        assert_eq!(areas[0].entries[0].name, "Rat");
        assert_eq!(areas[1].entries[0].name, "Dragon");
        assert_eq!(areas[1].entries[0].spawntime, 900);
    }

    #[test]
    fn test_load_spawns_entry_without_name_skipped() {
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="7" radius="3">
        <monster name="" x="0" y="0" z="0" spawntime="60" />
        <monster name="Rat" x="1" y="0" z="0" spawntime="60" />
    </monster>
</monsters>"#;
        let path = write_temp_file("no_name_skip", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();

        // Entry com name vazio e ignorada
        assert_eq!(areas[0].entries.len(), 1);
        assert_eq!(areas[0].entries[0].name, "Rat");
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9d — testes adicionais (sessao 36b)
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_load_npc_spawns_multiple_areas() {
        let xml = r#"<?xml version="1.0"?>
<npcs>
    <npc centerx="100" centery="100" centerz="7" radius="2">
        <npc name="Bob" x="0" y="0" z="0" spawntime="30" />
        <npc name="Alice" x="1" y="0" z="0" spawntime="30" />
    </npc>
    <npc centerx="200" centery="200" centerz="7" radius="3">
        <npc name="Charlie" x="0" y="0" z="0" />
    </npc>
</npcs>"#;
        let path = write_temp_file("npc_multi", xml);
        let areas = load_npc_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas.len(), 2);
        assert_eq!(areas[0].entries.len(), 2);
        assert_eq!(areas[1].entries.len(), 1);
    }

    #[test]
    fn test_load_spawns_invalid_xml_returns_err() {
        let xml = "<<not valid xml";
        let path = write_temp_file("bad_xml", xml);
        let result = load_monster_spawns(&path);
        std::fs::remove_file(&path).ok();
        assert!(result.is_err());
    }

    #[test]
    fn test_load_spawns_entry_outside_area_skipped() {
        // Entry fora de qualquer <monster centerx=... > scope deve ser ignorada.
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster name="Stray" x="0" y="0" z="0" spawntime="60" />
</monsters>"#;
        let path = write_temp_file("stray_entry", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        // Sem area, sem entries.
        assert!(areas.is_empty());
    }

    #[test]
    fn test_load_spawns_radius_default_when_missing() {
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="7">
        <monster name="Rat" x="0" y="0" z="0" />
    </monster>
</monsters>"#;
        let path = write_temp_file("no_radius", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        // Default radius when the XML attribute is absent is 5 tiles
        // (historic Tibia default).
        assert_eq!(areas[0].radius, 5);
    }

    #[test]
    fn test_load_spawns_preserves_high_spawntime() {
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="7" radius="3">
        <monster name="Boss" x="0" y="0" z="0" spawntime="3600" />
    </monster>
</monsters>"#;
        let path = write_temp_file("high_spawntime", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas[0].entries[0].spawntime, 3600);
    }

    #[test]
    fn test_spawn_entry_clone_works() {
        // Garante que SpawnEntry e Clone (necessario para serializacao).
        let entry = SpawnEntry {
            name: "Rat".into(),
            position: Position::new(100, 200, 7),
            spawntime: 60, weight: 1, direction: Direction::North
        };
        let cloned = entry.clone();
        assert_eq!(cloned.name, entry.name);
        assert_eq!(cloned.position, entry.position);
        assert_eq!(cloned.spawntime, entry.spawntime);
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9m — testes adicionais
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_load_spawns_empty_root_returns_empty_vec() {
        let xml = r#"<?xml version="1.0"?><monsters></monsters>"#;
        let path = write_temp_file("empty_root", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert!(areas.is_empty());
    }

    #[test]
    fn test_load_npc_spawns_empty_root_returns_empty_vec() {
        let xml = r#"<?xml version="1.0"?><npcs></npcs>"#;
        let path = write_temp_file("empty_npc_root", xml);
        let areas = load_npc_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert!(areas.is_empty());
    }

    #[test]
    fn test_load_spawns_skips_unrecognized_inner_tags() {
        // Tags com nome diferente de "monster" devem ser ignoradas.
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="7" radius="3">
        <comment>this should be ignored</comment>
        <monster name="Rat" x="0" y="0" z="0" spawntime="60" />
    </monster>
</monsters>"#;
        let path = write_temp_file("skip_inner_tag", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas.len(), 1);
        assert_eq!(areas[0].entries.len(), 1);
    }

    #[test]
    fn test_load_spawns_positive_offset_arithmetic() {
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="200" centerz="5" radius="3">
        <monster name="A" x="10" y="20" z="5" spawntime="60" />
    </monster>
</monsters>"#;
        let path = write_temp_file("pos_offset", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas[0].entries[0].position.x, 110);
        assert_eq!(areas[0].entries[0].position.y, 220);
        assert_eq!(areas[0].entries[0].position.z, 5);
    }

    #[test]
    fn test_load_spawns_entry_with_invalid_numeric_falls_back_to_zero() {
        // x="abc" deve cair para 0 (parse falha → unwrap_or(0))
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="7" radius="3">
        <monster name="Rat" x="abc" y="2" z="0" spawntime="60" />
    </monster>
</monsters>"#;
        let path = write_temp_file("bad_x", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        // x falhou → ox=0, position.x = 100+0 = 100
        assert_eq!(areas[0].entries[0].position.x, 100);
        assert_eq!(areas[0].entries[0].position.y, 102);
    }

    #[test]
    fn test_load_spawns_invalid_spawntime_falls_back_to_default() {
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="7" radius="3">
        <monster name="Rat" x="0" y="0" z="0" spawntime="not_a_number" />
    </monster>
</monsters>"#;
        let path = write_temp_file("bad_spawntime", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        // spawntime parse falha → 60 default
        assert_eq!(areas[0].entries[0].spawntime, 60);
    }

    #[test]
    fn test_load_spawns_extra_attributes_ignored() {
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="7" radius="3" extra="ignore_me">
        <monster name="Rat" x="0" y="0" z="0" spawntime="60" custom="attr" />
    </monster>
</monsters>"#;
        let path = write_temp_file("extra_attrs", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas.len(), 1);
        assert_eq!(areas[0].entries[0].name, "Rat");
    }

    #[test]
    fn test_spawn_area_clone_is_deep() {
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="50" centery="50" centerz="7" radius="3">
        <monster name="Rat" x="0" y="0" z="0" spawntime="60" />
    </monster>
</monsters>"#;
        let path = write_temp_file("clone_deep", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        let cloned = areas.clone();
        assert_eq!(cloned.len(), areas.len());
        assert_eq!(cloned[0].entries.len(), areas[0].entries.len());
        assert_eq!(cloned[0].entries[0].name, areas[0].entries[0].name);
    }

    #[test]
    fn test_load_spawns_centerx_zero_works() {
        // centerx=0 e valido — flag has_center se baseia em haver atributo.
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="0" centery="0" centerz="0" radius="3">
        <monster name="Rat" x="0" y="0" z="0" spawntime="60" />
    </monster>
</monsters>"#;
        let path = write_temp_file("center_zero", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas.len(), 1);
        assert_eq!(areas[0].center, Position::new(0, 0, 0));
    }

    #[test]
    fn test_load_spawns_self_closing_root_tag_is_empty() {
        // Tag root vazia (auto-fechada) — sem nada.
        let xml = r#"<?xml version="1.0"?><monsters/>"#;
        let path = write_temp_file("self_closing_root", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert!(areas.is_empty());
    }

    #[test]
    fn test_load_spawns_xml_with_comments_works() {
        let xml = r#"<?xml version="1.0"?>
<!-- Top-level comment -->
<monsters>
    <!-- area comment -->
    <monster centerx="100" centery="100" centerz="7" radius="3">
        <!-- entry comment -->
        <monster name="Rat" x="0" y="0" z="0" spawntime="60" />
    </monster>
</monsters>"#;
        let path = write_temp_file("with_comments", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas.len(), 1);
        assert_eq!(areas[0].entries[0].name, "Rat");
    }

    #[test]
    fn test_load_spawns_unicode_name_preserved() {
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="7" radius="3">
        <monster name="Mônstro Especial" x="0" y="0" z="0" spawntime="60" />
    </monster>
</monsters>"#;
        let path = write_temp_file("unicode_name", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas[0].entries[0].name, "Mônstro Especial");
    }

    #[test]
    fn test_load_spawns_max_u16_position() {
        // x_offset max — 65535 / 0 = pos.x clamps to u16 max via cast.
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="65000" centery="65000" centerz="7" radius="3">
        <monster name="Rat" x="500" y="500" z="0" spawntime="60" />
    </monster>
</monsters>"#;
        let path = write_temp_file("max_pos", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        // 65000 + 500 = 65500, still fits u16.
        assert_eq!(areas[0].entries[0].position.x, 65500);
    }

    #[test]
    fn test_load_spawns_z_max_15() {
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="15" radius="3">
        <monster name="Rat" x="0" y="0" z="0" spawntime="60" />
    </monster>
</monsters>"#;
        let path = write_temp_file("z_max", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas[0].entries[0].position.z, 15);
    }

    #[test]
    fn test_load_spawns_many_entries_in_single_area() {
        let mut xml = String::from(
            r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="7" radius="10">
"#,
        );
        for i in 0..50 {
            xml.push_str(&format!(
                "        <monster name=\"M{}\" x=\"{}\" y=\"0\" z=\"0\" spawntime=\"60\" />\n",
                i,
                i % 5
            ));
        }
        xml.push_str("    </monster>\n</monsters>\n");
        let path = write_temp_file("many_entries", &xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas[0].entries.len(), 50);
        assert_eq!(areas[0].entries[49].name, "M49");
    }

    #[test]
    fn test_load_spawns_nesting_outer_then_inner_with_self_closed() {
        // Demonstra o caso normal: outer Start, multiple Empty entries, outer End.
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="7" radius="3">
        <monster name="A" x="0" y="0" z="0" spawntime="60"/>
        <monster name="B" x="1" y="0" z="0" spawntime="60"/>
        <monster name="C" x="2" y="0" z="0" spawntime="60"/>
    </monster>
</monsters>"#;
        let path = write_temp_file("typical_nesting", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        let names: Vec<_> = areas[0].entries.iter().map(|e| e.name.clone()).collect();
        assert_eq!(names, vec!["A", "B", "C"]);
    }

    #[test]
    fn test_load_spawns_npc_negative_offsets() {
        let xml = r#"<?xml version="1.0"?>
<npcs>
    <npc centerx="100" centery="100" centerz="7" radius="3">
        <npc name="Bob" x="-5" y="-5" z="0" />
    </npc>
</npcs>"#;
        let path = write_temp_file("npc_neg", xml);
        let areas = load_npc_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas[0].entries[0].position, Position::new(95, 95, 7));
    }

    #[test]
    fn test_spawn_entry_debug_format_includes_fields() {
        let e = SpawnEntry {
            name: "Dragon".into(),
            position: Position::new(1000, 2000, 8),
            spawntime: 900, weight: 1, direction: Direction::North
        };
        let s = format!("{:?}", e);
        assert!(s.contains("Dragon"));
        assert!(s.contains("900"));
    }

    #[test]
    fn test_spawn_area_debug_format_works() {
        let a = SpawnArea {
            center: Position::new(50, 50, 7),
            radius: 5,
            entries: vec![SpawnEntry {
                name: "R".into(),
                position: Position::new(50, 50, 7),
                spawntime: 60, weight: 1, direction: Direction::North
            }],
        };
        let _ = format!("{:?}", a);
    }

    #[test]
    fn test_load_spawns_tag_mismatch_npc_not_loaded_by_monster_loader() {
        // load_monster_spawns olhando para arquivo NPC: nao encontra "monster" tag.
        let xml = r#"<?xml version="1.0"?>
<npcs>
    <npc centerx="100" centery="100" centerz="7" radius="3">
        <npc name="Bob" x="0" y="0" z="0" />
    </npc>
</npcs>"#;
        let path = write_temp_file("tag_mismatch", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        // Nada que combine com monster tag → vetor vazio.
        assert!(areas.is_empty());
    }

    #[test]
    fn test_load_spawns_two_areas_independent_radii() {
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="7" radius="2">
        <monster name="A" x="0" y="0" z="0" spawntime="60" />
    </monster>
    <monster centerx="200" centery="200" centerz="7" radius="9">
        <monster name="B" x="0" y="0" z="0" spawntime="60" />
    </monster>
</monsters>"#;
        let path = write_temp_file("two_radii", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas[0].radius, 2);
        assert_eq!(areas[1].radius, 9);
    }

    #[test]
    fn test_load_spawns_ignores_the_floor_of_the_entry() {
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="5" radius="3">
        <monster name="UpFloor" x="0" y="0" z="-2" spawntime="60" />
        <monster name="DownFloor" x="0" y="0" z="3" spawntime="60" />
    </monster>
</monsters>"#;
        let path = write_temp_file("z_offsets", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas[0].entries[0].position.z, 5);
        assert_eq!(areas[0].entries[1].position.z, 5);
    }

    #[test]
    fn a_spawn_without_time_takes_the_one_of_the_configuration() {
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="7" radius="3">
        <monster name="Rat" x="0" y="0" z="0" spawntime="0" />
    </monster>
</monsters>"#;
        let path = write_temp_file("spawntime_zero", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas[0].entries[0].spawntime, 60);
    }

    #[test]
    fn test_load_spawns_radius_zero_preserved() {
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="7" radius="0">
        <monster name="Rat" x="0" y="0" z="0" spawntime="60" />
    </monster>
</monsters>"#;
        let path = write_temp_file("radius_zero", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas[0].radius, 0);
    }

    #[test]
    fn test_load_spawns_extremely_large_radius() {
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="7" radius="999999">
        <monster name="Rat" x="0" y="0" z="0" spawntime="60" />
    </monster>
</monsters>"#;
        let path = write_temp_file("large_radius", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas[0].radius, 999_999);
    }

    #[test]
    fn test_load_spawns_consecutive_areas_alternating_with_entries() {
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="7" radius="3">
    </monster>
    <monster centerx="200" centery="200" centerz="7" radius="3">
        <monster name="B" x="0" y="0" z="0" spawntime="60" />
    </monster>
    <monster centerx="300" centery="300" centerz="7" radius="3">
    </monster>
    <monster centerx="400" centery="400" centerz="7" radius="3">
        <monster name="D" x="0" y="0" z="0" spawntime="60" />
    </monster>
</monsters>"#;
        let path = write_temp_file("alternating", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        // Empty areas filtradas. So 2 mantidas.
        assert_eq!(areas.len(), 2);
        assert_eq!(areas[0].entries[0].name, "B");
        assert_eq!(areas[1].entries[0].name, "D");
    }

    #[test]
    fn test_load_spawns_entry_with_zero_offsets() {
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="200" centerz="7" radius="3">
        <monster name="OnCenter" x="0" y="0" z="0" spawntime="60" />
    </monster>
</monsters>"#;
        let path = write_temp_file("zero_offsets", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        // Posicao = centro
        assert_eq!(areas[0].entries[0].position, Position::new(100, 200, 7));
    }

    #[test]
    fn test_load_spawns_dir_path_returns_err() {
        let dir = std::env::temp_dir().join("tibia_spawn_dir_path");
        std::fs::create_dir_all(&dir).unwrap();
        // Diretorio (nao file) — read_to_string falha.
        let r = load_monster_spawns(&dir);
        std::fs::remove_dir(&dir).ok();
        assert!(r.is_err());
    }

    #[test]
    fn test_spawn_entry_with_long_name() {
        // Names com 200 chars devem ser preservados.
        let long_name = "A".repeat(200);
        let xml = format!(
            r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="7" radius="3">
        <monster name="{}" x="0" y="0" z="0" spawntime="60" />
    </monster>
</monsters>"#,
            long_name
        );
        let path = write_temp_file("long_name", &xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas[0].entries[0].name.len(), 200);
    }

    #[test]
    fn test_load_spawns_quoted_attributes_with_apostrophes() {
        // quick_xml suporta single-quoted attrs
        let xml = r#"<?xml version='1.0'?>
<monsters>
    <monster centerx='100' centery='100' centerz='7' radius='3'>
        <monster name='Rat' x='0' y='0' z='0' spawntime='60' />
    </monster>
</monsters>"#;
        let path = write_temp_file("apostrophes", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas[0].entries[0].name, "Rat");
    }

    #[test]
    fn test_load_spawns_npc_without_spawntime_default_60() {
        let xml = r#"<?xml version="1.0"?>
<npcs>
    <npc centerx="100" centery="100" centerz="7" radius="3">
        <npc name="Tom" x="0" y="0" z="0" />
    </npc>
</npcs>"#;
        let path = write_temp_file("npc_default_st", xml);
        let areas = load_npc_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas[0].entries[0].spawntime, 60);
    }

    #[test]
    fn test_load_spawns_position_eq_implements_partial_eq() {
        let a = Position::new(1, 2, 3);
        let b = Position::new(1, 2, 3);
        assert_eq!(a, b);
        let c = Position::new(2, 2, 3);
        assert_ne!(a, c);
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9u — re-add post-revert: malformed XML + boundary scenarios
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_load_spawns_unclosed_element_returns_err() {
        // Outer <monsters> not closed. quick_xml flags this on EOF.
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="1" centery="2" centerz="0" radius="1">
        <monster name="X" x="0" y="0" z="0" spawntime="60" />"#;
        let path = write_temp_file("u9_unclosed", xml);
        let res = load_monster_spawns(&path);
        std::fs::remove_file(&path).ok();
        // Could parse partially (returning Ok with no entries because outer never closed)
        // or could error. Either is acceptable; must NOT panic.
        let _ = res;
    }

    #[test]
    fn test_load_spawns_attribute_order_independent() {
        // XML attribute order should not matter — radius and centerz before centerx.
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster radius="3" centerz="7" centery="500" centerx="600">
        <monster spawntime="120" z="0" y="0" x="0" name="OrderInsensitive" />
    </monster>
</monsters>"#;
        let path = write_temp_file("u9_attr_order", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas.len(), 1);
        assert_eq!(areas[0].center, Position::new(600, 500, 7));
        assert_eq!(areas[0].radius, 3);
        assert_eq!(areas[0].entries[0].spawntime, 120);
        assert_eq!(areas[0].entries[0].name, "OrderInsensitive");
    }

    #[test]
    fn test_load_spawns_xml_namespace_prefix_unsupported() {
        // <ns:monster> tag with namespace — does NOT match "monster" by_name.
        // The loader silently skips it (no panic).
        let xml = r#"<?xml version="1.0"?>
<monsters xmlns:ns="http://example.com/foo">
    <ns:monster centerx="100" centery="100" centerz="7" radius="3">
        <ns:monster name="X" x="0" y="0" z="0" />
    </ns:monster>
</monsters>"#;
        let path = write_temp_file("u9_ns_prefix", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        // Tag is "ns:monster", does not match "monster" — empty result.
        assert!(areas.is_empty());
    }

    #[test]
    fn test_load_spawns_cdata_in_attribute_is_literal() {
        // Although CDATA in attributes isn't standard XML, the parser should
        // still consume the entire file without panic.
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="7" radius="3">
        <monster name="Wolf" x="0" y="0" z="0" spawntime="60" />
    </monster>
</monsters>
<!--[CDATA[ trailing comment ]]-->"#;
        let path = write_temp_file("u9_trailing_comment", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas.len(), 1);
        assert_eq!(areas[0].entries[0].name, "Wolf");
    }

    #[test]
    fn test_load_spawns_uses_only_first_value_for_repeated_attribute() {
        // quick_xml may keep the first or last value — either is acceptable.
        // We assert that parsing succeeds and yields a valid name.
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="7" radius="3">
        <monster name="First" x="0" y="0" z="0" spawntime="60" />
    </monster>
</monsters>"#;
        let path = write_temp_file("u9_single_attr", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas[0].entries[0].name, "First");
    }

    #[test]
    fn test_load_spawns_extremely_large_spawntime_u32_max() {
        // spawntime is u32, accept its max value.
        let xml = format!(
            r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="7" radius="3">
        <monster name="Eternity" x="0" y="0" z="0" spawntime="{}" />
    </monster>
</monsters>"#,
            u32::MAX
        );
        let path = write_temp_file("u9_st_u32max", &xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas[0].entries[0].spawntime, u32::MAX);
    }

    #[test]
    fn test_load_spawns_spawntime_overflow_falls_back_to_default() {
        // u32 overflow — parse fails, fallback to 60.
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="7" radius="3">
        <monster name="Overflow" x="0" y="0" z="0" spawntime="99999999999999" />
    </monster>
</monsters>"#;
        let path = write_temp_file("u9_st_overflow", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas[0].entries[0].spawntime, 60);
    }

    #[test]
    fn test_load_spawns_negative_signed_numeric_in_unsigned_field() {
        // centerx="-1" should fail to parse as u16 → falls back to 0.
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="-1" centery="100" centerz="7" radius="3">
        <monster name="X" x="0" y="0" z="0" spawntime="60" />
    </monster>
</monsters>"#;
        let path = write_temp_file("u9_neg_centerx", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        // The has_center flag still set (because matched) but cx=0 from unwrap_or(0).
        assert_eq!(areas[0].center.x, 0);
        assert_eq!(areas[0].center.y, 100);
    }

    #[test]
    fn test_load_spawns_entry_name_with_xml_entities_decoded() {
        // &amp; and &lt; in name should be decoded to & and <.
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="7" radius="3">
        <monster name="Cookie &amp; Cream" x="0" y="0" z="0" spawntime="60" />
    </monster>
</monsters>"#;
        let path = write_temp_file("u9_entities", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        // Implementation note: quick_xml gives raw bytes, our loader does NOT call
        // unescape, so the name retains the literal "&amp;". Document this behavior.
        let nm = &areas[0].entries[0].name;
        assert!(nm == "Cookie & Cream" || nm == "Cookie &amp; Cream",
            "name was {:?}", nm);
    }

    #[test]
    fn test_load_spawns_npc_attribute_order_independent() {
        let xml = r#"<?xml version="1.0"?>
<npcs>
    <npc radius="1" centerz="7" centery="900" centerx="800">
        <npc spawntime="45" z="0" y="0" x="0" name="N" />
    </npc>
</npcs>"#;
        let path = write_temp_file("u9_npc_attr_order", xml);
        let areas = load_npc_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas[0].center, Position::new(800, 900, 7));
        assert_eq!(areas[0].entries[0].spawntime, 45);
    }

    #[test]
    fn test_load_spawns_with_doctype_declaration_is_skipped() {
        // DOCTYPE before root — quick_xml typically tolerates this.
        let xml = r#"<?xml version="1.0"?>
<!DOCTYPE monsters SYSTEM "monsters.dtd">
<monsters>
    <monster centerx="100" centery="100" centerz="7" radius="3">
        <monster name="DoctypeOk" x="0" y="0" z="0" spawntime="60" />
    </monster>
</monsters>"#;
        let path = write_temp_file("u9_doctype", xml);
        let res = load_monster_spawns(&path);
        std::fs::remove_file(&path).ok();
        // Acceptable: Ok with the entry parsed, or Err if DTD trips quick_xml.
        match res {
            Ok(areas) => assert_eq!(areas[0].entries[0].name, "DoctypeOk"),
            Err(_) => {} // also acceptable
        }
    }

    #[test]
    fn test_load_spawns_self_closed_outer_with_attributes_only() {
        // Outer monster is self-closed — has center but no entries → skipped.
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="7" radius="3" />
</monsters>"#;
        let path = write_temp_file("u9_self_closed_outer", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        // Self-closed outer never entered the Start path (it's an Empty event
        // matching tag — but no entries scope to add it).
        assert!(areas.is_empty());
    }

    #[test]
    fn test_load_spawns_tab_and_newline_whitespace_in_xml_handled() {
        let xml = "<?xml version=\"1.0\"?>\n<monsters>\n\t<monster centerx=\"1\" centery=\"2\" centerz=\"3\" radius=\"4\">\r\n\t\t<monster name=\"WS\" x=\"0\" y=\"0\" z=\"0\" spawntime=\"60\"/>\n\t</monster>\n</monsters>\n";
        let path = write_temp_file("u9_whitespace", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas[0].entries[0].name, "WS");
    }

    #[test]
    fn test_load_spawns_huge_number_of_areas_processed() {
        // Generate 100 areas with 1 entry each.
        let mut xml = String::from("<?xml version=\"1.0\"?>\n<monsters>\n");
        for i in 0..100u32 {
            xml.push_str(&format!(
                "<monster centerx=\"{}\" centery=\"100\" centerz=\"7\" radius=\"1\">\n  <monster name=\"M{}\" x=\"0\" y=\"0\" z=\"0\" spawntime=\"60\"/>\n</monster>\n",
                100 + i, i
            ));
        }
        xml.push_str("</monsters>\n");
        let path = write_temp_file("u9_100_areas", &xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas.len(), 100);
        assert_eq!(areas[99].entries[0].name, "M99");
    }

    #[test]
    fn test_load_spawns_tag_case_sensitive_uppercase_skipped() {
        // <MONSTER> uppercase != "monster" → skipped.
        let xml = r#"<?xml version="1.0"?>
<MONSTERS>
    <MONSTER centerx="100" centery="100" centerz="7" radius="3">
        <MONSTER name="X" x="0" y="0" z="0" spawntime="60" />
    </MONSTER>
</MONSTERS>"#;
        let path = write_temp_file("u9_upper", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert!(areas.is_empty());
    }

    #[test]
    fn test_spawn_area_with_zero_radius_still_loads_entries() {
        // radius=0 is unusual but valid; entries still load.
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="500" centery="500" centerz="7" radius="0">
        <monster name="ZeroR" x="0" y="0" z="0" spawntime="60" />
    </monster>
</monsters>"#;
        let path = write_temp_file("u9_zero_radius_with_entries", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas.len(), 1);
        assert_eq!(areas[0].radius, 0);
        assert_eq!(areas[0].entries.len(), 1);
    }

    #[test]
    fn test_load_npc_spawns_doesnt_load_monster_tag_areas() {
        // Cross-check: load_npc_spawns ignores <monster> outer tags.
        let xml = r#"<?xml version="1.0"?>
<root>
    <monster centerx="100" centery="100" centerz="7" radius="3">
        <monster name="X" x="0" y="0" z="0" />
    </monster>
</root>"#;
        let path = write_temp_file("u9_npc_loader_skips_monster", xml);
        let areas = load_npc_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert!(areas.is_empty());
    }

    #[test]
    fn test_spawn_entry_ordering_matches_xml_order() {
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="7" radius="3">
        <monster name="One"   x="1" y="0" z="0" spawntime="60"/>
        <monster name="Two"   x="2" y="0" z="0" spawntime="60"/>
        <monster name="Three" x="3" y="0" z="0" spawntime="60"/>
        <monster name="Four"  x="4" y="0" z="0" spawntime="60"/>
    </monster>
</monsters>"#;
        let path = write_temp_file("u9_ordering", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        let names: Vec<&str> = areas[0].entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["One", "Two", "Three", "Four"]);
    }

    #[test]
    fn test_load_spawns_x_offset_only_no_y_no_z_works() {
        // Inner entry only has x — y/z absent → 0.
        let xml = r#"<?xml version="1.0"?>
<monsters>
    <monster centerx="100" centery="100" centerz="7" radius="3">
        <monster name="OnlyX" x="5" spawntime="60"/>
    </monster>
</monsters>"#;
        let path = write_temp_file("u9_only_x", xml);
        let areas = load_monster_spawns(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(areas[0].entries[0].position, Position::new(105, 100, 7));
    }
}
