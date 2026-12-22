# The OpenRouter adapter

The OpenRouter adapter, `adapters/openrouter`, is an inline proxy for chat completions in OpenRouter's shape, which is OpenAI's. It sits between an app that sends prompts and the provider, as a second safety net: the app isn't supposed to send PHI, and the provider may keep none, but if a prompt carries some anyway, the provider sees stand-ins.

It's off unless `QEDACT_PROMPT_LISTEN` is set. Point the app's base URL at it, as `http://qedact:8790/api/v1`, and keep its API key: the `Authorization` header goes upstream unchanged and is never logged.

## What it serves

| Request | What happens |
|---|---|
| `POST /api/v1/chat/completions`, `POST /v1/chat/completions` | scanned, redacted, forwarded to `QEDACT_PROMPT_UPSTREAM` + `/chat/completions`, the reply restored |
| `GET /api/v1/models`, `GET /v1/models` | passed through |
| `GET /healthz`, `GET /readyz` | qedact's health |
| anything else | 404, as an OpenAI-style error |

Upstream it sends `Authorization`, `HTTP-Referer`, `X-Title`, `Accept`, `Content-Type: application/json` and `Accept-Encoding: identity`, over the same TLS client and CA bundle (`QEDACT_CA_FILE`) as the OTLP upstream. A body that isn't a chat request gets a 400; an unreachable provider, a 502. The provider's own errors come back with their status, restored.

## What it reads

The body is parsed as JSON. These are scanned:

- `messages[].content`, a string or an array of parts. A `text` part is scanned; an `image_url`, `file` or `input_audio` part can't be, and is an **attachment**.
- `messages[].tool_calls[].function.arguments`, a JSON string: it's parsed and read as `key: value` lines, so each value is scanned with its key beside it, and values under sensitive keys (`[keys] redact` in the policy) are redacted whole, as for telemetry.
- tool results (`role: tool` content), JSON or not, the same way;
- `messages[].reasoning`, `messages[].name`, the top-level `prompt` and `user`.

Every other field, `model`, `temperature`, `tools`, `response_format` and the rest, is forwarded untouched. A request with nothing found is forwarded byte for byte.

Findings carry the field they came from, as `messages[user].content`, `messages[assistant].tool_calls[].arguments` or `messages[tool].content`, and the calling app: the `X-Title` header, else the `HTTP-Referer` host, else `unnamed-app`. The `user` field isn't used for attribution, since it may itself be an email; it is scanned instead.

Long texts are scanned in pieces of at most 1536 bytes, cut at lines and then spaces, so each piece fits the detector's cache. A conversation resends its history every turn, and the history's pieces come back from the cache instead of being read again.

## Stand-ins

Each value is replaced by a stand-in, readable and plainly fake:

```
Please write a reminder for [PERSON_75762A], born [DATE_TIME_91B5EC]. Call [PHONE_NUMBER_DE3E80].
```

- The form is `[ENTITY_HEX]`: the entity, then the first 6 hex digits of HMAC-SHA256(key, entity, 0, the value lowercased with its whitespace collapsed). In `user` and `name`, where brackets don't belong, it's bare: `EMAIL_ADDRESS_B448A9`.
- The same value gets the same stand-in in every message and every turn, with no state kept, so the model can follow who is who across a conversation.
- If two values in one request would share a stand-in, the second gets two more digits, until they differ.
- A value under a sensitive key takes the entity the detectors found in it, or `SENSITIVE_KEY` if they found none.
- Inside JSON, a stand-in is written as a JSON string, so tool arguments and tool results stay valid JSON; a number becomes `"[ENTITY_HEX]"`.

The key is `QEDACT_PROMPT_KEY`, hex, 16 bytes or more. If it's unset, qedact makes one at startup and says so in its log: stand-ins then change when qedact restarts, which breaks nothing within a request but means a conversation that spans a restart sees new ones.

Stand-ins are linkable on purpose: while the key lasts, the provider can tell that two requests mention the same person, though not who. That's why they aren't covered by the proof that redaction hides the redacted bytes, which holds for type labels like `<PERSON>`; a stand-in is a function of the value. Keep the key secret, and rotate it to unlink.

