// Checks that index.html and app.js agree, and that the About dialog is left
// unstamped in the repository. Needs no build. Run with `node --test web/test/page.test.mjs`.

import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";

const html = await readFile(new URL("../index.html", import.meta.url), "utf8");
const js = await readFile(new URL("../app.js", import.meta.url), "utf8");

const idsInHtml = new Set([...html.matchAll(/\sid="([^"]+)"/g)].map((m) => m[1]));
const idsUsedByJs = [...js.matchAll(/getElementById\("([^"]+)"\)/g)].map((m) => m[1]);

test("every element app.js looks up by id exists in index.html", () => {
  assert.ok(idsUsedByJs.length > 20, `found only ${idsUsedByJs.length} lookups; is the pattern stale?`);
  const missing = idsUsedByJs.filter((id) => !idsInHtml.has(id));
  assert.deepEqual(missing, []);
});

test("no id appears twice in index.html", () => {
  const all = [...html.matchAll(/\sid="([^"]+)"/g)].map((m) => m[1]);
  assert.equal(all.length, idsInHtml.size);
});

test("the About dialog is unstamped in the repository and has the facts it shows", () => {
  const dialog = html.match(/<dialog\b[^>]*>/)?.[0] ?? "";
  // scripts/build-pages.sh replaces exactly these two empty attributes.
  assert.ok(dialog.includes('data-version=""'), dialog);
  assert.ok(dialog.includes('data-built=""'), dialog);
  assert.ok(dialog.includes('id="about-dialog"'), dialog);
  assert.ok(html.includes('id="about-version"') && html.includes('id="about-built"'));
  assert.match(html, />tiuin<\/a>/);
});

test("the About button has an accessible name", () => {
  const button = html.match(/<button\b[^>]*id="about-btn"[^>]*>/)?.[0] ?? "";
  assert.match(button, /aria-label="About TruePitch"/);
});

test("the Close button takes the focus when the dialog opens, not the link", () => {
  assert.match(html, /<button class="primary-btn" type="submit" autofocus>Close<\/button>/);
});
