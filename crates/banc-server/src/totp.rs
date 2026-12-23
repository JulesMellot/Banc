//! Second factor of the admins: one-time codes (RFC 6238, SHA-1, 6 digits,
//! 30 seconds, what every authenticator application supports) and recovery
//! codes.
//!
//! No secret or code goes into a log, an event or an error.

use ring::hmac;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::json;

use crate::auth::{self, AuthError};
use crate::store::{log_event, Actor, Result};

/// 160 bits, the length RFC 4226 recommends.
pub const SECRET_LEN: usize = 20;
const STEP_SECS: i64 = 30;
/// Steps accepted before and after the current one, for clocks that drift.
const DRIFT_STEPS: i64 = 1;
const DIGITS: usize = 6;
pub const RECOVERY_CODES: usize = 10;

/// The code of a 30-second step.
fn code_at(secret: &[u8], step: i64) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, secret);
    let tag = hmac::sign(&key, &step.to_be_bytes());
    let tag = tag.as_ref();
    // Dynamic truncation, RFC 4226 section 5.3.
    let offset = usize::from(tag.last().copied().unwrap_or(0) & 0x0f);
    let number = tag
        .iter()
        .skip(offset)
        .take(4)
        .fold(0_u32, |number, byte| (number << 8) | u32::from(*byte));
    format!("{:06}", (number & 0x7fff_ffff) % 1_000_000)
}

/// The step a code belongs to, among those still acceptable. Every
/// candidate is compared, in constant time (`blake3::Hash`).
fn matching_step(secret: &[u8], code: &str, last_step: i64, now: i64) -> Option<i64> {
    let given = blake3::hash(code.as_bytes());
    let current = now.div_euclid(STEP_SECS);
    let mut found = None;
    for step in current - DRIFT_STEPS..=current + DRIFT_STEPS {
        let same = given == blake3::hash(code_at(secret, step).as_bytes());
        if same && step > last_step {
            found = Some(step);
        }
    }
    found
}

/// A code as typed, without the spaces and dashes that make it readable.
fn clean(code: &str) -> String {
    code.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .take(64)
        .collect::<String>()
        .to_ascii_lowercase()
}

/// The secret as text, to type into an authenticator application.
pub fn secret_text(secret: &[u8]) -> String {
    data_encoding::BASE32_NOPAD.encode(secret)
}

/// The link an authenticator application opens.
pub fn uri(secret: &[u8], admin: &str) -> String {
    let mut label = String::new();
    for byte in admin.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            label.push(char::from(byte));
        } else {
            label.push_str(&format!("%{byte:02X}"));
        }
    }
    let secret = secret_text(secret);
    format!("otpauth://totp/Banc:{label}?secret={secret}&issuer=Banc")
}

/// 80 random bits, as four groups of four characters.
fn recovery_code() -> Result<String, AuthError> {
    let bytes: [u8; 10] = auth::random_bytes()?;
    let text = data_encoding::BASE32_NOPAD
        .encode(&bytes)
        .to_ascii_lowercase();
    let mut code = String::new();
    for (i, c) in text.chars().enumerate() {
        if i > 0 && i % 4 == 0 {
            code.push('-');
        }
        code.push(c);
    }
    Ok(code)
}

/// A new set of recovery codes, shown once.
pub fn new_recovery_codes() -> Result<Vec<String>, AuthError> {
    (0..RECOVERY_CODES).map(|_| recovery_code()).collect()
}

// ---------------------------------------------------------------- database

pub fn enabled(db: &Connection, admin: i64) -> Result<bool> {
    let query = "SELECT count(*) FROM admin_totp WHERE admin_id = ?1 AND enabled_at IS NOT NULL";
    Ok(db.query_row(query, [admin], |row| row.get::<_, i64>(0))? > 0)
}

pub fn recovery_codes_left(db: &Connection, admin: i64) -> Result<i64> {
    let query = "SELECT count(*) FROM admin_recovery_codes WHERE admin_id = ?1";
    Ok(db.query_row(query, [admin], |row| row.get(0))?)
}

/// Keeps a secret that waits for its first code, in place of the previous
/// one. `false` when the second factor is already on.
pub fn start(db: &Connection, admin: i64, secret: &[u8; SECRET_LEN]) -> Result<bool> {
    let changed = db.execute(
        "INSERT INTO admin_totp (admin_id, secret) VALUES (?1, ?2)
         ON CONFLICT (admin_id) DO UPDATE SET secret = ?2, last_step = 0
         WHERE enabled_at IS NULL",
        params![admin, secret],
    )?;
    Ok(changed > 0)
}

