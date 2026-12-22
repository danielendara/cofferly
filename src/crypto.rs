use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{
    aead::{Aead, KeyInit},
    XChaCha20Poly1305,
};
use rand::{rngs::SysRng, TryRng};
use zeroize::Zeroizing;

/// Version 2 and 3 envelope format: `[version][salt 16][wrap_nonce 24][wrapped_key][payload_nonce 24][ciphertext]`.
/// The credential-derived key only wraps a random data key; the ledger is encrypted with that
/// data key so saves after unlock do not re-run Argon2id.
/// Version 4 has its own layout and session type in `envelope_v4`.
pub const LEGACY_PIN_VERSION: u8 = 2;
pub const STORY_VERSION: u8 = 3;
pub const VAULT_V4_VERSION: u8 = 4;

pub(crate) const SALT_LEN: usize = 16;
pub(crate) const NONCE_LEN: usize = 24;
pub(crate) const KEY_LEN: usize = 32;
/// XChaCha20-Poly1305 ciphertext overhead for a 32-byte key.
pub(crate) const WRAPPED_KEY_LEN: usize = KEY_LEN + 16;

/// Argon2id cost parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KdfParams {
    pub m_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

/// Fixed by the version 2 and 3 formats, which do not store their parameters:
/// 64 MiB memory, 3 iterations, 1 parallelism.
const STORY_KDF: KdfParams = KdfParams {
    m_kib: 64 * 1024,
    t_cost: 3,
    p_cost: 1,
};

#[cfg(test)]
thread_local! {
    static KDF_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Argon2id runs started on the calling thread so far.
#[cfg(test)]
pub(crate) fn kdf_calls() -> usize {
    KDF_CALLS.get()
}

/// Cached per unlock so saves avoid Argon2id. Dropped on lock / wrong credential.
#[derive(Debug)]
pub struct SessionCrypto {
    data_key: Zeroizing<[u8; KEY_LEN]>,
    /// Salt + wrapped data key under the current credential. Reused across saves.
    envelope: EnvelopeHeader,
    version: u8,
}

#[derive(Clone, Debug)]
struct EnvelopeHeader {
    salt: [u8; SALT_LEN],
    wrap_nonce: [u8; NONCE_LEN],
    wrapped_key: [u8; WRAPPED_KEY_LEN],
}

/// Derives a 32-byte key from the credential using Argon2id.
/// The salt must be unique per file or key slot (stored alongside the ciphertext).
/// The returned key is zeroized when dropped so it does not linger in memory.
pub(crate) fn derive_key(
    secret: &str,
    salt: &[u8; SALT_LEN],
    kdf: KdfParams,
) -> Result<Zeroizing<[u8; KEY_LEN]>, String> {
    let params = Params::new(kdf.m_kib, kdf.t_cost, kdf.p_cost, Some(KEY_LEN))
        .map_err(|e| format!("argon2 params: {e}"))?;

    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);

    #[cfg(test)]
    KDF_CALLS.set(KDF_CALLS.get() + 1);

    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    argon2
        .hash_password_into(secret.as_bytes(), salt, key.as_mut())
        .map_err(|e| format!("key derivation failed: {e}"))?;

    Ok(key)
}

pub(crate) fn random_bytes<const N: usize>() -> Result<[u8; N], String> {
    let mut rng = SysRng;
    let mut bytes = [0u8; N];
    rng.try_fill_bytes(&mut bytes)
        .map_err(|e| format!("random generation failed: {e}"))?;
    Ok(bytes)
}

fn encrypt_with_key(
    key: &[u8; KEY_LEN],
    plaintext: &[u8],
) -> Result<([u8; NONCE_LEN], Vec<u8>), String> {
    let nonce = random_bytes::<NONCE_LEN>()?;
    let cipher = XChaCha20Poly1305::new(key.into());
    let ciphertext = cipher
        .encrypt((&nonce).into(), plaintext)
        .map_err(|e| format!("encryption failed: {e}"))?;
    Ok((nonce, ciphertext))
}

