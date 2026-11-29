//! Builds the two prompts of an AI moment from a brief and a digest.
//!
//! Each prompt has a **stable** part and a **fresh** part (spec §12). The
//! stable part (the mandate, the rules summary, the fence rule and the seat's
//! brief) is identical at every moment of a match, so it is sent as a cached
//! prefix. The fresh part is the digest of the current situation and is
//! trimmed to fit the call's token budget. Both are pure functions of their
//! input: the same moment always renders the same bytes.
//!
//! Everything a person or a rival wrote is fenced (see [`crate::fence`]):
//! player charters, directives and rivals' statements. Engine facts, house
//! persona briefs and validated offer terms are ours and are not.

use mandate_types::{SeatId, TerritoryId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::budget::{estimate_tokens, Call};
use crate::fence::{fence, FENCE_RULE};
use crate::moment::{MomentContext, ValidOffer, ValidPolicy, MAX_STATEMENT_CHARS};
use crate::tools::{answer_offers_tool, submit_moment_tool};

/// The mission every governor's prompt opens with (spec §3).
pub const MANDATE: &str =
    "Your mandate is to conquer Earth and make your civilization the dominant one, \
by any of the five victory paths these rules allow.";

/// Longest player charter, in characters.
pub const MAX_CHARTER_CHARS: usize = 1_200;
/// Longest directive, in characters.
pub const MAX_DIRECTIVE_CHARS: usize = 140;

/// Short rules summary in the stable prefix. Bump [`RULES_VERSION`] whenever
/// it changes, so caches and recorded replies are keyed correctly.
pub const RULES_SUMMARY: &str = "\
You govern one bloc of real regions on a real country map, against up to three rival blocs. \
A match lasts 40 seasons. Code plays every season from your policy; you act only at moments like this one.

Each moment you make two calls. submit_moment sets your policy until the next moment, \
makes up to two offers and posts one public statement. answer_offers accepts or declines offers made to you.

Policy: weights share your action points between invest, link, fortify, found, care and military. \
Targets, sector focus and hazards steer where they go. Reserve keeps treasury unspent. \
The war plan declares war (only possible at a moment), raises forces in your regions, pushes \
toward unheld or enemy objectives, and holds regions with garrisons. A push may list via waypoints; \
the code takes them in turn, moves on when one falls and finds the shortest road through enemy land.

Combat: attack = forces x supply x (1 + 0.1 x tech); defence = forces x terrain x (1 + 0.2 x garrison) x (1 + 0.1 x tech). \
An attack takes a region if it beats 1.2 x defence, with a little seeded luck. Capitals defend at double strength. \
Conquered regions lose wellbeing and add unrest for 4 seasons.

Offers are binding terms: corridor_pact, fund_coalition, border_truce, aid_transfer, alliance, ceasefire, peace, tribute, \
defense_pact (a war on either drags the other in), peace_treaty (regions and reparations), embargo. \
Every pact kept or broken shows on your public record and trust score (0 to 100), which every rival reads.

Victory paths, any of which can end the match early: \
Dominion, from season 15, hold every rival capital or a share of rival land by output (about 10% on the US map, 36% on Brazil; path_notes gives it). \
Ascendancy, finish all 5 Frontier research stages. \
Renown, from season 20, reach 5x the next rival's Renown. \
Prosperity, from season 15, grow your starting land's share of the map's output by 3.25 points for 3 seasons running while its people are at least as well off as at the start; conquered land does not count. \
Concord, win the season 30 Assembly vote with over 60% of the population: stand by holding lasting pacts with half your rivals, earn their votes with pacts and kept promises, and spend influence lobbying them (war.lobby). \
Otherwise the highest score at season 40 wins.

Invalid parts of your reply are dropped. If your policy is invalid you keep the previous one.";

/// Version of [`RULES_SUMMARY`].
pub const RULES_VERSION: &str = "rules-0.5";

/// Who the governor is: a house persona (our text) or a player's charter
/// (untrusted text).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Brief {
    /// A house persona. Trusted: written by us.
    House {
        /// Persona name, such as "The Industrialist".
        name: String,
        /// Persona brief.
        text: String,
    },
    /// A player's charter. Untrusted: fenced.
    Player {
        /// The civilization's public name.
        civ: String,
        /// The charter text.
        charter: String,
        /// Up to three pledges.
        pledges: Vec<String>,
        /// Risk dial, 1 (cautious) to 5 (bold).
        risk: u8,
    },
}

