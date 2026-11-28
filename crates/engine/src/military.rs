//! War (spec §2, "Military: how war works"): the executor's military actions
//! and the combat they trigger. War and peace are only declared at moments;
//! between moments this code carries out the bloc's war plan.

use crate::events::SeasonEvent;
use crate::fixed::Fx;
use crate::map::{hub_bit, Map};
use crate::rng::Rng;
use crate::state::State;
use crate::tuning::Tuning;
use mandate_types::{HubKind, Sector};
use std::collections::VecDeque;

/// Residents in millions, for force sizes.
fn millions(p: Fx) -> Fx {
    p / Fx::int(1_000_000)
}

/// Supply at a region for a bloc: 1.0 at its own base or port, falling to 0.5 six links away.
pub fn supply(map: &Map, s: &State, b: usize, at: usize) -> Fx {
    let is_depot = |i: usize| {
        s.regions[i].owner as usize == b
            && (map.regions[i].military_base
                || map.regions[i].port
                || s.regions[i].hubs & hub_bit(HubKind::Port) != 0)
    };
    let mut dist = vec![u8::MAX; s.regions.len()];
    let mut q = VecDeque::new();
    for i in 0..s.regions.len() {
        if is_depot(i) {
            dist[i] = 0;
            q.push_back(i);
        }
    }
    while let Some(i) = q.pop_front() {
        if i == at || dist[i] >= 6 {
            break;
        }
        for &j in &map.adj[i] {
            let j = j as usize;
            if dist[j] == u8::MAX && (s.regions[j].owner as usize == b || j == at) {
                dist[j] = dist[i] + 1;
                q.push_back(j);
            }
        }
    }
    let d = dist[at].min(6) as i64;
    Fx::ONE - Fx::ratio(d, 12)
}

/// Defence of a region as its owner would hold it.
pub fn defence(map: &Map, t: &Tuning, s: &State, i: usize) -> Fx {
    let r = &s.regions[i];
    let owner = r.owner as usize;
    let militia = t.militia * millions(r.population).sqrt();
    let mut d = r.forces.max(militia)
        * map.regions[i].terrain
        * (Fx::ONE + t.garrison_bonus * Fx::int(r.garrison as i64))
        * (Fx::ONE + t.tech_bonus * Fx::int(s.blocs[owner].stages as i64));
    if s.blocs[owner].capital as usize == i {
        d = d * t.capital_defence;
    }
    d
}

/// Attack strength of a bloc's forces staged at `from`.
pub fn attack(map: &Map, t: &Tuning, s: &State, b: usize, from: usize, target: usize) -> Fx {
    s.regions[from].forces
        * supply(map, s, b, target)
        * (Fx::ONE + t.tech_bonus * Fx::int(s.blocs[b].stages as i64))
}

/// Pay upkeep from the treasury; an army the treasury can't pay loses a tenth of its strength.
pub fn upkeep(t: &Tuning, s: &mut State) {
    for b in 0..s.blocs.len() {
        let forces = s.bloc_forces(b);
        if !forces.is_pos() {
            continue;
        }
        let n = s.regions.iter().filter(|r| r.owner as usize == b).count() as i64;
        let cost = t.upkeep * forces * s.bloc_output(b) / Fx::int(n.max(1));
        if s.blocs[b].treasury >= cost {
            s.blocs[b].treasury -= cost;
        } else {
            s.blocs[b].treasury = Fx::ZERO;
            for r in s.regions.iter_mut().filter(|r| r.owner as usize == b) {
                r.forces -= r.forces / Fx::int(10);
            }
        }
    }
}

/// Context the executor hands over for one military action.
pub struct Act<'a> {
    /// Map.
    pub map: &'a Map,
    /// Tuning.
    pub t: &'a Tuning,
    /// Acting bloc.
    pub b: usize,
    /// Treasury the bloc must keep.
    pub floor: Fx,
}

