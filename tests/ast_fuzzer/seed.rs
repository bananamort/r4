//! Deterministic seeds and iteration counts for the AST fuzzers.
//!
//! Every fuzz suite derives its streams from fixed defaults. `R4_FUZZ_SEED`
//! overrides the base seed and `R4_FUZZ_ITERATIONS` overrides the iteration
//! count for local reproduction; malformed overrides fail loudly rather than
//! silently falling back to a different run.

const DEFAULT_SEED: u64 = 0x9E37_79B9_7F4A_7C15;

/// Returns the base seed, optionally overridden by `R4_FUZZ_SEED`.
pub fn base_seed(default: u64) -> u64 {
    match std::env::var("R4_FUZZ_SEED") {
        Ok(value) => parse_seed(&value)
            .unwrap_or_else(|error| panic!("R4_FUZZ_SEED must be a u64, got `{value}`: {error}")),
        Err(std::env::VarError::NotPresent) => default,
        Err(error) => panic!("could not read R4_FUZZ_SEED: {error}"),
    }
}

fn parse_seed(value: &str) -> Result<u64, std::num::ParseIntError> {
    if let Some(hex) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        u64::from_str_radix(hex, 16)
    } else {
        value.parse::<u64>()
    }
}

/// Returns a suite seed from a default plus a stable label.
pub fn suite_seed(default: u64, label: &str) -> u64 {
    base_seed(default) ^ fnv1a(label.as_bytes())
}

/// Returns the iteration count, optionally overridden by `R4_FUZZ_ITERATIONS`.
pub fn iterations(default: usize) -> usize {
    match std::env::var("R4_FUZZ_ITERATIONS") {
        Ok(value) => {
            let iterations = value.parse::<usize>().unwrap_or_else(|error| {
                panic!("R4_FUZZ_ITERATIONS must be a positive integer, got `{value}`: {error}")
            });
            assert!(
                iterations > 0,
                "R4_FUZZ_ITERATIONS must be greater than zero"
            );
            iterations
        }
        Err(std::env::VarError::NotPresent) => default,
        Err(error) => panic!("could not read R4_FUZZ_ITERATIONS: {error}"),
    }
}

/// Mixes a suite seed and an iteration index into a stable per-iteration seed.
pub fn iteration_seed(base: u64, iteration: usize) -> u64 {
    splitmix64(base.wrapping_add((iteration as u64).wrapping_mul(DEFAULT_SEED)))
}

fn splitmix64(mut value: u64) -> u64 {
    value = value.wrapping_add(DEFAULT_SEED);
    let mut mixed = value;
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    mixed ^ (mixed >> 31)
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xCBF2_9CE4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
    }
    hash
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn iteration_seeds_are_distinct_and_stable() {
        let base = 12345;
        let seeds: Vec<u64> = (0..8)
            .map(|iteration| iteration_seed(base, iteration))
            .collect();
        assert_eq!(
            seeds,
            (0..8)
                .map(|iteration| iteration_seed(base, iteration))
                .collect::<Vec<_>>()
        );
        for (index, seed) in seeds.iter().enumerate() {
            assert!(
                seeds[..index].iter().all(|previous| previous != seed),
                "iteration seeds collided at {index}"
            );
        }
    }

    #[test]
    fn suite_labels_produce_distinct_bases() {
        assert_ne!(
            fnv1a(b"dense_generator/fuzz_single_statement"),
            fnv1a(b"readable_generator/fuzz_single_statement")
        );
    }

    #[test]
    fn seeds_accept_decimal_and_hex() {
        assert_eq!(parse_seed("42").unwrap(), 42);
        assert_eq!(parse_seed("0x2A").unwrap(), 42);
        assert_eq!(parse_seed("0X2a").unwrap(), 42);
        assert!(parse_seed("0xnothex").is_err());
        assert!(parse_seed("-1").is_err());
    }
}
