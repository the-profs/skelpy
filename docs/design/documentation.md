# Documentation

Status: built, on main and not released yet, step D7 of the [foundation roadmap](../foundation-roadmap.md). How it is used is in the [reference](../reference.md#the-pages-of-a-program).

`skelpy doc` makes the pages of a program or a package from what its files say already. There is nothing to add to a program for it, and nothing on a page that a person keeps beside the code by hand.

A page that is written apart from the code is right on the day it is written. The code goes on, and the page still says who may call an effect that now asks for more. So each thing on a page has one source, and it is the one that runs or that the compiler checks:

| What a page says | Where it is read |
| --- | --- |
| What a declaration is for | The comment just above it |
| How it is written | Its signature |
| Who may use it, what it refuses, what changes it, where it is shown, who sees each field | What `skelpy map` works out |
| How it is used | The tests that name it |

## A comment is the documentation

`// The size of a stone.` just above `export pure size_of` is what the page of `size_of` says.

Other languages have a second kind of comment for it, `///` or `/** */`. Then a file has two, the one that is published and the one that is not, and each writer chooses. A comment above a declaration already says what it is for, to whoever reads the file; the page shows it to whoever does not. A comment in a body, or one with a blank line after it, says how something is done, and stays in the file.

- **A file has a comment too:** its first, when it stands by itself or over the imports. One that stands on the first declaration is that declaration's. The rule is of the lines and not of the words, so moving a comment is the only way to change what it is of.
- **It is read as it is written.** What is read of Markdown is what comments hold already: paragraphs, lists, `code`, links, and lines of code. There is no heading, no table, and no HTML: a text that is a page by itself is a file of its own, and a tag in a comment is shown and not run.
- **A name in it is a link.** `` `cuts.cut` `` in a comment is found as the file's own code finds it, through its imports, and leads to its page. One of a module that has no such name, and a tag or a field that the kind before it does not hold, is said, with its place, whenever the pages are made: a comment is the one part of a file that the compiler does not hold, and a name that is gone is the part of it that can be checked.

## An example is a test

A page shows the shortest test that names a declaration, whole. An example that nobody runs is wrong after the first change, and a language that ran the examples of its comments would have tests in two places, one of them inside a text. Here they are where the tests are, and to add an example is to write a test. When a declaration has none, its page shows none, which says something too.

## What a package gives

The pages of a program are for those who write it, so they show everything. The pages of a package are for those who use it: what its files export, how its kinds have interfaces, and each record, enum, and interface that those are written with, exported or not, since a program holds values of it. It is what [`skelpy publish`](../reference.md#files) holds to its version. What a package keeps to itself is not there, nor are its files under `internal`: a declaration that is written in one of those and given by another, with `export import`, is on the page of the one that gives it, by the name it has there, and so is each fact that names it.

A program's pages show the packages it uses in the same way, at the version it uses. So nobody looks for the pages of another version on a site: they are made from the files in `packages/`.

`--check` asks that everything exported has a comment. It is a flag and no rule of the language, since a program of one person has nobody to tell.

## The pages

Each is one file of HTML that needs nothing else, no script, no font, and no address of another site. It opens from a disk, from an archive, and from any server, it is printed as it is, and there is nothing in it to keep safe or up to date. What a script would add, a search, the page of every name does with the search a browser has.

A file that `skelpy doc` did not make is never written over or taken away: each page says what made it and of which program, and a folder that holds another `index.html`, or the pages of another program, stops the command before it writes any. In the folder of the program itself, the pages of a file that is there no more are of what the program was called before, and give way. A page that would say the same is not written, so what watches the folder, or a commit of it, sees only what changed.

## A name in what the compiler knows

What is known of a declaration is the text of `skelpy map`, and a page makes links of the names in it. That text says names among words, and a word may be the name of something too: `window` in `run by: a window or skelpy call`, a parameter, a word of a query of SQL, or of a sentence that a `reject` says. A link that leads to the wrong page is worse than none, so a word is a link only where the text is known to say a name: at the start of an item of a list, after what says so, as `through view`, or, in a condition, when the file itself may write that name.

## For an agent

`doc` is a tool of [`skelpy mcp`](ai.md) too. An agent reads a package it has never seen, or a program of forty files, as a line for each declaration, and then the one it needs, with its signature, its rules, and a test that uses it, in place of the files.
