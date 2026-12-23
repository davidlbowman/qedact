# The OpenRouter adapter

The prompt adapter, `adapters/prompts`, is an inline proxy in front of an AI provider. OpenRouter's chat completions, which have OpenAI's shape, are the API it speaks, described in `adapters/prompts/formats/openrouter`. To add another, see [adding an input](../adding-an-input.md). It sits between an app that sends prompts and the provider, as a second safety net: the app isn't supposed to send PHI, and the provider may keep none, but if a prompt carries some anyway, the provider sees stand-ins.

It's off unless `QEDACT_PROMPT_LISTEN` is set, and it can be the only input that's on. The API is `QEDACT_PROMPT_FORMAT`, `openrouter` by default and the only one there is. Point the app's base URL at it, as `http://qedact:8790/api/v1`, and keep its API key: the `Authorization` header goes upstream unchanged and is never logged.

## What it serves

| Request | What happens |
|---|---|
| `POST /api/v1/chat/completions`, `POST /v1/chat/completions` | scanned, redacted, forwarded to `QEDACT_PROMPT_UPSTREAM` + `/chat/completions`, the reply restored |
| `GET /api/v1/models`, `GET /v1/models` | passed through |
| `GET /healthz`, `GET /readyz` | qedact's health |
| anything else | 404, as an OpenAI-style error |

Upstream it sends `Authorization`, `X-Title`, the origin alone of `HTTP-Referer` (its path and query can name a patient), `Accept`, `Content-Type: application/json` and `Accept-Encoding: identity`, over the same TLS client and CA bundle (`QEDACT_CA_FILE`) as the OTLP upstream. A body that isn't a chat request gets a 400; an unreachable provider, a 502. The provider's own errors come back with their status, restored.

## What it reads

The body is parsed as JSON, and every string in it is scanned, wherever it is, unless its place is on a short list. So a field that OpenRouter adds next year is scanned without a change here, and so is the second of two members with the same name.

What isn't scanned is listed in `adapters/prompts/formats/openrouter/src/lib.rs`:

- `EXEMPT_PATHS`: control fields, such as `.model`, `.messages[].role`, `.provider.order[]` and each `type`, and the encrypted `data` and `signature` of `reasoning_details`;
- `PAYLOAD_PATHS`: the payloads of images, audio, video and files, which can't be scanned and count as **attachments**, also when a `text` part carries one or an assistant message replays one. The rest of such a part, a `filename` for one, is scanned;
- `HARMLESS_WORDS`: a text that is exactly one of these, such as `string` or `auto`, plus the names of members in the request's own tool and response schemas, so a schema's `required` list stays in step with its `properties`.

A text that is itself JSON, as `tool_calls[].function.arguments` and most tool results are, is read as `key: value` lines, so each value is scanned with its key beside it and its escapes decoded, and values under sensitive keys (`[keys] redact` in the policy) are redacted whole, as for telemetry.

Two things in a request aren't scanned: the names of its members, and numbers outside a JSON text. A request with nothing found is forwarded byte for byte.

Findings carry the field they came from, as `messages[user].content`, `messages[assistant].tool_calls[].function.arguments` or `tools[].function.description`, with `*` for a name qedact doesn't know, and the calling app: the `X-Title` header, else the `HTTP-Referer` host, else `unnamed-app`. The `user` field isn't used for attribution, since it may itself be an email; it is scanned instead.

Long texts are scanned in pieces of at most 1536 bytes, cut at lines and then spaces, so each piece fits the detector's cache. A conversation resends its history every turn, and the history's pieces come back from the cache instead of being read again.

## Stand-ins

Each value is replaced by a stand-in, readable and plainly fake:

```
Please write a reminder for [PERSON_75762A], born [DATE_TIME_91B5EC]. Call [PHONE_NUMBER_DE3E80].
```

- The form is `[ENTITY_HEX]`: the entity, then the first 6 hex digits of HMAC-SHA256(key, entity, 0, the value lowercased with its whitespace collapsed). In names and ids, such as `user`, `name` and `tool_call_id`, where brackets don't belong, it's bare: `EMAIL_ADDRESS_B448A9`.
- The same value gets the same stand-in in every message and every turn, with no state kept, so the model can follow who is who across a conversation.
- Two different values in one request never share a stand-in: the second gets two more digits, until they differ. `Maria Lopez` and `MARIA LOPEZ` are two values here, `PERSON_75762A` and `PERSON_75762ADE`, so each comes back as it was written and the model can still see that they belong together.
- A value under a sensitive key takes the entity the detectors found in it, or `SENSITIVE_KEY` if they found none.
- Inside JSON, a stand-in is written as a JSON string, so tool arguments and tool results stay valid JSON; a number becomes `"[ENTITY_HEX]"`.