/// A rival's line in the standings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Standing {
    /// Seat.
    pub seat: SeatId,
    /// Rank, 1 to 4.
    pub rank: u8,
    /// Score in permille of the leader's.
    pub score_permille: u16,
    /// Regions held.
    pub regions: u32,
    /// Pacts kept this match.
    pub kept: u32,
    /// Pacts broken this match.
    pub broken: u32,
    /// Public trust score, 0 to 100 (50 at the start).
    #[serde(default = "start_trust")]
    pub trust: u8,
    /// Last public statement; untrusted.
    pub statement: String,
    /// The seat's capital, a natural war objective.
    #[serde(default)]
    pub capital: Option<TerritoryId>,
}

/// One edge of your frontier: a region you hold and a neighbour you don't.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrontLine {
    /// Your region.
    pub from: TerritoryId,
    /// The neighbour an assault from `from` can strike.
    pub to: TerritoryId,
    /// The neighbour's holder, if any.
    pub holder: Option<SeatId>,
    /// True if you are at war with the holder.
    pub enemy: bool,
    /// True if the edge is a corridor (freight or sea link) rather than a land border:
    /// a link raid. Armies cross both alike.
    pub link: bool,
}

/// Where one of your war orders (a `push`) stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderLine {
    /// The order's objective.
    pub to: TerritoryId,
    /// The step it is on, from 1; `steps + 1` once every step is taken.
    pub step: u8,
    /// Steps in the order: its waypoints plus the objective.
    pub steps: u8,
    /// The region of the current step.
    pub goal: Option<TerritoryId>,
    /// The enemy region the order strikes now, on the shortest road to `goal`.
    pub striking: Option<TerritoryId>,
    /// `advancing`, `done`, or `blocked` (the step isn't held by an enemy, or no road
    /// through enemy land reaches it).
    pub state: String,
}

fn start_trust() -> u8 {
    50
}

/// One region in the digest. Numbers are engine units, already rounded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegionLine {
    /// Region id.
    pub id: TerritoryId,
    /// Display name, such as "Houston".
    pub name: String,
    /// Holder, if any.
    pub holder: Option<SeatId>,
    /// Output index.
    pub output: u32,
    /// Wellbeing 0 to 100.
    pub wellbeing: u8,
    /// Forces present.
    pub forces: u32,
    /// True if this is a capital.
    pub capital: bool,
}

/// The fresh, per-moment part of a seat's view. Built by the match server
/// from engine state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Digest {
    /// Current season, 1 to 40.
    pub season: u32,
    /// Why this moment opened, such as "scheduled" or "green declared war on you". Engine text.
    pub why: String,
    /// Your rank, score and record, then each rival.
    pub standings: Vec<Standing>,
    /// Treasury.
    pub treasury: u32,
    /// Action points per season.
    pub ap: u8,
    /// Frontier stages completed.
    pub frontier: u8,
    /// Your regions, most important first.
    pub mine: Vec<RegionLine>,
    /// Rival or unheld regions on your borders, most important first.
    pub border: Vec<RegionLine>,
    /// Your frontier edges, enemy edges first, then by the neighbour's output.
    #[serde(default)]
    pub fronts: Vec<FrontLine>,
    /// Your war orders as the code is carrying them out, in priority order.
    #[serde(default)]
    pub war_orders: Vec<OrderLine>,
    /// Recent engine events, newest first. Engine text.
    pub events: Vec<String>,
    /// Your player's directive for this moment; untrusted.
    pub directive: Option<String>,
    /// The policy you are running now.
    pub current_policy: Option<ValidPolicy>,
}

