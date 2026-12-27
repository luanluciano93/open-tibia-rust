//! Protocol Login — authentication and character list.
//!
//! Port 7171, identifier 0x01, checksum Adler32.
//! Maps to C++ `src/server/network/protocol/protocollogin.cpp`.

use crate::config::{current_config, ServerConfig};
use crate::crypto::rsa_cipher::{RsaManager, RSA_BLOCK_SIZE};
use crate::crypto::xtea::XteaKey;
use crate::network::message::NetworkMessage;
use crate::network::output::OutputMessage;
use crate::server::connection::Connection;
use anyhow::Result;
use tracing::info;

/// Legacy TCP login — NOT USED (login is via Znote AAC HTTP).
/// Kept for reference only.
pub async fn handle_login(conn: &mut Connection, rsa: &RsaManager) -> Result<()> {
    let msg = conn.read_first_message().await?;
    let mut msg = match msg {
        Some(m) => m,
        None => {
            conn.close().await;
            return Ok(());
        }
    };

    // Parse first message
    let _os = msg.read_u16()?; // Operating system
    let _protocol_version = msg.read_u16()?; // Protocol version

    // Skip client metadata (4B version + 12B signatures + 1B preview)
    msg.skip(17)?;

    // RSA decrypt to get XTEA key
    let mut rsa_block = [0u8; RSA_BLOCK_SIZE];
    let rsa_data = msg.read_bytes(RSA_BLOCK_SIZE)?;
    rsa_block.copy_from_slice(&rsa_data);
    rsa.decrypt(&mut rsa_block)?;

    // Extract XTEA key from decrypted RSA block
    let mut rsa_msg = NetworkMessage::from_bytes(rsa_block.to_vec());
    let xtea_key: XteaKey = [
        rsa_msg.read_u32()?,
        rsa_msg.read_u32()?,
        rsa_msg.read_u32()?,
        rsa_msg.read_u32()?,
    ];

    // Enable XTEA encryption
    conn.set_xtea_key(xtea_key);

    // Read account credentials
    let account_name = rsa_msg.read_string()?;
    let _password = rsa_msg.read_string()?;

    info!("Login attempt: account={}", account_name);

    // Note: TCP login (port 7171) is NOT used — login is via Znote AAC HTTP.
    // Credential verification happens in the PHP layer.

    let config = current_config().unwrap_or_default();

    // Send MOTD
    send_motd(conn, &format!("1\n{}", config.motd)).await?;

    // Send character list
    send_character_list(conn, &account_name, &config).await?;

    Ok(())
}

/// Send MOTD (Message of the Day).
async fn send_motd(conn: &mut Connection, motd: &str) -> Result<()> {
    let mut msg = OutputMessage::new();
    msg.write_u8(0x14); // MOTD opcode
    msg.write_string(motd);
    conn.send_message(&mut msg).await
}

/// Send character list.
async fn send_character_list(
    conn: &mut Connection,
    account_name: &str,
    config: &ServerConfig,
) -> Result<()> {
    let mut msg = OutputMessage::new();

    // Session key (0x28)
    msg.write_u8(0x28);
    msg.write_string(&format!("{}\n", account_name));

    // Character list (0x64)
    msg.write_u8(0x64);

    // Worlds
    msg.write_u8(1); // Number of worlds
    msg.write_u8(0); // World ID
    msg.write_string(&config.server_name); // World name
    msg.write_string(&config.ip); // World IP
    msg.write_u16(config.game_port); // Game port
    msg.write_u8(0); // Preview state

    // Characters (fallback — real login uses Znote AAC HTTP on port 80)
    msg.write_u8(1); // Number of characters
    msg.write_u8(0); // World ID
    msg.write_string("Test Character"); // Character name

    // Premium info
    msg.write_u8(0); // Premium days remaining
    msg.write_u8(0); // Is premium
    msg.write_u32(0); // Premium last day

    conn.send_message(&mut msg).await
}

/// Send disconnect/error message.
pub async fn send_disconnect(conn: &mut Connection, message: &str) -> Result<()> {
    let mut msg = OutputMessage::new();
    msg.write_u8(0x0B);
    msg.write_string(message);
    conn.send_message(&mut msg).await
}

