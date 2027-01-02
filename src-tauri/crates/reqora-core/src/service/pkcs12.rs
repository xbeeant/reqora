//! PKCS#12 (PFX / `.p12` / `.pfx`) decoding for client mTLS certificates.
//!
//! Converts a password-protected PFX bundle into a PEM PKCS#8 private key plus
//! PEM X.509 client certificate so the existing rustls/reqwest mTLS path can
//! consume it without changing `AuthSpec` or the HTTP transport.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cbc::Decryptor;
use cbc::cipher::{BlockModeDecrypt, KeyIvInit, block_padding::Pkcs7};
use des::TdesEde3;
use pkcs5::der::asn1::{ContextSpecific, OctetString};
use pkcs5::der::{Decode, Encode};
use pkcs5::pbes2::{PBES2_OID, Parameters as Pbes2Params};
use pkcs12::cms::content_info::ContentInfo;
use pkcs12::cms::encrypted_data::EncryptedData;
use pkcs12::cms::spki::AlgorithmIdentifierOwned;
use pkcs12::kdf::{Pkcs12KeyType, derive_key_utf8};
use pkcs12::pbe_params::{EncryptedPrivateKeyInfo, Pkcs12PbeParams};
use pkcs12::pfx::Pfx;
use pkcs12::safe_bag::SafeContents;
use pkcs12::{
    AuthenticatedSafe, CertBag, PKCS_12_CERT_BAG_OID, PKCS_12_KEY_BAG_OID,
    PKCS_12_PBE_WITH_SHAAND3_KEY_TRIPLE_DES_CBC, PKCS_12_PBE_WITH_SHAAND40_BIT_RC4,
    PKCS_12_PBE_WITH_SHAAND128_BIT_RC2_CBC, PKCS_12_PBE_WITH_SHAAND128_BIT_RC4,
    PKCS_12_PBEWITH_SHAAND40_BIT_RC2_CBC, PKCS_12_PKCS8_KEY_BAG_OID, PKCS_12_X509_CERT_OID,
};
use rc2::Rc2;
use rc4::Rc4;
use rc4::cipher::{KeyInit, StreamCipher};
use ring::hmac;
use sha1::Sha1;
use sha2_11::{Sha256, Sha384, Sha512};

const OID_DATA: &str = "1.2.840.113549.1.7.1";
const OID_ENCRYPTED_DATA: &str = "1.2.840.113549.1.7.6";
const OID_SHA1: &str = "1.3.14.3.2.26";
const OID_SHA256: &str = "2.16.840.1.101.3.4.2.1";
const OID_SHA384: &str = "2.16.840.1.101.3.4.2.2";
const OID_SHA512: &str = "2.16.840.1.101.3.4.2.3";
const OID_LOCAL_KEY_ID: &str = "1.2.840.113549.1.9.21";

const PBE_WRONG_PASSWORD_HINT: &str =
    "PKCS#12 解密失败：口令错误或密文损坏（请确认口令与加密算法是否受支持）";

#[derive(Debug, Clone)]
pub struct Pkcs12Identity {
    pub key_pem: String,
    pub cert_pem: String,
    pub ca_pem: Option<String>,
}

pub fn decode_pkcs12_base64(b64: &str, passphrase: &str) -> Result<Pkcs12Identity, String> {
    let compact: String = b64.chars().filter(|c| !c.is_whitespace()).collect();
    let der_bytes = STANDARD
        .decode(compact.as_bytes())
        .map_err(|_| "PKCS#12 文件不是合法的 base64 编码".to_string())?;
    decode_pkcs12_der(&der_bytes, passphrase)
}

