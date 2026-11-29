//! Land changing hands: the thing a spectator sees move on the map.

use mandate_engine::{Match, SeasonEvent};
use serde::Serialize;

/// Territory churn over one match.
#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct Land {
    /// Assaults made, won or lost.
    pub assaults: u32,
    /// Regions taken by assault.
    pub captured: u32,
    /// Regions handed over by treaty.
    pub ceded: u32,
    /// Assaults aimed at a bloc's original capital.
    pub capital_assaults: u32,
    /// Seasons in which at least one region changed hands.
    pub moving_seasons: u32,
}

impl Land {
    /// Count one season's events.
    pub fn add(&mut self, m: &Match, ev: &[SeasonEvent]) {
        let homes: Vec<u16> = m.state().blocs.iter().map(|b| b.home_capital).collect();
        let before = (self.captured, self.ceded);
        for e in ev {
            match e {
                SeasonEvent::Assault { region, won, .. } => {
                    self.assaults += 1;
                    self.captured += *won as u32;
                    self.capital_assaults += homes.contains(region) as u32;
                }
                SeasonEvent::Ceded { .. } => self.ceded += 1,
                _ => {}
            }
        }
        self.moving_seasons += ((self.captured, self.ceded) != before) as u32;
    }

    /// Regions that changed hands, by war or treaty.
    pub fn moved(&self) -> u32 {
        self.captured + self.ceded
    }
}
