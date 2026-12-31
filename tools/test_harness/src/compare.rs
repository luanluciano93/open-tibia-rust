//! Joins two recordings of the reference server and compares them with ours.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::packet::{hex, Field, Packet, Value};

/// Creature ids count up in the order in which the creatures appear, so ours are translated.
#[derive(Default)]
pub struct Creatures(HashMap<u64, u64>);

impl Creatures {
    fn same(&mut self, reference: u64, ours: u64) -> bool {
        const IDS: std::ops::Range<u64> = 0x1000_0000..0xC000_0000;
        if !IDS.contains(&reference) || !IDS.contains(&ours) {
            return false;
        }
        *self.0.entry(reference).or_insert(ours) == ours
    }
}

/// The packet of the skills.
const SKILLS: u8 = 0xA1;

/// The packets of the first recording. What changes in the second is not compared later.
/// The first may be the result of a join.
pub fn join(first: &[Packet], second: &[Packet]) -> Vec<Packet> {
    // Longest common subsequence of the packets that have the same shape.
    let (n, m) = (first.len(), second.len());
    let score = |a: &Packet, b: &Packet| -> usize {
        if !same_shape(a, b) {
            return 0;
        }
        // Prefers the pairs with more equal fields.
        1000 + 100 * equal_fields(a, b) / a.fields.len().max(1)
    };
    let mut best = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            let pair = score(&first[i], &second[j]);
            best[i][j] = best[i + 1][j].max(best[i][j + 1]).max(if pair > 0 { pair + best[i + 1][j + 1] } else { 0 });
        }
    }
    let mut joined = Vec::new();
    let only = |packet: &Packet| Packet { optional: true, ..packet.clone() };
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        let pair = score(&first[i], &second[j]);
        if pair > 0 && best[i][j] == pair + best[i + 1][j + 1] {
            let mask = |(a, b): (&Field, &Field)| Field {
                value: match (&a.value, &b.value) {
                    (a, b) if a == b => a.clone(),
                    (Value::Number(size, _), _) => Value::AnyNumber(*size),
                    (Value::Text(_), _) => Value::AnyText,
                    (other, _) => other.clone(),
                },
                place: a.place.clone(),
            };
            let fields = first[i].fields.iter().zip(&second[j].fields).map(mask).collect();
            joined.push(Packet { fields, optional: first[i].optional || second[j].optional });
            (i, j) = (i + 1, j + 1);
        } else if best[i][j] == best[i + 1][j] {
            joined.push(only(&first[i]));
            i += 1;
        } else {
            joined.push(only(&second[j]));
            j += 1;
        }
    }
    joined.extend(first[i..].iter().chain(&second[j..]).map(only));
    joined
}

/// Stops comparing the health of a player who was hit or healed, `hit`, by an amount drawn by lot.
pub fn forget_health(packets: &mut [Packet], hit: &mut bool) {
    for packet in packets {
        let is_amount = |field: &Field| matches!(field.value, Value::Number(4 | 8, _) | Value::AnyNumber(4 | 8));
        match packet.opcode() {
            Some(0xB4) => *hit |= packet.fields.get(5).is_some_and(is_amount),
            Some(0xA0) if *hit => packet.fields[1].value = Value::AnyNumber(4),
            _ => {}
        }
    }
}

fn same_shape(a: &Packet, b: &Packet) -> bool {
    let kind = |field: &Field| match &field.value {
        Value::Number(size, _) | Value::AnyNumber(size) => (0, usize::from(*size)),
        Value::Text(_) | Value::AnyText => (1, 0),
        Value::Bytes(bytes) => (2, bytes.len()),
    };
    a.opcode() == b.opcode() && a.fields.iter().map(kind).eq(b.fields.iter().map(kind))
}

fn equal_fields(a: &Packet, b: &Packet) -> usize {
    a.fields.iter().zip(&b.fields).filter(|(a, b)| a.value == b.value).count()
}

/// What the client of a character knows by now: the last packet of each state.
#[derive(Default)]
pub struct Known {
    reference: BTreeMap<Vec<u8>, Packet>,
    ours: BTreeMap<Vec<u8>, Packet>,
    /// What each server sent by its clock, whatever the step.
    by_clock: [Vec<Packet>; 2],
    /// The items that `6A` and `6B` last showed, by position and place on the tile.
    on_tiles: [BTreeMap<Vec<u8>, Vec<u8>>; 2],
}

