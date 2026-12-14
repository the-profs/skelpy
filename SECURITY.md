# Security

Skelpy is early. The [latest release](https://github.com/the-profs/skelpy/releases/latest) is what is supported, and this repository may be ahead of it. Do not put production secrets in it. The programs under `projects/` say in their `sky.json` that they are given security updates until 31 December 2027, which their security reports (`skelpy security`) copy.

If you believe a program can be made to reveal a `secret`, a field a view does not list, a person's value to anyone but that person, another window's own values, or one organisation's rows to another, or be given the `Id` of a person who is not them, report it privately.

Use [GitHub private vulnerability reporting](https://github.com/the-profs/skelpy/security/advisories/new) for this repository. Please do not open a public issue for an unfixed vulnerability.

Include a `.sky` program that shows the problem, and the version or commit you ran.
