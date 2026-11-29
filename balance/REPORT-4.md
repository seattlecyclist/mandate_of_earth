# Report 4: can a new player win the EarthCiv Play extension's first match? (2026-11-29)

Reproduces the extension's setup in `moe presets` (`crates/cli/src/presets.rs`): the player is bloc 0 with one of the four presets from `web/earthciv-plugin/strategies.js`; the three house blocs run the other presets; the house Conqueror declares war on the player in season 8. Main after engine PRs 156, 166 and 173. 500 matches per preset per map, `moe presets --maps data/maps/us.json,data/maps/brazil.json --matches 500`.

## Result: the player loses almost every match, because the war is unwinnable for a peaceful preset

With the season-8 war (what the extension does today):

| Map | Preset | Win | Mean place | Mean score | Negative score |
|---|---|---|---|---|---|
| US | Builder | 0% | 3.96 | -22.4 | 80% |
| US | Trader | 0% | 3.94 | -22.2 | 79% |
| US | Fortress | 1% | 3.86 | -15.7 | 74% |
| US | Conqueror | 9% | 3.47 | -2.3 | 53% |
| Brazil | Builder | 5% | 3.85 | -15.1 | 58% |
| Brazil | Trader | 5% | 3.86 | -15.8 | 63% |
| Brazil | Fortress | 5% | 3.80 | -10.4 | 59% |
| Brazil | Conqueror | 33% | 2.55 | 25.6 | 18% |

Without the war (`--war 0`), the same presets are fine: Fortress wins 52% (US) and 55% (Brazil) and finishes top 2 in 96% and 87% of matches; Builder and Trader win 3% to 29% and finish top 2 in 50% to 67%; scores are never negative. Conqueror then does badly (0% wins), as it should without a victim.

## Why

A traced US match (Fortress player vs house Conqueror, seeds 1 to 3): the player starts with 5, 6 or 9 of 48 regions (the Conqueror gets 17, 14 or 12), and the Conqueror takes all of them by season 16 to 20. The player is eliminated, which gives the negative score. Nobody else is attacked: the Conqueror's only target is the player. The presets have no defence: their weights have no military share and no garrison orders.

## What does not fix it (tested)

- Raising `assault_margin` to 1.6 or 2.0, or `garrison_bonus` 0.6 with `capital_defence` 3: the player is still negative in 65% to 78% of US matches. The engine rules favour the attacker too strongly for constants alone to help.
- Giving the player a military weight and garrisons on its four richest regions (`--defend 0.4`): Brazil improves (Builder 6%, mean score +5), the US stays negative (Builder -14.8). Defence helps only partly.

## Proposals

1. **Plugin (owner: browser engine thread), the quickest fix.** Do not send the Conqueror at the player in season 8 on a first match. Options: drop the attack for the first match and make it a "Hard mode" toggle; or delay it to season 20 or later; or point the house Conqueror at another house. Tested: without the war, Fortress wins about 50% and every preset is positive.
2. **Plugin.** Give Builder, Trader and Fortress a defensive share (military 0.2 to 0.3 and `hold` on the capital) so the war is survivable. Gains are partial (above), so do this together with 1, not instead.
3. **Engine (issue 70).** A bloc should not be wiped out in about 8 seasons by one attacker it cannot answer; consider a minimum garrison or militia growth per region, or a cap on regions lost per season. The start layout also matters here: the player began with 5 to 9 of 48 regions against 12 to 17; the contiguous-bloc work should check that blocs start within about 20% of each other in size.
4. Rerun `moe presets` after the engine's start-layout and war changes land.
