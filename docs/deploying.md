# Deploying the web app to GitHub Pages

The app is plain static files plus one WebAssembly module, so GitHub Pages can serve it. Pages gives an HTTPS address, which the microphone needs on any device that is not `localhost`. See [BACKLOG.md](../BACKLOG.md) TP-17 and TP-18.

## How it works

`.github/workflows/pages.yml` runs on a push to `main` that touches `web/`, `crates/`, the manifests, the Makefile or the build script (not on docs-only pushes), and by hand from the Actions tab. It:

1. installs the `wasm-bindgen` command-line tool, at the version in `Cargo.lock` (read from the lock file, so the two cannot drift apart);
2. runs `cargo test --workspace` and `make test-web`, so a broken build is never published;
3. runs `scripts/build-pages.sh`, which builds the wasm package and copies `web/` into `_site/`, without the developer-only `web/test/`;
4. uploads `_site/` and deploys it.

Besides the copy, the build script stamps the **About** dialog in `_site/index.html` with the version (read from `Cargo.toml`), the build (the same short commit hash as the cache name) and the build date in UTC. `web/index.html` keeps those two attributes empty on purpose, so a plain checkout shows "development build". The script checks the version and the stamp against a strict pattern *before* it builds anything, because they are written into HTML, and it fails if the stamp did not land.

The site appears at `https://<owner>.github.io/<repo>/`. The app uses only relative URLs, so the `/<repo>/` prefix needs no special handling. The build script checks every file the service worker precaches exists in the output, because a missing one makes the service worker fail to install and offline use silently stops working.

## The cache name

The service worker serves cached files first, so after a deploy anyone who had opened the app would keep the old version unless the cache name changes. The build script rewrites `CACHE_NAME` in the **published copy** of `sw.js` to `truepitch-<short commit hash>`. The repository's `web/sw.js` is not touched, and still carries its own name for local development. On `localhost` the worker goes to the network first, so it never needs a bump there.

## One-time setup (the repository owner)

Pages must be switched on once. In the repository, open **Settings, Pages**, and under **Build and deployment** set **Source** to **GitHub Actions**. Or from a terminal:

```bash
gh api -X POST repos/<owner>/<repo>/pages -f build_type=workflow
```

Then push to `main`, or run the workflow by hand, and watch the **Actions** tab. The deploy step prints the address.

Enabling Pages publishes the app, and the repository is public, so anyone with the link can open it. The app sends no audio anywhere, and its only network requests are for its own files.

## Trying the build without GitHub

```bash
scripts/build-pages.sh localtest      # builds ./_site (git-ignored)
```

To see it under the same `/truepitch/` prefix Pages uses, serve a folder that contains a link to `_site` named `truepitch`, for example `python3 -m http.server 8123 --bind 127.0.0.1`, and open `http://127.0.0.1:8123/truepitch/`.

## Using it from a phone or tablet

Open the address in Chrome on Android or Safari on iPhone or iPad and press **Start Tuner**. To install it, use Chrome's menu, then **Install app** on Android, or Safari's Share sheet, then **Add to Home Screen** on iOS. Both steps are untested. Chrome's install prompt also expects 192 and 512 pixel PNG icons, which the manifest does not have yet (TP-16), so on Android you may get **Add to Home screen** instead of **Install app**.

## Verified on the live site

The live address is <https://tiuin.github.io/truepitch/>. The account was renamed from `curlew-knotwork` to `tiuin` after the first deploy, and GitHub Pages did not redirect: the old address `curlew-knotwork.github.io/truepitch/` now returns 404, so any phone bookmark or installed copy made from it needs replacing. The checks below were made at the old address, on the first successful deploy (commit `cf9fa6c`); the same build is served at the new one, and the checks were repeated there (see the end of this section). A scripted headless Chrome 159 run checked:

- Every file the app needs returns 200 over HTTPS with the right type, including `pkg/truepitch_wasm_bg.wasm` as `application/wasm`. The developer-only `test/boundary.test.mjs` returns 404, as intended.
- The published service worker's cache was named `truepitch-fb6f08b` (the commit it was built from; that commit is now `cf9fa6c` after the history rewrite). It registered, activated and cached the app.
- With a fake microphone playing a synthetic 110 Hz string (`B` = 4e-4, 8 partials), pressing **Start Tuner** produced: status **Tracking**, note **A2**, +0.5 cents, f0 110.03 Hz, `B` 3.82e-4, 8 partials, 48000 Hz. The worklet, the wasm and the analysis all ran from the live site.
- With the network switched off in the browser (DevTools emulation) the page reloaded and tuned again, with the **Offline** badge showing. A page without a working service worker cannot load with the network off. Unlike `localhost`, where the worker asks the network first, `github.io` takes the cache-first path, so this does exercise the cache.
- No console errors or warnings.

This is a headless browser with a fake microphone and a synthetic signal. It is not a real microphone, a real instrument, a phone or Safari.

After the rename, the same script was run against `https://tiuin.github.io/truepitch/` (same build, `cf9fa6c`) and gave the same readings: Tracking, A2, +0.5 cents, f0 110.03 Hz, `B` 3.82e-4, 8 partials; the reload with the network off worked; no console errors. The files returned the same types, the wasm as `application/wasm`.

On build `63152ec`, the first with the About dialog, the live site was checked again: the dialog showed `0.2.0 (build 63152ec)` and the build date, opened from the i button and closed with Escape, the Close button and a tap outside it at five screen sizes, and the tuner and offline reload gave the same readings as before. Same limits as above: a headless browser, not a phone.

**History.** The first run (the push that added the workflow) passed every build step but failed at `actions/deploy-pages` with a 404, because Pages was not yet enabled. After Pages was enabled the next run deployed.

## What is not tested

- The runner needed nothing beyond what `ubuntu-latest` already has (`rustup`, Node, `make`, `curl`); the install step worked first time.
- The live copy has had one hand test: Chrome on a OnePlus 11 5G (Android), a GCEA ukulele, reported as working, with few details recorded (`TESTING.md`). Nothing has been tried on iOS, on a tablet, or with a guitar or bass on a phone. See TP-18 for what to record. Offline was emulated by the browser; switching a real device to airplane mode is still worth doing.
