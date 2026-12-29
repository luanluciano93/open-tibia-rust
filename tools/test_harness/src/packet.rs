//! Packets split into fields, as the servers trace them, and the recorded ones.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::openers::Openers;

/// Where our server writes the packets that another part of it prepared.
const RAW_MESSAGES: &str = "server/protocol/game_loop.rs:";

/// What a server wrote with one call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Number(u8, u64),
    Text(Vec<u8>),
    Bytes(Vec<u8>),
    /// Changes between two recordings of the same case.
    AnyNumber(u8),
    AnyText,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(from = "(String, String)", into = "(String, String)")]
pub struct Field {
    pub value: Value,
    /// `file:line` or `function:line`.
    pub place: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Packet {
    pub fields: Vec<Field>,
    /// Only one of the two recordings had it, so its absence is not a difference.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
}

/// The packets that each character received in a step.
pub type Received = BTreeMap<String, Vec<Packet>>;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Recording {
    pub steps: Vec<(String, Received)>,
}

impl Value {
    pub fn bytes(&self) -> Vec<u8> {
        match self {
            Self::Number(size, value) => value.to_le_bytes()[..usize::from(*size)].to_vec(),
            Self::Text(text) => [&(text.len() as u16).to_le_bytes()[..], text].concat(),
            Self::Bytes(bytes) => bytes.clone(),
            Self::AnyNumber(size) => vec![0; usize::from(*size)],
            Self::AnyText => vec![0, 0],
        }
    }

    fn read(kind: &str, bytes: &[u8]) -> Self {
        match (kind, bytes.len()) {
            ("n", 1..=8) => Self::Number(bytes.len() as u8, bytes.iter().rev().fold(0, |value, &byte| value << 8 | u64::from(byte))),
            ("s", 2..) => Self::Text(bytes[2..].to_vec()),
            _ => Self::Bytes(bytes.to_vec()),
        }
    }
}

impl std::fmt::Display for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Number(size, value) => write!(f, "u{}:{value}", u32::from(*size) * 8),
            // Latin-1, the encoding of the protocol.
            Self::Text(text) => write!(f, "\"{}", text.iter().map(|&byte| char::from(byte)).collect::<String>()),
            Self::Bytes(bytes) => write!(f, "{}", hex(bytes)),
            Self::AnyNumber(size) => write!(f, "u{}:*", u32::from(*size) * 8),
            Self::AnyText => f.write_str("*"),
        }
    }
}

impl From<(String, String)> for Field {
    fn from((text, place): (String, String)) -> Self {
        let number = || {
            let (size, value) = text.strip_prefix('u')?.split_once(':')?;
            let size = size.parse::<u8>().ok()? / 8;
            Some(if value == "*" { Value::AnyNumber(size) } else { Value::Number(size, value.parse().ok()?) })
        };
        let value = if text == "*" {
            Value::AnyText
        } else if let Some(text) = text.strip_prefix('"') {
            Value::Text(text.chars().map(|letter| letter as u8).collect())
        } else {
            number().unwrap_or_else(|| Value::Bytes(unhex(&text)))
        };
        Self { value, place }
    }
}

impl From<Field> for (String, String) {
    fn from(field: Field) -> Self {
        (field.value.to_string(), field.place)
    }
}

impl Packet {
    pub fn bytes(&self) -> Vec<u8> {
        self.fields.iter().flat_map(|field| field.value.bytes()).collect()
    }

    pub fn opcode(&self) -> Option<u8> {
        self.fields.first().and_then(|field| field.value.bytes().first().copied())
    }
}

