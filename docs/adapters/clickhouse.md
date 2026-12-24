# The ClickHouse adapter

`adapters/clickhouse` is a proxy for ClickHouse's HTTP interface that takes INSERTs, redacts each row, and forwards it. `qedact scan-clickhouse` counts what is already stored. The proxy is off unless `QEDACT_CLICKHOUSE_LISTEN` is set.

```sh
QEDACT_CLICKHOUSE_LISTEN=0.0.0.0:8124 QEDACT_CLICKHOUSE_UPSTREAM=http://clickhouse:8123 qedact

curl 'localhost:8124/?query=INSERT+INTO+visits+FORMAT+JSONEachRow' -H 'X-ClickHouse-User: writer' -H "X-ClickHouse-Key: $KEY" \
  -d '{"id": 1, "note": "Marisol Okafor called from 206-555-0143"}'
```

The row is stored with the note `<PERSON> called from <PHONE_NUMBER>`.

**Before you turn it on, run `qedact setup-clickhouse`.** A plain date is PHI to the shipped policy, a label can't go in a `Date` column, and by default such an INSERT is refused until someone says the column may keep its dates. The command lists your date columns and suggests a setting to review. See [setting up date columns](#setting-up-date-columns).

## What it takes

`POST /` with one statement of this form, in the `query` parameter, in the body, or split between them:

```sql
INSERT INTO [TABLE] [database.]table [(column, ...)] [SETTINGS name = value, ...] FORMAT JSONEachRow
```

- **Formats** `JSONEachRow`, `JSONLines`, `JSONL` and `NDJSON`, spelled just so: many versions of ClickHouse are strict about case.
- **Rows** separated by whitespace or commas, or all in one array.
- **A body** plain, or gzipped with `Content-Encoding: gzip`.
- **Credentials** as ClickHouse takes them: `X-ClickHouse-User` and `X-ClickHouse-Key`, basic auth, or `user` and `password` in the URL. They're passed on, and never appear in a log line, finding, metric or error.
- **`X-App`** names the caller in the reports, or it's `unnamed-app`.

`GET /ping` is passed on. `/healthz` and `/readyz` answer for qedact. ClickHouse's status, `X-ClickHouse-*` headers and body come back as they were, errors included.

**Everything else is refused**, with a 400 that says what is supported, and nothing is forwarded:

- `SELECT` and any other statement. A client library that runs `SELECT version()` when it connects needs that turned off, or its own connection for reading.
- `INSERT ... VALUES`, `SELECT`, `FROM INFILE`, `RETURNING`, `PARTITION BY`, into `FUNCTION`, or without a `FORMAT`.
- Any other format: `Native`, `RowBinary`, `Parquet`, `CSV`, `JSONCompactEachRow`, `JSON`.
- Any other compression: zstd, lz4, br, and ClickHouse's own `decompress=1`.
- Query parameters, `{name:Type}` and `param_name`.
- Anything after the rows but one `;`, such as a second statement.
- **Settings it doesn't know.** Some change how rows are read (`input_format`, `format`, `format_schema`, `input_format_allow_errors_num`), so it forwards only these, whose values must be numbers or plain words: `async_insert`, `async_insert_busy_timeout_max_ms`, `async_insert_busy_timeout_min_ms`, `async_insert_busy_timeout_ms`, `async_insert_deduplicate`, `async_insert_max_data_size`, `async_insert_max_query_number`, `async_insert_use_adaptive_busy_timeout`, `buffer_size`, `client_protocol_version`, `date_time_input_format`, `deduplicate_blocks_in_dependent_materialized_views`, `default_format`, `distributed_foreground_insert`, `enable_http_compression`, `http_headers_progress_interval_ms`, `input_format_defaults_for_omitted_fields`, `input_format_import_nested_json`, `input_format_json_ignore_unnecessary_fields`, `input_format_json_read_arrays_as_strings`, `input_format_json_read_bools_as_numbers`, `input_format_json_read_bools_as_strings`, `input_format_json_read_numbers_as_strings`, `input_format_json_read_objects_as_strings`, `input_format_null_as_default`, `input_format_parallel_parsing`, `input_format_skip_unknown_fields`, `insert_deduplicate`, `insert_distributed_sync`, `insert_null_as_default`, `insert_quorum`, `insert_quorum_parallel`, `insert_quorum_timeout`, `log_queries`, `max_execution_time`, `max_insert_block_size`, `max_insert_threads`, `max_memory_usage`, `max_partitions_per_insert_block`, `min_insert_block_size_bytes`, `min_insert_block_size_rows`, `optimize_on_insert`, `parallel_view_processing`, `priority`, `send_progress_in_http_headers`, `session_timeout`, `wait_end_of_query`, `wait_for_async_insert`, `wait_for_async_insert_timeout`. It also forwards these names, ids and tokens: `database`, `role`, `quota_key`, `query_id`, `session_id`, `insert_deduplication_token`.

qedact doesn't forward the statement it was sent. It reads it, and writes a new one from the table, columns and settings it read, without comments. So if it misread one, ClickHouse sees what qedact saw.

## What happens to a row

