//! The season loop (spec §6): income, fund round, executor, shocks, growth,
//! migration, record. A pure function of the map, tuning, seed and state;
//! moments are applied to the state before a season runs.

use crate::diplomacy::{self, PactKind};
use crate::events::SeasonEvent;
use crate::executor;
use crate::fixed::Fx;
use crate::map::Map;
use crate::military;
use crate::policy::BidStyle;
use crate::rng::{Rng, Stream};
use crate::score;
use crate::state::State;
use crate::tuning::Tuning;
use crate::victory;
use mandate_types::{Hazard, HAZARDS, SECTORS};

/// Run one season and return what happened.
pub fn step(map: &Map, t: &Tuning, seed: u64, s: &mut State) -> Vec<SeasonEvent> {
    let mut ev = Vec::new();
    let n = s.blocs.len();
    let season = s.season + 1;
    let start_output: Vec<Fx> = s.regions.iter().map(|r| r.output).collect();
    for r in &mut s.regions {
        r.care_pull = Fx::ZERO;
        r.loss = Fx::ZERO;
    }
    s.pending.clear();
    let migrants_before: Vec<Fx> = s.blocs.iter().map(|b| b.migrants_in).collect();
    income(map, t, s);
    diplomacy::tribute(s, t, &mut ev);
    military::upkeep(t, s);
    fund_round(map, s, &mut ev);
    // Rotate who acts first, so no seat always gets first pick.
    for k in 0..n {
        executor::run(map, t, seed, s, (k + season as usize) % n, &mut ev);
    }
    shocks(map, t, seed, season, s, &mut ev);
    diplomacy::aid_after_shocks(s, &mut ev);
    growth(map, t, s, &start_output);
    migrate(map, t, s);
    military::settle(s);
    s.refresh_access(map);
    for b in 0..n {
        s.blocs[b].alive = s.regions.iter().any(|r| r.owner as usize == b);
    }
    s.season = season;
    diplomacy::expire(s);
    victory::accrue(map, t, s, &migrants_before);
    score::watch_pledges(s);
    s.outcome = victory::check(t, s);
    ev
}

fn income(map: &Map, t: &Tuning, s: &mut State) {
    let embargoed = diplomacy::embargo_losses(map, t, s);
    for (b, lost) in embargoed.into_iter().enumerate() {
        let inc = t.tax * s.bloc_output(b) - lost;
        let bloc = &mut s.blocs[b];
        bloc.treasury = (bloc.treasury + inc).min(inc * t.treasury_cap_seasons);
    }
}

/// National fund: 2% of national output, shared by bid score = expected return × need.
fn fund_round(map: &Map, s: &mut State, ev: &mut Vec<SeasonEvent>) {
    let national_y: Fx = s.regions.iter().map(|r| r.output).sum();
    let national_p: Fx = s.regions.iter().map(|r| r.population).sum();
    let fund = national_y * Fx::ratio(2, 100);
    let mut scores = vec![Fx::ZERO; s.blocs.len()];
    for (b, score) in scores.iter_mut().enumerate() {
        let bloc = &s.blocs[b];
        if !bloc.alive || bloc.policy.is_idle() {
            continue;
        }
        let (y, p) = (s.bloc_output(b), s.bloc_population(b));
        let need = (national_y / national_p) / (y / p).max(Fx(1));
        let (mut lq, mut k) = (Fx::ZERO, 0i64);
        for (i, r) in s.regions.iter().enumerate() {
            if r.owner as usize == b {
                lq += map.regions[i]
                    .lq_sqrt
                    .iter()
                    .copied()
                    .max()
                    .unwrap_or(Fx::ONE);
                k += 1;
            }
        }
        let ret = lq / Fx::int(k.max(1));
        *score = match bloc.policy.fund_bid {
            BidStyle::Need => need * need * ret,
            BidStyle::Return => need * ret * ret,
        };
        if (0..s.blocs.len()).any(|o| diplomacy::has_pact(s, PactKind::Coalition, b, o)) {
            *score = *score * Fx::ratio(5, 4);
        }
    }
    let total: Fx = scores.iter().copied().sum();
    if !total.is_pos() {
        return;
    }
    for (b, sc) in scores.into_iter().enumerate() {
        if sc.is_pos() {
            let amount = fund * sc / total;
            s.blocs[b].treasury += amount;
            ev.push(SeasonEvent::Grant {
                bloc: b as u8,
                amount,
            });
        }
    }
}

