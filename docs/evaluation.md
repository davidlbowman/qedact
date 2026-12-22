# Evaluation

## How much it catches

`tools/eval` holds 3,000 labeled synthetic texts written apart from the demo's generator, a third of them telemetry with no PHI. On its held-out test set:

| | |
|---|---|
| Labeled values that leak (not wholly redacted) | **0.6%**: 0.4% missed, 0.2% partly covered (0.9% with the two models shipped before, 5.0% with the English model before them, 11.9% before keyed values, addresses and usernames) |
| Of names | 0.6%, 7 of 1,092 (6.9% with the English model) |
| Of names in non-Latin scripts | 0 of 50 (65.7% with the English model) |
| Of phone numbers, emails, SSNs, IPs, ZIP codes, cards, dates | 1.0% or less |
| Of locations | 0.5% |
| Of prescription, claim and referral numbers | 0% |
| Of MRNs and member ids | 0% and 1.7% (19% and 10% at first), most of them with no key beside them |
| False alarms | 186 per 1,000 texts (555 before keyed values), 25 of them dates |

Those texts are scored one by one, so nothing learned from templates shows. Real telemetry repeats, so `make_corpus --stream` writes 10,000 texts of the held-out templates, shuffled, each template coming back with new values, and the detector runs over them in order:

| On the held-out stream | Leak | False alarms per 1,000 texts |
|---|---:|---:|
| without template slots | 0.6% | 214 |
| with them, the default | **0.4%** | 216 |
| strict mode | **0.1%**, nearly all partly covered | 2,469 |

Slots cut leaks of MRNs from 1.5% to 1.2% and of names from 0.5% to 0.3%. Strict mode lets almost nothing through, at the cost of most free text: on the same texts one by one, with nothing learned, it leaks 0.1% with 3,070 false alarms per 1,000 texts.

**A second held-out set** has names used nowhere else: not in dev, test, the demo or the training text. Nothing is tuned on it. The default leaks 0.6% of its 4,689 telemetry values and 0.4% of the names; [detection](detection.md#the-telemetry-model) has every set.

The weak spots are:
- identifiers with no key beside them and a shape the recognizers don't know, such as a bare `E1058347`;
- usernames inside paths and names inside file names, such as `/var/uploads/mfuentes/`;
- false alarms from the model on code and methods named after someone: `kerberos`, `kafka`, `Hash`, `Newton-Raphson` as names.

Run `bazel run //tools/eval:eval -- --policy … --compare tools/eval/baseline-test.json` to see what a change does.

The corpus, the scorer and every flag are described in [tools/eval](../tools/eval/README.md).