fn decrypt_with_key(
    key: &[u8; KEY_LEN],
    nonce: &[u8; NONCE_LEN],
    ciphertext: &[u8],
) -> Result<Zeroizing<Vec<u8>>, String> {
    let cipher = XChaCha20Poly1305::new(key.into());
    cipher
        .decrypt(nonce.into(), ciphertext)
        .map(Zeroizing::new)
        .map_err(|_| {
            "decryption failed — wrong credential or data has been tampered with".to_string()
        })
}

fn wrap_data_key(
    pin_key: &[u8; KEY_LEN],
    data_key: &[u8; KEY_LEN],
) -> Result<([u8; NONCE_LEN], [u8; WRAPPED_KEY_LEN]), String> {
    let (nonce, ciphertext) = encrypt_with_key(pin_key, data_key)?;
    let wrapped: [u8; WRAPPED_KEY_LEN] = ciphertext
        .try_into()
        .map_err(|_| "unexpected wrapped key length".to_string())?;
    Ok((nonce, wrapped))
}

fn unwrap_data_key(
    pin_key: &[u8; KEY_LEN],
    wrap_nonce: &[u8; NONCE_LEN],
    wrapped_key: &[u8],
) -> Result<Zeroizing<[u8; KEY_LEN]>, String> {
    let plain = decrypt_with_key(pin_key, wrap_nonce, wrapped_key)?;
    if plain.len() != KEY_LEN {
        return Err("invalid wrapped data key".to_string());
    }
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    key.copy_from_slice(&plain);
    Ok(key)
}

fn build_envelope_header(secret: &str, data_key: &[u8; KEY_LEN]) -> Result<EnvelopeHeader, String> {
    let salt = random_bytes::<SALT_LEN>()?;
    let pin_key = derive_key(secret, &salt, STORY_KDF)?;
    let (wrap_nonce, wrapped_key) = wrap_data_key(&pin_key, data_key)?;
    Ok(EnvelopeHeader {
        salt,
        wrap_nonce,
        wrapped_key,
    })
}

impl SessionCrypto {
    pub fn version(&self) -> u8 {
        self.version
    }
    /// Fresh session: random data key wrapped under the credential (runs Argon2id once).
    pub fn establish(secret: &str) -> Result<Self, String> {
        let data_key = Zeroizing::new(random_bytes::<KEY_LEN>()?);
        let envelope = build_envelope_header(secret, &data_key)?;
        Ok(Self {
            data_key,
            envelope,
            version: STORY_VERSION,
        })
    }

    /// Re-wrap the existing data key under a new credential. Runs Argon2id once.
    pub fn rewrap_for_secret(&mut self, secret: &str) -> Result<(), String> {
        self.envelope = build_envelope_header(secret, &self.data_key)?;
        self.version = STORY_VERSION;
        Ok(())
    }

    fn encrypt_payload(&self, plaintext: &[u8]) -> Result<Vec<u8>, String> {
        let (payload_nonce, ciphertext) = encrypt_with_key(&self.data_key, plaintext)?;
        let env = &self.envelope;

        let mut out = Vec::with_capacity(
            1 + SALT_LEN + NONCE_LEN + WRAPPED_KEY_LEN + NONCE_LEN + ciphertext.len(),
        );
        out.push(self.version);
        out.extend_from_slice(&env.salt);
        out.extend_from_slice(&env.wrap_nonce);
        out.extend_from_slice(&env.wrapped_key);
        out.extend_from_slice(&payload_nonce);
        out.extend_from_slice(&ciphertext);
        Ok(out)
    }
}

/// Encrypts the plaintext using the current envelope format.
///
/// When `session` already holds a key for the current credential, only a fresh
/// payload nonce is generated — Argon2id is not run.
pub fn encrypt(
    plaintext: &[u8],
    pin: &str,
    session: &mut Option<SessionCrypto>,
) -> Result<Vec<u8>, String> {
    if session.is_none() {
        *session = Some(SessionCrypto::establish(pin)?);
    }
    session
        .as_ref()
        .expect("session established above")
        .encrypt_payload(plaintext)
}

