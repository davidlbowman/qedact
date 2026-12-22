# Development

## Checking a change

There are two tiers. Run the fast one on every change and the full one before a push.

- **`make check`** builds everything and runs every crate's unit tests: `bazel test //...`. Building a crate checks its proofs, so a planted bug in proved code fails here. Bazel's cache makes it quick when little changed. It needs no models and no Docker.
- **`make verify`** is what a push should pass:
  1. `make check`;
  2. `make eval`: `tools/eval` on the held-out test set, every text read by the models, compared with `tools/eval/baseline-test.json`;
  3. `make image`, then `make leakcheck`, which must pass;
  4. `make leakcheck-flag`, the same run in flag mode, which must fail: that shows the check can see a leak. It puts qedact back in redact mode after.

While tuning detection, **`make eval-quick`** scores 200 texts of the dev set, the same ones every run (`eval --sample`), in seconds instead of minutes. It uses dev, not test, because detection is tuned on dev and test stays held out; `QUICK_SPLIT` and `QUICK_TEXTS` change that.

`NICE` (default `nice -n 10`) and `NER_THREADS` (16) set how hard these run. On a shared machine, pin them too, as in `taskset -c 8-31 make verify`.

## Other commands

```sh
make build                        # build and prove everything
bazel build //apps/qedact         # the service, at O3
bazel test //detect/ner:tests --test_env=NER_MODELS=$PWD/models   # also against the real models
make image && docker compose up -d qedact                         # rebuild and restart the service
make compare                      # the other detectors on the same corpus, see docs/comparison.md
make down                         # remove the demo stack
```

## Editors

For Neovim with LazyVim, `scripts/install-nvim.sh` builds tree-sitter parsers for Rattle and AnTT into Neovim's site folder, links `antt` for its language server once the Rattle build has made it, and links `tools/editors/nvim/rattle.lua` into the LazyVim plugins. It needs `tree-sitter` 0.25 or later, Node and a C compiler; run it again to update. AnTT's language server reads the nearest `antt-project.json`, so a crate's `proofs/` resolve their imports only where one is present.
