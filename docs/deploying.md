# Deploying the web app to GitHub Pages

The app is plain static files plus one WebAssembly module, so GitHub Pages can serve it. Pages gives an HTTPS address, which the microphone needs on any device that is not `localhost`. See [BACKLOG.md](../BACKLOG.md) TP-17 and TP-18.

## How it works

`.github/workflows/pages.yml` runs on a push to `main` that touches `web/`, `crates/`, the manifests, the Makefile or the build script (not on docs-only pushes), and by hand from the Actions tab. It:

1. installs the `wasm-bindgen` command-line tool, at the version in `Cargo.lock` (read from the lock file, so the two cannot drift apart);
2. runs `cargo test --workspace` and `make test-web`, so a broken build is never published;
3. runs `scripts/build-pages.sh`, which builds the wasm package and copies `web/` into `_site/`, without the developer-only `web/test/`;
4. uploads `_site/` and deploys it.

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

## What is not tested

- **The deploy step has not succeeded yet.** The first run, on the push that added the workflow, passed every build step on GitHub's runner (the `wasm-bindgen` install, `cargo test`, `make test-web`, the site build and the upload) and then failed at `actions/deploy-pages` with a 404, because Pages was not enabled. That is the one-time setup above. Once it is enabled, re-run the workflow.
- The runner needed nothing beyond what `ubuntu-latest` already has (`rustup`, Node, `make`, `curl`); the install step worked first time.
- Nothing has been tried on Android or iOS. See TP-18 for what to record.
