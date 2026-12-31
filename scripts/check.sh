#!/usr/bin/env bash
# CI local: formatação, lint e testes do workspace inteiro (docs/08-convencoes.md), mais os
# arquivos gerados da janela (tema, ícones) e os catálogos de tradução.
# Os testes que usam o Secret Service real ficam de fora; rode-os com:
#   cargo test -p zync-core -- --ignored
set -euo pipefail
cd "$(dirname "$0")/.."

python3 scripts/gen-theme.py --check
python3 scripts/extract-icons.py --check
python3 scripts/i18n.py check
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