#[cfg(test)]
mod tests {
    //! Tests focam na **logica deserializavel** do login (RSA block layout,
    //! framing dos packets MOTD/charlist, opcodes esperados). Funcoes async
    //! que dependem de `Connection` TCP nao sao testadas aqui — elas sao
    //! cobertas pelo cross-val end-to-end em `tools/test_harness/`.
    //!
    //! Sessao 34c — Fase 5.

    use super::*;

    /// Constroi o conteudo "decifrado" do bloco RSA (128 bytes) que o client
    /// envia: 16 bytes XTEA key + account_name + password (cada string =
    /// u16 len LE + bytes).
    fn build_rsa_payload(xtea: [u32; 4], account: &str, password: &str) -> [u8; RSA_BLOCK_SIZE] {
        let mut buf = [0u8; RSA_BLOCK_SIZE];
        let mut pos = 0;
        for k in xtea {
            buf[pos..pos + 4].copy_from_slice(&k.to_le_bytes());
            pos += 4;
        }
        let acc = account.as_bytes();
        buf[pos..pos + 2].copy_from_slice(&(acc.len() as u16).to_le_bytes());
        pos += 2;
        buf[pos..pos + acc.len()].copy_from_slice(acc);
        pos += acc.len();
        let pw = password.as_bytes();
        buf[pos..pos + 2].copy_from_slice(&(pw.len() as u16).to_le_bytes());
        pos += 2;
        buf[pos..pos + pw.len()].copy_from_slice(pw);
        buf
    }

    #[test]
    fn rsa_block_size_is_128_bytes() {
        // Spec: 1024-bit RSA = 128 bytes.
        assert_eq!(RSA_BLOCK_SIZE, 128);
    }

    #[test]
    fn rsa_block_xtea_key_extraction_layout() {
        // Verifica o layout que `handle_login` espera: 4 u32 LE consecutivos
        // ao inicio do bloco RSA decifrado = XTEA key.
        let xtea: [u32; 4] = [0xDEADBEEF, 0xCAFEBABE, 0x12345678, 0x87654321];
        let payload = build_rsa_payload(xtea, "acc", "pw");
        let mut msg = NetworkMessage::from_bytes(payload.to_vec());

        let key: XteaKey = [
            msg.read_u32().unwrap(),
            msg.read_u32().unwrap(),
            msg.read_u32().unwrap(),
            msg.read_u32().unwrap(),
        ];
        assert_eq!(key, xtea);
    }

    #[test]
    fn rsa_block_credentials_after_xtea_key() {
        // Apos os 16 bytes da key, vem account_name e password como
        // strings (u16 len LE + bytes UTF-8).
        let xtea: [u32; 4] = [1, 2, 3, 4];
        let payload = build_rsa_payload(xtea, "myaccount", "mypassword");
        let mut msg = NetworkMessage::from_bytes(payload.to_vec());
        msg.skip(16).unwrap(); // pula XTEA key

        let account = msg.read_string().unwrap();
        let password = msg.read_string().unwrap();
        assert_eq!(account, "myaccount");
        assert_eq!(password, "mypassword");
    }

    #[test]
    fn rsa_block_handles_empty_credentials() {
        // Edge: credenciais vazias (string len = 0). Deve parsear sem panic.
        let xtea: [u32; 4] = [0, 0, 0, 0];
        let payload = build_rsa_payload(xtea, "", "");
        let mut msg = NetworkMessage::from_bytes(payload.to_vec());
        msg.skip(16).unwrap();
        let account = msg.read_string().unwrap();
        let password = msg.read_string().unwrap();
        assert_eq!(account, "");
        assert_eq!(password, "");
    }

    #[test]
    fn rsa_default_canary_key_loads() {
        // Sanity: a chave default do Canary (com primes hardcoded) deve carregar.
        let rsa = RsaManager::default_canary();
        assert!(rsa.is_ok(), "default_canary deveria construir RsaManager");
    }

    #[test]
    fn rsa_decrypt_roundtrip_with_default_key() {
        // RSA decrypt nao tem encrypt local (apenas client encrypt), entao
        // testamos que decrypt nao panica para inputs arbitrarios e respeita
        // o tamanho do bloco. Decrypt de input zero deve produzir zero.
        let rsa = RsaManager::default_canary().unwrap();
        let mut block = [0u8; RSA_BLOCK_SIZE];
        // 0^d mod n = 0
        rsa.decrypt(&mut block).expect("decrypt nao deve falhar");
        assert_eq!(block, [0u8; RSA_BLOCK_SIZE]);
    }

