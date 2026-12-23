# Comparison

`scripts/compare.sh` runs other detectors over the same test texts on the same four cores, and scores each with the same scorer. The method, every number and the caveats are in [tools/compare](../tools/compare/README.md).

| On the test set, four cores | Leak | False alarms per 1,000 | Texts/s |
|---|---:|---:|---:|
| qedact | **0.6%** | 125 | 190.6 |
| qedact strict | **0.1%** | 3,065 | 204.0 |
| Presidio 2.2 with Stanford's and dslim's models | 11.9% | 617 | 14.6 |
| Presidio 2.2 defaults (spaCy), batched | 31.4% | 688 | 456.7 |
| Philter 1.0.3 | 19.1% | 903 | 200.8 |
| GLiNER multi-PII | 24.2% | 241 | 7.2 |
| scrubadub 2.0.1 | 53.8% | 240 | 265.4 |
| OTel Collector `redaction` processor | 91.2% | 4 | 42,516 |

- **Speed against Presidio running BERT models.** When every text goes through the model, qedact is 13× faster: it runs one six-layer model where that Presidio runs two of twelve. On realistic telemetry, once it has seen some traffic, it handles 15,430 texts/s against 18.2.
- **Against Presidio's defaults.** spaCy reads a text 2× faster than qedact's model, but leaks more than 50 times as much.
- **Names in non-Latin scripts.** qedact leaks none of the test set's; GLiNER's multilingual model leaks 6%.
- **When it was measured.** qedact's rows are for its current rules and model, timed while the machine had other work; the version before, timed side by side with it, was no faster. Its speed on live traffic, and the other tools' rows, are from an earlier run on the same texts.
- **The corpus is our own.** For sets that aren't, see [below](#on-test-sets-other-people-made). qedact's rules were tuned on its dev split, its model was fine-tuned on separate synthetic data, and the others ran untuned.

## On test sets other people made

