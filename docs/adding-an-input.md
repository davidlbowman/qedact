# Adding an input

There are two ways to give qedact a new kind of input:

- **Another JSON API in front of an AI provider.** Describe it, and the prompt adapter does the rest. The description is one Rattle file of 60 to 180 lines, mostly lists. See [A JSON API](#a-json-api).
- **Anything else**, such as another log protocol or a file drop. Write an adapter: one type that implements one trait. See [A whole adapter](#a-whole-adapter).

Each has a small worked example that is built and tested with everything else but isn't in the service: `adapters/prompts/formats/example` and `adapters/example`. Copy the folder and change it. Before you're done, go through [the checklist](#what-makes-an-input-safe).

## A JSON API

It fits if a request is a JSON object sent with `POST`, and the reply is JSON or, streamed, server-sent events that carry JSON.

The rule behind the format is that **what you don't declare is scanned**. An empty description scans every string in a request, drops every header, and refuses every path. Each line you add lets something through, so a line you forget costs a false alarm or a refusal, not a leak.

The example is a made-up API for writing notes. A request, and a streamed reply:

```
POST /v2/replies
{"engine": "m", "live": true, "turns": [{"speaker": "clinician", "parts": [{"kind": "words", "words": "..."}]}]}

event: part_piece
data: {"event":"part_piece","part":0,"piece":{"words":"You sa"}}

event: part_end
data: {"event":"part_end","part":0}
```

### 1. Copy the example

```sh
cp -r adapters/prompts/formats/example adapters/prompts/formats/NAME
```

In its `BUILD.bazel`, rename the crate to `NAME_format` and set `visibility = ["//apps/qedact:__pkg__"]`.

### 2. Describe the API

`format()` returns a `prompt_format::Format`. Places are written as paths: `.turns[].parts[].words` is the `words` of every part of every turn.

**The route, and what goes with a request:**

| Field | What to put there |
|---|---|
| `name` | what `QEDACT_PROMPT_FORMAT` calls it |
| `default_upstream` | the provider's API base; `QEDACT_PROMPT_UPSTREAM` overrides it |
| `scanned_routes` | the paths callers `POST` to, and the path after the API base they go to |
| `passed_routes` | paths passed through on `GET` without a body or a query, such as a list of models |
| `headers.forwarded` | headers sent on as they are, such as the one with the API key; every other header is dropped |
| `headers.forwarded_as_origin` | headers with a URL, sent on as its scheme and host alone |
| `headers.naming_the_app` | headers that name the calling app in findings and metrics |
| `error_body` | an error in the shape the API's clients expect |

**The request** (`RequestFormat`; end it with `..RequestFormat::SCANNED_WHOLE` and declare only what differs):

| Field | What to put there |
|---|---|
| `described_as`, `check` | how a 400 names the request, and what makes a body not one; `check` is for a clear error, not for safety |
| `stream_member` | the top-level boolean that asks for a stream (`stream` if you leave it out) |
| `exempt_paths` | control fields that are never scanned, such as the model's name |
| `identifier_paths` | names and ids, which are scanned but get their stand-in without brackets |
| `harmless_words` | texts that are never scanned when they are exactly this, such as `auto` |
| `schema_members` | top-level members that hold JSON schemas; the member names in them are harmless words too |
| `attachments` | how to notice what can't be scanned; see below |
| `item_labels` | a member that tells a list's items apart in findings, as `messages[user]` |
| `named_in_findings` | member names a finding may show; every other name shows as `*`, since a caller can put anything in a name |

Exempt a field only if the caller can't put free text in it. If in doubt, leave it out.

**Attachments** are blocked by default, and never sent on unnoticed:

- `part_lists`: lists whose items say their kind. An item is an attachment if its kind isn't in `text_kinds`, including a kind the format doesn't know, or if it's of a text kind but has one of the `payload_members`. `attachment_kinds` names the kinds you know, so a finding can say which one it was; any other is reported as unknown.
- `media_paths`: places that hold media whenever they aren't null.
- `payload_paths`: where the bytes or URLs are, so they aren't read as text. They are skipped only in a request in which an attachment was found by one of the rules above. A payload that no rule notices is scanned as text.

**The reply** (`ReplyFormat`). A whole reply needs only `json_members`, the names of members whose text is itself JSON, such as tool arguments: originals put back there are escaped. A streamed one needs `stream`:

| Field | What to put there |
|---|---|
| `fragment_paths` | texts that arrive in pieces; a stand-in split over two events is put back in these |
| `whole_paths` | places whose texts come whole and are to be restored, with all below them, such as an error |
| `index_members` | the members that say which part, choice or call a piece belongs to |
| `fragment_ends` | what says that no more pieces come for a part: a member with any text, as `.choices[].finish_reason`, or with one value, as `.event` with `part_end` |
| `repeated_paths` | members to copy when qedact has to send held text in an event of its own, such as the event's type and its index |
| `end_marker` | a last payload that isn't JSON, such as `[DONE]` |

qedact holds back the end of a piece that could be the start of a stand-in. When the part ends, what's still held goes in the ending event if the text has a place there, and otherwise in an event of its own just before. Forgetting something here can't leak: the caller sees a stand-in where the original should be.

### 3. Turn it on

In `apps/qedact/adapters.rs`, add it to `prompt_formats()`:

```rust
vec![openrouter_format::format(), NAME_format::format()]
```

Add the crate to `deps` in `apps/qedact/BUILD.bazel`. Then start qedact with `QEDACT_PROMPT_LISTEN` and `QEDACT_PROMPT_FORMAT=NAME`. One qedact speaks one format; the first in the list is the default.

qedact refuses to start with a format that has a mistake it can see, such as a path without its leading dot, or an attachment's payload that is also exempt.

### 4. Test it

`adapters/prompts/testing` has what every format's tests need, and the example's `tests.rs` uses all of it:

- `format().problems()` is empty.
- `assert_hides_ssn(&format(), body)`, for each field of the API's reference that holds text, and one that doesn't exist. Write `SSN` where the value goes.
- `redact(&format(), body).blocked`, for each kind of attachment and one that doesn't exist.
- `restored_stream(&format(), &redaction, events, bytes_at_once)`: a reply cut in several ways, two parts streamed side by side, and a text that ends in half a stand-in.
- `Proxy::start(format(), port, ...)`: whole and streamed replies through a real listener, a blocked request, a malformed one, and an unknown path. It uses `port` and the one after it, so pick a free pair.

```sh
tools/dev/check //adapters/prompts/formats/NAME
```

### What you don't have to prove

`request_texts` and `stand_ins` are proved for every list of paths and words, so for your format too: every string of a request that your lists don't exempt reaches the scanner, no detected byte is left in what goes upstream, two values never share a stand-in, and a reply gets exactly the originals back, however it's cut. The proofs take the lists as given. Whether an exempt field really holds no PHI is yours to judge.

### What a description can't say

- A path with a variable part, such as a model's name in the URL. Paths are matched whole.
- A request that isn't a JSON object, such as a form with files.
- A stream that isn't server-sent events.
- Names of members, and numbers outside a text that is JSON: these are never scanned, in any format.

For these, extend the engine in `adapters/prompts`, or write an adapter.

## A whole adapter

An adapter is a type that implements `service::Adapter`:

```rust
pub trait Adapter: Sync {
    fn status(&self) -> Vec<(&'static str, Field<'_>)>;
    fn serve(&self, service: &Service, sink: &dyn TelemetrySink);
    fn wait_until_sent(&self, deadline: Instant) -> usize { 0 }
    fn keeps_unsent_on_disk(&self) -> bool { false }
}
```

- `status` gives fields for the line that qedact logs when it's up, such as the address.
- `serve` listens and works until the process ends. qedact runs it on a thread of its own.
- `wait_until_sent` and `keeps_unsent_on_disk` are for an adapter with a queue: how much is still unsent at the deadline, and whether it survives a restart.

`adapters/example` takes a plain-text note and answers with the redacted note, in 76 lines. For each request an adapter does this:

1. Refuse if `service.lifecycle.is_draining()`; else hold `service.lifecycle.track_request()` until the request is done, so qedact waits for it when it stops.
2. Read the input into texts, each with a `TextOrigin`: who sent it, and which field it was. If you can't read it, refuse it whole.
3. In one call of `service.detection.inspect`, get the hits with `detector.analyze_from(texts, origins, policy)`. One call is one policy, even while a reload lands.
4. Turn hits into findings with `findings::tally` and `findings::add`, under a `signal` name of your own. A finding says where and what kind, never the value.
5. Call `service.record_detection` for the metrics and `service.report(findings, sink)` for the logs. You don't need to know what a sink is; pass on the one `serve` was given.
6. If `service.mode.redacts()`, write `engine::redact(text, hits)` in place of each text. This is the step that is proved to leave no detected byte. Don't cut texts up yourself.
7. Forward the result. If the upstream is down, say so to the caller or queue it.

If the input is JSON, `adapters/json/redaction` does steps 2, 3, 4 and 6 for you, `service::incoming` reads gzip bodies and callers' names, and `service::listener::Listener` serves with TLS.

To turn it on, add its settings to `AdapterSettings` and open it in `AdapterSettings::open`, both in `apps/qedact/adapters.rs`, and add the crate to `apps/qedact/BUILD.bazel`. Settings are read before the models load, so a wrong one stops qedact at once.

A test needs a `Service` without models and a `TelemetrySink` that keeps what it's sent; `core/service/testing` has both, and `adapters/example/src/tests.rs` uses them. Test that a planted value doesn't come out, that a finding was sent, that a malformed input is refused, and that a draining qedact takes nothing new.

## What makes an input safe

- [ ] **It fails closed.** What can't be parsed is refused whole. No error path forwards the original.
- [ ] **It scans by default.** Exemptions are a list of what is known to be harmless, never a list of what to scan. A field the protocol adds next year is scanned.
- [ ] **Exempt fields are closed.** Each is a fixed word, a number or an encrypted blob, not something a caller can write a sentence in.
- [ ] **What can't be scanned is noticed.** Images, files and kinds you don't know count as attachments, so the policy decides.
- [ ] **Everything around the body is covered.** Headers, queries and URLs carry PHI too. Forward only what you listed.
- [ ] **It has limits**: on the head, the body, its size after decompression, idle time and connections.
- [ ] **Logs, metrics, findings and errors hold no content**: no values, no keys, no `Authorization`, and no names a caller made up. Give counts, entity types and outcomes.
- [ ] **A test plants a value in every text field** and looks for it in what went upstream.
- [ ] **Flag mode is tested too.** It forwards unchanged and still reports.
- [ ] **Tests and examples use synthetic data.**