The key is `QEDACT_PROMPT_KEY`, hex, 16 bytes or more. If it's unset, qedact makes one at startup and says so in its log: stand-ins then change when qedact restarts, which breaks nothing within a request but means a conversation that spans a restart sees new ones.

Stand-ins are linkable on purpose: while the key lasts, the provider can tell that two requests mention the same person, though not who. That's why they aren't covered by the proof that redaction hides the redacted bytes, which holds for type labels like `<PERSON>`; a stand-in is a function of the value. Keep the key secret, and rotate it to unlink.

## The reply

The provider's reply is restored with the map built from this request's own stand-ins, and nothing else: a stand-in from another request, or one the model made up, is left as it is.

- **Whole replies:** every string in the JSON is restored; `tool_calls[].function.arguments` is restored with JSON escaping, so the arguments stay valid JSON.
- **Streamed replies** (`"stream": true`): the upstream's server-sent events are relayed as they arrive, `: OPENROUTER PROCESSING` keep-alives and `data: [DONE]` included. In each choice's `content`, `reasoning`, `refusal`, `audio.transcript`, `reasoning_details` and tool call arguments, qedact holds back the tail of a delta that could be the start of a stand-in, at most a stand-in's length, and sends it with the next delta, so a stand-in split across events is still put back. What's held at a `finish_reason` is sent in that event; anything left at `[DONE]` goes in one more event just before it. An `error` in the middle of a stream is restored too.

## What is proved

`adapters/prompts/request_texts` and `adapters/prompts/stand_ins` do the walking, rewriting, naming and restoring, and their contracts are proved, for every input and every format's lists:

- **Every text reaches the scanner.** The texts read from a request are all its strings, and the ones handed to the scanner are all of them but those whose path or word the lists above exempt.
- **What was detected doesn't go upstream.** Each text in the forwarded request is the original with the detected ranges replaced. Any other text of the same length that differs only inside those ranges gives the same forwarded text, for the same replacements, so nothing of the detected bytes is left in it.
- **Two values never share a stand-in** within a request, and a stand-in once given stays.
- **Restoring gives back the originals.** A reply made of plain text and stand-ins comes back with exactly the originals in their places, and nothing else changed. A streamed reply, however it's cut, is restored to the same text as the whole one.
- **These steps can't panic.** That matters because a panic ends the whole process.

Not proved: that the detectors find everything (see the leak rate below); that a stand-in says nothing about its value, which rests on HMAC; and the code between the proved parts, in `adapters/prompts/redaction`: turning detections into ranges, reading JSON inside a text, and the server-sent events. That code is tested.

## Policy

`[prompts]` in the policy file says what to do with each entity:

```toml
[prompts]
block = ["US_SSN", "CREDIT_CARD"]   # reject the request
flag = ["DATE_TIME"]                # forward unchanged, record a finding
attachments = "block"               # or "pass"
```

| Action | What happens |
|---|---|
| redact (the default for every entity) | replaced by its stand-in |
| `block` | the whole request is refused with a 403, `{"error":{"code":403,"message":"qedact blocked this request because it contains US_SSN. ...","metadata":{"qedact":{"blocked_entities":["US_SSN"]}}}}`, naming the entity types and never the values; nothing goes upstream |
| `flag` | forwarded as it is, with a finding |

Attachments can't be scanned. By default (`attachments = "block"`) a request with one is refused; with `"pass"` it's forwarded and an `ATTACHMENT` finding is recorded. An entity listed in both `block` and `flag` is refused when the policy loads. `QEDACT_MODE=flag` flags everything, attachments included, as it does for telemetry.

So the defaults are: stand-ins for everything, nothing blocked but attachments.

## What it reports

Findings go through the core, as for OTLP, with `qedact.signal` = `prompts` and `qedact.action` = `redacted`, `flagged` or `blocked`, to the same backend. The metrics:

- `qedact_prompt_requests_total{outcome, app}`: `forwarded`, `blocked`, `invalid`, `upstream_rejected`, `upstream_unavailable`, `stream_broken`, `client_gone`, `draining`;
- `qedact_prompt_inspection_duration_seconds`: what qedact adds before the request goes upstream;
- `qedact_findings_total{signal="prompts", ...}` and the detector metrics, shared with OTLP.

The Grafana dashboard has a row for them. Logs give counts, outcomes and timings; never content or `Authorization`.

## How well it does

`tools/eval` has a chat prompt corpus, `corpus/prompts-{dev,test}.jsonl`, built from seeds like the telemetry corpus and disjoint from the training set by test: questions with PHI, pasted clinical notes, agent tool results (EHR-style JSON), code and logs pasted into chat, and clean prompts. `eval --prompts` scans it as the adapter does. Tuned on dev only; on test (1200 texts, 2465 values):

