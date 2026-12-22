# Evaluation

## How much it catches

`tools/eval` holds 3,000 labeled synthetic texts written apart from the demo's generator, a third of them telemetry with no PHI. On its held-out test set:

| | |
|---|---|
| Labeled values that leak (not wholly redacted) | **0.9%**: 0.6% missed, 0.3% partly covered (1.1% before member ids with no label, 1.9% before record numbers with letters or hyphens, 5.0% with the English model shipped before, 11.9% before keyed values, addresses and usernames) |
| Of names | 0.5% (6.9% before) |
| Of names in non-Latin scripts | 0 of 67 (65.7% before) |
| Of phone numbers, emails, SSNs, IPs, ZIP codes, cards, dates | under 1.2% |
| Of locations | 2.7% |
| Of prescription, claim and referral numbers | 0% |
| Of MRNs and member ids | 4.8% and 1.7% (19% and 10% before), most of them with no key beside them |
| False alarms | 205 per 1,000 texts (297 before machine names and UUIDs were told apart, 555 before keyed values), 36 of them dates |

Those texts are scored one by one, so nothing learned from templates shows. Real telemetry repeats, so `make_corpus --stream` writes 10,000 texts of the held-out templates, shuffled, each template coming back with new values, and the detector runs over them in order:

| On the held-out stream | Leak | False alarms per 1,000 texts |
|---|---:|---:|
| without template slots | 1.8% | 310 |
| with them, the default | **1.5%** | 314 |
| strict mode | **0.2%**, all partly covered | 2,421 |

Slots cut leaks of MRNs from 13.1% to 10.1%, of names from 0.8% to 0.6%, and of member ids from 9.2% to 7.9%. Strict mode lets almost nothing through, at the cost of most free text: on the same texts one by one, with nothing learned, it leaks 0.3% (the number of a PO box, which is a short integer) with 2,938 false alarms per 1,000 texts.

The weak spots are:
- identifiers with no key beside them and a shape the recognizers don't know, such as a bare `E1058347`;
- usernames inside paths and names inside file names, such as `/var/uploads/mfuentes/`;
- false alarms from the models on code: `java.lang`, `urllib3`, `kube-proxy` as names.

Run `bazel run //tools/eval:eval -- --policy … --compare tools/eval/baseline-test.json` to see what a change does.

The corpus, the scorer and every flag are described in [tools/eval](../tools/eval/README.md).
