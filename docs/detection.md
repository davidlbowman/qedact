# Detection

**A name model** finds names, places, organizations, dates, record numbers and phones in free text. It's a six-layer multilingual BERT that `tools/train` makes from a public one, so it reads names in any script; see [the telemetry model](detection.md#the-telemetry-model). The policy can list other models, and more than one.

`detect/ner` runs it. It has the WordPiece tokenizer, the encoder on AVX2, Hugging Face's aggregation, and the spaCy token boundaries Presidio uses.
- On 394 test texts its tokens match transformers exactly. At full precision (`f32`), its scores are within 1e-5.
- By default its dense layers use 16-bit integers, which is faster. Entities still match transformers on 98.7% of the texts, and the evaluation's leak rate is unchanged.
- A log line takes about 3 ms of model time in a batch of 32.

**The models read each kind of line once.** Telemetry repeats a few hundred log lines and span names with different ids in them. So qedact swaps each text's digit runs, hex ids and UUIDs for a mark, which gives its *template*. A template the models have read reuses that reading, with its hits moved to where the text's own ids fall. The pattern recognizers still read every text in full.
- On realistic synthetic traffic, about 1 lettered text in 50 reaches the models.
- Concurrent requests share one model batch.
- Throughput end to end rose 28–43×: from about 270 to 7,600–12,700 texts a second on 32 cores. Median latency fell from 1.3 s to 47 ms.
- `tools/loadtest` measures this, against the engine or a running qedact.

**Presidio's recognizers** are ported to `detect/patterns`:
- emails, checked against the Public Suffix List;
- phone numbers, by a port of libphonenumber's matcher;
- SSNs and ITINs, credit cards (Luhn), IBANs (mod 97), IP and MAC addresses, URLs, UUIDs, dates and crypto addresses;
- US passport, driver's license and bank numbers;
- the US healthcare recognizers that Presidio ships turned off:
  - Medicare beneficiary IDs and health plan member IDs;
  - claim, prescription, prior authorization and referral numbers;
  - medical licenses (DEA checksum);
- qedact's own:
  - **MRNs.** These have no standard shape. qedact takes plain, lettered and hyphenated numbers (`84730219`, `PT6759877`, `A61-76039`) near a word like `patient` or `record`, and any such number in parentheses right after a name. If yours differ, [set your own format](custom-data-types.md) in the policy.
  - **Insurance member IDs with no label**: one to four capitals and eight digits or more (`ABCW12345678`), listed after a person or a place and a comma, or near a word like `coverage`, `eligibility` or `payer`.
  - **ZIP codes**, after a state's code or name, or near words like "zip".
  - **Street addresses** whole: the house number, the street, and an apartment, suite or unit.
  - **Usernames** in home folders (`/home/…`, `/Users/…`, `C:\Users\…`), LDAP `uid=` and `cn=`, and @mentions. Shared accounts like `root`, `postgres` and `ubuntu` are left alone.
  - **ISO date-times** whole, such as `2024-02-18T12:00:00`, which Presidio's date pattern cuts short.

**What only machines write isn't a person.** The name models read `ap-southeast-2` as a place and `java.lang` as a person. A guess of theirs is dropped when the text around it has a shape no person's name or address has:
- a cloud region, an IANA time zone, a UUID, a workload's generated name, or a package path that ends in a class;
- less than half of a longer word, or only punctuation;
- a term from a short list: a condition or test named after someone, as in `Crohn's disease` or `Holter monitor` (`Crohn` alone still counts), a word of clinical shorthand such as `afib`, or a program such as `nginx`;
- a label rather than a value: a word such as `SSN` or `MBI` that names a type, or one of the policy's keyed-value keys. A capitalized one, like the city of Mobile, still counts.