pub fn decode_pkcs12_der(der_bytes: &[u8], passphrase: &str) -> Result<Pkcs12Identity, String> {
    let pfx =
        Pfx::from_der(der_bytes).map_err(|_| "PKCS#12 文件不是有效的 DER/PFX 结构".to_string())?;
    let auth_safe_der = content_info_octets(&pfx.auth_safe)
        .ok_or_else(|| "PKCS#12 authSafe ContentInfo 缺少内容".to_string())?;

    if let Some(mac_data) = &pfx.mac_data {
        verify_mac(&auth_safe_der, mac_data, passphrase)?;
    }

    let content_infos = AuthenticatedSafe::from_der(&auth_safe_der)
        .map_err(|_| "PKCS#12 authSafe 格式无效".to_string())?;

    let mut keys: Vec<(Vec<u8>, Option<Vec<u8>>)> = Vec::new();
    let mut certs: Vec<(Vec<u8>, Option<Vec<u8>>)> = Vec::new();

    for ci in &content_infos {
        let oid = ci.content_type.to_string();
        let safe_der = if oid == OID_DATA {
            content_info_octets(ci).ok_or_else(|| "PKCS#12 data ContentInfo 无效".to_string())?
        } else if oid == OID_ENCRYPTED_DATA {
            let ed = EncryptedData::from_der(&ci.content.to_der().map_err(|_| "序列化失败")?)
                .map_err(|_| "PKCS#12 EncryptedData 格式无效".to_string())?;
            let cipher = ed
                .enc_content_info
                .encrypted_content
                .as_ref()
                .ok_or_else(|| "PKCS#12 EncryptedData 缺少密文".to_string())?;
            pbe_decrypt(
                &ed.enc_content_info.content_enc_alg,
                passphrase,
                cipher.as_bytes(),
            )?
        } else {
            return Err(format!("PKCS#12 包含不支持的 ContentInfo 类型：{oid}"));
        };

        let bags = SafeContents::from_der(&safe_der)
            .map_err(|_| "PKCS#12 SafeContents 格式无效".to_string())?;
        for bag in bags {
            let local_key_id = bag
                .bag_attributes
                .as_ref()
                .and_then(|attrs| attr_local_key_id(attrs, OID_LOCAL_KEY_ID));
            let oid_str = bag.bag_id.to_string();
            if oid_str == PKCS_12_KEY_BAG_OID.to_string() {
                let cs = ContextSpecific::<pkcs5::der::Any>::from_der(&bag.bag_value)
                    .map_err(|_| "PKCS#12 keyBag 中的私钥格式无效".to_string())?;
                let key_der = cs
                    .value
                    .to_der()
                    .map_err(|_| "PKCS#12 keyBag 私钥编码失败".to_string())?;
                if !key_der.starts_with(&[0x30]) {
                    return Err("PKCS#12 keyBag 中的私钥不是 SEQUENCE".into());
                }
                keys.push((key_der, local_key_id));
            } else if oid_str == PKCS_12_PKCS8_KEY_BAG_OID.to_string() {
                let cs = ContextSpecific::<EncryptedPrivateKeyInfo>::from_der(&bag.bag_value)
                    .map_err(|_| "PKCS#12 ShroudedKeyBag 结构无效".to_string())?;
                let encrypted = cs.value;
                let key_der = pbe_decrypt(
                    &encrypted.encryption_algorithm,
                    passphrase,
                    encrypted.encrypted_data.as_bytes(),
                )?;
                if !key_der.starts_with(&[0x30]) {
                    return Err("PKCS#12 解密后的私钥格式无效".into());
                }
                keys.push((key_der, local_key_id));
            } else if oid_str == PKCS_12_CERT_BAG_OID.to_string() {
                let cs = ContextSpecific::<CertBag>::from_der(&bag.bag_value)
                    .map_err(|_| "PKCS#12 certBag 结构无效".to_string())?;
                let cb = cs.value;
                if cb.cert_id == PKCS_12_X509_CERT_OID {
                    certs.push((cb.cert_value.as_bytes().to_vec(), local_key_id));
                }
            }
        }
    }

    let (key_der, key_local_id) = keys
        .first()
        .ok_or_else(|| "PKCS#12 文件中未找到客户端私钥".to_string())?;
    if certs.is_empty() {
        return Err("PKCS#12 文件中未找到客户端证书".into());
    }

    let selected_idx = certs
        .iter()
        .position(|(_, cert_local_id)| {
            key_local_id.is_some() && key_local_id.as_deref() == cert_local_id.as_deref()
        })
        .unwrap_or(0);
    let cert_der = &certs[selected_idx].0;

    let ca_blocks: Vec<String> = certs
        .iter()
        .enumerate()
        .filter(|(idx, _)| *idx != selected_idx)
        .map(|(_, (der, _))| to_pem("CERTIFICATE", der))
        .collect();

    Ok(Pkcs12Identity {
        key_pem: to_pem("PRIVATE KEY", key_der),
        cert_pem: to_pem("CERTIFICATE", cert_der),
        ca_pem: if ca_blocks.is_empty() {
            None
        } else {
            Some(format!("{}\n", ca_blocks.join("\n")))
        },
    })
}

