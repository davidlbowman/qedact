import os
import sys
import tempfile
import time

from common import masked_spans, read_corpus, write_detections

PHILTER_HOME = "/usr/local/lib/python3.10/site-packages/philter_ucsf"
CONFIGURATION = "configs/philter_delta.json"


def write_inputs(items, folder):
    for index, item in enumerate(items):
        with open(os.path.join(folder, f"{index:06d}.txt"), "w", encoding="utf-8") as note:
            note.write(item["text"])


def read_output(folder, index):
    with open(os.path.join(folder, f"{index:06d}.txt"), encoding="utf-8", errors="surrogateescape") as note:
        return note.read()


def main():
    corpus_path, output_path = sys.argv[1:3]
    items = read_corpus(corpus_path)
    os.chdir(PHILTER_HOME)
    from philter_ucsf.philter import Philter

    Philter.detect_encoding = lambda philter, path: {"encoding": "utf-8"}
    with tempfile.TemporaryDirectory() as inputs, tempfile.TemporaryDirectory() as outputs:
        write_inputs(items, inputs)
        philter = Philter({"verbose": False, "run_eval": False, "finpath": inputs + "/", "foutpath": outputs + "/", "outformat": "asterisk", "filters": CONFIGURATION, "cachepos": None})
        started = time.perf_counter()
        philter.map_coordinates()
        philter.transform()
        seconds = time.perf_counter() - started
        hits_by_item = [[(start, end, "REDACTED", 1.0) for start, end in masked_spans(item["text"], read_output(outputs, index))] for index, item in enumerate(items)]
    write_detections(output_path, "philter-ucsf", items, hits_by_item, seconds)
    print(f"philter-ucsf: {len(items)} texts in {seconds:.1f} s, {len(items) / seconds:.1f} texts/s", file=sys.stderr)


if __name__ == "__main__":
    main()
