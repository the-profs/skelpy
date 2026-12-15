# The published Lark grammar, read by Lark itself, against what the grammar of the specification takes of each file of
# the programs of the conformance suite (reads.py): a change of the grammar that makes Lark slow fails here too.
# It is not named lark.py, which Python would import in Lark's place.
import sys
import time
from pathlib import Path

from lark import Lark
from lark.exceptions import LarkError

from reads import check, verdicts

GRAMMAR = Path(__file__).resolve().parents[2] / "docs" / "spec" / "grammar" / "skelpy.lark"
BUDGET = 5 * 60


def main():
    items = verdicts()
    began = time.time()
    # The forest of what it read is enough to say that it read it: no tree is chosen of it, which would cost more.
    parser = Lark(GRAMMAR.read_text(encoding="utf-8"), start=["module", "view", "icon"], parser="earley", lexer="dynamic", ambiguity="forest")
    print(f"the grammar, made in {time.time() - began:.1f} s", flush=True)

    def takes(entry, path, text):
        try:
            parser.parse(text, start=entry)
            return True
        except LarkError:
            return False

    return check("Lark", items, takes, began, BUDGET)


if __name__ == "__main__":
    sys.exit(main())
