SHELL := /bin/bash
BAZEL ?= bazel
NICE ?= nice -n 10
NER_THREADS ?= 16
QUICK_SPLIT ?= dev
QUICK_TEXTS ?= 200

export NER_THREADS

NAMED_EVALS := $(addprefix eval-,prompts attributes tools attacks languages replies secrets chat-secrets lookalikes)
COMPOSE_LEAK_CHECKS := leakcheck leakcheck-prompts
LEAK_CHECKS := $(COMPOSE_LEAK_CHECKS) leakcheck-clickhouse
FLAG_LEAK_CHECKS := $(addsuffix -flag,$(LEAK_CHECKS))
SCRIPT_TARGETS := demo bench-prompts compare download crashcheck $(LEAK_CHECKS)

include tools/dev/dev.mk

.PHONY: help build check test build-eval eval-quick image up down verify models train release publish-release $(SCRIPT_TARGETS) eval $(NAMED_EVALS) $(FLAG_LEAK_CHECKS)

help:
	@echo "make download               fetch the built binaries, image and default model, instead of building them"
	@echo "make demo                   a local page to paste text into and see what gets redacted, at http://127.0.0.1:14880"
	@echo "make models                 fetch the public models; make train makes the default model from them"
	@echo "make image                  build the binaries and the qedact image"
	@echo "make up / down              start or remove the demo stack"
	@echo
	@echo "make check                  build everything and run every unit test (cached; no models, no Docker)"
	@echo "make verify                 before a push: check, every eval against its baseline, the image, the leak checks, then crashcheck"
	@echo "make release VERSION=...    verify, then pack a release in dist/release; publish-release uploads it"
	@echo "make lint                   comments and abbreviated names; make crates, deps and rdeps show the crate graph"
	@echo
	@echo "make eval                   score detection on the test set against its baseline"
	@echo "make eval-quick             score $(QUICK_TEXTS) texts of $(QUICK_SPLIT), the same ones every run, for a fast signal"
	@echo "make eval-prompts           chat prompts, as the prompt adapter reads them"
	@echo "make eval-attributes        span attributes by key"
	@echo "make eval-tools             tool definitions, metadata and tool results"
	@echo "make eval-attacks           disguised values"
	@echo "make eval-languages         twelve languages other than English"
	@echo "make eval-replies           short chat answers"
	@echo "make eval-secrets           passwords, keys and tokens"
	@echo "make eval-chat-secrets      door codes, passphrases and logins as people share them"
	@echo "make eval-lookalikes        hashes and ids that only look secret"
	@echo "make compare                run the other detectors on the same texts"
	@echo "make bench-prompts          the latency the prompt adapter adds, by prompt size"
	@echo
	@echo "make leakcheck              send synthetic telemetry through qedact, then search the backend for its PHI"
	@echo "make leakcheck-prompts      the same for chat requests and the pretend provider"
	@echo "make leakcheck-clickhouse   the same for rows and a throwaway ClickHouse"
	@echo "make crashcheck             kill qedact again and again, then check that its disk queue lost nothing"
	@echo "make leakcheck-flag, ...    each check in flag mode, where it must find leaks"

build:
	$(NICE) $(BAZEL) build //...

check:
	$(NICE) $(BAZEL) test //...

test: check

build-eval:
	$(NICE) $(BAZEL) build //tools/eval:eval //tools/eval:make_corpus
	./bazel-bin/tools/eval/make_corpus --secrets >/dev/null

eval: build-eval
	$(NICE) ./scripts/eval.sh test --compare tools/eval/baseline-test.json

$(NAMED_EVALS): eval-%: build-eval
	$(NICE) ./scripts/eval.sh $*-test --compare tools/eval/baseline-$*-test.json

eval-quick: build-eval
	$(NICE) ./scripts/eval.sh $(QUICK_SPLIT) --sample $(QUICK_TEXTS)

image:
	$(NICE) ./scripts/build-image.sh

up:
	docker compose up -d

down:
	docker compose down

$(SCRIPT_TARGETS):
	$(NICE) ./scripts/$@.sh

$(FLAG_LEAK_CHECKS): %-flag:
	@if QEDACT_MODE=flag $(NICE) ./scripts/$*.sh; then echo "$* passed in flag mode, so it can't see leaks"; exit 1; fi
	@echo "$* failed in flag mode, as it should"
	$(if $(filter $*,$(COMPOSE_LEAK_CHECKS)),docker compose up -d --wait qedact >/dev/null)

verify: check eval $(NAMED_EVALS) image $(foreach name,$(LEAK_CHECKS),$(name) $(name)-flag) crashcheck

models:
	./scripts/fetch-models.sh

train:
	./scripts/train-model.sh

release: verify
	$(NICE) ./scripts/release.sh "$(VERSION)"

publish-release:
	./scripts/publish-release.sh "$(VERSION)"
