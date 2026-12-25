---
name: skelpy
description: Write, change, check, and test programs in Skelpy, the language of .sky files, where the screens and the server are one program and the compiler checks who may see and change each value. Use when a task touches a .sky file, sky.json, or a Skelpy program.
metadata:
  skelpy: "{{version}}"
  generated-by: "skelpy agents"
---

# Writing Skelpy

{{rules}}

## The loop

1. Read the sections the task needs: `list_sections`, then `get_documentation` with their ids, such as `reference/crossing` or `guide/personal-data`.
2. Write the change.
3. Check, and make the edits each `fix` gives. Read the page of a mistake you do not understand: `errors/<kind>`. The kinds are {{kinds}}.
4. Run the tests, and add one for what the change does.
5. Give the person the map of what changed in the rules.

Without the MCP server, the same is on the command line: `skelpy check --json`, `skelpy check --fix`, `skelpy explain <kind>`, `skelpy test`, `skelpy map --diff`.

## On a program that runs

The MCP server asks the server that holds the program's log on this machine, or the one `skelpy mcp --remote <url>` names, with the operator's key.

1. Read before you act: `server_events` and `server_log` for what happened, `server_state` for a value or a row as it is now, `why` for the events that made it, `server_status` for what waits to run and why, and how many windows are on each screen. A person's value is never shown to you, and you do not need it.
2. Tell the person what you found, and which change would mend it.
3. A change of the state is a call of an effect the program has, `server_call`, as the operator; `map` says which effect changes what, and who may call it. A person is forgotten with `server_forget`. Each first asks the person, with what it will do; it runs only on their yes, once. Do not call it again after a no.
4. Read again, `server_events` and `server_state`, to see what the call did.
5. When no effect does it, the program changes: write the effect, check, test, and show the map; then `skelpy check <file.sky> --log <file.sky>.log` says whether the new version keeps all the log holds, and `skelpy dev <file.sky> --take-over`, or the built server with `--take-over`, takes the place of the one that runs without stopping it.

Without the MCP server, the same is on the command line, run by the operator: `skelpy status`, `skelpy why`, `skelpy call`, `skelpy forget`.
