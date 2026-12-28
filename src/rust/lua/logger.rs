//! `logger`, `Spdlog` and `reportError` of the scripts.
//!
//! C++ side: `lua/functions/core/libs/logger_functions.cpp`.

use mlua::prelude::*;
use mlua::Variadic;

fn shown(value: &LuaValue) -> String {
    match value {
        LuaValue::String(text) => text.to_string_lossy(),
        LuaValue::Integer(number) => number.to_string(),
        LuaValue::Number(number) => number.to_string(),
        LuaValue::Boolean(value) => value.to_string(),
        other => other.type_name().to_string(),
    }
}

/// Fill the `{}` and `{0}` of a text; `{{` and `}}` are plain braces.
fn fill(text: &str, args: &[String]) -> Result<String, &'static str> {
    let mut out = String::with_capacity(text.len());
    let mut next = 0;
    let mut rest = text;
    while let Some(at) = rest.find(['{', '}']) {
        out.push_str(&rest[..at]);
        let brace = &rest[at..=at];
        rest = &rest[at + 1..];
        if let Some(after) = rest.strip_prefix(brace) {
            out.push_str(brace);
            rest = after;
            continue;
        }
        let end = rest.find('}').filter(|_| brace == "{").ok_or("unmatched brace in format string")?;
        let index = match &rest[..end] {
            "" => {
                next += 1;
                next - 1
            }
            index => index.parse().map_err(|_| "invalid format string")?,
        };
        out.push_str(args.get(index).ok_or("argument not found")?);
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

fn message(args: &[LuaValue]) -> String {
    let Some((text, args)) = args.split_first() else { return String::new() };
    let text = shown(text);
    let args: Vec<String> = args.iter().map(shown).collect();
    fill(&text, &args).unwrap_or_else(|error| {
        tracing::error!("Format error, {error}: {text}");
        [text].into_iter().chain(args).collect::<Vec<_>>().join(" ")
    })
}

fn is_text(args: &[LuaValue]) -> bool {
    matches!(args.first(), Some(LuaValue::String(_) | LuaValue::Integer(_) | LuaValue::Number(_)))
}

pub(crate) fn register(lua: &Lua) -> LuaResult<()> {
    let globals = lua.globals();
    let levels: [(&str, fn(String)); 6] = [
        ("info", |text| tracing::info!("{text}")),
        ("warn", |text| tracing::warn!("{text}")),
        ("error", |text| tracing::error!("{text}")),
        ("critical", |text| tracing::error!("{text}")),
        ("debug", |text| tracing::debug!("{text}")),
        ("trace", |text| tracing::trace!("{text}")),
    ];
    let logger = lua.create_table()?;
    let old = lua.create_table()?;
    for (level, write) in levels {
        logger.set(
            level,
            lua.create_function(move |lua, args: Variadic<LuaValue>| {
                if is_text(&args) {
                    write(message(&args));
                } else {
                    report(lua, "First parameter needs to be a string");
                }
                Ok(())
            })?,
        )?;
        // It takes the text as it is.
        old.set(
            level,
            lua.create_function(move |_, args: Variadic<LuaValue>| {
                if is_text(&args) {
                    write(shown(&args[0]));
                }
                Ok(())
            })?,
        )?;
    }
    globals.set("logger", logger)?;
    globals.set("Spdlog", old)?;
    globals.set(
        "reportError",
        lua.create_function(|lua, args: Variadic<LuaValue>| {
            report(lua, &args.iter().map(shown).collect::<Vec<_>>().join(" "));
            Ok(())
        })?,
    )
}

/// An error of a script, with where it came from.
fn report(lua: &Lua, error: &str) {
    tracing::error!("Lua script error: {error}\n{}", traceback(lua, 1));
}

/// The calls that led here, from `level` on; 0 is the running function.
fn traceback(lua: &Lua, level: usize) -> String {
    const MOST: usize = 20;
    let mut trace = String::from("stack traceback:");
    for level in level..level + MOST {
        let Some(call) = lua.inspect_stack(level) else { break };
        let source = call.source();
        let file = source.short_src.as_deref().unwrap_or("?");
        let name = call.names().name.map_or_else(|| source.what.to_string(), |name| format!("'{name}'"));
        trace.push_str(&match call.curr_line() {
            line if line > 0 => format!("\n\t{file}:{line}: in {name}"),
            _ => format!("\n\t{file}: in {name}"),
        });
    }
    trace
}

/// `debug.traceback([message[, level]])` and `debug.getinfo(level or function)`.
/// The library itself is not opened: with it a script can break the server.
pub(crate) fn register_debug(lua: &Lua, debug: &LuaTable) -> LuaResult<()> {
    debug.set(
        "traceback",
        lua.create_function(|lua, (message, level): (Option<String>, Option<usize>)| {
            let trace = traceback(lua, level.unwrap_or(1));
            Ok(message.filter(|message| !message.is_empty()).map_or(trace.clone(), |message| {
                format!("{message}\n{trace}")
            }))
        })?,
    )?;
    debug.set(
        "getinfo",
        lua.create_function(|lua, of: LuaValue| {
            let info = lua.create_table()?;
            match of {
                LuaValue::Function(function) => {
                    let about = function.info();
                    info.set("source", about.source)?;
                    info.set("short_src", about.short_src)?;
                    info.set("linedefined", about.line_defined)?;
                    info.set("what", about.what)?;
                    info.set("func", function)?;
                }
                level => {
                    let level = level.as_usize().unwrap_or(1);
                    let Some(call) = lua.inspect_stack(level) else { return Ok(LuaNil) };
                    let source = call.source();
                    info.set("source", source.source.as_deref())?;
                    info.set("short_src", source.short_src.as_deref())?;
                    info.set("linedefined", source.line_defined)?;
                    info.set("what", source.what)?;
                    info.set("currentline", call.curr_line())?;
                    info.set("name", call.names().name.as_deref())?;
                }
            }
            Ok(LuaValue::Table(info))
        })?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_takes_its_values() {
        let args = ["Rat".to_string(), "3".into()];
        assert_eq!(fill("{} has {} {{x}}", &args).unwrap(), "Rat has 3 {x}");
        assert_eq!(fill("{1} {0} {1}", &args).unwrap(), "3 Rat 3");
        assert_eq!(fill("plain", &args).unwrap(), "plain");
        assert!(fill("{} {} {}", &args).is_err());
        assert!(fill("{ period = 1", &args).is_err());
        assert!(fill("a } b", &args).is_err());
    }

    #[test]
    fn a_text_with_a_wrong_format_is_still_written() {
        let args = [LuaValue::Boolean(true)];
        assert_eq!(message(&args), "true");
        let lua = Lua::new();
        let text = |text: &str| LuaValue::String(lua.create_string(text).unwrap());
        assert_eq!(message(&[text("{} {}"), LuaValue::Integer(4)]), "{} {} 4");
        assert_eq!(message(&[text("{} {} {}"), LuaNil, LuaValue::Boolean(false), text("é")]), "nil false é");
    }

    #[test]
    fn a_script_knows_where_it_is() {
        let lua = Lua::new();
        let debug = lua.create_table().unwrap();
        register_debug(&lua, &debug).unwrap();
        lua.globals().set("debug", debug).unwrap();
        let code = "local function inner() return debug.traceback('oops'), debug.getinfo(1).currentline end\n\
                    local trace, line = inner()\n\
                    return trace, line, debug.getinfo(inner).linedefined";
        let (trace, line, defined): (String, i64, i64) = lua.load(code).set_name("@a.lua").eval().unwrap();
        assert!(trace.starts_with("oops\nstack traceback:\n\ta.lua:1: in "), "{trace}");
        assert!(trace.contains("a.lua:2: in "), "{trace}");
        assert_eq!((line, defined), (1, 1));
    }
}
