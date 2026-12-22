#!/usr/bin/env bash
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
site=${NVIM_SITE:-${XDG_DATA_HOME:-$HOME/.local/share}/nvim/site}
config=${NVIM_CONFIG:-${XDG_CONFIG_HOME:-$HOME/.config}/nvim}
cache=${XDG_CACHE_HOME:-$HOME/.cache}/qedact
bin=${BIN_DIR:-$HOME/.local/bin}

nvim_treesitter_pinned_rust_revision=77a3747266f4d621d0757825e6b11edcbf991ca5

mkdir -p "$site/parser" "$site/queries/rattle" "$site/queries/antt" "$cache" "$config/lua/plugins" "$bin"

if [ ! -d "$cache/tree-sitter-rust" ]; then
  git clone -q --filter=blob:none https://github.com/tree-sitter/tree-sitter-rust.git "$cache/tree-sitter-rust"
fi
git -C "$cache/tree-sitter-rust" checkout -q "$nvim_treesitter_pinned_rust_revision"

echo "Building the Rattle parser"
grammar=$repo/tools/editors/tree-sitter-rattle
mkdir -p "$grammar/src"
sed 's/tree_sitter_rust_/tree_sitter_rattle_/g' "$cache/tree-sitter-rust/src/scanner.c" > "$grammar/src/scanner.c"
(cd "$grammar" && TREE_SITTER_RUST=$cache/tree-sitter-rust tree-sitter generate 2>&1 | grep -v 'both a supertype and inlined' || true)
(cd "$grammar" && tree-sitter build -o "$site/parser/rattle.so")
cp "$grammar"/queries/*.scm "$site/queries/rattle/"

echo "Building the AnTT parser"
git -C "$repo" submodule update --init third_party/rattle
antt_grammar_copy_outside_submodule=$cache/antt-grammar
rm -rf "$antt_grammar_copy_outside_submodule"
mkdir -p "$antt_grammar_copy_outside_submodule/editors" "$antt_grammar_copy_outside_submodule/tools"
cp -r "$repo/third_party/rattle/antt/editors/tree-sitter" "$antt_grammar_copy_outside_submodule/editors/"
cp -r "$repo/third_party/rattle/antt/tools/words" "$antt_grammar_copy_outside_submodule/tools/"
(cd "$antt_grammar_copy_outside_submodule/editors/tree-sitter" && tree-sitter generate && tree-sitter build -o "$site/parser/antt.so")
cp "$antt_grammar_copy_outside_submodule/editors/tree-sitter/queries/highlights.scm" "$site/queries/antt/"

antt=$repo/third_party/rattle/rattle/build/cargo/release/antt
if [ -x "$antt" ]; then
  ln -sf "$antt" "$bin/antt"
  echo "Linked $bin/antt"
else
  echo "No antt yet: run scripts/build-rattle.sh, then this again, for the language server"
fi

ln -sf "$repo/tools/editors/nvim/rattle.lua" "$config/lua/plugins/rattle.lua"
echo "Linked $config/lua/plugins/rattle.lua. Restart Neovim."
