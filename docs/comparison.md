# Comparison

`scripts/compare.sh` runs other detectors over the same test texts on the same four cores, and scores each with the same scorer. The method, every number and the caveats are in [tools/compare](../tools/compare/README.md).

| On the test set, four cores | Leak | False alarms per 1,000 | Texts/s |
|---|---:|---:|---:|
| qedact | **0.6%** | 156 | 229.3 |
| qedact strict | **0.1%** | 3,075 | 233.0 |
| Presidio 2.2 with Stanford's and dslim's models | 11.9% | 617 | 14.6 |
| Presidio 2.2 defaults (spaCy), batched | 31.4% | 688 | 456.7 |
| Philter 1.0.3 | 19.1% | 903 | 200.8 |
| GLiNER multi-PII | 24.2% | 241 | 7.2 |
| scrubadub 2.0.1 | 53.8% | 240 | 265.4 |
| OTel Collector `redaction` processor | 91.2% | 4 | 42,516 |

- **Speed against Presidio running BERT models.** When every text goes through the model, qedact is 15× faster: it runs one six-layer model where that Presidio runs two of twelve. On realistic telemetry, once it has seen some traffic, it handles 15,430 texts/s against 18.2.
- **Against Presidio's defaults.** spaCy reads a text 2× faster than qedact's model, but leaks more than 50 times as much.
- **Names in non-Latin scripts.** qedact leaks none of the test set's; GLiNER's multilingual model leaks 6%.
- **When it was measured.** qedact's rows are for its current model. Its speed on live traffic, and the other tools' rows, are from an earlier run on the same texts.
- **The corpus is our own.** For sets that aren't, see [below](#on-test-sets-other-people-made). qedact's rules were tuned on its dev split, its model was fine-tuned on separate synthetic data, and the others ran untuned.

## On test sets other people made

Four public, synthetic sets that qedact was never tuned on. `scripts/fetch-third-party.sh` downloads them, and their texts stay out of this repository. Leaks, on the test part of each:

| Test set | qedact | Presidio, Stanford + dslim | Presidio defaults | qedact strict |
|---|---:|---:|---:|---:|
| [Nemotron-PII](https://huggingface.co/datasets/nvidia/Nemotron-PII) (NVIDIA): business forms, emails and notes | **4.0%** | 10.3% | 19.3% | 2.1% |
| [Privy](https://huggingface.co/datasets/beki/privy): API traces as JSON, SQL, HTML and XML | **6.2%** | 22.1% | 44.8% | 3.2% |
| [Gretel PII masking](https://huggingface.co/datasets/gretelai/gretel-pii-masking-en-v1): documents of 47 industries | **7.1%** | 20.2% | 28.3% | 3.0% |
| [ASQ-PHI](https://doi.org/10.17632/csz5dzp7nx.1): questions clinicians type into a search | 22.2% | **9.6%** | 34.1% | 1.4% |

False alarms per 1,000 texts:

| Test set | qedact | Presidio, Stanford + dslim | Presidio defaults | qedact strict |
|---|---:|---:|---:|---:|
| Nemotron-PII | 835 | 310 | 608 | 60,950 |
| Privy | 2,422 | 354 | 602 | 23,956 |
| Gretel | 715 | 506 | 560 | 14,892 |
| ASQ-PHI | 160 | 211 | 967 | 10,137 |

- **qedact leaks several times more here than on our own corpus**, where it is 0.6%. Expect your own data to look more like this.
- **On ASQ-PHI, Presidio with the BERT models does better.** That set labels hospitals and clinics as places. qedact's policy leaves organization names alone, so it leaks 67% of those labels; without the place labels it leaks 5.1%.
- **It raises more false alarms than Presidio on three of the four.** Most are capitalized words in headings and forms taken for names. In Privy they are mostly its filler, random letters such as `JEcXI vrFzatH`.
- **What gets through**, from reading the dev part:
  - the last digits of a card number that is written in groups and fails its checksum;
  - parts of an address, such as the house number, and postcodes outside the US;
  - SSNs written `582 586 434`, UK National Insurance numbers, and hyphenated plan numbers such as `A279-4K5-ZL91`;
  - URLs with a port or `ftp://`, and usernames that end in digits.
  - About one in ten is a labeling choice: the `Dr.` before a name, or the weekday before a date.

**How they are scored.** Each set's labels are mapped to qedact's types, in `tools/eval/third_party/labels.rs`, and the mapping was fixed before anything was scored. Labels for things qedact doesn't look for, such as job titles, company names, license plates, API keys and coordinates, count neither as leaks nor as false alarms. A third of each set is dev and the rest test. The labels were mapped from sample values of the whole sets, but only dev's leaks and false alarms were read. Privy marks emails, phones, SSNs, IPs and IBANs as nothing personal, so its labels are taken from the placeholders in its own templates instead. Of the larger sets, 3,000 texts spread evenly are used; ASQ-PHI has 1,051.
