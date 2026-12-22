DEV_PIN ?= taskset -c 8-31 nice -n 10
DEV_TOOLCHAIN ?= 1.99.1
DEV := ./bazel-bin/tools/dev/dev
DEV_QUERY := $(DEV_PIN) $(BAZEL) query --noshow_progress
DEV_RULES := _library rule|_binary rule
DEV_GRAPH := $(DEV_QUERY) 'kind("$(DEV_RULES)", deps(//...))' --output=streamed_jsonproto 2>/dev/null
DEV_WITHOUT_GENERATED := grep -v -e '\.tests$$' -e '_harness' -e '^@rattle//library/'

.PHONY: dev-tool rust-project crates lint deps rdeps

dev-tool:
	@$(DEV_PIN) $(BAZEL) build --noshow_progress //tools/dev:dev 2>/dev/null || $(DEV_PIN) $(BAZEL) build //tools/dev:dev

rust-project: dev-tool
	@$(DEV_GRAPH) | $(DEV) rust-project "$$(rustup run $(DEV_TOOLCHAIN) rustc --print sysroot)" . > rust-project.json
	@echo "wrote rust-project.json; rust-analyzer reads it when it starts"

crates: dev-tool
	@$(DEV_GRAPH) | $(DEV) crates .

lint: dev-tool
	@git ls-files -z '*.rs' '*.rt' '*.antt' | grep -z -v '^third_party/' | xargs -0 $(DEV) lint

deps: DEV_NEIGHBORS = deps($(TARGET), 1)
rdeps: DEV_NEIGHBORS = rdeps(//..., $(TARGET), 1)
deps rdeps:
	@test -n "$(TARGET)" || { echo "make $@ TARGET=//core/findings"; exit 2; }
	@$(DEV_QUERY) 'kind("$(DEV_RULES)", $(DEV_NEIGHBORS)) except $(TARGET)' 2>/dev/null | $(DEV_WITHOUT_GENERATED)
