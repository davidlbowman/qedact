# The JSON scan API

`adapters/json` is an HTTP API any program can call: send a document, get it back redacted, with a list of what was found. It's off unless `QEDACT_JSON_LISTEN` is set.

```sh
curl -s localhost:8792/v1/scan -H 'Content-Type: application/json' -H 'X-App: intake' \
  -d '{"visit": 88120, "note": "Marisol Okafor called from 206-555-0143"}'
```

```json
{"redacted":true,
 "document":{"visit":88120,"note":"<PERSON> called from <PHONE_NUMBER>"},
 "findings":[
  {"path":"$.note","in":"value","entity":"PERSON","detector":"multilingual-bert-ner-compact","score":1.00,"start":0,"end":14},
  {"path":"$.note","in":"value","entity":"PHONE_NUMBER","detector":"multilingual-bert-ner-compact","score":1.00,"start":27,"end":39}]}
```

## Requests

| `POST /v1/scan` with | The answer |
|---|---|
| `Content-Type: application/json` | one object, as above |
| `application/x-ndjson` | one such object per line, in the order of the documents; blank lines are skipped |
| `text/plain` | one object, whose `document` is the text as a JSON string |

| Option, in the query | |
|---|---|
| `replace=labels` | the default: `<PERSON>` and so on |
| `replace=stand-ins` | `[PERSON_75762A]`, the same for the same value; see [below](#stand-ins) |
| `return=findings` | leave `document` out |

- **`X-App`** names the caller, for the reports. Without it, it's `unnamed-app`. It's shown in metrics and logs, so it must not hold anything private.
- **`Authorization: Bearer TOKEN`** is asked for if `QEDACT_JSON_TOKEN` is set, and compared in constant time. Without a token, anyone who can reach the port can use it.
- **`Content-Encoding: gzip`** is read. Any other encoding is refused.
- `GET /healthz` and `/readyz` answer as on the other listeners.

A request is refused whole if any part of it can't be read, with `{"error": "..."}`:

| Status | When |
|---|---|
| 400 | not JSON (the error gives the line and byte, never the text), not UTF-8, an unknown option, or stand-ins without a key |
| 401 | no token, or a wrong one |
| 413 | over `QEDACT_JSON_MAX_BODY_MIB`, before or after decompression; more than 20,000 values to make stand-ins for; or names so long, for how many values there are, that reading them would fill the memory |
| 415 | another content type or encoding |
| 503 | qedact is shutting down |

## Findings

- `path` is a JSON path. A member name in it that holds something detected is shown redacted, as `$["<EMAIL_ADDRESS>"]`, and one over 128 bytes as `*`.
- `in` is `value`, or `name` when it was the member's name that held it.
- `start` and `end` are UTF-8 bytes of the decoded string, name or number at that path, before redaction. For `text/plain` they are bytes of the body.
- No finding, error, log line or metric holds a value.

They also go where every other finding goes, with `qedact.signal` = `json`: the log, the backend and the dashboard, and to the owning team by the caller's name. There the field is a path without indices, as `rows[].note`, and a member name is shown only if it is a plain word of letters, up to four digits, `_`, `-` and `.` in which nothing was detected. Any other is `*`. With `return=findings` they're reported as `flagged`, since qedact replaced nothing.

## What happens to a document

- **Only strings change**, except as listed here. Numbers keep the digits they were written with, members keep their order, and of two members with the same name both are scanned and both stay. Whitespace between tokens is dropped, and escapes are written in their shortest form.
- **Each value is read with its name**, as `chart_no: A48-213977`, because a name often says what a bare value is.
- **A string that is itself JSON** is read as JSON and stays valid JSON.
- **Under a sensitive name**, `[keys] redact` in [the policy](../configuration.md), every string and number at any depth is replaced whole. The label says what was found in it, or `<REDACTED>` if nothing was. Each name is matched alone, so in `{"user": {"name": ...}}` a pattern for `user.name` doesn't match. `true`, `false`, `null` and empty strings stay.
- **Numbers** elsewhere are replaced only if they have five digits or more and their name is one of `[detect.keyed_values]`, such as `chart_no`. Any other number is kept, even one that looks like a phone number, since most long numbers are durations and counts. A replaced number becomes a string.
- **Member names** are scanned for the kinds in `[detect.keys] entities`, such as emails and SSNs, as attribute keys are in telemetry. A person's name used as a member name is not replaced. If two new names in one object would be the same, the later ones get `_2`, `_3`, so that no member is lost.
- `[keys] skip` and `machine_names` aren't used: they name OpenTelemetry's attributes.

With `QEDACT_MODE=flag` the document comes back unredacted, with `"redacted": false`, and its findings are reported as `flagged`. Check that field if you store the answer.

## Stand-ins

`replace=stand-ins` needs `QEDACT_JSON_KEY`, and works [as for prompts](openrouter.md#stand-ins): `[PERSON_75762A]`, from an HMAC of the value under that key.

**A stand-in is linkable.** While the key lasts, whoever has the documents can tell that two of them mention the same person, and can count how often, though not who it is. Whoever has the key as well can test a guess, and there are few enough SSNs to try them all. So stand-ins are pseudonyms and labels aren't, and the proof that redaction leaves nothing of a value covers labels only. Use them only if you need to join on a value, keep the key secret, and change it to unlink.

## What is proved

The walk over a document's strings, and putting them back, are the prompt adapter's, `adapters/prompts/request_texts`: every string is among the texts read, and a rewritten string is the original with the detected ranges replaced. `adapters/json/redaction` is around that, and is tested, not proved: which numbers count, sensitive names, member names, and paths.

## Settings

| Variable | Default | |
|---|---|---|
| `QEDACT_JSON_LISTEN` | `off` | the address, as `0.0.0.0:8792`; TLS as for OTLP/HTTP |
| `QEDACT_JSON_TOKEN` | none | the bearer token callers must send |
| `QEDACT_JSON_KEY` | none | hex, 16 bytes or more, for stand-ins |
| `QEDACT_JSON_THREADS` | 16 | connections served at once |
| `QEDACT_JSON_MAX_BODY_MIB` | 16 | the largest request, after decompression |

Metrics: `qedact_json_requests_total{outcome, app}`, with the outcomes `scanned`, `invalid`, `too_large`, `unauthorized` and `draining`, `qedact_json_scan_duration_seconds`, and the findings and detector metrics every adapter shares.
