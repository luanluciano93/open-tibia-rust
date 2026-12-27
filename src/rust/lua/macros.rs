//! Macros utilitarios para reduzir boilerplate em bindings Lua.
//!
//! Inspirado pelo padrao `#[derive(LuaComponent)]` de `suon_macros`, mas
//! implementado como macros declarativas (`macro_rules!`) — mais simples e
//! sem necessidade de proc-macro crate separado. Foco em DOIS padroes que
//! aparecem repetidamente em `lua/functions/<X>_functions.rs`:
//!
//! 1. `__index` fallback que devolve uma funcao no-op retornando `nil`.
//!    Aparece em `town_functions`, `charm_functions`, e qualquer outro
//!    stub de classe que toleramos chamadas a metodos nao implementados.
//!
//! 2. Getters de campos em `UserData` (`add_method("getX", |_, s, ()| Ok(s.x))`).
//!    Aparece em `charm_functions`, `mount_functions`, `town_functions` e
//!    em UserData proxies de `refs.rs`.
//!
//! As macros NAO mudam a API Lua observavel — geram exatamente o mesmo
//! codigo que escreveriamos a mao, so que com menos digitacao e menos
//! oportunidade de erro de copy-paste.

/// Constroi uma `mlua::LuaFunction` que aceita qualquer argumento e devolve
/// `nil`. Usado pelo `__index` fallback de classes-stub.
///
/// Exemplo:
/// ```ignore
/// meta.set("__index", lua_nil_index_fallback!(lua))?;
/// ```
#[macro_export]
macro_rules! lua_nil_index_fallback {
    ($lua:expr) => {{
        $lua.create_function(|lua, (_self, _key): (mlua::Value, String)| {
            use mlua::IntoLua;
            lua.create_function(|_, _args: mlua::Variadic<mlua::Value>| Ok(mlua::Value::Nil))?
                .into_lua(lua)
        })
    }};
}

/// Adiciona um getter `get<Name>` ao `UserData` que retorna o campo
/// especificado clonado. Para campos `Copy` (numeros, bools), o `.clone()`
/// e gratis e a macro funciona uniformemente.
///
/// Exemplo (substituindo 7 linhas em charm_functions.rs):
/// ```ignore
/// impl mlua::UserData for LuaCharm {
///     fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
///         lua_getters!(methods,
///             "getId"         => id,
///             "getName"       => name,
///             "getDescription"=> description,
///             "getType"       => charm_type,
///             "getPoints"     => points,
///             "getDamageType" => damage_type,
///             "getPercent"    => percent,
///         );
///     }
/// }
/// ```
#[macro_export]
macro_rules! lua_getters {
    ($methods:expr, $($name:literal => $field:ident),+ $(,)?) => {
        $(
            $methods.add_method($name, |_, this, ()| Ok(this.$field.clone()));
        )+
    };
}
