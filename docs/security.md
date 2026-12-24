# Security and limits

## What it doesn't do

- **It misses PHI.** On the evaluation's held-out set, 0.9% of labeled values aren't wholly redacted; see [how much it catches](evaluation.md#how-much-it-catches). On [test sets other people made](comparison.md#on-test-sets-other-people-made) it was 4.0% to 22.2% before any tuning on them. Name models miss some names, especially lone surnames, lowercase fragments and names inside file names. Patterns miss identifiers with unexpected shapes when no key names them. Measure it on your own data: label samples of your telemetry the way `tools/eval` does.
- **It can redact things that aren't PHI.** Examples are a product named after a person, a number that looks like an MRN, or a random id that looks like a password. Flag mode exists to find these before enforcing. Strict mode redacts far more: most free text. It also lets short integers through as safe, so a four-digit PO box or house number can leak.
- **Someone determined can get a value through.** Common disguises are undone before scanning; see [disguised values](evaluation.md#disguised-values). Encryption, compression, text encoded more than once or twice, spelled-out numbers, invented ciphers and images aren't. A number cut across consecutive messages is joined and found; one cut across JSON fields with names that say nothing, or described in words ("it ends with 8814"), can get through. The aim is data sent by accident.
- **What it learns from templates can be fooled by repetition.** A value that never changes within a template, such as one patient's name in a heartbeat logged every minute, becomes part of the template's static part. The detectors still read it, but strict mode no longer redacts it as unverified, and slot evidence can't see it.
- **Its default queue is in memory.** What it holds when qedact crashes or is killed is lost. The [disk queue](operations.md#killing-it-with-a-disk-queue) keeps it; see [when the upstream is down](adapters/otlp.md#when-the-upstream-is-down).
- **It doesn't look for everything.** Names of hospitals, clinics and companies are left alone. Passwords and keys are looked for, but [some still get through](comparison.md#passwords-and-keys): 1.1% in configs and logs, and 11.0% of a hard set with door codes, passphrases and passwords in chat.
- **It doesn't scan everything.**
  - Numbers aren't scanned. An MRN logged as an integer is caught only by key rules.
  - Bytes that aren't UTF-8 text aren't scanned.
  - The JSON API and the ClickHouse adapter leave out what [their](adapters/json.md#what-happens-to-a-document) [pages](adapters/clickhouse.md#what-happens-to-a-row) say: most numbers, and a person's name used as a member's name.
  - In attribute keys, and in the fields that hold names rather than text, only unambiguous kinds such as emails, SSNs and MRNs are redacted. Those fields are severity text, trace state, metric units, scope names and versions, schema URLs, and entity types and keys.
  - Trace and span ids are copied as they are.
- **Its protocols have limits.**
  - gRPC: unary Export calls only, with gzip as the only encoding; zstd and snappy are refused.
  - TLS: version 1.3 only, without session resumption or revocation checks (OCSP, CRLs). Certificates with name constraints are refused. The listener can't ask for client certificates.
  - The TLS code is new and hasn't had a third-party audit. It has had one review, with fuzzing and timing tests; see [below](#tls-security-review). Rattle has no AES-NI, so ChaCha20-Poly1305 is preferred. For an internet-facing endpoint, put an audited TLS proxy in front.
- **Its ports differ from Presidio in small ways**, each noted in its crate:
  - Texts over 510 tokens are read in overlapping windows, where transformers truncates or chunks.
  - Case folding in the regex engine is ASCII-only.
  - Context lemmas are approximated without spaCy's tagger.
- **No images or files.** CSAM detection, if it's needed later, is a different problem:
  - Detection works by hash-matching against known material, for example PhotoDNA or Thorn's Safer, under agreements with organizations such as NCMEC.
  - It comes with legal reporting duties.
  - It applies to uploads and attachments, not telemetry.

  qedact's detector is the place a plug-in would go, but that would need its own design and legal review.

## TLS security review

`libs/tls` and `libs/crypto` were reviewed on 2026-12-21 by an AI agent, not a security firm. This narrows the "unaudited" caveat but doesn't remove it.

**What was checked:**
- The handshake against RFC 8446: message order, HelloRetryRequest, downgrade sentinels, the transcript, CertificateVerify and Finished, key changes at record boundaries, KeyUpdate, padding and content types, record sizes, alerts and truncation.
- Path validation against RFC 5280 (CA flags, path lengths, key usage, extended key usage, validity, critical extensions, name constraints) and name matching against RFC 6125 and 9525 (wildcards, IP addresses).
- Signatures and key exchange against RFC 8017, 7748 and 8032: PSS parameters, ECDSA ranges and point checks, canonical Ed25519 encodings and s < L, the all-zero X25519 secret.
- The random generator: seeding, reseeding and forking.

**What was found and fixed**, each with a regression test:

| Severity | Finding | Fix |
|---|---|---|
| High | A HelloRetryRequest cookie too large to echo back tripped an assertion and aborted the client. Anyone on the path could send it, before the server is authenticated. | Cookies over 16 KiB are refused with illegal_parameter. |
| High | An RSA-PSS salt length near 2^64 in a certificate's signature parameters overflowed and aborted the client. Any server could send one. | Checked arithmetic in PSS verification, and salts over 1024 bytes are refused. |
| Medium | A chain of certificates that issue each other made path building exponential, so a server could stall a client. | At most 100 signature checks per chain. |
| Low | EncryptedExtensions could carry extensions the client never offered. | Refused with unsupported_extension. |
| Low | A malformed HelloRetryRequest cookie was sent back empty instead of being refused. | decode_error. |
| Low | A server accepted change_cipher_spec before any ClientHello. | unexpected_message. |
| Low | PSS and RSA key parameters were read loosely, allowing trailing data. | Read strictly. |
| Low | After a fork, a child process would repeat its parent's random numbers. Nothing in qedact forks. | The generator reseeds when the process id changes. |
| Low | Over-long host names and ALPN protocols from configuration aborted the process. | Configuration errors. |
| Hardening | Keys stayed in freed memory. | Traffic secrets, the key schedule, key shares, AEAD keys and signing keys are zeroed on drop. This is best effort: the compiler may keep copies, and intermediate values aren't covered. |

**How it was tested:**
- **Fuzzing.** A seeded mutation fuzzer in `libs/tls`'s tests mutates ClientHellos, ServerHellos, the encrypted server flight (both before and after it's signed), post-handshake records, X.509 chains and PEM keys. Three campaigns, about 17 minutes and 57 million cases in all, found no panic, hang or slow case; the slowest case took 78 ms. Each unit-test run repeats 480 cases. To run longer, set `QEDACT_FUZZ_SECONDS_PER_TARGET` and `QEDACT_FUZZ_SEED`; `QEDACT_FUZZ_CASES` sets the cases of a unit-test run, and `QEDACT_FUZZ_TRACE` prints each case.
- **Timing.** `bazel run //libs/crypto/timing` is a dudect-style test. It compares a fixed secret against random ones for each secret-dependent primitive. At 10× scale on a loaded 32-core machine, every primitive stayed under |t| = 4.5, the level below which no leak is detected:
  - AES-GCM, ChaCha20-Poly1305 and tag comparison;
  - HMAC;
  - X25519;
  - P-256 scalar multiplication, ECDH and ECDSA signing;
  - Ed25519 signing.

  This is statistical evidence on one machine and one build, not proof. The comparison of short byte strings is near the timer's resolution.
- **Interoperability with OpenSSL 3.5.5:**
  - every suite and group, in both directions;
  - HelloRetryRequest both ways;
  - KeyUpdate;
  - record padding and 512-byte fragments;
  - without middlebox compatibility;
  - optional and required client certificates.
- **Malformed input:** malformed first flights each get the right alert.
- **Real sites:** fetches from Google, Cloudflare and example.com over all three suites.
- **Not run:** tlsfuzzer.

**What remains:**
- **No third-party audit.**
- **No AES-NI.** AES is bitsliced, so it is constant time but slow, and ChaCha20-Poly1305 is preferred.
- **Constant time is only evidenced, not proved:**
  - the timing tests;
  - branch-free code;
  - nothing that checks the compiled code.
- **The listener can't ask for client certificates.**
- **No revocation checks:** no OCSP or CRLs.
- **No name constraints:** certificates with them are refused.
- **No session resumption.**
- **Plaintext alerts during the handshake.** A plaintext alert after keys are in use is accepted, and can only end the handshake.
