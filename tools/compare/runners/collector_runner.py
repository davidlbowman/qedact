import json
import sys
import time
import urllib.request

from common import masked_spans, read_corpus, write_detections

BATCH = 64
MASK = "****"
PIPELINES = {
    "redaction": {"port": 14501, "system": "otel-collector-redaction"},
    "transform": {"port": 14502, "system": "otel-collector-transform"},
}


def string_value(text):
    return {"stringValue": text}


def log_record(item, pipeline):
    attributes = [{"key": "qedact.compare.id", "value": string_value(item["id"])}]
    if pipeline == "redaction":
        attributes.append({"key": "message", "value": string_value(item["text"])})
        return {"body": string_value("compare"), "attributes": attributes}
    return {"body": string_value(item["text"]), "attributes": attributes}


def export_request(items, pipeline):
    records = [log_record(item, pipeline) for item in items]
    return {"resourceLogs": [{"resource": {"attributes": []}, "scopeLogs": [{"scope": {"name": "qedact-compare"}, "logRecords": records}]}]}


def wait_until_listening(port):
    for _ in range(120):
        try:
            send(port, {"resourceLogs": []})
            return
        except OSError:
            time.sleep(0.5)
    raise SystemExit(f"nothing listens on {port}")


def send(port, request):
    body = json.dumps(request).encode("utf-8")
    post = urllib.request.Request(f"http://collector:{port}/v1/logs", data=body, headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(post, timeout=30) as response:
        response.read()


def processed_texts(output_path, pipeline):
    texts = {}
    with open(output_path, encoding="utf-8") as output:
        for line in output:
            for resource in json.loads(line).get("resourceLogs", []):
                for scope in resource.get("scopeLogs", []):
                    for record in scope.get("logRecords", []):
                        attributes = {attribute["key"]: attribute["value"].get("stringValue", "") for attribute in record.get("attributes", [])}
                        text = attributes.get("message", "") if pipeline == "redaction" else record["body"].get("stringValue", "")
                        texts[attributes["qedact.compare.id"]] = text
    return texts


def main():
    pipeline, corpus_path, output_path, collector_output_path = sys.argv[1:5]
    port = PIPELINES[pipeline]["port"]
    items = read_corpus(corpus_path)
    wait_until_listening(port)
    started = time.perf_counter()
    for first in range(0, len(items), BATCH):
        send(port, export_request(items[first:first + BATCH], pipeline))
    seconds = time.perf_counter() - started
    time.sleep(2)
    texts = processed_texts(collector_output_path, pipeline)
    hits_by_item = []
    for item in items:
        if item["id"] not in texts:
            raise SystemExit(f"the collector's output has no {item['id']}")
        hits_by_item.append([(start, end, "REDACTED", 1.0) for start, end in masked_spans(item["text"], texts[item["id"]])])
    write_detections(output_path, PIPELINES[pipeline]["system"], items, hits_by_item, seconds)
    print(f"{pipeline}: {len(items)} texts in {seconds:.2f} s", file=sys.stderr)


if __name__ == "__main__":
    main()
