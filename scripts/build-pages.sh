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

# Check the inputs first, before anything is built or written: a bad stamp must
# not leave a half-written _site behind. Only characters that are safe inside an
# HTML attribute, a sed replacement and a JavaScript string are allowed.
version=$(grep -m1 '^version = ' Cargo.toml | cut -d'"' -f2)
if ! [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+([-+.][0-9A-Za-z.-]+)?$ ]]; then
  echo "error: could not read a version like 0.2.0 from Cargo.toml (got '${version}')" >&2
  exit 1
fi
if ! [[ "$stamp" =~ ^[0-9A-Za-z._-]+$ ]]; then
  echo "error: the build stamp '${stamp}' has characters that are not safe in the page" >&2
  exit 1
fi
built=$(date -u +%Y-%m-%d)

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

# Stamp the About dialog with the version (from Cargo.toml), the build and the
# date. The repository's index.html keeps these attributes empty on purpose, and
# the app then says "development build" instead of guessing.
sed -i -E "s|data-version=\"\"|data-version=\"${version} (build ${stamp})\"|; s|data-built=\"\"|data-built=\"${built} UTC\"|" _site/index.html
if ! grep -q "data-version=\"${version} (build ${stamp})\"" _site/index.html \
  || ! grep -q "data-built=\"${built} UTC\"" _site/index.html; then
  echo "error: could not stamp the About dialog in _site/index.html" >&2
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