impl Act<'_> {
    fn spend(&self, s: &mut State, cost: Fx) -> bool {
        let tr = &mut s.blocs[self.b].treasury;
        if *tr - cost >= self.floor {
            *tr -= cost;
            true
        } else {
            false
        }
    }

    fn own(&self, s: &State, i: usize) -> bool {
        s.regions[i].owner as usize == self.b
    }

    /// Enemy regions this bloc could attack, policy fronts first, then every border region of a bloc it's at war with.
    fn targets(&self, s: &State) -> Vec<usize> {
        let mut out: Vec<usize> = Vec::new();
        let hostile = |i: usize| s.at_war(self.b, s.regions[i].owner as usize);
        for &f in &s.blocs[self.b].policy.fronts {
            if hostile(f as usize) {
                out.push(f as usize);
            }
        }
        for i in 0..s.regions.len() {
            if hostile(i)
                && !out.contains(&i)
                && self.map.adj[i].iter().any(|&j| self.own(s, j as usize))
            {
                out.push(i);
            }
        }
        out
    }

    /// The own neighbour of `target` with the most forces (ties: lowest index).
    fn staging(&self, s: &State, target: usize) -> Option<usize> {
        self.map.adj[target]
            .iter()
            .map(|&j| j as usize)
            .filter(|&j| self.own(s, j))
            .max_by_key(|&j| (s.regions[j].forces, std::cmp::Reverse(j)))
    }

    /// One military step. Returns the action points used (0 if nothing was possible).
    pub fn step(&self, s: &mut State, ap: i64, rng: &mut Rng, ev: &mut Vec<SeasonEvent>) -> i64 {
        let targets = self.targets(s);
        if targets.is_empty() {
            return self.peacetime(s, ev);
        }
        // 1. Assault: of the targets we can beat at an average roll, the best odds
        //    (policy fronts win ties by coming first).
        if ap >= 2 {
            let mut best: Option<(Fx, usize, usize)> = None;
            for &tg in &targets {
                let Some(from) = self.staging(s, tg) else {
                    continue;
                };
                let a = attack(self.map, self.t, s, self.b, from, tg);
                let d = defence(self.map, self.t, s, tg);
                let odds = a / d.max(Fx(1));
                if a > self.t.assault_margin * d && best.is_none_or(|(o, ..)| odds > o) {
                    best = Some((odds, from, tg));
                }
            }
            if let Some((_, from, tg)) = best {
                self.assault(s, from, tg, rng, ev);
                return 2;
            }
        }
        // 2. Pick a goal: the first policy front, else the weakest target.
        let fronts = &s.blocs[self.b].policy.fronts;
        let goal = targets
            .iter()
            .copied()
            .find(|t| fronts.contains(&(*t as u16)))
            .or_else(|| {
                targets
                    .iter()
                    .copied()
                    .min_by_key(|&t| (defence(self.map, self.t, s, t), t))
            });
        let Some(stage) = goal.and_then(|g| self.staging(s, g)) else {
            return 0;
        };
        // 3. March forces one step toward the goal's staging region.
        if let Some((from, to)) = self.march_step(s, &[stage]) {
            let f = s.regions[from].forces;
            s.regions[from].forces = Fx::ZERO;
            s.regions[to].forces += f;
            ev.push(SeasonEvent::March {
                bloc: self.b as u8,
                from: from as u16,
                to: to as u16,
                forces: f,
            });
            return 1;
        }
        // 4. Raise at the staging region.
        i64::from(self.raise(s, stage, ev))
    }

    /// Find a region holding forces away from the front and its next hop toward it.
    fn march_step(&self, s: &State, front: &[usize]) -> Option<(usize, usize)> {
        let n = s.regions.len();
        let mut dist = vec![u16::MAX; n];
        let mut q = VecDeque::new();
        for &f in front {
            if dist[f] == u16::MAX {
                dist[f] = 0;
                q.push_back(f);
            }
        }
        while let Some(i) = q.pop_front() {
            for &j in &self.map.adj[i] {
                let j = j as usize;
                if dist[j] == u16::MAX && self.own(s, j) {
                    dist[j] = dist[i] + 1;
                    q.push_back(j);
                }
            }
        }
        let capital = s.blocs[self.b].capital as usize;
        let from = (0..n)
            .filter(|&i| self.own(s, i) && dist[i] != u16::MAX && dist[i] > 0 && i != capital)
            .filter(|&i| s.regions[i].forces > Fx::ONE)
            .max_by_key(|&i| (s.regions[i].forces, std::cmp::Reverse(i)))?;
        let to = self.map.adj[from]
            .iter()
            .map(|&j| j as usize)
            .find(|&j| dist[j] < dist[from])?;
        Some((from, to))
    }

    fn raise(&self, s: &mut State, at: usize, ev: &mut Vec<SeasonEvent>) -> bool {
        if !self.spend(s, s.regions[at].output * self.t.raise_cost) {
            return false;
        }
        let info = &self.map.regions[at];
        let making = Sector::Making as usize;
        let bonus = Fx::ONE + Fx::int(2) * info.sectors[making] * info.lq_sqrt[making];
        let f = self.t.raise_forces
            * millions(s.regions[at].population)
                .sqrt()
                .max(Fx::ratio(1, 4))
            * bonus;
        s.regions[at].forces += f;
        ev.push(SeasonEvent::Raise {
            bloc: self.b as u8,
            region: at as u16,
            forces: f,
        });
        true
    }

    fn garrison(&self, s: &mut State, at: usize, ev: &mut Vec<SeasonEvent>) -> bool {
        if s.regions[at].garrison >= 5
            || !self.spend(s, s.regions[at].output * self.t.garrison_cost)
        {
            return false;
        }
        s.regions[at].garrison += 1;
        ev.push(SeasonEvent::Garrison {
            bloc: self.b as u8,
            region: at as u16,
            level: s.regions[at].garrison,
        });
        true
    }

    /// At peace: garrison the regions the plan holds, then the most exposed border, then build forces at the capital.
    fn peacetime(&self, s: &mut State, ev: &mut Vec<SeasonEvent>) -> i64 {
        let hold: Vec<usize> = s.blocs[self.b]
            .policy
            .hold
            .iter()
            .map(|&h| h as usize)
            .collect();
        for h in hold {
            if self.own(s, h) && s.regions[h].garrison < 5 && self.garrison(s, h, ev) {
                return 1;
            }
        }
        let exposed = (0..s.regions.len())
            .filter(|&i| self.own(s, i) && s.regions[i].garrison < 3)
            .filter(|&i| self.map.adj[i].iter().any(|&j| !self.own(s, j as usize)))
            .max_by_key(|&i| (s.regions[i].output, std::cmp::Reverse(i)));
        if let Some(i) = exposed {
            if self.garrison(s, i, ev) {
                return 1;
            }
        }
        let cap = s.blocs[self.b].capital as usize;
        i64::from(self.raise(s, cap, ev))
    }

    /// `attack > margin · defend · (0.9 + 0.2u)` takes the region. Both sides lose
    /// forces in proportion to the other's strength.
    fn assault(
        &self,
        s: &mut State,
        from: usize,
        tg: usize,
        rng: &mut Rng,
        ev: &mut Vec<SeasonEvent>,
    ) {
        let t = self.t;
        let a = attack(self.map, t, s, self.b, from, tg);
        let d = defence(self.map, t, s, tg);
        let roll = Fx::ratio(9, 10) + Fx::ratio(2, 10) * rng.unit();
        let won = a > t.assault_margin * d * roll;
        let ratio_ad = (d / a.max(Fx(1))).min(Fx::ONE);
        let ratio_da = (a / d.max(Fx(1))).min(Fx::ONE);
        let att_left = s.regions[from].forces - s.regions[from].forces * t.combat_losses * ratio_ad;
        let def_left = s.regions[tg].forces - s.regions[tg].forces * t.combat_losses * ratio_da;
        let defender = s.regions[tg].owner as usize;
        ev.push(SeasonEvent::Assault {
            bloc: self.b as u8,
            from: from as u16,
            region: tg as u16,
            attack: a,
            defence: d,
            won,
        });
        if !won {
            s.regions[from].forces = att_left.max(Fx::ZERO);
            s.regions[tg].forces = def_left.max(Fx::ZERO);
            return;
        }
        // Defenders fall back to a neighbouring region they still hold, or are lost.
        let retreat = self.map.adj[tg]
            .iter()
            .map(|&j| j as usize)
            .find(|&j| s.regions[j].owner as usize == defender);
        if let Some(j) = retreat {
            s.regions[j].forces += def_left.max(Fx::ZERO);
        }
        s.regions[from].forces = Fx::ZERO;
        conquer(self.map, t, s, tg, self.b, retreat);
        s.regions[tg].forces = att_left.max(Fx::ZERO);
    }
}

