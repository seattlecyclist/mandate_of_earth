//! The policy executor (spec §4 and §6): turns a bloc's policy into exact
//! actions every season, with fixed tie-breaks, so the same policy on the same
//! state always gives the same moves.

use crate::events::SeasonEvent;
use crate::fixed::Fx;
use crate::map::{hub_bit, Map};
use crate::military;
use crate::policy::KINDS;
use crate::rng::{Rng, Stream};
use crate::state::State;
use crate::tuning::Tuning;
use mandate_types::{Hazard, HubKind, Sector, HAZARDS, SECTORS};

/// AP cost per action family.
const AP_COST: [i64; KINDS] = [1, 2, 1, 3, 1, 1];

/// Action points for a bloc this season: 3 + ⌊mean infrastructure⌋, at most 6,
/// minus one while its home capital is held by someone else.
pub fn action_points(state: &State, b: usize) -> i64 {
    let (mut sum, mut n) = (Fx::ZERO, 0i64);
    for r in state.regions.iter().filter(|r| r.owner as usize == b) {
        sum += r.infrastructure;
        n += 1;
    }
    if n == 0 {
        return 0;
    }
    let mut ap = (3 + (sum / Fx::int(n)).floor()).min(6);
    let home = state.blocs[b].home_capital as usize;
    if state.regions[home].owner as usize != b {
        ap -= 1;
    }
    ap.max(1)
}

struct Ctx<'a> {
    map: &'a Map,
    t: &'a Tuning,
    b: usize,
    floor: Fx,
    bloc_y: Fx,
}

