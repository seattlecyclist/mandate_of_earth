# Balance report 2: real US and Brazil maps (2026-11-28)

Same harness, now on `data/maps/us.json` (48 regions) and `brazil.json` (27 regions), 4 blocs, house personas rotated, scripted seats only. Reproduce: `MAPS=data/maps/us.json,data/maps/brazil.json balance/run.sh 1000`. Report 1 (synthetic grids) is `REPORT.md`; its proposals mostly do not carry over, so use this one for tuning.

## Baseline (1000 matches)

| Question | Result | Verdict |
|---|---|---|
| How matches end | Concord 60%, Ascendancy 14%, Renown 11%, Score 12%, Prosperity 2.4%, Dominion 0.9% | Concord dominates; Prosperity and Dominion rare |
| Per map | US: Concord 48%, Ascendancy 26%, Renown 23%. Brazil: Concord 69%, Score 20%, Prosperity 5%, Renown 0% | Brazil never ends on Renown, little on Ascendancy |
| Does the start decide it? | Win rate by starting output rank 1 to 4: 25%, 20%, 21%, 34% | No snowball here; the poorest start wins most |
| Personas | Connector 41%, Scholar 29%, Industrialist 21%, Steward 19%, Opportunist 15% | Connector too strong, Opportunist weak; otherwise close |
| Scores by country | US 38.4, Brazil 37.9 (spread 15 and 22) | Comparable; Brazil is noisier (27 regions) |
| Number of blocs | Concord 53% with 3 blocs, 44% with 5, 34% with 6 | Concord fades as blocs are added; Ascendancy rises (15%, 19%, 29%) |

## Concord is a timing artifact, not a strategy

The Assembly counts pacts standing at the vote (season 30), and the house personas renew pacts at the last moment (before season 30). Moving the vote earlier or later removes it:

| `assembly_season` | 20 | 22 | 24 to 28 | 30 (default) | 32 | 36 |
|---|---|---|---|---|---|---|
| Concord | 27% | 27% | 0% | 60% | 58% | 0% |

Pacts last 4 to 6 seasons, so the vote only succeeds when it follows a moment that renewed them. That makes Concord "renew everything at season 29" and gives a player who ignores the vote nothing to do about it. Proposal for the engine: count pacts held for at least 8 of the last 10 seasons (or kept to term), not pacts standing on one day, and keep the vote at 30. Then re-run; the target is 15% to 25%.

## Other proposals (tested with `--set`, 2000 matches)

1. **Dominion.** `dominion_share` 0.6 to 0.5 gives 3.4% (0.9% today). With Concord out of the way it reaches 10%, so the Dominion rate depends on fixing Concord first. The engine thread's conqueror win at season 18 on the US map is not typical of scripted play (Opportunist wins 15%).
2. **Prosperity.** 2.4% (5% on Brazil). `prosperity_seasons` 3 with the Concord fix gives 5% to 6%; acceptable as a rare path.
3. **Renown on Brazil is 0%**: the map has few heritage sites and visitors output. Check the Brazil adapter inputs for `culture_sites` and the Visitors sector before changing `renown_*`; `renown_from` 20 does not change the rate.
4. **Ascendancy** is healthy at 14% (US 26%, Brazil 4.5%). Do not apply report 1's `stage_cost` 0.46: on real maps it would make Ascendancy near zero; `stage_cost` 0.30 raises it to 28%. Research scales with Know output, which differs a lot between maps, so consider a per-map research unit.
5. **Starting position**: report 1's snowball proposal is withdrawn; the real maps do not show it (richest start 25%, poorest 34%). A poorest-start edge of 9 points may come from the fund (need-weighted bids); watch it.
6. **Opportunist** wins 15% and Steward 19%; both are within 10 points of fair, and their weakness is a persona question for the agents workstream.

## Next
- Re-run after the Concord rule changes; add a nightly `moe balance` on both maps that fails if any path is above 40% or below 2%.
- Add a Europe or Asia map when the adapter has one; 27 and 48 regions are small for 6 blocs.
