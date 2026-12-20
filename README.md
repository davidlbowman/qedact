# QEDact

**Telemetry redaction you can prove.**

QEDact is a sidecar proxy for OpenTelemetry that removes protected health information (PHI) from traces, logs and metrics before they leave the host. It is written in [Rattle](https://github.com/anthropics/rattle), a Rust-like language whose programs are proven correct down to the x86-64 executable. The goal is a redaction layer whose guarantee is a theorem, not a test suite.

> **Status: early work.** The demo stack, synthetic data generator and leak checker work today. The first verified pieces are done: a `traceparent` parser and the protobuf wire format. The proxy itself isn't written yet: an nginx pass-through stands in for it. Rattle is an unaudited research preview, so QEDact should only ever be one layer of defence, never the only thing between real PHI and a backend.

## Why

Telemetry is a common way for patient data to leak: an MRN in a URL, a name in a span, a SQL statement in an attribute. The usual fix is the OpenTelemetry Collector's redaction processor. It's configuration with no guarantee, and it only looks at attributes. Our demo shows what still gets through it:

```
$ ./scripts/leakcheck.sh          # the Collector's redaction processor on, nothing else
LEAKED through:
    10  logs.body
     5  traces.batches.scopeSpans.spans.name
     5  traces.batches.scopeSpans.spans.status.message
FAIL: PHI canaries reached the backend
```

Hand-made protobuf does worse. With `HOSTILE=1`, the generator adds tricks that are valid OTLP but hide PHI from a proxy that reads it naively, and three of five get past the redaction processor:

```
$ HOSTILE=1 ./scripts/leakcheck.sh
     1  ...attributes[http.request.method]  (hostile: dup-value)   the value field twice: last one wins
     1  ...attributes[http.route]  (hostile: in-value)             PHI inside an allowed value
     1  ...attributes[lab.panel][mrn]×32  (hostile: nested)        PHI nested under an allowed key
```

The other two, an unknown field number and a duplicated key, are stopped because the Collector decodes the message properly. A proxy that inspects bytes without decoding them exactly as the Collector does would pass them too.

QEDact's policy is default-deny across the whole OTLP message, and its correctness is proven, not tested.

## Architecture

```
app (OTel SDK) ──localhost:4318──▶ qedact ──▶ OTel Collector ──TLS──▶ backend
```

- **qedact** runs next to each app: in the same pod, task or host. It accepts OTLP/HTTP protobuf on localhost, redacts, and forwards to the Collector. It does nothing else.
- **The Collector** does everything qedact deliberately doesn't: TLS, authentication, batching, retries, and its own redaction processor as a second layer.
- **The backend** can be anything that speaks OTLP. The demo uses `grafana/otel-lgtm`.

Rules for running it:

- **Fail closed.** Apps send only to qedact, with no fallback route to the Collector. If qedact is down, telemetry is lost rather than leaked.
- **Two layers.** Keep the Collector's redaction processor on, with the same allowlist.
- **Narrow egress.** Only the Collector can reach the network. qedact can reach only the Collector.
- **Timeouts and restarts.** Rattle proves that qedact never crashes or hangs on any input, but not how fast it answers. It runs with socket timeouts, a health check and automatic restarts.

## The policy

The policy is an allowlist. Each allowed key gets one rule, and anything not listed is dropped:

- **keep, if the value has the right shape:** `http.request.method` from a fixed list, `http.response.status_code` as an integer, `service.name` and `db.system.name` from the values the policy names
- **template:** `url.path` `/patients/88231/labs` becomes `/patients/{id}/labs`
- **constant:** `enduser.id` becomes `"redacted"`
- **drop (the default):** everything else, such as `url.query`, `db.query.text`, `exception.message`, `client.address` and log bodies

A rule checks the value as well as the key, since an allowed key can carry anything. A value that doesn't fit its rule is dropped, and so is any array or map under a kept key unless the policy describes it.

Two choices follow from HIPAA's Safe Harbor rules. Identifiers are dropped or replaced, never hashed, because a hash of an identifier is still derived from it. IP addresses are dropped, because they're one of the 18 identifiers.

Span names and status messages are free text, so the policy covers them too: a span name is kept only if it matches an allowed template, and is otherwise replaced.

## What will be proven

1. **Parsing is total.** Any input bytes give a forwarded request or a clean rejection. qedact never panics or hangs, and nesting depth has an explicit limit.
2. **Only approved data leaves.** Every attribute sent upstream has an allowed key, and its value obeys that key's rule.
3. **Dropped data has no effect.** Change any dropped value and the bytes sent upstream are identical. This also rules out leaks through lengths, ordering or encoding quirks.
4. **The output is exactly the redacted input.** The bytes written to the Collector equal `encode(redact(policy, decode(request)))`, stated over the program's system calls.

The proofs assume Rattle's trusted base: its proof checker, compiler front end, and models of x86 and Linux. See Rattle's [threat model](https://github.com/anthropics/rattle/blob/main/rattle/docs/THREAT_MODEL.md).

Out of scope: TLS, authentication, gRPC, buffering and retries, and any claim about speed. Whether a policy is the right one is also out of scope: the proof says the policy is enforced exactly, and a person still reviews the allowlist.

## Try the demo

You need Docker. The Rattle toolchain isn't needed to run the demo.

```sh
docker compose up -d              # Grafana at http://localhost:3000
./scripts/leakcheck.sh            # one run through qedact, then a search for its canaries
COLLECTOR_CONFIG=collector-passthrough.yaml ./scripts/leakcheck.sh   # no Collector redaction
HOSTILE=1 ./scripts/leakcheck.sh  # also send hand-made protobuf that hides PHI
```

If ports 3000 or 4318 are taken, set `GRAFANA_PORT` and `QEDACT_PORT`.

The generator sends a clinic's traces and logs full of **synthetic** PHI: names, MRNs, emails, dates of birth and addresses, placed in attributes, nested maps and arrays, span names, events, status messages and log bodies. Every value carries a canary, `phi-<run id>`. The leak checker fetches the run back from Tempo and Loki, names every field a canary came through, and passes only if the run's data arrived and no canary did.

Never point any of this at real patient data.

## Editor

For Neovim with LazyVim, `./scripts/install-nvim.sh` sets up Rattle and AnTT:

- **`.rt` files** get `editors/tree-sitter-rattle`, which is tree-sitter-rust plus Rattle's contracts, `ghost` items and level parameters. The AnTT inside a contract's braces is highlighted as AnTT.
- **`.antt` files** get AnTT's own grammar, and its language server (`antt lsp`) for diagnostics, hover, go-to-definition and formatting, wherever an `antt-project.json` says how to find the imports. A crate's `specs/` has one. Its `proofs/` import what the compiler generates, so they get colors in the editor and goals from the build.

It needs the `tree-sitter` command, Node and a C compiler, and `antt` from the Rattle build for the language server.

## Layout

- `qedact/`: the Rattle code, specs and proofs, as a Bazel module
  - `traceparent/`: the W3C `traceparent` header, verified
  - `wire/`: the protobuf wire format (varints, keys, fields), verified
- `tools/`: Rust tools, built with cargo
  - `generator`: synthetic clinic telemetry with PHI canaries
  - `leakcheck`: searches the backend for a run's canaries
- `deploy/`: Collector configs and the placeholder proxy
- `compose.yaml`: the demo stack
- `editors/`: the Rattle tree-sitter grammar and the Neovim plugin
- `scripts/`: `leakcheck.sh`, `build-rattle.sh` for the compiler, and `install-nvim.sh`
- `third_party/rattle/`: Rattle, pinned as a submodule, since the project isn't maintained

## Plan

- [x] Demo stack, generator and leak checker
- [x] Hostile inputs in the generator: unknown fields, duplicated fields, deep nesting, PHI in allowed values
- [x] 0. Rattle toolchain built, and its sample `cat` program verifies
- [x] 1. W3C `traceparent` parser, proven total and round-trip correct
- [x] 2. Protobuf wire format (varints, tags, length limits), proven total and round-trip correct
- [ ] 3. OTLP trace messages, decode and encode, with a round-trip proof
- [ ] 4. Policy and redaction, with theorems 2 and 3
- [ ] 5. Command-line scrubber, stdin to stdout
- [ ] 6. HTTP/1.1 listener and forwarder with theorem 4; replaces the placeholder
- [ ] 7. Logs and metrics, under the same theorems


## Building qedact

Rattle has no prebuilt compiler, so it's built from source once. That takes 4–6 hours and needs x86-64 Linux with AVX2, 32 GiB of memory, about 10 GB of disk, gcc, rustup and [Bazelisk](https://github.com/bazelbuild/bazelisk) installed as `bazel`.

```sh
git submodule update --init
./scripts/build-rattle.sh
```

The script also handles Ubuntu 25.10 and later, whose default coreutils aren't GNU's, which Rattle's build needs.

Then, from `qedact/`, verify everything:

```sh
bazel build //...
```

A build that exits 0 is the verdict: every function meets its contract, and every theorem in `proofs/` is proved. While working on proofs, `bazel run //traceparent:traceparent.dev` prints the open goals in a second or so.

### What `traceparent` proves

- `parse` returns exactly what the spec in `specs/Lib.antt` says, for any bytes, and never panics or loops. The spec follows the W3C header: lowercase hex only, version `ff` refused, version `00` exactly 55 bytes, later versions extended after a dash, and all-zero ids refused.
- `format` writes the version-00 header for its fields.
- `round_trip`: a formatted header parses back to the same fields.
- `canonical`: a version-00 header that parses is exactly what its fields format to, so each header has one spelling.

Breaking the code on purpose, with an off-by-one length, accepted capitals, a skipped all-zero check or a wrong digit in `format`, makes the build fail.

### What `wire` proves

- `read_varint` and `read_field` return exactly what the spec gives, for any bytes, and never panic or loop. A varint takes at most 10 bytes and fits in 64 bits. A field's number is between 1 and 2^29 − 1, its wire type is a varint, fixed64, length-delimited or fixed32 (groups and unknown types are refused), and a length-delimited payload must fit in what is left.
- The arithmetic can't overflow, and each offset that `read_field` returns lies within its input.
- `varint-round_trip`, `varint_field-round_trip` and `bytes_field-round_trip`: what `write_varint`, `write_varint_field` and `write_bytes_field` write reads back to the same values, whatever bytes follow.

Readers accept varints with extra zero groups, as protobuf does, so the reverse doesn't hold: reading and writing again can shorten them.

Here too the build fails if the code is broken on purpose: a fixed64 field that needs 7 bytes, a wrong payload offset, field number 0 allowed, or a wrong length written.

