//! The client side of a game connection: login, frames, encryption and compression.

use std::io::Read;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use num_bigint::BigUint;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::{timeout, timeout_at, Instant};

const CLIENT_VERSION: u16 = 1530;
/// The key pair that every open server ships in `key.pem`.
const RSA_P: &str = "14299623962416399520070177382898895550795403345466153217470516082934737582776038882967213386204600674145392845853859217990626450972452084065728686565928113";
const RSA_Q: &str = "7630979195970404721891201847792002125535401292779123937207447574596692788513647179235335529307251350570728407373705564708871762033017096809910315212884101";

pub struct Connection {
    stream: TcpStream,
    key: [u32; 4],
    sequence: u32,
}

impl Connection {
    /// Enters the game with the password of the account (`authType = "password"`).
    pub async fn login(address: &str, server_name: &str, account: &str, password: &str, character: &str) -> Result<Self> {
        let mut stream = TcpStream::connect(address).await.with_context(|| format!("connect to {address}"))?;
        stream.set_nodelay(true)?;
        stream.write_all(format!("{server_name}\n").as_bytes()).await?;
        let challenge = timeout(Duration::from_secs(10), read_frame(&mut stream)).await.context("no challenge")??.1;
        // Padding size, opcode 0x1F, u32 time, u8 random.
        if challenge.len() < 7 || challenge[1] != 0x1F {
            bail!("unexpected challenge {challenge:02x?}");
        }
        let key: [u32; 4] = rand::random();
        let mut block = vec![0];
        key.iter().for_each(|part| block.extend(part.to_le_bytes()));
        block.push(0); // Not a game master client.
        push_string(&mut block, &format!("{account}\n{password}"));
        push_string(&mut block, character);
        block.extend(&challenge[2..7]);
        block.resize(128, 0);

        let mut login = vec![0x0A];
        login.extend(2u16.to_le_bytes()); // Windows.
        login.extend(CLIENT_VERSION.to_le_bytes());
        login.extend(u32::from(CLIENT_VERSION).to_le_bytes());
        push_string(&mut login, "15.30");
        push_string(&mut login, ""); // Asset hash.
        login.push(0); // Preview state.
        login.extend(rsa_encrypt(&block));
        let body = pad(&login);
        let checksum = adler32(&body);
        write_frame(&mut stream, checksum, &body).await?;
        Ok(Self { stream, key, sequence: 0 })
    }

    /// Our side of the connection, which the Rust server uses to name the trace.
    pub fn port(&self) -> Result<u16> {
        Ok(self.stream.local_addr()?.port())
    }

    pub async fn send(&mut self, payload: &[u8]) -> Result<()> {
        let mut body = pad(payload);
        xtea(&mut body, &self.key, true);
        self.sequence += 1;
        write_frame(&mut self.stream, self.sequence, &body).await
    }

    /// What arrives until nothing comes for `quiet`, and whether the server closed the connection.
    pub async fn receive(&mut self, quiet: Duration) -> Result<(Vec<u8>, bool)> {
        let limit = Instant::now() + quiet * 12;
        let mut received = Vec::new();
        loop {
            let deadline = (Instant::now() + quiet).min(limit);
            let (sequence, mut body) = match timeout_at(deadline, read_frame(&mut self.stream)).await {
                Err(_) => return Ok((received, false)),
                Ok(Err(_)) => return Ok((received, true)),
                Ok(Ok(frame)) => frame,
            };
            xtea(&mut body, &self.key, false);
            let end = body.len() - usize::from(body[0]);
            let payload = &body[1..end];
            if sequence & 0x8000_0000 != 0 {
                flate2::read::DeflateDecoder::new(payload).read_to_end(&mut received).context("inflate")?;
            } else {
                received.extend(payload);
            }
        }
    }
}

/// `[u16 blocks of 8][u32 checksum or sequence][body]`
async fn read_frame(stream: &mut TcpStream) -> Result<(u32, Vec<u8>)> {
    let blocks = stream.read_u16_le().await?;
    let sequence = stream.read_u32_le().await?;
    let mut body = vec![0; usize::from(blocks) * 8];
    stream.read_exact(&mut body).await?;
    Ok((sequence, body))
}

async fn write_frame(stream: &mut TcpStream, sequence: u32, body: &[u8]) -> Result<()> {
    let mut frame = ((body.len() / 8) as u16).to_le_bytes().to_vec();
    frame.extend(sequence.to_le_bytes());
    frame.extend(body);
    Ok(stream.write_all(&frame).await?)
}

/// `[u8 padding size][payload][padding]`, a multiple of 8.
fn pad(payload: &[u8]) -> Vec<u8> {
    let padding = (8 - (payload.len() + 1) % 8) % 8;
    let mut body = vec![padding as u8];
    body.extend(payload);
    body.resize(body.len() + padding, 0);
    body
}

pub fn push_string(bytes: &mut Vec<u8>, text: &str) {
    bytes.extend((text.len() as u16).to_le_bytes());
    bytes.extend(text.as_bytes());
}

fn rsa_encrypt(block: &[u8]) -> Vec<u8> {
    let prime = |text: &str| text.parse::<BigUint>().expect("RSA prime");
    let encrypted = BigUint::from_bytes_be(block).modpow(&BigUint::from(65537u32), &(prime(RSA_P) * prime(RSA_Q))).to_bytes_be();
    let mut out = vec![0; 128 - encrypted.len()];
    out.extend(encrypted);
    out
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn xtea(data: &mut [u8], key: &[u32; 4], encrypt: bool) {
    const DELTA: u32 = 0x61C8_8647;
    for block in data.chunks_exact_mut(8) {
        let mut v0 = u32::from_le_bytes(block[..4].try_into().unwrap());
        let mut v1 = u32::from_le_bytes(block[4..].try_into().unwrap());
        let mix = |v: u32| ((v << 4) ^ (v >> 5)).wrapping_add(v);
        let mut sum = if encrypt { 0u32 } else { 0u32.wrapping_sub(DELTA.wrapping_mul(32)) };
        for _ in 0..32 {
            if encrypt {
                v0 = v0.wrapping_add(mix(v1) ^ sum.wrapping_add(key[(sum & 3) as usize]));
                sum = sum.wrapping_sub(DELTA);
                v1 = v1.wrapping_add(mix(v0) ^ sum.wrapping_add(key[(sum >> 11 & 3) as usize]));
            } else {
                v1 = v1.wrapping_sub(mix(v0) ^ sum.wrapping_add(key[(sum >> 11 & 3) as usize]));
                sum = sum.wrapping_add(DELTA);
                v0 = v0.wrapping_sub(mix(v1) ^ sum.wrapping_add(key[(sum & 3) as usize]));
            }
        }
        block[..4].copy_from_slice(&v0.to_le_bytes());
        block[4..].copy_from_slice(&v1.to_le_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xtea_undoes_itself() {
        let key = [1, 2, 3, 0xFFFF_FFFF];
        let mut data = *b"sixteen bytes!!!";
        xtea(&mut data, &key, true);
        assert_ne!(&data, b"sixteen bytes!!!");
        xtea(&mut data, &key, false);
        assert_eq!(&data, b"sixteen bytes!!!");
    }

    #[test]
    fn padding_fills_the_last_block() {
        assert_eq!(pad(&[9; 7]), [0, 9, 9, 9, 9, 9, 9, 9]);
        assert_eq!(pad(&[9; 8]).len(), 16);
        assert_eq!(pad(&[9; 8])[0], 7);
    }
}
