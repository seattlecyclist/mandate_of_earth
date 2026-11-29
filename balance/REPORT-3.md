# Balance report 3: after the Concord rules and persona fixes (2026-11-29)

Main after engine PR 156 (Concord counts lasting pacts; `dominion_share` 0.5; `prosperity_seasons` 3) and agents PR 166 (Concord personas sign lasting pacts). 3000 scripted matches on `data/maps/us.json` and `brazil.json`, 4 blocs. Reproduce: `MAPS=data/maps/us.json,data/maps/brazil.json balance/run.sh 3000`.

| Path | Report 2 | After 156 only | Now |
|---|---|---|---|
| Ascendancy | 14% | 32% | 29% |
| Concord | 60% | 0% | 18% |
| Renown | 11% | 12% | 11% |
| Dominion | 0.9% | 10% | 6.4% |
| Prosperity | 2.4% | 6% | 4.6% |
| Score (no early win) | 12% | 41% | 30% |

No path is above 30% and none is below 4%. Seats: Scholar 35%, Steward 32%, Opportunist 27%, Connector 25%, **Industrialist 6%** (the only flagged seat; it is a persona issue, not an engine one). Starting rank wins 22%, 29%, 24%, 25%: no start effect. Scores by map: US 40.4, Brazil 40.1.

## Proposals

1. **Ascendancy is the biggest path (29%).** `stage_cost` 0.40 to 0.43 gives 21%, 0.46 gives 14%. Suggest 0.43; it only shifts matches to Score.
2. **Industrialist** wins 6% with the best mean score of any seat (45): it grows the most but never ends the match. For the agents thread: give it a path to aim for (Prosperity).
3. Concord, Dominion, Prosperity and Renown are in range; leave them.
4. Brazil still never ends on Renown; check adapter site and Visitors inputs.