Under the policy's [`[keys] machine_names`](configuration.md), such as `db.system.name`, `http.route` and `code.function.name`, a guess inside one word of the value is dropped too, so `check_eligibility` stays whole there and in the source location of findings. These still count in such a value: everything a pattern finds, a name written with a space, a capitalized word alone, `Ada_Okafor`, a user's home folder, and a word with a long number. A lowercase name joined into an identifier, as in `export_ada_okafor`, can't be told from code and is left. No rule here touches what patterns find.

**Your own types.** The policy can define more types, and change or turn off any of these; see [adding your own data types](custom-data-types.md). Built-in and defined types are the same thing in the code: a name, patterns or words, context words and a check.

**Values under sensitive keys in text.** A log line often says what it holds: `mrn=G47-41535`, `"memberId":"MBR113"`, `rx: RX-0420`, `MRN 9124-7449`, `WHERE last_name = 'Tran'`, or an `INSERT`'s columns and values. `[detect.keyed_values]` in the policy names the entity for each key, and the value after it is redacted whatever its shape.
- A key matches in any spelling (`patientId`, `patient_id` and `patient.id` are one key) and with any prefix (`patient_mrn` is an `mrn`). In a dotted key, the last part counts alone too, so `patient.first` is a `first`.
- Placeholders (`null`, `none`, `***`, `<REDACTED>`) and shared accounts are left alone. A key of three letters or fewer, like `rx` or `ref`, needs a digit in its value. A label followed only by a space, as in `MRN 9124-7449`, needs a value of five characters or more with a digit in it.

**Event timestamps aren't PHI.** A full machine timestamp, whether ISO 8601, an HTTP date, a web-server log stamp, a syslog stamp or epoch seconds or milliseconds since 2017, is the time something happened. qedact drops any hit inside one, and inside the timestamp, level and syslog source that open a log line. It doesn't drop them when a word like admit, birth, DOB, death, discharge, visit, appointment, surgery, scheduled or service comes earlier on the same line: then the timestamp dates the person's care, and it stays redacted. A date without a time is never treated as an event time, and neither is a date-time at exactly midnight, such as `1940-11-02T00:00:00Z`: that is a date serialized as a date-time.

**A phone number needs seven digits.** The models' "phone numbers" with fewer, such as ports, process ids and amounts, are dropped.

**What a template's slots hold.** Telemetry repeats a few thousand log lines with different values, so qedact learns them as it goes. Lines of one service and field with the same number of tokens, half of their words the same, are one template. The words that never change are its static part, and the runs between them are its slots: `audit: ‹user› viewed record ‹id› at ‹time›`. For each slot it keeps how often each entity was detected there and whether the values held digits, never the values themselves.
- **A slot the detectors mostly find is redacted where they miss.** Once a slot has been seen eight times and one entity was detected in at least half of them, a value the detectors missed there is redacted as that entity, if its shape (with or without digits) is one the entity had. This catches the names a model finds in nine lines of ten, and names in scripts the models half read.
- **An identifier slot after a sensitive word is redacted.** A slot whose values hold digits and never repeat, right after a word the policy's `keyed_values` name as a key (`fetch /api/patients/‹id›/documents`), is redacted as that key's entity.
- It holds at most `max_templates` templates and forgets the least recently seen half when full; evidence halves every `half_life` sightings, so a slot whose values change kind stops being inferred.
- The cost is about one hash per word. A cached answer is dropped only when its own template learns something new.

