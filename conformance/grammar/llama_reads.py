# The published GBNF grammars, read by llama.cpp's own reader of them, `test-gbnf-validator`, against what the grammar
# of the specification takes of each file of the programs of the conformance suite (reads.py): each file with the GBNF
# of its kind. The path of the validator is the first argument.
import subprocess
import sys
import time
from pathlib import Path

from reads import check, verdicts

GRAMMARS = Path(__file__).resolve().parents[2] / "docs" / "spec" / "grammar"
GBNF = {"module": GRAMMARS / "skelpy.gbnf", "view": GRAMMARS / "view.gbnf", "icon": GRAMMARS / "icon.gbnf"}
BUDGET = 10 * 60
VALID = "Input string is valid according to the grammar."
INVALID = "Input string is invalid according to the grammar."


def main():
    if len(sys.argv) != 2:
        print("usage: llama_reads.py <test-gbnf-validator>")
        return 1
    validator = sys.argv[1]
    items = verdicts()

    def takes(entry, path, text):
        out = subprocess.run([validator, str(GBNF[entry]), path], capture_output=True, text=True, encoding="utf-8", errors="replace").stdout
        # Any other answer, such as a grammar it cannot read, is no verdict, and stops the check.
        if out.startswith(VALID):
            return True
        if out.startswith(INVALID):
            return False
        raise SystemExit(f"{path}: test-gbnf-validator did not say whether it takes it:\n{out}")

    return check("llama.cpp", items, takes, time.time(), BUDGET)


if __name__ == "__main__":
    sys.exit(main())
