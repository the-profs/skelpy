# The published Lark grammar, read by Lark itself, against what the grammar of the specification takes: for each file
# of the programs of the conformance suite, `bun scripts/grammar.ts verdicts` says its rule and whether the grammar
# takes it, on standard input, and Lark must say the same. Exits 1 at the first file they disagree on, and says which.
# It is not named lark.py, which Python would import in Lark's place.
import sys
from pathlib import Path

from lark import Lark
from lark.exceptions import LarkError

grammar = Path(__file__).resolve().parents[2] / "docs" / "spec" / "grammar" / "skelpy.lark"
parser = Lark(grammar.read_text(encoding="utf-8"), start=["module", "view", "icon"], parser="earley", lexer="dynamic")

count = 0
for line in sys.stdin:
    entry, verdict, path = line.rstrip("\n").split("\t", 2)
    # Read as it is, with its line endings, as the grammar reads it.
    with open(path, encoding="utf-8", newline="") as file:
        text = file.read()
    try:
        parser.parse(text, start=entry)
        takes = True
    except LarkError:
        takes = False
    if takes != (verdict == "takes"):
        print(f"{path}: the grammar {'takes' if verdict == 'takes' else 'refuses'} it, and Lark {'takes' if takes else 'refuses'} it")
        sys.exit(1)
    count += 1
if count == 0:
    print("no file was given")
    sys.exit(1)
print(f"{count} files, read by Lark as the grammar reads them")