/// Transfer a region: wellbeing falls, some residents flee, unrest starts, and a lost capital moves.
pub fn conquer(map: &Map, t: &Tuning, s: &mut State, i: usize, to: usize, flee_to: Option<usize>) {
    let from = s.regions[i].owner as usize;
    let r = &mut s.regions[i];
    r.owner = to as u8;
    r.garrison = 0;
    r.unrest = t.unrest_seasons;
    r.wellbeing = (r.wellbeing - t.conquest_wellbeing).max(Fx::ZERO);
    let fled = r.population * t.conquest_flee;
    let per_head = r.output / r.population.max(Fx::ONE);
    if let Some(j) = flee_to {
        r.population -= fled;
        r.output -= per_head * fled;
        s.regions[j].population += fled;
        s.regions[j].output += per_head * fled;
    }
    if s.blocs[from].capital as usize == i {
        // The capital moves to the largest city the old owner still holds.
        if let Some(c) = (0..s.regions.len())
            .filter(|&k| s.regions[k].owner as usize == from)
            .max_by_key(|&k| (map.regions[k].largest_city, std::cmp::Reverse(k)))
        {
            s.blocs[from].capital = c as u16;
        }
    }
    // Retaking your own home capital restores it.
    if s.blocs[to].home_capital as usize == i {
        s.blocs[to].capital = i as u16;
    }
}

/// End-of-season unrest: conquered regions lose wellbeing until held for a few seasons.
pub fn settle(s: &mut State) {
    for r in &mut s.regions {
        if r.unrest > 0 {
            r.unrest -= 1;
            r.wellbeing = (r.wellbeing - Fx::int(2)).max(Fx::ZERO);
        }
    }
}
