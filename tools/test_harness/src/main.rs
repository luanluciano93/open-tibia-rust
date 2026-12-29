//! Records what a server sends in each test case and compares it with the reference.
//!
//! ```text
//! test_harness seed > seed.sql
//! test_harness record --trace <dir> --out <recording>
//! test_harness join <recording 1> <recording 2> ... --out <reference>
//! test_harness compare <reference> <recording> ...
//! ```

mod case;
mod compare;
mod connection;
mod openers;
mod packet;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use clap::Parser;

use case::Case;
use compare::{Creatures, Known};
use connection::Connection;
use openers::Openers;
use packet::{read_trace, Field, Packet, Received, Recording, Value};

/// The directory of the places in our trace.
const OUR_SOURCE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/rust");

/// `HARNESS_SOURCE` is for a server built from a copy of the source.
fn our_source() -> PathBuf {
    std::env::var_os("HARNESS_SOURCE").map_or_else(|| OUR_SOURCE.into(), PathBuf::from)
}

#[derive(Parser)]
struct Arguments {
    #[arg(long, default_value = "cases")]
    cases: PathBuf,
    /// Only the cases whose name contains one of these texts.
    #[arg(long, value_delimiter = ',', global = true)]
    only: Vec<String>,
    /// One part of the cases, such as `1/3`, to run several servers at once.
    #[arg(long, default_value = "1/1", global = true)]
    part: String,
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Subcommand)]
enum Command {
    /// Prints the SQL that creates the characters.
    Seed,
    /// Runs the cases in a server that writes its trace to `--trace`.
    Record {
        #[arg(long, default_value = "127.0.0.1:7172")]
        address: String,
        #[arg(long, default_value = "OTServBR-Global")]
        server_name: String,
        #[arg(long)]
        trace: PathBuf,
        #[arg(long)]
        out: PathBuf,
        /// A step ends when nothing arrives for this time.
        #[arg(long, default_value_t = 150)]
        quiet_ms: u64,
    },
    /// Makes the reference from some recordings of the same server: what differs between them is
    /// not compared.
    Join {
        #[arg(required = true)]
        recordings: Vec<PathBuf>,
        #[arg(long)]
        out: PathBuf,
    },
    /// Lists the differences. Fails when there is any that `known` does not list.
    Compare {
        reference: PathBuf,
        /// A case is equal when it is in one of them: hits, prey and places are drawn by lot.
        #[arg(required = true)]
        recordings: Vec<PathBuf>,
        /// Lines with the name of a case and why it is different.
        #[arg(long)]
        known: Option<PathBuf>,
    },
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let arguments = Arguments::parse();
    let cases = case::load(&arguments.cases)?;
    let (part, parts) = arguments.part.split_once('/').context("--part is like 1/3")?;
    let (part, parts): (usize, usize) = (part.parse()?, parts.parse()?);
    let wanted = |case: &Case| {
        cases.iter().position(|other| std::ptr::eq(other, case)).is_some_and(|index| index % parts == part - 1)
            && (arguments.only.is_empty() || arguments.only.iter().any(|text| case.name.contains(text.as_str())))
    };
    let file = |directory: &Path, case: &Case| directory.join(format!("{}.jsonl", case.name));
    match &arguments.command {
        Command::Seed => print!("{}", case::seed(&cases)?),
        Command::Record { address, server_name, trace, out, quiet_ms } => {
            let mut failed = 0;
            let runner = Runner { address, server_name, trace, quiet: Duration::from_millis(*quiet_ms), read: RefCell::default() };
            for (index, case) in cases.iter().enumerate().filter(|(_, case)| wanted(case)) {
                match runner.run(&cases, index).await {
                    Ok(recording) => recording.save(&file(out, case))?,
                    Err(error) => {
                        failed += 1;
                        println!("{}: {error:#}", case.name);
                    }
                }
            }
            if failed > 0 {
                bail!("{failed} cases did not run");
            }
        }
        Command::Join { recordings, out } => {
            for case in cases.iter().filter(|case| wanted(case)) {
                let loaded: Result<Vec<Recording>> = recordings.iter().map(|from| Recording::load(&file(from, case))).collect();
                let Some(mut joined) = loaded.ok().and_then(|loaded| loaded.into_iter().reduce(|first, second| join(case, first, second))) else {
                    println!("{}: was not recorded", case.name);
                    continue;
                };
                let mut hit = HashMap::new();
                for (player, packets) in joined.steps.iter_mut().flat_map(|(_, received)| received) {
                    compare::forget_health(packets, hit.entry(player.clone()).or_default());
                }
                joined.save(&file(out, case))?;
            }
        }
        Command::Compare { reference, recordings, known } => {
            let known = known.as_ref().map(std::fs::read_to_string).transpose()?.unwrap_or_default();
            let known: HashMap<&str, &str> = known.lines().filter_map(|line| line.split_once(": ")).collect();
            let (mut equal, mut listed, mut different) = (0, 0, 0);
            for case in cases.iter().filter(|case| wanted(case)) {
                let reference = Recording::load(&file(reference, case)).unwrap_or_default();
                let found = recordings.iter().filter_map(|from| Recording::load(&file(from, case)).ok());
                let found = found.map(|ours| report(case, &reference, &ours)).min_by_key(Vec::len);
                let found = found.unwrap_or_else(|| vec!["  did not run".to_owned()]);
                match (found.is_empty(), known.get(case.name.as_str())) {
                    (true, None) => equal += 1,
                    (true, Some(_)) => {
                        different += 1;
                        println!("{}: is equal now, take it out of the known differences", case.name);
                    }
                    (false, Some(_)) => listed += 1,
                    (false, None) => {
                        different += 1;
                        println!("{}\n{}", case.name, found.join("\n"));
                    }
                }
            }
            println!("{equal} equal, {listed} with a known difference, {different} to look at");
            if different > 0 {
                std::process::exit(1);
            }
        }
    }
    Ok(())
}