/// C++ lists the spells of 0x9F by their address in memory and the ingredients of 0xEB by a hash.
fn with_lists_in_order(mut packet: Packet) -> Packet {
    if packet.opcode() == Some(0x9F) && packet.fields.len() > 7 {
        let last = packet.fields.len() - 1;
        packet.fields[6..last].sort_by_key(|field| field.value.bytes());
    }
    if packet.opcode() == Some(0xEB) {
        // The ingredients come last: how many kinds, then the id and the amount of each.
        let is_count = |field: &Field| matches!(field.value, Value::Number(4, _));
        if let Some(count) = packet.fields.iter().rposition(is_count) {
            let mut pairs: Vec<Vec<Field>> = packet.fields[count + 1..].chunks(2).map(<[Field]>::to_vec).collect();
            pairs.sort_by_key(|pair| pair[0].value.bytes());
            packet.fields.truncate(count + 1);
            packet.fields.extend(pairs.into_iter().flatten());
        }
    }
    packet
}

/// The creatures of a hunt are drawn by lot: only how many there are counts.
fn without_draws(mut packet: Packet) -> Packet {
    let is_bounty = matches!(packet.fields.get(1).map(|field| &field.value), Some(Value::Number(1, 0)));
    let (is_start, drawn): (fn(&Value) -> bool, &[isize]) = match packet.opcode() {
        // Name, look and colours.
        Some(0xE8) => (|value| matches!(value, Value::Text(_) | Value::AnyText), &[0, 1, 2, 3, 4, 5, 6]),
        // Race and kills, then the experience, the points and the grade.
        Some(0x5B) if is_bounty => (|value| matches!(value, Value::Number(4, _) | Value::AnyNumber(4)), &[-2, -1, 0, 1, 4]),
        _ => return packet,
    };
    let starts: Vec<usize> = (0..packet.fields.len()).filter(|&at| is_start(&packet.fields[at].value)).collect();
    for (start, offset) in starts.into_iter().flat_map(|start| drawn.iter().map(move |offset| (start, offset))) {
        match start.checked_add_signed(*offset).and_then(|at| packet.fields.get_mut(at)).map(|field| &mut field.value) {
            Some(Value::Number(_, number)) => *number = 0,
            Some(Value::Text(text)) => text.clear(),
            _ => {}
        }
    }
    packet
}

/// How much a hit takes or a healing gives is drawn by lot: only whether it is nothing counts.
fn without_amounts(mut packet: Packet) -> Packet {
    let any = |value: &mut Value| {
        if let Value::Number(_, number) = value {
            *number = u64::from(*number > 0);
        }
    };
    let opcode = packet.opcode();
    match (opcode, packet.fields.as_mut_slice()) {
        // The health of a creature and the analyzers.
        (Some(0x8C | 0xCC), [_, _, amount, ..]) => any(&mut amount.value),
        // A text with the place and the amount.
        (Some(0xB4), [_, _, _, _, _, amount, .., text]) if matches!(amount.value, Value::Number(4 | 8, _)) => {
            any(&mut amount.value);
            if let Value::Text(text) = &mut text.value {
                let mut digits = false;
                text.retain_mut(|letter| {
                    let first = !std::mem::replace(&mut digits, letter.is_ascii_digit());
                    if digits {
                        *letter = b'#';
                    }
                    first || !digits
                });
            }
        }
        _ => {}
    }
    packet
}

/// Whether the packet comes when a timer of the server ends, not from a step: the hour of the
/// world, the area that the discovery script finds and the record of players, which also
/// depends on the cases before.
fn is_by_clock(packet: &Packet) -> bool {
    let second = packet.fields.get(1).map(|field| &field.value);
    match packet.opcode() {
        Some(0xEF | 0x82 | 0x1D) => true,
        Some(0xDD) => matches!(second, Some(Value::Number(1, 5 | 10 | 11))),
        Some(0xB4) => matches!(&packet.fields.get(2).map(|field| &field.value), Some(Value::Text(text)) if text.starts_with(b"You have entered ") || text.starts_with(b"New record: ")),
        _ => false,
    }
}

