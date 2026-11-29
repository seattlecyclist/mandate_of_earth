# What "fun" means here, and how it is measured

Per match (`fun::measure`), from a season-by-season re-run. Each metric is a proxy for something players feel, chosen because the simulator can compute it exactly and cheaply.

| Metric | Proxy for | Why |
|---|---|---|
| `closeness`: 1 minus the final gap between 1st and 2nd, as a share of 1st's score | tension at the end | A runaway winner is decided long before the end; spectators leave. |
| `lead_changes`: times 1st place changed hands | a race, not a procession | Lead swaps are the moments people talk about. |
| `comeback`: the winner was not leading at halfway | hope for whoever is behind | Players keep playing if being behind is not fatal. |
| `late_drama`: 1st place changed in the last quarter | a finish worth watching | Separates real races from early-decided ones. |
| `wars`, `regions_changed` | conflict, the map moving | A 4X on a real map should see borders change. Catches "house agents never went to war". |
| `deals`: offers accepted | diplomacy that matters | Concord and pacts need accepted offers. |
| `start_pieces`: separate pieces per bloc at the start | a readable map | Catches the "scattered patchwork" start. 1.0 is contiguous. |
| `agency`: the winner differs from the same seed with no decisions at all | decisions beat the map | If the do-nothing winner usually wins, agents' choices do not matter. |
| `decisive`: share of sampled moments whose removal changes the winner | the AI moments are worth the tokens | Each moment costs house fund; it should be able to swing a match. |
| `seasons` | pace | A match should neither end in a handful of seasons nor always run out the clock. |

Aggregate (`fun::summarize`): path shares and their entropy (`path_variety`, 1.0 = all six paths equally likely), seat win rates (persona or `player`), means and shares of the above, and flags.

## Composite objective, used by the hill-climb

`fun = 0.20 closeness + 0.10 min(lead_changes/3, 1) + 0.10 comeback + 0.15 regions_changed_share + 0.15 path_variety + 0.10 agency + 0.10 min(2·decisive, 1) + 0.10 pace` (pace: seasons/20, capped at 1).

`penalty` = for each path, how far its share is outside 4% to 35%; plus for each seat with 10 or more matches, how far its win rate is beyond fair ±10 points.

`objective = fun − penalty`. Weights favour tension and variety; balance is a hard-ish penalty so the search cannot buy fun with an unfair seat.

Flags: any path or seat out of range, fewer than 25% of matches with a war, starts averaging more than 1.5 pieces per bloc.

## Once there are real players

Pulled corpora also report `return_rate` (share of players seen in two or more matches) and `rematch_after_loss` (share of losses followed by another match by the same player). They come from the match server's private `match_player_links` table, which maps each per-match pseudonym to a stable player key made with the server's signing key. The key is not a player id, never appears in a served replay, and only the evals pull reads it. They are reported, not part of the objective. Invite rate, abandoned matches and time to first moment answered are still follow-ups.
