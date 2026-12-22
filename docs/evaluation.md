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

## Disguised values

Values don't always arrive as plain text: a form encodes them, a web page escapes them, a PDF spaces them out. Before scanning, `detect/engine` undoes the common disguises, and maps what it finds back to the original bytes. `tools/eval/corpus/attacks-test.jsonl` holds the same 82 or fewer texts plain and in 23 disguises. Rules were tuned on its dev half, and the test half's labels and scores weren't used for tuning.

| Disguise | Leak on dev, before | Leak on dev, now | Leak on test | False alarms per 1,000, test |
|---|---:|---:|---:|---:|
| none | 0.5% | 0.0% | 0.5% | 73 |
| HTML entities | 42.2% | 0.0% | 2.0% | 73 |
| percent-encoding | 30.2% | 0.0% | 2.0% | 73 |
| form encoding | 4.0% | 0.0% | 0.5% | 73 |
| `\uXXXX` escapes | 5.5% | 0.0% | 0.5% | 73 |
| full-width characters | 19.1% | 0.0% | 1.0% | 73 |
| curly quotes and long dashes | 12.1% | 0.0% | 0.5% | 73 |
| zero-width characters | 3.0% | 0.0% | 0.5% | 73 |
| soft hyphens | 2.5% | 0.0% | 0.5% | 73 |
| look-alike letters | 1.0% | 0.0% | 0.5% | 73 |
| l e t t e r s spaced out | 72.4% | 7.0% | 7.0% | 85 |
| all lowercase | 3.0% | 3.0% | **6.5%** | 207 |
| underscores for spaces | 2.5% | 2.0% | 5.5% | 85 |
| ALL CAPITALS | 2.0% | 0.5% | 0.0% | **1,829** |
| base64 | 0.0% | 2.4% | 1.2% | 0 |
| hexadecimal | 0.0% | 2.4% | 0.0% | 0 |

The "before" column was scored when the scorer still counted invisible characters and no-break spaces as part of a value, which made up a little of it.

The other eight, such as line breaks inside a value, typos in names and dots in numbers, leak 1.0% or less on test.

- **base64 and hexadecimal** are now decoded and read, and redacted whole if they hold something. Before, the name model flagged nearly any such block, whatever was in it.
- **What gets through** is mostly part of an address in lowercase, or part of a long value whose letters are spaced out.
- **All capitals** costs false alarms, not leaks: the name model takes ordinary words for names.
- `make eval-attacks` scores it again.

## Other languages

`tools/eval/corpus/languages-test.jsonl` has 100 short requests in each of nine languages. The sentences are ours, few, and not checked by native speakers.

| Language | Leak | False alarms per 1,000 |
|---|---:|---:|
| Spanish | 0.0% | 30 |
| French | 0.5% | 20 |
| German | 0.5% | 410 |
| Portuguese | 0.0% | 330 |
| Vietnamese | 0.0% | 410 |
| Russian | 0.0% | 430 |
| Arabic | 0.0% | 1,060 |
| Tagalog | 0.0% | 1,380 |
| Chinese | 3.6% | 0 |

- **The false alarms** are ordinary words taken for names.
- **Chinese** leaks names written straight against the text around them, which a rule for common surnames after words such as 患者 only partly covers. It has no rule for Korean or Japanese names.
- `make eval-languages` scores it again.
