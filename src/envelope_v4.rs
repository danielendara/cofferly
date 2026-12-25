//! Version 4 vault envelope: one random data key (DEK) wrapped by independent key slots.
//!
//! ```text
//! header   version 1 | magic 8 | header_len u16 LE | flags 1 | vault_id 16 | slot_count 1
//! slot     kind 1 | cred_scheme 1 | cred_param 1 | kdf_id 1
//!          | m_kib u32 LE | t_cost u32 LE | p_cost u32 LE
//!          | salt 16 | wrap_nonce 24 | wrapped_dek 48         (repeated slot_count times)
//! payload  payload_nonce 24 | ciphertext and tag
//! ```
//!
//! Each slot's wrap authenticates the vault id and that slot's own descriptor, so one slot
//! can be rewritten without touching the other. The payload authenticates the whole header,
//! so a change to any slot is detected on the next unlock.
//!
//! This layout, the AAD bytes and the accepted ranges are a file format: changing them needs
//! a new format version.

use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    XChaCha20Poly1305,
};
use std::fmt;
use std::ops::RangeInclusive;
use zeroize::Zeroizing;

use crate::crypto::{
    random_bytes, KEY_LEN, NONCE_LEN, SALT_LEN, VAULT_V4_VERSION, WRAPPED_KEY_LEN,
};
use crate::kdf::{self, KdfError, KdfParams};
use crate::recovery_code::{self, RecoveryCode};

const MAGIC: [u8; 8] = *b"COFFERLY";
const FLAGS: u8 = 0;
const VAULT_ID_LEN: usize = 16;
const FIXED_HEADER_LEN: u16 = 29;
const SLOT_LEN: u16 = 104;
/// One Rotunda slot and one Recovery Code slot.
const SLOT_COUNT: u8 = 2;
const TAG_LEN: usize = 16;

const CRED_SCHEME_V1: u8 = 1;
const KDF_ARGON2ID_V13: u8 = 1;
const ROTUNDA_PREFIX: &str = "coffer-rotunda-v1:";
/// Accepted number of Rotunda placements, stored as the Rotunda slot's `cred_param`.
const ROTUNDA_K: RangeInclusive<u8> = 4..=7;

const SLOT_AAD_PREFIX: &[u8] = b"cofferly/v4/slot\x00";
const PAYLOAD_AAD_PREFIX: &[u8] = b"cofferly/v4/payload\x00";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VaultError {
    /// `E_FORMAT`: not a version 4 vault this build accepts. Reported before any KDF run.
    Format,
    /// `E_CRED`: the chosen slot did not unwrap with this credential.
    Credential,
    /// `E_DAMAGED`: the slot unwrapped, but the header or payload is not authentic.
    Damaged,
    /// `E_TYPO`: the typed Recovery Code is not well formed. The vault is not consulted.
    Typo,
    /// The system failed (random source, memory), not the vault or the credential.
    System(String),
}

impl fmt::Display for VaultError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Format => "This vault file can't be opened by this version of Cofferly.",
            Self::Credential => "That didn't open the vault.",
            Self::Damaged => {
                "The vault opened, but its contents are damaged. Restore from a backup."
            }
            Self::Typo => "That Recovery Code has a typo. Check each character.",
            Self::System(err) => err,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotKind {
    Rotunda,
    RecoveryCode,
}

impl SlotKind {
    fn from_byte(byte: u8) -> Result<Self, VaultError> {
        match byte {
            0x01 => Ok(Self::Rotunda),
            0x02 => Ok(Self::RecoveryCode),
            _ => Err(VaultError::Format),
        }
    }

    fn byte(self) -> u8 {
        match self {
            Self::Rotunda => 0x01,
            Self::RecoveryCode => 0x02,
        }
    }

    fn accepts_param(self, cred_param: u8) -> bool {
        match self {
            Self::Rotunda => ROTUNDA_K.contains(&cred_param),
            Self::RecoveryCode => cred_param == recovery_code::ENTROPY_LEN,
        }
    }
}

impl From<KdfError> for VaultError {
    fn from(err: KdfError) -> Self {
        match err {
            KdfError::OutOfBounds => Self::Format,
            KdfError::OutOfMemory | KdfError::Failed(_) => Self::System(err.to_string()),
        }
    }
}

#[derive(Clone, Debug)]
struct Slot {
    kind: SlotKind,
    cred_param: u8,
    kdf: KdfParams,
    salt: [u8; SALT_LEN],
    wrap_nonce: [u8; NONCE_LEN],
    wrapped_dek: [u8; WRAPPED_KEY_LEN],
}