/// True when the bytes begin with a supported encrypted-file version.
pub fn is_current_format(data: &[u8]) -> bool {
    matches!(
        data.first().copied(),
        Some(LEGACY_PIN_VERSION | STORY_VERSION | VAULT_V4_VERSION)
    )
}

/// Decrypts a version 2 or 3 blob and returns the plaintext plus a session ready
/// for subsequent saves without re-running Argon2id (except when the credential is rewrapped).
///
/// Version 4 blobs are refused: they are opened through a chosen key slot with
/// `envelope_v4::V4Session::open`.
pub fn decrypt(encrypted: &[u8], pin: &str) -> Result<(Zeroizing<Vec<u8>>, SessionCrypto), String> {
    if !is_current_format(encrypted) {
        return Err("unsupported or corrupted data format".to_string());
    }
    if encrypted[0] == VAULT_V4_VERSION {
        return Err("version 4 vaults are opened through a key slot".to_string());
    }
    let min_len = 1 + SALT_LEN + NONCE_LEN + WRAPPED_KEY_LEN + NONCE_LEN;
    if encrypted.len() < min_len {
        return Err("truncated encrypted data".to_string());
    }

    let version = encrypted[0];
    let mut offset = 1;
    let salt: [u8; SALT_LEN] = encrypted[offset..offset + SALT_LEN]
        .try_into()
        .map_err(|_| "invalid salt length".to_string())?;
    offset += SALT_LEN;

    let wrap_nonce: [u8; NONCE_LEN] = encrypted[offset..offset + NONCE_LEN]
        .try_into()
        .map_err(|_| "invalid wrap nonce length".to_string())?;
    offset += NONCE_LEN;

    let wrapped_key: [u8; WRAPPED_KEY_LEN] = encrypted[offset..offset + WRAPPED_KEY_LEN]
        .try_into()
        .map_err(|_| "invalid wrapped key length".to_string())?;
    offset += WRAPPED_KEY_LEN;

    let payload_nonce: [u8; NONCE_LEN] = encrypted[offset..offset + NONCE_LEN]
        .try_into()
        .map_err(|_| "invalid payload nonce length".to_string())?;
    offset += NONCE_LEN;

    let ciphertext = &encrypted[offset..];

    let pin_key = derive_key(pin, &salt, STORY_KDF)?;
    let data_key = unwrap_data_key(&pin_key, &wrap_nonce, &wrapped_key)?;
    let plaintext = decrypt_with_key(&data_key, &payload_nonce, ciphertext)?;

    let session = SessionCrypto {
        data_key,
        envelope: EnvelopeHeader {
            salt,
            wrap_nonce,
            wrapped_key,
        },
        version,
    };

    Ok((plaintext, session))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_encrypt_decrypt() {
        let data = b"important kid money data 12345";
        let pin = "1234";

        let mut session = None;
        let encrypted = encrypt(data, pin, &mut session).unwrap();
        assert_eq!(encrypted[0], STORY_VERSION);
        let (decrypted, session2) = decrypt(&encrypted, pin).unwrap();

        assert_eq!(decrypted.as_slice(), data);
        // Session from decrypt can re-encrypt without needing a new establish for the same PIN.
        let mut session2 = Some(session2);
        let again = encrypt(data, pin, &mut session2).unwrap();
        let (decrypted_again, _) = decrypt(&again, pin).unwrap();
        assert_eq!(decrypted_again.as_slice(), data);
    }

    #[test]
    fn second_encrypt_reuses_session_without_changing_data_key_wrap_semantics() {
        let data = b"ledger";
        let pin = "1234";
        let mut session = None;
        let first = encrypt(data, pin, &mut session).unwrap();
        let second = encrypt(b"ledger2", pin, &mut session).unwrap();

        // Same salt and wrapped key prefix; only payload nonce/ciphertext differ.
        let header_len = 1 + SALT_LEN + NONCE_LEN + WRAPPED_KEY_LEN;
        assert_eq!(&first[..header_len], &second[..header_len]);
        assert_ne!(first, second);
    }

    #[test]
    fn wrong_pin_fails() {
        let data = b"secret";
        let mut session = None;
        let encrypted = encrypt(data, "1234", &mut session).unwrap();

        let result = decrypt(&encrypted, "9999");
        assert!(result.is_err());
        let msg = result.unwrap_err();
        assert!(msg.contains("wrong PIN") || msg.contains("tampered"));
    }

    #[test]
    fn tampered_data_fails() {
        let data = b"money";
        let mut session = None;
        let mut encrypted = encrypt(data, "1234", &mut session).unwrap();

        // flip a byte in the ciphertext
        if encrypted.len() > 50 {
            encrypted[50] ^= 0xff;
        }

        let result = decrypt(&encrypted, "1234");
        assert!(result.is_err());
    }

    #[test]
    fn invalid_version_fails() {
        let mut bad = vec![99u8]; // wrong version
        bad.extend_from_slice(&[0u8; SALT_LEN + NONCE_LEN]);
        bad.extend_from_slice(b"garbage");

        let result = decrypt(&bad, "1234");
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("unsupported"));
    }

    #[test]
    fn truncated_payloads_fail_without_panicking() {
        for length in 0..(1 + SALT_LEN + NONCE_LEN + WRAPPED_KEY_LEN + NONCE_LEN) {
            let truncated = vec![STORY_VERSION; length];
            assert!(decrypt(&truncated, "1234").is_err());
        }
    }

    #[test]
    fn retired_and_unknown_versions_are_not_current() {
        assert!(!is_current_format(&[]));
        assert!(!is_current_format(&[1]));
        assert!(!is_current_format(&[99]));
        assert!(is_current_format(&[STORY_VERSION]));
        assert!(decrypt(&[1], "2468").is_err());
    }

    #[test]
    fn pin_change_rewraps_without_losing_data() {
        let data = b"wallet";
        let mut session = None;
        let encrypted = encrypt(data, "1111", &mut session).unwrap();
        let (plain, mut session) = decrypt(&encrypted, "1111").unwrap();
        assert_eq!(plain.as_slice(), data);

        session.rewrap_for_secret("2222").unwrap();
        let mut session = Some(session);
        let rewrapped = encrypt(data, "2222", &mut session).unwrap();
        assert!(decrypt(&rewrapped, "1111").is_err());
        let (plain2, _) = decrypt(&rewrapped, "2222").unwrap();
        assert_eq!(plain2.as_slice(), data);
    }

    /// A version 3 vault written by this code on 2026-11-16 from a fixed test story.
    ///
    /// Every other test encrypts and decrypts with the same build, so they all still pass
    /// if the Argon2id parameters, the envelope layout, the cipher or the story encoding
    /// change. Families' real vaults would stop opening. This blob is the only thing that
    /// plays the part of a file already on disk.
    ///
    /// If this test fails, the on-disk format changed. Do not regenerate the blob: add a
    /// new format version and keep reading this one.
    const GOLDEN_V3_VAULT_HEX: &str = "\
         034e395f65d147623b01be735e127588034ff43527434f9b36a8dcc96ebd1c26\
         f389c594b686dd6beb7bb19aa492b530b1fda767acacf9c3c5a0ffbff917c01a\
         6205127f09f80b038ea57dd0a5dcd465fb784c429e959584c16e41562f356bd0\
         78f2ea4257471996fe02c6cef862820a505a1b508789239216d279d143df91b6\
         d6e218e2f7598d5ed37c92e06a4d8da2db875c5756a5cf7a81";
    const GOLDEN_V3_STORY: [&str; 6] = ["acorn", "anchor", "apple", "balloon", "book", "bridge"];
    const GOLDEN_V3_PLAINTEXT: &[u8] = b"cofferly golden vault v3";

    fn bytes_from_hex(hex: &str) -> Vec<u8> {
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn golden_v3_vault_written_by_an_earlier_build_still_opens() {
        let vault = bytes_from_hex(GOLDEN_V3_VAULT_HEX);
        assert_eq!(vault[0], STORY_VERSION);
        let story = crate::story::encode(&GOLDEN_V3_STORY).unwrap();
        assert_eq!(
            story.as_str(),
            "coffer-story-v1:acorn/anchor/apple/balloon/book/bridge"
        );

        let (plaintext, session) = decrypt(&vault, &story).unwrap();
        assert_eq!(plaintext.as_slice(), GOLDEN_V3_PLAINTEXT);

        // A save from the unlocked session keeps the header, so the next unlock needs the
        // same story and no re-derivation: the first 89 bytes must be carried over as-is.
        let mut session = Some(session);
        let resaved = encrypt(GOLDEN_V3_PLAINTEXT, &story, &mut session).unwrap();
        let header_len = 1 + SALT_LEN + NONCE_LEN + WRAPPED_KEY_LEN;
        assert_eq!(header_len, 89);
        assert_eq!(&resaved[..header_len], &vault[..header_len]);
    }

    /// A version 4 vault written by this code on 2026-12-21 from fixed test credentials.
    /// It plays the same part as the version 3 blob above, and the same rule applies: if
    /// this test fails, do not regenerate the blob, add a new format version.
    const GOLDEN_V4_VAULT_HEX: &str = "\
         04434f464645524c59ed00003392a3603ca4e9816411e80dd4f92d5502010104\
         01000001000300000001000000f5fbf7f21ed76a908981969d24d6048f86ae2c\
         d17ef5c19d1d01b31feb52ec9ca548e5e54b8b80cdb72b483d7dcf9f1142938f\
         2e9ab17c641917e2336379d5b6fe0034e74998661d6b237d049056247c1e4a74\
         acce219bc302011001000001000300000001000000bb1a95f1f95f1ef9b5e60a\
         9072a89b42db24d70e7294a1d8fba2b256d47d74b2a369854d28758074ed5558\
         0da1d523b8093c2004ad7d1dbc7385bfc4f33a0d80170941cdebb7c52ac3c63f\
         48522dc0aacdcfbffac72495980127c7d97144bfc80c9ab5376e80325346a75f\
         2c3a40632654837344860e3afa29a1f8d350498639a169f07d4916cdcb42c10d\
         2e57b753813390a9a6112b088b";
    const GOLDEN_V4_ROTUNDA: &str = "coffer-rotunda-v1:4:03=fox;11=lantern;20=acorn;35=map";
    const GOLDEN_V4_RECOVERY_CODE: &str = "00041-06105-0R3GG-28A1C-60T3G-F6";
    const GOLDEN_V4_PLAINTEXT: &[u8] = b"cofferly golden vault v4";

    #[test]
    fn golden_v4_vault_written_by_an_earlier_build_still_opens() {
        use crate::envelope_v4::{SlotKind, V4Session};

        let vault = bytes_from_hex(GOLDEN_V4_VAULT_HEX);
        assert_eq!(vault[0], VAULT_V4_VERSION);

        let (plaintext, session) =
            V4Session::open(&vault, SlotKind::Rotunda, GOLDEN_V4_ROTUNDA).unwrap();
        assert_eq!(plaintext.as_slice(), GOLDEN_V4_PLAINTEXT);
        let (plaintext, _) =
            V4Session::open_with_recovery_code(&vault, GOLDEN_V4_RECOVERY_CODE).unwrap();
        assert_eq!(plaintext.as_slice(), GOLDEN_V4_PLAINTEXT);

        // A save keeps the whole header, including both slots.
        let resaved = session.seal(GOLDEN_V4_PLAINTEXT).unwrap();
        assert_eq!(resaved.len(), vault.len());
        assert_eq!(resaved[..237], vault[..237]);
    }

    #[test]
    fn v4_vault_is_refused_by_the_story_decrypt_without_a_kdf_run() {
        let vault = bytes_from_hex(GOLDEN_V4_VAULT_HEX);
        assert!(is_current_format(&vault));
        let before = kdf_calls();
        for len in 1..=vault.len() {
            let err = decrypt(&vault[..len], GOLDEN_V4_ROTUNDA).unwrap_err();
            assert!(err.contains("version 4"), "{len} bytes: {err}");
        }
        assert_eq!(kdf_calls(), before);
    }
}
