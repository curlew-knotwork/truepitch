# Working with LLMs on this repository

An account of how LLM-assisted work was done here, written for developers deciding how far to trust it and for coding agents about to do it. It describes what happened, not what is ideal. Where the evidence is thin it says so.

## What this is, and what it is not

- **What:** most of the commits after `v0.1.0` (a review, refactor, test and documentation pass, then the fit-quality check and the lower search limit) were done by an LLM coding agent working with the maintainer in an editor, with a person approving each direction and deciding every open question. One of them, `72616e3` (a README accuracy edit), was made outside that session. The repository was set up for this from the start: `AGENTS.md`, `CLAUDE.md` and a ticketed `BACKLOG.md` exist because an LLM would be reading them.
- **Not recorded:** git history does not mark which commits were assisted. There are no `Co-authored-by` trailers. Do not infer authorship from this page.
- **Not a result:** this is one project, one agent and one maintainer. It shows habits that caught mistakes here. It does not show that the code is correct, or that the habits work everywhere.

## What made the work checkable

None of it is clever. Each piece turns an LLM's confident prose into something a command can confirm or refute.

1. **A contract the agent must read first.** [AGENTS.md](../AGENTS.md) fixes crate boundaries, lints and numeric types. [CLAUDE.md](../CLAUDE.md) limits scope: one ticket at a time, about 250 changed lines, and stop to ask before adding a public API, a dependency or behaviour the spec does not cover.
2. **Three commands as the definition of done:** `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, and the wasm32 check. A change is not finished until all three pass and the output is reported, not summarised from memory.
3. **A spec that describes the code.** [SPEC.md](../SPEC.md) was rewritten to match the code as built, with measured numbers. A reader, human or LLM, can then compare prose with behaviour.
4. **Strict lints that make shortcuts fail to compile:** `unwrap`, `expect`, `panic`, indexing and `todo` are denied. An agent cannot hide an error path behind `.unwrap()`.
5. **Tests that count things.** `zero_alloc.rs` installs a counting allocator, so "no allocation" is a number that must be 0.
6. **Questions put to the human as decisions.** Before the refactor, three choices went to the maintainer: follow the spec or the code on HPS weighting, which accuracy figure to state, and whether to change public API. The answers shaped `SPEC.md` (commit `35b97b9`) and the API changes (`4b47e46`, `07c518e`).

## The loop that worked

1. Read the contract and the code under change. Quote it; do not recall it.
2. Make one small, behaviour-preserving change.
3. Run the three commands. Fix the cause of any failure; do not weaken the test.
4. **Prove a new test can fail.** Break the code it guards, watch the test fail, restore the code, confirm the file is byte-identical (see the helper below).
5. For refactors, compare before and after on real output. The alias-guard and `B`-fit refactors were checked by running a 42-frame noise sweep and an accuracy table before and after, and diffing the results.
6. Commit with a message that says why, and what was and was not verified.

## Mistakes the agent made, and what caught them

These are real. The "caught by" column is the point: in each case a check found it, not the agent's own confidence.

| Mistake | Caught by |
|---|---|
| The first zero-allocation tests passed even with the alias fix switched off. | A deliberate mutation: disable the fix, expect failure. The tests were strengthened until F2 read 174.7 Hz and F1 87.4 Hz without it. |
| A doc comment said the alias guard covered only notes under 100 Hz. The code has no such limit. | Running a 42-frame sweep across 82 to 440 Hz. A test now pins the behaviour above 100 Hz. |
| The agent reported `parse_pitch_token` as inconsistent. It was not. | Re-reading the code against the claim. The report was withdrawn. |
| A Hann-window contradiction was blamed on the README. It was inside `SPEC.md` (section 2.5 versus 5.1). | Opening the spec lines. The code is periodic; the spec now says so. |
| A scale evaluated just below an octave returned degree 12 of 12, not degree 0. | Writing the spec rule for degrees, then probing values around 880 Hz. It was a real bug. Two tests now fail on the old code. |
| The agent expected white noise to give "no pitch". It gave a confident reading in 19 of 40 frames. | Running the Node test against the compiled wasm. Fixed in TP-11 (see the next two rows). |
| The first limit for the fit-quality check (0.004) was chosen from one synthetic set and approved. A second, larger run at both sample rates showed it refusing clean 41 Hz notes. | Re-running the golden comparison and slicing it by the app's own settings, which the first set had not covered. The limit became 0.008 and the maintainer approved the change. |
| Two synthetic signal sets disagreed: a noiseless 41 Hz note scored 0.0016 in one and 0.0042 in the other. The cause is unknown. | Not resolved. It is why the limit has a margin, and it is listed under the check's open questions in `SPEC.md` section 4.2. |
| Test data was wrong twice: a pentatonic scale with no period line, and an expected scale degree of 5 where the answer is 8. | Running the tests. The code was right and the expectations were fixed. |
| Clippy rejected the expansion of `#[wasm_bindgen]` on an enum (`float_cmp`). | Running clippy on the wasm32 target, not just the host. |
| A journal paper was credited to "N. H. Fletcher". The author is Harvey Fletcher. | Checking the DOI against Crossref. |
| A Wikipedia article was described as explaining cent-to-ratio conversion. The agent could not confirm that. | Fetching the page; the description was reworded. |
| An early answer listed competing tools without searching for them. | The agent flagged it as unverified later. The later check confirmed one tool, and the rest are still unchecked. |

