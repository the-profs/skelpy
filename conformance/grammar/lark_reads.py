# The published Lark grammar, read by Lark itself, against what the grammar of the specification takes: for each file
# of the programs of the conformance suite, `bun scripts/grammar.ts verdicts` says its rule and whether the grammar
# takes it, on standard input, and Lark must say the same. Lark reads a character at a time, as the grammar is written,
# and is slow at it: it reads the files from the smallest, and says how long each took, until it has read them all or
# its time is up. Exits 1 when Lark and the grammar disagree on a file, or when its time is up, and says why.
# It is not named lark.py, which Python would import in Lark's place.
import sys
import time
from pathlib import Path

from lark import Lark
from lark.exceptions import LarkError

GRAMMAR = Path(__file__).resolve().parents[2] / "docs" / "spec" / "grammar" / "skelpy.lark"
BUDGET = 20 * 60


def main():
    items = []
    for line in sys.stdin:
        entry, verdict, path = line.rstrip("\n").split("\t", 2)
        # Read as it is, with its line endings, as the grammar reads it.
        with open(path, encoding="utf-8", newline="") as file:
            items.append((entry, verdict == "takes", path, file.read()))
    if not items:
        print("no file was given")
        return 1
    items.sort(key=lambda item: len(item[3]))
    began = time.time()
    # The forest of what it read is enough to say that it read it: no tree is chosen of it, which would cost more.
    parser = Lark(GRAMMAR.read_text(encoding="utf-8"), start=["module", "view", "icon"], parser="earley", lexer="dynamic", ambiguity="forest")
    print(f"the grammar, made in {time.time() - began:.1f} s", flush=True)
    wrong = 0
    read = 0
    for entry, grammar, path, text in items:
        if time.time() - began > BUDGET:
            print(f"the time is up after {read} files of {len(items)}")
            return 1
        start = time.time()
        try:
            parser.parse(text, start=entry)
            lark = True
        except LarkError:
            lark = False
        read += 1
        print(f"{time.time() - start:7.2f} s {len(text):6} characters {path}", flush=True)
        if grammar != lark:
            wrong += 1
            print(f"{path}: the grammar {'takes' if grammar else 'refuses'} it, and Lark {'takes' if lark else 'refuses'} it", flush=True)
    print(f"{read} files in {time.time() - began:.0f} s")
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main())
