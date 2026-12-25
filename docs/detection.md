# Detection

qedact combines three ways of finding a value: a language model that reads for names, places and dates; pattern and checksum rules for identifiers; and what it learns from lines that repeat. A value that any of them finds, with a score that counts, is redacted.

Before scanning, `detect/engine` undoes the common disguises, such as URL encoding, base64 and look-alike letters, and maps what it finds back to the original bytes; see [disguised values](evaluation.md#disguised-values).

How much all this catches is in [evaluation](evaluation.md), and what it misses in [security and limits](security.md#what-it-doesnt-do).

## The name model

A name model finds names, places, organizations, dates, record numbers and phone numbers in free text. The shipped one is a six-layer multilingual BERT, so it reads names in any script. [How it is made](#how-the-name-model-is-made) is below. The policy can list other models, and more than one.

`detect/ner` runs it: the WordPiece tokenizer, the encoder on AVX2, Hugging Face's aggregation, and the spaCy token boundaries that Presidio uses.
- On 394 test texts its tokens match transformers exactly. At full precision (`f32`), its scores are within 1e-5.
- By default its dense layers use 16-bit integers, which is faster. Entities still match transformers on 98.7% of the texts, and the leak rate is unchanged.
- **The shipped model is packed.** Its file holds the dense layers already rounded to those integers, and each word's embedding as 8-bit integers with one scale for the word. It is 179 MB where the trained file is 539 MB, loads in about a tenth of a second where that took 4.5, and qedact starts in 212 MB of memory where it took 553 MB, with a peak of 1.1 GB while loading. The dense layers give exactly what they gave before. The 8-bit embeddings change a score here and there: of the fourteen test and held-out sets, twelve leak exactly as before and two leak slightly less, and false alarms move by under 2 per 1,000 texts either way. A packed model runs only with `precision = "int16"`.

**Each kind of line is read once.** Telemetry repeats a few hundred log lines and span names with different ids in them. So qedact swaps each text's digit runs, hex ids and UUIDs for a mark, which gives its *template*. A template the model has read reuses that reading, with its hits moved to where the text's own ids fall. The recognizers still read every text in full.
- On realistic synthetic traffic, about 1 in 50 texts with letters in them reaches the model.
- Concurrent requests share one model batch.
- `tools/loadtest` measures this, against the engine or a running qedact.

## The recognizers

`detect/patterns` ports Presidio's recognizers and adds qedact's own:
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
  - **Counties**, which HIPAA counts as identifiers: `Tippecanoe County`, `County of Williamson`.
  - **Postcodes** of the UK and Canada, and any after a label such as `Postcode:`.
  - **Numbers written in groups**: cards that fail their checksum (`5498 3672 1209 4567`), foreign bank accounts, UK National Insurance and Canadian social insurance numbers, and hyphenated plan numbers near a word like `beneficiary`.
  - **URLs** with a port, an IP address for a host, or `ftp://`. Hosts under `.local`, `.internal`, `.svc` and the like are left alone.
  - **ISO date-times** whole, such as `2024-02-18T12:00:00`, which Presidio's date pattern cuts short.
  - **Passwords, keys and tokens,** as `SECRET`:
    - keys whose issuer gives them a known start (AWS, GitHub, OpenAI, Anthropic, Stripe, Slack and about 20 more), web tokens, and private key blocks;
    - what follows a label such as `password`, `api_key` or `token`, in a config, a table or a sentence. In a sentence the value has to look like one, so "the password is incorrect" stays;
    - the login in a URL, such as `user:password` in `postgres://user:password@host/`;
    - the option of a command that carries a password, such as `sshpass -p`, `redis-cli -a` and `curl -u user:`;
    - what has no label or shape, such as a door code in a chat or a passphrase of ordinary words, is left to the name model. A bare hash with no label isn't taken for a secret;
    - to turn it off, define the type `SECRET` with `enabled = false` in the [policy](custom-data-types.md).

Context words raise scores, as Presidio's enhancer does. On 26,000 synthetic lines, all 85,313 hits match Presidio's spans and entities, and all but four of the scores. The port runs about 180 times faster.

**The regex engine**, `detect/regex` on `detect/matcher`, takes time in proportion to the text. A lazy DFA finds where a match can start, and a Pike VM finds its bounds. A pattern like `(a+)+$` can't stall it.

**Your own types.** The policy can define more types, and change or turn off any of these; see [adding your own data types](custom-data-types.md).

## Values named by a key

A log line often says what it holds: `mrn=G47-41535`, `"memberId":"MBR113"`, `rx: RX-0420`, `MRN 9124-7449`, `WHERE last_name = 'Tran'`, or an `INSERT`'s columns and values. `[detect.keyed_values]` in the policy names the entity for each key, and the value after it is redacted whatever its shape.
- In HTML and XML, the tag is the key (`<city>Lund</city>`), and in a table row the heading is (`<th>city</th><td>Lund</td>`).
- A key matches in any spelling (`patientId`, `patient_id` and `patient.id` are one key) and with any prefix (`patient_mrn` is an `mrn`). In a dotted key, the last part counts alone too, so `patient.first` is a `first`.
- Placeholders (`null`, `none`, `***`, `<REDACTED>`) and shared accounts are left alone. A key of three letters or fewer, like `rx` or `ref`, needs a digit in its value. A label followed only by a space, as in `MRN 9124-7449`, needs a value of five characters or more with a digit in it.

## Whole values

A detector often sees only part of a value: `A279` of `A279-4K5-ZL91`, or `laura` of `laura_630`. A hit that lies in a longer value of a known shape is widened to all of it: a hyphenated or spaced identifier, a phone number with its extension, a username, a hyphenated surname, a street with its number, or a date with its weekday.

## What isn't personal

**What only machines write isn't a person.** The name model reads `ap-southeast-2` as a place and `java.lang` as a person. A guess of its is dropped when the text around it has a shape no person's name or address has:
- a cloud region, an IANA time zone, a UUID, a workload's generated name, or a package path that ends in a class;
- less than half of a longer word, or only punctuation;
- a term from a short list: a condition or test named after someone, as in `Crohn's disease` or `Holter monitor` (`Crohn` alone still counts), a word of clinical shorthand such as `afib`, or a program such as `nginx`;
- a word that forms, invoices, SQL and charts use and people aren't named, such as `Borrower`, `Sincerely`, `metformin` or `CABG`. A word that is also a surname, like `Bank`, is dropped only when the model was unsure;
- a year alone from 1940 on, which HIPAA lets stay. Earlier ones can give away an age over 89;
- a label rather than a value: a word such as `SSN` or `MBI` that names a type, or one of the policy's keyed-value keys. A capitalized one, like the city of Mobile, still counts.

Under the policy's [`[keys] machine_names`](configuration.md), such as `db.system.name`, `http.route` and `code.function.name`, a guess inside one word of the value is dropped too, so `check_eligibility` stays whole there and in the source location of findings. These still count in such a value: everything a pattern finds, a name written with a space, a capitalized word alone, `Ada_Okafor`, a user's home folder, and a word with a long number. A lowercase name joined into an identifier, as in `export_ada_okafor`, can't be told from code and is left. No rule here touches what patterns find.

**Event timestamps aren't PHI.** A full machine timestamp, whether ISO 8601, an HTTP date, a web-server log stamp, a syslog stamp or epoch seconds or milliseconds since 2017, is the time something happened. qedact drops any hit inside one, and inside the timestamp, level and syslog source that open a log line. It doesn't drop them when a word like admit, birth, DOB, death, discharge, visit, appointment, surgery, scheduled or service comes earlier on the same line: then the timestamp dates the person's care, and it stays redacted. A date without a time is never treated as an event time, and neither is a date-time at exactly midnight, such as `1940-11-02T00:00:00Z`: that is a date serialized as a date-time.

**A phone number needs seven digits.** The model's "phone numbers" with fewer, such as ports, process ids and amounts, are dropped.

## Template slots

Telemetry repeats a few thousand log lines with different values, so qedact learns them as it goes. Lines of one service and field with the same number of tokens, half of their words the same, are one template. The words that never change are its static part, and the runs between them are its slots: `audit: ‹user› viewed record ‹id› at ‹time›`. For each slot it keeps how often each entity was detected there and whether the values held digits, never the values themselves.
- **A slot the detectors mostly find is redacted where they miss.** Once a slot has been seen eight times and one entity was detected in at least half of them, a value the detectors missed there is redacted as that entity, if its shape (with or without digits) is one the entity had. This catches the names a model finds in nine lines of ten, and names in scripts the models half read.
- **An identifier slot after a sensitive word is redacted.** A slot whose values hold digits and never repeat, right after a word the policy's `keyed_values` name as a key (`fetch /api/patients/‹id›/documents`), is redacted as that key's entity.
- It holds at most `max_templates` templates and forgets the least recently seen half when full; evidence halves every `half_life` sightings, so a slot whose values change kind stops being inferred.
- The cost is about one hash per word. A cached answer is dropped only when its own template learns something new.

## Strict mode

`[detect] mode = "strict"` is for teams that need every value caught and can afford to lose words. On top of what the detectors find, it redacts every token that nothing shows safe, as `UNVERIFIED_VALUE` from the detector `StrictMode`. These are safe:
- a token in a template's static part, once the template has been seen `min_observations` times;
- a slot whose values come from a small closed set seen many times, such as a status;
- a safe shape: punctuation, an integer of up to four digits, a decimal, a measurement (`31ms`, `4.5MB`, `16Fr`), a protocol word (`GET`, `INFO`, `true`), a lowercase English stop word, an upper-case SQL keyword, and, unless turned off, UUIDs and hex hashes of 16 or more characters;
- an event timestamp, and a key in `key=value` text;
- a value under an allowed key (`[detect.strict] allow_keys`; by default OTel's infrastructure attributes such as `k8s.*`, `host.name`, `http.request.method`, `http.response.status_code` and `db.system`, plus durations, sizes, counts, levels and trace ids).

Free text in a slot, a word in a template not seen often enough yet, and anything over 256 bytes that has no template are redacted. Findings name `StrictMode`, so the dashboard shows why.

## How the name model is made

**The start** is layers 0, 2, 4, 6, 8 and 10 of [`Davlan/bert-base-multilingual-cased-ner-hrl`](https://huggingface.co/Davlan/bert-base-multilingual-cased-ner-hrl), multilingual BERT trained for NER on news in ten languages. Its vocabulary has 119,547 pieces and covers 104 languages, where an English vocabulary turns most names in other scripts into unknown tokens. The model says `PER`, `LOC`, `ORG`, `DATE` (birth and care dates; event timestamps are nothing), `ID`, `PHONE` and `SECRET`.

**The trainer**, `tools/train`, is Rattle too. It has:
- the backward pass of every layer: embeddings, LayerNorm, attention, GELU, the dense layers, and the classifier with cross-entropy;
- AdamW with linear warmup and decay, gradient clipping and f32 master weights;
- steps split into eight shards, so that the weights come out bit for bit the same at any number of threads;
- checkpoints that a run resumes from, and safetensors that `detect/ner` loads and runs in int16 like any other model.

Its tests check every tensor's gradient against finite differences, and that its forward pass gives what `detect/ner` infers.

**The training text** is synthetic and disjoint from the evaluation. `tools/trainset` writes it, for two stages, the second with two kinds of text:

| Stage | Texts | What they hold |
|---|---:|---|
| names | 90,000 | log lines, clinical notes, chat questions, tool results and joined records, from its own templates, names and places. A third have nothing to find: code identifiers, stack frames, enum states, SQL, drug names, fonts and brands. Names come in fourteen non-Latin scripts and as Latin names with accents, lowercase and upper-case forms, lone surnames and given names, initials, family-name-first order, and usernames |
| styles | 90,000 for each run | one text in eleven wholly in lowercase and as many wholly in capitals; everyday sentences in 14 languages other than English, about half with nothing to find; short chat answers such as "thanks" and "go on", and names said alone; passwords, PINs, passphrases and one-time codes as people and programs write them, and talk of codes and keys that gives none away |
| forms | 90,000 for each run | the same, and Markdown fields, table rows, XML, JSON and SQL that hold people and passwords beside random filler; prices, file listings, cron lines and tool descriptions with nothing to find |
| both | 15,000 each | random words from the vocabulary of Stanford's clinical model, to teach what isn't a name. `label_with_teachers` labels them: nothing where Stanford's model finds nothing, an entity where the Davlan model agrees on it, and "ignore" where they differ |

Its tests check that:
- no name or place word it labels is in `tools/eval`'s name lists or the demo's;
- no fragment of three words or more from `tools/eval`'s templates appears in its templates;
- none of its decoy names appears in text the evaluation generates, and the vocabulary texts use no word the evaluation uses.

**The method.** The first stage is two runs, one with the random words and one without, and its result is the mean of their weights. That did better on dev than either run alone. The second stage starts from that result, with the label `SECRET` added. It is four runs, two on styles and two on forms, each with seeds of its own, and the model is the mean of all four.
- **Why two kinds of text:** on dev, the styles runs alone found the most secrets but raised many false alarms on code and tables. The forms runs raised fewer, and missed more. The mean of both beat each.
- A run stops at step 450 of a one-epoch schedule, at about 4,096 tokens a step.
- AdamW: peak learning rate 5e-5, then 4e-5 in the second stage; 10% warmup, then linear decay; weight decay 0.01 on weights but not biases or norms; gradients clipped to norm 1.0.
- In the policy, `find_above = 0.03` reports a word once any one label reaches 3%, because a missed name costs more than a false alarm. `find_label_above` asks 60% of `SECRET`, because so many harmless strings look like one, and `low_scores` holds `ID` below the rules, so that a claim number is called one and not just an id. All were chosen on dev.

To reproduce it:

```sh
./scripts/train-model.sh    # fetches the public models if needed; TRAIN_THREADS (4)
```

Its last step packs the trained model, `models/.training/compact/trained`, into the one qedact loads: `bazel-bin/detect/ner/cli --model DIR --pack DIR` does that for any model. The script prints whether the model it made is bit for bit the one measured here. The first stage was run from nothing on 2026-12-22 and came out bit for bit the same. The second hasn't been run again through the script: its texts and starting model were made again and are identical, and training gives the same weights at any number of threads. With 24 threads, expect about two hours in all. It resumes from its last checkpoint if stopped.

**What the second stage bought.** This was measured on version 0.2.0's model, before it learned secrets. Without the second stage, the model was weak on text in one case and in other languages, and took ordinary words there for names.

| Set | Leak, first stage | Leak, both | False alarms per 1,000, first stage | Both |
|---|---:|---:|---:|---:|
| held-out telemetry | 0.6% | 0.7% | 199 | **160** |
| held-out prompts | 0.2% | 0.3% | 60 | **29** |
| held-out attributes | 0.6% | 0.4% | **43** | 61 |
| held-out tool definitions | 3.2% | 3.4% | 127 | **97** |
| test telemetry | 0.6% | 0.6% | 186 | **156** |
| test prompts | 0.2% | 0.3% | 68 | **27** |
| test attributes | 0.5% | 0.5% | **48** | 55 |
| test tool definitions | 2.1% | 2.1% | 119 | **93** |

These scores are from when that model was made. Rules written since brought the false alarms down further; [tools/eval](../tools/eval/README.md#baseline) has today's.

- **The cost** is a few more leaks: 65 of 9,941 held-out values against 57.
- **Test and held-out were scored more than once.** The rules written from other people's test sets were tuned on dev parts only, then test and held-out were scored once: against the scores before, telemetry leaks 1 more value of 2,341 on test and 2 more of 4,689 on held-out (4 more names, 2 fewer member IDs: the cost of the word lists), disguised values 1 more of 4,542, and prompts and other languages leak fewer. An early first stage was scored on test, then trained again on more kinds of names, chosen from what dev missed. An early second stage, without the chat answers, was scored on both; it took most short answers for names, which showed on neither set, so it was trained again. The rule for known terms was also written after a first scoring of held-out, from what dev showed.

**What learning secrets changed.** Against 0.3.0:
- Secrets leak far less, on [every set](comparison.md#passwords-and-keys).
- Held-out telemetry leaks 0.9% where it leaked 0.8%, and held-out prompts 0.1% (0.2%). On test, disguised values leak 1.1% (0.8%) and span attributes 0.7% (0.5%).
- On test, false alarms fell on telemetry (108 per 1,000 texts, from 125) and short chat answers (33, from 61). They rose on prompts (45, from 21), tool definitions (74, from 43) and attributes (59, from 40).
- Every test set was scored twice for it: once with the finished model, and again after the [rule about hashes](comparison.md#passwords-and-keys).

**What it replaced.** qedact used to run every text through two 12-layer models. The one model does about a quarter of the work, leaks less on every set above, and raises fewer false alarms.
