"""Check that QML takes its colours, sizes, durations and type weights from Hearth.Design.

    python3 -B tools/design/check.py <directory>...

Tokens, Metrics and Motion alone hold values (docs/design/design-system.md). A size
may be a share or a multiple of another, such as `width / 2`, and 0, 1 and 2 may stand in
a calculation. Alone, 1 is only the width or height of an item that takes a place and
draws nothing. A drawing in units of its own, scaled as a whole, is
in DRAWINGS.
"""

import re
import sys
from pathlib import Path

VALUES = {"Tokens.qml", "Metrics.qml", "Motion.qml"}
DRAWINGS = {"ControllerDrawing.qml"}

SIZE = re.compile(
    r"\b(?:(?:[\w.]*(?:[wW]idth|(?<!line)[hH]eight|[sS]pacing|[rR]adius|[mM]argins?|[pP]adding|[gG]ap)"
    r"|[\w.]*(?:[cC]enterOffset|baselineOffset)|size|pixelSize|pointSize|x|y): *)(?P<value>.*)"
)
SPACER = re.compile(r"(?<![\w.])(?:width|height): *1 *(?:$|[;}])")
DURATION = re.compile(r"\b(?:duration|interval): *(?P<value>.*)")
UNITS = re.compile(r"\d[\d.]* *\* *(?:\w+\.)*metrics\.unit\b|\bmetrics\.unit *\* *\d")
COLOUR = re.compile(
    r"[\"']#[0-9a-fA-F]{3,8}[\"']|\bQt\.(?:rgba|hsla|hsva)\("
    r"|\b(?:\w*[cC]olor|color \w+): .*[\"'](?!transparent[\"'])\w+[\"']"
    r"|\bQt\.(?:alpha|darker|lighter|tint)\([\"']"
)
WEIGHT = re.compile(r"\bfont\.(?:weight|bold):(?! *Tokens\.)")
STRING = re.compile(r"\"[^\"]*\"|'[^']*'")
# A share or a multiple of something, and a count given to a function of a component.
FACTOR = re.compile(r"[*/] *\d[\d.]*|(?<![\d.])\d(?:\.\d+)? *\*|(?<!Math)\.\w+\(\d+\)")
NUMBER = re.compile(r"(?<![\w.])\d+(?:\.\d+)?(?![\w.])")


def numbers(rule: re.Pattern[str], code: str) -> list[float]:
    """The numbers in the value of the property that `rule` finds."""
    return [
        float(number)
        for part in code.split(";")
        if (found := rule.search(part))
        for number in NUMBER.findall(FACTOR.sub("", STRING.sub("", found["value"])))
    ]


def literals(line: str) -> list[str]:
    """The kinds of values that a line of QML writes itself."""
    code = re.sub(r"(?:^|\s)//.*", "", line)
    kinds = []
    if COLOUR.search(code):
        kinds.append("a colour")
    sizes = numbers(SIZE, code)
    lone = bool(sizes) and re.fullmatch(r"[12]", SIZE.search(code)["value"].strip(" ;}"))
    if UNITS.search(code) or any(size not in (0, 1, 2) for size in sizes) or (
        lone and not SPACER.search(code)
    ):
        kinds.append("a size")
    if any(duration != 0 for duration in numbers(DURATION, code)):
        kinds.append("a duration")
    if WEIGHT.search(code):
        kinds.append("a type weight")
    return kinds


# What the rules are for, checked at each run.
REFUSED = [
    'color: "#fff"', 'color: "red"', 'color: Qt.alpha("black", 0.3)', "width: 40",
    "width: wide ? 40 : 20", "width: parent.width - 40", "width: Math.max(300, x)",
    "Layout.preferredWidth: 300", "rowSpacing: 12", "strokeWidth: 3", "topLeftRadius: 8",
    "property real gap: 12", "width: 40 * root.scale", "height: root.a; width: 300",
    'property color ink: "red"', "width: 3 * root.metrics.unit", "x: metrics.unit * 0.5",
    "border.width: 1", "anchors.margins: 1", "duration: a ? 200 : 100", "font.bold: true",
]
ACCEPTED = [
    'color: "transparent"', "color: Tokens.bgBase", "width: 1", "width: parent.width / 2",
    "x: (parent.width - width) / 2", "spacing: root.metrics.space3", "strokeWidth: -1",
    "y: root.metrics.space3 // 12 units", "duration: Tokens.durationFast", "height: 0",
    "width: (width - 2 * metrics.marginX) * 0.28", "lineHeight: 1", "width: tiles.widthOf(3)",
    "font.weight: Tokens.fontWeight", 'text: "40 games"',
]


def main() -> int:
    missed = [line for line in REFUSED if not literals(line)]
    missed += [line for line in ACCEPTED if literals(line)]
    if missed:
        print("the rules are wrong about:", *missed, sep="\n", file=sys.stderr)
        return 2
    files = [
        file
        for directory in sys.argv[1:]
        for file in sorted(Path(directory).rglob("*.qml"))
        if file.name not in VALUES | DRAWINGS
    ]
    if not files:
        print("no QML file to check", file=sys.stderr)
        return 2
    found = [
        f"{file}:{number}: {kind} written as a value: {line.strip()}"
        for file in files
        for number, line in enumerate(file.read_text(encoding="utf-8").splitlines(), 1)
        for kind in literals(line)
    ]
    print("\n".join(found) or f"{len(files)} files take their values from Hearth.Design")
    return int(bool(found))


if __name__ == "__main__":
    sys.exit(main())
