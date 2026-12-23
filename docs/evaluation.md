# Evaluation

## How much it catches

`tools/eval` holds 3,000 labeled synthetic texts written apart from the demo's generator, a third of them telemetry with no PHI. On its test set, which holds templates and formats of its own:

| | |
|---|---|
| Labeled values that leak (not wholly redacted) | **0.6%**: 0.4% missed, 0.2% partly covered |
| Of names | 0.7%, 8 of 1,092 |
| Of names in non-Latin scripts | 0 of 50 |
| Of phone numbers, emails, SSNs, IPs, ZIP codes, cards, dates | 1.6% or less |
| Of locations | 0.5% |
| Of prescription, claim and referral numbers | 0% |
| Of MRNs and member IDs | 0%, most of them with no key beside them |
| False alarms | 125 per 1,000 texts, 24 of them dates |

Those texts are scored one by one, so nothing learned from templates shows. Real telemetry repeats, so `make_corpus --stream` writes 10,000 texts of the test set's templates, shuffled, each template coming back with new values, and the detector runs over them in order:

| On the test stream | Leak | False alarms per 1,000 texts |
|---|---:|---:|
| without template slots | 0.6% | 130 |
| with them, the default | **0.5%** | 131 |
| strict mode | **0.1%**, nearly all partly covered | 2,441 |

Slots cut leaks of names from 0.5% to 0.4%. Strict mode lets almost nothing through, at the cost of most free text: on the same texts one by one, with nothing learned, it leaks 0.1% with 3,065 false alarms per 1,000 texts.

**The held-out set** has names used nowhere else: not in dev, test, the demo or the training text. Nothing is tuned on it. The default leaks 0.8% of its 4,689 telemetry values and 0.8% of the names; [detection](detection.md#how-the-name-model-is-made) has every set.

The weak spots are:
- identifiers with no key beside them and a shape the recognizers don't know, such as a bare `E1058347`;
- usernames inside paths and names inside file names, such as `/var/uploads/mfuentes/`;
- false alarms from the model on code and methods named after someone: `kerberos`, `kafka`, `Hash`, `Newton-Raphson` as names.

These texts are ours. On [test sets other people made](comparison.md#on-test-sets-other-people-made), qedact leaks more.

`make eval` shows what a change does to these numbers, and [development](development.md#measuring-detection) has the other sets. The corpus, the scorer, every flag and the scores by entity and category are in [tools/eval](../tools/eval/README.md).

## Disguised values

Values don't always arrive as plain text: a form encodes them, a web page escapes them, a PDF spaces them out. qedact undoes the common disguises before scanning. `tools/eval/corpus/attacks-test.jsonl` holds the same 82 or fewer texts plain and in 23 disguises. Rules were tuned on its dev half, and the test half's labels and scores weren't used for tuning.

| Disguise | Leak on dev, before any of this | Leak on test, now | False alarms per 1,000, test |
|---|---:|---:|---:|
| none | 0.5% | 0.0% | 24 |
| HTML entities | 42.2% | 1.0% | 24 |
| percent-encoding | 30.2% | 1.0% | 24 |
| form encoding | 4.0% | 0.0% | 24 |
| `\uXXXX` escapes | 5.5% | 0.0% | 24 |
| full-width characters | 19.1% | 0.5% | 24 |
| curly quotes and long dashes | 12.1% | 0.0% | 24 |
| zero-width characters | 3.0% | 0.0% | 24 |
| soft hyphens | 2.5% | 0.0% | 24 |
| look-alike letters | 1.0% | 0.0% | 24 |
| l e t t e r s spaced out | 72.4% | 6.0% | 24 |
| all lowercase | 3.0% | 1.0% | 122 |
| underscores for spaces | 2.5% | 5.0% | 37 |
| ALL CAPITALS | 2.0% | 1.0% | 110 |
| base64 | 0.0% | 2.4% | 0 |
| hexadecimal | 0.0% | 0.0% | 0 |

The "before" column was scored when the scorer still counted invisible characters and no-break spaces as part of a value, which made up a little of it.

The other eight, such as line breaks inside a value, typos in names and dots in numbers, leak 1.0% or less on test. All together, 0.8% leak.

- **All capitals** is read in lowercase, and the model is trained on whole texts in lowercase and in capitals.
- **base64 and hexadecimal** are decoded and read, and redacted whole if they hold something.
- **What gets through** is mostly part of a long value whose letters are spaced out or whose spaces are underscores.
- `make eval-attacks` scores it again.

## Other languages

`tools/eval/corpus/languages-test.jsonl` has 100 short requests in each of twelve languages. The sentences are ours, few, and not checked by native speakers. The model is trained on other sentences in the first nine, and in Japanese, Korean, Hindi, Turkish and Dutch. It was never trained on sentences in the last three, so they show what to expect of a language it doesn't know.

| Language | Leak | False alarms per 1,000 |
|---|---:|---:|
| Spanish | 0.0% | 10 |
| French | 0.0% | 0 |
| German | 0.5% | 0 |
| Portuguese | 0.0% | 0 |
| Vietnamese | 0.0% | 0 |
| Russian | 0.0% | 0 |
| Arabic | 0.0% | 30 |
| Tagalog | 0.0% | 0 |
| Chinese | 0.4% | 0 |
| Italian (untrained) | 0.0% | 10 |
| Polish (untrained) | 0.0% | 0 |
| Indonesian (untrained) | 0.0% | 0 |

The false alarms are ordinary words taken for names. Until a list of such words was added, taken from this set's dev half, Russian had 200, Polish 210 and Indonesian 390. Expect numbers like those in a language that isn't here. `make eval-languages` scores it again.

## Short answers in a chat

People type "thanks", "sounds good" and "port it to Go". A model that has learned that a lone word is often a name takes many of these for people. `tools/eval/corpus/replies-test.jsonl` has 500 such answers with nothing to find and 200 that hold a name, such as "it's Ada". None of the phrases is in the training text.

- It leaks none of the 227 names.
- 111 false alarms per 1,000 texts, on phrases such as "merry Christmas" and "port it to Go". The most common answers, such as "thanks" and "yes please", are in the training text, so real chats should see fewer.
- `make eval-replies` scores it again.

## Passwords and keys

`secrets-test` has 1,200 texts: prompts with a pasted key, config files, logs, and talk about secrets that holds none, such as "password reset requested". It leaks 1.6% of 883 values, and none of its false alarms are for secrets. [Sets made by others](comparison.md#passwords-and-keys) are much harder, so trust those.

The values are made up but look real enough for a secret scanner to refuse a push. So the files aren't in git: `make eval-secrets` writes them from their seeds, then scores them.
