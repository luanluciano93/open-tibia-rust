//! Lua bindings for Imbuement class.

use mlua::prelude::*;

#[derive(Debug, Clone)]
pub struct LuaImbuement {
    pub id: u32,
    pub name: String,
    pub base_name: String,
    pub category: String,
    pub premium: bool,
    pub duration: u32,
    pub protection: bool,
    pub percent: i32,
    pub element_damage: i32,
    pub combat_type: u8,
}

impl Default for LuaImbuement {
    fn default() -> Self {
        Self {
            id: 0,
            name: String::new(),
            base_name: String::new(),
            category: String::new(),
            premium: false,
            duration: 0,
            protection: false,
            percent: 0,
            element_damage: 0,
            combat_type: 0,
        }
    }
}

impl mlua::UserData for LuaImbuement {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("getId", |_, im, ()| Ok(im.id));
        methods.add_method("getName", |_, im, ()| Ok(im.name.clone()));
        methods.add_method("getBaseName", |_, im, ()| Ok(im.base_name.clone()));
        methods.add_method("getCategory", |_, im, ()| Ok(im.category.clone()));
        methods.add_method("isPremium", |_, im, ()| Ok(im.premium));
        methods.add_method("getDuration", |_, im, ()| Ok(im.duration));
        methods.add_method("isProtection", |_, im, ()| Ok(im.protection));
        methods.add_method("getPercent", |_, im, ()| Ok(im.percent));
        methods.add_method("getElementDamage", |_, im, ()| Ok(im.element_damage));
        methods.add_method("getCombatType", |_, im, ()| Ok(im.combat_type));
    }
}

pub fn register_imbuement(lua: &Lua) -> LuaResult<()> {
    let im_new = lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
        let id: u32 = match args.first() {
            Some(LuaValue::Integer(n)) => *n as u32,
            Some(LuaValue::Number(n)) => *n as u32,
            _ => 0,
        };
        // Look up the imbuement in the global registry (loaded from XML at
        // startup). When the imbuement exists we populate the LuaImbuement
        // with real data; otherwise we keep returning a userdata so legacy
        // scripts that just use Imbuement(id):getId() in tests still work.
        // When the registry is missing entirely (unit tests with no datapack
        // loaded), fall back to the default behavior of an id-only entry.
        if let Some(reg) = crate::game::imbuement_system::IMBUEMENTS.get() {
            if let Some(real) = reg.get(id) {
                let im = imbuement_from_definition(real);
                return Ok(LuaValue::UserData(lua.create_userdata(im)?));
            }
            // Registry exists but the id is unknown — return nil so scripts
            // can detect "this imbuement is not configured" without crashing.
            return Ok(LuaNil);
        }
        Ok(LuaValue::UserData(lua.create_userdata(LuaImbuement {
            id,
            ..Default::default()
        })?))
    })?;
    lua.globals().set("Imbuement", im_new)?;
    Ok(())
}

