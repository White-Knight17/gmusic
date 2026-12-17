#!/usr/bin/env bash
# Valida que los enlaces relativos de los Markdown del repo resuelven.
# Corre contra el disco (los archivos trackeados existen en el worktree).
# Uso: bash scripts/check-docs-links.sh [archivos...]
#   Sin argumentos: valida todos los .md trackeados.
# Exit 0 = todo bien; exit 1 = hay enlaces rotos.
set -euo pipefail

cd "$(dirname "$0")/.."

if [ $# -eq 0 ]; then
  set -- $(git ls-files '*.md')
fi

python3 - "$@" <<'PY'
import pathlib, re, sys

root = pathlib.Path('.').resolve()
bad = 0
checked = 0

for arg in sys.argv[1:]:
    f = pathlib.Path(arg)
    if not f.exists():
        continue
    checked += 1
    for m in re.finditer(r'\[[^\]]*\]\(([^)\s]+)', f.read_text(encoding='utf-8')):
        target = m.group(1).split('#')[0]
        if not target or '://' in target or target.startswith('mailto:'):
            continue
        p = (root / target.lstrip('/')) if target.startswith('/') else (f.parent / target)
        if not p.resolve().exists():
            print(f'{f}: enlace roto -> {target}')
            bad = 1

print(f'check-docs-links: {checked} archivos, {"OK" if not bad else "HAY ENLACES ROTOS"}')
sys.exit(bad)
PY