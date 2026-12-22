//! Recovery Code: 128 random bits as Crockford base32 with a check symbol.
//!
//! The entropy is read as one big-endian 128-bit integer. It is written as 26 base32
//! symbols, most significant first (so the first is at most `7`), then one mod-37 check
//! symbol, and grouped as `XXXXX-XXXXX-XXXXX-XXXXX-XXXXX-XC`.
#![cfg_attr(
    not(test),
    expect(dead_code, reason = "no screen uses the version 4 vault API yet")
)]

use std::fmt;
use zeroize::Zeroizing;

use crate::crypto::random_bytes;
use crate::envelope_v4::VaultError;

pub const ENTROPY_LEN: u8 = 16;

const DATA_SYMBOLS: usize = 26;
const TOTAL_SYMBOLS: usize = DATA_SYMBOLS + 1;
const GROUP_LEN: usize = 5;
/// The first 32 symbols encode data; the check symbol may also use the last five.
const ALPHABET: &[u8; 37] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ*~$=U";
/// Domain separator of the KDF input. Part of the file format.
const CANONICAL_PREFIX: &str = "coffer-recovery-v1:";

pub struct RecoveryCode {
    entropy: Zeroizing<[u8; ENTROPY_LEN as usize]>,
}

impl fmt::Debug for RecoveryCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RecoveryCode([REDACTED])")
    }
}

impl RecoveryCode {
    pub fn generate() -> Result<Self, String> {
        Ok(Self {
            entropy: Zeroizing::new(random_bytes()?),
        })
    }

    /// Reads a typed code: any case, spaces and hyphens ignored, `O` as `0`, `I` and `L`
    /// as `1`. Anything that is not a complete code with a matching check symbol is
    /// `VaultError::Typo`. This looks only at the text, never at a vault.
    pub fn parse(typed: &str) -> Result<Self, VaultError> {
        let mut symbols = Zeroizing::new([0u8; TOTAL_SYMBOLS]);
        let mut count = 0;
        for c in typed.chars().filter(|c| !matches!(c, ' ' | '-')) {
            *symbols.get_mut(count).ok_or(VaultError::Typo)? = symbol_value(c)?;
            count += 1;
        }
        if count != TOTAL_SYMBOLS {
            return Err(VaultError::Typo);
        }

        let (data, check) = symbols.split_at(DATA_SYMBOLS);
        if data[0] > 7 || data.iter().any(|&symbol| symbol > 31) {
            return Err(VaultError::Typo);
        }
        let mut value = Zeroizing::new(0u128);
        for &symbol in data {
            *value = (*value << 5) | u128::from(symbol);
        }
        if check != [check_value(*value)] {
            return Err(VaultError::Typo);
        }
        Ok(Self {
            entropy: Zeroizing::new(value.to_be_bytes()),
        })
    }

    /// The code as shown to the parent, with its check symbol.
    pub fn display_text(&self) -> Zeroizing<String> {
        let value = self.value();
        let mut text = Zeroizing::new(String::with_capacity(
            TOTAL_SYMBOLS + TOTAL_SYMBOLS / GROUP_LEN,
        ));
        for (i, symbol) in data_symbols(*value).enumerate() {
            if i > 0 && i % GROUP_LEN == 0 {
                text.push('-');
            }
            text.push(symbol);
        }
        text.push(symbol_char(check_value(*value)));
        text
    }

    /// The KDF input: domain separator and the 26 data symbols, without the check symbol.
    pub fn canonical(&self) -> Zeroizing<String> {
        let mut text = Zeroizing::new(String::with_capacity(CANONICAL_PREFIX.len() + DATA_SYMBOLS));
        text.push_str(CANONICAL_PREFIX);
        text.extend(data_symbols(*self.value()));
        text
    }

    fn value(&self) -> Zeroizing<u128> {
        Zeroizing::new(u128::from_be_bytes(*self.entropy))
    }
}

fn data_symbols(value: u128) -> impl Iterator<Item = char> {
    (0..DATA_SYMBOLS)
        .rev()
        .map(move |i| symbol_char(((value >> (5 * i)) & 31).to_le_bytes()[0]))
}

fn check_value(value: u128) -> u8 {
    (value % 37).to_le_bytes()[0]
}