impl Slot {
    /// Wraps `dek` under a new salt and nonce. Runs Argon2id once.
    fn wrap(
        kind: SlotKind,
        cred_param: u8,
        kdf: KdfParams,
        canonical: &str,
        vault_id: &[u8; VAULT_ID_LEN],
        dek: &[u8; KEY_LEN],
    ) -> Result<Self, VaultError> {
        kdf::check_bounds(kdf)?;
        if !kind.accepts_param(cred_param) {
            return Err(VaultError::Format);
        }
        let mut slot = Self {
            kind,
            cred_param,
            kdf,
            salt: random_bytes().map_err(VaultError::System)?,
            wrap_nonce: random_bytes().map_err(VaultError::System)?,
            wrapped_dek: [0; WRAPPED_KEY_LEN],
        };
        let kek = kdf::derive_key(canonical, &slot.salt, kdf)?;
        slot.wrapped_dek = seal(&kek, &slot.wrap_nonce, dek, &slot.aad(vault_id))?
            .try_into()
            .map_err(|_| VaultError::System("unexpected wrapped key length".to_owned()))?;
        Ok(slot)
    }

    /// Runs Argon2id once, whatever the credential is.
    fn unwrap_dek(
        &self,
        canonical: &str,
        vault_id: &[u8; VAULT_ID_LEN],
    ) -> Result<Zeroizing<[u8; KEY_LEN]>, VaultError> {
        let kek = kdf::derive_key(canonical, &self.salt, self.kdf)?;
        let plain = unseal(
            &kek,
            &self.wrap_nonce,
            &self.wrapped_dek,
            &self.aad(vault_id),
        )
        .ok_or(VaultError::Credential)?;
        let mut dek = Zeroizing::new([0u8; KEY_LEN]);
        // The wrapped key has a fixed length, so its plaintext does too.
        dek.copy_from_slice(&plain);
        Ok(dek)
    }

    /// Every descriptor field before `wrapped_dek`.
    fn descriptor(&self) -> Vec<u8> {
        let mut out = vec![
            self.kind.byte(),
            CRED_SCHEME_V1,
            self.cred_param,
            KDF_ARGON2ID_V13,
        ];
        out.extend_from_slice(&self.kdf.m_kib.to_le_bytes());
        out.extend_from_slice(&self.kdf.t_cost.to_le_bytes());
        out.extend_from_slice(&self.kdf.p_cost.to_le_bytes());
        out.extend_from_slice(&self.salt);
        out.extend_from_slice(&self.wrap_nonce);
        out
    }

    /// Leaves out the header length, the slot count and the other slot, so that rewriting
    /// one slot keeps the other valid. The payload AAD covers those.
    fn aad(&self, vault_id: &[u8; VAULT_ID_LEN]) -> Vec<u8> {
        let mut aad = SLOT_AAD_PREFIX.to_vec();
        aad.push(VAULT_V4_VERSION);
        aad.extend_from_slice(&MAGIC);
        aad.push(FLAGS);
        aad.extend_from_slice(vault_id);
        aad.extend_from_slice(&self.descriptor());
        aad
    }

    fn decode(input: &mut &[u8]) -> Result<Self, VaultError> {
        let [kind, cred_scheme, cred_param, kdf_id] = take(input)?;
        let kind = SlotKind::from_byte(kind)?;
        let kdf = KdfParams {
            m_kib: u32::from_le_bytes(take(input)?),
            t_cost: u32::from_le_bytes(take(input)?),
            p_cost: u32::from_le_bytes(take(input)?),
        };
        if cred_scheme != CRED_SCHEME_V1
            || !kind.accepts_param(cred_param)
            || kdf_id != KDF_ARGON2ID_V13
        {
            return Err(VaultError::Format);
        }
        kdf::check_bounds(kdf)?;
        Ok(Self {
            kind,
            cred_param,
            kdf,
            salt: take(input)?,
            wrap_nonce: take(input)?,
            wrapped_dek: take(input)?,
        })
    }
}

#[derive(Clone, Debug)]
struct Header {
    vault_id: [u8; VAULT_ID_LEN],
    /// One slot of each kind, in file order.
    slots: [Slot; SLOT_COUNT as usize],
}

fn header_len(slot_count: u8) -> u16 {
    FIXED_HEADER_LEN + SLOT_LEN * u16::from(slot_count)
}

