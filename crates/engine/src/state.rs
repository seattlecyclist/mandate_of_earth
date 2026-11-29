//! Dynamic match state. Everything here is hashed after each season.

use crate::fixed::Fx;
use crate::hash::StateHasher;
use crate::map::Map;
use crate::policy::Policy;
use mandate_types::{HAZARDS, SECTORS};

/// A region's changing values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionState {
    /// Owning bloc index.
    pub owner: u8,
    /// Residents.
    pub population: Fx,
    /// Output per season.
    pub output: Fx,
    /// Wellbeing, 0 to 100.
    pub wellbeing: Fx,
    /// Infrastructure, 0 to 5.
    pub infrastructure: Fx,
    /// Capital still paying back, per sector.
    pub capital: [Fx; SECTORS],
    /// Resilience per hazard, 1 to 5.
    pub resilience: [Fx; HAZARDS],
    /// Gravity-model access.
    pub access: Fx,
    /// Founded hubs (bitmask of `HubKind`).
    pub hubs: u8,
    /// Owner's forces stationed here.
    pub forces: Fx,
    /// Garrison level, 0 to 5.
    pub garrison: u8,
    /// Seasons of unrest left after a conquest.
    pub unrest: u8,
    /// This season's care pull on neighbours (reset each season).
    pub care_pull: Fx,
    /// This season's shock loss (reset each season).
    pub loss: Fx,
    /// Bloc that held it at the start (Prosperity counts only a bloc's own land).
    pub home: u8,
}

/// Public record of deals.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Record {
    /// Pacts kept to term.
    pub kept: u16,
    /// Pacts broken.
    pub broken: u16,
    /// Defense pacts and peace treaties kept to term (also counted in `kept`).
    #[serde(default)]
    pub honoured: u16,
    /// Wars declared on a bloc it held a pact with in the last few seasons.
    #[serde(default)]
    pub truce_timing: u16,
    /// Defense pacts broken (also counted in `broken`).
    #[serde(default)]
    pub betrayals: u16,
}

/// A bloc's changing values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlocState {
    /// Treasury.
    pub treasury: Fx,
    /// Current capital region.
    pub capital: u16,
    /// Original capital region (Dominion counts these).
    pub home_capital: u16,
    /// Policy the executor plays.
    pub policy: Policy,
    /// Still holds at least one region.
    pub alive: bool,
    /// Frontier research points toward the next stage.
    pub research: Fx,
    /// Frontier stages completed, 0 to 5 (tech level in combat).
    pub stages: u8,
    /// Accumulated Renown.
    pub renown: Fx,
    /// Consecutive seasons with at least half the map's output.
    pub prosperity_streak: u8,
    /// Shock losses actually taken.
    pub losses_taken: Fx,
    /// Shock losses that would have been taken with no defences.
    pub losses_undefended: Fx,
    /// Net residents gained by migration.
    pub migrants_in: Fx,
    /// Public deal record.
    pub record: Record,
    /// Bitmask of blocs this bloc is at war with.
    pub at_war: u8,
    /// Pledges and risk dial.
    pub charter: crate::score::Charter,
    /// Has declared a war (for the pledge).
    pub declared_war: bool,
    /// A region fell below the pledged wellbeing floor.
    pub fell_below: bool,
    /// Population-weighted wellbeing at the start.
    pub wellbeing0: Fx,
    /// Gap between its best and worst region's wellbeing at the start.
    pub wb_spread0: Fx,
    /// Regions held at the start; Dominion counts only regions taken beyond these.
    pub regions0: u16,
    /// Multiplier on research earned, set at the start to even out starting potential.
    pub research_scale: Fx,
    /// Multiplier on Renown earned, set at the start to even out starting potential.
    pub renown_scale: Fx,
    /// Share of the map's output at the start; Prosperity is measured against it.
    pub output_share0: Fx,
    /// Moments held so far.
    pub moments: u8,
    /// Extra moments from shocks and being overtaken.
    pub extra_moments: u8,
    /// A war or peace offer involving this bloc earns it an extra moment.
    pub owed_moment: bool,
    /// Victory paths (bit = [`crate::victory::Path`]) on which this bloc has already set off a threat moment for its rivals.
    pub warned: u8,
    /// Assembly influence banked for lobbying (see [`crate::victory::assembly_tally`]).
    pub influence: Fx,
    /// Capital at the end of last season, to spot it being taken.
    pub capital_seen: u16,
    /// Enemy forces next to the capital outnumbered its garrison at the end of last season.
    pub capital_threat: bool,
}