fn join(case: &Case, first: Recording, second: Recording) -> Recording {
    let steps = first.steps.into_iter().zip(second.steps).enumerate().map(|(index, ((what, first), (_, second)))| {
        if !case.compares(index) {
            return (what, Received::new());
        }
        let received = first.into_iter().map(|(player, packets)| {
            let joined = compare::join(&packets, second.get(&player).map_or(&[][..], Vec::as_slice));
            (player, joined)
        });
        (what, received.collect())
    });
    Recording { steps: steps.collect() }
}

fn report(case: &Case, reference: &Recording, ours: &Recording) -> Vec<String> {
    let mut lines = Vec::new();
    if reference.steps.is_empty() {
        lines.push("  has no reference".to_owned());
    }
    let mut views: BTreeMap<&str, (Creatures, Known)> = BTreeMap::new();
    for (index, (what, received)) in reference.steps.iter().enumerate() {
        let Some((_, sent)) = ours.steps.get(index) else {
            lines.push(format!("  {what}: did not run"));
            break;
        };
        if !case.compares(index) {
            for (player, sent) in sent {
                views.entry(player).or_default().1.learn(sent);
            }
            continue;
        }
        for (player, packets) in received {
            let sent = sent.get(player).map_or(&[][..], Vec::as_slice);
            let (creatures, known) = views.entry(player).or_default();
            let found = compare::differences(packets, sent, creatures, known);
            lines.extend(found.iter().map(|line| format!("  {what} [{player}]: {line}")));
        }
    }
    for (player, (creatures, known)) in &mut views {
        lines.extend(known.closing_differences(creatures).iter().map(|line| format!("  at the end [{player}]: {line}")));
    }
    lines
}

struct Runner<'a> {
    address: &'a str,
    server_name: &'a str,
    trace: &'a Path,
    quiet: Duration,
    /// How much of each trace the cases before this one read.
    read: RefCell<HashMap<PathBuf, usize>>,
}

/// Far less than the map around the character.
const SMALLEST_LOGIN: usize = 500;

struct Client {
    connection: Connection,
    openers: Openers,
    trace: PathBuf,
    read: usize,
    /// Bytes received and bytes explained by the trace.
    wire: Vec<u8>,
    traced: usize,
    closed: bool,
}