impl Header {
    fn encode(&self) -> Vec<u8> {
        let mut out = vec![VAULT_V4_VERSION];
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&header_len(SLOT_COUNT).to_le_bytes());
        out.push(FLAGS);
        out.extend_from_slice(&self.vault_id);
        out.push(SLOT_COUNT);
        for slot in &self.slots {
            debug_assert_eq!(kdf::check_bounds(slot.kdf), Ok(()));
            out.extend_from_slice(&slot.descriptor());
            out.extend_from_slice(&slot.wrapped_dek);
        }
        out
    }

    /// Reads and checks the whole header, leaving `input` at the payload. No KDF runs here,
    /// so a file outside the accepted ranges is refused before any expensive work.
    fn decode(input: &mut &[u8]) -> Result<Self, VaultError> {
        let [version] = take(input)?;
        let magic: [u8; MAGIC.len()] = take(input)?;
        let stored_len = u16::from_le_bytes(take(input)?);
        let [flags] = take(input)?;
        let vault_id = take(input)?;
        let [slot_count] = take(input)?;
        if version != VAULT_V4_VERSION
            || magic != MAGIC
            || flags != FLAGS
            || !(2..=4).contains(&slot_count)
            || stored_len != header_len(slot_count)
        {
            return Err(VaultError::Format);
        }

        let slots = (0..slot_count)
            .map(|_| Slot::decode(input))
            .collect::<Result<Vec<_>, _>>()?;
        // Only two kinds exist and each must appear exactly once, so a count of 3 or 4 is
        // refused here until another kind is defined.
        let slots: [Slot; SLOT_COUNT as usize] =
            slots.try_into().map_err(|_| VaultError::Format)?;
        if slots[0].kind == slots[1].kind {
            return Err(VaultError::Format);
        }
        Ok(Self { vault_id, slots })
    }

    fn slot(&self, kind: SlotKind) -> &Slot {
        let [first, second] = &self.slots;
        if first.kind == kind {
            first
        } else {
            second
        }
    }

    fn payload_aad(&self) -> Vec<u8> {
        [PAYLOAD_AAD_PREFIX, &self.encode()].concat()
    }
}

/// The number of placements the vault's Rotunda slot asks for. Checks the whole header and
/// runs no KDF. The value is not authenticated until the vault is opened.
pub fn rotunda_k(vault: &[u8]) -> Result<u8, VaultError> {
    let mut input = vault;
    Ok(Header::decode(&mut input)?
        .slot(SlotKind::Rotunda)
        .cred_param)
}

/// An unlocked version 4 vault: the data key and the header, reused across saves so they
/// do not run Argon2id.
///
/// This is deliberately not a `crypto::SessionCrypto`: the version 3 writer cannot take it,
/// so a version 4 vault is never saved back as version 3.
#[derive(Clone, Debug)]
pub struct V4Session {
    dek: Zeroizing<[u8; KEY_LEN]>,
    header: Header,
}

impl V4Session {
    /// New vault with a fresh random data key and vault id. Runs Argon2id twice.
    pub fn create(
        rotunda_canonical: &str,
        recovery: &RecoveryCode,
        kdf: KdfParams,
    ) -> Result<Self, VaultError> {
        let vault_id = random_bytes().map_err(VaultError::System)?;
        let dek = Zeroizing::new(random_bytes().map_err(VaultError::System)?);
        let slots = [
            rotunda_slot(rotunda_canonical, kdf, &vault_id, &dek)?,
            recovery_slot(recovery, kdf, &vault_id, &dek)?,
        ];
        Ok(Self {
            dek,
            header: Header { vault_id, slots },
        })
    }

    /// Opens `vault` through one slot with that slot's canonical credential string. Runs
    /// Argon2id exactly once if the file is well formed, and not at all otherwise.
    pub fn open(
        vault: &[u8],
        kind: SlotKind,
        canonical: &str,
    ) -> Result<(Zeroizing<Vec<u8>>, Self), VaultError> {
        let mut input = vault;
        let header = Header::decode(&mut input)?;
        let payload_nonce: [u8; NONCE_LEN] = take(&mut input)?;
        if input.len() < TAG_LEN {
            return Err(VaultError::Format);
        }

        let dek = header.slot(kind).unwrap_dek(canonical, &header.vault_id)?;
        let plaintext = unseal(&dek, &payload_nonce, input, &header.payload_aad())
            .ok_or(VaultError::Damaged)?;
        Ok((plaintext, Self { dek, header }))
    }

    /// Opens `vault` with a Recovery Code as typed. A typo is reported before the vault is
    /// looked at.
    #[cfg(test)]
    pub fn open_with_recovery_code(
        vault: &[u8],
        typed: &str,
    ) -> Result<(Zeroizing<Vec<u8>>, Self), VaultError> {
        let code = RecoveryCode::parse(typed)?;
        Self::open(vault, SlotKind::RecoveryCode, &code.canonical())
    }