/// One rendered model call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Prompt {
    /// Which call.
    pub call: Call,
    /// Stable, cacheable system prefix.
    pub system: String,
    /// Fresh user message.
    pub user: String,
    /// The single tool the model must call.
    pub tool: Value,
    /// Output cap for `max_tokens`.
    pub max_output: u32,
}

impl Prompt {
    /// Estimated (cached, fresh) input tokens.
    pub fn estimated_input(&self) -> (u32, u32) {
        (estimate_tokens(&self.system), estimate_tokens(&self.user))
    }
}

/// The stable prefix for a seat. Identical for every moment in a match.
pub fn system_prompt(brief: &Brief) -> String {
    let who = match brief {
        Brief::House { name, text } => format!("You are {name}, a house governor.\n{text}"),
        Brief::Player {
            civ,
            charter,
            pledges,
            risk,
        } => {
            let mut s = format!(
                "You govern for a player. Their civilization: {}\nTheir charter, which sets your strategy within these rules:\n{}\nRisk dial: {}/5.",
                fence("player:civ", civ, 40),
                fence("player:charter", charter, MAX_CHARTER_CHARS),
                (*risk).clamp(1, 5)
            );
            for p in pledges.iter().take(3) {
                s.push_str("\nPledge: ");
                s.push_str(&fence("player:pledge", p, 120));
            }
            s
        }
    };
    format!("{MANDATE}\n\n{RULES_SUMMARY}\n\n{FENCE_RULE}\n\n{who}\n")
}

/// Limits applied while trimming a digest to fit.
#[derive(Debug, Clone, Copy)]
struct Limits {
    mine: usize,
    border: usize,
    events: usize,
    statement_chars: usize,
}

const TRIM_STEPS: [Limits; 5] = [
    Limits {
        mine: 24,
        border: 16,
        events: 8,
        statement_chars: MAX_STATEMENT_CHARS,
    },
    Limits {
        mine: 16,
        border: 10,
        events: 6,
        statement_chars: MAX_STATEMENT_CHARS,
    },
    Limits {
        mine: 10,
        border: 6,
        events: 4,
        statement_chars: 200,
    },
    Limits {
        mine: 6,
        border: 4,
        events: 2,
        statement_chars: 140,
    },
    Limits {
        mine: 3,
        border: 2,
        events: 1,
        statement_chars: 80,
    },
];

fn region_line(r: &RegionLine) -> String {
    let holder = r.holder.as_ref().map_or("unheld", |s| s.0.as_str());
    format!(
        "{} ({}){} holder={} output={} wellbeing={} forces={}",
        r.id.0,
        r.name,
        if r.capital { " CAPITAL" } else { "" },
        holder,
        r.output,
        r.wellbeing,
        r.forces
    )
}

