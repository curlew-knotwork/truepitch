# Reviewer prompts

Two prompt files for an LLM that reviews code and reports findings without editing anything. They are checklists written as concrete checks, for example "flag a function over about 40 lines" and "flag a promise with no test that would fail if it broke".

| File | For | Scope |
|---|---|---|
| [rust-reviewer.md](rust-reviewer.md) | A Rust crate | General: module design notes, documented `Err` cases, named structs instead of tuples, named constants, small functions, honest comments, claims backed by tests. |
| [web-js-reviewer.md](web-js-reviewer.md) | Browser JavaScript, HTML, CSS | **Written for an offline audio PWA.** It includes `AudioWorklet` and service-worker rules, so trim those before using it on an ordinary web app. |

Both say that a repository's own rules (`AGENTS.md`, a lint table, a spec) win over the prompt, and that the reviewer reads them first.

## Status: version 0

- **Used by hand.** During the review pass, the agent used the Rust checklist as its own guide. The review's findings came from reading the code and running it, so it cannot be shown that the prompt files produced any particular finding.
- **Loads in Claude Code.** With the files in `~/.claude/agents/`, `claude agents` lists both as user agents, so Claude Code accepts them.
- **Not run as subagents.** Neither has been run as a subagent against this repository, so their behaviour is untested.
- **Untuned.** They have not been tried on code you already know to be good or bad. Do that before trusting them.

## Using them

**Claude Code.** Copy a file into `.claude/agents/` in a project (shared with the team through git) or `~/.claude/agents/` (all your projects). Only `name` and `description` are required in the frontmatter; the file also sets `tools: Read, Grep, Glob, Bash`. Claude Code picks up changes within a few seconds, per its [subagent documentation](https://code.claude.com/docs/en/sub-agents). Then ask for a review of a crate, and it can delegate to the matching agent.

**Any other assistant.** Strip the frontmatter and paste the body as the system prompt or as a rules file. The text assumes the assistant can read files and run the project's tests. If it cannot, drop the "run the tests first" step and ask it to say what it could not check.

## Trying them out properly

1. Pick a crate with known problems and one you consider clean.
2. Run the reviewer on both. Count findings that are real, findings that are taste, and problems it missed.
3. Change the prompt where it misses or nags. Keep checks concrete. "Flag a tuple of three or more values" works better than "prefer good types".
4. Write down what you changed and why, so the next person can follow.
