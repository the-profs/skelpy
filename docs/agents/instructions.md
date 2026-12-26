Skelpy is a language for multi-user applications: the screens and the server are one program, and the compiler checks who may see and change each value. You have likely seen little Skelpy, so do not write it from memory of other languages.

Work this way:
1. Call get_documentation for `skill`, once: what is unlike other languages, and how to work. Then list_sections, and get_documentation for the sections the task needs, before writing code. The reference is exact; the guide explains. Call doc for what the program, or a package it uses, declares.
2. After every change to a program, call check. Mend every mistake: `fix` makes the edits the compiler is sure of, and errors/<kind>, through get_documentation, is the page of a mistake whose reason is not enough. Never work around one by weakening a rule (an allow, a view, a personal mark): the mistake is the language telling you the program would leak or break.
3. Move a declaration or a module to another file with move, never by hand: it rewrites every file that names it, and keeps the log readable.
4. Write tests in the program, and call test; with `simulate` when effects send messages, or run by the clock.
5. Call map, and show the person the rules that changed: who may call each effect, what it changes, what it sends outside. The person reviews the logic there, not the code.
6. On a program that runs, read with server_state, server_events, server_log, server_status, and why. Change its state only with server_call or server_forget, which show the person what will happen and run on their yes; after a no, stop.
