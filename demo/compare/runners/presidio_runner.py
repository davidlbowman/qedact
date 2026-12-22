import os
import sys
import tomllib

from common import run, run_batched
from presidio_analyzer import AnalyzerEngine, BatchAnalyzerEngine
from presidio_analyzer.analyzer_engine_provider import AnalyzerEngineProvider

CONFIGURATION = "/etc/qedact-compare/presidio"
BATCH_SIZE = 64
BATCHED_SUFFIX = "-batched"


def as_hits(results, kept=lambda result: True):
    return [(result.start, result.end, result.entity_type, result.score) for result in results if kept(result)]


def defaults():
    engine = AnalyzerEngine()
    return "presidio-defaults", engine, lambda result: True, 0


def with_qedact_models_and_policy(policy_path):
    engine = AnalyzerEngineProvider(
        nlp_engine_conf_file=os.path.join(CONFIGURATION, "nlp.yaml"),
        recognizer_registry_conf_file=os.path.join(CONFIGURATION, "recognizers.yaml"),
    ).create_engine()
    with open(policy_path, "rb") as policy_file:
        detection = tomllib.load(policy_file)["detect"]
    ignored = set(detection.get("ignore_entities", []))
    thresholds = detection.get("entity_thresholds", {})
    minimum_length = detection.get("min_length", 0)

    def kept(result):
        threshold = thresholds.get(result.entity_type, detection["score_threshold"])
        return result.entity_type not in ignored and result.score >= threshold

    return "presidio-qedact-models", engine, kept, minimum_length


def main():
    variant, *arguments = sys.argv[1:]
    batched = variant.endswith(BATCHED_SUFFIX)
    variant = variant.removesuffix(BATCHED_SUFFIX)
    system, engine, kept, minimum_length = defaults() if variant == "defaults" else with_qedact_models_and_policy(arguments.pop())

    def long_enough(text):
        return len(text.encode("utf-8")) >= minimum_length

    if batched:
        batch_engine = BatchAnalyzerEngine(analyzer_engine=engine)

        def detect_all(texts):
            results = batch_engine.analyze_iterator(texts, language="en", batch_size=BATCH_SIZE)
            return [as_hits(found, kept) if long_enough(text) else [] for text, found in zip(texts, results)]

        run_batched(system + BATCHED_SUFFIX, detect_all, [sys.argv[0], *arguments])
    else:
        run(system, lambda text: as_hits(engine.analyze(text=text, language="en"), kept) if long_enough(text) else [], [sys.argv[0], *arguments])


if __name__ == "__main__":
    main()