**Strict mode** (`[detect] mode = "strict"`) is for teams that need every value caught and can afford to lose words. It redacts every token that nothing shows safe, as `UNVERIFIED_VALUE` from the detector `StrictMode`, on top of what the detectors find:
- a token in a template's static part, once the template has been seen `min_observations` times;
- a slot whose values come from a small closed set seen many times, such as a status;
- a safe shape: punctuation, an integer of up to four digits, a decimal, a measurement (`31ms`, `4.5MB`, `16Fr`), a protocol word (`GET`, `INFO`, `true`), a lowercase English stop word, an upper-case SQL keyword, and, unless turned off, UUIDs and hex hashes of 16 or more characters;
- an event timestamp, and a key in `key=value` text;
- a value under an allowed key (`[detect.strict] allow_keys`; by default OTel's infrastructure attributes such as `k8s.*`, `host.name`, `http.request.method`, `http.response.status_code` and `db.system`, plus durations, sizes, counts, levels and trace ids).

Free text in a slot, a word in a template not seen often enough yet, and anything over 256 bytes that has no template are redacted. Findings name `StrictMode`, so the dashboard shows why.

Context words raise scores, as Presidio's enhancer does. The port was compared with Presidio on 26,000 synthetic lines:
- All 85,313 hits match Presidio's spans and entities.
- Four scores differ, all for one word.
- The port runs about 180 times faster.

**The regex engine**, `detect/regex`, is linear-time. A lazy DFA finds where a match can start, and a Pike VM finds its bounds. A pattern like `(a+)+$` can't stall it.

## The telemetry model

**One small model replaced two large ones.** qedact used to run every text through two 12-layer models: Stanford's clinical de-identification model, and [`Davlan/bert-base-multilingual-cased-ner-hrl`](https://huggingface.co/Davlan/bert-base-multilingual-cased-ner-hrl) fine-tuned on telemetry. The default is now one model with half the layers, which does about a quarter of the work.

It starts as layers 0, 2, 4, 6, 8 and 10 of the Davlan model, multilingual BERT trained for NER on news in ten languages. Its vocabulary has 119,547 pieces and covers 104 languages, where an English vocabulary turns most names in other scripts into unknown tokens. It says `PER`, `LOC`, `ORG`, `DATE` (birth and care dates; event timestamps are nothing), `ID` and `PHONE`.

**Training is Rattle too.** `tools/train` has:
- the backward pass of every layer: embeddings, LayerNorm, attention, GELU, the dense layers, and the classifier with cross-entropy;
- AdamW with linear warmup and decay, gradient clipping and f32 master weights;
- steps split into eight shards, so that the weights come out bit for bit the same at any number of threads;
- checkpoints that a run resumes from, and safetensors that `detect/ner` loads and runs in int16 like any other model.

Its tests check every tensor's gradient against finite differences, and that its forward pass gives what `detect/ner` infers.

**The training text is synthetic and disjoint from the evaluation.** `tools/trainset` writes two kinds:
- 90,000 texts it labels itself: log lines, clinical notes, chat questions, tool results and joined records, from its own templates, names and places. A third have nothing to find: code identifiers, stack frames, enum states, SQL, drug names, fonts and brands. Names come in fourteen non-Latin scripts and as Latin names with accents, lowercase and upper-case forms, lone surnames and given names, initials, family-name-first order, and usernames.
- 15,000 texts made of random words from Stanford's vocabulary, to teach what isn't a name. `label_with_teachers` labels them: nothing where Stanford's model finds nothing, an entity where the Davlan model agrees on it, and "ignore" where they differ.

Its tests check that:
- no name or place word it labels is in `tools/eval`'s name lists or the demo's;
- no fragment of three words or more from `tools/eval`'s templates appears in its templates;
- none of its decoy names appears in text the evaluation generates, and the vocabulary texts use no word the evaluation uses.

**Method.** Two runs from the same start, one on the first kind of text and one on both, each stopped at step 450 of a one-epoch schedule, at about 4,096 tokens a step. The shipped weights are the mean of the two runs' weights, which did better on dev than either run alone.
- AdamW: peak learning rate 5e-5, 10% warmup, then linear decay; weight decay 0.01 on weights but not biases or norms; gradients clipped to norm 1.0; seed 1.
- In the policy, `find_above = 0.03` reports a word once any one label reaches 3%, because a missed name costs more than a false alarm, and `low_scores` holds `ID` below the rules, so that a claim number is called one and not just an id. Both were chosen on dev.

To reproduce it:

```sh
./scripts/train-model.sh    # fetches the public models if needed; TRAIN_THREADS (4)
```

The script prints whether the model it made is bit for bit the one measured here. It resumes from its last checkpoint if stopped.

**The second stage.** The model above was weak on text in one case and in other languages, and took ordinary words there for names. The shipped model goes on from it, on 90,000 new texts from `make_trainset --stage styles`:
- one text in eleven wholly in lowercase, and as many wholly in capitals;
- everyday sentences in 14 languages other than English, about half with nothing to find;
- short chat answers such as "thanks" and "go on", and names said alone;
- the vocabulary texts again, with new words.

It is again the mean of two runs, on two seeds of the text, each stopped at step 450, with a peak learning rate of 4e-5. `train-model.sh` does both stages. The first stage's text is unchanged, byte for byte.

| Set | Leak, first stage | Leak, shipped | False alarms per 1,000, first stage | Shipped |
|---|---:|---:|---:|---:|
| held-out telemetry | 0.6% | 0.7% | 199 | **160** |
| held-out prompts | 0.2% | 0.3% | 60 | **29** |
| held-out attributes | 0.6% | 0.4% | **43** | 61 |
| held-out tool definitions | 3.2% | 3.4% | 127 | **97** |
| test telemetry | 0.6% | 0.6% | 186 | **156** |
| test prompts | 0.2% | 0.3% | 68 | **27** |
| test attributes | 0.5% | 0.5% | **48** | 55 |
| test tool definitions | 2.1% | 2.1% | 119 | **93** |

- **The cost** is a few more leaks: 65 of 9,941 held-out values against 57.
- **Scored twice.** A first version, without the chat answers, was scored on test and held-out before this one. It was retrained because it took most short answers for names, which showed on neither set.
- [Evaluation](evaluation.md) has the scores for disguised text, other languages and short answers.

**Results of the first stage.** The two-model setup against the default as it was then. "Held-out" is a set with names used nowhere else, which the training text leaves out. No setting was chosen on it.

| Set | Values | Leak, two models | Leak, default | False alarms per 1,000, two models | Default |
|---|---:|---:|---:|---:|---:|
| held-out telemetry | 4,689 | 1.5% | **0.6%** | 210 | 199 |
| held-out prompts | 4,235 | 0.7% | **0.7%** | 105 | 59 |
| held-out attributes | 544 | 0.6% | **0.6%** | 77 | 43 |
| held-out tool definitions | 473 | 3.6% | **3.2%** | 195 | 127 |
| test telemetry | 2,341 | 0.9% | **0.6%** | 205 | 186 |
| test prompts | 2,465 | 1.0% | **0.8%** | 106 | 67 |
| test attributes | 421 | 0.7% | **0.5%** | 74 | 48 |
| test tool definitions | 374 | 2.9% | **2.1%** | 162 | 119 |

- **Names:** on the four held-out sets the two models leaked 22 of 4,508 and the default leaks 10. On the four test sets each leaks 7 of 2,564: the default misses two more in telemetry and two fewer in prompts. Neither leaks a name in a non-Latin script.
- **Worse than before:** dates in telemetry leak a little more (4 of 573 against 2 on held-out).
- **Known terms.** The default alone took conditions such as `Bell`'s palsy for people, and gave clinical notes three times the false alarms of the two models. A rule for known terms, above, removes those: 42 per 1,000 on held-out notes, against 60. It was written after the first scoring of held-out, from what dev showed, and held-out was then scored again. Its lists are ours, so notes with rarer terms gain less.
- **Speed:** 224 texts/s on four cores against 55, and about a quarter of the added time on a new prompt.
- An earlier version of this model was scored on test twice, and missed 1.6% of telemetry names there. It was retrained on more names that are also English words, short surnames, names with apostrophes and names standing alone, chosen from what dev missed.