| | |
|---|---|
| leak rate | 0.2% of values not fully covered (0.1% missed, 0.2% partly) |
| false alarms | 21 per 1000 texts |
| tool results | 0.2% leak, 25 false alarms per 1000 |
| tool definitions, schemas, metadata | 2.1% leak, 43 false alarms per 1000, on `corpus/tools-test.jsonl` |
| what leaks | two street or city names, and parts of a few names, phone numbers and member IDs |
| short answers such as "sounds good" | 0.0% leak, 61 false alarms per 1000, on `corpus/replies-test.jsonl` |

A short answer is read with the question before it. When the assistant asks "What is the patient's SSN?" and the next message is only `536228814`, the number is found, where alone it would pass. A number cut in pieces across messages or content parts is joined and read whole, even around a short reply: of an SSN sent as `536-22`, "Go on", `8814`, both pieces are replaced. That covers up to four pieces and 9 to 19 digits. It doesn't cover a piece in the middle of a sentence, as "it ends with 8814".

`make eval-prompts` compares against `baseline-prompts-test.json`, and `make eval-tools` does the same for tool definitions, metadata and machine-written tool results.

`make leakcheck-prompts` sends synthetic chat requests through the adapter in compose to `tools/mock-llm`, whole and streamed, with PHI in messages, tool calls and results, tool descriptions, metadata, `stop`, predictions, reasoning and refusals, and fails if any planted value reached mock-llm or a reply came back without its originals. `make leakcheck-prompts-flag` checks that flag mode fails it. Both are in `make verify`.

## What it costs

`make bench-prompts` runs qedact and mock-llm on this machine and sends the same requests straight to mock-llm and through qedact, one at a time, whole replies. Added latency in milliseconds, with `NER_THREADS=16` on 24 cores:

| size | requests | text | added p50 | added p99 |
|---|---|---|---|---|
| 200 B | 30 | fresh | 12 | 14 |
| 200 B | 30 | repeat | 0.2 | 0.4 |
| 2 KB | 20 | fresh | 52 | 62 |
| 2 KB | 20 | repeat | 0.25 | 0.55 |
| 20 KB | 6 | fresh | 405 | 422 |
| 20 KB | 6 | repeat | 1.1 | 1.4 |
| 100 KB | 2 | fresh | 1859 | 1883 |
| 100 KB | 2 | repeat | 9.5 | 9.0 |

Fresh times are the median of three short runs (`--scale 10`) with other work on the machine, so take the p99 as rough. With `NER_THREADS=4` on four cores, fresh text adds 15 ms at 200 B, 101 ms at 2 KB, 1.0 s at 20 KB and 5.1 s at 100 KB.

mock-llm itself answers in under 1 ms at every size.

A repeat is the same body again, as a conversation resends its history: its pieces come from the cache, and the added time is parsing, splicing and restoring. Fresh text is all model time, about 0.02 to 0.06 ms a byte: the name model reads each new piece in full. In a conversation only the newest message is fresh, so a turn costs what its new text costs. A 100 KB paste of new text adds about two seconds.

## mock-llm

`tools/mock-llm` stands in for the provider in tests and the demo; nothing here calls a real LLM. It answers `POST /api/v1/chat/completions` by echoing the last user message, `You said: …`, whole or as events six characters at a time with a keep-alive first; when the request offers tools, it also calls the first one with `{"echo": …}`. It keeps the bodies it received: `GET /received` lists them, `DELETE /received` forgets them.

In compose it's `mock-llm`, on `127.0.0.1:${MOCK_LLM_PORT:-14791}`; the adapter is on `127.0.0.1:${QEDACT_PROMPT_PORT:-14790}`:

```sh
curl -s localhost:14790/api/v1/chat/completions -H 'X-Title: demo' -H 'Content-Type: application/json' \
  -d '{"model":"mock/echo","messages":[{"role":"user","content":"Remind Ada Okafor, MRN 48213977, about Tuesday"}]}'
curl -s localhost:14791/received
```

To use a real provider, set `QEDACT_PROMPT_UPSTREAM=https://openrouter.ai/api/v1` and a key of your own in `QEDACT_PROMPT_KEY`.

The request and reply shapes were checked against [OpenRouter's API reference](https://openrouter.ai/docs/api-reference/overview) in December 2026: its request fields, its content parts (`text`, `image_url`, `input_audio`, `video_url`, `file`), its errors, and its stream, with keep-alive comments, `data: [DONE]` and errors inside a chunk. `every_text_field_of_the_api_reference_is_scanned`, in `formats/openrouter/src/redaction_tests.rs`, has a case for each field that holds text.
