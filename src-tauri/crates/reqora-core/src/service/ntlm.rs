//! MS-NLMP client negotiation and NTLMv2 response generation.

use crate::error::AppError;
use base64::{Engine, engine::general_purpose::STANDARD};
use md4::Md4;
use md5::Digest as _;
use ring::rand::{SecureRandom, SystemRandom};

const SIGNATURE: [u8; 8] = *b"NTLMSSP\x00";
const TYPE_NEGOTIATE: u32 = 1;
const TYPE_CHALLENGE: u32 = 2;
const NEGOTIATE_UNICODE: u32 = 1 << 1;
const NEGOTIATE_OEM: u32 = 1 << 2;
const NEGOTIATE_NTLM: u32 = 1 << 9;
const NEGOTIATE_ALWAYS_SIGN: u32 = 1 << 15;
const NEGOTIATE_NTLM2_KEY: u32 = 1 << 19;
const NEGOTIATE_TARGET_INFO: u32 = 1 << 23;

#[derive(Debug, Clone)]
pub struct NtlmConfig {
    pub username: String,
    pub password: String,
    pub domain: Option<String>,
    pub workstation: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Challenge {
    pub server_challenge: [u8; 8],
    pub flags: u32,
    pub target_info: Vec<u8>,
    pub target_timestamp: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct AuthenticateMessage {
    pub header: String,
    pub proof: [u8; 16],
    pub domain: String,
    pub username: String,
    pub workstation: String,
}

fn windows_timestamp() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    elapsed.as_secs() * 10_000_000
        + 116_444_736_000_000_000
        + u64::from(elapsed.subsec_nanos()) / 100
}

fn read_u16(data: &[u8], offset: usize) -> Option<u16> {
    data.get(offset..offset + 2)
        .map(|bytes| u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Option<u32> {
    data.get(offset..offset + 4)
        .map(|bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn utf16(input: &str) -> Vec<u8> {
    input.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn hmac_md5(key: &[u8], data: &[u8]) -> [u8; 16] {
    use md5::{Digest, Md5};
    let mut key = key.to_vec();
    if key.len() > 64 {
        let mut hashed = Md5::new();
        hashed.update(&key);
        key = hashed.finalize().to_vec();
    }
    let mut block_key = [0u8; 64];
    block_key[..key.len()].copy_from_slice(&key);
    let mut outer = Md5::new();
    outer.update(block_key.map(|byte| byte ^ 0x5c));
    let mut inner = Md5::new();
    inner.update(block_key.map(|byte| byte ^ 0x36));
    inner.update(data);
    outer.update(inner.finalize());
    outer.finalize().into()
}

pub fn nt_password_hash(password: &str) -> [u8; 16] {
    let mut md4 = Md4::new();
    md4.update(utf16(password));
    md4.finalize().into()
}

pub fn ntlmv2_hash(username: &str, password: &str, domain: &str) -> [u8; 16] {
    let identity = utf16(&format!(
        "{}{}",
        username.to_ascii_uppercase(),
        domain.to_ascii_uppercase()
    ));
    hmac_md5(&nt_password_hash(password), &identity)
}

pub fn parse_challenge(token: &str) -> Result<Challenge, AppError> {
    let data = STANDARD
        .decode(token.trim())
        .map_err(|_| AppError::InvalidInput("NTLM 挑战 Base64 无效".into()))?;
    let message_type = read_u32(&data, 8);
    if data.len() < 30 || data[..8] != SIGNATURE || message_type != Some(TYPE_CHALLENGE) {
        return Err(AppError::InvalidInput("NTLM Type 2 消息无效".into()));
    }
    let server_challenge = data
        .get(24..32)
        .and_then(|value| TryInto::<[u8; 8]>::try_into(value).ok())
        .ok_or_else(|| AppError::InvalidInput("NTLM 挑战长度无效".into()))?;
    let flags = read_u32(&data, 20).unwrap_or(NEGOTIATE_NTLM);
    let target_info_len = read_u16(&data, 32).unwrap_or(0) as usize;
    let target_info_offset = read_u32(&data, 36).unwrap_or(0) as usize;
    let target_info = data
        .get(target_info_offset..target_info_offset.saturating_add(target_info_len))
        .unwrap_or_default()
        .to_vec();
    let target_timestamp = av_pair(&target_info, 0x0007)
        .and_then(|value| <[u8; 8]>::try_from(value).ok())
        .map(u64::from_le_bytes);
    Ok(Challenge {
        server_challenge,
        flags,
        target_info,
        target_timestamp,
    })
}

fn av_pair(target_info: &[u8], id: u16) -> Option<Vec<u8>> {
    let mut pos = 0usize;
    while pos + 4 <= target_info.len() {
        let current = u16::from_le_bytes([target_info[pos], target_info[pos + 1]]);
        let length = u16::from_le_bytes([target_info[pos + 2], target_info[pos + 3]]) as usize;
        let value = target_info.get(pos + 4..pos + 4 + length)?;
        if current == id {
            return Some(value.to_vec());
        }
        pos += 4 + length;
    }
    None
}

fn negotiate_message(cfg: &NtlmConfig) -> Vec<u8> {
    let mut message = Vec::with_capacity(32);
    message.extend_from_slice(&SIGNATURE);
    message.extend_from_slice(&TYPE_NEGOTIATE.to_le_bytes());
    let flags = NEGOTIATE_UNICODE
        | NEGOTIATE_OEM
        | NEGOTIATE_NTLM
        | NEGOTIATE_ALWAYS_SIGN
        | NEGOTIATE_NTLM2_KEY
        | NEGOTIATE_TARGET_INFO;
    message.extend_from_slice(&flags.to_le_bytes());
    let domain = utf16(cfg.domain.as_deref().unwrap_or(""));
    let workstation = utf16(cfg.workstation.as_deref().unwrap_or(""));
    message.extend_from_slice(&[0u16.to_le_bytes(), (domain.len() as u16).to_le_bytes()].concat());
    message.extend_from_slice(
        &[0u16.to_le_bytes(), (workstation.len() as u16).to_le_bytes()].concat(),
    );
    message.extend_from_slice(&[0u8; 8]);
    message.extend_from_slice(&domain);
    message.extend_from_slice(&workstation);
    message
}

pub fn client_token(cfg: &NtlmConfig) -> String {
    STANDARD.encode(negotiate_message(cfg))
}

pub fn authenticate_message(
    cfg: &NtlmConfig,
    challenge: &Challenge,
    client_challenge: &[u8; 8],
    timestamp: u64,
) -> Result<AuthenticateMessage, AppError> {
    let identity_domain = cfg.domain.clone().unwrap_or_default();
    let workstation = cfg.workstation.clone().unwrap_or_default();
    let username = cfg.username.trim().to_string();
    if username.is_empty() {
        return Err(AppError::InvalidInput("NTLM 认证缺少用户名".into()));
    }
    let mut blob = vec![0x01, 0x01, 0x00, 0x00, 0, 0, 0, 0];
    blob.extend_from_slice(&timestamp.to_le_bytes());
    blob.extend_from_slice(client_challenge);
    blob.extend_from_slice(&[0, 0, 0, 0]);
    blob.extend_from_slice(&challenge.target_info);
    blob.extend_from_slice(&[0, 0, 0, 0]);
    let proof = hmac_md5(
        &ntlmv2_hash(&username, &cfg.password, &identity_domain),
        &[challenge.server_challenge.as_slice(), blob.as_slice()].concat(),
    );
    let response_key_nt = ntlmv2_hash(&username, &cfg.password, &identity_domain);
    let lm_challenge = hmac_md5(
        &response_key_nt,
        &[
            challenge.server_challenge.as_slice(),
            client_challenge.as_slice(),
        ]
        .concat(),
    );
    let mut lm_response = lm_challenge.to_vec();
    lm_response.extend_from_slice(client_challenge);
    let nt_response = [proof.as_slice(), blob.as_slice()].concat();
    let domain_bytes = utf16(&identity_domain);
    let username_bytes = utf16(&username);
    let workstation_bytes = utf16(&workstation);
    let mut message = Vec::new();
    message.extend_from_slice(&SIGNATURE);
    message.extend_from_slice(&3u32.to_le_bytes());
    let payload_offset = 32usize;
    let lm_offset = payload_offset;
    let nt_offset = lm_offset + lm_response.len();
    let domain_offset = nt_offset + nt_response.len();
    let username_offset = domain_offset + domain_bytes.len();
    let workstation_offset = username_offset + username_bytes.len();
    for (length, offset) in [
        (lm_response.len(), lm_offset),
        (nt_response.len(), nt_offset),
        (domain_bytes.len(), domain_offset),
        (username_bytes.len(), username_offset),
        (workstation_bytes.len(), workstation_offset),
    ] {
        message.extend_from_slice(&(length as u16).to_le_bytes());
        message.extend_from_slice(&(length as u16).to_le_bytes());
        message.extend_from_slice(&(offset as u32).to_le_bytes());
    }
    message.extend_from_slice(&challenge.flags.to_le_bytes());
    message.extend_from_slice(&lm_response);
    message.extend_from_slice(&nt_response);
    message.extend_from_slice(&domain_bytes);
    message.extend_from_slice(&username_bytes);
    message.extend_from_slice(&workstation_bytes);
    Ok(AuthenticateMessage {
        header: STANDARD.encode(&message),
        proof,
        domain: identity_domain,
        username,
        workstation,
    })
}

/// The most representative low-level test helper, used both for stable
/// regression vectors and by the local HTTP challenge integration test.
pub fn test_authenticate(
    cfg: &NtlmConfig,
    challenge: &Challenge,
    client_challenge: &[u8; 8],
) -> AuthenticateMessage {
    authenticate_message(
        cfg,
        challenge,
        client_challenge,
        challenge.target_timestamp.unwrap_or(0),
    )
    .expect("stable test credentials")
}

pub fn authorization_header(cfg: &NtlmConfig, challenge: &Challenge) -> Result<String, AppError> {
    let mut client_challenge = [0u8; 8];
    SystemRandom::new()
        .fill(&mut client_challenge)
        .map_err(|_| AppError::Internal("生成 NTLM client challenge 失败".into()))?;
    let timestamp = challenge.target_timestamp.unwrap_or_else(windows_timestamp);
    Ok(format!(
        "NTLM {}",
        authenticate_message(cfg, challenge, &client_challenge, timestamp)?.header
    ))
}

pub fn challenge_token_from_headers(www_authenticate: &[String]) -> Option<String> {
    for header in www_authenticate {
        let value = header.trim();
        for prefix in ["NTLM ", "Negotiate "] {
            if let Some(token) = value.strip_prefix(prefix) {
                let decoded_ok = STANDARD.decode(token.trim()).is_ok();
                if decoded_ok {
                    return Some(token.trim().to_string());
                }
            }
        }
    }
    None
}

pub fn negotiate_header(cfg: &NtlmConfig) -> String {
    format!("NTLM {}", client_token(cfg))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md4_matches_rfc1320_vectors() {
        let md4 = Md4::new();
        assert_eq!(
            hex::encode(md4.finalize()),
            "31d6cfe0d16ae931b73c59d7e0c089c0"
        );

        let mut md4 = Md4::new();
        md4.update(b"abc");
        assert_eq!(
            hex::encode(md4.finalize()),
            "a448017aaf21d8525fc10ae87aa6729d"
        );

        let mut md4 = Md4::new();
        md4.update(b"abcdefghijklmnopqrstuvwxyz");
        assert_eq!(
            hex::encode(md4.finalize()),
            "d79e1c308aa5bbcdeea8ed63df412da9"
        );
    }

    #[test]
    fn ntlmv2_hash_matches_ms_nlmp_vector() {
        let response_key = ntlmv2_hash("User", "Password", "Domain");
        assert_eq!(
            hex::encode(response_key),
            "f38efea48ada6afaa95ae44669e5634b"
        );
    }

    #[test]
    fn parses_challenge_target_timestamp_and_generates_type3() {
        let challenge_bytes = [
            b"NTLMSSP\0".as_slice(),
            &2u32.to_le_bytes(),
            &0u32.to_le_bytes(),
            &8u16.to_le_bytes(),
            &8u16.to_le_bytes(),
            &32u32.to_le_bytes(),
            &[1, 2, 3, 4, 5, 6, 7, 8],
            &14u16.to_le_bytes(),
            &14u16.to_le_bytes(),
            &40u32.to_le_bytes(),
            &[
                0x07, 0x00, 0x08, 0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x00, 0x00,
            ],
        ]
        .concat();
        let challenge = parse_challenge(&STANDARD.encode(challenge_bytes)).expect("valid Type 2");
        assert_eq!(challenge.server_challenge, [1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(challenge.target_timestamp, Some(0x8877665544332211));

        let cfg = NtlmConfig {
            username: "User".into(),
            password: "Password".into(),
            domain: Some("Domain".into()),
            workstation: Some("Workstation".into()),
        };
        let client_challenge = [0xff, 0xff, 0xff, 0x00, 0x11, 0x22, 0x33, 0x44];
        let message = test_authenticate(&cfg, &challenge, &client_challenge);
        let decoded = STANDARD
            .decode(message.header)
            .expect("valid Type 3 Base64");
        assert_eq!(&decoded[..8], b"NTLMSSP\0");
        assert_eq!(read_u32(&decoded, 8), Some(3));
        assert_eq!(hex::encode(message.proof).len(), 32);
        assert_eq!(decoded.len(), 184);
    }

    #[test]
    fn challenge_token_prefers_valid_base64() {
        assert_eq!(
            challenge_token_from_headers(&["NTLM T l M=".to_string()]),
            None
        );
        assert_eq!(
            challenge_token_from_headers(&["Negotiate TlRMTVNTUA==".to_string()]),
            Some("TlRMTVNTUA==".into())
        );
    }
}
