# multilingual-bert-ner-compact

The language model QEDact uses by default to find names, places, organizations, dates, record numbers, phone numbers and passwords in text. It has six layers and reads many languages.

**This is a modified work.** David Bowman made it from [Davlan/bert-base-multilingual-cased-ner-hrl](https://huggingface.co/Davlan/bert-base-multilingual-cased-ner-hrl), by keeping six of its twelve layers, adding three labels and training it further on made-up text.

## License

[Academic Free License 3.0](LICENSE), the license of the model it was made from. By downloading or using it you agree to that license. It comes with no warranty.

- **Davlan/bert-base-multilingual-cased-ner-hrl:** Academic Free License 3.0.
- **Google's bert-base-multilingual-cased,** which that model was made from, and whose vocabulary is `vocab.txt`: Apache License 2.0.
- **StanfordAIMI/stanford-deidentifier-base** labeled some of the made-up training text: MIT License. Its vocabulary was a source of words. None of its weights are in this model.

## Training data

- **What QEDact added** is made-up text only. No real person's data was used.
- **What the original model was trained on** is news in ten languages, listed on its model card. Some of those collections, such as CoNLL-2003's English news, are offered by their owners for research. Its authors published the model under the license above. If you plan to use it commercially, decide whether that's enough for you.

## Limits

It misses things. The [measured leak rates](https://github.com/davidlbowman/qedact#how-well-it-works) are for the whole of QEDact, on made-up text only. It has not been measured on real data.

## Format

`model.safetensors` is packed for QEDact: the encoder's dense weights are 16-bit integers with a scale for each output, and each word's embedding is 8-bit integers with one scale. Other software that reads safetensors will find those types, not floats. The trained 32-bit model is what `make train` writes to `models/.training/compact/trained` before packing it.

`make train` in the [QEDact repository](https://github.com/davidlbowman/qedact) makes this model again from the public ones, bit for bit.