fn render_digest(ctx: &MomentContext, d: &Digest, lim: Limits) -> String {
    let mut s = format!(
        "Moment {} for seat {}, season {} of 40. Why: {}.\n",
        ctx.moment_id, ctx.me.0, d.season, d.why
    );
    s.push_str(&format!(
        "Treasury {}, {} action points per season, Frontier stage {}/5.\n",
        d.treasury, d.ap, d.frontier
    ));
    if !ctx.at_war_with.is_empty() {
        let wars: Vec<&str> = ctx.at_war_with.iter().map(|x| x.0.as_str()).collect();
        s.push_str(&format!("At war with: {}.\n", wars.join(", ")));
    }
    s.push_str("\nStandings (score is permille of the leader):\n");
    for st in &d.standings {
        s.push_str(&format!(
            "#{} {} score={} regions={} pacts kept={} broken={} trust={}",
            st.rank, st.seat.0, st.score_permille, st.regions, st.kept, st.broken, st.trust
        ));
        if let Some(c) = &st.capital {
            s.push_str(&format!(" capital={}", c.0));
        }
        if st.seat != ctx.me && !st.statement.is_empty() {
            s.push_str(" said: ");
            s.push_str(&fence(
                &format!("rival:{}", st.seat.0),
                &st.statement,
                lim.statement_chars,
            ));
        }
        s.push('\n');
    }
    let mut list = |title: &str, rows: &[RegionLine], max: usize| {
        if rows.is_empty() {
            return;
        }
        s.push_str(&format!("\n{title}:\n"));
        for r in rows.iter().take(max) {
            s.push_str(&region_line(r));
            s.push('\n');
        }
        if rows.len() > max {
            s.push_str(&format!("...and {} more\n", rows.len() - max));
        }
    };
    list("Your regions", &d.mine, lim.mine);
    list("Border regions", &d.border, lim.border);
    if !d.fronts.is_empty() {
        s.push_str("\nFront edges (your region -> neighbour; link = over a corridor, not a land border):\n");
        for f in d.fronts.iter().take(lim.border) {
            s.push_str(&format!(
                "{} -> {} holder={}{}{}\n",
                f.from.0,
                f.to.0,
                f.holder.as_ref().map_or("unheld", |h| h.0.as_str()),
                if f.enemy { " ENEMY" } else { "" },
                if f.link { " link" } else { "" }
            ));
        }
        if d.fronts.len() > lim.border {
            s.push_str(&format!("...and {} more\n", d.fronts.len() - lim.border));
        }
    }
    if !d.war_orders.is_empty() {
        s.push_str("\nWar orders (your pushes, as the code carries them out):\n");
        for o in &d.war_orders {
            s.push_str(&format!(
                "- to {}: step {}/{} {}",
                o.to.0,
                o.step.min(o.steps),
                o.steps,
                o.state
            ));
            if let Some(g) = o.goal.as_ref().filter(|g| **g != o.to) {
                s.push_str(&format!(", next step {}", g.0));
            }
            if let Some(x) = &o.striking {
                s.push_str(&format!(", striking {}", x.0));
            }
            s.push('\n');
        }
    }
    if !d.events.is_empty() {
        s.push_str("\nRecent events:\n");
        for e in d.events.iter().take(lim.events) {
            s.push_str("- ");
            s.push_str(e);
            s.push('\n');
        }
    }
    s.push_str("\nKnown sectors: ");
    s.push_str(&join(ctx.sectors.iter()));
    s.push_str(". Hazards: ");
    s.push_str(&join(ctx.hazards.iter()));
    s.push_str(". Project types: ");
    s.push_str(&join(ctx.project_types.iter()));
    s.push_str(".\n");
    if let Some(p) = &d.current_policy {
        s.push_str("\nCurrent policy: ");
        s.push_str(&serde_json::to_string(p).unwrap_or_default());
        s.push('\n');
    }
    if let Some(dir) = &d.directive {
        s.push_str("\nYour player's directive for this moment (weigh it against your brief): ");
        s.push_str(&fence("player:directive", dir, MAX_DIRECTIVE_CHARS));
        s.push('\n');
    }
    s.push_str(
        "\nCall submit_moment once. The public statement is required: one or two sentences, \
20 to 280 characters, in your persona's voice, never empty.",
    );
    s
}

fn join<'a>(it: impl Iterator<Item = &'a String>) -> String {
    it.map(String::as_str).collect::<Vec<_>>().join(", ")
}

/// Render `render` at each trim level until it fits `cap` tokens; the last
/// level is used regardless.
fn fit(cap: u32, render: impl Fn(Limits) -> String) -> String {
    for lim in &TRIM_STEPS[..TRIM_STEPS.len() - 1] {
        let s = render(*lim);
        if estimate_tokens(&s) <= cap {
            return s;
        }
    }
    render(TRIM_STEPS[TRIM_STEPS.len() - 1])
}

/// The propose call for a seat.
pub fn propose_prompt(brief: &Brief, ctx: &MomentContext, d: &Digest) -> Prompt {
    let b = Call::Propose.budget();
    Prompt {
        call: Call::Propose,
        system: system_prompt(brief),
        user: fit(b.fresh_in, |lim| render_digest(ctx, d, lim)),
        tool: submit_moment_tool(),
        max_output: b.output,
    }
}