As in [the JSON scan API](json.md#what-happens-to-a-document): strings are scanned with their names, at any depth, and `[keys] redact` applies to column names. Numbers are replaced only under sensitive names. The labels are always `<PERSON>` and so on, never stand-ins.

- **Names inside a column** (`Map` keys, `JSON` paths) that hold an email, an SSN or the like are redacted.
- **A column, table or database name, a query or session id, or a deduplication token** that holds one is refused, since changing it would change what it refers to.

### Columns that hold no text

`<DATE_TIME>` can't be stored in a `Date`, `UInt64`, `UUID`, `Enum` or `FixedString` column. If something is found, qedact asks ClickHouse for the table's column types, with the caller's credentials (`DESCRIBE TABLE`, which a user who may only insert can run). `Nullable`, `LowCardinality`, `Array`, `Map`, `Tuple`, `Nested`, `Variant` and `JSON` are looked into. Then, for a value found where there can be no label:

| `QEDACT_CLICKHOUSE_TYPED_COLUMNS` | |
|---|---|
| `refuse`, the default | The whole INSERT is refused. The error names the row, column, type and entity. |
| `null` | The value is sent as `null`, and the finding is reported as `redacted`. In a column that isn't `Nullable`, ClickHouse stores the default instead, such as `1970-01-01` or `0`. |

`QEDACT_CLICKHOUSE_KEEP_COLUMNS=visits.seen_at,created_on` names columns of such types to forward as they are. A name is `column`, `table.column` or `database.table.column`. What is found there is still reported, as `flagged`. It has no effect where a label would fit: text is always redacted.

With `async_insert=1` and `wait_for_async_insert=0`, ClickHouse answers before it has read the rows, so an error of its own is never seen. qedact's refusals always are.

### Setting up date columns

```sh
QEDACT_CLICKHOUSE_USER=auditor QEDACT_CLICKHOUSE_PASSWORD=... \
  qedact setup-clickhouse --url http://clickhouse:8123 --database clinic
```

```
clinic.visits
    created_at                       DateTime                     looks like a system's timestamp: suggested below
    visit_date                       Date                         looks like it's about a person: not suggested
    seen_at                          Nullable(DateTime)           can't tell from its name: not suggested

QEDACT_CLICKHOUSE_KEEP_COLUMNS=clinic.visits.created_at
```

It goes by names alone, and reads no row. `created_at`, `updated_at`, `inserted_at` and the like are suggested. A name that the policy's keys say is sensitive, such as `visit_date` or `dob`, never is, and neither is one it can't place. **Review what it suggests**: a `created_at` that is filled in during a visit is the date of that visit.

HIPAA's Safe Harbor method removes every part of a date about a person but the year. So for the other columns, either add the column because you may store it, or set `QEDACT_CLICKHOUSE_TYPED_COLUMNS=null` to store null, or `1970-01-01` where a column isn't `Nullable`. A date inside a `Map` or `Tuple` isn't listed.

### Deduplication

ClickHouse drops a batch that is the same as a recent one, so that a retry doesn't insert twice. Two different batches can be the same once redacted, and one would be lost. So when qedact changes a batch, and the client set no `insert_deduplication_token`, it adds one: an HMAC of the rows as they were sent. A retry still gets the same token. The key is random at each start; set `QEDACT_CLICKHOUSE_KEY` if several replicas serve one ClickHouse, or if retries must be recognized after a restart. The token says nothing of the rows without the key.

## Failures

| Status | When |
|---|---|
| 400 | refused, as above; nothing was inserted |
| 413 | over `QEDACT_CLICKHOUSE_MAX_BODY_MIB`; nothing was inserted |
| 415 | another compression; nothing was inserted |
| 502 | ClickHouse can't be reached or stopped answering. The error says whether nothing was inserted, or it may have been. |
| 503 | qedact is shutting down; nothing was inserted |

There is no queue, and qedact never sends an INSERT twice: the client decides whether to retry.

In flag mode rows are forwarded as they came, and findings are reported as `flagged`. What can't be read is refused all the same.

## What is already stored

```sh
QEDACT_CLICKHOUSE_USER=auditor QEDACT_CLICKHOUSE_PASSWORD=... \
  qedact scan-clickhouse --url http://clickhouse:8123 --models /models --rows 1000
```

```
clinic.visits: 1000 rows read
    note                             PERSON                           212 in 187 rows
    note                             PHONE_NUMBER                     41 in 41 rows
```

It reads the first `--rows` rows of each table, sends `readonly=1` with every query, and prints counts by database, table, column and entity, never a value. `--database` and `--table` narrow it. The user needs `SELECT` on the tables only.

- **It's a sample.** Nothing found in the first rows doesn't mean there is nothing in the rest.
- Labels left by an earlier redaction aren't counted.
- Only tables that store rows are read: the `MergeTree` family, `Log`, `TinyLog`, `StripeLog` and `Memory`. A view, or an engine that reads another system, such as `Kafka`, `URL` or `Distributed`, is listed as not read. ClickHouse's own databases are left out, though `system.query_log` can hold the text of old INSERTs.
- `ALIAS`, `EPHEMERAL` and `AggregateFunction` columns are left out.

## Settings

`QEDACT_CLICKHOUSE_LISTEN` and `QEDACT_CLICKHOUSE_UPSTREAM` turn it on, and no other input has to be; [configuration](../configuration.md#clickhouse) lists the rest.

Metrics: `qedact_clickhouse_requests_total{outcome, app}`, with the outcomes `forwarded`, `refused`, `too_large`, `invalid`, `draining`, `clickhouse_4xx`, `clickhouse_5xx` and `upstream_broken`; `qedact_clickhouse_rows_total{app}`; and `qedact_clickhouse_overhead_seconds`.

## The leak check

`make leakcheck-clickhouse` starts a throwaway ClickHouse in Docker and qedact in front of it, inserts synthetic patients in every shape above, and searches the stored rows and the query log for them. `make leakcheck-clickhouse-flag` does the same in flag mode, which must fail.