impl Runner<'_> {
    async fn run(&self, cases: &[Case], index: usize) -> Result<Recording> {
        let case = &cases[index];
        let mut clients: Vec<Client> = Vec::new();
        let mut players: Vec<(u32, &str)> = Vec::new();
        let mut recording = Recording::default();
        let mut entered = Received::new();
        for (number, player) in case.players.iter().enumerate() {
            let (account, id) = case::account_of(cases, index, number);
            players.push((id, &player.name));
            let connection = Connection::login(self.address, self.server_name, &account, case::PASSWORD, &player.name).await?;
            let by_port = self.trace.join(format!("{}.jsonl", connection.port()?));
            // The system may give the same port to two cases.
            let read = self.read.borrow().get(&by_port).copied().unwrap_or(0);
            clients.push(Client { connection, openers: Openers::new(&our_source()), trace: by_port, read, wire: Vec::new(), traced: 0, closed: false });
            let client = &mut clients[number];
            // The character comes from the database first.
            for _ in 0..400 {
                if client.closed || client.wire.len() >= SMALLEST_LOGIN {
                    break;
                }
                client.collect(Duration::from_millis(100)).await?;
            }
            if !client.closed && client.wire.len() < SMALLEST_LOGIN {
                bail!("{} did not enter the game", player.name);
            }
            // The login does more work than a step.
            client.collect(self.quiet * 4).await?;
            let by_name = self.trace.join(format!("{}.jsonl", player.name));
            if by_name.exists() {
                (client.trace, client.read) = (by_name, 0);
            }
            entered.insert(player.name.clone(), client.packets()?);
            if client.closed {
                bail!("{} was disconnected: {:?}", player.name, String::from_utf8_lossy(&client.wire));
            }
        }
        recording.steps.push(("login".into(), entered));
        for step in &case.steps {
            tokio::time::sleep(Duration::from_millis(step.wait)).await;
            let by = step.by.map_or(0, |number| number - 1);
            let payload = match (&step.send, &step.say) {
                (Some(send), None) => {
                    let wires: Vec<&[u8]> = clients.iter().map(|client| client.wire.as_slice()).collect();
                    case::encode(send, |name| find_creature(&wires, name), &players).with_context(|| step.what.clone())?
                }
                (None, Some(text)) => {
                    let mut payload = vec![0x96, 0x01];
                    connection::push_string(&mut payload, text);
                    payload
                }
                (None, None) => Vec::new(),
                _ => bail!("{}: use 'send' or 'say'", step.what),
            };
            if !payload.is_empty() {
                let client = clients.get_mut(by).with_context(|| format!("{}: no such character", step.what))?;
                client.connection.send(&payload).await?;
            }
            let mut received = Received::new();
            for (player, client) in case.players.iter().zip(&mut clients) {
                if step.at_once {
                    continue;
                }
                client.collect(step.quiet.map_or(self.quiet, Duration::from_millis)).await?;
                received.insert(player.name.clone(), client.packets()?);
            }
            recording.steps.push((step.what.clone(), received));
        }
        for client in &mut clients {
            // Logout; the characters leave the way free for the next case.
            let _ = client.connection.send(&[0x14]).await;
            client.collect(self.quiet / 2).await?;
            client.packets()?;
            self.read.borrow_mut().insert(client.trace.clone(), client.read);
        }
        Ok(recording)
    }
}

impl Client {
    async fn collect(&mut self, quiet: Duration) -> Result<()> {
        if !self.closed {
            let (bytes, closed) = self.connection.receive(quiet).await?;
            self.wire.extend(bytes);
            self.closed = closed;
        }
        Ok(())
    }

    /// The new packets of the trace, after checking them against what arrived.
    fn packets(&mut self) -> Result<Vec<Packet>> {
        let mut packets = Vec::new();
        for packet in read_trace(&self.trace, &mut self.read, &mut self.openers)? {
            // The challenge was taken off the wire during the login.
            if packet.opcode() == Some(0x1F) {
                continue;
            }
            let bytes = packet.bytes();
            let arrived = &self.wire[self.traced.min(self.wire.len())..];
            // Some messages do not go through the traced buffer.
            let skip = if arrived.starts_with(&bytes) { 0 } else { arrived.windows(bytes.len()).position(|window| window == bytes).unwrap_or(0) };
            if skip > 0 {
                packets.push(untraced(&arrived[..skip]));
            }
            self.traced += skip + bytes.len();
            packets.push(packet);
        }
        if self.traced < self.wire.len() {
            packets.push(untraced(&self.wire[self.traced..]));
            self.traced = self.wire.len();
        }
        Ok(packets)
    }
}

fn untraced(bytes: &[u8]) -> Packet {
    let field = Field { value: Value::Bytes(bytes.to_vec()), place: "?:0".into() };
    Packet { fields: vec![field], optional: false }
}

/// The id of the creature last introduced with this name: `61 00 [u32 forget][u32 id][u8 type][master?][name]`.
fn find_creature(wires: &[&[u8]], name: &str) -> Option<u32> {
    let mut needle = Vec::new();
    connection::push_string(&mut needle, name);
    wires.iter().find_map(|wire| {
        wire.windows(needle.len()).enumerate().rev().filter(|(_, window)| *window == needle).find_map(|(at, _)| {
            [11, 15].into_iter().find_map(|back| {
                let start = at.checked_sub(back)?;
                (wire[start..].starts_with(&[0x61, 0])).then(|| u32::from_le_bytes([wire[start + 6], wire[start + 7], wire[start + 8], wire[start + 9]]))
            })
        })
    })
}