Two patterns repeat. The agent was most wrong about things it had not opened: a comment, a spec line, a web page. And a test that passes proves little until it has been seen to fail.

## If you are reviewing an LLM-written change

- **Ask which command shows it.** A claim with no command behind it is a guess. "Tests pass" should come with the output.
- **Look for the test that would have failed.** If no test fails when the change is reverted, the change is untested, however many tests exist.
- **Distrust tolerances.** In DSP tests they should come from bin spacing or rounding, not from whatever made the test pass.
- **Read the comments the change touched.** Stale comments were the most common defect here.
- **Check the numbers.** Figures in docs should come from a script you can re-run.
- **Check citations at the source.** Titles, authors and what a page says are easy to get subtly wrong.
- **Watch for scope creep.** An unasked public API, a new dependency or a drive-by rewrite is a flag. `CLAUDE.md` exists to stop these.
- **Read the "not verified" part.** Good reports have one. A report with none is suspect.

## If you are an LLM agent about to work here

1. Read `AGENTS.md`, `CLAUDE.md`, then `SPEC.md`, before editing. Read the actual definitions you will call; do not recall them.
2. Work on one ticket from `BACKLOG.md`. Stop and ask before adding a public API, a dependency, or behaviour the spec does not cover.
3. Write the failing test first. Then make the smallest change that passes.
4. Run the three commands, plus `make test-web` for `web/` or the wasm boundary. Report the exact result. If a command prints nothing, run it again; do not assume success.
5. Mutate the code your test guards and confirm the test fails. Restore the file and confirm with `git diff`.
6. If you change behaviour, update `SPEC.md` in the same commit, and re-measure any numbers it quotes.
7. State what you did not verify. In this repo that is usually the browser, the microphone, the service worker and real recordings.
8. Do not edit generated or ignored output (`web/pkg/`, `target/`, `*.wav`).

## A safe way to run a mutation check

This restores the file even if you interrupt it. It is a tidier version of the one-off scripts used for the checks in the table above; the example below was run against this repository. Save it as `mutate.sh`:

```bash
#!/usr/bin/env bash
# Usage: ./mutate.sh FILE 'exact old text' 'new text' -- COMMAND...
# Applies one edit, runs COMMAND, then always puts FILE back.
set -u
file=$1; old=$2; new=$3; shift 4
backup=$(mktemp)
cp "$file" "$backup"
trap 'cp "$backup" "$file"; rm -f "$backup"' EXIT
python3 - "$file" "$old" "$new" <<'PY' || exit 2
import sys
path, old, new = sys.argv[1:4]
text = open(path).read()
if text.count(old) != 1:
    sys.exit(f"expected exactly one match, found {text.count(old)}")
open(path, "w").write(text.replace(old, new))
PY
"$@"
```

Example. Undo the degree fix and expect two failures:

```bash
./mutate.sh crates/truepitch-core/src/scala.rs \
  'for (idx, &ratio) in steps.iter().enumerate() {' \
  'for (idx, &ratio) in self.ratios.iter().enumerate() {' \
  -- cargo test -p truepitch-core --lib scala
git diff --stat   # must print nothing
```

On this repository that run fails `a_pitch_just_flat_of_the_octave_is_degree_zero_not_degree_twelve` and `degree_is_always_below_the_note_count`, and leaves no diff. A pattern that matches zero or several places is refused and changes nothing.

## What the evidence does not show

- It does not show the code is free of bugs. The browser app has been tried by hand on one Ubuntu machine and one Android phone only (see `TESTING.md`), and the fit-quality check (TP-11) was tuned on synthetic noise only.
- It does not compare against work done without an LLM. There is no baseline here for speed or defect rate.
- It covers one agent, one maintainer and one small project.
- The accuracy figures come from synthetic strings. Real instruments and rooms are mostly unmeasured.