/// The lines that a server added to a trace file after `*from`.
///
/// Each one is `{"h": hex, "f": [[offset, size, kind, line, place], ...]}`.
///
/// Our lines have a whole message, which `openers` splits.
pub fn read_trace(file: &Path, from: &mut usize, openers: &mut Openers) -> Result<Vec<Packet>> {
    #[derive(Deserialize)]
    struct Line {
        h: String,
        f: Vec<(usize, usize, String, u32, String)>,
    }
    let text = std::fs::read(file).unwrap_or_default();
    let new = &text[(*from).min(text.len())..];
    // The last line may still be half written.
    let end = new.iter().rposition(|&byte| byte == b'\n').map_or(0, |position| position + 1);
    *from += end;
    let mut packets = Vec::new();
    for line in new[..end].split(|&byte| byte == b'\n').filter(|line| !line.is_empty()) {
        let mut line: Line = serde_json::from_slice(line).with_context(|| file.display().to_string())?;
        // A count is written after what it counts.
        line.f.sort_by_key(|field| field.0);
        let bytes = unhex(&line.h);
        let mut packet = Packet::default();
        let mut position = 0;
        let mut push = |from: usize, to: usize, kind: &str, place: String| {
            if to > from {
                // Bytes that come ready from the world are packets too.
                let ready = kind == "b" && place.starts_with(RAW_MESSAGES);
                if !packet.fields.is_empty() && (ready || openers.opens(&place)) {
                    packets.push(std::mem::take(&mut packet));
                }
                packet.fields.push(Field { value: Value::read(kind, &bytes[from..to]), place });
            }
        };
        for (offset, size, kind, number, place) in line.f {
            push(position, offset, "b", "?".into());
            position = (offset + size).min(bytes.len());
            push(offset, position, &kind, format!("{}:{number}", place.trim_start_matches("src/rust/")));
        }
        push(position, bytes.len(), "b", "?".into());
        packets.push(packet);
    }
    Ok(packets)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len() / 2).filter_map(|i| u8::from_str_radix(text.get(i * 2..i * 2 + 2)?, 16).ok()).collect()
}

impl Recording {
    /// One packet per line, so that git shows which ones changed.
    pub fn save(&self, file: &Path) -> Result<()> {
        if let Some(directory) = file.parent() {
            std::fs::create_dir_all(directory)?;
        }
        let mut out = String::new();
        for (what, received) in &self.steps {
            out += &format!("{}\n", serde_json::to_string(&("step", what))?);
            for (player, packets) in received {
                out += &format!("{}\n", serde_json::to_string(&("player", player))?);
                for packet in packets {
                    out += &format!("{}\n", serde_json::to_string(packet)?);
                }
            }
        }
        Ok(std::fs::write(file, out)?)
    }

    pub fn load(file: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(file).with_context(|| file.display().to_string())?;
        let mut recording = Self::default();
        let mut player = String::new();
        for line in text.lines() {
            if let Ok((kind, name)) = serde_json::from_str::<(String, String)>(line) {
                if kind == "step" {
                    recording.steps.push((name, Received::new()));
                } else {
                    recording.steps.last_mut().context("player before step")?.1.insert(name.clone(), Vec::new());
                    player = name;
                }
            } else {
                let step = recording.steps.last_mut().context("packet before step")?;
                step.1.get_mut(&player).context("packet before player")?.push(serde_json::from_str(line)?);
            }
        }
        Ok(recording)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_keep_their_value_as_text() {
        for value in [
            Value::Number(1, 0x6A),
            Value::Number(8, u64::MAX),
            Value::Text(b"\"ol\xE1*".to_vec()),
            Value::Text(Vec::new()),
            Value::Bytes(vec![0, 0xFF]),
            Value::AnyNumber(4),
            Value::AnyText,
        ] {
            let pair: (String, String) = Field { value: value.clone(), place: "x:1".into() }.into();
            assert_eq!(Field::from(pair).value, value);
        }
    }

    #[test]
    fn a_trace_becomes_fields() {
        let file = std::env::temp_dir().join(format!("harness-trace-{}", std::process::id()));
        std::fs::write(&file, "{\"h\":\"b4010200686907\",\"f\":[[0,1,\"n\",5,\"f\"],[2,4,\"s\",6,\"f\"]]}\n{\"h\":").unwrap();
        let mut from = 0;
        let mut openers = Openers::new(Path::new("."));
        let packets = read_trace(&file, &mut from, &mut openers).unwrap();
        let values: Vec<String> = packets[0].fields.iter().map(|field| field.value.to_string()).collect();
        assert_eq!(values, ["u8:180", "01", "\"hi", "07"]);
        assert_eq!(packets[0].bytes(), [0xB4, 1, 2, 0, b'h', b'i', 7]);
        assert!(read_trace(&file, &mut from, &mut openers).unwrap().is_empty(), "the half written line waits");
        std::fs::remove_file(file).unwrap();
    }
}