impl Ctx<'_> {
    fn spend(&self, s: &mut State, cost: Fx) -> bool {
        let tr = &mut s.blocs[self.b].treasury;
        if cost.is_pos() && *tr - cost >= self.floor {
            *tr -= cost;
            true
        } else {
            false
        }
    }

    /// Own regions in preference order: policy targets first, then by `score` (highest first), ties by index.
    fn pick<F: Fn(&State, usize) -> Option<Fx>>(&self, s: &State, score: F) -> Option<usize> {
        let p = &s.blocs[self.b].policy;
        for &t in &p.targets {
            let t = t as usize;
            if s.regions[t].owner as usize == self.b && score(s, t).is_some() {
                return Some(t);
            }
        }
        let mut best: Option<(Fx, usize)> = None;
        for i in 0..s.regions.len() {
            if s.regions[i].owner as usize != self.b {
                continue;
            }
            if let Some(v) = score(s, i) {
                if best.is_none_or(|(bv, _)| v > bv) {
                    best = Some((v, i));
                }
            }
        }
        best.map(|(_, i)| i)
    }

    fn invest(&self, s: &mut State, nth: usize, ap_left: i64, ev: &mut Vec<SeasonEvent>) -> bool {
        let focus = &s.blocs[self.b].policy.sector_focus;
        let fixed_sector = (!focus.is_empty()).then(|| focus[nth % focus.len()]);
        // Without a focus, capital follows the region's own economy: the sector furthest
        // below its share of the region's jobs. (Chasing the best quotient sent every
        // unfocused bloc's money into whatever one big region happens to specialise in.)
        let best_sector = |s: &State, i: usize| -> Sector {
            fixed_sector.unwrap_or_else(|| {
                let shares = &self.map.regions[i].sectors;
                let k = &s.regions[i].capital;
                let total: Fx = k.iter().copied().sum::<Fx>().max(Fx(1));
                Sector::ALL[(0..SECTORS)
                    .max_by_key(|&j| (shares[j] - k[j] / total, std::cmp::Reverse(j)))
                    .unwrap_or(0)]
            })
        };
        let Some(i) = self.pick(s, |s, i| {
            let r = &s.regions[i];
            let k: Fx = r.capital.iter().copied().sum();
            let lq = self.map.regions[i].lq_sqrt[best_sector(s, i) as usize];
            Some(r.output * lq / (Fx::ONE + k / r.output.max(Fx(1))))
        }) else {
            return false;
        };
        let spendable = s.blocs[self.b].treasury - self.floor;
        let amount = (self.bloc_y * Fx::ratio(5, 1000)).max(spendable / Fx::int(ap_left.max(1)));
        if !self.spend(s, amount) {
            return false;
        }
        let sector = best_sector(s, i);
        s.regions[i].capital[sector as usize] += amount;
        ev.push(SeasonEvent::Invest {
            bloc: self.b as u8,
            region: i as u16,
            sector,
            amount,
        });
        true
    }

    fn linked(&self, s: &State, a: u16, b: u16) -> bool {
        let (a, b) = (a.min(b), a.max(b));
        // Corridors are sorted by (a, b) at load.
        self.map
            .corridors
            .binary_search_by_key(&(a, b), |c| (c.a, c.b))
            .is_ok()
            || s.built.iter().any(|&(x, y, _)| x == a && y == b)
    }

    fn link(&self, s: &mut State, ev: &mut Vec<SeasonEvent>) -> bool {
        let mut best: Option<(Fx, u16, u16, Fx)> = None;
        let targets = s.blocs[self.b].policy.targets.clone();
        for a in 0..s.regions.len() as u16 {
            if s.regions[a as usize].owner as usize != self.b {
                continue;
            }
            for &b in &self.map.adj[a as usize] {
                if b < a || s.regions[b as usize].owner as usize != self.b || self.linked(s, a, b) {
                    continue;
                }
                let terrain = (self.map.regions[a as usize].terrain
                    + self.map.regions[b as usize].terrain)
                    / Fx::int(2);
                let cost = self.bloc_y * Fx::ratio(1, 100) * terrain;
                let mut value = s.regions[a as usize]
                    .output
                    .min(s.regions[b as usize].output)
                    / cost;
                if targets.contains(&a) || targets.contains(&b) {
                    value = value * Fx::int(4);
                }
                if best.is_none_or(|(v, ..)| value > v) {
                    best = Some((value, a, b, cost));
                }
            }
        }
        let Some((_, a, b, cost)) = best else {
            return false;
        };
        if !self.spend(s, cost) {
            return false;
        }
        for (x, y) in [(a, b), (b, a)] {
            let (x, y) = (x as usize, y as usize);
            let yy = s.regions[y].output;
            let r = &mut s.regions[x];
            // Immediate gain from the relative rise in access.
            let gain = yy / (r.access + yy).max(Fx(1));
            r.output += r.output * self.t.access_gain * gain;
            r.infrastructure = (r.infrastructure + Fx::ratio(1, 4)).min(Fx::int(5));
        }
        s.built.push((a, b, 1 << self.b));
        ev.push(SeasonEvent::Link {
            bloc: self.b as u8,
            a,
            b,
            cost,
        });
        true
    }

    fn fortify(&self, s: &mut State, ev: &mut Vec<SeasonEvent>) -> bool {
        let wanted: Vec<Hazard> = s.blocs[self.b].policy.fortify_hazards.clone();
        let hz = |s: &State, i: usize| -> Option<(Fx, usize)> {
            let info = &self.map.regions[i];
            let r = &s.regions[i];
            (0..HAZARDS)
                .filter(|&h| r.resilience[h] < Fx::int(5))
                .map(|h| {
                    let pref = if wanted.iter().any(|w| *w as usize == h) {
                        Fx::int(3)
                    } else {
                        Fx::ONE
                    };
                    (
                        info.hazard_p[h] * r.output * (Fx::int(5) - r.resilience[h]) * pref,
                        h,
                    )
                })
                .filter(|(v, _)| v.is_pos())
                .max_by_key(|&(v, h)| (v, std::cmp::Reverse(h)))
        };
        let Some(i) = self.pick(s, |s, i| hz(s, i).map(|(v, _)| v)) else {
            return false;
        };
        let Some((_, h)) = hz(s, i) else { return false };
        if !self.spend(s, s.regions[i].output * Fx::ratio(3, 1000)) {
            return false;
        }
        let r = &mut s.regions[i];
        r.resilience[h] = (r.resilience[h] + Fx::ONE).min(Fx::int(5));
        ev.push(SeasonEvent::Fortify {
            bloc: self.b as u8,
            region: i as u16,
            hazard: Hazard::ALL[h],
            level: r.resilience[h],
        });
        true
    }

    fn found(&self, s: &mut State, ev: &mut Vec<SeasonEvent>) -> bool {
        let focus = s.blocs[self.b].policy.sector_focus.clone();
        let mut order: Vec<HubKind> = focus
            .iter()
            .filter_map(|f| match f {
                Sector::Know => Some(HubKind::Campus),
                Sector::Visitors => Some(HubKind::Park),
                Sector::Energy | Sector::Making => Some(HubKind::Plant),
                Sector::Trade => Some(HubKind::Port),
                Sector::Farming => None,
            })
            .collect();
        order.extend([
            HubKind::Campus,
            HubKind::Port,
            HubKind::Plant,
            HubKind::Park,
        ]);
        let open = |s: &State, i: usize| -> Option<HubKind> {
            let allowed = self.map.regions[i].hub_sites & !s.regions[i].hubs;
            order.iter().copied().find(|k| allowed & hub_bit(*k) != 0)
        };
        let Some(i) = self.pick(s, |s, i| open(s, i).map(|_| s.regions[i].output)) else {
            return false;
        };
        let Some(hub) = open(s, i) else { return false };
        if !self.spend(s, self.bloc_y * Fx::ratio(3, 100)) {
            return false;
        }
        let r = &mut s.regions[i];
        r.hubs |= hub_bit(hub);
        let boost = match hub {
            HubKind::Plant => Fx::ratio(8, 100),
            HubKind::Port => Fx::ratio(5, 100),
            HubKind::Campus | HubKind::Park => Fx::ratio(2, 100),
        };
        r.output += r.output * boost;
        if hub == HubKind::Port {
            r.infrastructure = (r.infrastructure + Fx::ONE).min(Fx::int(5));
        }
        ev.push(SeasonEvent::Found {
            bloc: self.b as u8,
            region: i as u16,
            hub,
        });
        true
    }

    fn care(&self, s: &mut State, ev: &mut Vec<SeasonEvent>) -> bool {
        let Some(i) = self.pick(s, |s, i| {
            let w = s.regions[i].wellbeing;
            (w < Fx::int(97)).then(|| Fx::int(100) - w)
        }) else {
            return false;
        };
        if !self.spend(s, s.regions[i].output * Fx::ratio(4, 1000)) {
            return false;
        }
        let border = self.map.adj[i]
            .iter()
            .any(|&j| s.regions[j as usize].owner as usize != self.b);
        let r = &mut s.regions[i];
        r.wellbeing = (r.wellbeing + self.t.care_wb).min(Fx::int(100));
        if border {
            r.care_pull += self.t.care_pull;
        }
        ev.push(SeasonEvent::Care {
            bloc: self.b as u8,
            region: i as u16,
        });
        true
    }
}