impl Known {
    fn set_clock_aside(&mut self, side: usize, packets: &[Packet]) -> Vec<Packet> {
        let (by_clock, rest): (Vec<Packet>, Vec<Packet>) = packets.iter().cloned().partition(is_by_clock);
        self.by_clock[side].extend(by_clock);
        rest
    }

    /// Joins the updates of an item to the packet that put it on the tile, and leaves out those
    /// that change nothing. Crystal puts a corpse on the floor first and makes it shine after.
    fn without_repeated_updates(&mut self, side: usize, packets: Vec<Packet>) -> Vec<Packet> {
        /// Opcode, position and place on the tile.
        const ITEM: usize = 7;
        let shown = &mut self.on_tiles[side];
        let mut added: BTreeMap<Vec<u8>, usize> = BTreeMap::new();
        let mut kept: Vec<Packet> = Vec::new();
        for packet in packets {
            let bytes = packet.bytes();
            let (Some(0x6A..=0x6D), Some(place)) = (packet.opcode(), bytes.get(1..ITEM)) else {
                kept.push(packet);
                continue;
            };
            let item = &bytes[ITEM..];
            if packet.opcode() == Some(0x6B) {
                if shown.get(place).is_some_and(|before| before == item) {
                    continue;
                }
                let same_kind = shown.get(place).is_some_and(|before| before.get(..2) == item.get(..2));
                shown.insert(place.to_vec(), item.to_vec());
                if let Some(&index) = added.get(place).filter(|_| same_kind) {
                    let opcode = kept[index].fields[0].clone();
                    kept[index].fields = std::iter::once(opcode).chain(packet.fields.into_iter().skip(1)).collect();
                    continue;
                }
            } else {
                // The others on the tile change places.
                shown.retain(|other, _| other[..5] != place[..5]);
                added.retain(|other, _| other[..5] != place[..5]);
                if packet.opcode() == Some(0x6A) {
                    shown.insert(place.to_vec(), item.to_vec());
                    added.insert(place.to_vec(), kept.len());
                }
            }
            kept.push(packet);
        }
        kept
    }

    /// What our client got in a step that is not compared.
    pub fn learn(&mut self, ours: &[Packet]) {
        take_states(ours, &mut self.ours, &mut BTreeSet::new());
    }

    /// At the end of a case: the skills have to be the same, and what our clock sent
    /// has to be something that the reference sends too. Which of them had the time to
    /// come is up to the clock.
    pub fn closing_differences(&self, creatures: &mut Creatures) -> Vec<String> {
        let skills = |known: &BTreeMap<Vec<u8>, Packet>| known.get(&vec![SKILLS]).cloned().into_iter().collect::<Vec<_>>();
        let expected = skills(&self.reference);
        let mut found = if expected.is_empty() { Vec::new() } else { events(&expected, &skills(&self.ours), creatures) };
        let [reference, ours] = &self.by_clock;
        // What tells the kinds apart: the second byte of the map and the start of a text.
        let head = |packet: &Packet| {
            let start = match packet.opcode() {
                Some(0xDD) => packet.fields[1].value.bytes(),
                Some(0xB4) => packet.fields[2].value.bytes().into_iter().skip(2).take(3).collect(),
                _ => Vec::new(),
            };
            (packet.opcode(), start)
        };
        let expected = |packet: &Packet| {
            // The hour itself is of the moment of the recording.
            let hour = matches!(packet.opcode(), Some(0xEF | 0x82));
            let same = |known: &&Packet| hour && same_shape(known, packet) || matches(known, &packet.bytes(), &mut Creatures::default()).complete;
            let kind: Vec<&Packet> = reference.iter().filter(|known| head(known) == head(packet)).collect();
            kind.is_empty() || kind.iter().any(same)
        };
        let wrong = ours.iter().filter(|packet| !expected(packet));
        found.extend(wrong.map(|packet| format!("packet {:02x} is not one of the reference: {} ({})", packet.opcode().unwrap_or(0), hex(&packet.bytes()), packet.fields[0].place)));
        found
    }
}

/// How far a packet of the reference matches our bytes.
struct Match {
    /// Fields that matched before the first that did not.
    fields: usize,
    /// Our bytes that they took.
    size: usize,
    complete: bool,
}

