#!/usr/bin/env bash
# Builds the static site that GitHub Pages serves, into ./_site.
#
# Used by .github/workflows/pages.yml, and safe to run by hand to see exactly
# what would be published. Needs the wasm32 target, `wasm-bindgen` on PATH at
# the version in Cargo.lock, and make. Linux (it uses GNU sed).
#
# Usage: scripts/build-pages.sh [STAMP]
#   STAMP names this build in the service worker cache. Defaults to the short
#   commit hash.
set -euo pipefail
cd "$(dirname "$0")/.."

stamp="${1:-$(git rev-parse --short HEAD)}"

make web-pkg

rm -rf _site
mkdir _site
cp -R web/. _site/
# The browser test is for developers, not for users.
rm -rf _site/test

# The service worker serves cached files first. If the cache name never changed,
# people who had opened the app once would keep the old version after a deploy.
# So every build gets its own name. The repository's sw.js is left alone.
sed -i -E "s|const CACHE_NAME = \"[^\"]*\";|const CACHE_NAME = \"truepitch-${stamp}\";|" _site/sw.js
if ! grep -q "truepitch-${stamp}" _site/sw.js; then
  echo "error: could not set the cache name in _site/sw.js" >&2
  exit 1
fi

# cache.addAll() fails the whole service worker install if one file is missing,
# which would silently turn offline use off. Check the list against the files.
missing=0
for f in $(sed -n '/PRECACHE_URLS = \[/,/\];/p' _site/sw.js | grep -o '"\./[^"]*"' | tr -d '"'); do
  [ "$f" = "./" ] && continue
  if [ ! -e "_site/${f#./}" ]; then
    echo "error: the service worker precaches ${f}, but it is not in _site" >&2
    missing=1
  fi
done
[ "$missing" = 0 ]

echo "built _site (service worker cache: truepitch-${stamp})"