    /// The complete vault file for `plaintext`, with a fresh payload nonce. No Argon2id.
    pub fn seal(&self, plaintext: &[u8]) -> Result<Vec<u8>, VaultError> {
        let payload_nonce = random_bytes().map_err(VaultError::System)?;
        let ciphertext = seal(
            &self.dek,
            &payload_nonce,
            plaintext,
            &self.header.payload_aad(),
        )?;
        let mut out = self.header.encode();
        out.extend_from_slice(&payload_nonce);
        out.extend_from_slice(&ciphertext);
        Ok(out)
    }

    /// Whether `key` decrypts the contents of `vault`, whichever slots it has.
    #[cfg(test)]
    pub(crate) fn data_key_opens(key: &[u8; KEY_LEN], vault: &[u8]) -> bool {
        let header = Header::decode(&mut &*vault).unwrap();
        let session = Self {
            dek: Zeroizing::new(*key),
            header,
        };
        session.reopen(vault).is_ok()
    }

    /// The contents of a file sealed by this session, read with the key already in memory.
    /// Runs no KDF, so it says nothing about the credentials.
    pub fn reopen(&self, vault: &[u8]) -> Result<Zeroizing<Vec<u8>>, VaultError> {
        let mut input = vault;
        let header = Header::decode(&mut input)?;
        let payload_nonce: [u8; NONCE_LEN] = take(&mut input)?;
        if header.encode() != self.header.encode() {
            return Err(VaultError::Damaged);
        }
        unseal(&self.dek, &payload_nonce, input, &header.payload_aad()).ok_or(VaultError::Damaged)
    }

    /// The same vault with its Rotunda slot rewritten for a new layout. The data key and the
    /// Recovery Code slot do not change. Runs Argon2id once.
    ///
    /// `self` is left as it was: keep using it unless the file sealed by the returned session
    /// was written.
    pub fn rewrap_rotunda(&self, rotunda_canonical: &str) -> Result<Self, VaultError> {
        let kdf = self.header.slot(SlotKind::Rotunda).kdf;
        rotunda_slot(rotunda_canonical, kdf, &self.header.vault_id, &self.dek)
            .map(|slot| self.with_slot(slot))
    }

    /// The same vault with its Recovery Code slot rewritten for `code`. The data key and the
    /// Rotunda slot do not change. Runs Argon2id once. As with `rewrap_rotunda`, `self` is
    /// left as it was.
    pub fn rewrap_recovery(&self, code: &RecoveryCode) -> Result<Self, VaultError> {
        let kdf = self.header.slot(SlotKind::RecoveryCode).kdf;
        recovery_slot(code, kdf, &self.header.vault_id, &self.dek).map(|slot| self.with_slot(slot))
    }

    /// Replaces the slot of the same kind.
    fn with_slot(&self, new: Slot) -> Self {
        let mut header = self.header.clone();
        for slot in &mut header.slots {
            if slot.kind == new.kind {
                *slot = new.clone();
            }
        }
        Self {
            dek: self.dek.clone(),
            header,
        }
    }
}

/// The stored placement count is read from the canonical text so the two cannot disagree.
fn rotunda_slot(
    canonical: &str,
    kdf: KdfParams,
    vault_id: &[u8; VAULT_ID_LEN],
    dek: &[u8; KEY_LEN],
) -> Result<Slot, VaultError> {
    let k = canonical
        .strip_prefix(ROTUNDA_PREFIX)
        .and_then(|rest| rest.split_once(':'))
        .and_then(|(k, _)| k.parse().ok())
        .ok_or(VaultError::Format)?;
    Slot::wrap(SlotKind::Rotunda, k, kdf, canonical, vault_id, dek)
}

fn recovery_slot(
    code: &RecoveryCode,
    kdf: KdfParams,
    vault_id: &[u8; VAULT_ID_LEN],
    dek: &[u8; KEY_LEN],
) -> Result<Slot, VaultError> {
    Slot::wrap(
        SlotKind::RecoveryCode,
        recovery_code::ENTROPY_LEN,
        kdf,
        &code.canonical(),
        vault_id,
        dek,
    )
}

/// Splits the next `N` bytes off `input`; a file that ends early is `E_FORMAT`.
fn take<const N: usize>(input: &mut &[u8]) -> Result<[u8; N], VaultError> {
    let (head, rest) = input.split_first_chunk().ok_or(VaultError::Format)?;
    *input = rest;
    Ok(*head)
}

