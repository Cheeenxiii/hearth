"""Checks that QML takes its colours, sizes and durations from Hearth.Design.

    python3 -B tools/design/check.py <directory>...

Tokens, Metrics and Motion alone hold values (docs/design/design-system.md). Zero is
allowed everywhere, as are the shares of a size, such as `width / 2`, and the single
pixel of an item that only takes a place.
"""

import re
import sys
from pathlib import Path

VALUES = {"Tokens.qml", "Metrics.qml", "Motion.qml"}

NUMBER = r"-?(?!0+(?:\.0+)?\b)\d+(?:\.\d+)?"
MORE_THAN_ONE = rf"(?!1 *(?:$|[;}}])){NUMBER}"
SIZES = (
    r"(?:implicit)?(?:[wW]idth|[hH]eight)|x|y|radius|spacing|padding|size|pixelSize"
    r"|(?:left|right|top|bottom)?(?:[mM]argins?|[pP]adding)"
    r"|(?:horizontal|vertical)CenterOffset|baselineOffset"
)
RULES = [
    ("a colour", re.compile(r"[\"']#[0-9a-fA-F]{3,8}[\"']|\bQt\.(?:rgba|hsla|hsva)\(")),
    ("a size", re.compile(rf"(?:^|[\s{{;.])(?:{SIZES}): *{MORE_THAN_ONE} *(?:$|[;}}])")),
    ("a size", re.compile(rf"\b{NUMBER} *\* *(?:\w+\.)*metrics\.unit\b")),
    ("a size", re.compile(rf"\bmetrics\.unit *\* *{NUMBER}")),
    ("a duration", re.compile(rf"\b(?:duration|interval): *{NUMBER}")),
    ("a type weight", re.compile(r"\bfont\.(?:weight|bold):(?! *Tokens\.)")),
]


def literals(path: Path) -> list[str]:
    found = []
    text = path.read_text(encoding="utf-8")
    for number, line in enumerate(text.splitlines(), 1):
        code = re.sub(r"(?:^|\s)//.*", "", line)
        found += [
            f"{path}:{number}: {kind} written as a value: {line.strip()}"
            for kind, rule in RULES
            if rule.search(code)
        ]
    return found


def main() -> int:
    files = [
        file
        for directory in sys.argv[1:]
        for file in sorted(Path(directory).rglob("*.qml"))
        if file.name not in VALUES
    ]
    if not files:
        print("no QML file to check", file=sys.stderr)
        return 2
    found = [line for file in files for line in literals(file)]
    print("\n".join(found) or f"{len(files)} files take their values from Hearth.Design")
    return int(bool(found))


if __name__ == "__main__":
    sys.exit(main())
