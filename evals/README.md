
## Running

- `evals/run.sh ci`: replays `corpus/synthetic.jsonl` on this build and writes `evals/out/regress.md`. Fails only if a match replayed under its own recorded rules diverges (a determinism bug); rule changes show up as counterfactual differences in the report. The same check runs as a test in `crates/evals`, so every engine and agents PR exercises it.
- `evals/run.sh nightly`: 2000 fresh scripted matches, exact replay of each, fun and balance summary.
- Refresh the committed corpus after an intended rules change, like a golden: `cargo run -q --release -p mandate-evals --bin moe-eval -- synth --matches 16 --out evals/corpus/synthetic.jsonl`. The current file was recorded before engine PR 194, so the report shows everything that changed since.