fn seal(
    key: &[u8; KEY_LEN],
    nonce: &[u8; NONCE_LEN],
    msg: &[u8],
    aad: &[u8],
) -> Result<Vec<u8>, VaultError> {
    XChaCha20Poly1305::new(key.into())
        .encrypt(nonce.into(), Payload { msg, aad })
        .map_err(|e| VaultError::System(format!("encryption failed: {e}")))
}

/// `None` when the tag does not match.
fn unseal(
    key: &[u8; KEY_LEN],
    nonce: &[u8; NONCE_LEN],
    msg: &[u8],
    aad: &[u8],
) -> Option<Zeroizing<Vec<u8>>> {
    XChaCha20Poly1305::new(key.into())
        .decrypt(nonce.into(), Payload { msg, aad })
        .ok()
        .map(Zeroizing::new)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::kdf::kdf_calls;
    use std::sync::OnceLock;

    pub(crate) const TEST_ROTUNDA: &str = "coffer-rotunda-v1:4:03=fox;11=lantern;20=acorn;35=map";
    const TEST_ROTUNDA_NEW: &str = "coffer-rotunda-v1:5:00=key;07=sun;12=hat;21=cat;30=drum";
    pub(crate) const TEST_RECOVERY: &str = "00041-06105-0R3GG-28A1C-60T3G-F6";
    const TEST_PLAINTEXT: &[u8] = b"test ledger";
    /// The lowest accepted cost, to keep the tests quick.
    pub(crate) const TEST_KDF: KdfParams = KdfParams {
        m_kib: 64 * 1024,
        t_cost: 3,
        p_cost: 1,
    };

    pub(crate) const HEADER_LEN: usize = 237;
    const ROTUNDA_SLOT: usize = 29;
    const RECOVERY_SLOT: usize = ROTUNDA_SLOT + 104;

    /// One vault shared by the tests, so its two KDF runs happen once.
    fn test_vault() -> Vec<u8> {
        static VAULT: OnceLock<Vec<u8>> = OnceLock::new();
        VAULT
            .get_or_init(|| {
                let code = RecoveryCode::parse(TEST_RECOVERY).unwrap();
                V4Session::create(TEST_ROTUNDA, &code, TEST_KDF)
                    .unwrap()
                    .seal(TEST_PLAINTEXT)
                    .unwrap()
            })
            .clone()
    }

    fn open_rotunda(
        vault: &[u8],
        canonical: &str,
    ) -> Result<(Zeroizing<Vec<u8>>, V4Session), VaultError> {
        V4Session::open(vault, SlotKind::Rotunda, canonical)
    }

    pub(crate) fn rotunda_slot_of(vault: &[u8]) -> &[u8] {
        &vault[ROTUNDA_SLOT..RECOVERY_SLOT]
    }

    pub(crate) fn recovery_slot_of(vault: &[u8]) -> &[u8] {
        &vault[RECOVERY_SLOT..HEADER_LEN]
    }

    #[test]
    fn v4_round_trip_opens_through_both_slots_and_saves_without_a_kdf_run() {
        let vault = test_vault();
        assert_eq!(vault[0], VAULT_V4_VERSION);
        assert_eq!(vault.len(), HEADER_LEN + 24 + TEST_PLAINTEXT.len() + 16);

        let (plain, session) = open_rotunda(&vault, TEST_ROTUNDA).unwrap();
        assert_eq!(plain.as_slice(), TEST_PLAINTEXT);

        let before = kdf_calls();
        let saved = session.seal(b"changed ledger").unwrap();
        assert_eq!(kdf_calls(), before);
        assert_eq!(saved[..HEADER_LEN], vault[..HEADER_LEN]);
        assert_ne!(saved[HEADER_LEN..][..24], vault[HEADER_LEN..][..24]);

        let (plain, by_code) = V4Session::open_with_recovery_code(&saved, TEST_RECOVERY).unwrap();
        assert_eq!(plain.as_slice(), b"changed ledger");
        assert_eq!(*by_code.dek, *session.dek);
    }

    #[test]
    fn v4_create_uses_a_fresh_data_key_vault_id_salts_and_nonces() {
        let (_, first) = open_rotunda(&test_vault(), TEST_ROTUNDA).unwrap();
        let code = RecoveryCode::parse(TEST_RECOVERY).unwrap();
        let second = V4Session::create(TEST_ROTUNDA, &code, TEST_KDF).unwrap();

        assert_ne!(*first.dek, *second.dek);
        assert_ne!(first.header.vault_id, second.header.vault_id);
        let [a, b] = &second.header.slots;
        assert_ne!(a.salt, b.salt);
        assert_ne!(a.wrap_nonce, b.wrap_nonce);
        assert_ne!(a.salt, first.header.slots[0].salt);
    }

    #[test]
    fn v4_aad_is_built_from_the_documented_file_ranges() {
        let vault = test_vault();
        let header = Header::decode(&mut vault.as_slice()).unwrap();
        for (i, slot) in header.slots.iter().enumerate() {
            let at = 29 + 104 * i;
            let expected = [
                b"cofferly/v4/slot\x00".as_slice(),
                &vault[0..9],
                &vault[11..28],
                &vault[at..at + 56],
            ]
            .concat();
            assert_eq!(slot.aad(&header.vault_id), expected);
        }
        let expected = [b"cofferly/v4/payload\x00".as_slice(), &vault[..HEADER_LEN]].concat();
        assert_eq!(header.payload_aad(), expected);
    }

    #[test]
    fn ul_03_every_unlock_attempt_runs_argon2id_exactly_once() {
        let vault = test_vault();
        for (kind, canonical, opens) in [
            (SlotKind::Rotunda, TEST_ROTUNDA, true),
            // One wrong object, another placement count, not a layout at all.
            (
                SlotKind::Rotunda,
                "coffer-rotunda-v1:4:03=fox;11=lantern;20=acorn;35=key",
                false,
            ),
            (SlotKind::Rotunda, TEST_ROTUNDA_NEW, false),
            (SlotKind::RecoveryCode, "", false),
            // The right credential for the other slot.
            (SlotKind::RecoveryCode, TEST_ROTUNDA, false),
        ] {
            let before = kdf_calls();
            let outcome = V4Session::open(&vault, kind, canonical);
            assert_eq!(kdf_calls() - before, 1, "{kind:?} {canonical}");
            match outcome {
                Ok(_) => assert!(opens, "{kind:?} {canonical}"),
                Err(err) => {
                    assert!(!opens, "{kind:?} {canonical}");
                    assert_eq!(err, VaultError::Credential);
                }
            }
        }
    }

    #[test]
    fn ul_08_the_placement_count_is_read_from_the_rotunda_slot_without_a_kdf_run() {
        let vault = test_vault();
        let before = kdf_calls();
        assert_eq!(rotunda_k(&vault), Ok(4));
        let mut five = vault.clone();
        five[ROTUNDA_SLOT + 2] = 5;
        assert_eq!(rotunda_k(&five), Ok(5));
        assert_eq!(rotunda_k(&vault[..100]), Err(VaultError::Format));
        assert_eq!(kdf_calls(), before);
    }

    #[test]
    fn ul_04_out_of_bounds_headers_are_e_format_without_a_kdf_run() {
        let vault = test_vault();
        let before = kdf_calls();
        let mut cases: Vec<(&str, Vec<u8>)> = Vec::new();
        let mut patch = |name, at: usize, bytes: &[u8]| {
            let mut bad = vault.clone();
            bad[at..at + bytes.len()].copy_from_slice(bytes);
            assert_ne!(bad, vault, "{name}");
            cases.push((name, bad));
        };
        patch("version", 0, &[3]);
        patch("magic", 1, b"X");
        patch("header_len", 9, &238u16.to_le_bytes());
        patch("flags", 11, &[1]);
        patch("reserved flag bit", 11, &[0x80]);
        for slot_count in [0, 1, 3, 4, 5, 255] {
            patch("slot_count", 28, &[slot_count]);
        }
        // The other slot is checked as well as the one being opened.
        for at in [ROTUNDA_SLOT, RECOVERY_SLOT] {
            patch("unknown kind", at, &[3]);
            patch("cred_scheme", at + 1, &[2]);
            patch("cred_param low", at + 2, &[3]);
            patch("cred_param high", at + 2, &[8]);
            patch("kdf_id", at + 3, &[2]);
            patch("m_kib 32 MiB", at + 4, &(32u32 * 1024).to_le_bytes());
            patch("m_kib under floor", at + 4, &65_535u32.to_le_bytes());
            patch("m_kib 2 GiB", at + 4, &(2u32 * 1024 * 1024).to_le_bytes());
            patch("m_kib over ceiling", at + 4, &1_048_577u32.to_le_bytes());
            patch("t_cost under floor", at + 8, &2u32.to_le_bytes());
            patch("t_cost over ceiling", at + 8, &11u32.to_le_bytes());
            patch("p_cost under floor", at + 12, &0u32.to_le_bytes());
            patch("p_cost over ceiling", at + 12, &5u32.to_le_bytes());
        }
        // Valid slots, but not one of each kind.
        patch("two Rotunda slots", RECOVERY_SLOT, rotunda_slot_of(&vault));
        patch("two Recovery slots", ROTUNDA_SLOT, recovery_slot_of(&vault));

        // A length that agrees with the slot count does not make the count acceptable.
        let mut one_slot = vault.clone();
        one_slot.drain(RECOVERY_SLOT..HEADER_LEN);
        one_slot[28] = 1;
        one_slot[9..11].copy_from_slice(&133u16.to_le_bytes());
        cases.push(("one slot", one_slot));
        let mut three_slots = vault.clone();
        three_slots.splice(
            HEADER_LEN..HEADER_LEN,
            recovery_slot_of(&vault).iter().copied(),
        );
        three_slots[28] = 3;
        three_slots[9..11].copy_from_slice(&341u16.to_le_bytes());
        cases.push(("three slots", three_slots));

        for (name, bad) in &cases {
            for (kind, canonical) in [
                (SlotKind::Rotunda, TEST_ROTUNDA),
                (SlotKind::RecoveryCode, "any"),
            ] {
                let err = V4Session::open(bad, kind, canonical).unwrap_err();
                assert_eq!(err, VaultError::Format, "{name}");
            }
        }
        assert_eq!(kdf_calls(), before);
    }

    #[test]
    fn ul_04_truncated_files_are_e_format_without_a_kdf_run() {
        let vault = test_vault();
        let before = kdf_calls();
        for len in 0..277 {
            let err = open_rotunda(&vault[..len], TEST_ROTUNDA).unwrap_err();
            assert_eq!(err, VaultError::Format, "{len} bytes");
        }
        assert_eq!(kdf_calls(), before);
    }

    #[test]
    fn ul_04_writers_refuse_out_of_bounds_parameters_without_a_kdf_run() {
        let code = RecoveryCode::parse(TEST_RECOVERY).unwrap();
        let before = kdf_calls();
        for kdf in [
            KdfParams {
                m_kib: 65_535,
                ..TEST_KDF
            },
            KdfParams {
                m_kib: 1_048_577,
                ..TEST_KDF
            },
            KdfParams {
                t_cost: 2,
                ..TEST_KDF
            },
            KdfParams {
                p_cost: 0,
                ..TEST_KDF
            },
        ] {
            let err = V4Session::create(TEST_ROTUNDA, &code, kdf).unwrap_err();
            assert_eq!(err, VaultError::Format, "{kdf:?}");
        }
        for canonical in ["", "coffer-rotunda-v1:3:x", "coffer-recovery-v1:4:x"] {
            let err = V4Session::create(canonical, &code, TEST_KDF).unwrap_err();
            assert_eq!(err, VaultError::Format, "{canonical}");
        }
        assert_eq!(kdf_calls(), before);
    }

    #[test]
    fn ul_05_a_tampered_slot_is_e_cred_itself_and_e_damaged_through_the_other() {
        let vault = test_vault();
        // Offsets within the Rotunda slot: cred_param 4 -> 5, salt, wrap_nonce, wrapped_dek.
        for offset in [2, 16, 32, 56] {
            let mut bad = vault.clone();
            bad[ROTUNDA_SLOT + offset] ^= 1;
            assert_eq!(
                open_rotunda(&bad, TEST_ROTUNDA).unwrap_err(),
                VaultError::Credential,
                "offset {offset}"
            );
            assert_eq!(
                V4Session::open_with_recovery_code(&bad, TEST_RECOVERY).unwrap_err(),
                VaultError::Damaged,
                "offset {offset}"
            );
        }

        let mut bad = vault;
        bad[RECOVERY_SLOT + 16] ^= 1;
        assert_eq!(
            V4Session::open_with_recovery_code(&bad, TEST_RECOVERY).unwrap_err(),
            VaultError::Credential
        );
        assert_eq!(
            open_rotunda(&bad, TEST_ROTUNDA).unwrap_err(),
            VaultError::Damaged
        );
    }

    #[test]
    fn ul_05_swapped_slots_are_e_damaged() {
        let vault = test_vault();
        let swapped = [
            &vault[..ROTUNDA_SLOT],
            recovery_slot_of(&vault),
            rotunda_slot_of(&vault),
            &vault[HEADER_LEN..],
        ]
        .concat();
        assert_eq!(
            open_rotunda(&swapped, TEST_ROTUNDA).unwrap_err(),
            VaultError::Damaged
        );
    }

    #[test]
    fn ul_06_a_tampered_payload_is_e_damaged() {
        let vault = test_vault();
        // Payload nonce, first ciphertext byte, last tag byte.
        for at in [HEADER_LEN, HEADER_LEN + 24, vault.len() - 1] {
            let mut bad = vault.clone();
            bad[at] ^= 1;
            assert_eq!(
                open_rotunda(&bad, TEST_ROTUNDA).unwrap_err(),
                VaultError::Damaged,
                "byte {at}"
            );
        }
    }

    #[test]
    fn rc_02_rotunda_rewrap_keeps_the_recovery_slot_and_the_data_key() {
        let vault = test_vault();
        let (plain, session) = V4Session::open_with_recovery_code(&vault, TEST_RECOVERY).unwrap();

        let before = kdf_calls();
        let rewrapped_session = session.rewrap_rotunda(TEST_ROTUNDA_NEW).unwrap();
        let rewrapped = rewrapped_session.seal(&plain).unwrap();
        assert_eq!(kdf_calls() - before, 1);

        assert_eq!(*rewrapped_session.dek, *session.dek);
        assert_eq!(rewrapped[..ROTUNDA_SLOT], vault[..ROTUNDA_SLOT]);
        assert_ne!(rotunda_slot_of(&rewrapped), rotunda_slot_of(&vault));
        assert_eq!(rewrapped[ROTUNDA_SLOT + 2], 5);
        assert_eq!(recovery_slot_of(&rewrapped), recovery_slot_of(&vault));
        // The original session still writes the original header.
        assert_eq!(
            session.seal(&plain).unwrap()[..HEADER_LEN],
            vault[..HEADER_LEN]
        );

        assert_eq!(
            open_rotunda(&rewrapped, TEST_ROTUNDA).unwrap_err(),
            VaultError::Credential
        );
        let (by_layout, _) = open_rotunda(&rewrapped, TEST_ROTUNDA_NEW).unwrap();
        assert_eq!(by_layout.as_slice(), TEST_PLAINTEXT);
        let (by_code, reopened) =
            V4Session::open_with_recovery_code(&rewrapped, TEST_RECOVERY).unwrap();
        assert_eq!(by_code.as_slice(), TEST_PLAINTEXT);
        assert_eq!(*reopened.dek, *session.dek);
    }

    #[test]
    fn rc_05_a_recovery_code_typo_is_e_typo_without_a_kdf_run() {
        let vault = test_vault();
        let before = kdf_calls();
        let typo = TEST_RECOVERY.replacen('4', "5", 1);
        assert_eq!(
            V4Session::open_with_recovery_code(&vault, &typo).unwrap_err(),
            VaultError::Typo
        );
        // The answer depends on the typed text only, not on the vault.
        assert_eq!(
            V4Session::open_with_recovery_code(b"", &typo).unwrap_err(),
            VaultError::Typo
        );
        assert_eq!(kdf_calls(), before);
    }

    #[test]
    fn rc_06_reissued_recovery_code_replaces_only_the_recovery_slot() {
        let vault = test_vault();
        let (plain, session) = open_rotunda(&vault, TEST_ROTUNDA).unwrap();

        let new_code = RecoveryCode::generate().unwrap();
        let reissued_session = session.rewrap_recovery(&new_code).unwrap();
        let reissued = reissued_session.seal(&plain).unwrap();

        assert_eq!(*reissued_session.dek, *session.dek);
        assert_eq!(rotunda_slot_of(&reissued), rotunda_slot_of(&vault));
        assert_ne!(recovery_slot_of(&reissued), recovery_slot_of(&vault));

        assert_eq!(
            V4Session::open_with_recovery_code(&reissued, TEST_RECOVERY).unwrap_err(),
            VaultError::Credential
        );
        let (by_code, _) =
            V4Session::open_with_recovery_code(&reissued, &new_code.display_text()).unwrap();
        assert_eq!(by_code.as_slice(), TEST_PLAINTEXT);
        assert!(open_rotunda(&reissued, TEST_ROTUNDA).is_ok());
    }

    #[test]
    fn v4_errors_have_distinct_messages_and_sessions_print_no_key() {
        let messages = [
            VaultError::Format,
            VaultError::Credential,
            VaultError::Damaged,
            VaultError::Typo,
        ]
        .map(|err| err.to_string());
        for (i, message) in messages.iter().enumerate() {
            assert!(!messages[..i].contains(message));
        }
        let (_, session) = open_rotunda(&test_vault(), TEST_ROTUNDA).unwrap();
        assert!(!format!("{session:?}").contains(&format!("{:?}", *session.dek)));
    }
}
