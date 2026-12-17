# What the checks of the published grammars share: the files of the programs of the conformance suite, each with its
# rule and whether the grammar of the specification takes it, as `cargo run -p skelpy-grammar -- verdicts` says on
# standard input, read by another reader from the smallest, which must say the same of each in its time.
import sys
import time


def verdicts():
    items = []
    for line in sys.stdin:
        entry, verdict, path = line.rstrip("\n").split("\t", 2)
        # Read as it is, with its line endings, as the grammar reads it.
        with open(path, encoding="utf-8", newline="") as file:
            items.append((entry, verdict == "takes", path, file.read()))
    items.sort(key=lambda item: len(item[3]))
    return items


# `takes(entry, path, text)` says whether the reader takes a file. Says how long each took; 1 when the reader and the
# grammar disagree on a file, or when the reader has not read them all in `budget` seconds from `began`.
def check(reader, items, takes, began, budget):
    if not items:
        print("no file was given")
        return 1
    wrong = 0
    read = 0
    for entry, grammar, path, text in items:
        if time.time() - began > budget:
            print(f"the time is up after {read} files of {len(items)}")
            return 1
        start = time.time()
        theirs = takes(entry, path, text)
        read += 1
        print(f"{time.time() - start:7.2f} s {len(text):6} characters {path}", flush=True)
        if grammar != theirs:
            wrong += 1
            print(f"{path}: the grammar {'takes' if grammar else 'refuses'} it, and {reader} {'takes' if theirs else 'refuses'} it", flush=True)
    print(f"{read} files in {time.time() - began:.0f} s")
    return 1 if wrong else 0
