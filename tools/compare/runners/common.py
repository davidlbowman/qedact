import difflib
import json
import sys
import time

WARMUP_TEXTS = 16


def read_corpus(path):
    with open(path, encoding="utf-8") as corpus:
        return [json.loads(line) for line in corpus if line.strip()]


def byte_offset(text, character_index):
    return len(text[:character_index].encode("utf-8"))


def recorded_hit(text, start, end, entity, score):
    return {"start": byte_offset(text, start), "end": byte_offset(text, end), "entity": entity, "score": round(float(score), 4)}


def carries_meaning(character):
    return character.isascii() and character.isalnum() or not character.isascii()


def joined_across_punctuation(text, spans):
    joined = []
    for start, end in spans:
        if joined and not any(carries_meaning(character) for character in text[joined[-1][1]:start]):
            joined[-1] = (joined[-1][0], end)
        else:
            joined.append((start, end))
    return joined


def masked_spans(original, masked):
    matcher = difflib.SequenceMatcher(None, original, masked, autojunk=False)
    changed = [(start, end) for tag, start, end, _, _ in matcher.get_opcodes() if tag in ("replace", "delete") and start < end]
    return joined_across_punctuation(original, changed)


def write_detections(path, system, items, hits_by_item, seconds):
    with open(path, "w", encoding="utf-8") as output:
        output.write(json.dumps({"system": system, "texts_per_second": round(len(items) / seconds, 2)}) + "\n")
        for item, hits in zip(items, hits_by_item):
            recorded = [recorded_hit(item["text"], start, end, entity, score) for start, end, entity, score in hits if start < end]
            output.write(json.dumps({"id": item["id"], "hits": recorded}, ensure_ascii=False) + "\n")


def run(system, detect, arguments=None):
    run_batched(system, lambda texts: [detect(text) for text in texts], arguments)


def run_batched(system, detect_all, arguments=None):
    corpus_path, output_path = (arguments or sys.argv)[1:3]
    items = read_corpus(corpus_path)
    detect_all([item["text"] for item in items[:WARMUP_TEXTS]])
    started = time.perf_counter()
    hits_by_item = detect_all([item["text"] for item in items])
    seconds = time.perf_counter() - started
    write_detections(output_path, system, items, hits_by_item, seconds)
    print(f"{system}: {len(items)} texts in {seconds:.1f} s, {len(items) / seconds:.1f} texts/s", file=sys.stderr)
