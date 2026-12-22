//! Argon2id key derivation: accepted parameters, working memory and calibration.
//!
//! Every run uses working memory owned by this module, which is wiped when the run ends,
//! whether it succeeds or fails.
//!
//! The floor and ceiling are part of the version 4 file format (see `envelope_v4`).

use argon2::{Algorithm, Argon2, Block, Params, Version};
use std::fmt;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

use crate::crypto::{KEY_LEN, SALT_LEN};

/// Argon2id cost parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KdfParams {
    pub m_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

/// Used by new version 4 vaults unless calibration picks a smaller `m_kib`.
pub const KDF_DEFAULT: KdfParams = KdfParams {
    m_kib: 256 * 1024,
    t_cost: 3,
    p_cost: 1,
};

/// Lowest parameters a version 4 vault may store.
pub const KDF_FLOOR: KdfParams = KdfParams {
    m_kib: 64 * 1024,
    t_cost: 3,
    p_cost: 1,
};

/// Highest parameters a version 4 vault may store.
pub const KDF_CEILING: KdfParams = KdfParams {
    m_kib: 1024 * 1024,
    t_cost: 10,
    p_cost: 4,
};

/// Memory sizes calibration chooses from, largest first. The last one is the floor.
const LADDER_M_KIB: [u32; 5] = [256 * 1024, 192 * 1024, 128 * 1024, 96 * 1024, 64 * 1024];

/// Longest acceptable single run, except at the floor.
const T_MAX: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KdfError {
    /// The parameters are below the floor or above the ceiling. Nothing was run.
    OutOfBounds,
    /// The working memory could not be allocated.
    OutOfMemory,
    Failed(String),
}

impl fmt::Display for KdfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfBounds => f.write_str("key derivation parameters are out of range"),
            Self::OutOfMemory => f.write_str("key derivation failed: out of memory"),
            Self::Failed(err) => f.write_str(err),
        }
    }
}

#[cfg(test)]
thread_local! {
    static KDF_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Argon2id runs started on the calling thread so far.
#[cfg(test)]
pub(crate) fn kdf_calls() -> usize {
    KDF_CALLS.get()
}

/// The one place the version 4 floor and ceiling are compared.
pub(crate) fn check_bounds(kdf: KdfParams) -> Result<(), KdfError> {
    if (KDF_FLOOR.m_kib..=KDF_CEILING.m_kib).contains(&kdf.m_kib)
        && (KDF_FLOOR.t_cost..=KDF_CEILING.t_cost).contains(&kdf.t_cost)
        && (KDF_FLOOR.p_cost..=KDF_CEILING.p_cost).contains(&kdf.p_cost)
    {
        Ok(())
    } else {
        Err(KdfError::OutOfBounds)
    }
}

/// Derives a version 4 key. Parameters outside the accepted range are refused before any work.
pub(crate) fn derive_key(
    secret: &str,
    salt: &[u8; SALT_LEN],
    kdf: KdfParams,
) -> Result<Zeroizing<[u8; KEY_LEN]>, KdfError> {
    check_bounds(kdf)?;
    argon2id(secret, salt, kdf)
}

/// Derives a 32-byte key from the credential using Argon2id, without the version 4 bounds:
/// versions 2 and 3 have fixed parameters of their own.
/// The salt must be unique per file or key slot (stored alongside the ciphertext).
/// The returned key is zeroized when dropped so it does not linger in memory.
pub(crate) fn argon2id(
    secret: &str,
    salt: &[u8; SALT_LEN],
    kdf: KdfParams,
) -> Result<Zeroizing<[u8; KEY_LEN]>, KdfError> {
    let params = Params::new(kdf.m_kib, kdf.t_cost, kdf.p_cost, Some(KEY_LEN))
        .map_err(|e| KdfError::Failed(format!("argon2 params: {e}")))?;

    #[cfg(test)]
    KDF_CALLS.set(KDF_CALLS.get() + 1);

    let mut memory = working_memory(params.block_count())?;
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into_with_memory(
            secret.as_bytes(),
            salt,
            key.as_mut(),
            memory.as_mut_slice(),
        )
        .map_err(|e| KdfError::Failed(format!("key derivation failed: {e}")))?;
    Ok(key)
}

/// Zeroed Argon2 blocks that are wiped on drop.
fn working_memory(block_count: usize) -> Result<Zeroizing<Vec<Block>>, KdfError> {
    let mut blocks = Zeroizing::new(Vec::new());
    blocks
        .try_reserve_exact(block_count)
        .map_err(|_| KdfError::OutOfMemory)?;
    // Stays within the reserved capacity, so this does not allocate.
    blocks.resize(block_count, Block::new());
    Ok(blocks)
}

/// The parameters calibration chose and how long one run took with them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Calibration {
    pub params: KdfParams,
    /// Can exceed `T_MAX` only when `params` is the floor.
    pub run_time: Duration,
}