/// Turns the second factor on, if the code proves that the application holds
/// the waiting secret. That code cannot sign in afterwards.
pub fn enable(
    db: &mut Connection,
    admin: i64,
    code: &str,
    recovery: &[String],
    now: i64,
) -> Result<bool> {
    let tx = db.transaction()?;
    let secret: Option<Vec<u8>> = tx
        .query_row(
            "SELECT secret FROM admin_totp WHERE admin_id = ?1 AND enabled_at IS NULL",
            [admin],
            |row| row.get(0),
        )
        .optional()?;
    let step = secret.and_then(|secret| matching_step(&secret, &clean(code), 0, now));
    let Some(step) = step else {
        return Ok(false);
    };
    tx.execute(
        "UPDATE admin_totp SET last_step = ?2, enabled_at = ?3 WHERE admin_id = ?1",
        params![admin, step, now],
    )?;
    write_recovery_codes(&tx, admin, recovery)?;
    let actor = Actor::Admin(admin);
    log_event(&tx, now, actor, "admin_totp_enabled", None, &json!({}))?;
    tx.commit()?;
    Ok(true)
}

fn write_recovery_codes(db: &Connection, admin: i64, codes: &[String]) -> Result<()> {
    db.execute(
        "DELETE FROM admin_recovery_codes WHERE admin_id = ?1",
        [admin],
    )?;
    for code in codes {
        db.execute(
            "INSERT INTO admin_recovery_codes (code_hash, admin_id) VALUES (?1, ?2)",
            params![auth::token_hash(clean(code).as_bytes()), admin],
        )?;
    }
    Ok(())
}

/// Replaces the recovery codes: the old ones stop working.
pub fn renew_recovery_codes(
    db: &mut Connection,
    admin: i64,
    codes: &[String],
    now: i64,
) -> Result<()> {
    let tx = db.transaction()?;
    write_recovery_codes(&tx, admin, codes)?;
    let kind = "admin_recovery_codes_renewed";
    log_event(&tx, now, Actor::Admin(admin), kind, None, &json!({}))?;
    tx.commit()?;
    Ok(())
}

/// Removes the second factor of an admin, inside the caller's transaction.
pub(crate) fn remove(db: &Connection, admin: i64) -> Result<()> {
    db.execute("DELETE FROM admin_totp WHERE admin_id = ?1", [admin])?;
    write_recovery_codes(db, admin, &[])
}

pub fn disable(db: &mut Connection, admin: i64, now: i64) -> Result<()> {
    let tx = db.transaction()?;
    remove(&tx, admin)?;
    let kind = "admin_totp_disabled";
    log_event(&tx, now, Actor::Admin(admin), kind, None, &json!({}))?;
    tx.commit()?;
    Ok(())
}

