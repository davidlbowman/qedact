# Operations

## Running it for real

- **Point apps at qedact directly, or at a Collector in front of it.** qedact takes gRPC and HTTP, protobuf or JSON, and queues and retries toward the upstream itself, so SDKs need no Collector. A Collector in front helps with batching.
- **Turn on TLS.**
  - **Listeners:** `QEDACT_TLS_CERT` (a PEM chain, leaf first) and `QEDACT_TLS_KEY` (EC P-256 or Ed25519; RSA keys aren't supported for serving) put the listeners on TLS 1.3. ALPN is `h2` for gRPC and `http/1.1` for HTTP.
  - **Upstream:** an `https://` `QEDACT_UPSTREAM` is checked against `QEDACT_CA_FILE` (default: the image's bundled roots). `QEDACT_UPSTREAM_CERT` and `QEDACT_UPSTREAM_KEY` present a client certificate, if the upstream needs mTLS.
  - **Headers:** `QEDACT_UPSTREAM_HEADERS` adds headers such as an API key.
  - **Health checks** use a plain port bound to loopback (`QEDACT_HEALTH_LISTEN`, 127.0.0.1:13133), so they work with TLS on.
- **Narrow the network paths.** Apps reach only qedact, and only qedact reaches the egress. `compose.yaml` does this with two networks.
- **No fallback route.** Give apps no route around qedact. If it's down, telemetry queues and then drops rather than leaking.
- **Size it for your volume.**
  - Templates make repeated lines nearly free. A line of a new shape takes a few ms of model time, spread over every core.
  - `QEDACT_THREADS` sets how many connections are served at once, and `NER_THREADS` how many threads the models use.
  - The cache absorbs repeated text, such as span names and templated messages.
- **Start in flag mode,** check the findings for false positives, adjust `qedact.toml`, [your record numbers' format](custom-data-types.md) above all, then switch to `redact`.
- **Keep the backend under a BAA** and treat it as a PHI system anyway. Redaction reduces exposure, but it isn't a guarantee.

## Flagging

Findings go to the same backend as the data, as logs of the service `qedact`. Each finding has these attributes:
- `qedact.entity`, `qedact.field` and `qedact.detector`;
- `qedact.source.service`, `qedact.source.instance` and `qedact.count`;
- `qedact.signal`, `qedact.action` (`redacted`, `flagged` or `blocked`) and `qedact.score`, the highest score;
- `qedact.owner.team` and `qedact.owner.contact`, when [someone owns it](configuration.md#who-owns-a-finding);
- `qedact.source.code`: the line of code that logged it, as `billing/claims.py:214 (submit_claim)`. It is taken from the record's `code.*` attributes, which OTel's logging bridges set. Anything detected in the location, such as a username in a path, is redacted from the finding too.

Each is also linked to the trace and span it came from.

- **The Grafana dashboard** (it needs `QEDACT_UPSTREAM`) *qedact: PHI and PII in telemetry* shows:
  - redactions by kind over time;
  - a table of the service, line of code and field each one came from;
  - the findings themselves, each linked to its trace.

  Fix the table's rows at the source. Redaction is the safety net.
- **The alert** *PHI or PII found in telemetry* fires when anything is redacted. Add a contact point to send it somewhere.
- **qedact's own stderr** gets a JSON line for each request.
- **qedact's own health** is on the dashboard's *qedact itself* row: requests by outcome, detection time, the queue, the upstream, and policy reloads. See [below](#watching-qedact).

**Flag mode** (`QEDACT_MODE=flag`) reports findings and forwards the data unchanged. Use it to try a policy on a service before turning redaction on.

## Watching qedact

- **Metrics:** `GET /metrics` on the health listener serves Prometheus text. The same metrics are pushed upstream as OTLP every `QEDACT_METRICS_INTERVAL` (15 s; `off` to stop), as the service `qedact`, so the backend has them with no scrape config. The dashboard's *qedact itself* row draws them.

| OTel name | Prometheus name | What it counts |
|---|---|---|
| `qedact.requests` | `qedact_requests_total` | export requests, by `signal`, `protocol` and `outcome`: `accepted`, `invalid`, `too_large`, `queue_full`, `queue_unavailable`, `draining`, `upstream_rejected`, `upstream_unavailable`, `failed` |
| `qedact.request.size` | `qedact_request_size_bytes_total` | protobuf bytes received, after decompression |
| `qedact.findings` | `qedact_findings_total` | values found, by `entity`, `service` and the owning `team` |
| `qedact.redactions` | `qedact_redactions_total` | values replaced; none in flag mode |
| `qedact.detection.duration` | `qedact_detection_duration_seconds` | detection time per request, a histogram |
| `qedact.detector.texts`, `.cache.hits`, `.model.reads`, `.template.reuses`, `.gate.skips` | `qedact_detector_*_total` | texts given to the detector, and how each was answered |
| `qedact.slot.inferred` | `qedact_slot_inferred_total` | values redacted because of what their template's slot holds |
| `qedact.strict.redacted` | `qedact_strict_redacted_total` | values strict mode redacted that no detector found |
| `qedact.upstream.duration` | `qedact_upstream_duration_seconds` | time per send upstream, a histogram |
| `qedact.upstream.errors` | `qedact_upstream_errors_total` | failed sends, by `status`: an HTTP status or `connection` |
| `qedact.exports.sent`, `.retried`, `.dropped` | `qedact_exports_*_total` | sends delivered, retried, and given up on, by `reason` |
| `qedact.queue.size`, `.capacity` | `qedact_queue_size`, `qedact_queue_capacity` | requests waiting or being sent, and the most the queue holds |
| `qedact.queue.stored` | `qedact_queue_stored_bytes` | gzipped bytes in the queue |
| `qedact.queue.recovered`, `.discarded` | `qedact_queue_recovered_total`, `qedact_queue_discarded_total` | requests a disk queue found at start, and records it dropped as damaged, by `reason`: `torn` or `corrupt` |
| `qedact.policy.reloads` | `qedact_policy_reloads_total` | policy changes, by `outcome`: `applied` or `refused` |

- **Logs:** a JSON line on stderr for each request, finding, retry given up on, and policy reload.

## On Kubernetes

`deploy/helm/qedact` is a Helm chart, in one of two roles.
- **Inputs:** `inputs.telemetry`, `inputs.prompts`, `inputs.json` and `inputs.clickhouse` each have `enabled`; only telemetry is on by default. The Service, the container and the NetworkPolicy open a port for those that are on, and none for the rest. Rarer settings go in the input's `env`.
  - Without telemetry, `upstream.endpoint` is only where findings go. Set it to `""` to keep them in qedact's log and `/metrics`.
  - `inputs.prompts.keySecret` and `inputs.clickhouse.keySecret` name Secrets with a `key`, in hex. Set them when there's more than one pod, or each pod uses a key of its own.
  - `inputs.json.tokenSecret` names a Secret with a `token` that callers must send. `inputs.json.keySecret` names one with a `key`, needed for `replace=stand-ins`.
- **`role: gateway`** (the default): a Deployment of qedact behind a Service, with an HPA, a PodDisruptionBudget, anti-affinity across nodes, and probes on `/healthz` and `/readyz`. Pods carry Prometheus scrape annotations, and `metrics.serviceMonitor.enabled` adds a ServiceMonitor. With `queue.type: disk` and `queue.disk.persistent: true` it becomes a StatefulSet with a volume per pod, so a restarted pod sends what it held; otherwise a disk queue uses an `emptyDir`, which survives a crash of the container but not of the pod.
- **`role: sidecar`:** qedact runs beside an app (`sidecar.app.*`) in each pod, and the app sends to `http://localhost:4318`.
- **Models:** `models.source` is `image` (an image built `FROM` qedact's with the models at `models.path`), `persistentVolumeClaim`, or `initContainer` (an image with `sh`, whose `models.initContainer.sourcePath` is copied into an `emptyDir`).
- **Policy and owners:** `policy.content` (or `policy.existingConfigMap`) and `policy.codeowners` become ConfigMaps mounted as folders, so edits reach qedact through its reload.
- **TLS and upstream:** `tls.secretName` serves every listener but the health one over TLS from a `kubernetes.io/tls` Secret; `upstream.caConfigMap`, `upstream.clientCertificateSecret` and `upstream.headersSecret` set up an `https` upstream.
- **Locked down:** non-root (65534), a read-only root filesystem, every capability dropped, seccomp `RuntimeDefault`, no service account token, and a NetworkPolicy that admits only the inputs' ports and metrics, and lets out only DNS and the ports in `networkPolicy.upstreamPorts` and of the AI provider and ClickHouse.

The chart passes `helm lint`, and `helm template` renders for the gateway, sidecar, disk, persistent, TLS, PVC and init-container variants and each input alone, every one valid under `kubeconform -strict`. On 2026-12-23 it was installed on a local kind cluster: once with only the prompt and JSON inputs, which answered through their Service, and once with a persistent disk queue, which found all seven queued requests again after its pod was killed. ClickHouse and cloud clusters haven't been tried.

```sh
# telemetry
helm install qedact deploy/helm/qedact \
  --set upstream.endpoint=http://otel-collector.observability:4318 \
  --set-file policy.content=apps/qedact/qedact.toml \
  --set models.source=persistentVolumeClaim --set models.persistentVolumeClaim.claimName=qedact-models

# only the prompt adapter
kubectl create secret generic qedact-prompt-key --from-literal=key=$(openssl rand -hex 32)
helm install qedact deploy/helm/qedact \
  --set inputs.telemetry.enabled=false --set upstream.endpoint= \
  --set inputs.prompts.enabled=true --set inputs.prompts.keySecret=qedact-prompt-key \
  --set models.source=persistentVolumeClaim --set models.persistentVolumeClaim.claimName=qedact-models
```

## Stopping

On SIGTERM or SIGINT, as Docker and Kubernetes send, qedact stops taking requests (503 with `Connection: close`, or UNAVAILABLE, and `/readyz` fails), finishes those in flight, pushes its metrics once more, and sends what's in the queue. It exits 0 once that's done or `QEDACT_SHUTDOWN_TIMEOUT` (10 s) passes, logging what was left. A second signal exits at once. Give the orchestrator a longer grace period than the timeout; `compose.yaml` gives 15 s. With a disk queue, what wasn't sent by then stays on disk for the next start.

The image is `FROM scratch` and runs as user 65534 with no shell, so it suits a read-only root filesystem; the disk queue's folder is created owned by that user.

## A three-hour soak

On 2026-12-22, one process with 12 model threads took three hours of made-up traffic: load on the OTLP endpoint in bursts, 20 marked log records a second, and AI prompts and JSON scans beside them. Every 20 minutes the upstream refused everything for a minute, and every 10 minutes the policy was reloaded.

| | |
|---|---:|
| Requests the upstream received | 1,574,154 |
| Marked records accepted | 205,861 |
| of those, lost / delivered twice | 0 / 0 |
| Marked values that reached the upstream unredacted | 0 |
| Added latency for a new record, median / usual 99th percentile | 1 ms / 2 ms |
| Memory at the start / at the end | 714 MB / 911 MB |

- **While the upstream was down,** the memory queue filled up and qedact answered `503`, so senders have to retry. It also dropped some exports of its own findings logs, which aren't retried once the queue is full.
- **Memory grows, then levels off.** The caches are bounded but take time to fill, and an outage or a reload raises the peak once: after 50 outages in a row it held at 864 MB, and after 100 reloads at 867 MB.
- **The model has been packed since,** which takes about 340 MB off these figures. On 2026-12-24, a minute of load with the policy reloaded every 15 seconds held at 524 MB and peaked at 635 MB. The build before it held at 853 MB and peaked at 1.76 GB under the same load. It started in 212 MB, where that one took 553 MB.
- **Not covered:** the disk queue (see below), real traffic, and runs of more than three hours.

**Version 0.3.0 had a shorter one,** 15 minutes on 2026-12-23, with three 30-second outages and seven reloads. Each marked record also held a password, an AWS-style key and a login in a database URL. Of 14,532 accepted, none was lost, delivered twice or let a marked value through. Memory went from 732 MB to 878 MB. The three-hour run above was version 0.2.0.

## Killing it with a disk queue

`make crashcheck` sends numbered records to a qedact with `QEDACT_QUEUE=disk`, kills it with SIGKILL about once a second, and restarts it. The upstream refuses everything half the time. Then it checks that every record qedact accepted arrived.

On 2026-12-23:
- **Kills:** 29 in 30 seconds, 256,859 records accepted, none lost. 77 arrived twice: a kill between sending a request and deleting it sends it again, so a backend may see a repeat. With the queue in memory, the same test loses records, as it should.
- **Damaged files:** 40 queued files were cut short, emptied or had a bit flipped between restarts. All 40 were dropped and counted, and none was sent on.
- **A full disk:** qedact answered 503 to what it couldn't store, restarted on the full disk after a kill, and lost nothing it had accepted.
- **Not covered:** a power cut. Each file is synced to disk before qedact answers, but only the process was killed, not the machine.