fn matches(packet: &Packet, ours: &[u8], creatures: &mut Creatures) -> Match {
    let mut size = 0;
    for (index, field) in packet.fields.iter().enumerate() {
        let rest = &ours[size..];
        let number = |size: u8| rest.get(..usize::from(size));
        let taken = match &field.value {
            Value::AnyNumber(size) => number(*size).map(<[u8]>::len),
            Value::AnyText => rest.get(..2).map(|length| 2 + usize::from(u16::from_le_bytes([length[0], length[1]]))).filter(|&length| length <= rest.len()),
            // The number of a line counts everything said since the start.
            Value::Number(4, _) if index == 1 && packet.opcode() == Some(0xAA) => number(4).map(<[u8]>::len),
            // The seconds since the analyzer of the party started.
            Value::Number(4, _) if index == 1 && packet.opcode() == Some(0x2B) => number(4).map(<[u8]>::len),
            // The points of interest of an area are drawn by lot.
            Value::Number(2, _) if index >= 6 && packet.opcode() == Some(0xDD) && packet.fields[1].value == Value::Number(1, 5) => number(2).map(<[u8]>::len),
            Value::Number(4, id) => number(4).filter(|bytes| {
                let value = u64::from(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]));
                value == *id || creatures.same(*id, value)
            }).map(<[u8]>::len),
            value => Some(value.bytes()).filter(|bytes| rest.starts_with(bytes)).map(|bytes| bytes.len()),
        };
        let Some(taken) = taken else {
            return Match { fields: index, size, complete: false };
        };
        size += taken;
    }
    Match { fields: packet.fields.len(), size, complete: true }
}

/// What is different between the reference and what we sent, one line per difference.
///
/// The packets of a step may come in another order: that is a difference only for the
/// same opcode, whose packets are matched in sequence. A state counts by what the client
/// knows at the end of the step, whoever repeats it more often.
pub fn differences(reference: &[Packet], ours: &[Packet], creatures: &mut Creatures, known: &mut Known) -> Vec<String> {
    let mut touched = BTreeSet::new();
    let (reference, ours) = (known.set_clock_aside(0, reference), known.set_clock_aside(1, ours));
    let (reference, ours) = (known.without_repeated_updates(0, reference), known.without_repeated_updates(1, ours));
    let [reference, ours] = &[reference, ours].map(|packets| last_of_each_creature(packets).into_iter().map(with_lists_in_order).map(without_amounts).map(without_draws).collect::<Vec<_>>());
    let reference = take_states(reference, &mut known.reference, &mut touched);
    let before = known.ours.clone();
    let ours = take_states(ours, &mut known.ours, &mut touched);
    let mut found = events(&reference, &ours, creatures);
    // They go out once a second, whatever the step.
    touched.retain(|key| key[0] != SKILLS);
    for key in touched {
        // The reference has no login of the cases that start like another one.
        let same = before.get(&key).map(Packet::bytes) == known.ours.get(&key).map(Packet::bytes);
        if same && !known.reference.contains_key(&key) {
            continue;
        }
        let expected = known.reference.get(&key).map(std::slice::from_ref).unwrap_or_default();
        let sent = known.ours.get(&key).map(std::slice::from_ref).unwrap_or_default();
        found.extend(events(expected, sent, creatures));
    }
    found
}

/// Leaves only the last of the marks that a creature got in the step, and of each window sent whole.
///
/// Crystal repeats the icon, the skull and the shield of a creature, and sends some of them before
/// what they stand for has changed. It also sends a window before and after it marks its container.
fn last_of_each_creature(packets: Vec<Packet>) -> Vec<Packet> {
    let mut last: BTreeMap<Vec<u8>, usize> = BTreeMap::new();
    let mut kept = vec![true; packets.len()];
    for (index, packet) in packets.iter().enumerate() {
        let bytes = packet.bytes();
        let size = match packet.opcode() {
            // Icons, party status and mana; the type 0 is the whole creature.
            Some(0x8B) if bytes.get(5) != Some(&0) => 6,
            // Light, speed, skull, shield and walkthrough.
            Some(0x8D | 0x8F..=0x92) => 5,
            // Each health counts.
            Some(0x8C) => 6,
            // A window sent whole.
            Some(0x6E) => 2,
            _ => continue,
        };
        if let Some(before) = last.insert(bytes[..size.min(bytes.len())].to_vec(), index) {
            kept[before] = false;
        }
    }
    packets.into_iter().zip(kept).filter_map(|(packet, kept)| kept.then_some(packet)).collect()
}