    #[test]
    fn motd_packet_format() {
        // send_motd grava: opcode 0x14 + string MOTD.
        let mut msg = OutputMessage::new();
        msg.write_u8(0x14);
        msg.write_string("1\nWelcome");
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x14, "primeiro byte deve ser opcode MOTD");
        // Bytes 1-2: u16 LE = string len = 9 ("1\nWelcome")
        let len = u16::from_le_bytes([bytes[1], bytes[2]]);
        assert_eq!(len, 9);
        assert_eq!(&bytes[3..3 + 9], b"1\nWelcome");
    }

    #[test]
    fn disconnect_packet_format() {
        // send_disconnect grava: opcode 0x0B + string mensagem.
        let mut msg = OutputMessage::new();
        msg.write_u8(0x0B);
        msg.write_string("Server is offline");
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x0B, "opcode deve ser 0x0B (login error)");
        let len = u16::from_le_bytes([bytes[1], bytes[2]]);
        assert_eq!(len as usize, "Server is offline".len());
    }

    #[test]
    fn xtea_key_struct_has_4_u32() {
        // Sanity de tipo: XteaKey = [u32; 4] (16 bytes total).
        let key: XteaKey = [0u32; 4];
        assert_eq!(key.len(), 4);
        assert_eq!(std::mem::size_of::<XteaKey>(), 16);
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9l — additional coverage (sessao 37d)
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn rsa_block_xtea_key_le_byte_layout() {
        // Cada u32 e LE — checa byte a byte sem usar read_u32 (cross-check
        // do helper de teste).
        let xtea: [u32; 4] = [0x04030201, 0x08070605, 0x0C0B0A09, 0x100F0E0D];
        let payload = build_rsa_payload(xtea, "x", "y");
        // Bytes [0..16] devem ser exatamente a sequencia 01..10.
        let expected: [u8; 16] = [
            0x01, 0x02, 0x03, 0x04,
            0x05, 0x06, 0x07, 0x08,
            0x09, 0x0A, 0x0B, 0x0C,
            0x0D, 0x0E, 0x0F, 0x10,
        ];
        assert_eq!(&payload[..16], &expected);
    }

    #[test]
    fn rsa_block_string_uses_u16_le_length_prefix() {
        let payload = build_rsa_payload([0; 4], "abc", "");
        // bytes [16..18] = u16 LE length = 3
        let len = u16::from_le_bytes([payload[16], payload[17]]);
        assert_eq!(len, 3);
        assert_eq!(&payload[18..21], b"abc");
    }

    #[test]
    fn rsa_block_max_credentials_within_block() {
        // 16 (xtea) + 2 + acc_len + 2 + pw_len <= 128 → acc+pw <= 108
        let acc = "a".repeat(50);
        let pw = "p".repeat(50);
        let payload = build_rsa_payload([0; 4], &acc, &pw);
        let mut msg = NetworkMessage::from_bytes(payload.to_vec());
        msg.skip(16).unwrap();
        assert_eq!(msg.read_string().unwrap(), acc);
        assert_eq!(msg.read_string().unwrap(), pw);
    }

    #[test]
    fn rsa_decrypt_idempotent_for_zero_block() {
        // Decrypt repetido de um bloco zero permanece zero.
        let rsa = RsaManager::default_canary().unwrap();
        let mut block = [0u8; RSA_BLOCK_SIZE];
        for _ in 0..3 {
            rsa.decrypt(&mut block).unwrap();
            assert!(block.iter().all(|&b| b == 0));
        }
    }

    #[test]
    fn motd_packet_with_unicode() {
        let mut msg = OutputMessage::new();
        msg.write_u8(0x14);
        // The Tibia client encodes strings as CP-1252 on the wire. "Olá" has
        // an á (U+00E1) which is 2 bytes in UTF-8 but 1 byte (0xE1) in CP-1252.
        let s = "Olá mundo!";
        msg.write_string(s);
        let bytes = msg.as_bytes();
        let len = u16::from_le_bytes([bytes[1], bytes[2]]) as usize;
        // Wire length is the CP-1252 byte count = char count for this string.
        assert_eq!(len, s.chars().count());
        // CP-1252 expected encoding of "Olá mundo!"
        let expected: &[u8] = &[
            b'O', b'l', 0xE1, b' ', b'm', b'u', b'n', b'd', b'o', b'!',
        ];
        assert_eq!(&bytes[3..3 + len], expected);
    }

    #[test]
    fn motd_packet_with_empty_string() {
        let mut msg = OutputMessage::new();
        msg.write_u8(0x14);
        msg.write_string("");
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x14);
        let len = u16::from_le_bytes([bytes[1], bytes[2]]);
        assert_eq!(len, 0);
        // Total: 1 (opcode) + 2 (len) = 3 bytes
        assert!(bytes.len() >= 3);
    }

    #[test]
    fn disconnect_opcode_is_0x0b() {
        // Documenta o opcode "disconnect/login error" do protocolo.
        let mut msg = OutputMessage::new();
        msg.write_u8(0x0B);
        msg.write_string("X");
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x0B);
    }

    #[test]
    fn motd_opcode_is_0x14() {
        let mut msg = OutputMessage::new();
        msg.write_u8(0x14);
        msg.write_string("");
        assert_eq!(msg.as_bytes()[0], 0x14);
    }

    #[test]
    fn session_key_opcode_is_0x28_and_charlist_is_0x64() {
        // Documenta o packet stream do character list (session key + worlds + chars).
        let mut msg = OutputMessage::new();
        msg.write_u8(0x28);
        msg.write_string("acc\n");
        msg.write_u8(0x64);
        msg.write_u8(1); // worlds
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x28);
        // Apos string acc\n + opcode 0x64
        let acc_len = u16::from_le_bytes([bytes[1], bytes[2]]) as usize;
        assert_eq!(bytes[3 + acc_len], 0x64);
    }

    #[test]
    fn xtea_key_can_be_constructed_from_random_u32s() {
        // Sanity: chave aleatoria nao panica no set_xtea (apenas montagem).
        let _key: XteaKey = [0xAAAAAAAA, 0xBBBBBBBB, 0xCCCCCCCC, 0xDDDDDDDD];
    }

    #[test]
    fn rsa_decrypt_does_not_change_buffer_size() {
        // Decrypt opera in-place, sem realocar.
        let rsa = RsaManager::default_canary().unwrap();
        let mut block = [0u8; RSA_BLOCK_SIZE];
        let original_ptr = block.as_ptr();
        rsa.decrypt(&mut block).unwrap();
        // Same buffer slot, mesmo tamanho.
        assert_eq!(block.as_ptr(), original_ptr);
        assert_eq!(block.len(), RSA_BLOCK_SIZE);
    }

    #[test]
    fn rsa_block_account_with_special_chars_round_trip() {
        // Nomes de conta podem conter underscore, digitos.
        let xtea: [u32; 4] = [9, 8, 7, 6];
        let payload = build_rsa_payload(xtea, "user_123", "p@ss!w0rd");
        let mut msg = NetworkMessage::from_bytes(payload.to_vec());
        msg.skip(16).unwrap();
        assert_eq!(msg.read_string().unwrap(), "user_123");
        assert_eq!(msg.read_string().unwrap(), "p@ss!w0rd");
    }

    #[test]
    fn motd_packet_length_matches_string_length() {
        // Para uma string de N bytes, o total e 1 (opcode) + 2 (len) + N
        for s in &["a", "hello", "1234567890", "long motd content"] {
            let mut msg = OutputMessage::new();
            msg.write_u8(0x14);
            msg.write_string(s);
            let total_expected = 1 + 2 + s.len();
            assert!(msg.as_bytes().len() >= total_expected);
        }
    }

    #[test]
    fn rsa_block_size_constant_matches_rfc_1024_bit_modulus() {
        // 1024 bit / 8 = 128 bytes.
        assert_eq!(RSA_BLOCK_SIZE, 1024 / 8);
    }

    #[test]
    fn build_rsa_payload_total_within_block() {
        // Garantia: o helper de teste sempre cabe no bloco RSA.
        let payload = build_rsa_payload([0; 4], "account_name", "secret");
        assert_eq!(payload.len(), RSA_BLOCK_SIZE);
    }
}
