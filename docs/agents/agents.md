This folder holds a Skelpy program (skelpy {{version}}). Skelpy is new, and you have likely seen little of it: do not write it from what other languages do.

- Before you read or change a `.sky` or a `.skyview` file, read the skill `skelpy`, in `.agents/skills/skelpy/SKILL.md`: what is unlike other languages, and how to work.
- After every change, check: the MCP tool `check`, or `skelpy check --json`. Never make a mistake go away by weakening a rule: an `allow`, a view, a `personal` mark, a `secret`.
- Move a declaration or a module with the MCP tool `move`, or `skelpy move`, never by cutting and pasting: it rewrites what names it, and keeps the log readable.
- Run the tests, and show the person what changed in the rules, not the code: `test` and `map` with `diff_from`, or `skelpy test` and `skelpy map --diff <old>`.
- A program that runs is read through its server, never by opening its log, and changed only by an effect it has, on the person's yes.