## The reply

The provider's reply is restored with the map built from this request's own stand-ins, and nothing else: a stand-in from another request, or one the model made up, is left as it is.

- **Whole replies:** every string in the JSON is restored; `tool_calls[].function.arguments` is restored with JSON escaping, so the arguments stay valid JSON.
- **Streamed replies** (`"stream": true`): the upstream's server-sent events are relayed as they arrive, `: OPENROUTER PROCESSING` keep-alives and `data: [DONE]` included. In each choice's `delta.content`, `delta.reasoning` and tool call arguments, qedact holds back the tail of a delta that could be the start of a stand-in, at most a stand-in's length, and sends it with the next delta, so a stand-in split across events is still put back. What's held at a `finish_reason` is sent in that event; anything left at `[DONE]` goes in one more event just before it.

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
| leak rate | 1.9% of values not fully covered (1.2% missed, 0.7% partly) |
| false alarms | 240.8 per 1000 texts |
| tool results | 0.0% leak, 430 false alarms per 1000 (mostly resource UUIDs) |
| what leaks | MRNs with no label beside them, as `Progress note for … (8373814)`; datetimes at the start of a line, read as log timestamps |

`make eval-prompts` compares against `baseline-prompts-test.json`.

`make leakcheck-prompts` sends synthetic chat requests through the adapter in compose to `tools/mock-llm`, whole and streamed, with PHI in every field above, and fails if any planted value reached mock-llm or a reply came back without its originals. `make leakcheck-prompts-flag` checks that flag mode fails it. Both are in `make verify`.

## What it costs

`make bench-prompts` runs qedact and mock-llm on this machine and sends the same requests straight to mock-llm and through qedact, one at a time, whole replies. Added latency in milliseconds, with `NER_THREADS=16` on 24 cores:

| size | requests | text | added p50 | added p99 |
|---|---|---|---|---|
| 200 B | 300 | fresh | 65 | 106 |
| 200 B | 300 | repeat | 0.15 | 0.34 |
| 2 KB | 200 | fresh | 502 | 703 |
| 2 KB | 200 | repeat | 0.23 | 0.33 |
| 20 KB | 60 | fresh | 1983 | 3156 |
| 20 KB | 60 | repeat | 1.1 | 1.5 |
| 100 KB | 20 | fresh | 11646 | 16175 |
| 100 KB | 20 | repeat | 12.6 | 22.1 |

mock-llm itself answers in under 1 ms at every size.

A repeat is the same body again, as a conversation resends its history: its pieces come from the cache, and the added time is parsing, splicing and restoring. Fresh text is all model time, about 0.1 to 0.25 ms a byte: the name models read each new piece in full. In a conversation only the newest message is fresh, so a turn costs what its new text costs. A 100 KB paste of new text adds seconds.

## mock-llm

`tools/mock-llm` stands in for the provider in tests and the demo; nothing here calls a real LLM. It answers `POST /api/v1/chat/completions` by echoing the last user message, `You said: …`, whole or as events six characters at a time with a keep-alive first; when the request offers tools, it also calls the first one with `{"echo": …}`. It keeps the bodies it received: `GET /received` lists them, `DELETE /received` forgets them.

In compose it's `mock-llm`, on `127.0.0.1:${MOCK_LLM_PORT:-14791}`; the adapter is on `127.0.0.1:${QEDACT_PROMPT_PORT:-14790}`:

```sh
curl -s localhost:14790/api/v1/chat/completions -H 'X-Title: demo' -H 'Content-Type: application/json' \
  -d '{"model":"mock/echo","messages":[{"role":"user","content":"Remind Ada Okafor, MRN 48213977, about Tuesday"}]}'
curl -s localhost:14791/received
```

To use a real provider, set `QEDACT_PROMPT_UPSTREAM=https://openrouter.ai/api/v1` and a key of your own in `QEDACT_PROMPT_KEY`.

The request and reply shapes follow OpenRouter's published chat completions API, which is OpenAI's: roles `system`, `developer`, `user`, `assistant` and `tool`; content parts `text`, `image_url`, `file` and `input_audio`; `tool_calls` with JSON-string arguments; server-sent events ending in `data: [DONE]`.