fn symbol_char(value: u8) -> char {
    char::from(ALPHABET[usize::from(value)])
}

fn symbol_value(typed: char) -> Result<u8, VaultError> {
    let symbol = match typed.to_ascii_uppercase() {
        'O' => '0',
        'I' | 'L' => '1',
        other => other,
    };
    (0u8..)
        .zip(ALPHABET)
        .find(|(_, &candidate)| char::from(candidate) == symbol)
        .map(|(value, _)| value)
        .ok_or(VaultError::Typo)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(entropy: [u8; 16]) -> RecoveryCode {
        RecoveryCode {
            entropy: Zeroizing::new(entropy),
        }
    }

    /// `(entropy, display text)`, computed outside this code.
    const TEST_VECTORS: [(u128, &str); 4] = [
        (0, "00000-00000-00000-00000-00000-00"),
        (1, "00000-00000-00000-00000-00000-11"),
        (36, "00000-00000-00000-00000-00001-4U"),
        (u128::MAX, "7ZZZZ-ZZZZZ-ZZZZZ-ZZZZZ-ZZZZZ-Z*"),
    ];

    #[test]
    fn recovery_code_known_values_encode_and_decode() {
        for (value, text) in TEST_VECTORS {
            let encoded = code(value.to_be_bytes());
            assert_eq!(encoded.display_text().as_str(), text);
            assert_eq!(
                *RecoveryCode::parse(text).unwrap().entropy,
                value.to_be_bytes()
            );
        }
    }

    #[test]
    fn recovery_code_generated_codes_round_trip() {
        let first = RecoveryCode::generate().unwrap();
        let text = first.display_text();
        assert_eq!(text.len(), 32);
        assert_eq!(*RecoveryCode::parse(&text).unwrap().entropy, *first.entropy);
        assert_ne!(*first.entropy, *RecoveryCode::generate().unwrap().entropy);
    }

    #[test]
    fn recovery_code_canonical_text_has_the_prefix_and_no_check_symbol() {
        assert_eq!(
            code(u128::MAX.to_be_bytes()).canonical().as_str(),
            "coffer-recovery-v1:7ZZZZZZZZZZZZZZZZZZZZZZZZZ"
        );
    }

    #[test]
    fn recovery_code_input_is_normalised() {
        let value = 1u128 << 5; // Data symbols "...10".
        let expected = code(value.to_be_bytes());
        let text = expected.display_text();
        let data = text.replace('-', "");
        let check = &data[DATA_SYMBOLS..];
        for typed in [
            text.to_lowercase(),
            format!("  {}  ", text.replace('-', " - ")),
            format!("{}IO{check}", "O".repeat(24)),
            format!("{}lo{check}", "o".repeat(24)),
        ] {
            assert_eq!(
                *RecoveryCode::parse(&typed).unwrap().entropy,
                *expected.entropy,
                "{typed}"
            );
        }
    }

    #[test]
    fn rc_05_every_single_symbol_typo_is_e_typo() {
        let text = code([0xA5; 16]).display_text().replace('-', "");
        for position in 0..TOTAL_SYMBOLS {
            for &replacement in ALPHABET {
                let mut typed = text.clone().into_bytes();
                if typed[position] == replacement {
                    continue;
                }
                typed[position] = replacement;
                let typed = String::from_utf8(typed).unwrap();
                assert_eq!(RecoveryCode::parse(&typed).unwrap_err(), VaultError::Typo);
            }
        }
    }

    #[test]
    fn rc_05_malformed_codes_are_e_typo() {
        let text = code([0xA5; 16]).display_text();
        for typed in [
            String::new(),
            "-".to_owned(),
            text[..text.len() - 1].to_owned(),
            format!("{}0", *text),
            text.replacen('-', "_", 1),
            text.replacen('-', "é", 1),
            // 2^128 does not fit: its first symbol would be 8 (check symbol ~).
            format!("8{}~", "0".repeat(25)),
        ] {
            assert_eq!(
                RecoveryCode::parse(&typed).unwrap_err(),
                VaultError::Typo,
                "{typed}"
            );
        }
    }

    #[test]
    fn recovery_code_debug_output_is_redacted() {
        assert_eq!(format!("{:?}", code([7; 16])), "RecoveryCode([REDACTED])");
    }
}