/// Whole match state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    /// Seasons completed so far (0 before the first).
    pub season: u32,
    /// Regions, indexed like the map.
    pub regions: Vec<RegionState>,
    /// Blocs, indexed by seat order.
    pub blocs: Vec<BlocState>,
    /// Corridors built during play: `(a, b, bitmask of blocs that share it)`.
    pub built: Vec<(u16, u16, u8)>,
    /// Standing pacts.
    pub pacts: Vec<crate::diplomacy::Pact>,
    /// Offers awaiting an answer in the current moment.
    pub pending: Vec<crate::diplomacy::Pending>,
    /// Next offer or pact id.
    pub next_id: u32,
    /// Research needed per Frontier stage unit: starting output per bloc.
    pub research_unit: Fx,
    /// Set once a victory path ends the match.
    pub outcome: Option<crate::victory::Outcome>,
    /// Moments to hold before the next season.
    pub due: Vec<(u8, crate::moments::Due)>,
    /// For each pair of blocs (`a·n + b`), bit k set if they held a pact k seasons ago (bit 0 = the season just played).
    pub pact_seasons: Vec<u16>,
    /// Rivals that came within reach of a victory path this season: `(bloc, path)`.
    pub threats: Vec<(u8, crate::victory::Path)>,
    /// Blocs whose capital was taken (`true`) or newly came under threat (`false`) this season.
    pub capital_alerts: Vec<(u8, bool)>,
    /// Each region's weight for Dominion: its output on the map at the start. Fixed by the map.
    pub weight: Vec<Fx>,
    /// For each bloc, a bitmask of the blocs it embargoes.
    pub embargo: Vec<u8>,
    /// Assembly lobbying: `sway[voter * n + candidate]` is influence spent on that voter.
    pub sway: Vec<Fx>,
}

impl State {
    /// Opening state for a map and bloc assignment.
    pub fn new(map: &Map, owners: &[u8], n: usize) -> State {
        let regions: Vec<RegionState> = map
            .regions
            .iter()
            .zip(owners)
            .map(|(r, &o)| RegionState {
                owner: o,
                population: r.population,
                output: r.output,
                wellbeing: r.wellbeing,
                infrastructure: r.infrastructure,
                capital: [Fx::ZERO; SECTORS],
                resilience: [Fx::ONE; HAZARDS],
                access: Fx::ZERO,
                hubs: 0,
                forces: Fx::ZERO,
                garrison: if r.military_base { 2 } else { 0 },
                unrest: 0,
                care_pull: Fx::ZERO,
                loss: Fx::ZERO,
                home: o,
            })
            .collect();
        let blocs = (0..n)
            .map(|b| {
                // Capital: the bloc region with the largest city; ties go to the lowest index.
                let cap = (0..map.len())
                    .filter(|&i| owners[i] as usize == b)
                    .max_by_key(|&i| (map.regions[i].largest_city, std::cmp::Reverse(i)))
                    .unwrap_or(0) as u16;
                BlocState {
                    treasury: Fx::ZERO,
                    capital: cap,
                    home_capital: cap,
                    policy: Policy::default(),
                    alive: true,
                    research: Fx::ZERO,
                    stages: 0,
                    renown: Fx::ZERO,
                    prosperity_streak: 0,
                    losses_taken: Fx::ZERO,
                    losses_undefended: Fx::ZERO,
                    migrants_in: Fx::ZERO,
                    record: Record::default(),
                    at_war: 0,
                    charter: crate::score::Charter::default(),
                    declared_war: false,
                    fell_below: false,
                    wellbeing0: Fx::ZERO,
                    wb_spread0: Fx::ZERO,
                    output_share0: Fx::ZERO,
                    research_scale: Fx::ONE,
                    renown_scale: Fx::ONE,
                    regions0: owners.iter().filter(|&&o| o as usize == b).count() as u16,
                    moments: 0,
                    extra_moments: 0,
                    owed_moment: false,
                    warned: 0,
                    influence: Fx::ZERO,
                    capital_seen: cap,
                    capital_threat: false,
                }
            })
            .collect();
        let mut s = State {
            season: 0,
            regions,
            blocs,
            built: Vec::new(),
            pacts: Vec::new(),
            pending: Vec::new(),
            next_id: 1,
            research_unit: Fx::ZERO,
            outcome: None,
            due: Vec::new(),
            pact_seasons: vec![0; n * n],
            threats: Vec::new(),
            capital_alerts: Vec::new(),
            weight: map.regions.iter().map(|r| r.output).collect(),
            embargo: vec![0; n],
            sway: vec![Fx::ZERO; n * n],
        };
        let total: Fx = s.regions.iter().map(|r| r.output).sum();
        s.research_unit = total / Fx::int(n as i64);
        for b in 0..n {
            s.blocs[b].wellbeing0 = crate::score::weighted_wellbeing(&s, b);
            s.blocs[b].wb_spread0 = crate::score::wellbeing_spread(&s, b);
            s.blocs[b].output_share0 = s.bloc_output(b) / total.max(Fx(1));
        }
        // Standing forces: two units in each capital, one at each real base.
        for (i, r) in map.regions.iter().enumerate() {
            if r.military_base {
                s.regions[i].forces = Fx::ONE;
            }
        }
        for b in 0..n {
            let c = s.blocs[b].capital as usize;
            s.regions[c].forces += Fx::int(2);
        }
        s.refresh_access(map);
        s
    }

