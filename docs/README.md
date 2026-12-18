# Developer documentation

For people, and LLM coding agents, who are going to change this code. If you only want to use the tuner, read the [README](../README.md). For the vocabulary (cents, partials, inharmonicity), read [BACKGROUND.md](../BACKGROUND.md).

These pages describe the repository at version 0.2.0, which is the code after the `v0.1.0` release and has not been tagged yet. If a page here disagrees with the code or with [SPEC.md](../SPEC.md), the code and the spec win. Please fix the page.

| Page | Read it when |
|---|---|
| [architecture.md](architecture.md) | You are about to change code. It has the map, the path one audio frame takes, the decisions and why they were made, and the invariants to keep. |
| [deploying.md](deploying.md) | You want to publish the app to GitHub Pages, or understand the workflow and the per-build cache name. |
| [working-with-llms.md](working-with-llms.md) | You want to know how LLM-assisted work was done here, what went wrong, which checks caught it, and what to do before you send a change. |
| [reviewers/](reviewers/README.md) | You want the two review prompts used as checklists, and how to try them in Claude Code or any other assistant. |

## Where the rules live

| File | What it holds |
|---|---|
| [AGENTS.md](../AGENTS.md) | The engineering contract: crate boundaries, the three gates, lint rules, zero-allocation, numeric types, collaboration guardrails. |
| [CLAUDE.md](../CLAUDE.md) | Execution rules for an agent: read first, work one ticket, ask before public APIs or dependencies, about 250 changed lines per ticket. |
| [SPEC.md](../SPEC.md) | What the code does, including measured accuracy. |
| [BACKLOG.md](../BACKLOG.md) | What is done and what is open (TP-10 to TP-19). |
| [TESTING.md](../TESTING.md) | Where each test lives, how to use a real recording, and the log of hand tests with real instruments. |

The three checks every code change must pass:

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo check -p truepitch-wasm --target wasm32-unknown-unknown
```

Run `make test-web` as well when you touch `web/` or the wasm boundary.
