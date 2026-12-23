#!/usr/bin/env bash
# Publikasikan situs (folder `site/` di `development`) ke branch `gh-pages`.
#
# `gh-pages` hanya berisi hasil salinan `site/` plus `.nojekyll`, tanpa riwayat
# kode. GitHub Pages diatur sekali: Settings → Pages → Deploy from a branch →
# `gh-pages` / root.
#
# Pemakaian (working tree bersih):
#   scripts/deploy-site.sh          # commit lokal di gh-pages
#   git push origin gh-pages        # setelah diperiksa
set -euo pipefail

BRANCH=${BRANCH:-gh-pages}
root=$(git rev-parse --show-toplevel)
cd "$root"
if [ -n "$(git status --porcelain --untracked-files=no -- site)" ]; then
  echo "Perubahan di site/ belum di-commit." >&2
  exit 1
fi
src=$(git rev-parse --short HEAD)

wt=$(mktemp -d)
trap 'git worktree remove --force "$wt" >/dev/null 2>&1 || true' EXIT
if git show-ref -q --verify "refs/heads/$BRANCH"; then
  git worktree add -q "$wt" "$BRANCH"
elif git ls-remote -q --exit-code --heads origin "$BRANCH" >/dev/null 2>&1; then
  git fetch -q origin "$BRANCH:$BRANCH"
  git worktree add -q "$wt" "$BRANCH"
else
  git worktree add -q --orphan -b "$BRANCH" "$wt"
fi

cd "$wt"
git rm -r -q --ignore-unmatch -- . >/dev/null
git -C "$root" archive HEAD site | tar -x --strip-components=1 -C "$wt"
touch .nojekyll
git add -A
if git diff --cached --quiet; then
  echo "Situs tidak berubah."
  exit 0
fi
git commit -q -m "situs dari development $src"
echo "$BRANCH siap: $(git log --oneline -1)"
echo "Periksa lalu: git push origin $BRANCH"
