# The published Lark grammar, read by Lark itself, against what the grammar of the specification takes: for each file
# of the programs of the conformance suite, `bun scripts/grammar.ts verdicts` says its rule and whether the grammar
# takes it, on standard input, and Lark must say the same. Lark reads a character at a time, as the grammar is written,
# and is slow at it, so it reads the files outside the harvest, every file the grammar refuses, and one harvested file
# in three, on every processor. Exits 1 when they disagree on a file, and says which.
# It is not named lark.py, which Python would import in Lark's place.
import os
import sys
import time
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

from lark import Lark
from lark.exceptions import LarkError

GRAMMAR = Path(__file__).resolve().parents[2] / "docs" / "spec" / "grammar" / "skelpy.lark"
parser = None


def start():
    global parser
    # The forest of what it read is enough to say that it read it: no tree is chosen of it, which would cost more.
    parser = Lark(GRAMMAR.read_text(encoding="utf-8"), start=["module", "view", "icon"], parser="earley", lexer="dynamic", ambiguity="forest")


def read(item):
    entry, verdict, path = item
    # Read as it is, with its line endings, as the grammar reads it.
    with open(path, encoding="utf-8", newline="") as file:
        text = file.read()
    began = time.time()
    try:
        parser.parse(text, start=entry)
        takes = True
    except LarkError:
        takes = False
    return path, verdict == "takes", takes, len(text), time.time() - began


def chosen(lines):
    harvested = 0
    for line in lines:
        entry, verdict, path = line.rstrip("\n").split("\t", 2)
        if "/harvest/" in path.replace("\\", "/") and verdict == "takes":
            harvested += 1
            if harvested % 3 != 1:
                continue
        yield entry, verdict, path


if __name__ == "__main__":
    items = list(chosen(sys.stdin))
    if not items:
        print("no file was given")
        sys.exit(1)
    began = time.time()
    wrong = []
    characters = 0
    with ProcessPoolExecutor(max_workers=os.cpu_count(), initializer=start) as pool:
        for path, grammar, lark, size, spent in pool.map(read, items, chunksize=8):
            characters += size
            print(f"{spent:6.2f} s  {size:6} characters  {path}", flush=True)
            if grammar != lark:
                wrong.append(f"{path}: the grammar {'takes' if grammar else 'refuses'} it, and Lark {'takes' if lark else 'refuses'} it")
    for line in wrong:
        print(line)
    print(f"{len(items)} files, {characters} characters, in {time.time() - began:.0f} s")
    sys.exit(1 if wrong else 0)
