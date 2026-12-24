#!/usr/bin/env bash
# Bawa perubahan dari `development` ke `main` tanpa file internal.
#
# `main` dikonsumsi publik: hanya kode, packaging, README, LICENSE, panduan
# pengguna, panduan rilis paket, screenshot, dan sumber situs (site/,
# dipublikasikan workflow Pages saat main di-push). Dokumen milestone,
# keputusan, spec, checklist, aturan AI (CLAUDE.md, .claude/), dan skrip ini
# hanya ada di `development`.
#
# Pemakaian (dari checkout mana pun, working tree bersih):
#   scripts/sync-main.sh            # merge development -> main, commit lokal
#   git push origin main            # setelah diperiksa
set -euo pipefail

SRC=${SRC:-development}
DST=${DST:-main}

# Path di `docs/` yang boleh ada di main; selain itu dibuang.
KEEP_DOCS=(
  docs/10-panduan-pengguna.md
  docs/21-rilis-paket.md
  docs/screenshots
)
# Path internal di luar `docs/`.
INTERNAL=(CLAUDE.md .claude scripts)

root=$(git rev-parse --show-toplevel)
cd "$root"
if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
  echo "Working tree belum bersih; commit atau stash dulu." >&2
  exit 1
fi

wt=$(mktemp -d)
trap 'git worktree remove --force "$wt" >/dev/null 2>&1 || true' EXIT
git worktree add -q "$wt" "$DST"
cd "$wt"

# Konflik modify/delete pada file internal wajar dan diselesaikan di bawah.
git merge --no-ff --no-commit "$SRC" -m "chore: sinkron dari $SRC" >/dev/null 2>&1 || true

strip() {
  local p keep k
  for p in "${INTERNAL[@]}"; do
    git rm -r -q --cached --ignore-unmatch -- "$p"
    rm -rf -- "$p"
  done
  while IFS= read -r -d '' p; do
    keep=0
    for k in "${KEEP_DOCS[@]}"; do
      case "$p" in "$k" | "$k"/*) keep=1 ;; esac
    done
    if [ "$keep" = 0 ]; then
      git rm -q --cached --ignore-unmatch -- "$p"
      rm -f -- "$p"
    fi
  done < <(git ls-files -z -- docs; git diff --name-only -z --diff-filter=U -- docs)
}
strip

if [ -n "$(git diff --name-only --diff-filter=U)" ]; then
  echo "Masih ada konflik di file publik; selesaikan di $wt lalu commit:" >&2
  git diff --name-only --diff-filter=U >&2
  trap - EXIT
  exit 1
fi

# Pesan eksplisit: `--no-edit` ikut menyalin daftar "Conflicts" ke pesan.
git commit -q -m "chore: sinkron dari $SRC" || true
echo "main siap: $(git log --oneline -1)"
echo "Periksa lalu: git push origin $DST"
