# QEDact

**Finds and redacts health and personal information that gets sent by accident**, in logs and traces, and in prompts to AI models.

QEDact sits in the path of your data and does two things:

- **It redacts** names, dates, record numbers, phone numbers, other PHI and PII, and passwords and API keys before they reach a logging backend or an AI provider.
- **It reports** where each one came from, so someone can fix the code or talk to the team that sent it. A report never contains the value.

You don't tell it what to look for. A language model reads for names, places and dates, and pattern and checksum rules find identifiers and secrets.

> **Status: working demo, for trying out.** Detection is statistical and misses some values, so use QEDact as one layer of defense, never the only one. Everything here was tested on made-up data. Don't point it at real patient data without your own testing and review. See [what it doesn't do](docs/security.md#what-it-doesnt-do).

## Where it goes

**Telemetry.** Send OpenTelemetry logs, traces and metrics to QEDact instead of your backend, and it forwards them redacted:

```
patient Marisol Okafor called from 206-555-0143   →   patient <PERSON> called from <PHONE_NUMBER>
```

**AI prompts.** Point your app's base URL at QEDact instead of the provider. It accepts OpenAI-style chat completions, as OpenRouter serves them. The provider sees stand-ins, and your app gets the real values back in the reply, streamed or whole:

```
your app sends       Write a reminder for Marisol Okafor.
the provider sees    Write a reminder for [PERSON_82C6F3].
your app receives    Dear Marisol Okafor, ...
```

It can also only report, or refuse a prompt outright, for each type of data.

**Anything else that speaks JSON.** Send a document or text to [the JSON scan API](docs/adapters/json.md) and get it back redacted, or put [the ClickHouse adapter](docs/adapters/clickhouse.md) in front of your INSERTs. **Every input is optional:** [turn on only the ones you use](docs/configuration.md#turning-on-only-what-you-use). To connect something new, see [adding an input](docs/adding-an-input.md).

## How well it works

Leaks are the sensitive values that got through. These six test sets were made by other people, and these are QEDact's **first scores** on them, before any rule was written with them in view:

| Leaked | QEDact | Presidio 2.2 with BERT models | Presidio 2.2 defaults |
|---|---:|---:|---:|
| Nemotron-PII: business documents | **4.0%** | 10.3% | 19.3% |
| Tamarillo: agent payloads, logs, clinical notes | **5.8%** | 33.8% | 32.3% |
| Privy: API traces | **6.2%** | 22.1% | 44.8% |
| Gretel: documents of 47 industries | **7.1%** | 20.2% | 28.3% |
| PII-TRACE: chats with an AI | **20.4%** | 29.1% | 37.4% |
| ASQ-PHI: clinicians' search questions | 22.2% | **9.6%** | 34.1% |

**Expect 4% to 22% on text it has never seen, depending mostly on two things:**
- **Your ID formats.** Nearly all account and reference numbers in PII-TRACE got through, because their format is invented and nothing beside them says what they are. If you know your formats, [add them to the policy](docs/custom-data-types.md).
- **Hospital names.** They are most of what leaks on ASQ-PHI. QEDact leaves them alone by design.

**All of this is synthetic text. QEDact has not been measured on real data**, so label a sample of your own before you rely on it.

**Passwords, API keys, tokens and private keys** aren't counted above. QEDact looks for them by default, and you can [turn that off](docs/custom-data-types.md#passwords-and-keys). On two sets of them that nothing was tuned on:
- **1.1% leaked** from configs, logs and code full of strings that only look secret. The price is false alarms: about 4 for every 9 of those texts.
- **11.0% leaked** from a set written to be hard: door codes, passphrases of ordinary words, passwords shared in a casual chat. In 0.3.0 it was 55.5%. [More](docs/comparison.md#passwords-and-keys).

- **False alarms:** on five of these six sets version 0.4.0 raises between 51 and 1,468 per 1,000 texts, and 2,135 on Tamarillo's long ones. That is more than Presidio with BERT models on four of the six. [Every number](docs/comparison.md#on-test-sets-other-people-made).
- **After tuning** on a separate part of four of the sets, leaks there are 1.2% to 2.1% with passwords and keys counted, and 20.0% on ASQ-PHI. Tamarillo and PII-TRACE have never been tuned on, and leak 5.0% and 12.1%.
- **On our own test sets** it leaks 0.6% of telemetry (108 false alarms per 1,000 texts) and 0.2% of AI prompts (45). We wrote those texts as well as the rules, so read them as a check that nothing broke, not as what to expect. Strict mode leaks 0.2% there, and redacts most free text.
- **Weakest spots, in our own telemetry:** dates (1.4% leak), places (0.9%), names (0.7%), and record numbers in formats it has not seen.
- **Disguised values:** 1.1% leak when the same kinds of text are URL-encoded, base64, spaced out, in all capitals or [disguised in 19 other ways](docs/evaluation.md#disguised-values).
- **Other languages:** none of 2,774 values leaks in [short requests in twelve languages](docs/evaluation.md#other-languages), three of which it was never trained on.
- **Speed:** with every text read by the models, it's 15 times faster than Presidio with BERT models on the same four cores. Telemetry repeats itself, so in practice most of it is much faster. A new prompt adds about 12 ms at 200 bytes, 50 ms at 2 KB and 0.4 s at 20 KB ([measured with 16 threads](docs/adapters/openrouter.md#what-it-costs)); text it has already seen adds about a millisecond.
- **Method and caveats:** [evaluation](docs/evaluation.md) and [comparison](docs/comparison.md).

## Try it

You need Linux on an x86-64 processor with AVX2 (most made since 2013), and Docker for the full pipeline.

```sh
git clone https://github.com/davidlbowman/qedact
cd qedact
make download      # the built binaries, the image and the model: about 190 MB, checked by sha256
```

**Paste some text and see what gets redacted:**

```sh
make demo          # then open http://127.0.0.1:14880
```

**Run the full pipeline,** with a sample clinic app, a pretend AI provider and a Grafana dashboard:

```sh
make up            # Grafana at http://localhost:3000
make leakcheck     # sends made-up PHI through, then searches the backend for it
```

Then send it a prompt. The pretend provider repeats what it was sent, so you can compare both sides:

```sh
curl http://localhost:14790/api/v1/chat/completions -H 'Content-Type: application/json' \
  -d '{"model":"mock","messages":[{"role":"user","content":"Call Marisol Okafor at 206-555-0143"}]}'
curl http://localhost:14791/received
```

If ports 3000, 4317 or 4318 are taken, set `GRAFANA_PORT`, `QEDACT_GRPC_PORT` and `QEDACT_PORT`. `make down` stops everything.

**Build it yourself.** You need Bazel (`bazelisk`), and the Rattle compiler, which **takes 4 to 6 hours and 32 GiB of memory to build, once**:

```sh
scripts/build-rattle.sh
make models        # the public models, about 1.5 GB, checked by sha256
make train         # makes the default model from them, on made-up text: about two hours with TRAIN_THREADS=24
make image
```

The model has [its own license and limits](deploy/model/README.md).

## Why Rattle

QEDact is written in [Rattle](https://github.com/anthropics/rattle), a Rust dialect whose compiler checks mathematical proofs, down to the model inference, the regex engine, HTTP and TLS. Only the Grafana, Loki, Tempo and Prometheus stack it forwards to isn't.

- **Proved:** once something is detected, telemetry redaction removes every byte of it. Every text in a telemetry request is scanned, and every string in a prompt unless it's on a short list. Replies get exactly the original values back.
- **Not proved:** that the models recognize every piece of PHI. No proof can promise that, which is why the leak rates above are measured. The code joining the proved parts is tested, not proved.

[What is proved](docs/architecture.md#what-is-proved) has the details.

## Documentation

- [Architecture](docs/architecture.md): the folders, core and adapters, what an adapter does, and what is proved.
- [The OTLP adapter](docs/adapters/otlp.md): how a request is read, rewritten and forwarded, and what happens when the upstream is down.
- [The OpenRouter adapter](docs/adapters/openrouter.md): a proxy in front of an AI provider: stand-ins, blocking, streamed replies restored.
- [The JSON scan API](docs/adapters/json.md): send any program's JSON or text, get it back redacted with a list of findings.
- [The ClickHouse adapter](docs/adapters/clickhouse.md): redact rows on their way into ClickHouse, and count what is already stored.
- [Adding an input](docs/adding-an-input.md): another AI provider's API in one description, or a whole new adapter.
- [Detection](docs/detection.md): the name model and how it is made, the recognizers, template slots and strict mode.
- [Adding your own data types](docs/custom-data-types.md): a new kind of identifier in a few lines of the policy, tried with `qedact check`.
- [Configuration](docs/configuration.md): the policy, reloads, who owns a finding, and every setting.
- [Evaluation](docs/evaluation.md) and [comparison](docs/comparison.md): how much it catches, and against what.
- [Changelog](docs/changelog.md): what each version changed.
- [Operations](docs/operations.md): running it for real, flagging, metrics, Kubernetes, stopping.
- [The playground](docs/playground.md): paste text and see what gets redacted.
- [The demo](docs/demo.md): the full pipeline, its generator, the leak checker and the hostile tricks.
- [Security and limits](docs/security.md): what it doesn't do, and the TLS review.
- [Development](docs/development.md): checking a change, measuring detection, the leak checks.
- [Tooling](docs/tooling.md): language servers, `tools/dev/check`, the lint and the crate map.

## License

[Apache 2.0](LICENSE). Use it for anything, including commercially. If you distribute it or something built from it, keep the [NOTICE](NOTICE) file, which credits David Bowman and the projects QEDact builds on.
