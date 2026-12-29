//! Which lines of our source start a packet.
//!
//! Our server writes many packets in one message. A line starts one when it writes the opcode and
//! nothing in the blocks around it, up to the function, was written before.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub struct Openers {
    source: PathBuf,
    files: HashMap<String, HashSet<u32>>,
}

impl Openers {
    /// `source` is the directory of the places in the trace, `src/rust`.
    pub fn new(source: &Path) -> Self {
        Self { source: source.to_owned(), files: HashMap::new() }
    }

    /// `place` is `file:line`.
    pub fn opens(&mut self, place: &str) -> bool {
        let Some((file, line)) = place.rsplit_once(':') else {
            return false;
        };
        let lines = self
            .files
            .entry(file.to_owned())
            .or_insert_with(|| std::fs::read_to_string(self.source.join(file)).map(|text| openers(&text)).unwrap_or_default());
        line.parse().is_ok_and(|line| lines.contains(&line))
    }
}

fn openers(text: &str) -> HashSet<u32> {
    let mut found = HashSet::new();
    // Whether something was written in each open block of the function.
    let mut blocks = vec![false];
    for (number, line) in (1u32..).zip(text.lines()) {
        let code = line.split("//").next().unwrap_or_default();
        if code.trim_start().starts_with("fn ") || code.contains(" fn ") {
            blocks = vec![false];
        }
        if code.contains(".write_") {
            if is_opcode(code) && !blocks.contains(&true) {
                found.insert(number);
            }
            if let Some(block) = blocks.last_mut() {
                *block = true;
            }
        }
        for letter in code.chars() {
            match letter {
                '{' => blocks.push(false),
                '}' if blocks.len() > 1 => {
                    blocks.pop();
                }
                _ => {}
            }
        }
    }
    found
}

/// `write_u8(0xNN)`, `write_u8(OPCODE)` or a variable `opcode`. The small numbers are flags.
fn is_opcode(code: &str) -> bool {
    code.split_once(".write_u8(").is_some_and(|(_, value)| {
        value.starts_with("OPCODE")
            || value.starts_with("opcode")
            || value.strip_prefix("0x").and_then(|digits| u8::from_str_radix(digits.get(..2)?, 16).ok()).is_some_and(|value| value > 4)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_first_write_of_each_way_through_a_function() {
        let text = "fn a(msg) {
    match x {
        One => {
            msg.write_u8(0x6A);
            if y { msg.write_u8(0x0B); }
        }
        Two => {
            msg.write_u8(0x6B); // two
            msg.write_u8(0x6C);
        }
    }
}
pub fn b(msg) {
    msg.write_u8(0x00);
    msg.write_u8(0x99);
}
pub fn c(msg) {
    msg.write_u8(OPCODE);
}";
        let mut lines: Vec<u32> = openers(text).into_iter().collect();
        lines.sort_unstable();
        assert_eq!(lines, [4, 8, 18]);
    }
}
