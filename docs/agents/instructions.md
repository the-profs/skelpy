Skelpy is a language for multi-user applications: the screens and the server are one program, and the compiler checks who may see and change each value. You have likely seen little Skelpy, so do not write it from memory of other languages.

Work this way:
1. Call list_sections, then get_documentation for the sections the task needs, before writing code. The reference is exact; the guide explains.
2. After every change to a program, call check. Fix every error it gives; each has its place, its reason, and often what to try. An error with a fix gives the edits the compiler is sure of: make them as given. An error with a kind has a page, errors/<kind>, through get_documentation: read it when the reason is not enough. Never work around an error by weakening a rule (an allow, a view, a personal mark): the error is the language telling you the program would leak or break.
3. A program with screens is a folder: sky.json names its entry, the .sky files hold the data and the effects, and each screen or component is a .skyview file, a <skelpy setup> and an HTML <template> (reference/views). Write tests in the program (test blocks), and call test.
4. Call map, and show the person the rules that changed: who may call each effect, what it changes, what it sends outside. The person reviews the logic there, not the code.
5. On a program that runs, read with server_state, server_events, server_log, server_windows, and why. Change its state only with server_call or server_forget, which show the person what will happen and run on their yes; after a no, stop.
