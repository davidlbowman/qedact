DEV_PIN ?= taskset -c 8-31 nice -n 10
DEV_TOOLCHAIN ?= 1.99.1
DEV := ./bazel-bin/tools/dev/dev
DEV_CRATES_QUERY := kind("_library rule|_binary rule", deps(//...))

.PHONY: dev-tool rust-project crates lint deps rdeps

dev-tool:
	@$(DEV_PIN) $(BAZEL) build --noshow_progress //tools/dev:dev 2>/dev/null || $(DEV_PIN) $(BAZEL) build //tools/dev:dev

rust-project: dev-tool
	@$(DEV_PIN) $(BAZEL) query --noshow_progress '$(DEV_CRATES_QUERY)' --output=streamed_jsonproto 2>/dev/null \
		| $(DEV) rust-project "$$(rustup run $(DEV_TOOLCHAIN) rustc --print sysroot)" . > rust-project.json
	@echo "wrote rust-project.json; rust-analyzer reads it when it starts"

crates: dev-tool
	@$(DEV_PIN) $(BAZEL) query --noshow_progress '$(DEV_CRATES_QUERY)' --output=streamed_jsonproto 2>/dev/null | $(DEV) crates .

lint: dev-tool
	@git ls-files -z '*.rs' '*.rt' '*.antt' | grep -z -v '^third_party/' | xargs -0 $(DEV) lint

deps:
	@test -n "$(TARGET)" || { echo "make deps TARGET=//core/findings"; exit 2; }
	@$(DEV_PIN) $(BAZEL) query --noshow_progress 'kind("_library rule|_binary rule", deps($(TARGET), 1)) except $(TARGET)' 2>/dev/null | grep -v -e '\.tests$$' -e '_harness' -e '^@rattle//library/'

rdeps:
	@test -n "$(TARGET)" || { echo "make rdeps TARGET=//libs/json"; exit 2; }
	@$(DEV_PIN) $(BAZEL) query --noshow_progress 'kind("_library rule|_binary rule", rdeps(//..., $(TARGET), 1)) except $(TARGET)' 2>/dev/null | grep -v -e '\.tests$$' -e '_harness' -e '^@rattle//library/'