fn content_info_octets(ci: &ContentInfo) -> Option<Vec<u8>> {
    if ci.content_type.to_string() != OID_DATA {
        return None;
    }
    let tlv = ci.content.to_der().ok()?;
    let octets = OctetString::from_der(&tlv).ok()?;
    Some(octets.as_bytes().to_vec())
}

fn attr_local_key_id(
    attrs: &pkcs12::cms::x509_cert::attr::Attributes,
    oid: &str,
) -> Option<Vec<u8>> {
    for attr in attrs.iter() {
        if attr.oid.to_string() == oid {
            for val in attr.values.iter() {
                if let Ok(os) = OctetString::from_der(&val.to_der().ok()?) {
                    return Some(os.as_bytes().to_vec());
                }
            }
        }
    }
    None
}

fn verify_mac(
    auth_safe_der: &[u8],
    mac_data: &pkcs12::MacData,
    passphrase: &str,
) -> Result<(), String> {
    let oid = mac_data.mac.algorithm.oid.to_string();
    let iterations = mac_data.iterations;
    let salt = mac_data.mac_salt.as_bytes();
    let expected = mac_data.mac.digest.as_bytes();

    let (alg, key_len) = match oid.as_str() {
        OID_SHA1 => (hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, 20),
        OID_SHA256 => (hmac::HMAC_SHA256, 32),
        OID_SHA384 => (hmac::HMAC_SHA384, 48),
        OID_SHA512 => (hmac::HMAC_SHA512, 64),
        _ => return Err(format!("PKCS#12 使用了不支持的 MAC 摘要算法：{oid}")),
    };

    let mac_key = match oid.as_str() {
        OID_SHA1 => {
            derive_key_utf8::<Sha1>(passphrase, salt, Pkcs12KeyType::Mac, iterations, key_len)
        }
        OID_SHA256 => {
            derive_key_utf8::<Sha256>(passphrase, salt, Pkcs12KeyType::Mac, iterations, key_len)
        }
        OID_SHA384 => {
            derive_key_utf8::<Sha384>(passphrase, salt, Pkcs12KeyType::Mac, iterations, key_len)
        }
        _ => derive_key_utf8::<Sha512>(passphrase, salt, Pkcs12KeyType::Mac, iterations, key_len),
    }
    .map_err(|_| "PKCS#12 MAC 密钥派生失败".to_string())?;

    let key = hmac::Key::new(alg, &mac_key);
    hmac::verify(&key, auth_safe_der, expected)
        .map_err(|_| "PKCS#12 口令错误或文件已损坏（MAC 校验失败）".to_string())
}