/// Moves the states to what the client knows, and gives the other packets.
fn take_states(packets: &[Packet], known: &mut BTreeMap<Vec<u8>, Packet>, touched: &mut BTreeSet<Vec<u8>>) -> Vec<Packet> {
    let mut rest = Vec::new();
    for packet in packets {
        if let Some(key) = state_key(packet) {
            touched.insert(key.clone());
            known.insert(key, packet.clone());
        } else {
            rest.push(packet.clone());
        }
    }
    rest
}

fn events(reference: &[Packet], ours: &[Packet], creatures: &mut Creatures) -> Vec<String> {
    let stream: Vec<u8> = ours.iter().flat_map(Packet::bytes).collect();
    // Where each of our fields and packets starts.
    let mut starts: Vec<(usize, &Field)> = Vec::new();
    let mut packets = Vec::new();
    let mut position = 0;
    for packet in ours {
        packets.push(position);
        for field in &packet.fields {
            starts.push((position, field));
            position += field.value.bytes().len();
        }
    }
    let place = |position: usize| starts.iter().rev().find(|(start, _)| *start <= position).map_or("end", |(_, field)| field.place.as_str());

    let mut waiting: Vec<&Packet> = reference.iter().collect();
    let mut found = Vec::new();
    let mut position = 0;
    while position < stream.len() {
        let rest = &stream[position..];
        if let Some((index, size)) = next_match(&waiting, rest, creatures) {
            waiting.remove(index);
            position += size;
            continue;
        }
        // Not a packet of the reference.
        let next = packets.iter().copied().find(|&start| start > position).unwrap_or(stream.len());
        let closest = waiting
            .iter()
            .enumerate()
            .filter(|(_, packet)| packet.opcode() == rest.first().copied())
            .map(|(index, packet)| (index, matches(packet, rest, &mut Creatures(creatures.0.clone()))))
            .max_by_key(|(index, found)| (found.size, usize::MAX - index));
        if let Some((index, partial)) = closest {
            let packet = waiting.remove(index);
            let fields = |fields: &[Field]| fields.iter().take(8).map(|field| field.value.to_string()).collect::<Vec<_>>().join(" ");
            let at = position + partial.size;
            let sent: Vec<Field> = starts.iter().filter(|(start, _)| (at..next).contains(start)).map(|(_, field)| (*field).clone()).collect();
            found.push(format!(
                "packet {:02x}, field {}: expected {} ({}), sent {} ({})",
                rest[0],
                partial.fields,
                fields(&packet.fields[partial.fields..]),
                packet.fields[partial.fields].place,
                fields(&sent),
                place(at),
            ));
        } else {
            let shown = &rest[..(next - position).min(40)];
            found.push(format!("packet {:02x} is extra: {} ({})", rest[0], hex(shown), place(position)));
        }
        position = next;
    }
    for packet in waiting.iter().filter(|packet| !packet.optional) {
        let shown: Vec<String> = packet.fields.iter().take(12).map(|field| field.value.to_string()).collect();
        let place = packet.fields.first().map_or("", |field| field.place.as_str());
        found.push(format!("packet {:02x} is missing: {} ({place})", packet.opcode().unwrap_or(0), shown.join(" ")));
    }
    found
}

/// What a packet replaces in the client.
///
/// Crystal sends the balances, the status and the skills many times while it loads a character.
fn state_key(packet: &Packet) -> Option<Vec<u8>> {
    let keys = match packet.opcode()? {
        // Status, skills, icons, resting area, daily reward and unjustified points.
        // 0x99: what the depot search shows.
        0x99 | 0xA0 | 0xA1 | 0xA2 | 0xA9 | 0xDE | 0xB7 => 1,
        // World light, clock, blessings, what is carried, menus, loot containers, gift of life and
        // the prices of the forge.
        0x9C | 0xF5 | 0x2A | 0xC0 | 0x5E | 0x86 => 1,
        // The analyzer of the party and what the NPC buys.
        0x2B | 0x7B => 1,
        // By resource and by inventory slot; `79` empties what `78` fills.
        0xEE | 0x78 | 0x79 => 2,
        // The donations of the map; a script repeats them a while after the start.
        0xDD if packet.fields.get(1).is_some_and(|kind| kind.value == Value::Number(1, 9)) => 2,
        _ => return None,
    };
    let mut key = packet.bytes();
    key.truncate(keys);
    if key[0] == 0x79 {
        key[0] = 0x78;
    }
    Some(key)
}