/// Play one bloc's policy for one season.
pub fn run(map: &Map, t: &Tuning, seed: u64, s: &mut State, b: usize, ev: &mut Vec<SeasonEvent>) {
    if !s.blocs[b].alive || s.blocs[b].policy.is_idle() {
        return;
    }
    let mut ap = action_points(s, b);
    let weights = s.blocs[b].policy.weights;
    let floor = s.blocs[b].treasury * s.blocs[b].policy.reserve;
    let ctx = Ctx {
        map,
        t,
        b,
        floor,
        bloc_y: s.bloc_output(b),
    };
    let mut credit: [Fx; KINDS] = weights.map(|w| w * Fx::int(ap));
    let mut done = [0usize; KINDS];
    let mut rng = Rng::stream(seed ^ b as u64, s.season + 1, Stream::Combat);
    let act = military::Act { map, t, b, floor };
    while ap > 0 {
        let Some(k) = (0..KINDS)
            .filter(|&k| credit[k].is_pos() && AP_COST[k] <= ap)
            .max_by_key(|&k| (credit[k], std::cmp::Reverse(k)))
        else {
            break;
        };
        let used = match k {
            0 => AP_COST[k] * i64::from(ctx.invest(s, done[k], ap, ev)),
            1 => AP_COST[k] * i64::from(ctx.link(s, ev)),
            2 => AP_COST[k] * i64::from(ctx.fortify(s, ev)),
            3 => AP_COST[k] * i64::from(ctx.found(s, ev)),
            4 => AP_COST[k] * i64::from(ctx.care(s, ev)),
            _ => act.step(s, ap, &mut rng, ev),
        };
        if used > 0 {
            credit[k] -= Fx::int(used);
            done[k] += 1;
            ap -= used;
        } else {
            credit[k] = Fx::ZERO;
        }
    }
}