/// Checks a code of an admin whose second factor is on, and uses it up: a
/// one-time code or a recovery code is accepted once.
pub fn consume(db: &mut Connection, admin: i64, code: &str, now: i64) -> Result<bool> {
    let code = clean(code);
    let tx = db.transaction()?;
    let factor: Option<(Vec<u8>, i64)> = tx
        .query_row(
            "SELECT secret, last_step FROM admin_totp
             WHERE admin_id = ?1 AND enabled_at IS NOT NULL",
            [admin],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((secret, last_step)) = factor else {
        return Ok(false);
    };
    let used = if code.len() == DIGITS {
        match matching_step(&secret, &code, last_step, now) {
            Some(step) => tx.execute(
                "UPDATE admin_totp SET last_step = ?2 WHERE admin_id = ?1 AND last_step < ?2",
                params![admin, step],
            )?,
            None => 0,
        }
    } else {
        let used = tx.execute(
            "DELETE FROM admin_recovery_codes WHERE admin_id = ?1 AND code_hash = ?2",
            params![admin, auth::token_hash(code.as_bytes())],
        )?;
        if used > 0 {
            let left = json!({ "left": recovery_codes_left(&tx, admin)? });
            let kind = "admin_recovery_code_used";
            log_event(&tx, now, Actor::Admin(admin), kind, None, &left)?;
        }
        used
    };
    tx.commit()?;
    Ok(used == 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{db, store};

    /// The SHA-1 key of RFC 6238, appendix B.
    const KEY: &[u8; SECRET_LEN] = b"12345678901234567890";
    const NOW: i64 = 1_800_000_000;

    fn database() -> (tempfile::TempDir, Connection, i64) {
        let dir = tempfile::tempdir().unwrap();
        let db = db::open(&dir.path().join("banc.sqlite")).unwrap();
        let admin = store::create_admin(&db, "jules", "hash", NOW)
            .unwrap()
            .unwrap();
        (dir, db, admin)
    }

    /// An admin whose second factor was turned on ten minutes ago.
    fn protected() -> (tempfile::TempDir, Connection, i64, Vec<String>) {
        let (dir, mut db, admin) = database();
        let codes = new_recovery_codes().unwrap();
        let then = NOW - 600;
        assert!(start(&db, admin, KEY).unwrap());
        let code = code_at(KEY, then / STEP_SECS);
        assert!(enable(&mut db, admin, &code, &codes, then).unwrap());
        (dir, db, admin, codes)
    }

    #[test]
    fn rfc_6238_vectors() {
        // The RFC gives 8 digits; 6-digit codes are the last six.
        for (time, code) in [
            (59, "94287082"),
            (1_111_111_109, "07081804"),
            (1_111_111_111, "14050471"),
            (1_234_567_890, "89005924"),
            (2_000_000_000, "69279037"),
            (20_000_000_000, "65353130"),
        ] {
            assert_eq!(code_at(KEY, time / STEP_SECS), code[2..], "{time}");
        }
    }

    #[test]
    fn one_step_of_drift_each_way() {
        let step = NOW / STEP_SECS;
        for (offset, accepted) in [(-2, false), (-1, true), (0, true), (1, true), (2, false)] {
            let (_dir, mut db, admin, _) = protected();
            let code = code_at(KEY, step + offset);
            assert_eq!(
                consume(&mut db, admin, &code, NOW).unwrap(),
                accepted,
                "{offset}"
            );
        }
    }

    #[test]
    fn a_code_is_never_accepted_twice() {
        let (_dir, mut db, admin, _) = protected();
        let step = NOW / STEP_SECS;
        let code = code_at(KEY, step);
        assert!(consume(&mut db, admin, &code, NOW).unwrap());
        assert!(!consume(&mut db, admin, &code, NOW).unwrap());
        assert!(!consume(&mut db, admin, &code, NOW + STEP_SECS).unwrap());
        // Nor an older one that the drift would still allow.
        let older = code_at(KEY, step - 1);
        assert!(!consume(&mut db, admin, &older, NOW).unwrap());
        let next = code_at(KEY, step + 1);
        assert!(consume(&mut db, admin, &next, NOW + STEP_SECS).unwrap());
    }

    #[test]
    fn enabled_only_after_a_valid_code_which_then_serves_no_more() {
        let (_dir, mut db, admin) = database();
        let codes = new_recovery_codes().unwrap();
        assert!(start(&db, admin, KEY).unwrap());
        assert!(!enable(&mut db, admin, "", &codes, NOW).unwrap());
        assert!(!enabled(&db, admin).unwrap());
        assert_eq!(recovery_codes_left(&db, admin).unwrap(), 0);

        let code = code_at(KEY, NOW / STEP_SECS);
        assert!(enable(&mut db, admin, &code, &codes, NOW).unwrap());
        assert!(enabled(&db, admin).unwrap());
        assert!(!consume(&mut db, admin, &code, NOW).unwrap());
        // The secret in use is not replaced.
        assert!(!start(&db, admin, b"another secret 20 by").unwrap());
    }

    #[test]
    fn recovery_codes_serve_once_and_are_stored_hashed() {
        let (_dir, mut db, admin, codes) = protected();
        assert_eq!(codes.len(), RECOVERY_CODES);
        assert_eq!(codes[0].len(), 19);
        // Typed in capitals, with spaces.
        let typed = codes[0].to_uppercase().replace('-', " ");
        assert!(consume(&mut db, admin, &typed, NOW).unwrap());
        assert!(!consume(&mut db, admin, &codes[0], NOW).unwrap());
        assert_eq!(recovery_codes_left(&db, admin).unwrap(), 9);
        let stored: Vec<u8> = db
            .query_row(
                "SELECT code_hash FROM admin_recovery_codes WHERE code_hash = ?1",
                [auth::token_hash(clean(&codes[1]).as_bytes())],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(stored.len(), 32);

        let renewed = new_recovery_codes().unwrap();
        renew_recovery_codes(&mut db, admin, &renewed, NOW).unwrap();
        assert!(!consume(&mut db, admin, &codes[1], NOW).unwrap());
        assert!(consume(&mut db, admin, &renewed[1], NOW).unwrap());

        disable(&mut db, admin, NOW).unwrap();
        assert_eq!(recovery_codes_left(&db, admin).unwrap(), 0);
        assert!(!consume(&mut db, admin, &renewed[2], NOW).unwrap());
    }

    #[test]
    fn events_hold_no_secret() {
        let (_dir, mut db, admin, codes) = protected();
        assert!(consume(&mut db, admin, &codes[0], NOW).unwrap());
        let events: String = db
            .query_row("SELECT group_concat(kind || detail) FROM events", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert!(events.contains("admin_recovery_code_used"), "{events}");
        assert!(!events.contains(&secret_text(KEY)), "{events}");
        assert!(!events.contains(&codes[0]), "{events}");
    }

    #[test]
    fn link_for_the_application() {
        assert_eq!(
            uri(KEY, "Léa B"),
            "otpauth://totp/Banc:L%C3%A9a%20B?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=Banc"
        );
    }
}