/// The first waiting packet of each opcode that matches the start of `rest`.
fn next_match(waiting: &[&Packet], rest: &[u8], creatures: &mut Creatures) -> Option<(usize, usize)> {
    for (index, packet) in waiting.iter().enumerate() {
        if packet.opcode() != rest.first().copied() {
            continue;
        }
        let mut learned = Creatures(creatures.0.clone());
        let found = matches(packet, rest, &mut learned);
        if found.complete {
            *creatures = learned;
            return Some((index, found.size));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(fields: &[&str]) -> Packet {
        let fields = fields.iter().map(|text| Field::from(((*text).to_owned(), "here:1".to_owned()))).collect();
        Packet { fields, optional: false }
    }

    fn compare(reference: &[Packet], ours: &[Packet]) -> Vec<String> {
        differences(reference, ours, &mut Creatures::default(), &mut Known::default())
    }

    #[test]
    fn what_changes_between_recordings_is_not_compared() {
        let joined = join(
            &[packet(&["u8:1", "u32:5", "\"a"]), packet(&["u8:9"])],
            &[packet(&["u8:1", "u32:6", "\"bc"])],
        );
        assert!(joined[1].optional && !joined[0].optional);
        assert!(compare(&joined, &[packet(&["u8:1", "u32:7", "\"xyz"])]).is_empty());
        assert_eq!(compare(&joined, &[packet(&["u8:1", "u32:7"])]).len(), 1);
    }

    #[test]
    fn reports_wrong_missing_and_extra_packets() {
        let reference = [packet(&["u8:1", "u32:5"]), packet(&["u8:2", "u32:8"]), packet(&["u8:3", "u16:1"])];
        assert!(compare(&reference, &reference).is_empty());
        let ours = [packet(&["u8:1", "u32:6"]), packet(&["u8:2", "u32:8"]), packet(&["u8:7", "u8:7"])];
        let found = compare(&reference, &ours);
        assert_eq!(found.len(), 3, "{found:#?}");
        assert!(found[0].contains("packet 01, field 1: expected u32:5"));
        assert!(found[1].contains("packet 07 is extra"));
        assert!(found[2].contains("packet 03 is missing"));
    }

    #[test]
    fn only_the_last_state_of_a_step_must_arrive() {
        let balance = |value: u32| packet(&["u8:238", "u8:1", &format!("u64:{value}")]);
        let other = packet(&["u8:238", "u8:0", "u64:7"]);
        let reference = [balance(0), other.clone(), balance(5)];
        assert!(compare(&reference, &[balance(5), other.clone()]).is_empty());
        assert!(compare(&reference, &[balance(0), balance(5), other.clone()]).is_empty());
        assert!(!compare(&reference, &[balance(0), other]).is_empty());
    }

    #[test]
    fn only_the_last_mark_of_a_creature_must_arrive() {
        let shield = |id: u32, shield: u8| packet(&["u8:145", &format!("u32:{}", 0x4000_0000 + id), &format!("u8:{shield}")]);
        let health = |percent: u8| packet(&["u8:140", "u32:1073741825", &format!("u8:{percent}")]);
        let reference = [shield(1, 11), shield(2, 1), shield(1, 1), shield(1, 1)];
        assert!(compare(&reference, &[shield(1, 1), shield(2, 1)]).is_empty());
        assert_eq!(compare(&reference, &[shield(1, 11), shield(2, 1)]).len(), 1);
        assert!(compare(&[health(50), health(50)], &[health(50)]).is_empty());
        assert_eq!(compare(&[health(60), health(50)], &[health(50)]).len(), 1);
    }

    #[test]
    fn an_update_of_an_item_counts_with_what_put_it_there() {
        let shown = |opcode: &str, shines: &str| {
            packet(&[opcode, "u16:100", "u16:100", "u8:7", "u8:1", "u16:5964", shines])
        };
        let (add, update, other) = (shown("u8:106", "u8:0"), shown("u8:107", "u8:4"), shown("u8:106", "u8:4"));
        assert!(compare(&[add.clone(), update.clone(), update.clone()], &[other]).is_empty());
        assert_eq!(compare(&[add.clone(), update.clone()], &[add.clone()]).len(), 1);
        assert_eq!(compare(&[update.clone()], &[]).len(), 1);
        let remove = packet(&["u8:108", "u16:100", "u16:100", "u8:7", "u8:0"]);
        assert_eq!(compare(&[add, remove, update], &[]).len(), 3, "another item is there by now");
    }

    #[test]
    fn a_state_already_known_does_not_have_to_be_repeated() {
        let balance = |value: u32| packet(&["u8:238", "u8:1", &format!("u64:{value}")]);
        let (mut creatures, mut known) = (Creatures::default(), Known::default());
        let mut step = |reference: &[Packet], ours: &[Packet]| differences(reference, ours, &mut creatures, &mut known).len();
        assert_eq!(step(&[balance(5)], &[balance(5)]), 0);
        assert_eq!(step(&[balance(5)], &[]), 0);
        assert_eq!(step(&[balance(6)], &[]), 1);
        assert_eq!(step(&[], &[balance(6)]), 0);
        assert_eq!(step(&[], &[balance(7)]), 1);
    }

    #[test]
    fn the_amount_of_a_hit_is_drawn_by_lot() {
        let hit = |amount: &str, text: &str| packet(&["u8:180", "u8:23", "u16:100", "u16:100", "u8:7", amount, "u8:180", text]);
        let reference = [hit("u32:32", "\"A rat loses 32 hitpoints.")];
        assert!(compare(&reference, &[hit("u32:9", "\"A rat loses 9 hitpoints.")]).is_empty());
        assert_eq!(compare(&reference, &[hit("u32:9", "\"A rat lost 9 hitpoints.")]).len(), 1);
        assert_eq!(compare(&reference, &[hit("u32:0", "\"A rat loses 0 hitpoints.")]).len(), 1);
    }

    #[test]
    fn the_creatures_of_a_hunt_are_drawn_by_lot() {
        let prey = |name: &str, addons: &str| packet(&["u8:232", "u8:3", "u8:1", name, "u16:21", "u8:0", "u8:0", "u8:0", "u8:0", addons, "u8:0"]);
        assert!(compare(&[prey("\"Rat", "u8:0")], &[prey("\"Orc", "u8:1")]).is_empty());
        assert_eq!(compare(&[prey("\"Rat", "u8:0")], &[packet(&["u8:232", "u8:3", "u8:0", "u8:0"])]).len(), 1);
    }

    #[test]
    fn creature_ids_are_translated_but_must_stay_the_same() {
        let id = |id: u32| packet(&["u8:1", &format!("u32:{id}")]);
        let (a, b, c) = (id(0x4000_0001), id(0x4000_0002), id(0x4000_0009));
        assert!(compare(&[a.clone(), a.clone()], &[b.clone(), b.clone()]).is_empty());
        assert_eq!(compare(&[a.clone(), a], &[b, c]).len(), 1);
    }

    #[test]
    fn what_a_timer_sends_may_come_in_any_step() {
        let area = |id: &str| packet(&["u8:221", "u8:10", id]);
        let hour = |minute: &str| packet(&["u8:239", "u8:12", minute]);
        let (mut creatures, mut known) = (Creatures::default(), Known::default());
        assert!(differences(&[area("u16:28"), hour("u8:3")], &[], &mut creatures, &mut known).is_empty());
        assert!(differences(&[], &[area("u16:28"), hour("u8:9")], &mut creatures, &mut known).is_empty());
        assert!(known.closing_differences(&mut Creatures::default()).is_empty());
        assert!(differences(&[], &[area("u16:29")], &mut creatures, &mut known).is_empty());
        assert_eq!(known.closing_differences(&mut Creatures::default()).len(), 1);
    }
}
