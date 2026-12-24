# qedact

qedact finds, redacts and flags PHI and PII that was sent by accident: in OpenTelemetry telemetry (adapters/otlp), AI prompts (adapters/prompts), JSON (adapters/json) and ClickHouse INSERTs (adapters/clickhouse). It is written in Rattle, a Rust dialect with proofs in AnTT. The exceptions are the demo's LGTM backend, the shell in `scripts/`, and the Python runners of the other detectors in `tools/compare`. README.md is the overview and docs/ has the detail.

## Layout

- `apps/qedact`: the service. It turns adapters on from its config.
- `adapters/`: one input protocol each. `adapters/prompts/formats/` describes the JSON APIs the prompt adapter speaks. docs/adding-an-input.md says how to add either.
- `core/`: what every adapter shares: the running service, policy reloads, findings and their owners, metrics.
- `detect/`: the engine, patterns, name model and regex, and the redaction every adapter uses.
- `libs/`: protocols and formats.
- `tools/`: eval, compare, loadtest, train, the demo's generator, the leak checks, and `tools/dev`.
- `scripts/`: what the Makefile runs.
- `deploy/` holds the Dockerfile, helm and grafana. `docs/` holds the docs. `third_party/rattle` is the compiler, a submodule that is never edited.

A crate's code is in `src/`, with `specs/` and `proofs/` beside it when it is proved. Proved code is in `.rt` files; docs/architecture.md lists what is proved. Each crate is a Bazel target with `@rattle//bazel:rules.bzl`, and a crate is named by its target.

## Commands

- `make check`: build, prove and unit-test everything. Run it on every change.
- `tools/dev/check //core/findings`: one package's build, proofs and tests. Every error comes out as `FILE:LINE:COLUMN: message`.
- `make eval-quick`: 200 dev texts, while tuning detection. Tune on dev only.
- `scripts/score.sh dev`: every dev set side by side with its baseline. `test` and `held-out` are for the final score only. The `tune-detection` skill has the whole loop.
- `make verify`: once before a push. It runs check, every eval on test against its baseline, then the leak checks (normal must pass, flag mode must fail) and the crash check of the disk queue.
- `make lint`, `make crates`, `make deps TARGET=…`, `make rdeps TARGET=…`, `make rust-project`: see docs/tooling.md.

Don't run the full battery again and again. Run the cheap tier while working and the full one at the end.

## Code style

- No comments in `.rs`, `.rt` or `.antt`. Names carry the meaning.
- Full-word names: no `ctx`, `buf`, `idx` or one-letter bindings. `make lint` reports them, and must stay at zero findings.
- Keep it DRY: shared code goes in a crate, not a copy.
- Never pass a proof by weakening a contract, by marking it unproved, or with an axiom.

## Code intelligence

- The LSP tool works through the `qedact-language-servers` plugin (tools/claude). rust-analyzer covers `.rs`. Rattle-only std items such as `std::fs::logged` show as false errors, so trust the compiler over it.
- For a `.rt` crate, a definition opens its stub, `.rust-analyzer/stubs/<same path>.rs`, which has the same line numbers as the `.rt` file.
- `antt lsp` covers `.antt` in `specs/`. Files in `proofs/` have no project file, so use `tools/dev/check` for those.
- The `rattle` and `antt` skills (.claude/skills) cover contracts, proofs and AnTT syntax. Their paths start at `third_party/rattle`.

## The machine

This is the user's workstation, so share it:

- Run heavy work under `taskset -c 8-31 nice -n 10`. Cores 0–7 belong to the user. Run one heavy job at a time. `NER_THREADS` can go up to 16.
- Start Compose only with `GRAFANA_PORT=3300 QEDACT_PORT=14318 QEDACT_GRPC_PORT=14317`. The user's own stack holds 3000, 4317 and 4318. Leave the demo stack down when done (`make down`).
- Never touch containers or processes you didn't start. Stop only what you started.

## Rules

- Use synthetic data only.
- Never send data to an outside detection service, such as AWS Comprehend Medical or Google DLP.
- Never commit model weights.
- There is no CI: never add GitHub Actions. Everything runs locally.
- Commit straight to main.