    /// Recompute gravity-model access `A_i = Σ Y_j / d^1.5` over corridors.
    /// Static corridors from data count for everyone; built ones only for their owners.
    pub fn refresh_access(&mut self, map: &Map) {
        for r in &mut self.regions {
            r.access = Fx::ZERO;
        }
        for c in &map.corridors {
            let (a, b) = (c.a as usize, c.b as usize);
            let ya = self.regions[a].output;
            let yb = self.regions[b].output;
            self.regions[a].access += yb / c.dist_pow;
            self.regions[b].access += ya / c.dist_pow;
        }
        for &(a, b, _) in &self.built {
            let (a, b) = (a as usize, b as usize);
            let ya = self.regions[a].output;
            let yb = self.regions[b].output;
            self.regions[a].access += yb;
            self.regions[b].access += ya;
        }
    }

    /// Output of the regions bloc `b` held at the start and still holds.
    pub fn home_output(&self, b: usize) -> Fx {
        self.regions
            .iter()
            .filter(|r| r.owner as usize == b && r.home as usize == b)
            .map(|r| r.output)
            .sum()
    }

    /// Total output of a bloc.
    pub fn bloc_output(&self, b: usize) -> Fx {
        self.regions
            .iter()
            .filter(|r| r.owner as usize == b)
            .map(|r| r.output)
            .sum()
    }

    /// True if blocs `a` and `b` are at war.
    pub fn at_war(&self, a: usize, b: usize) -> bool {
        a != b && self.blocs[a].at_war & (1 << b) != 0
    }

    /// Total forces of a bloc.
    pub fn bloc_forces(&self, b: usize) -> Fx {
        self.regions
            .iter()
            .filter(|r| r.owner as usize == b)
            .map(|r| r.forces)
            .sum()
    }

    /// Total population of a bloc.
    pub fn bloc_population(&self, b: usize) -> Fx {
        self.regions
            .iter()
            .filter(|r| r.owner as usize == b)
            .map(|r| r.population)
            .sum()
    }

    /// Hash of everything that affects later seasons.
    pub fn hash(&self) -> u64 {
        let mut h = StateHasher::default();
        h.u64(self.season as u64);
        for r in &self.regions {
            h.u64(
                r.owner as u64
                    | (r.hubs as u64) << 8
                    | (r.garrison as u64) << 16
                    | (r.unrest as u64) << 24
                    | (r.home as u64) << 32,
            );
            for v in [
                r.population,
                r.output,
                r.wellbeing,
                r.infrastructure,
                r.access,
                r.forces,
            ] {
                h.fx(v);
            }
            h.fxs(&r.capital);
            h.fxs(&r.resilience);
        }
        for b in &self.blocs {
            h.u64(
                b.capital as u64
                    | (b.home_capital as u64) << 16
                    | (b.alive as u64) << 32
                    | (b.stages as u64) << 40
                    | (b.at_war as u64) << 48,
            );
            for v in [
                b.treasury,
                b.research,
                b.renown,
                b.losses_taken,
                b.losses_undefended,
                b.migrants_in,
            ] {
                h.fx(v);
            }
            h.u64(
                b.prosperity_streak as u64
                    | (b.record.kept as u64) << 8
                    | (b.record.broken as u64) << 24,
            );
            b.policy.hash_into(&mut h);
            h.u64(b.charter.risk as u64 | (b.charter.pledges.len() as u64) << 8);
            for p in &b.charter.pledges {
                h.u64(match p {
                    crate::score::Pledge::KeepEveryPact => 1,
                    crate::score::Pledge::NeverDeclareWar => 2,
                    crate::score::Pledge::NoRegionBelow { wellbeing } => {
                        3 | (*wellbeing as u64) << 8
                    }
                });
            }
            h.u64(
                b.declared_war as u64
                    | (b.fell_below as u64) << 1
                    | (b.owed_moment as u64) << 2
                    | (b.moments as u64) << 8
                    | (b.extra_moments as u64) << 16
                    | (b.warned as u64) << 24
                    | (b.capital_threat as u64) << 32
                    | (b.capital_seen as u64) << 40,
            );
            h.fx(b.wellbeing0);
            h.fx(b.wb_spread0);
            h.fx(b.influence);
            h.u64(b.regions0 as u64);
            h.fx(b.output_share0);
            h.fx(b.research_scale);
            h.fx(b.renown_scale);
        }
        h.fx(self.research_unit);
        match self.outcome {
            Some(o) => {
                h.u64(1 | (o.winner as u64) << 8 | (o.path as u64) << 16 | (o.season as u64) << 24)
            }
            None => h.u64(0),
        }
        h.u64(self.due.len() as u64);
        for (b, d) in &self.due {
            h.u64(*b as u64 | (*d as u64) << 8);
        }
        h.u64(self.threats.len() as u64);
        for (b, p) in &self.threats {
            h.u64(*b as u64 | (*p as u64) << 8);
        }
        for &x in &self.sway {
            h.fx(x);
        }
        h.u64(self.capital_alerts.len() as u64);
        for (b, taken) in &self.capital_alerts {
            h.u64(*b as u64 | (*taken as u64) << 8);
        }
        crate::diplomacy::hash_into(self, &mut h);
        for &p in &self.pact_seasons {
            h.u64(p as u64);
        }
        for &(a, b, m) in &self.built {
            h.u64((a as u64) << 32 | (b as u64) << 16 | m as u64);
        }
        h.finish()
    }
}