/// Seeded hazards. Every region and hazard is drawn every season, whatever
/// the policies, so the same seed gives the same shocks in every run.
fn shocks(map: &Map, t: &Tuning, seed: u64, season: u32, s: &mut State, ev: &mut Vec<SeasonEvent>) {
    let mut rng = Rng::stream(seed, season, Stream::Shocks);
    for i in 0..s.regions.len() {
        for h in 0..HAZARDS {
            if !rng.chance(map.regions[i].hazard_p[h]) {
                continue;
            }
            let r = &mut s.regions[i];
            let raw = r.output * t.severity[h];
            let loss = raw * (Fx::ONE - t.resilience_cut * r.resilience[h]).max(Fx::ZERO);
            let undefended = raw * (Fx::ONE - t.resilience_cut);
            r.loss += loss;
            let b = &mut s.blocs[r.owner as usize];
            b.losses_taken += loss;
            b.losses_undefended += undefended;
            ev.push(SeasonEvent::Shock {
                region: i as u16,
                hazard: Hazard::ALL[h],
                loss,
                avoided: undefended - loss,
            });
        }
    }
}

/// `Y' = Y·(1 + g₀) + β·Σ K·LQ^α − L`, then wellbeing.
fn growth(map: &Map, t: &Tuning, s: &mut State, start_output: &[Fx]) {
    for (i, r) in s.regions.iter_mut().enumerate() {
        let info = &map.regions[i];
        let per_head_before = start_output[i] / r.population.max(Fx::ONE);
        let mut returns = Fx::ZERO;
        for k in 0..SECTORS {
            returns += t.capital_return * r.capital[k] * info.lq_sqrt[k];
            r.capital[k] -= r.capital[k] * t.capital_decay;
        }
        // g₀ is calibrated so an undefended do-nothing region follows the real
        // trend in expectation: trend plus its expected shock losses.
        let mut g0 = map.trend;
        for h in 0..HAZARDS {
            g0 += info.hazard_p[h] * t.severity[h] * (Fx::ONE - t.resilience_cut);
        }
        let before_loss = r.output;
        r.output = (r.output + r.output * g0 + returns - r.loss).max(Fx::ratio(1, 1000));
        for h in 0..HAZARDS {
            r.resilience[h] = (r.resilience[h] - t.resilience_decay).max(Fx::ONE);
        }
        // Wellbeing: income change, shock losses, diversity drift.
        let per_head = r.output / r.population.max(Fx::ONE);
        let d_income = (per_head - per_head_before) / per_head_before.max(Fx(1));
        let loss_share = r.loss / before_loss.max(Fx(1));
        let sum_sq: Fx = info.sectors.iter().map(|&x| x * x).sum();
        let diversity = Fx::ONE - sum_sq;
        r.wellbeing = (r.wellbeing + t.wb_income * d_income - t.wb_loss * loss_share
            + t.wb_diversity * (diversity - t.wb_diversity_mid))
            .clamp(Fx::ZERO, Fx::int(100));
    }
}

/// `flow_ij = m · P_i · max(0, W_j + pull_j − W_i) / 100` between neighbours, across bloc lines.
fn migrate(map: &Map, t: &Tuning, s: &mut State) {
    let mut delta = vec![Fx::ZERO; s.regions.len()];
    let n = s.blocs.len();
    let mut truce = vec![false; n * n];
    for a in 0..n {
        for b in 0..n {
            truce[a * n + b] = diplomacy::has_pact(s, PactKind::Truce, a, b);
        }
    }
    for i in 0..s.regions.len() {
        let ri = &s.regions[i];
        for &j in &map.adj[i] {
            let rj = &s.regions[j as usize];
            let pull = if rj.owner != ri.owner && !truce[ri.owner as usize * n + rj.owner as usize]
            {
                rj.care_pull
            } else {
                Fx::ZERO
            };
            let gap = rj.wellbeing + pull - ri.wellbeing;
            if gap.is_pos() {
                let flow = t.migration * ri.population * gap / Fx::int(100);
                delta[i] -= flow;
                delta[j as usize] += flow;
                if rj.owner != ri.owner {
                    s.blocs[rj.owner as usize].migrants_in += flow;
                    s.blocs[ri.owner as usize].migrants_in -= flow;
                }
            }
        }
    }
    for (r, d) in s.regions.iter_mut().zip(delta) {
        // Output follows people at the region's output per head.
        let per_head = r.output / r.population.max(Fx::ONE);
        r.population = (r.population + d).max(Fx::ONE);
        r.output = (r.output + per_head * d).max(Fx::ratio(1, 1000));
    }
}
