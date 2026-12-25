# Configuration

## The policy

**The policy**, `apps/qedact/qedact.toml`, decides what is scanned and what counts. Every string in every trace, log and metric is scanned unless the policy says otherwise.

- `[keys] redact`: patterns for attribute keys whose whole value is replaced with `<REDACTED>`, whatever it holds. Their names say they carry identifiers, so qedact doesn't rely on detection for them.
  - Each pattern must match the whole key.
  - Nested keys are matched alone: in `patient = {mrn = ...}`, both `patient` and `mrn` match.
  - The shipped list covers keys with a word like `patient`, `mrn`, `ssn`, `dob`, `email`, `phone`, `zip` or `member_id` as a dotted, dashed or underscored part; a key that is just `address` (but not `server.address`, a host name); OpenTelemetry's `enduser.*`, `user.*`, `client.address` and peer addresses; and headers that carry credentials or identities.
- `[keys] skip`: keys left as they are. Only identity the deployment sets, like `service.name`, never something the app writes, since an app can put PHI under any key it uses.
- `[keys] machine_names`: keys whose values name code or infrastructure, such as `db.system.name`, `http.route`, `k8s.pod.name` and `code.function.name`. Their values are still scanned, and whatever a pattern finds is redacted, but a name model's guess at part of one word there doesn't count; [detection](detection.md#what-isnt-personal) has the exact rule. If your code writes raw paths into `http.route`, or puts people's names in pod names, take that key out of the list. `code.location` stands for the source location that findings carry.
- `[detect]`:
  - `score_threshold`, the lowest score that counts (0.4), and `min_length`, below which text isn't scanned (3).
  - `ignore_entities`: found but not redacted. By default `ORGANIZATION`, which isn't among HIPAA's identifiers and is the models' most common false positive (a clinic's own name, a vendor, a lab panel like `CMP`), and `MISC`, the general model's catch-all.
  - `template_cache` (default 100000): most telemetry repeats a few hundred log lines with different ids, so the models read each shape once. A text with its digit runs, hex ids and UUIDs masked is a template, and a text whose template was read reuses that reading, its hits moved to where its own runs fall. `0` makes the models read every text.
  - `gate = { known_after = 0, words = 200000 }`, off by default: when `known_after` is set, a text whose words all appeared in at least that many texts the models read, none of them inside an entity, skips the models. It remembers `words` words.
  - `mode`: `"standard"`, the default, or `"strict"` (see [strict mode](detection.md#strict-mode)).
- `[[detect.types]]`: your own data types, and changes to the built-in ones; see [adding your own data types](custom-data-types.md).
- `[detect.slots]`: what qedact learns from a [template's slots](detection.md#template-slots). `enabled` (true), `min_observations` (8 sightings before a slot or template counts), `min_share` (0.5 of sightings detected as one entity), `max_templates` (10000), and `half_life` (1000 sightings).
- `[detect.strict]`: for strict mode. `allow_keys`, patterns for attribute keys whose values are safe (replacing the default list), matched against the key in snake case, so `host.name` is `host_name`; `allow_uuids` and `allow_hex_ids` (both true), whether those shapes are safe.
- `[detect.keyed_values]`: for each entity, patterns for the [keys whose values in text](detection.md#values-named-by-a-key) are that entity. Patterns are written in lower snake case, match the whole key, and any prefix is allowed. The shipped table covers names (`first_name`, `given`, `patient`, `username`, `login`), MRNs and patient ids, prescription, member, claim and referral numbers, driver's licenses, SSNs, dates of birth, death, admission, discharge and service, street lines, cities and ZIP codes.
- `[detect.entity_thresholds]`: per-entity thresholds. `URL = 0.6`, because a dotted name like `clinic.lab_results` scores 0.5 as a URL, and a URL with a scheme 0.6.
- `[detect.keys] entities`: attribute keys are scanned only for kinds with an unambiguous shape, like emails and SSNs. A name model's guess would rename the attribute, and keys rarely hold PHI.
- `[[detect.models]]`: the name models, which find what has no fixed shape: names, places, and loosely written dates and ids.
  - `path` is inside `QEDACT_MODELS`; `labels` maps the model's labels to entities; `low_scores` scales down labels the model over-uses, as Presidio does for the Stanford model's `ID`.
  - `find_above`: report a word once the model gives any one label at least this probability, averaged over the word's pieces, instead of only when that label is its likeliest. Lower finds more and raises more false alarms.
  - `find_label_above`: a least probability of its own for a label, as in `{ SECRET = 0.6 }`, in place of `find_above`.
  - `precision` is `"int16"`, the default, which rounds the dense layers to 16-bit integers and is faster, or `"f32"`, exactly as trained. A [packed model](detection.md#the-name-model), as the shipped one is, holds only the rounded weights and is refused with `"f32"`.
  - The shipped model is a six-layer multilingual BERT that `scripts/train-model.sh` makes, for names in any script and in telemetry, clinical notes and prompts; see [how it is made](detection.md#how-the-name-model-is-made). More than one model can be listed: each reads every text, and their findings are combined. `StanfordAIMI/stanford-deidentifier-base` and `dslim/bert-base-NER` are fetched too, and work with `labels = { PATIENT = "PERSON", HCW = "PERSON", HOSPITAL = "LOCATION", VENDOR = "ORGANIZATION", DATE = "DATE_TIME", ID = "ID", PHONE = "PHONE_NUMBER" }` and `labels = { PER = "PERSON", LOC = "LOCATION", ORG = "ORGANIZATION", MISC = "MISC" }`.
- `[prompts]`: for the [OpenRouter adapter](adapters/openrouter.md). `block` and `flag`, entities to refuse a chat request for or to forward unchanged with a finding (every other entity gets a stand-in), and `attachments`, `"block"` (the default) or `"pass"` for images, files and audio, which can't be scanned.

## Changing the policy

`qedact check --policy FILE` validates a policy without running the service, and shows what it finds in text on standard input.

qedact reads the policy file again every `QEDACT_POLICY_RELOAD` seconds (10; `off` to stop), and at once on SIGHUP. A changed policy is checked in full before it's used: one that doesn't parse, whose types fail their examples, or whose models don't load, is refused with a log line and `qedact_policy_reloads_total{outcome="refused"}`, and the running policy stays. A good one replaces it between requests, and cached detections are dropped so every text is read under the new rules.

Changing a model's path or settings, or `template_cache` or `gate`, loads the models again. For a moment both sets are in memory, so leave room for twice the models' size: 180 MB more for the shipped one.

With Docker, mount the policy's folder rather than the file itself: most editors save by replacing the file, and a container that mounts a single file keeps seeing the old one. The demo's `compose.yaml` mounts the one file, so there, restart qedact after an edit, or write the file in place.

## Who owns a finding

A finding is routed to the team that owns the code that logged it, so the fix lands with the people who can make it.
- **From CODEOWNERS:** `QEDACT_CODEOWNERS` names a CODEOWNERS file, read with GitHub's rules: gitignore-style patterns, and the last matching line wins. The first owner on the line is the team; all of them are the contact.
- **From the policy:** `[[owners.rules]]` entries name a `team`, an optional `contact`, and `paths` (CODEOWNERS patterns), `services` (`service.name` values) or both. They are checked after the CODEOWNERS file, and again the last match wins, so a policy rule can claim a service whatever the file says.
- **Paths:** the path is taken from the finding's code location (`qedact.source.code`). `[owners] code_roots = ["/srv/app/"]` strips build prefixes so paths match the repository. Locations longer than 1024 bytes are left unowned.
- **Where it shows:** findings carry `qedact.owner.team` and `qedact.owner.contact`, `qedact_findings_total` has a `team` label, and the dashboard groups by team. The alert in `deploy/grafana/alerting.yaml` fires once per team, and its notification policy routes on `qedact_owner_team`: point each route at that team's contact point.
- **Reloads:** both files are read again with the policy, so editing either changes routing without a restart.

```toml
[owners]
code_roots = ["/srv/app/"]

[[owners.rules]]
team = "labs"
contact = "#labs-oncall"
paths = ["clinic/labs/"]

[[owners.rules]]
team = "patient-portal"
services = ["patient-portal"]
```

The demo mounts `deploy/demo/CODEOWNERS`, which gives its three code folders to `@clinic/labs`, `@clinic/patients` and `@clinic/billing`.

## Settings

Every setting is an environment variable. Seconds may be fractional, as `0.5`.

### Turning on only what you use

Each input is separate, and only the ones you set are on. qedact won't start with none.

| Input | On when you set |
|---|---|
| [Telemetry](adapters/otlp.md) | `QEDACT_UPSTREAM` |
| [AI prompts](adapters/openrouter.md) | `QEDACT_PROMPT_LISTEN` |
| [The JSON scan API](adapters/json.md) | `QEDACT_JSON_LISTEN` |
| [ClickHouse INSERTs](adapters/clickhouse.md) | `QEDACT_CLICKHOUSE_LISTEN` and `QEDACT_CLICKHOUSE_UPSTREAM` |

Only the prompt adapter, for example:

```sh
QEDACT_PROMPT_LISTEN=0.0.0.0:8790 QEDACT_POLICY=qedact.toml QEDACT_MODELS=models qedact
```

- **Findings** go to `QEDACT_UPSTREAM` as logs. Without it they are only in qedact's own log and counted in `/metrics`.
- **To send findings upstream without taking telemetry,** set `QEDACT_UPSTREAM` with `QEDACT_LISTEN=off` and `QEDACT_GRPC_LISTEN=off`.
- **The Helm chart** has a [switch for each](operations.md#on-kubernetes), and the demo runs everything but ClickHouse.

What is looked for is optional too: turn off any [type of data](custom-data-types.md#changing-a-built-in-type), such as passwords and keys, in the policy.

### The service

| Variable | Default | What it sets |
|---|---|---|
| `QEDACT_CA_FILE` | the image's bundle | PEM roots for an `https://` upstream |
| `QEDACT_TLS_CERT`, `QEDACT_TLS_KEY` | none | serve every listener but the health one over TLS 1.3 |
| `QEDACT_HEALTH_LISTEN` | `127.0.0.1:13133` | plain HTTP for `/healthz`, `/readyz` and `/metrics` |
| `QEDACT_POLICY` | `/etc/qedact/qedact.toml` | the policy file |
| `QEDACT_POLICY_RELOAD` | 10 | seconds between checks of the policy file, or `off` |
| `QEDACT_MODELS` | `/models` | the folder the policy's model paths are in |
| `QEDACT_CACHE` | 100000 | texts whose detections are kept |
| `QEDACT_MODE` | `redact` | `redact`, or `flag` to report and forward unchanged |
| `QEDACT_NO_FINDING_LOGS` | unset | set to send no findings upstream |
| `QEDACT_CODEOWNERS` | none | a CODEOWNERS file whose owners findings are routed to |
| `QEDACT_METRICS_INTERVAL` | 15 | seconds between metric pushes upstream, or `off` |
| `QEDACT_SHUTDOWN_TIMEOUT` | 10 | seconds to drain on SIGTERM |
| `NER_THREADS` | one per core | threads the name model uses |
| `NER_TEAM` | 4 | the fewest of those threads that read one batch together |
| `HOSTNAME` | `qedact` | the name of this instance in what it reports |

### OTLP

| Variable | Default | What it sets |
|---|---|---|
| `QEDACT_UPSTREAM` | none | turns OTLP on: where redacted telemetry goes, as `http(s)://host:4318` |
| `QEDACT_UPSTREAM_HEADERS` | none | headers for the upstream, as `k=v,k=v` |
| `QEDACT_UPSTREAM_CERT`, `QEDACT_UPSTREAM_KEY` | none | a client certificate for an upstream that asks (mTLS) |
| `QEDACT_TIMEOUT` | 30 | seconds to wait for the upstream |
| `QEDACT_LISTEN` | `0.0.0.0:4318` | OTLP/HTTP, or `off` |
| `QEDACT_GRPC_LISTEN` | `0.0.0.0:4317` | OTLP/gRPC, or `off` |
| `QEDACT_THREADS`, `QEDACT_GRPC_CONNECTIONS` | 16, 64 | connections served at once |
| `QEDACT_MAX_BODY_MIB` | 64 | the largest request, after decompression |
| `QEDACT_QUEUE` | `memory` | `memory` (or `on`), `disk` to keep the queue on disk across crashes, or `off` to wait for the upstream before answering |
| `QEDACT_QUEUE_DIR` | `/var/lib/qedact/queue` | the folder a disk queue keeps its requests in |
| `QEDACT_QUEUE_SIZE`, `QEDACT_QUEUE_MAX_MIB` | 1000, 1024 | the most requests, and gzipped MiB, the queue holds |
| `QEDACT_QUEUE_CONSUMERS` | 10 | sends from the queue at once |
| `QEDACT_RETRY_INITIAL`, `QEDACT_RETRY_MAX_INTERVAL` | 5, 30 | seconds before the first retry, and the longest wait between retries |
| `QEDACT_RETRY_MAX_ELAPSED` | 300 | seconds after which a request is dropped, or `off` |

### AI prompts

| Variable | Default | What it sets |
|---|---|---|
| `QEDACT_PROMPT_LISTEN` | `off` | the [OpenRouter adapter](adapters/openrouter.md)'s address, as `0.0.0.0:8790`; TLS as for OTLP/HTTP |
| `QEDACT_PROMPT_FORMAT` | `openrouter` | the API the prompt adapter speaks; [adding an input](adding-an-input.md) shows how to add one |
| `QEDACT_PROMPT_UPSTREAM` | `https://openrouter.ai/api/v1` | the provider's API base |
| `QEDACT_PROMPT_KEY` | made at startup | hex, 16 bytes or more: the key stand-ins are derived from; unset, they change across restarts |
| `QEDACT_PROMPT_THREADS` | 32 | chat connections served at once |
| `QEDACT_PROMPT_TIMEOUT` | 300 | seconds to wait on each read from the provider |
| `QEDACT_PROMPT_MAX_BODY_MIB` | 32 | the largest chat request |

### The JSON scan API

| Variable | Default | What it sets |
|---|---|---|
| `QEDACT_JSON_LISTEN` | `off` | the [JSON scan API](adapters/json.md)'s address, as `0.0.0.0:8792`; TLS as for OTLP/HTTP |
| `QEDACT_JSON_TOKEN` | none | the bearer token its callers must send |
| `QEDACT_JSON_KEY` | none | hex, 16 bytes or more: the key its stand-ins are derived from; unset, it makes none |
| `QEDACT_JSON_THREADS` | 16 | its connections served at once |
| `QEDACT_JSON_MAX_BODY_MIB` | 16 | its largest request, after decompression |

### ClickHouse

| Variable | Default | What it sets |
|---|---|---|
| `QEDACT_CLICKHOUSE_LISTEN` | `off` | the [ClickHouse adapter](adapters/clickhouse.md)'s address, as `0.0.0.0:8124`; TLS as for OTLP/HTTP |
| `QEDACT_CLICKHOUSE_UPSTREAM` | required with it | ClickHouse's HTTP interface, as `http(s)://host:8123` |
| `QEDACT_CLICKHOUSE_TYPED_COLUMNS` | `refuse` | for a value found where the column's type holds no label: `refuse` the INSERT, or store `null` |
| `QEDACT_CLICKHOUSE_KEEP_COLUMNS` | none | columns of such types to forward as they are, as `visits.seen_at,created_on` |
| `QEDACT_CLICKHOUSE_KEY` | made at startup | hex, 16 bytes or more: the key deduplication tokens are derived from |
| `QEDACT_CLICKHOUSE_THREADS` | 32 | its connections served at once |
| `QEDACT_CLICKHOUSE_TIMEOUT` | 300 | seconds to wait for ClickHouse |
| `QEDACT_CLICKHOUSE_MAX_BODY_MIB` | 64 | its largest INSERT, after decompression |
