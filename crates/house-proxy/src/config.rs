//! Budget and pricing configuration. All money is in micro-dollars (1 USD = 1_000_000).

use serde::{Deserialize, Serialize};

/// One US dollar in micro-dollars.
pub const USD: u64 = 1_000_000;

/// Budget bucket a call is charged to (spec "Where the $100 goes").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Bucket {
    /// Haiku house seats in ordinary matches.
    HouseSeats,
    /// Sonnet headliners in featured matches.
    Headliner,
    /// Starter matches for new players.
    Starter,
    /// Tuning, tests and reserve.
    Tuning,
}

impl Bucket {
    /// All buckets.
    pub const ALL: [Bucket; 4] = [
        Bucket::HouseSeats,
        Bucket::Headliner,
        Bucket::Starter,
        Bucket::Tuning,
    ];
}

/// Model tier used for a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Model {
    /// Cheapest tier.
    Haiku,
    /// Mid tier.
    Sonnet,
    /// Top tier.
    Opus,
}

/// Prices per million tokens, in micro-dollars. Configurable: check the provider's price list.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Prices {
    /// Uncached input.
    pub input: u64,
    /// Output.
    pub output: u64,
    /// Cache read input.
    pub cache_read: u64,
    /// Cache write input.
    pub cache_write: u64,
}

/// Proxy configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// Hard total across all buckets.
    pub total_cap: u64,
    /// Spend allowed per UTC day.
    pub daily_cap: u64,
    /// Budget per bucket.
    pub bucket_caps: Vec<(Bucket, u64)>,
    /// Most one match may spend.
    pub per_match_cap: u64,
    /// Most starter matches one account may use.
    pub starter_matches_per_account: u32,
    /// Largest output a single call may ask for.
    pub max_output_tokens: u32,
    /// Largest prompt accepted, in bytes.
    pub max_prompt_bytes: usize,
    /// Prices for Haiku, Sonnet, Opus.
    pub prices: [Prices; 3],
}

impl Default for Config {
    /// Mike's split: $55 / $20 / $10 / $15, $100 total, $3 a day.
    fn default() -> Self {
        Self {
            total_cap: 100 * USD,
            daily_cap: 3 * USD,
            bucket_caps: vec![
                (Bucket::HouseSeats, 55 * USD),
                (Bucket::Headliner, 20 * USD),
                (Bucket::Starter, 10 * USD),
                (Bucket::Tuning, 15 * USD),
            ],
            per_match_cap: USD / 2,
            starter_matches_per_account: 3,
            max_output_tokens: 1024,
            max_prompt_bytes: 64 * 1024,
            prices: [
                Prices {
                    input: USD,
                    output: 5 * USD,
                    cache_read: USD / 10,
                    cache_write: USD * 5 / 4,
                },
                Prices {
                    input: 3 * USD,
                    output: 15 * USD,
                    cache_read: USD * 3 / 10,
                    cache_write: USD * 15 / 4,
                },
                Prices {
                    input: 5 * USD,
                    output: 25 * USD,
                    cache_read: USD / 2,
                    cache_write: USD * 25 / 4,
                },
            ],
        }
    }
}

impl Config {
    /// Model tier for a bucket: Sonnet for headliners, Haiku otherwise.
    pub fn model_for(&self, b: Bucket) -> Model {
        if b == Bucket::Headliner {
            Model::Sonnet
        } else {
            Model::Haiku
        }
    }

    /// Price row for a model.
    pub fn prices(&self, m: Model) -> Prices {
        self.prices[m as usize]
    }

    /// Cap for a bucket (0 if unlisted).
    pub fn bucket_cap(&self, b: Bucket) -> u64 {
        self.bucket_caps
            .iter()
            .find(|(k, _)| *k == b)
            .map_or(0, |(_, v)| *v)
    }
}
