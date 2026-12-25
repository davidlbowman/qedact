# Changelog

## 0.6.1

**The language model is about a tenth faster.** Its answers are the same bit for bit, and its file is the one 0.6.0 loads.

| Against 0.6.0 | One thread | Eight threads |
|---|---:|---:|
| A text read alone | 13% less time | 13% less time |
| Batches of 4 | 9% less | 10% less |
| Batches of 32 | 8.5% less | 3% less |

- **The dense layers with up to 1,024 inputs keep their weights in another order:** sixteen outputs side by side, two inputs at a time. One pass over them then gives sixteen finished sums for each of four rows, where it gave two that still had to be added up across the register. Those layers are about six tenths of the model's work.
- **The widest layer runs as before.** Laid out this way its weights no longer fit the nearest cache, and it measured no faster.
- **Measured on 600 texts of 32 tokens on average,** each text timed with both in turn in one process and the best of seven kept, since the machine was busy.

## 0.6.0

**Smaller, lighter, and quicker on short texts.** The language model's file is a third of its size, qedact starts in well under half the memory, it is ready four times sooner, and a text read on its own takes about a quarter less time.

| | 0.5.0 | Now |
|---|---:|---:|
| The model's file | 539 MB | **179 MB** |
| Loading the model, one thread | 4.5 s | **0.1 s** |
| From start to ready, eight threads | 0.58 s | **0.14 s** |
| Memory once ready | 553 MB | **212 MB** |
| Most memory while starting | 1.07 GB | **212 MB** |
| Memory under load with reloads, held / peak | 853 MB / 1.76 GB | **524 MB / 635 MB** |
| The `qedact` binary | 5.5 MB | **4.6 MB** |
| One text read alone, eight threads | 10.0 ms | **7.3 ms** |
| One text read alone, four threads | 10.7 ms | **8.5 ms** |

- **The model is packed.** Its file holds the dense layers as the 16-bit integers qedact already ran them in, and each word's embedding as 8-bit integers. Nothing is converted at startup, and nothing is held twice. [How](https://github.com/davidlbowman/qedact/blob/main/docs/detection.md#the-name-model).
- **Detection is all but unchanged.** Of the fourteen test and held-out sets, twelve leak exactly as before, and two leak slightly less: short requests in other languages (none of 2,774 values, where one leaked) and held-out telemetry (0.90%, from 0.92%). False alarms move by under 2 per 1,000 texts, up on some sets and down on others.
- **There's a new model to download.** `make download` fetches it. The trained 32-bit model still loads, and `bazel-bin/detect/ner/cli --model DIR --pack DIR` packs any model. A packed one runs only with `precision = "int16"`, the default.
- **A text read alone is quicker with several threads.** A short text now uses every thread, where it used three of eight; no thread works on rows of padding; and the threads start at different parts of the weights, so they fetch them from memory together. The model's answers are the same bit for bit. Measured on 600 texts of 32 tokens on average.
- **One thread and large batches take what they took:** about 20 ms a text on one thread, and 3.4 ms a text in batches of 32 on eight. The arithmetic there already runs within a fifth of what AVX2 allows, and a very short text waits on memory for the model's 85 MB of weights, not on arithmetic.
- **The rules are about 3% faster.** The `qedact` and `playground` binaries are now optimized as one program.
- **The Helm chart asks for 512Mi of memory,** where it asked for 1Gi. Its limit is still 2Gi, for a full queue.

## 0.5.0

**A cleanup of the whole tree, and fixes for rare cases.** Detection is unchanged but for one date rule, below: every other score is exactly what it was. The service does less copying per request and per text.

Fixed, all in rare cases:

