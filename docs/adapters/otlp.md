# The OTLP adapter

The OTLP adapter, `adapters/otlp`, takes OpenTelemetry traffic in and sends it on, redacted. It's off unless `QEDACT_UPSTREAM` is set. qedact is one static binary. Its image is 4 MB, built `FROM scratch`; the models are mounted beside it. For each request, it:

1. **Reads OTLP** however an SDK or Collector sends it: gRPC on 4317, or protobuf or JSON over HTTP on 4318, plain or over TLS. JSON is turned into the same protobuf first, so everything after this step is one path.
2. **Reads the protobuf on the wire** and visits every string an app could have put PHI in. That covers:
   - resource, scope, span, event, link, log and metric attributes, at any nesting depth;
   - span names, status messages, log bodies and event names;
   - metric names and descriptions.
3. **Writes the request back out canonically.**
   - Only known fields are kept, in schema order.
   - A repeated singular field becomes its last copy, as the Collector would read it.

   So what is forwarded is exactly what was scanned, and protobuf tricks that hide PHI from a naive proxy fail.
4. **Takes JSON apart.** A string with JSON in it, such as `loaded patient {"name": ...}`, is parsed, and each value is scanned on its own. A JSON dump scanned as one text confuses the models.
5. **Redacts values under sensitive keys whole.** These are keys like `patient.*`, `*.mrn`, `*.ssn`, `dob`, `*email*`, `enduser.*`, `client.address`, and headers like `authorization`. Their names say what they carry, and a bare `48291337` can't be recognized as an MRN without them.
6. **Scans every other string** with the recognizers and the name model, in one batch per request. It caches the answers.
7. **Replaces each detection with its type**, as in `lab results ready for <PERSON> (<MEDICAL_RECORD_NUMBER>)`, and forwards the request as protobuf, over TLS if the upstream is `https://`.
8. **Reports a finding for each kind of identifier in each field and line of code.** A finding is a log record of the service `qedact`, linked to the trace it came from. It never contains the value.

It **fails closed**. A request it can't read gets a 400, or INVALID_ARGUMENT over gRPC. Once a request is redacted, it waits in a bounded queue for the upstream, which is retried with backoff while it's down; when the queue is full, qedact answers 503 with `Retry-After`, or UNAVAILABLE, which SDKs retry. Either way, nothing unscanned is forwarded.

## When the upstream is down

qedact sends upstream the way the OTel Collector's exporters do by default.
- **A queue:** a redacted request waits in a bounded in-memory queue (`QEDACT_QUEUE_SIZE`, 1000 requests), and the client gets its success as soon as it's queued. `QEDACT_QUEUE_CONSUMERS` (10) send from it at once.
- **Retries:** a connection error, 429, 502, 503 or 504 is retried with exponential backoff and jitter: first after about `QEDACT_RETRY_INITIAL` (5 s), growing by half each time up to `QEDACT_RETRY_MAX_INTERVAL` (30 s), and never sooner than the upstream's `Retry-After`. After `QEDACT_RETRY_MAX_ELAPSED` (300 s; `off` for no limit) the request is dropped, with a log line and `qedact_exports_dropped_total{reason="retries_exhausted"}`.
- **No retry for refusals:** any other 4xx from the upstream is dropped at once, as `reason="rejected"`.
- **Back-pressure when full:** a full queue answers new requests 503 with `Retry-After`, or UNAVAILABLE over gRPC, so the SDK keeps the data and retries. Findings and qedact's own metrics that find the queue full are dropped and counted (`reason="queue_full"`).
- **Limits:** the queue holds at most `QEDACT_QUEUE_SIZE` requests and `QEDACT_QUEUE_MAX_MIB` (1024) MiB of gzipped requests, whichever is reached first.
- **Where the queue lives:** three choices, by `QEDACT_QUEUE`.
  - `memory` (the default): fastest, but whatever the queue holds is lost if qedact crashes or is killed.
  - `disk`: each request is written to its own file in `QEDACT_QUEUE_DIR` (`/var/lib/qedact/queue`), fsynced with its folder, before the client gets its success. After a crash or SIGKILL, the next start sends everything still there, oldest first. Delivery is at least once, as with the Collector's persistent queue: a request that was being sent when qedact died is sent again, so the upstream may see it twice. Each record carries a SHA-256, so one torn or damaged by a crash is dropped and counted (`qedact_queue_discarded_total`) rather than sent. The folder and files are readable by qedact's user only; the requests in it are already redacted. When the folder can't be written, the client gets 503. Give it a volume that outlives the container.
  - `off`: each request goes upstream before qedact answers, and the upstream's answer is passed back, so the SDK holds the data until the backend has it. That is slower and ties the SDK to the upstream's latency.
- **The cost of disk:** detection dominates. On 4 cores, a disk queue served 13.8 requests a second against 13.7 in memory, with 6 ms more at the median, from the two fsyncs per request.
- **Crash-tested:** with the upstream down, 136 requests acknowledged then SIGKILL: all 136 were delivered after the restart. With the upstream slow and 400 requests in flight or queued at the SIGKILL: all 400 delivered, 10 of them twice (one per consumer that was mid-send).

The hostile-protobuf checks the canonical rewrite stands up to are described in [the demo](../demo.md#the-hostile-tricks).