fn pbe_decrypt(
    alg: &AlgorithmIdentifierOwned,
    passphrase: &str,
    ciphertext: &[u8],
) -> Result<Vec<u8>, String> {
    let oid = alg.oid;
    if oid.to_string() == PBES2_OID.to_string() {
        let params_der = alg
            .parameters
            .as_ref()
            .ok_or_else(|| "PKCS#12 PBES2 参数缺失".to_string())?
            .to_der()
            .map_err(|_| "PKCS#12 PBES2 参数无效".to_string())?;
        let params = Pbes2Params::from_der(&params_der)
            .map_err(|_| "PKCS#12 PBES2 参数无法解析".to_string())?;
        return params
            .decrypt(passphrase.as_bytes(), ciphertext)
            .map_err(|_| PBE_WRONG_PASSWORD_HINT.to_string());
    }

    let params_der = alg
        .parameters
        .as_ref()
        .ok_or_else(|| "PKCS#12 PBE 参数缺失".to_string())?
        .to_der()
        .map_err(|_| "PKCS#12 PBE 参数无效".to_string())?;
    let params = Pkcs12PbeParams::from_der(&params_der)
        .map_err(|_| "PKCS#12 PBE 参数无法解析".to_string())?;
    let salt = params.salt.as_bytes();
    let rounds = params.iterations;
    if rounds < 1 {
        return Err("PKCS#12 PBE 迭代次数无效".into());
    }

    let rc4_128 = PKCS_12_PBE_WITH_SHAAND128_BIT_RC4;
    let rc4_40 = PKCS_12_PBE_WITH_SHAAND40_BIT_RC4;
    let rc2_128 = PKCS_12_PBE_WITH_SHAAND128_BIT_RC2_CBC;
    let rc2_40 = PKCS_12_PBEWITH_SHAAND40_BIT_RC2_CBC;
    let tdes = PKCS_12_PBE_WITH_SHAAND3_KEY_TRIPLE_DES_CBC;

    if oid == rc4_128 || oid == rc4_40 {
        let key_len = if oid == rc4_128 { 16 } else { 5 };
        let key = derive_key_utf8::<Sha1>(
            passphrase,
            salt,
            Pkcs12KeyType::EncryptionKey,
            rounds,
            key_len,
        )
        .map_err(|_| PBE_WRONG_PASSWORD_HINT.to_string())?;
        let mut cipher = Rc4::new_from_slice(&key).map_err(|_| "RC4 密钥长度无效".to_string())?;
        let mut buf = ciphertext.to_vec();
        cipher.apply_keystream(&mut buf);
        return Ok(buf);
    }

    if oid == tdes {
        let key =
            derive_key_utf8::<Sha1>(passphrase, salt, Pkcs12KeyType::EncryptionKey, rounds, 24)
                .map_err(|_| PBE_WRONG_PASSWORD_HINT.to_string())?;
        let iv = derive_key_utf8::<Sha1>(passphrase, salt, Pkcs12KeyType::Iv, rounds, 8)
            .map_err(|_| PBE_WRONG_PASSWORD_HINT.to_string())?;
        let buf = ciphertext.to_vec();
        return Decryptor::<TdesEde3>::new_from_slices(&key, &iv)
            .map_err(|_| PBE_WRONG_PASSWORD_HINT.to_string())?
            .decrypt_padded_vec::<Pkcs7>(&buf)
            .map_err(|_| PBE_WRONG_PASSWORD_HINT.into());
    }

    if oid == rc2_128 || oid == rc2_40 {
        let key_len = if oid == rc2_128 { 16 } else { 5 };
        let key = derive_key_utf8::<Sha1>(
            passphrase,
            salt,
            Pkcs12KeyType::EncryptionKey,
            rounds,
            key_len,
        )
        .map_err(|_| PBE_WRONG_PASSWORD_HINT.to_string())?;
        let iv = derive_key_utf8::<Sha1>(passphrase, salt, Pkcs12KeyType::Iv, rounds, 8)
            .map_err(|_| PBE_WRONG_PASSWORD_HINT.to_string())?;
        let buf = ciphertext.to_vec();
        return Decryptor::<Rc2>::new_from_slices(&key, &iv)
            .map_err(|_| PBE_WRONG_PASSWORD_HINT.to_string())?
            .decrypt_padded_vec::<Pkcs7>(&buf)
            .map_err(|_| PBE_WRONG_PASSWORD_HINT.into());
    }

    Err(format!("不支持的 PKCS#12 PBE 加密算法：{oid}"))
}

fn to_pem(label: &str, der: &[u8]) -> String {
    let b64 = STANDARD.encode(der);
    let mut out = format!("-----BEGIN {label}-----\n");
    for chunk in b64.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(chunk).unwrap_or(""));
        out.push('\n');
    }
    out.push_str(&format!("-----END {label}-----\n"));
    out
}