/// Convert a `game::imbuement_system::Imbuement` into the Lua-facing struct.
/// Mirrors the C++ Imbuement properties exposed via `ImbuementFunctions`.
fn imbuement_from_definition(def: &crate::game::imbuement_system::Imbuement) -> LuaImbuement {
    use crate::game::imbuement_system::{ImbuementCategory, ImbuementEffect};

    let category = match def.category {
        ImbuementCategory::ElementalDamage => "ElementalDamage",
        ImbuementCategory::ElementalProtection => "ElementalProtection",
        ImbuementCategory::LifeLeech => "LifeLeech",
        ImbuementCategory::ManaLeech => "ManaLeech",
        ImbuementCategory::CriticalHit => "CriticalHit",
        ImbuementCategory::Skill => "Skill",
        ImbuementCategory::Speed => "Speed",
        ImbuementCategory::Capacity => "Capacity",
        ImbuementCategory::MagicLevel => "MagicLevel",
        ImbuementCategory::ParalyzeDeflection => "ParalyzeDeflection",
    }
    .to_string();

    let (combat_type, percent, element_damage, protection) = match &def.effect {
        ImbuementEffect::ElementalDamage {
            combat_type,
            amount,
        } => (*combat_type as u8, 0, *amount, false),
        ImbuementEffect::ElementalProtection {
            combat_type,
            percent,
        } => (*combat_type as u8, *percent, 0, true),
        ImbuementEffect::LifeLeech { chance: _, amount } => (0, *amount, 0, false),
        ImbuementEffect::ManaLeech { chance: _, amount } => (0, *amount, 0, false),
        ImbuementEffect::CriticalHit { chance: _, damage } => (0, *damage, 0, false),
        ImbuementEffect::SkillBonus { skill_idx, amount } => (*skill_idx, *amount, 0, false),
        ImbuementEffect::Speed { amount } => (0, *amount, 0, false),
        ImbuementEffect::Capacity { amount } => (0, *amount, 0, false),
        ImbuementEffect::MagicLevel { amount } => (0, *amount, 0, false),
        ImbuementEffect::ParalyzeDeflection { chance } => (0, *chance, 0, false),
    };

    LuaImbuement {
        id: def.id,
        name: def.name.clone(),
        base_name: def.name.clone(), // Imbuement struct doesn't separate base from full name
        category,
        premium: false,
        duration: def.tier.duration_secs(),
        protection,
        percent,
        element_damage,
        combat_type,
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// Tests — Imbuement constructor + LuaImbuement UserData (mlua VM isolada)
// ════════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;
    use mlua::Lua;

    /// Cria uma VM Lua isolada com `register_imbuement` aplicado.
    fn fresh_lua() -> Lua {
        let lua = Lua::new();
        register_imbuement(&lua).expect("register_imbuement");
        lua
    }

    // ── Default impl ────────────────────────────────────────────────────────

    #[test]
    fn default_id_is_zero() {
        let im = LuaImbuement::default();
        assert_eq!(im.id, 0);
    }

    #[test]
    fn default_name_is_empty() {
        let im = LuaImbuement::default();
        assert_eq!(im.name, "");
    }

    #[test]
    fn default_base_name_is_empty() {
        let im = LuaImbuement::default();
        assert_eq!(im.base_name, "");
    }

    #[test]
    fn default_category_is_empty() {
        let im = LuaImbuement::default();
        assert_eq!(im.category, "");
    }

    #[test]
    fn default_premium_is_false() {
        let im = LuaImbuement::default();
        assert!(!im.premium);
    }

    #[test]
    fn default_duration_is_zero() {
        let im = LuaImbuement::default();
        assert_eq!(im.duration, 0);
    }

    #[test]
    fn default_protection_is_false() {
        let im = LuaImbuement::default();
        assert!(!im.protection);
    }

    #[test]
    fn default_percent_is_zero() {
        let im = LuaImbuement::default();
        assert_eq!(im.percent, 0);
    }

    #[test]
    fn default_element_damage_is_zero() {
        let im = LuaImbuement::default();
        assert_eq!(im.element_damage, 0);
    }

    #[test]
    fn default_combat_type_is_zero() {
        let im = LuaImbuement::default();
        assert_eq!(im.combat_type, 0);
    }

    #[test]
    fn default_clone_yields_equal_struct() {
        let a = LuaImbuement::default();
        let b = a.clone();
        assert_eq!(a.id, b.id);
        assert_eq!(a.name, b.name);
        assert_eq!(a.duration, b.duration);
    }

    // ── Imbuement global registration ───────────────────────────────────────

    #[test]
    fn imbuement_global_is_function() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("return type(Imbuement) == 'function'")
            .eval()
            .unwrap();
        assert!(v);
    }

    // ── Imbuement(id) constructor ───────────────────────────────────────────

    #[test]
    fn constructor_with_integer_id_returns_userdata() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("local im = Imbuement(42); return type(im) == 'userdata'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn constructor_with_integer_id_sets_id() {
        let lua = fresh_lua();
        let v: u32 = lua
            .load("return Imbuement(42):getId()")
            .eval()
            .unwrap();
        assert_eq!(v, 42);
    }

    #[test]
    fn constructor_with_zero_id_returns_id_zero() {
        let lua = fresh_lua();
        let v: u32 = lua
            .load("return Imbuement(0):getId()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn constructor_with_number_coerces_to_u32() {
        let lua = fresh_lua();
        let v: u32 = lua
            .load("return Imbuement(7.0):getId()")
            .eval()
            .unwrap();
        assert_eq!(v, 7);
    }

    #[test]
    fn constructor_with_no_args_returns_id_zero() {
        let lua = fresh_lua();
        let v: u32 = lua.load("return Imbuement():getId()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn constructor_with_nil_returns_id_zero() {
        let lua = fresh_lua();
        let v: u32 = lua
            .load("return Imbuement(nil):getId()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn constructor_with_string_returns_id_zero() {
        let lua = fresh_lua();
        let v: u32 = lua
            .load("return Imbuement('foo'):getId()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn constructor_with_boolean_returns_id_zero() {
        let lua = fresh_lua();
        let v: u32 = lua
            .load("return Imbuement(true):getId()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn constructor_with_table_returns_id_zero() {
        let lua = fresh_lua();
        let v: u32 = lua
            .load("return Imbuement({}):getId()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn constructor_with_negative_integer_wraps_to_u32() {
        let lua = fresh_lua();
        // -1 as i64 -> as u32 wraps to 0xFFFFFFFF
        let v: u32 = lua
            .load("return Imbuement(-1):getId()")
            .eval()
            .unwrap();
        assert_eq!(v, 0xFFFFFFFF);
    }

    #[test]
    fn constructor_with_large_integer_truncates_to_u32() {
        let lua = fresh_lua();
        // 0x1_0000_0000 + 5 -> truncates to 5
        let v: u32 = lua
            .load("return Imbuement(4294967301):getId()")
            .eval()
            .unwrap();
        assert_eq!(v, 5);
    }

    #[test]
    fn constructor_with_max_u32_id() {
        let lua = fresh_lua();
        let v: u32 = lua
            .load("return Imbuement(4294967295):getId()")
            .eval()
            .unwrap();
        assert_eq!(v, 0xFFFFFFFF);
    }

    #[test]
    fn constructor_with_extra_args_ignored() {
        let lua = fresh_lua();
        // Variadic — only the first arg is used.
        let v: u32 = lua
            .load("return Imbuement(11, 'extra', 22, false):getId()")
            .eval()
            .unwrap();
        assert_eq!(v, 11);
    }

    // ── UserData getters (defaults) ─────────────────────────────────────────

    #[test]
    fn ud_get_name_default_empty() {
        let lua = fresh_lua();
        let v: String = lua
            .load("return Imbuement(1):getName()")
            .eval()
            .unwrap();
        assert_eq!(v, "");
    }

    #[test]
    fn ud_get_base_name_default_empty() {
        let lua = fresh_lua();
        let v: String = lua
            .load("return Imbuement(1):getBaseName()")
            .eval()
            .unwrap();
        assert_eq!(v, "");
    }

    #[test]
    fn ud_get_category_default_empty() {
        let lua = fresh_lua();
        let v: String = lua
            .load("return Imbuement(1):getCategory()")
            .eval()
            .unwrap();
        assert_eq!(v, "");
    }

    #[test]
    fn ud_is_premium_default_false() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("return Imbuement(1):isPremium()")
            .eval()
            .unwrap();
        assert!(!v);
    }

    #[test]
    fn ud_get_duration_default_zero() {
        let lua = fresh_lua();
        let v: u32 = lua
            .load("return Imbuement(1):getDuration()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn ud_is_protection_default_false() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("return Imbuement(1):isProtection()")
            .eval()
            .unwrap();
        assert!(!v);
    }

    #[test]
    fn ud_get_percent_default_zero() {
        let lua = fresh_lua();
        let v: i32 = lua
            .load("return Imbuement(1):getPercent()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn ud_get_element_damage_default_zero() {
        let lua = fresh_lua();
        let v: i32 = lua
            .load("return Imbuement(1):getElementDamage()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn ud_get_combat_type_default_zero() {
        let lua = fresh_lua();
        let v: u8 = lua
            .load("return Imbuement(1):getCombatType()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    // ── UserData getters with populated struct ──────────────────────────────

    #[test]
    fn ud_populated_get_id() {
        let lua = fresh_lua();
        let im = LuaImbuement {
            id: 100,
            ..Default::default()
        };
        lua.globals().set("im", im).unwrap();
        let v: u32 = lua.load("return im:getId()").eval().unwrap();
        assert_eq!(v, 100);
    }

    #[test]
    fn ud_populated_get_name() {
        let lua = fresh_lua();
        let im = LuaImbuement {
            name: "Lich Shroud".to_string(),
            ..Default::default()
        };
        lua.globals().set("im", im).unwrap();
        let v: String = lua.load("return im:getName()").eval().unwrap();
        assert_eq!(v, "Lich Shroud");
    }

    #[test]
    fn ud_populated_get_base_name() {
        let lua = fresh_lua();
        let im = LuaImbuement {
            base_name: "Death Protection".to_string(),
            ..Default::default()
        };
        lua.globals().set("im", im).unwrap();
        let v: String = lua.load("return im:getBaseName()").eval().unwrap();
        assert_eq!(v, "Death Protection");
    }

    #[test]
    fn ud_populated_get_category() {
        let lua = fresh_lua();
        let im = LuaImbuement {
            category: "Elemental".to_string(),
            ..Default::default()
        };
        lua.globals().set("im", im).unwrap();
        let v: String = lua.load("return im:getCategory()").eval().unwrap();
        assert_eq!(v, "Elemental");
    }

    #[test]
    fn ud_populated_is_premium_true() {
        let lua = fresh_lua();
        let im = LuaImbuement {
            premium: true,
            ..Default::default()
        };
        lua.globals().set("im", im).unwrap();
        let v: bool = lua.load("return im:isPremium()").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn ud_populated_get_duration() {
        let lua = fresh_lua();
        let im = LuaImbuement {
            duration: 36000,
            ..Default::default()
        };
        lua.globals().set("im", im).unwrap();
        let v: u32 = lua.load("return im:getDuration()").eval().unwrap();
        assert_eq!(v, 36000);
    }

    #[test]
    fn ud_populated_is_protection_true() {
        let lua = fresh_lua();
        let im = LuaImbuement {
            protection: true,
            ..Default::default()
        };
        lua.globals().set("im", im).unwrap();
        let v: bool = lua.load("return im:isProtection()").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn ud_populated_get_percent() {
        let lua = fresh_lua();
        let im = LuaImbuement {
            percent: 25,
            ..Default::default()
        };
        lua.globals().set("im", im).unwrap();
        let v: i32 = lua.load("return im:getPercent()").eval().unwrap();
        assert_eq!(v, 25);
    }

    #[test]
    fn ud_populated_get_percent_negative() {
        let lua = fresh_lua();
        let im = LuaImbuement {
            percent: -10,
            ..Default::default()
        };
        lua.globals().set("im", im).unwrap();
        let v: i32 = lua.load("return im:getPercent()").eval().unwrap();
        assert_eq!(v, -10);
    }

    #[test]
    fn ud_populated_get_element_damage() {
        let lua = fresh_lua();
        let im = LuaImbuement {
            element_damage: 15,
            ..Default::default()
        };
        lua.globals().set("im", im).unwrap();
        let v: i32 = lua.load("return im:getElementDamage()").eval().unwrap();
        assert_eq!(v, 15);
    }

    #[test]
    fn ud_populated_get_combat_type() {
        let lua = fresh_lua();
        let im = LuaImbuement {
            combat_type: 7,
            ..Default::default()
        };
        lua.globals().set("im", im).unwrap();
        let v: u8 = lua.load("return im:getCombatType()").eval().unwrap();
        assert_eq!(v, 7);
    }

    #[test]
    fn ud_populated_get_combat_type_max_u8() {
        let lua = fresh_lua();
        let im = LuaImbuement {
            combat_type: 255,
            ..Default::default()
        };
        lua.globals().set("im", im).unwrap();
        let v: u8 = lua.load("return im:getCombatType()").eval().unwrap();
        assert_eq!(v, 255);
    }

    #[test]
    fn ud_full_chain_via_lua_method_calls() {
        let lua = fresh_lua();
        let im = LuaImbuement {
            id: 1,
            name: "X".to_string(),
            base_name: "Y".to_string(),
            category: "Z".to_string(),
            premium: true,
            duration: 100,
            protection: true,
            percent: 50,
            element_damage: 5,
            combat_type: 3,
        };
        lua.globals().set("im", im).unwrap();
        let id: u32 = lua.load("return im:getId()").eval().unwrap();
        let name: String = lua.load("return im:getName()").eval().unwrap();
        let base: String = lua.load("return im:getBaseName()").eval().unwrap();
        let cat: String = lua.load("return im:getCategory()").eval().unwrap();
        let prem: bool = lua.load("return im:isPremium()").eval().unwrap();
        let dur: u32 = lua.load("return im:getDuration()").eval().unwrap();
        let prot: bool = lua.load("return im:isProtection()").eval().unwrap();
        let pct: i32 = lua.load("return im:getPercent()").eval().unwrap();
        let ed: i32 = lua.load("return im:getElementDamage()").eval().unwrap();
        let ct: u8 = lua.load("return im:getCombatType()").eval().unwrap();
        assert_eq!(id, 1);
        assert_eq!(name, "X");
        assert_eq!(base, "Y");
        assert_eq!(cat, "Z");
        assert!(prem);
        assert_eq!(dur, 100);
        assert!(prot);
        assert_eq!(pct, 50);
        assert_eq!(ed, 5);
        assert_eq!(ct, 3);
    }

    // ── Re-registration safety ──────────────────────────────────────────────

    #[test]
    fn double_register_overwrites_global() {
        let lua = Lua::new();
        register_imbuement(&lua).unwrap();
        register_imbuement(&lua).unwrap();
        let v: bool = lua
            .load("return type(Imbuement) == 'function'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn fresh_struct_then_send_to_lua_returns_via_method() {
        let lua = fresh_lua();
        let im = LuaImbuement {
            id: 999,
            ..Default::default()
        };
        lua.globals().set("im", im).unwrap();
        let v: u32 = lua.load("return im:getId()").eval().unwrap();
        assert_eq!(v, 999);
    }

    // ── Method discovery via type() ─────────────────────────────────────────

    #[test]
    fn ud_type_via_lua_is_userdata() {
        let lua = fresh_lua();
        let v: String = lua
            .load("return type(Imbuement(1))")
            .eval()
            .unwrap();
        assert_eq!(v, "userdata");
    }
}
