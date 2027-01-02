//! One-click encrypted full-project database backups with retention rotation.
//!
//! Format (`reqora-backup-v1`):
//! - header: `magic(8)` | `iterations(u32 LE)` | `salt(16)` | `nonce(12)` | `plaintext_len(u64 LE)`
//! - key: PBKDF2-HMAC-SHA256(password, salt, iterations) -> 32 bytes
//! - cipher: AES-256-GCM with AAD = `magic || iterations || salt || plaintext_len`
//! - body: ciphertext + 16-byte GCM tag over a consistent SQLite snapshot copy.
//!
//! Wrong passwords and bit-flips fail GCM authentication (never return partial
//! data); retention rotation prunes oldest `reqora-backup-*.rkb` files only after
//! a newly written backup has passed a decryption + SQLite integrity check.

use ring::{aead, pbkdf2, rand::{SecureRandom, SystemRandom}};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

pub const MAGIC: &[u8; 8] = b"RQBK001\0";
pub const PBKDF2_ITERATIONS: u32 = 200_000;
pub const HEADER_LEN: usize = 8 + 4 + 16 + 12 + 8;
pub const BACKUP_EXT: &str = "rkb";
pub const DEFAULT_RETENTION: usize = 10;
pub const MIN_PASSWORD_LEN: usize = 6;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupRecord {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub modified_ms: u64,
}

fn derive_key(password: &str, salt: &[u8; 16], iterations: u32) -> [u8; 32] {
    let mut key = [0u8; 32];
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        NonZeroU32::new(iterations).unwrap_or(NonZeroU32::new(1).unwrap()),
        salt,
        password.as_bytes(),
        &mut key,
    );
    key
}

fn aad_for(iterations: u32, salt: &[u8; 16], plain_len: u64) -> Vec<u8> {
    let mut aad = Vec::with_capacity(HEADER_LEN - 12);
    aad.extend_from_slice(MAGIC);
    aad.extend_from_slice(&iterations.to_le_bytes());
    aad.extend_from_slice(salt);
    aad.extend_from_slice(&plain_len.to_le_bytes());
    aad
}

pub fn validate_password(password: &str) -> Result<(), String> {
    if password.len() < MIN_PASSWORD_LEN {
        return Err(format!("备份密码至少 {MIN_PASSWORD_LEN} 个字符"));
    }
    Ok(())
}

pub fn encrypt_backup_bytes(plain: &[u8], password: &str) -> Result<Vec<u8>, String> {
    validate_password(password)?;
    if plain.len() > 2 * 1024 * 1024 * 1024 {
        return Err("数据库过大，无法单文件加密备份".into());
    }
    let rng = SystemRandom::new();
    let mut salt = [0u8; 16];
    let mut nonce_bytes = [0u8; 12];
    rng.fill(&mut salt).map_err(|_| "随机盐生成失败".to_string())?;
    rng.fill(&mut nonce_bytes).map_err(|_| "随机 nonce 生成失败".to_string())?;
    let iterations = PBKDF2_ITERATIONS;
    let key_bytes = derive_key(password, &salt, iterations);
    let unbound = aead::UnboundKey::new(&aead::AES_256_GCM, &key_bytes).map_err(|_| "密钥初始化失败".to_string())?;
    let key = aead::LessSafeKey::new(unbound);
    let nonce = aead::Nonce::assume_unique_for_key(nonce_bytes);
    let plain_len = plain.len() as u64;
    let mut in_out = plain.to_vec();
    key.seal_in_place_append_tag(nonce, aead::Aad::from(aad_for(iterations, &salt, plain_len)), &mut in_out)
        .map_err(|_| "加密备份失败".to_string())?;

    let mut out = Vec::with_capacity(HEADER_LEN + in_out.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&iterations.to_le_bytes());
    out.extend_from_slice(&salt);
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&plain_len.to_le_bytes());
    out.extend_from_slice(&in_out);
    Ok(out)
}

pub fn decrypt_backup_bytes(encrypted: &[u8], password: &str) -> Result<Vec<u8>, String> {
    if encrypted.len() < HEADER_LEN + 16 {
        return Err("备份文件损坏（长度不足）".into());
    }
    if &encrypted[..8] != MAGIC {
        return Err("不是 Reqora 加密备份文件（magic 不匹配）".into());
    }
    let iterations = u32::from_le_bytes(encrypted[8..12].try_into().unwrap());
    if !(10_000..=10_000_000).contains(&iterations) {
        return Err("备份文件迭代次数异常（文件可能已损坏）".into());
    }
    let mut salt = [0u8; 16];
    salt.copy_from_slice(&encrypted[12..28]);
    let mut nonce_bytes = [0u8; 12];
    nonce_bytes.copy_from_slice(&encrypted[28..40]);
    let plain_len = u64::from_le_bytes(encrypted[40..48].try_into().unwrap());
    let body = &encrypted[HEADER_LEN..];
    if plain_len > (body.len() - 16) as u64 || body.len() - 16 != plain_len as usize {
        return Err("备份长度字段与实际内容不符（疑似篡改）".into());
    }
    let key_bytes = derive_key(password, &salt, iterations);
    let unbound = aead::UnboundKey::new(&aead::AES_256_GCM, &key_bytes).map_err(|_| "密钥初始化失败".to_string())?;
    let key = aead::LessSafeKey::new(unbound);
    let nonce = aead::Nonce::assume_unique_for_key(nonce_bytes);
    let aad = aad_for(iterations, &salt, plain_len);
    let mut buf = body.to_vec();
    let plain = key.open_in_place(nonce, aead::Aad::from(aad), &mut buf)
        .map_err(|_| "备份解密失败：密码错误或备份已被篡改".to_string())?;
    Ok(plain.to_vec())
}

