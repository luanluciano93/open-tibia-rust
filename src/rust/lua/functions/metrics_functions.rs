//! The `metrics` table of the scripts (C++ `metrics_functions.cpp`). What they
//! count is served by the Prometheus exporter.

use std::collections::BTreeMap;
use std::fmt::Write;

use mlua::prelude::*;
use parking_lot::Mutex;

/// Value of each name and labels.
static COUNTERS: Mutex<BTreeMap<String, BTreeMap<String, f64>>> = Mutex::new(BTreeMap::new());

/// Letters, digits and `_`, the names Prometheus takes.
fn metric_name(name: &str) -> String {
    name.chars().map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' }).collect()
}

fn labels(attributes: &BTreeMap<String, String>) -> String {
    let pairs = attributes.iter().map(|(key, value)| {
        let value = value.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n");
        format!("{}=\"{value}\"", metric_name(key))
    });
    pairs.collect::<Vec<_>>().join(",")
}

/// The counters in the text format of Prometheus.
pub fn render(out: &mut String) {
    for (name, values) in COUNTERS.lock().iter() {
        let _ = writeln!(out, "# TYPE otr_{name}_total counter");
        for (labels, value) in values {
            let _ = writeln!(out, "otr_{name}_total{{{labels}}} {value}");
        }
    }
}

pub fn register_metrics(lua: &Lua) -> LuaResult<()> {
    let metrics = lua.create_table()?;
    // metrics.addCounter(name, value, attributes)
    metrics.set(
        "addCounter",
        lua.create_function(|_, (name, value, attributes): (String, f64, Option<LuaTable>)| {
            let attributes = match attributes {
                Some(table) => table.pairs::<String, LuaValue>().map(|pair| {
                    let (key, value) = pair?;
                    Ok((key, value.to_string()?))
                }).collect::<LuaResult<_>>()?,
                None => BTreeMap::new(),
            };
            // A counter only goes up.
            if value >= 0.0 {
                let mut counters = COUNTERS.lock();
                let values = counters.entry(metric_name(&name)).or_default();
                *values.entry(labels(&attributes)).or_default() += value;
            }
            Ok(())
        })?,
    )?;
    lua.globals().set("metrics", metrics)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_counter_adds_up_by_its_attributes() {
        let lua = Lua::new();
        register_metrics(&lua).unwrap();
        lua.load(
            r#"
            metrics.addCounter("test.spent", 10, { player = 'A "B"', context = "house" })
            metrics.addCounter("test.spent", 2.5, { player = 'A "B"', context = "house" })
            metrics.addCounter("test.spent", 1)
            "#,
        )
        .exec()
        .unwrap();
        let mut out = String::new();
        render(&mut out);
        assert!(out.contains("otr_test_spent_total{context=\"house\",player=\"A \\\"B\\\"\"} 12.5\n"), "{out}");
        assert!(out.contains("otr_test_spent_total{} 1\n"), "{out}");
    }
}
