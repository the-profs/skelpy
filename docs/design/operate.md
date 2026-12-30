# An agent on a running server

Status: built, on main and not released yet. For [roadmap](../roadmap.md) 6.3 (AI5 in the [research](../research.md)). The choices below were made with the owner on 14 December 2026: `skelpy mcp` reaches a running server on the same machine with the token of its log's lock, and on another with an operator's key, as `skelpy call --remote` does; an agent reads the state, the events, `why`, the server's log, and the windows, and never a person's value in clear; and it changes the state only by calling an effect as the operator or by `forget`, each confirmed by a person, through the protocol's request for input, before it runs.

## Why

`skelpy mcp` today reads a program and its log on disk: it checks, tests, maps, and says why a value is what it is. An operator who asks an agent why a booking was refused on the server that runs, or to give back a seat a bug took, has to copy what the server holds into the conversation, or run `skelpy call` by hand. The server already has a route for the operator, `/operator`, which `skelpy call`, `forget`, and `copy` use, on this machine with a token only the log's user can read and from another with a key the operator gives. This milestone puts that route behind the agent's tools, with the same keys, so the agent reads the live state, and asks a person before it changes it.

## Reaching the server

The agent names a program, as for the other tools. When a server holds that program's log on this machine, the tool reads the lock, which says its port and its token, and asks the server. A server on another machine is named by its address, `skelpy mcp --remote https://shop.example`, and each request is signed with the operator's key from `SKELPY_OPERATOR_KEY` and `SKELPY_OPERATOR_KEY_ID`, which the server finds in its `sky.operator.json`, as for `skelpy call --remote`. The signature covers what is asked and its arguments, its time, and a word used once, so a request caught on the way opens nothing else and is not taken again. No server, no tool of this milestone: the tools that read a log on disk stay as they are.

## What an agent reads

- `server_state`: a stored value, `stock`, or a row, `orders[<id>]`, as it is now.
- `server_events`: the last events, or those after a number: each its number, its time, the effect, who called it by the short form of their `Id`, and the names it changed. A server that hosts several nodes, as one on several cores does, keeps a log for each, which numbers its own events: an event then says its node, the last events are those of them all in the order of their times, and the events after a number are asked of one node ([the cores of a server](domains.md#the-cores-of-a-server)).
- `why`, which answers from the running server when there is one, and else from the log on disk, as today.
- `server_log`: the last lines of the server's log, as a refused call or a system that does not answer.
- `server_status`: how the server goes, as `skelpy status` says it: since when it runs, how many windows are open on each screen, and how many on another node, what waits to run and why it did not, and what is not set. Of a server that hosts several nodes it is one answer: the events of them all and of each, and what waits with the node it waits on.

A person's value is never sent to the agent in clear: in a value, a row, or an event it is said as `a person's value`, as `skelpy why` says it, and a value the program declassifies is shown as it is published. `skelpy person` stays a command the operator runs.

## What an agent changes

Two tools change the state: `server_call`, an effect called as the operator, with its arguments, in an organisation when the program has them; and `server_forget`, a person forgotten. Each runs only once a person has said yes:

1. The agent calls the tool. The server is asked nothing yet. The tool answers with a request for input of the protocol (MCP revision 2026-07-28, `InputRequiredResult` with an `elicitation/create` of form mode), whose message says what will happen, in the words of `skelpy map`: the effect, its arguments, who may call it, and what it changes, schedules, and writes; or the person a forget clears. The form asks one thing, a yes.
2. The client shows it to the person, who accepts, declines, or cancels. The client sends the call again with the answer and the state the tool gave, unchanged.
3. The tool checks the state, which it signed with a key of its own process: the same tool, the same arguments, not older than five minutes, and not used before. A yes runs the call, on the server, and says its outcome; a no says it was declined and runs nothing.

A client that does not say it can ask the person for input, in form mode, is refused when it calls a tool that changes the state, and nothing runs; a client of an earlier revision of the protocol is refused too. The tools are listed to every client all the same: in the revision of 2026-07-28 a list does not vary with the client, and a client may keep it and share it, so a list that left them out for one client would be wrong for another. A question about a program that changed between the question and the answer is asked again, since the person said yes to what they were shown. The confirmation is as good as the client that shows it: the server cannot see who pressed yes. The operator's key, or the token on this machine, is what lets the call in; the person's yes is what lets the agent use it.

## What is built, in order

1. The reads: the route of the server that answers them, on this machine and signed from another; `server_state`, `server_events`, `server_log`, `server_status`, and `why` from the running server; a person's value never in clear. Built: a read is asked on `/operator` as `{ "read", "args" }`, and a stamp signs `read:<name>` and its arguments, a name no effect can have.
2. The changes: `server_call` and `server_forget`, confirmed through the request for input, with the state signed, short-lived, and used once; no change for a client that cannot ask. Built: `crates/skelpy/src/confirm.rs` signs and takes the state; `skelpy call`, `skelpy forget`, and the agent send the call through one request to the operator's route (`askOperator`), and read its arguments the same way (`operatorCall`).
3. The skill and `AGENTS.md` that `skelpy agents` writes, saying how to work on a running program; and a client in the tests that answers the requests for input, yes and no. Built: the rules of `AGENTS.md` and the skill say it, with a part of the skill of its own, and the server's instructions a step of their own; a test drives a `skelpy mcp` process as a client does, with a no and then a yes.