fn verify_sqlite_bytes(bytes: &[u8]) -> Result<(), String> {
    let dir = unique_tmp_dir("reqora-bak-verify");
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建临时校验目录失败：{e}"))?;
    let db = dir.join("verify.db");
    let result = (|| {
        std::fs::write(&db, bytes).map_err(|e| format!("写入临时校验库失败：{e}"))?;
        let conn = rusqlite::Connection::open(&db).map_err(|e| format!("备份不是有效 SQLite 数据库：{e}"))?;
        let check: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0)).map_err(|e| format!("SQLite 完整性检查失败：{e}"))?;
        if check != "ok" {
            return Err(format!("SQLite integrity_check 未通过：{check}"));
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

fn unique_tmp_dir(prefix: &str) -> PathBuf {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!("{prefix}-{}-{seq}", std::process::id()))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Read a consistent SQLite snapshot via a read transaction (WAL-safe) into memory.
fn read_consistent_sqlite(db_path: &Path) -> Result<Vec<u8>, String> {
    let src = rusqlite::Connection::open(db_path).map_err(|e| format!("打开当前项目数据库失败：{e}"))?;
    src.busy_timeout(std::time::Duration::from_secs(5)).map_err(|e| format!("设置数据库忙等待失败：{e}"))?;
    let tmp_dir = unique_tmp_dir("reqora-bak-snap");
    std::fs::create_dir_all(&tmp_dir).map_err(|e| format!("创建临时目录失败：{e}"))?;
    let snap_path = tmp_dir.join("snapshot.db");
    let result = (|| {
        let mut dst = rusqlite::Connection::open(&snap_path).map_err(|e| format!("创建快照目标库失败：{e}"))?;
        {
            let backup = rusqlite::backup::Backup::new(&src, &mut dst).map_err(|e| format!("创建在线备份句柄失败：{e}"))?;
            backup.run_to_completion(32, std::time::Duration::from_millis(20), None)
                .map_err(|e| format!("生成一致性快照失败：{e}"))?;
        }
        drop(dst);
        std::fs::read(&snap_path).map_err(|e| format!("读取一致性快照失败：{e}"))
    })();
    let _ = std::fs::remove_dir_all(&tmp_dir);
    result
}

pub fn list_backups(backup_dir: &Path) -> Result<Vec<BackupRecord>, String> {
    if !backup_dir.exists() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in std::fs::read_dir(backup_dir).map_err(|e| format!("读取备份目录失败：{e}"))? {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some(BACKUP_EXT) {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_string) else { continue };
        if !name.starts_with("reqora-backup-") {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() { continue; }
        let modified_ms = meta.modified().ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64).unwrap_or(0);
        out.push(BackupRecord { path, name, size: meta.len(), modified_ms });
    }
    out.sort_by(|a, b| b.modified_ms.cmp(&a.modified_ms).then_with(|| b.name.cmp(&a.name)));
    Ok(out)
}

/// Prune oldest managed backups beyond `retention` (never touches unrelated files).
pub fn rotate_backups(backup_dir: &Path, retention: usize) -> Result<Vec<String>, String> {
    let list = list_backups(backup_dir)?;
    let keep = retention.max(1);
    let mut removed = Vec::new();
    for item in list.into_iter().skip(keep) {
        std::fs::remove_file(&item.path).map_err(|e| format!("删除过期备份 {} 失败：{e}", item.name))?;
        removed.push(item.name);
    }
    Ok(removed)
}

/// Create one encrypted backup of `db_path` into `backup_dir`, verify it can be
/// decrypted and opened by SQLite, then rotate old backups to `retention`.
pub fn create_encrypted_backup(
    db_path: &Path,
    backup_dir: &Path,
    password: &str,
    retention: usize,
) -> Result<(BackupRecord, usize, usize), String> {
    validate_password(password)?;
    if !db_path.is_file() {
        return Err("当前项目数据库文件尚不存在，请先保存数据后再备份".into());
    }
    let plain = read_consistent_sqlite(db_path)?;
    verify_sqlite_bytes(&plain)?;
    std::fs::create_dir_all(backup_dir).map_err(|e| format!("创建备份目录失败：{e}"))?;
    let mut stamp = now_ms();
    // Avoid same-millisecond filename collisions by checking existing files.
    while backup_dir.join(format!("reqora-backup-{stamp}.{BACKUP_EXT}")).exists() {
        stamp += 1;
    }
    let name = format!("reqora-backup-{stamp}.{BACKUP_EXT}");
    let target = backup_dir.join(&name);
    let encrypted = encrypt_backup_bytes(&plain, password)?;
    let tmp_target = backup_dir.join(format!(".{name}.tmp"));
    std::fs::write(&tmp_target, &encrypted).map_err(|e| format!("写入备份临时文件失败：{e}"))?;
    // Re-open from disk and verify decryption before replacing any old backups.
    let written = std::fs::read(&tmp_target).map_err(|e| format!("回读备份失败：{e}"))?;
    let verified = decrypt_backup_bytes(&written, password)?;
    verify_sqlite_bytes(&verified)?;
    std::fs::rename(&tmp_target, &target).map_err(|e| {
        let _ = std::fs::remove_file(&tmp_target);
        format!("原子落盘备份失败：{e}")
    })?;
    let rotated_count = rotate_backups(backup_dir, retention)?.len();
    let size = encrypted.len() as u64;
    Ok((BackupRecord { path: target, name, size, modified_ms: stamp }, (size as usize), rotated_count))
}

/// Decrypt and verify a backup file into a staging directory next to the current
/// database. The caller swaps it in only after `PRAGMA integrity_check` passes.
pub fn verify_and_stage_backup(backup_file: &Path, password: &str, stage_dir: &Path) -> Result<PathBuf, String> {
    let bytes = std::fs::read(backup_file).map_err(|e| format!("读取备份文件失败：{e}"))?;
    let plain = decrypt_backup_bytes(&bytes, password)?;
    verify_sqlite_bytes(&plain)?;
    std::fs::create_dir_all(stage_dir).map_err(|e| format!("创建恢复暂存目录失败：{e}"))?;
    let out_db = stage_dir.join("workspace.db");
    std::fs::write(&out_db, &plain).map_err(|e| format!("写入暂存数据库失败：{e}"))?;
    Ok(out_db)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("reqora-backup-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn seed_db(path: &Path, marker: &str) {
        let conn = rusqlite::Connection::open(path).unwrap();
        conn.execute_batch("CREATE TABLE IF NOT EXISTS sample (id TEXT PRIMARY KEY, v TEXT); DELETE FROM sample;").unwrap();
        conn.execute("INSERT INTO sample VALUES ('m', ?1)", rusqlite::params![marker]).unwrap();
    }

    #[test]
    fn roundtrip_rejects_wrong_password_and_tampering() {
        let plain = b"SQLite format 3\0 some full database payload";
        let enc = encrypt_backup_bytes(plain, "correct-horse-123").unwrap();
        assert_eq!(decrypt_backup_bytes(&enc, "correct-horse-123").unwrap(), plain);
        assert!(decrypt_backup_bytes(&enc, "wrong-password").unwrap_err().contains("密码错误"));
        let mut tampered = enc.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 1;
        assert!(decrypt_backup_bytes(&tampered, "correct-horse-123").is_err());
        let mut bad_header = enc.clone();
        bad_header[0] = b'X';
        assert!(decrypt_backup_bytes(&bad_header, "correct-horse-123").is_err());
        assert!(encrypt_backup_bytes(plain, "123").is_err());
    }

    #[test]
    fn backup_rotation_keeps_configured_count_and_restores_valid_sqlite() {
        let dir = temp_dir("rotation");
        let db = dir.join("workspace.db");
        let bak_dir = dir.join("backups");
        for i in 0..5 {
            seed_db(&db, &format!("version-{i}"));
            let (_rec, _size, _removed) = create_encrypted_backup(&db, &bak_dir, "passw0rd-ok", 3).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
        let list = list_backups(&bak_dir).unwrap();
        assert_eq!(list.len(), 3, "应只保留最近 3 份加密备份");

        let newest = &list[0];
        assert!(newest.name.ends_with(".rkb"));
        let raw = std::fs::read(&newest.path).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("version-4"), "备份落盘不得为明文");
        assert!(decrypt_backup_bytes(&raw, "bad-pass").is_err());

        let stage = dir.join("restored");
        let staged_db = verify_and_stage_backup(&newest.path, "passw0rd-ok", &stage).unwrap();
        let conn = rusqlite::Connection::open(&staged_db).unwrap();
        let v: String = conn.query_row("SELECT v FROM sample WHERE id='m'", [], |r| r.get(0)).unwrap();
        assert_eq!(v, "version-4");

        // Restore staging must NOT leave stray non-backup files for rotation to touch.
        std::fs::write(bak_dir.join("keep-me.txt"), b"unrelated").unwrap();
        rotate_backups(&bak_dir, 1).unwrap();
        assert_eq!(list_backups(&bak_dir).unwrap().len(), 1);
        assert!(bak_dir.join("keep-me.txt").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
