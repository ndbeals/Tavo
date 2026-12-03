## graphify

This project has a knowledge graph at graphify-out/ with god nodes, community structure, and cross-file relationships.

Rules:
- When graphify-out/graph.json exists, run `graphify query "<question>"` before your first grep, search or source-file read for a codebase question, and put this rule in every subagent prompt that explores code. Read raw files only for lines the graph or an earlier read already located. Use `graphify path "<A>" "<B>"` for relationships and `graphify explain "<concept>"` for focused concepts. When the answer is under a Markdown heading, `graphify section "<heading>"` prints that section's text, so the .md need not be opened. These return a scoped subgraph, usually much smaller than GRAPH_REPORT.md or raw grep output.
- If graphify-out/wiki/index.md exists, use it for broad navigation instead of raw source browsing.
- Read graphify-out/GRAPH_REPORT.md only for broad architecture review or when query/path/explain do not surface enough context.
- After modifying code, run `graphify update .` to keep the graph current (AST-only, no API cost).
- A committed graphify-out/graph.json is rewritten whole on every build, so a large diff to it in a pull request is expected. Do not flag it as churn or suggest skipping the graph rebuild or its hooks.

## Mouse safety rules (G502 LIGHTSPEED)

These apply to every command, script and test that talks to the mouse or its receiver.

- **Never send anything to the firmware-update features** (DFU, HID++ feature IDs `0x00C2` and `0x00D0`). They can brick the mouse.
- **Onboard-profile writes (feature `0x8100`) go to flash**, which wears out after a limited number of writes. Prefer host-mode commands while testing, and never run flash writes in a loop.
- **Only one program talks to the mouse at a time.** Quit G HUB fully (tray icon and `lghub_agent.exe`) before running our code, or it will overwrite our changes.

## Designing UI with Stitch

The app's window is designed in Google Stitch through the `stitch` MCP server (user-level). Read
the `stitch-project` skill before any Stitch call: it covers where designs live (`.stitch/`), how
the MCP behaves and the privacy rules (prompts and uploads go to Google, so use made-up sample data
only). The other Stitch skills in `.claude/skills/` come from `google-labs-code/stitch-skills`
(versions in `skills-lock.json`). Stitch's HTML is a reference only: the window is built by hand.