impl Calibration {
    /// Whether even the lowest accepted cost is slow on this computer.
    pub fn is_slow(&self) -> bool {
        self.run_time > T_MAX
    }
}

/// Picks the parameters for a new vault on this computer. Takes several Argon2id runs, so
/// call it off the UI thread.
pub fn calibrate_this_computer() -> Result<Calibration, KdfError> {
    let started = Instant::now();
    calibrate(
        || started.elapsed(),
        |params| derive_key("calibration", &[0; SALT_LEN], params).map(drop),
    )
}

/// Picks the largest ladder rung that runs within `T_MAX`, or the floor if none does.
///
/// `now` reads a monotonic clock and `run` does one Argon2id run. One run at the floor
/// predicts the time at each rung, since time grows in proportion to memory. Rungs predicted
/// to fit are then measured from the largest down; one that is too slow or cannot get its
/// memory is skipped. Fails only if the floor itself cannot run, or on an error other than
/// memory.
fn calibrate(
    now: impl Fn() -> Duration,
    mut run: impl FnMut(KdfParams) -> Result<(), KdfError>,
) -> Result<Calibration, KdfError> {
    let mut timed = |params| {
        let start = now();
        run(params)?;
        Ok(now().saturating_sub(start))
    };

    let floor_time: Duration = timed(KDF_FLOOR)?;
    for m_kib in LADDER_M_KIB {
        let predicted = floor_time.saturating_mul(m_kib) / KDF_FLOOR.m_kib;
        if m_kib <= KDF_FLOOR.m_kib || predicted > T_MAX {
            continue;
        }
        let params = KdfParams {
            m_kib,
            ..KDF_DEFAULT
        };
        match timed(params) {
            Ok(run_time) if run_time <= T_MAX => return Ok(Calibration { params, run_time }),
            Ok(_) | Err(KdfError::OutOfMemory) => {}
            Err(err) => return Err(err),
        }
    }
    Ok(Calibration {
        params: KDF_FLOOR,
        run_time: floor_time,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    /// A computer with a made-up speed and memory size. Runs only move its clock.
    struct FakeComputer {
        clock: Cell<Duration>,
        /// Time for one run with this many MiB.
        run_time: fn(u32) -> Duration,
        /// Runs above this many MiB fail to allocate.
        memory_mib: u32,
        /// The MiB of every run attempted, in order.
        runs: RefCell<Vec<u32>>,
    }

    impl FakeComputer {
        fn new(run_time: fn(u32) -> Duration, memory_mib: u32) -> Self {
            Self {
                clock: Cell::new(Duration::from_secs(1000)),
                run_time,
                memory_mib,
                runs: RefCell::new(Vec::new()),
            }
        }

        /// The outcome with `m` in MiB, and the runs it took.
        fn calibrate(&self) -> (Result<u32, KdfError>, Vec<u32>) {
            let outcome = calibrate(
                || self.clock.get(),
                |params| {
                    assert_eq!(check_bounds(params), Ok(()));
                    assert_eq!((params.t_cost, params.p_cost), (3, 1));
                    let mib = params.m_kib / 1024;
                    self.runs.borrow_mut().push(mib);
                    if mib > self.memory_mib {
                        return Err(KdfError::OutOfMemory);
                    }
                    self.clock.set(self.clock.get() + (self.run_time)(mib));
                    Ok(())
                },
            );
            if let Ok(chosen) = outcome {
                assert_eq!(chosen.run_time, (self.run_time)(chosen.params.m_kib / 1024));
            }
            (
                outcome.map(|chosen| chosen.params.m_kib / 1024),
                self.runs.take(),
            )
        }
    }

    const PLENTY: u32 = 1024;

    #[test]
    fn en_09_a_fast_computer_gets_the_default() {
        let fast = FakeComputer::new(|mib| Duration::from_millis(2) * mib, PLENTY);
        assert_eq!(fast.calibrate(), (Ok(256), vec![64, 256]));
        assert_eq!(LADDER_M_KIB[0], KDF_DEFAULT.m_kib);
        assert_eq!(LADDER_M_KIB[4], KDF_FLOOR.m_kib);
    }

    #[test]
    fn en_09_a_slow_clock_gets_the_floor_even_above_the_time_limit() {
        // 64 s at the floor: nothing larger is even tried.
        let slow = FakeComputer::new(|mib| Duration::from_secs(1) * mib, PLENTY);
        assert_eq!(slow.calibrate(), (Ok(64), vec![64]));
    }

    #[test]
    fn en_09_out_of_memory_at_256_steps_down_to_192() {
        let small = FakeComputer::new(|mib| Duration::from_millis(2) * mib, 255);
        assert_eq!(small.calibrate(), (Ok(192), vec![64, 256, 192]));
    }

    #[test]
    fn en_09_the_first_rung_tried_is_the_largest_predicted_to_fit() {
        // Exactly 2.0 s is accepted at each rung; a little more is not.
        for (at_limit, over_limit, rung, next) in [
            (
                FakeComputer::new(|mib| Duration::from_secs(2) * mib / 192, PLENTY),
                FakeComputer::new(|mib| Duration::from_millis(2010) * mib / 192, PLENTY),
                192,
                128,
            ),
            (
                FakeComputer::new(|mib| Duration::from_secs(2) * mib / 128, PLENTY),
                FakeComputer::new(|mib| Duration::from_millis(2010) * mib / 128, PLENTY),
                128,
                96,
            ),
        ] {
            assert_eq!(at_limit.calibrate(), (Ok(rung), vec![64, rung]));
            assert_eq!(over_limit.calibrate(), (Ok(next), vec![64, next]));
        }
    }

    #[test]
    fn en_09_a_rung_measured_over_the_time_limit_steps_down() {
        // Much slower above 128 MiB than the run at the floor predicts.
        let uneven = |mib| Duration::from_millis(if mib > 128 { 2001 } else { 100 });
        let computer = FakeComputer::new(uneven, PLENTY);
        assert_eq!(computer.calibrate(), (Ok(128), vec![64, 256, 192, 128]));
    }

    #[test]
    fn en_09_never_goes_below_the_floor() {
        // Every larger rung fails: the floor is used and nothing smaller is tried.
        let tight = FakeComputer::new(|_| Duration::from_millis(100), 64);
        assert_eq!(tight.calibrate(), (Ok(64), vec![64, 256, 192, 128, 96]));

        let uneven = |mib| Duration::from_secs(if mib > 64 { 3 } else { 0 });
        let computer = FakeComputer::new(uneven, PLENTY);
        assert_eq!(computer.calibrate(), (Ok(64), vec![64, 256, 192, 128, 96]));

        // Not even the floor fits: an error, not a smaller setting.
        let tiny = FakeComputer::new(|_| Duration::from_millis(100), 63);
        assert_eq!(tiny.calibrate(), (Err(KdfError::OutOfMemory), vec![64]));
    }

    #[test]
    fn en_09_other_failures_are_reported_instead_of_stepping_down() {
        let failure = KdfError::Failed("test".to_owned());
        let outcome = calibrate(
            || Duration::ZERO,
            |params| {
                if params == KDF_FLOOR {
                    Ok(())
                } else {
                    Err(failure.clone())
                }
            },
        );
        assert_eq!(outcome, Err(failure));
    }

    #[test]
    fn bounds_accept_the_floor_the_default_and_the_ceiling() {
        for kdf in [KDF_FLOOR, KDF_DEFAULT, KDF_CEILING] {
            assert_eq!(check_bounds(kdf), Ok(()), "{kdf:?}");
        }
    }

    #[test]
    fn derive_key_refuses_out_of_bounds_parameters_without_a_run() {
        let KdfParams {
            m_kib,
            t_cost,
            p_cost,
        } = KDF_FLOOR;
        let before = kdf_calls();
        for (m_kib, t_cost, p_cost) in [
            (KDF_FLOOR.m_kib - 1, t_cost, p_cost),
            (KDF_CEILING.m_kib + 1, t_cost, p_cost),
            (m_kib, KDF_FLOOR.t_cost - 1, p_cost),
            (m_kib, KDF_CEILING.t_cost + 1, p_cost),
            (m_kib, t_cost, KDF_FLOOR.p_cost - 1),
            (m_kib, t_cost, KDF_CEILING.p_cost + 1),
        ] {
            let kdf = KdfParams {
                m_kib,
                t_cost,
                p_cost,
            };
            let outcome = derive_key("test", &[7; SALT_LEN], kdf);
            assert_eq!(outcome.unwrap_err(), KdfError::OutOfBounds, "{kdf:?}");
        }
        assert_eq!(kdf_calls(), before);
    }

    #[test]
    fn derive_key_matches_argon2_with_its_own_memory() {
        // Several lanes too: no other test derives a key with p > 1.
        for p_cost in [1, 4] {
            let kdf = KdfParams {
                p_cost,
                ..KDF_FLOOR
            };
            let params = Params::new(kdf.m_kib, kdf.t_cost, kdf.p_cost, Some(KEY_LEN)).unwrap();
            let mut expected = [0u8; KEY_LEN];
            Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
                .hash_password_into(b"test", &[7; SALT_LEN], &mut expected)
                .unwrap();

            let before = kdf_calls();
            let key = derive_key("test", &[7; SALT_LEN], kdf).unwrap();
            assert_eq!(*key, expected);
            assert_eq!(kdf_calls() - before, 1);
        }
    }

    #[test]
    fn working_memory_that_cannot_be_allocated_is_an_error() {
        // More bytes than an allocation can have, so this fails the same way everywhere.
        let outcome = working_memory(usize::MAX / Block::SIZE);
        assert_eq!(outcome.map(drop), Err(KdfError::OutOfMemory));
        assert_eq!(working_memory(8).unwrap().len(), 8);
    }

    /// Run with
    /// `cargo test --release --locked -- --ignored kdf_calibration_report --nocapture`.
    #[test]
    #[ignore = "benchmark: prints Argon2id run times for this computer"]
    fn kdf_calibration_report() {
        const RUNS: usize = 3;

        let seconds = |time: Duration| format!("{:.3}", time.as_secs_f64());
        println!("CPU: {}", cpu());
        println!("RAM: {}", ram());
        println!("OS:  {} {}", std::env::consts::OS, std::env::consts::ARCH);
        if cfg!(debug_assertions) {
            println!("Debug build: these times do not apply to the released app.");
        }
        println!();
        println!("| m (MiB) | t | p | run times (s) | min (s) |");
        println!("|--------:|--:|--:|---------------|--------:|");
        for m_kib in LADDER_M_KIB {
            let kdf = KdfParams {
                m_kib,
                ..KDF_DEFAULT
            };
            let times: Result<Vec<Duration>, KdfError> = (0..RUNS)
                .map(|_| {
                    let start = Instant::now();
                    derive_key("calibration", &[0; SALT_LEN], kdf)?;
                    Ok(start.elapsed())
                })
                .collect();
            let (runs, min) = match times {
                Ok(times) => (
                    times
                        .iter()
                        .copied()
                        .map(seconds)
                        .collect::<Vec<_>>()
                        .join(", "),
                    times.into_iter().min().map(seconds).unwrap_or_default(),
                ),
                Err(err) => (err.to_string(), "-".to_owned()),
            };
            println!(
                "| {} | {} | {} | {runs} | {min} |",
                kdf.m_kib / 1024,
                kdf.t_cost,
                kdf.p_cost
            );
        }

        let chosen = calibrate_this_computer().unwrap();
        println!();
        println!(
            "Chosen rung: {} MiB, t = {}, p = {} ({} s per run, limit {} s)",
            chosen.params.m_kib / 1024,
            chosen.params.t_cost,
            chosen.params.p_cost,
            seconds(chosen.run_time),
            seconds(T_MAX)
        );
        assert_eq!(check_bounds(chosen.params), Ok(()));
    }

    fn cpu() -> String {
        let name = if cfg!(windows) {
            powershell("(Get-CimInstance Win32_Processor).Name")
        } else if cfg!(target_os = "macos") {
            command_output("sysctl", &["-n", "machdep.cpu.brand_string"])
        } else {
            proc_field("/proc/cpuinfo", "model name")
        };
        let threads = std::thread::available_parallelism()
            .map_or_else(|_| "unknown".to_owned(), |n| n.to_string());
        format!(
            "{} ({threads} threads)",
            name.unwrap_or_else(|| "unknown".to_owned())
        )
    }

    fn ram() -> String {
        let mib = if cfg!(windows) {
            powershell("(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory")
                .and_then(|bytes| bytes.parse::<u64>().ok())
                .map(|bytes| bytes / 1024 / 1024)
        } else if cfg!(target_os = "macos") {
            command_output("sysctl", &["-n", "hw.memsize"])
                .and_then(|bytes| bytes.parse::<u64>().ok())
                .map(|bytes| bytes / 1024 / 1024)
        } else {
            proc_field("/proc/meminfo", "MemTotal")
                .and_then(|total| total.strip_suffix(" kB")?.parse::<u64>().ok())
                .map(|kib| kib / 1024)
        };
        mib.map_or_else(|| "unknown".to_owned(), |mib| format!("{mib} MiB"))
    }

    /// The first `name : value` line of a Linux `/proc` file.
    fn proc_field(path: &str, name: &str) -> Option<String> {
        let text = std::fs::read_to_string(path).ok()?;
        text.lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(key, _)| key.trim() == name)
            .map(|(_, value)| value.trim().to_owned())
    }

    fn powershell(expression: &str) -> Option<String> {
        command_output("powershell", &["-NoProfile", "-Command", expression])
    }

    fn command_output(program: &str, args: &[&str]) -> Option<String> {
        let output = std::process::Command::new(program)
            .args(args)
            .output()
            .ok()?;
        let text = String::from_utf8(output.stdout).ok()?.trim().to_owned();
        (output.status.success() && !text.is_empty()).then_some(text)
    }
}
