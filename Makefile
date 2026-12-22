SHELL := /bin/bash
BAZEL ?= bazel
NICE ?= nice -n 10
NER_THREADS ?= 16
QUICK_SPLIT ?= dev
QUICK_TEXTS ?= 200

EVAL := ./bazel-bin/tools/eval/eval --read-all --policy apps/qedact/qedact.toml --models models

export NER_THREADS

include tools/dev/dev.mk

.PHONY: help demo build test check eval eval-quick eval-prompts eval-attributes eval-tools eval-attacks eval-languages eval-replies image up down leakcheck leakcheck-flag leakcheck-prompts leakcheck-prompts-flag leakcheck-clickhouse leakcheck-clickhouse-flag bench-prompts verify compare models train

help:
	@echo "make demo         a local page to paste text into and see what gets redacted, at http://127.0.0.1:14880"
	@echo "make check        build everything and run every unit test (cached; no models, no docker)"
	@echo "make verify       before a push: check, eval on test against its baseline, then the leak checks"
	@echo "make eval         eval on the held-out test set, every text read, against baseline-test.json"
	@echo "make eval-quick   eval on $(QUICK_TEXTS) texts of $(QUICK_SPLIT), the same ones every run, for a fast signal"
	@echo "make eval-prompts eval the prompt adapter's scan on the held-out chat prompts, against baseline-prompts-test.json"
	@echo "make eval-attributes, eval-tools   the same for span attributes by key, and for tool definitions, metadata and tool results"
	@echo "make eval-attacks, eval-languages, eval-replies   the same for disguised values, for twelve other languages, and for short chat answers"
	@echo "make image        build the binaries and the qedact image"
	@echo "make up / down    start or remove the demo stack"
	@echo "make leakcheck    one demo run through qedact, then a search of the backend for its PHI"
	@echo "make leakcheck-prompts  synthetic chat requests through the prompt adapter, then a search of mock-llm for their PHI"
	@echo "make leakcheck-clickhouse  synthetic rows through the ClickHouse adapter into a throwaway ClickHouse, then a search of it for their PHI"
	@echo "make bench-prompts      the latency the prompt adapter adds, by prompt size, against mock-llm on this machine"
	@echo "make compare      run the other detectors on the same corpus (scripts/compare.sh)"
	@echo "make models       fetch the models; make train makes the default model from them"

demo:
	$(NICE) ./scripts/demo.sh

build:
	$(NICE) $(BAZEL) build //...

check:
	$(NICE) $(BAZEL) test //...

test: check

eval:
	$(NICE) $(BAZEL) build //tools/eval:eval
	$(NICE) $(EVAL) --corpus tools/eval/corpus/test.jsonl --compare tools/eval/baseline-test.json

eval-quick:
	$(NICE) $(BAZEL) build //tools/eval:eval
	$(NICE) $(EVAL) --corpus tools/eval/corpus/$(QUICK_SPLIT).jsonl --sample $(QUICK_TEXTS)

eval-prompts:
	$(NICE) $(BAZEL) build //tools/eval:eval
	$(NICE) $(EVAL) --prompts --corpus tools/eval/corpus/prompts-test.jsonl --compare tools/eval/baseline-prompts-test.json

eval-attributes:
	$(NICE) $(BAZEL) build //tools/eval:eval
	$(NICE) $(EVAL) --corpus tools/eval/corpus/attributes-test.jsonl --compare tools/eval/baseline-attributes-test.json

eval-tools:
	$(NICE) $(BAZEL) build //tools/eval:eval
	$(NICE) $(EVAL) --prompts --corpus tools/eval/corpus/tools-test.jsonl --compare tools/eval/baseline-tools-test.json

eval-attacks:
	$(NICE) $(BAZEL) build //tools/eval:eval
	$(NICE) $(EVAL) --corpus tools/eval/corpus/attacks-test.jsonl --compare tools/eval/baseline-attacks-test.json

eval-languages:
	$(NICE) $(BAZEL) build //tools/eval:eval
	$(NICE) $(EVAL) --corpus tools/eval/corpus/languages-test.jsonl --compare tools/eval/baseline-languages-test.json

eval-replies:
	$(NICE) $(BAZEL) build //tools/eval:eval
	$(NICE) $(EVAL) --prompts --corpus tools/eval/corpus/replies-test.jsonl --compare tools/eval/baseline-replies-test.json

image:
	$(NICE) ./scripts/build.sh

up:
	docker compose up -d

down:
	docker compose down

leakcheck:
	./scripts/leakcheck.sh

leakcheck-flag:
	@if QEDACT_MODE=flag ./scripts/leakcheck.sh; then echo "flag mode passed the leak check, so the check can't see leaks"; exit 1; fi
	@echo "flag mode failed the leak check, as it should"
	docker compose up -d --wait qedact >/dev/null

leakcheck-prompts:
	./scripts/leakcheck-prompts.sh

leakcheck-prompts-flag:
	@if QEDACT_MODE=flag ./scripts/leakcheck-prompts.sh; then echo "flag mode passed the prompt leak check, so the check can't see leaks"; exit 1; fi
	@echo "flag mode failed the prompt leak check, as it should"
	docker compose up -d --wait qedact >/dev/null

leakcheck-clickhouse:
	$(NICE) ./scripts/leakcheck-clickhouse.sh

leakcheck-clickhouse-flag:
	@if QEDACT_MODE=flag $(NICE) ./scripts/leakcheck-clickhouse.sh; then echo "flag mode passed the ClickHouse leak check, so the check can't see leaks"; exit 1; fi
	@echo "flag mode failed the ClickHouse leak check, as it should"

bench-prompts:
	$(NICE) ./scripts/bench-prompts.sh

verify: check eval eval-prompts eval-attributes eval-tools eval-attacks eval-languages eval-replies image leakcheck leakcheck-flag leakcheck-prompts leakcheck-prompts-flag leakcheck-clickhouse leakcheck-clickhouse-flag

compare:
	$(NICE) ./scripts/compare.sh

models:
	./scripts/fetch-models.sh

train:
	./scripts/train-model.sh