- **Shutting down:** a request to the prompt, JSON or ClickHouse input could be accepted in the instant after the drain had counted none in flight, and be cut off. They now count first, as OTLP did.
- **The disk queue:** a write that failed after its file was renamed left the file behind, and it was sent again after a restart.
- **Strict mode with slots off:** the memory of seen templates grew without limit.
- **TLS:** a certificate whose critical flag isn't a proper DER boolean is refused, where the flag was read as false. A bracketed IPv6 host is no longer sent as a server name. Copies of key material are wiped sooner.
- **HTTP:** a header section over the limit gets 431, not 400. A `HEAD` request gets no body. A listener that can't accept connections waits instead of spinning.
- **Settings:** `off` is read in any case and with spaces around it. `Content-Encoding: GZIP` is read like `gzip`. A timeout too large to hold is refused at startup instead of crashing it.
- **The policy file:** an error is reported on its own line, not the next. A table repeated under each element of an array of tables is read. A file that can't be read is logged once, not on every poll.
- **Metrics:** texts found inside base64 or hex are now counted in the detection counters and duration.
- **Dates:** a year-first date written with dots and followed by a time, as in `2025.03.19T00:00:00`, is found. A dotted date alone is still left, since it is how versions are written.

## 0.4.0

**Passwords are found much better.** The language model now looks for them too, not just the rules, so it finds what has no label: a door code in a chat, a WiFi passphrase of ordinary words, a password in a command.

| Leaked, on test sets nothing was tuned on | 0.3.0 | 0.4.0 |
|---|---:|---:|
| Door codes, passphrases and passwords in chat | 55.5% | **11.0%** |
| Configs, logs and code | 7.3% | **1.1%** |
| Agent payloads and logs, everything counted | 8.7% | **5.0%** |
| Chats with an AI, everything counted | 21.2% | **12.1%** |

- **The cost:** more random ids and checksums are redacted as `<SECRET>`. In text full of them, about four texts in nine get one. To have fewer, raise `find_label_above = { SECRET = 0.6 }` in the policy. Some of our own sets leak slightly more than before. [Every number](https://github.com/davidlbowman/qedact/blob/main/docs/comparison.md#passwords-and-keys).
- **There's a new model to download.** `make download` fetches it. It's the same size and speed as before.
- **If you have your own policy file,** add the two new parts to `[[detect.models]]`, or the model's finds are ignored: `find_label_above = { SECRET = 0.6 }`, and `SECRET = "SECRET"` in `labels`.
- **The Helm chart runs any input,** with a switch for each: telemetry, AI prompts, JSON and ClickHouse. [How](https://github.com/davidlbowman/qedact/blob/main/docs/operations.md#on-kubernetes).
- **The disk queue has been crash-tested.** qedact was killed 29 times in 30 seconds under load, and none of the 256,859 records it had accepted was lost. `make crashcheck` does it again. [What was tested](https://github.com/davidlbowman/qedact/blob/main/docs/operations.md#killing-it-with-a-disk-queue).

## 0.3.0

**After upgrading, passwords and keys are redacted too.** Where you used to see an API key, a token, a private key, a password after a label, or the login in a URL, you'll see `<SECRET>`. In AI prompts the provider gets a stand-in, and your app still gets the real value back. To leave them alone, add this to the policy:

```toml
[[detect.types]]
name = "SECRET"
enabled = false
```

- **It doesn't catch every secret.** On sets nothing was tuned on, 7.3% leaked from configs, logs and code, and 55.5% from a set written to be hard, with door codes, passphrases and passwords in chat. [More](https://github.com/davidlbowman/qedact/blob/main/docs/comparison.md#passwords-and-keys).
- **Every input is optional now.** You can run only the AI prompt proxy, the JSON scan API or the ClickHouse proxy, with no telemetry backend: `QEDACT_UPSTREAM` is needed only for telemetry. The ones you don't set stay off. [How](https://github.com/davidlbowman/qedact/blob/main/docs/configuration.md#turning-on-only-what-you-use).
- **`QEDACT_LISTEN=off`** turns off OTLP over HTTP, as `QEDACT_GRPC_LISTEN=off` already did for gRPC.
- **The demo page** now gives the leak rates from test sets other people made, not from our own.
- **The language model** is the same as in 0.2.0.

## 0.2.0

The first release: telemetry, AI prompts, JSON and ClickHouse INSERTs, redacted on their way.