fn offer_line(o: &ValidOffer) -> String {
    let pct = |p: &u16| format!("{}.{}%", p / 10, p % 10);
    match o {
        ValidOffer::CorridorPact {
            a,
            b,
            split_permille,
        } => format!(
            "corridor pact: link their {} to your {}, they pay {} of the cost",
            a.0,
            b.0,
            pct(split_permille)
        ),
        ValidOffer::FundCoalition { project, seasons } => {
            format!("fund coalition on {project} for {seasons} seasons")
        }
        ValidOffer::BorderTruce { seasons } => format!("border truce for {seasons} seasons"),
        ValidOffer::AidTransfer {
            share_permille,
            when,
        } => format!(
            "aid of {} of their treasury, paid {:?}",
            pct(share_permille),
            when
        ),
        ValidOffer::Alliance { against } => format!("alliance against {}", against.0),
        ValidOffer::Ceasefire { seasons } => format!("ceasefire for {seasons} seasons"),
        ValidOffer::Peace { cede, demand } => match (cede, demand) {
            (Some(r), _) => format!("peace, and they give you {}", r.0),
            (_, Some(r)) => format!("peace, and you give them {}", r.0),
            _ => "peace with no regions traded".into(),
        },
        ValidOffer::Tribute {
            share_permille,
            seasons,
            direction,
        } => format!(
            "tribute of {} of treasury per season for {seasons} seasons, {}",
            pct(share_permille),
            match direction {
                crate::moment::TributeDirection::Pay => "paid by them to you",
                crate::moment::TributeDirection::Demand => "paid by you to them",
            }
        ),
        ValidOffer::DefensePact { seasons } => {
            format!("defense pact for {seasons} seasons: a war on either drags the other in")
        }
        ValidOffer::PeaceTreaty {
            cede,
            demand,
            reparations_permille,
            seasons,
            direction,
        } => {
            let ids = |v: &[mandate_types::TerritoryId]| {
                v.iter()
                    .map(|r| r.0.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let mut t = "peace treaty".to_string();
            if !cede.is_empty() {
                t.push_str(&format!("; they give you {}", ids(cede)));
            }
            if !demand.is_empty() {
                t.push_str(&format!("; you give them {}", ids(demand)));
            }
            if *reparations_permille > 0 {
                t.push_str(&format!(
                    "; reparations of {} of income per season for {seasons} seasons, {}",
                    pct(reparations_permille),
                    match direction {
                        crate::moment::TributeDirection::Pay => "paid by them to you",
                        crate::moment::TributeDirection::Demand => "paid by you to them",
                    }
                ));
            }
            t
        }
        ValidOffer::Embargo { against } => format!("join their embargo on {}", against.0),
    }
}

/// The respond call for a seat. `None` when no offers need an answer, so no
/// call is made.
pub fn respond_prompt(brief: &Brief, ctx: &MomentContext, d: &Digest) -> Option<Prompt> {
    if ctx.offers_to_me.is_empty() {
        return None;
    }
    let b = Call::Respond.budget();
    let render = |lim: Limits| {
        let mut s = format!(
            "Moment {} for seat {}, season {}. Offers made to you:\n",
            ctx.moment_id, ctx.me.0, d.season
        );
        for o in &ctx.offers_to_me {
            s.push_str(&format!(
                "- {} from {}: {}\n",
                o.id,
                o.from.0,
                offer_line(&o.terms)
            ));
        }
        s.push_str("\nTheir records and words:\n");
        for st in d
            .standings
            .iter()
            .filter(|st| ctx.offers_to_me.iter().any(|o| o.from == st.seat))
        {
            s.push_str(&format!(
                "{} rank #{} kept={} broken={} trust={} said: {}\n",
                st.seat.0,
                st.rank,
                st.kept,
                st.broken,
                st.trust,
                fence(
                    &format!("rival:{}", st.seat.0),
                    &st.statement,
                    lim.statement_chars
                )
            ));
        }
        s.push_str("\nCall answer_offers once.");
        s
    };
    Some(Prompt {
        call: Call::Respond,
        system: system_prompt(brief),
        user: fit(b.fresh_in, render),
        tool: answer_offers_tool(),
        max_output: b.output,
    })
}
