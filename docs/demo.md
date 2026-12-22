# The demo

## Try it

You need Docker, Bazel (`bazelisk`), and the Rattle compiler, built once by `scripts/build-rattle.sh`. Its first build takes 4–6 hours and 32 GiB of memory; later runs rebuild from the compiler already built. Rattle's bootstrap needs GNU coreutils: on Ubuntu 25.10 and later, which default to uutils, the script puts GNU's on `PATH` from the `gnu-coreutils` package.

`scripts/build-image.sh` copies the host's CA bundle into the image, as the roots an `https://` upstream is checked against; set `CA_BUNDLE` to use another.

```sh
./scripts/fetch-models.sh         # the models, about 1.5 GB, checked by sha256
./scripts/train-model.sh          # make the default model from them: about 40 minutes with TRAIN_THREADS=16
./scripts/build-image.sh                # build and prove everything, then the image
docker compose up -d              # Grafana at http://localhost:3000
./scripts/leakcheck.sh            # one run through qedact, then a search for its PHI
HOSTILE=1 ./scripts/leakcheck.sh  # also send hand-made protobuf that hides PHI
QEDACT_MODE=flag ./scripts/leakcheck.sh   # flag mode: everything is reported, nothing redacted
STRICT=1 ./scripts/leakcheck.sh   # strict mode, with the shipped policy's mode set to strict
```

If ports 3000, 4318 or 4317 are taken, set `GRAFANA_PORT`, `QEDACT_PORT` and `QEDACT_GRPC_PORT`. Then open the qedact dashboard in Grafana.

**The generator** sends a clinic's traces and logs with synthetic PHI. It's logged the ways PHI really gets logged by accident:
- interpolated into log messages and errors, and dumped as JSON;
- in SQL text and URLs;
- in span names and status messages;
- in attributes, including nested maps and arrays.

Each run's patients are a pure function of its run id. All of it is fictional:
- names come from fixed lists;
- phone numbers come from the fictional 555-01xx range;
- emails use `example.org`;
- IP addresses come from documentation ranges.

**The leak checker** rebuilds every value the run planted and searches Tempo and Loki for it. It passes only if the run's data arrived and none of its PHI did. It also reports two things:
- whether text that isn't PHI arrived intact, as a check for over-redaction;
- the findings qedact reported for the run.

```
Planted values that reached the backend:
    full name                  0 of   5
    medical record number      0 of   5
    social security number     0 of   5
    date of birth              0 of  15
    ...
    health plan member id      0 of   5

PASS: data arrived and no planted PHI reached the backend
```

In flag mode the same check fails, which shows it can see a leak.

**The hostile tricks** are five kinds of valid OTLP built to hide PHI from a proxy that reads it naively:
- PHI in a field OTLP doesn't define;
- a repeated value or key whose last copy holds PHI;
- PHI in maps nested 32 deep;
- PHI inside the value of a key that is otherwise allowed.

The canonical rewrite catches all five. Nesting is bounded without recursion, so a nesting bomb is refused rather than overflowing the stack.
