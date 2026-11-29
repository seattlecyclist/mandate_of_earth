
## Running

- `evals/run.sh ci`: replays `corpus/synthetic.jsonl` on this build and writes `evals/out/regress.md`. Fails only if a match replayed under its own recorded rules diverges (a determinism bug); rule changes show up as counterfactual differences in the report. The same check runs as a test in `crates/evals`, so every engine and agents PR exercises it.
- `evals/run.sh nightly`: 2000 fresh scripted matches, exact replay of each, fun and balance summary.
- Refresh the committed corpus after an intended rules change, like a golden: `cargo run -q --release -p mandate-evals --bin moe-eval -- synth --matches 16 --out evals/corpus/synthetic.jsonl`. The current file was recorded before engine PR 194, so the report shows everything that changed since.

## Pulling real matches

`moe eval pull --db-url-file ~/.config/moe/archive-db-url --out evals/local/real.jsonl [--since UNIX] [--limit N]` (`moe eval` runs `moe-eval`). It reads ended matches' signed logs from the server's `match_logs` table and counts feedback filed about each match. The URL is read from a file (mode 600, outside the repo) so it never lands in shell history. Reach the database through an SSH tunnel from your own machine; the command runs nothing on the server and adds no background work there.

What a pulled corpus holds: seeds, map edition and hash, rules version and constants, every validated input (policies, offers, answers, wars, charters), season hashes, seat kinds and personas, per-match player pseudonyms with their stable keyed player key from the server's private link table (for return rates), how each moment was decided (player, model, scripted, failed, deadline) and its cost, the recorded outcome and standings, and feedback counts by kind. It holds no statement, reason or feedback text and no player id. `evals/local/` is git-ignored; keep it that way.
