# Balance report 1 (2026-11-28)

Engine at main after PR 69 (victory paths and scoring). 3000 scripted matches per row, 4 blocs, seats rotated through the five house personas, on three synthetic grid maps (30, 80 and 300 regions). **No real map yet** (issue 120), so treat the numbers as directional. Reproduce: `balance/run.sh 3000`, with `--set name=value,...` to try constants.

## What the baseline shows

| Question | Result | Verdict |
|---|---|---|
| Does one path dominate? | Ascendancy ends 51% of matches; Concord 25%, Renown 16%, Score 8%, Prosperity 0.2%, Dominion 0% | Ascendancy dominates; Prosperity and Dominion are unreachable |
| Does a seat's start decide it? | Richest start wins 40%, 2nd 26%, 3rd 21%, poorest 14% (fair is 25%) | Moderate snowball, 1.6x fair for the richest |
| Do personas win fairly? | Scholar 46%, Connector 42%, Opportunist 22%, Steward 9%, Industrialist 5% (each appears in 80% of matches; fair is 25%) | Two too strong, two too weak (Steward, Industrialist) |
| Are scores comparable across country size? | Mean score 37 (80 regions), 31 (30 regions), 25 (300 regions); spread 10, 14, 9 | Large maps score about a third lower |
| Does war work? | Opportunist declares 1 war per match; wars 0.7 to 1.2 per match; Dominion 0% | Conquest almost never completes on grids |

The 2-bloc case is broken for two paths: with `baseline` seats, Dominion ends 35% of matches at season 1 (a seed's partition already gives one bloc 60% of regions) and Prosperity 65% (one of two blocs always holds half the output). The starting partition should not count toward Dominion.

## Tuning proposals for the engine (each tested with `--set`, 1500 to 2000 matches)

1. **`stage_cost` 0.40 to 0.46.** Ascendancy is a cliff: 0.40 gives 51%, 0.45 gives 27%, 0.50 gives 5%, 0.55 gives 0.5%, 0.60 gives 0%. At 0.46 it ends 20% of matches, Score takes 39%, Scholar falls to 27% and Opportunist rises to 34%. Pick 0.46 and re-check on real maps, since research scales with Know output.
2. **Prosperity: `prosperity_share` 0.5 to 0.4 and `prosperity_seasons` 4 to 3** gives 5.5% (0.4 alone gives 2.3%). Exclude 2-bloc matches from the path or require 3 or more blocs.
3. **Dominion: `dominion_share` 0.6 to 0.45** gives 2.2% on grids (0.5 gives about 1%); it will not become common through that constant alone. Raising `raise_forces`, lowering `upkeep` or `assault_margin` barely moves it (0.1%), so conquest on these maps is limited by the rules, not the numbers. The engine thread already sees conquest on the real US map (a House conqueror won by season 18), so re-test there before changing anything. Do not count the starting partition toward the region share (the 2-bloc case above).
4. **Renown: `renown_ratio` 3 to 2.5** gives 32% Renown with `stage_cost` 0.46, which is too much. Keep 3, or move it only if Ascendancy is cut harder. A Renown win at season 14 for the smallest bloc (seen on the real US map) suggests `renown_from` 10 is early; try 15 to 20.
5. **Concord stays near 25%** whatever the economy does, because the Connector and Steward pact with everyone. It is not too rare, but it depends on house agents offering pacts; a model-driven player who does not will not reach it. Raising `tax` to 0.12 drops it to 15% and lifts Renown to 33%, so tax moves several paths at once; leave it.
6. **Snowball:** `capital_return` 0.005 and 0.02 both leave the richest start at 34% to 41%; `migration` and `tax` do nothing useful. The snowball is the Ascendancy race itself (research follows output). Cutting Ascendancy (proposal 1) leaves it at about 42%, so add a catch-up term, for example a larger fund share for the poorest bloc, rather than tune this constant.
7. **Score by map size:** growth is measured against the do-nothing baseline while actions per season stay fixed, so a policy moves a smaller share of a 300-region map. Scale action points with region count (or normalise growth per action) so a big country is not penalised.

## For the agents workstream

- **Industrialist 5% and Steward 9%** are scripted personas, not engine constants. Industrialist invests in `make` and offers corridor pacts but never reaches a victory path; Steward spends on care and fortify. Both finish near last on score. Give each a path to aim for (Industrialist: Prosperity once it is reachable; Steward: Concord), or accept them as weak house opponents.
- Agents say `make` where the engine says `making`, `merit` where it says `return`, and fund projects (`link`, `hub`, `levee`) the engine has no counterpart for. The CLI maps these in `crates/cli/src/persona.rs`; the match-server digest should do the same.

## Next

- Rerun on the real US and Brazil maps once issue 120 lands, and add 2 and 3-bloc and 6-bloc rows.
- Nightly: `moe balance --matches 500` and fail if any path exceeds 40% or sits below 3%.
