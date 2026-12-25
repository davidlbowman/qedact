# Development

`make help` lists the main commands. [Tooling](tooling.md) has the ones for finding your way in the code, and the lint.

## Checking a change

- **`make check`**, on every change, builds everything and runs every crate's unit tests: `bazel test //...`. Building a crate checks its proofs, so a planted bug in proved code fails here. Bazel's cache makes it quick when little changed. It needs no models and no Docker.
- **`tools/dev/check //core/findings`** does the same for one package, with one line per error.
- **`make verify`** is what a push should pass:
  1. `make check`;
  2. every eval below, each against its baseline;
  3. `make image`;
  4. the [leak checks](#leak-checks), each once as it is and once in flag mode;
  5. `make crashcheck`.

`NICE` (default `nice -n 10`) and `NER_THREADS` (16) set how hard these run. On a shared machine, pin them too, as in `taskset -c 8-31 make verify`.

## Measuring detection

Each eval scores one set of labeled texts, every text read by the model, and compares it with its baseline, `tools/eval/baseline-*.json`.

| Command | Texts |
|---|---|
| `make eval` | telemetry |
| `make eval-prompts` | chat prompts |
| `make eval-attributes` | span attributes by key |
| `make eval-tools` | tool definitions, metadata and tool results |
| `make eval-attacks` | disguised values |
| `make eval-languages` | twelve languages other than English |
| `make eval-replies` | short chat answers |
| `make eval-secrets` | passwords, keys and tokens |
| `make eval-chat-secrets` | door codes, passphrases and logins as people share them |
| `make eval-lookalikes` | hashes and ids that only look secret |

These use the test texts, which stay out of tuning. While tuning, use dev:
- `make eval-quick` scores 200 texts of dev, the same ones every run, in seconds. `QUICK_SPLIT` and `QUICK_TEXTS` change that.
- `scripts/score.sh dev` scores all ten dev sets side by side.
- `scripts/eval.sh prompts-dev --show-misses 20` scores one set and shows what it got wrong. [tools/eval](../tools/eval/README.md) has every flag.

**Test sets other people made.** `scripts/fetch-third-party.sh` downloads eight and writes them to `tools/eval/corpus/third-party`, outside git. `scripts/eval.sh third-party/gretel-dev` scores one, and `COMPARE_SPLITS=gretel-test scripts/compare.sh` runs the other detectors on it. Read and tune on their dev files only; four of the eight have none and are never tuned on. The results are in [comparison](comparison.md#on-test-sets-other-people-made).

## Leak checks

Each sends synthetic PHI through a running qedact and searches the other end for it:

| Command | Sends | Searches |
|---|---|---|
| `make leakcheck` | a clinic's telemetry | the demo's Loki and Tempo |
| `make leakcheck-prompts` | chat requests, whole and streamed | the pretend provider, and the replies |
| `make leakcheck-clickhouse` | rows | a throwaway ClickHouse, and its query log |

Add `-flag` to run one in flag mode, where it must fail: that shows the check can see a leak.

`make crashcheck` kills qedact again and again and checks that its [disk queue](operations.md#killing-it-with-a-disk-queue) lost nothing.

## Other commands

```sh
make build                        # build and prove everything
bazel build //apps/qedact         # the service, at O3
bazel test //detect/ner:tests --test_env=NER_MODELS=$PWD/models   # also against the real models
make image && docker compose up -d qedact                         # rebuild and restart the service
make bench-prompts                # the latency the prompt adapter adds
make compare                      # the other detectors on the same texts, see comparison.md
make down                         # remove the demo stack
```

## Releasing

1. Set the version in `deploy/Dockerfile`, `deploy/helm/qedact/Chart.yaml` and `core/telemetry/BUILD.bazel`, and say what changed in `docs/changelog.md`, which becomes the release notes. Commit.
2. `make release VERSION=0.6.0` runs `make verify`, then packs the binaries, the image, the licenses and the checksums in `dist/release/0.6.0`. It uploads nothing.
3. Push, then `make publish-release VERSION=0.6.0` tags that commit and uploads the files.

The model is a release of its own, tagged by its hash, and is uploaded only when it has changed. `deploy/model/SHA256SUMS` names the measured one: update it after retraining.