Six public, synthetic sets: four that rules have since been tuned on, and [two that nothing has](#two-sets-never-tuned-on). `scripts/fetch-third-party.sh` downloads them, and their texts stay out of this repository. Leaks, on the test part of each:

| Test set | qedact | Presidio, Stanford + dslim | Presidio defaults | qedact strict |
|---|---:|---:|---:|---:|
| [Nemotron-PII](https://huggingface.co/datasets/nvidia/Nemotron-PII) (NVIDIA): business forms, emails and notes | **1.6%** | 10.3% | 19.3% | 0.7% |
| [Privy](https://huggingface.co/datasets/beki/privy): API traces as JSON, SQL, HTML and XML | **1.9%** | 22.1% | 44.8% | 0.6% |
| [Gretel PII masking](https://huggingface.co/datasets/gretelai/gretel-pii-masking-en-v1): documents of 47 industries | **2.1%** | 20.2% | 28.3% | 0.5% |
| [ASQ-PHI](https://doi.org/10.17632/csz5dzp7nx.1): questions clinicians type into a search | 21.8% | **9.6%** | 34.1% | 1.4% |

False alarms per 1,000 texts:

| Test set | qedact | Presidio, Stanford + dslim | Presidio defaults | qedact strict |
|---|---:|---:|---:|---:|
| Nemotron-PII | 473 | 310 | 608 | 60,934 |
| Privy | 1,496 | 354 | 602 | 20,527 |
| Gretel | 558 | 506 | 560 | 14,870 |
| ASQ-PHI | 63 | 211 | 967 | 10,091 |

**These are second scores.** The first time, nothing in qedact had been tuned on these sets. Rules were then written from what the dev parts showed, and the test parts were scored once more:

| Test set | Leak, first score | Now | False alarms per 1,000, first score | Now |
|---|---:|---:|---:|---:|
| Nemotron-PII | 4.0% | 1.6% | 835 | 473 |
| Privy | 6.2% | 1.9% | 2,422 | 1,496 |
| Gretel | 7.1% | 2.1% | 715 | 558 |
| ASQ-PHI | 22.2% | 21.8% | 160 | 63 |

- **Expect your own data to look more like the first score.** The dev and test parts come from the same generators, so rules that fit one fit the other. Across all six sets, the first scores were 4% to 22%.
- **On ASQ-PHI, Presidio with the BERT models does better.** That set labels hospitals and clinics as places. qedact's policy leaves organization names alone, so it leaks 65% of those labels; without the place labels it leaks 5.1%. To redact them, take `ORGANIZATION` out of `[detect] ignore_entities`; on ASQ-PHI's dev part that cut the leak from 21.2% to 4.9%.
- **It raises more false alarms than Presidio with the BERT models on three of the four.** In Privy they are mostly its filler, random letters such as `JEcXI vrFzatH`.
- **What still gets through**, from reading the dev part:
  - usernames and lone names with nothing to say what they are, as in a table's cell;
  - parts of an address in a form the rules don't know, such as `the corner of 65 Adonais Way and Lee Row`;
  - a labeling choice: the `Dr.` before a name.

### Two sets never tuned on

The scores above are flattered by tuning, so two more sets were fetched to be scored once. How their labels map to qedact's types was committed before anything was scored, unclear labels were counted against qedact, and no rule will be written from them.

| Leaks | Values | qedact | Presidio, Stanford + dslim | Presidio defaults | qedact strict |
|---|---:|---:|---:|---:|---:|
| [Tamarillo](https://huggingface.co/datasets/Tamarillo/agent-pii-secrets-2026), its unseen-generator split: agent payloads, logs, clinical notes, in four languages | 1,647 | **5.8%** | 33.8% | 32.3% | 3.7% |
| [PII-TRACE](https://huggingface.co/datasets/perplexity-ai/PII-TRACE) (Perplexity): chats with an AI, each message a text | 2,443 | **20.4%** | 29.1% | 37.4% | 1.7% |

| False alarms per 1,000 texts | qedact | Presidio, Stanford + dslim | Presidio defaults | qedact strict |
|---|---:|---:|---:|---:|
| Tamarillo | 2,261 | 4,197 | 4,775 | 66,274 |
| PII-TRACE | 73 | 33 | 25 | 18,215 |

- **PII-TRACE's invented identifiers get through:** 98% of its account numbers, such as `AC-6VZ2-GZ4S-K4VV`, and 96% of its other identifiers, such as `MB-5CL2-UT7MZ7`. Presidio misses 92% or more of them too. Its emails leak 14%, for all three systems. Without the two identifier types, qedact leaks 3.8%.
- **Tamarillo's leaks are nearly all in its Turkish texts,** mostly addresses that were only partly covered. Without those texts, qedact leaks 0.5%.
- **Secrets aren't counted in these tables,** which are for version 0.2.0, before qedact looked for them.

### Passwords and keys

Since 0.3.0, qedact also looks for passwords, API keys, tokens, private keys and logins in URLs. The rules were tuned on our own `secrets-dev` and the dev parts of Nemotron, Privy and Gretel. Leaks, on test texts:

| Set | Secrets | Leaked | Before |
|---|---:|---:|---:|
| **Never tuned on** | | | |
| [egemma lookalikes](https://huggingface.co/datasets/nekomimi-llc/egemma-pii-secrets-synthetic): configs, logs and code with strings that only look secret | 1,227 | **7.3%** | not scored |
| [egemma secrets in context](https://huggingface.co/datasets/nekomimi-llc/egemma-pii-secrets-synthetic): written to be hard | 1,397 | **55.5%** | not scored |
| Tamarillo | 497 | **18.5%** | over 90% |
| PII-TRACE: 9-digit access codes | 210 | **30.9%** | 30.9% |
| **Tuned on their dev parts** | | | |
| Nemotron-PII | 240 | 10.0% | not scored |
| Gretel | 38 | 13.2% | not scored |
| Privy | 50 | 0.0% | not scored |
| Our own `secrets-test` | 883 | 1.6% | not scored |

- **What it finds best:** keys whose issuer gives them a known start, private keys, web tokens, and logins in URLs. On Tamarillo it now misses none of the API keys, private keys and database logins, and 5.7% of the tokens.
- **What it misses most:** passwords. 55% of Tamarillo's still leak, at least in part. In the hard set, short codes and PINs leak 74%, and passphrases of ordinary words 47%.
- **False alarms are few:** 42 hits for secrets in the 2,337 lookalike texts, 10 in the 1,937 hard ones. The other alarms on those sets are for names, dates and links, which the sets don't label.
- **Tamarillo isn't wholly fresh here.** Its earlier score, and samples of its values, had been seen before these rules were written. None were written from it. The egemma sets' labels were mapped, and the mapping committed, before anything was scored.
- **In a URL only the login is redacted,** such as `user:password` in `postgres://user:password@host/`, and only that is required when scoring. The host stays readable.

### Everything counted, in 0.3.0

The same six test parts with passwords and keys required too. Presidio hasn't been scored this way, so compare systems by the tables above:

| Test set | Values | Leaked | False alarms per 1,000 texts |
|---|---:|---:|---:|
| Nemotron-PII | 9,473 | 1.8% | 474 |
| Privy | 1,607 | 1.9% | 1,504 |
| Gretel | 6,839 | 2.1% | 561 |
| ASQ-PHI | 1,993 | 21.8% | 63 |
| Tamarillo | 2,144 | 8.7% | 2,437 |
| PII-TRACE | 2,653 | 21.2% | 73 |

Tamarillo and PII-TRACE score worse than before because the passwords and codes that still get through now count as leaks.

**How they are scored.** Each set's labels are mapped to qedact's types, in `tools/eval/third_party/labels.rs`, and the mapping was fixed before anything was scored. Labels for things qedact doesn't look for, such as job titles, company names, license plates and coordinates, count neither as leaks nor as false alarms. A third of each of the first four sets is dev and the rest test; the others are all test. The labels were mapped from sample values of the whole sets, but only dev's leaks and false alarms were read. Privy marks emails, phones, SSNs, IPs and IBANs as nothing personal, so its labels are taken from the placeholders in its own templates instead. Of the larger sets, 3,000 texts spread evenly are used; ASQ-PHI has 1,051.
