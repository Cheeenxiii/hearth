"""Check docs/design/navigation.toml against the schema and invariants of navigation.md#navigation-graph.

    python3 -B tools/navigation/check.py docs/design/navigation.toml [--doc docs/design/navigation.md]

The conditions and the values of `back`, `entry.fresh` and `entry.return` are read from the tables of navigation.md
(DOC_TABLES). The list families of the `on` key (ROW_FAMILIES) are compared with the document, by invariant 13. Every
other set is a hand copy of navigation.md#schema that is not compared: the keys, the other enums, VERSION, IMPLIES and
the hint labels. The invariants are numbered as in navigation.md#invariants. Exits with status 1 on any error.
"""

import argparse
import itertools
import re
import sys
import tomllib
from pathlib import Path

# Schema (navigation.md#schema).
TOP = {"meta", "global_event", "node"}
META_IDS = {"root", "start", "home_menu", "playing"}
META_ID_LISTS = {"writes"}
META = {"version", "sections"} | META_IDS | META_ID_LISTS
VERSION = 15
GLOBAL = {"event", "phases", "when", "target", "over", "closes_layers", "effect"}
GLOBAL_REQUIRED = {"event", "phases"}
NODE = {"id", "kind", "template", "phase", "flow", "step", "trigger", "event", "spec", "entry", "back",
        "back_reason", "back_hint", "back_inner", "home", "menu", "menu_else", "home_reason", "menu_hint", "editing",
        "ended_by_events", "slots", "ends_with_game", "admits", "action"}
NODE_REQUIRED = {"id", "kind", "spec", "entry", "back", "menu"}  # and `home` in the shell phase: invariant 6
OVERLAY = {"id", "kind", "template", "phase", "trigger", "event", "spec", "entry", "action"}
OVERLAY_REQUIRED = {"id", "kind", "spec", "entry", "trigger", "event"}
ENTRY = {"fresh", "return"}
ACTION = {"button", "on", "when", "target", "effect", "request", "hint", "hint_in", "clears_stack", "closes_layers",
          "on_return"}
ACTION_REQUIRED = {"button", "hint"}

KIND = {"screen", "layer", "step", "overlay"}
TEMPLATE = {f"T{i}" for i in range(1, 8)} | {"boot", "recovery", "plymouth", "layer", "none"}
PHASE = {"shell", "first-boot", "installer", "boot", "sleep", "failure", "shutdown"}
EVENT_PHASES = {"shell", "first-boot", "installer"}
TRIGGER = {"action", "event"}
FLOW_RETURN = {"opener", "current-value"}
REQUEST = {"sleep", "power-off", "restart", "reset"}
HOME = {"clear", "resume", "launch", "none"}
MENU = {"open", "close", "close-all", "replace", "none"}
MENU_ELSE = {"open"}
BUTTONS = {"A", "Y", "option", "L1", "R1", "L2", "R2", "left-right", "up-down"}
ON_KINDS = {"game", "tile", "slot", "button", "entry", "row"}
NAMELESS = {"game", "slot"}
ROW_ROLES = {"value", "toggle", "section", "field", "choice"}
ROW_FAMILIES = {"controller", "drive", "game", "save", "language", "region", "city", "component", "size", "output",
                "device-with-display", "keyboard", "gamepad", "audio-device"}
LABEL = re.compile(r"^[A-Z]")
TARGET_KEYWORDS = {"pop", "flow-opener", "pop-layers"}
FIRST_INCOMPLETE = "first-incomplete-step:"
FIXED = "fixed:"
HINT_IN = {"header"}
OVER = {"current", "home-menu-if-playing"}
GAME_OPEN = {"game-open", "game-paused", "game-suspended", "other-game-suspended", "playing"}
IMPLIES = {"drive-with-games": {"drive-mounted"}}
NAME = re.compile(r"^[a-z0-9]+(-[a-z0-9]+)*$")

# The values that navigation.md lists in a table, by the line that introduces the table.
DOC_TABLES = {"when": "Conditions, the values of `when`", "fresh": "Focus rules. Values of `entry.fresh`",
              "return": "Values of `entry.return`", "back": "Values of `back`"}

# Types of the keys (invariant 13), by name: a key absent here is a string.
IS = {
    "a string": lambda v: type(v) is str,
    "a number": lambda v: type(v) is int,
    "true": lambda v: v is True,
    "a list of strings": lambda v: type(v) is list and all(type(x) is str for x in v),
    "a string or a list of strings": lambda v: type(v) is str or IS["a list of strings"](v),
    "a table": lambda v: type(v) is dict,
    "a list of tables": lambda v: type(v) is list and all(type(x) is dict for x in v),
}
TYPES = {"meta": "a table", "global_event": "a list of tables", "node": "a list of tables",
         "entry": "a table", "action": "a list of tables", "version": "a number", "step": "a number",
         "editing": "true", "ended_by_events": "true", "slots": "true", "ends_with_game": "true",
         "clears_stack": "true", "closes_layers": "true", "on_return": "true",
         "phases": "a list of strings", "admits": "a list of strings",
         "phase": "a string or a list of strings", "sections": "a list of strings",
         **{k: "a list of strings" for k in META_ID_LISTS}}

# Hints by role (navigation.md#hints-by-role): the labels A may read on a focused element, by its `on`
# value or its kind, where the label does not follow the element's state; a button reads its own label or
# "Open". Where the label follows the element's state, the condition that names the state, the pairs of
# labels (state off, state on), and whether every node names the state (a controller row has a state only
# where a node names it); the hints of a field being edited.
TOGGLE_VERBS = {"Turn on": "Turn off", "Include": "Exclude", "Add to favourites": "Remove from favourites"}
STATE_HINTS = {"game": ("game-suspended", {"Play": "Resume"}, True),
               "row:toggle": ("toggled-on", TOGGLE_VERBS, True),
               "row:controller": ("focused-row-confirmed", {"Check": "Choose"}, False)}
ROLE_HINTS = {"tile": {"Open"}, "entry": {"Choose"}, "row": {"Choose"}, "row:field": {"Edit"}}
EDITING_HINTS = {"A": "Keep", "up-down": "Adjust"}
EDITING_BACK_HINT = "Cancel"


class Errors(list):
    def add(self, where, message):
        line = f"{where}: {message}"
        if line not in self:
            self.append(line)


def doc_values(md):
    """The names of the first column of each table of DOC_TABLES; `fixed:<element>` is a pattern, not a value."""
    values = {}
    for key, intro in DOC_TABLES.items():
        table = re.search(re.escape(intro) + r"[^\n]*\n\n((?:\|[^\n]*\n)+)", md)
        rows = table.group(1).splitlines()[2:] if table else []
        values[key] = {name for row in rows for name in re.findall(r"`([^`]+)`", row.split("|")[1])}
    values["fresh"].discard(FIXED + "<element>")
    return values


def phases(n):
    p = n.get("phase", "shell")
    return [p] if isinstance(p, str) else p


def is_event(a):
    return a["button"].startswith("event:")


def pop_to_ids(target):
    return target[len("pop-to:"):].split("|") if target.startswith("pop-to:") else None


def atoms(when):
    return [] if not when else [(c.removeprefix("not "), not c.startswith("not ")) for c in when.split(", ")]


def holds(when, facts):
    """True or False when the facts decide the condition, None when they do not."""
    result = True
    for atom, wanted in atoms(when):
        if atom not in facts:
            result = None
        elif facts[atom] != wanted:
            return False
    return result


def is_overlay(n):
    return n["kind"] == "overlay"


def is_return_time(a):
    return a.get("on_return") is True


def holds_input(n):
    """The node sends a power request, so B, HOME and the quick menu do nothing while it is pending."""
    return any("request" in a for a in n.get("action", []))


def back_exceptions(nodes):
    """The nodes whose B does nothing, always or under a condition (navigation.md#exceptions-to-b)."""
    return {i for i, n in nodes.items() if n.get("back") == "none" or holds_input(n)}


def home_exceptions(nodes):
    """The nodes of the shell phase where a press of HOME does not simply go home: it resumes the game, tells a
    launch to stay behind home, does nothing, or is held (navigation.md#exceptions-to-home)."""
    return {i for i, n in nodes.items() if "home" in n and (n["home"] != "clear" or holds_input(n))}


def menu_exceptions(nodes):
    """The nodes where a hold of HOME, or `quick`, does not simply open or close the quick menu: it does
    nothing, closes the node too, or is held (navigation.md#exceptions-to-the-quick-menu)."""
    return {i for i, n in nodes.items() if n.get("menu") in ("none", "close-all", "replace") or holds_input(n)}


# ---- schema: keys, required keys and values (invariants 9 and 13)

def check_schema(d, err, words):
    for k in sorted(set(d) - TOP):
        err.add("file", f"undocumented table `{k}`")
    if not check_types(err, "file", d):
        return
    meta = d.get("meta", {})
    check_keys(err, "meta", meta, META, META)
    if check_types(err, "meta", meta) and meta.get("version") != VERSION:
        err.add("meta", f"version {meta.get('version')!r} is not {VERSION}")
    for g in d.get("global_event", []):
        where = f"global_event {g.get('event')}"
        check_keys(err, where, g, GLOBAL, GLOBAL_REQUIRED)
        if not check_types(err, where, g):
            continue
        if not NAME.match(g.get("event", "")):
            err.add(where, "event name is not lowercase words joined by hyphens")
        for p in g.get("phases", []):
            if p not in EVENT_PHASES:
                err.add(where, f"phase {p!r} has no system events")
        if "target" not in g and "effect" not in g:
            err.add(where, "neither target nor effect")
        if "target" not in g and ("over" in g or "closes_layers" in g):
            err.add(where, "over and closes_layers go with a target")
        check_when(err, where, g.get("when"), words)
        check_enum(err, where, "over", g.get("over"), OVER)
    for n in d.get("node", []):
        check_node_schema(err, n, words)


def check_keys(err, where, table, allowed, required):
    for k in sorted(set(table) - allowed):
        err.add(where, f"undocumented key `{k}`")
    for k in sorted(required - set(table)):
        err.add(where, f"missing required key `{k}`")


def check_types(err, where, table):
    """Invariant 13: each key has its type, a boolean is not a number, no list is empty, and no string is empty
    but a `hint`, where the empty string means no hint. True when all keys have their type."""
    ok = True
    for k, v in table.items():
        kind = TYPES.get(k, "a string")
        if not IS[kind](v):
            err.add(where, f"{k} = {v!r} is not {kind}")
            ok = False
        elif v == [] or (k != "hint" and (v == "" or (type(v) is list and "" in v))):
            err.add(where, f"{k} is empty or holds an empty string")
    return ok


def check_enum(err, where, key, v, allowed):
    if v is not None and v not in allowed:
        err.add(where, f"undocumented value {key} = {v!r}")


def check_when(err, where, when, words):
    for atom, _ in atoms(when):
        if not atom:
            err.add(where, f"empty condition in when = {when!r}")
        elif atom not in words["when"]:
            err.add(where, f"undocumented condition {atom!r}")


def valid_on(on):
    """A kind alone, or a kind and a label; on a row, a role or a list family instead of a label."""
    kind, sep, name = on.partition(":")
    if kind not in ON_KINDS:
        return False
    if not sep:
        return True
    if kind in NAMELESS:
        return False
    return (kind == "row" and name in ROW_ROLES | ROW_FAMILIES) or bool(LABEL.match(name))


def check_node_schema(err, n, words):
    i = n.get("id", "?")
    if n.get("kind") == "overlay":
        check_keys(err, i, n, OVERLAY, OVERLAY_REQUIRED)
    else:
        check_keys(err, i, n, NODE, NODE_REQUIRED)
    if not check_types(err, i, n):
        return
    check_enum(err, i, "kind", n.get("kind"), KIND)
    check_enum(err, i, "template", n.get("template"), TEMPLATE)
    for p in phases(n):
        check_enum(err, i, "phase", p, PHASE)
    check_enum(err, i, "trigger", n.get("trigger"), TRIGGER)
    if (n.get("trigger") == "event") != ("event" in n):
        err.add(i, "`trigger = \"event\"` and `event` go together")
    entry = n.get("entry", {})
    check_keys(err, f"{i} entry", entry, ENTRY, ENTRY)
    if check_types(err, f"{i} entry", entry):
        fresh = entry.get("fresh", "")
        fixed = fresh.startswith(FIXED) and all(map(valid_on, fresh[len(FIXED):].split("|")))
        if fresh not in words["fresh"] and not fixed:
            err.add(i, f"undocumented value entry.fresh = {fresh!r}")
        check_enum(err, i, "entry.return", entry.get("return"), words["return"])
    check_enum(err, i, "back", n.get("back"), words["back"])
    check_enum(err, i, "home", n.get("home"), HOME)
    check_enum(err, i, "menu", n.get("menu"), MENU)
    check_enum(err, i, "menu_else", n.get("menu_else"), MENU_ELSE)
    if n.get("step", 1) < 1:
        err.add(i, "step is a number from 1")
    for a in n.get("action", []):
        where = f"{i} action {a.get('button')}"
        check_keys(err, where, a, ACTION, ACTION_REQUIRED)
        if not check_types(err, where, a):
            continue
        if "target" not in a and "effect" not in a:
            err.add(where, "neither target nor effect")
        b = a.get("button", "")
        if b.startswith("event:"):
            if not NAME.match(b[len("event:"):]):
                err.add(where, "event name is not lowercase words joined by hyphens")
        elif b == "B":
            err.add(where, "button B: B is the node's `back`")
        else:
            check_enum(err, where, "button", b, BUTTONS)
        if "on" in a and not valid_on(a["on"]):
            err.add(where, f"undocumented value on = {a['on']!r}")
        check_when(err, where, a.get("when"), words)
        check_enum(err, where, "hint_in", a.get("hint_in"), HINT_IN)
        check_enum(err, where, "request", a.get("request"), REQUEST)


def check_ids(d, err):
    """Invariants 2 and 6, before the graph is built: every id of `[meta]` names a node, and every target
    that is not a keyword names a node, each id of a `pop-to` included."""
    ids, meta = {n["id"] for n in d.get("node", [])}, d["meta"]
    for k in sorted(META_IDS):
        if meta[k] not in ids:
            err.add("meta", f"{k} names no node {meta[k]!r}")
    for k in sorted(META_ID_LISTS):
        for i in meta[k]:
            if i not in ids:
                err.add("meta", f"{k} names no node {i!r}")
    for g in d.get("global_event", []):
        if "target" in g and g["target"] not in ids:
            err.add(f"global_event {g['event']}", f"target missing {g['target']}")
    for n in d.get("node", []):
        for a in n.get("action", []):
            t = a.get("target")
            if not t or t in TARGET_KEYWORDS or t.startswith(FIRST_INCOMPLETE):
                continue
            for x in pop_to_ids(t) or [t]:
                if x not in ids:
                    err.add(n["id"], f"target names no node {x!r}")


# ---- the graph

class Graph:
    def __init__(self, d):
        self.meta = d["meta"]
        self.nodes = {n["id"]: n for n in d["node"]}
        self.events = d.get("global_event", [])
        self.root, self.start = self.meta["root"], self.meta["start"]
        self.home_menu, self.playing = self.meta["home_menu"], self.meta["playing"]
        self.event_targets = {g["target"] for g in self.events if g.get("target") in self.nodes}
        self.direct = {i: set() for i in self.nodes}  # the nodes under a node that an action opens
        self.pred = {i: set() for i in self.nodes}  # the nodes with an action that leads to a node
        for i in self.nodes:
            for a in self.actions(i):
                t = a.get("target")
                if t in self.nodes:
                    self.pred[t].add(i)
                    if a.get("clears_stack"):
                        self.direct[t].add(self.root)
                    elif not is_event(a) and not a.get("closes_layers"):
                        self.direct[t].add(i)

        self.import_nodes = self.only_opened_by({i for i, n in self.nodes.items() if n.get("flow") == "Import"})

    def only_opened_by(self, members):
        """The members, and the nodes that only members and such nodes open by an action: where the members are on
        the stack. The HOME menu and the targets of global events open from anywhere and never count."""
        opened_anywhere = self.event_targets | {self.home_menu}
        while True:
            more = {i for i, p in self.pred.items() if p and p <= members and i not in members | opened_anywhere}
            if not more:
                return members
            members = members | more

    def actions(self, i):
        return self.nodes[i].get("action", [])

    def in_shell(self, i):
        return "shell" in phases(self.nodes[i])

    def can_menu(self, i):
        n = self.nodes[i]
        return n.get("menu") in ("open", "replace") or n.get("menu_else") == "open"

    def facts(self, i, phase):
        """What the node and the phase decide about the conditions of navigation.md#schema."""
        f = {"first-boot": phase == "first-boot", "installer": phase == "installer",
             "playing": i == self.playing, "home-menu-open": i == self.home_menu}
        if i in self.import_nodes:
            f["import-on-stack"] = True
        if i in self.meta["writes"]:
            f["write-in-progress"] = True
        elif phase != "shell":
            f["write-in-progress"] = False
        if phase != "shell":
            f["sleep-available"] = False
        return f

    def applies(self, g, i):
        """A global event applies to every node of its phases, except overlays, its own target, a node whose
        `admits` does not name an event that opens a layer or a screen, and where the node handles the event with
        an action of its own. It applies if some assignment of the atoms of its `when` and of those own actions'
        `when`s, consistent with the node's facts and IMPLIES, satisfies its `when` and none of theirs."""
        n, t = self.nodes[i], g.get("target")
        if is_overlay(n) or i == t:
            return False
        if "admits" in n and t and not is_overlay(self.nodes[t]) and g["event"] not in n["admits"]:
            return False
        own = [a.get("when") for a in self.actions(i) if a["button"] == "event:" + g["event"]]
        names = sorted({atom for when in [g.get("when"), *own] for atom, _ in atoms(when)})
        for phase in (p for p in phases(n) if p in g["phases"]):
            facts = self.facts(i, phase)
            free = [name for name in names if name not in facts]
            for values in itertools.product((True, False), repeat=len(free)):
                case = {**facts, **dict(zip(free, values))}
                if consistent(case) and holds(g.get("when"), case) and not any(holds(when, case) for when in own):
                    return True
        return False

    def system_layers(self):
        """The nodes that a hold of HOME or a global event opens over the place: they stay on top when a node's own
        event fires under them."""
        return {self.home_menu} | {t for t in self.event_targets if not is_overlay(self.nodes[t])}

    def first_steps(self, flow):
        """The states that open a step of the flow: those of step 1, and those that a state of the step
        before leads to."""
        members = {i: n for i, n in self.nodes.items() if n.get("flow") == flow and "step" in n}
        out = {i for i, n in members.items() if n["step"] == 1}
        for i, n in members.items():
            for a in self.actions(i):
                t = a.get("target")
                if t in members and members[t]["step"] == n["step"] + 1:
                    out.add(t)
        return out

    def resolve(self, target):
        """The nodes a target leads to: its id, or the states of `first-incomplete-step:<flow>`."""
        if target in self.nodes:
            return {target}
        if target and target.startswith(FIRST_INCOMPLETE):
            return self.first_steps(target[len(FIRST_INCOMPLETE):])
        return set()

    def placement(self, i, opener, g=None):
        """The nodes over which a hold of HOME (no g) or the global event g at i opens its node: none for an overlay,
        which is never on the stack and ends nothing; the HOME menu for an event over Playing whose `over` is
        home-menu-if-playing; when i closes first (a hold of HOME at a node whose `menu` is `replace`, an event at a
        node `ended_by_events`), the openers of i, those the event applies to; otherwise i."""
        n = self.nodes[i]
        if g is None:
            return opener[i] if n.get("menu") == "replace" else {i}
        if is_overlay(self.nodes[g["target"]]):
            return set()
        if g.get("over") == "home-menu-if-playing" and i == self.playing:
            return {self.home_menu}
        if n.get("ended_by_events"):
            return {x for x in opener[i] if self.applies(g, x)}
        return {i}

    def returns(self, i):
        """The node gives back the place under it: by B, or by an event that pops it."""
        return self.nodes[i].get("back", "none") != "none" or any(
            is_event(a) and (a.get("target") == "pop" or pop_to_ids(a.get("target") or ""))
            for a in self.actions(i))

    def covered(self, opener):
        """The nodes returned to after the HOME menu or a node opened by a global event was over them."""
        return set().union(*(opener[x] for x in self.system_layers() if self.returns(x)))


def check_nodes(gr, err, opener):
    """Invariants 2, 3, 6, 7, 8, 9 and 11."""
    N = gr.nodes
    hinted = sorted(i for i, n in N.items() if "menu_hint" in n)
    if len(hinted) > 1:
        err.add("menu_hint", f"on {len(hinted)} nodes, at most one: {hinted}")
    check_overlay_targets(gr, err)
    covered = gr.covered(opener)
    opening = {g["event"] for g in gr.events if g.get("target") in gr.system_layers()}
    for i, n in N.items():
        if n["entry"]["return"] == "none" and i in covered:
            err.add(i, "entry.return = none, but the HOME menu or a node of a global event opens or stays over it")
        for e in n.get("admits", []):
            if e not in opening:
                err.add(i, f"admits {e!r}, which is no global event that opens a layer or a screen")
        if n["kind"] == "step":
            if n["entry"]["return"] not in FLOW_RETURN:
                err.add(i, f"a flow state returns by one of {sorted(FLOW_RETURN)}")
            if (n["entry"]["return"] == "current-value") != (n["entry"]["fresh"] == "current-value"):
                err.add(i, "a flow state returns to its current value exactly when it is single-choice")
        if (n["kind"] == "step") != bool(n.get("flow")):
            err.add(i, "kind = step and flow go together")
        if "step" in n and not n.get("flow"):
            err.add(i, "step outside a flow")
        for a in gr.actions(i):
            check_action(gr, err, i, a)
        check_meanings(gr, err, i)
        if is_overlay(n):
            check_overlay(gr, err, i)
            continue
        b, h, m = n["back"], n.get("home"), n["menu"]
        if b == "none" and not n.get("back_reason"):
            err.add(i, "back = none without back_reason")
        if b in ("flow-opener", "previous-step") and not n.get("flow"):
            err.add(i, f"back = {b} outside a flow")
        if (h is not None) != gr.in_shell(i):
            err.add(i, "`home` belongs to the nodes of the shell phase, and to all of them")
        if (h == "resume") != (i == gr.root):
            err.add(i, "home = resume belongs to the root, and only to it")
        if (h == "launch") != any(is_event(a) and a.get("target") == gr.playing for a in gr.actions(i)):
            err.add(i, "home = launch belongs to the nodes that a game leaves for Playing, and only to them")
        if (m == "close") != (i == gr.home_menu):
            err.add(i, "menu = close belongs to the quick menu, and only to it")
        if "menu_else" in n and m != "close-all":
            err.add(i, "menu_else on a node whose menu is not close-all")
        for key, needed in (("home = none", h == "none"), ("menu = none", m == "none"),
                            ("menu_hint", "menu_hint" in n)):
            if needed and not n.get("home_reason"):
                err.add(i, f"{key} without home_reason")
        if b == "previous-step" and gr.in_shell(i):
            err.add(i, "previous-step in the shell")
        if n.get("editing"):
            check_editing(gr, err, i)
        check_state_labels(gr, err, i)
        check_hint_count(gr, err, i)


def check_event_tables(gr, err):
    """Invariant 11: two tables of one event that share a phase have conditions that cannot both hold."""
    for g, h in itertools.combinations(gr.events, 2):
        shared = set(g["phases"]) & set(h["phases"])
        if g["event"] == h["event"] and shared and compatible(g.get("when"), h.get("when")):
            err.add(f"global_event {g['event']}", "two tables share a phase under conditions that can both hold")


def check_ends_with_game(gr, err):
    """Invariant 11: `ends_with_game` is on exactly the layers that B closes and that open only under a condition on
    an open game (GAME_OPEN)."""
    conditions = {i: [] for i in gr.nodes}
    for source in [*gr.events, *(a for i in gr.nodes for a in gr.actions(i))]:
        if source.get("target") in conditions:
            conditions[source["target"]].append({atom for atom, wanted in atoms(source.get("when")) if wanted})
    for i, n in gr.nodes.items():
        about_game = (n["kind"] == "layer" and n["back"] == "pop" and bool(conditions[i])
                      and all(c & GAME_OPEN for c in conditions[i]))
        if about_game != n.get("ends_with_game", False):
            err.add(i, "ends_with_game " + ("missing: it opens only while a game is open" if about_game else
                                            "on a node that is not a layer about the open game"))


def check_overlay_targets(gr, err):
    """Invariant 11: an event that shows an overlay ends nothing: it closes no layer, clears no stack, and
    leaves a `replace` node as it is."""
    for g in gr.events:
        if g.get("target") in gr.nodes and is_overlay(gr.nodes[g["target"]]) and g.get("closes_layers"):
            err.add(f"global_event {g['event']}", "closes_layers on an event that shows an overlay")
    for i in gr.nodes:
        for a in gr.actions(i):
            t = a.get("target")
            if t in gr.nodes and is_overlay(gr.nodes[t]):
                if not is_event(a) or a.get("clears_stack") or a.get("closes_layers"):
                    err.add(i, f"{a['button']} opens the overlay {t}: only an event shows one, and it ends nothing")


def check_overlay(gr, err, i):
    """Invariant 11: an overlay takes no input and declares the events that withdraw it."""
    acts = gr.actions(i)
    if not acts:
        err.add(i, "overlay without the event that withdraws it")
    for a in acts:
        if not is_event(a) or "target" in a:
            err.add(i, f"overlay action {a['button']}: an overlay has only events without a target")


def check_action(gr, err, i, a):
    n, N = gr.nodes[i], gr.nodes
    t, b, hint = a.get("target"), a["button"], a["hint"]
    on_kind, _, on_name = a.get("on", "").partition(":")
    if on_kind == "slot":
        err.add(i, f"{b} on slot: an empty slot has no action")
    if n.get("slots") and b in ("A", "option", "Y") and "on" not in a:
        err.add(i, f"{b} without `on`: the row holds empty slots, which have no action")
    if on_name in gr.meta["sections"]:
        err.add(i, f"{b} on {a['on']}: the label is the name of a Settings section")
    if t and t.startswith(FIRST_INCOMPLETE) and not gr.resolve(t):
        err.add(i, f"{t} names no flow with steps")
    if t == "pop-layers" and n["kind"] != "layer":
        err.add(i, "pop-layers on a node that is not a layer")
    if t == "flow-opener" and not n.get("flow"):
        err.add(i, f"target {t} outside a flow")
    if (a.get("clears_stack") or a.get("closes_layers")) and t not in N:
        err.add(i, "clears_stack or closes_layers without a node target")
    if a.get("on_return") and not is_event(a):
        err.add(i, f"{b}: on_return goes with an event")
    if is_event(a):
        if hint:
            err.add(i, f"{b} has a hint")
        if is_return_time(a) and not any(not is_event(o) and o.get("target") in N and not o.get("clears_stack")
                                         and not o.get("closes_layers") for o in gr.actions(i)):
            err.add(i, f"{b} is a return-time event, but no action of the node opens a node above it")
        return
    if b in ("A", "Y", "option") and not hint:
        if not (b in ("Y", "option") and t == "pop" and n["kind"] == "layer"):
            err.add(i, f"{b} without a hint")
    if b in ("left-right", "up-down") and hint not in ("", "Adjust"):
        err.add(i, f"{b} hint {hint!r} is not Adjust")
    if b == "A" and "on" in a:
        on = a["on"]
        if on in STATE_HINTS and STATE_HINTS[on][0] in dict(atoms(a.get("when"))):
            return  # the label follows the state: check_state_labels
        kind, _, name = on.partition(":")
        allowed = {name, "Open"} if kind == "button" else ROLE_HINTS.get(on, ROLE_HINTS.get(kind, set()))
        if hint not in allowed:
            err.add(i, f"A on {a['on']} reads {hint!r}, not one of {sorted(allowed)}")


def implied(when):
    """The atoms of a condition with those that its positive atoms imply (IMPLIES)."""
    facts = dict(atoms(when))
    for atom, value in atoms(when):
        if value:
            for other in IMPLIES.get(atom, ()):
                facts.setdefault(other, True)
    return facts


def consistent(case):
    """A case (atom -> value) agrees with IMPLIES: no positive atom lacks an atom that it implies."""
    return all(case.get(other, True) for atom, on in case.items() if on for other in IMPLIES.get(atom, ()))


def compatible(when, other):
    """Two conditions can both hold: neither requires an atom that the other negates, implied atoms included."""
    wanted = implied(when)
    return all(wanted.get(atom, value) == value for atom, value in implied(other).items())


def check_meanings(gr, err, i):
    """Invariant 7: no two actions of one button accept a common element under conditions that can both hold."""
    acts = [a for a in gr.actions(i) if not is_event(a)]
    for a, b in itertools.combinations(acts, 2):
        on, other = a.get("on"), b.get("on")
        if (a["button"] == b["button"] and (accepts(on, other) or accepts(other, on))
                and compatible(a.get("when"), b.get("when"))):
            err.add(i, f"{a['button']} on {on or 'any focus'} and on {other or 'any focus'} can both act")


def check_state_labels(gr, err, i):
    """Invariant 8: where A's label follows the element's state (STATE_HINTS; a controller row only on a node
    that names its state), each A action names the state's condition and reads the first label of a pair
    when it does not hold, the second when it holds, and the other label of the pair is present."""
    for on, (condition, pairs, required) in STATE_HINTS.items():
        acts = [a for a in gr.actions(i) if a["button"] == "A" and a.get("on") == on]
        if not required and not any(condition in dict(atoms(a.get("when"))) for a in acts):
            continue
        seen = set()
        for a in acts:
            state = dict(atoms(a.get("when"))).get(condition)
            if state is None:
                err.add(i, f"A on {on} reads {a['hint']!r} without the condition {condition}")
            else:
                seen.add((state, a["hint"]))
        for state, hint in seen:
            labels = {v: k for k, v in pairs.items()} if state else pairs
            if hint not in labels:
                err.add(i, f"A on {on} reads {hint!r}, not a label for {'' if state else 'not '}{condition}")
            elif (not state, labels[hint]) not in seen:
                err.add(i, f"A on {on} reads {hint!r} without its pair {labels[hint]!r}")


def check_editing(gr, err, i):
    """Invariant 8: a field being edited reads Adjust on up and down, Keep on A and Cancel on B."""
    n = gr.nodes[i]
    if n.get("back_hint") != EDITING_BACK_HINT:
        err.add(i, f"editing: back_hint is not {EDITING_BACK_HINT!r}")
    for button, label in EDITING_HINTS.items():
        hints = {a["hint"] for a in gr.actions(i) if a["button"] == button}
        if hints != {label}:
            err.add(i, f"editing: {button} reads {sorted(hints)}, not {label!r}")


def accepts(on, element):
    return on is None or on == element or (element is not None and on == element.partition(":")[0])


def check_hint_count(gr, err, i):
    """Invariant 8: at most three labels for any focused element, whatever the conditions. The count is
    conservative: B's hint is counted for every element of a node that has one, though a `back_inner` such as
    Home's applies to one row only, and the checker cannot tell the rows apart."""
    n = gr.nodes[i]
    fixed = set()
    if n["back"] != "none" or "back_inner" in n:
        fixed.add(n.get("back_hint", "Back"))
    if "menu_hint" in n:
        fixed.add(n["menu_hint"])
    acts = [a for a in gr.actions(i) if a["hint"] and a.get("hint_in") != "header" and not is_event(a)]
    for element in {a.get("on") for a in acts} | {None}:
        hinted = [a for a in acts if accepts(a.get("on"), element)]
        names = sorted({atom for a in hinted for atom, _ in atoms(a.get("when"))})
        for values in itertools.product((True, False), repeat=len(names)):
            facts = dict(zip(names, values))
            labels = fixed | {a["hint"] for a in hinted if holds(a.get("when"), facts)}
            if len(labels) > 3:
                err.add(i, f"{len(labels)} hints for {element or 'any focus'}: {sorted(labels)}")
                break


def check_flows(gr, err):
    """Invariant 10: the step numbers of a flow run from 1 without a gap."""
    steps = {}
    for n in gr.nodes.values():
        if n.get("flow") and n.get("step"):
            steps.setdefault(n["flow"], set()).add(n["step"])
    for flow, s in steps.items():
        if sorted(s) != list(range(1, len(s) + 1)):
            err.add(f"flow {flow}", f"steps {sorted(s)}")


def check_event_nodes(gr, err):
    """Invariants 1 and 11: a node opened by an event names it, and can be left."""
    for t in gr.event_targets:
        n = gr.nodes[t]
        if not is_overlay(n) and n["back"] == "none" and not leaves(gr, t):
            err.add(t, "opened by a global event, with no B and no event with a target that closes it")
    event_action_targets = {a.get("target") for i in gr.nodes for a in gr.actions(i) if is_event(a)}
    for i, n in gr.nodes.items():
        if n.get("trigger") == "event" and i not in gr.event_targets and i not in event_action_targets:
            err.add(i, "trigger = event, but no event opens it")


# ---- openers: the places under a node on the stack (invariant 4)

def flow_openers(gr, opener):
    """The places each flow leaves to: the openers of its members outside it."""
    out = {}
    for flow in {n["flow"] for n in gr.nodes.values() if n.get("flow")}:
        members = {i for i, n in gr.nodes.items() if n.get("flow") == flow}
        out[flow] = set().union(*(opener[i] for i in members)) - members
    return out


def openers(gr):
    """The places under each node on the stack, and the place each flow leaves to."""
    N, hm, playing = gr.nodes, gr.home_menu, gr.playing
    system = gr.system_layers()
    opener = {i: set(o) for i, o in gr.direct.items()}
    events = [(i, a) for i in N for a in gr.actions(i) if is_event(a)]

    def keeps_menu(t):
        """Closing layers may stop at the HOME menu when the target is not Playing."""
        return t != playing

    def under(i, keep_menu, seen=()):
        """What closing the layers from i down leaves: the screens under them, and the HOME menu where the
        closing stops at it (keep_menu, and Playing is under it); Playing itself is left out when it stops."""
        if N[i]["kind"] != "layer":
            return {i}
        stops = keep_menu and i == hm
        kept = {i} if stops and playing in opener[hm] else set()
        below = opener[i] - ({playing} if stops else set())
        return kept.union(*(under(o, keep_menu, seen + (i,)) for o in below if o not in seen))

    def menu_else(i, seen=()):
        """Where the HOME menu opens when a hold of HOME closes the dialog i that is not over it: the hold acts
        on the node under the dialog, which closes first when it is such a dialog too."""
        out = set()
        for o in opener[i] - {hm} - set(seen):
            if N[o].get("menu") in ("open", "replace"):
                out |= gr.placement(o, opener)
            elif N[o].get("menu_else") == "open":
                out |= menu_else(o, seen + (i,))
        return out

    def mine(i):
        """i and the pages and layers it opened, up to the HOME menu and the nodes of global events."""
        out, todo = {i}, [i]
        while todo:
            x = todo.pop()
            for y in N:
                if x in opener[y] and y not in system | out:
                    out.add(y)
                    todo.append(y)
        return out

    def landing(i, a, flow_opener):
        """The node that an event of i leaves under the layers that stay on top."""
        t = a.get("target")
        if t == "pop":
            return opener[i]
        if t == "flow-opener":
            return flow_opener.get(N[i].get("flow"), set())
        return set(pop_to_ids(t or "") or gr.resolve(t)) & N.keys()

    def stay(i, a, flow_opener):
        """The layers that i did not open stay on top, over the node its event leaves; a game that maps
        under them pauses under the HOME menu, or behind Home when HOME was pressed during the launch."""
        opened, land = mine(i), landing(i, a, flow_opener)
        if N[i].get("home") == "launch" and playing in land:
            land = land | {gr.root}
        for x in (x for x in system if opener[x] & opened):
            here = land - {x}
            if playing in here and x != hm:
                opener[x] |= here - {playing} | {hm}
                opener[hm].add(playing)
            else:
                opener[x] |= here

    changed = True
    while changed:
        size = sum(map(len, opener.values()))
        for g in gr.events:
            t = g.get("target")
            for i in N:
                if t in N and gr.applies(g, i):
                    place = gr.placement(i, opener, g)
                    if g.get("closes_layers"):
                        place = set().union(*(under(x, keeps_menu(t)) for x in place))
                    opener[t] |= place
        for i, n in N.items():
            if n.get("menu") in ("open", "replace"):
                opener[hm] |= gr.placement(i, opener)
            if n.get("menu_else") == "open":
                opener[hm] |= menu_else(i)
            for a in gr.actions(i):
                t = a.get("target")
                if a.get("closes_layers") and t in N and not is_event(a):
                    opener[t] |= under(i, keeps_menu(t))
        flow_opener = flow_openers(gr, opener)
        for i, a in events:
            targets = gr.resolve(a.get("target")) - {gr.start}  # a restart leaves nothing under the start
            if a.get("closes_layers"):  # the layers above and under the node close, as for sleep
                for t in targets:
                    opener[t] |= set().union(*(under(o, keeps_menu(t)) for o in opener[i]))
                continue
            if not a.get("clears_stack"):  # the target replaces the node on the stack
                for t in targets:
                    opener[t] |= opener[i]
            if not is_return_time(a):
                stay(i, a, flow_opener)
        changed = sum(map(len, opener.values())) != size
    return opener, flow_openers(gr, opener)


def previous_step(gr, i):
    """The flow states before i, through layers and states with nothing focusable."""
    flow, out, seen, todo = gr.nodes[i].get("flow"), set(), {i}, list(gr.pred[i])
    while todo:
        x = todo.pop()
        if x in seen:
            continue
        seen.add(x)
        n = gr.nodes[x]
        in_flow = n.get("flow") == flow
        if in_flow and n["entry"]["fresh"] != "none":
            out.add(x)
        elif n["kind"] == "layer" or in_flow:
            todo.extend(gr.pred[x])
    return out


def ancestors(opener, i):
    seen, todo = set(), list(opener[i])
    while todo:
        x = todo.pop()
        if x not in seen:
            seen.add(x)
            todo.extend(opener[x])
    return seen


def check_pop_to(gr, err, opener):
    """Invariant 2: every id of a `pop-to` names a node under this one on the stack."""
    for i in gr.nodes:
        below = ancestors(opener, i)
        for a in gr.actions(i):
            for x in pop_to_ids(a.get("target") or "") or []:
                if x not in below:
                    err.add(i, f"pop-to {x!r}: no such node under it")


def reachable(gr, start):
    seen, todo = {start}, [start]
    while todo:
        i = todo.pop()
        targets = [t for a in gr.actions(i) for t in gr.resolve(a.get("target"))]
        targets += [gr.home_menu] if gr.can_menu(i) else []
        targets += [g["target"] for g in gr.events if "target" in g and gr.applies(g, i)]
        for t in targets:
            if t in gr.nodes and t not in seen:
                seen.add(t)
                todo.append(t)
    return seen


def check_reachability(gr, err):
    """Invariant 1."""
    from_home = reachable(gr, gr.root)
    from_start = reachable(gr, gr.start) | from_home
    for i in gr.nodes:
        if gr.in_shell(i) and i not in from_home:
            err.add(i, "not reachable from Home")
        elif i not in from_start:
            err.add(i, "not reachable from the start")


def leaves(gr, i):
    """The node has an event that leads somewhere."""
    return any(is_event(a) and a.get("target") for a in gr.actions(i))


def check_back_chains(gr, err, opener, flow_opener):
    """Invariants 4 and 5; returns the count of nodes by their way back to Home."""
    N = gr.nodes
    for i, n in N.items():
        if n.get("back") == "previous-step" and not previous_step(gr, i):
            err.add(i, "previous-step resolves to no state")

    def next_places(i):
        b = N[i]["back"]
        if b == "previous-step":
            return previous_step(gr, i)
        if b == "flow-opener":
            return flow_opener.get(N[i].get("flow"), set())
        if b == "pop":
            return opener[i] - {i}
        return set()

    def chain_ends(i):
        """The places where following B from i stops: the root or a node whose B does nothing."""
        ends, seen, todo = set(), {i}, [i]
        while todo:
            x = todo.pop()
            if x == gr.root or N[x]["back"] == "none":
                ends.add(x)
                continue
            nxt = next_places(x)
            if not nxt:
                err.add(x, f"back = {N[x]['back']} with no place to go")
            for y in nxt - seen:
                seen.add(y)
                todo.append(y)
        if not ends:
            err.add(i, "back loops without reaching the root or an exception")
        return ends

    def left_by_home_or_own_rule(x):
        if N[x]["back"] != "none":
            return False
        return not gr.in_shell(x) or N[x]["home"] == "clear" or leaves(gr, x)
    counts = {"B": 0, "HOME": 0, "events": 0}
    for i, n in N.items():
        if is_overlay(n):
            continue
        ends = chain_ends(i)
        if not gr.in_shell(i):
            if any(N[x]["back"] != "none" for x in ends):
                err.add(i, f"back chain ends outside the exceptions: {sorted(ends)}")
        elif n["home"] in ("none", "launch"):
            if not leaves(gr, i):
                err.add(i, f"home = {n['home']} and no event leaves it")
            counts["events"] += 1
        elif ends == {gr.root}:
            counts["B"] += 1
        elif all(x == gr.root or left_by_home_or_own_rule(x) for x in ends):
            counts["HOME"] += 1
        else:
            err.add(i, f"cannot return to Home, back chain ends in {sorted(ends)}")
    if not any(a.get("target") == gr.root and a.get("clears_stack") for a in gr.actions(gr.home_menu)):
        err.add(gr.home_menu, "no Home action that clears the stack")
    return counts


def check_families(gr, err, md):
    """Invariant 13: the list families are those that navigation.md#schema lists, and each one is used."""
    used = {a["on"][len("row:"):] for i in gr.nodes for a in gr.actions(i) if a.get("on", "").startswith("row:")}
    for f in sorted(ROW_FAMILIES - used):
        err.add("list families", f"{f!r} is used by no action")
    listed = re.search(r"List families, one row per item: ([^|]*)\|", md)
    documented = set(re.findall(r"`([a-z-]+)`", listed.group(1))) if listed else set()
    for f in sorted(documented ^ ROW_FAMILIES):
        err.add("navigation.md list families", f"{f!r} is not in both the schema and the checker")


def check_exception_tables(gr, err, md):
    """Invariant 12: the exceptions tables of navigation.md name exactly the exceptions of the graph, each once."""
    N = gr.nodes
    wanted = {"Exceptions to B": back_exceptions(N), "Exceptions to HOME": home_exceptions(N),
              "Exceptions to the quick menu": menu_exceptions(N)}
    for title, want in wanted.items():
        section = re.search(r"^### " + re.escape(title) + r"\n(.*?)(?=^#)", md, re.S | re.M)
        if not section:
            err.add("navigation.md", f"no section {title}")
            continue
        got = set()
        for line in section.group(1).splitlines():
            if line.startswith("|") and not line.startswith("|---"):
                row = set(re.findall(r"`([^`]+)`", line.split("|")[1]))
                for x in sorted(got & row):
                    err.add(f"navigation.md {title}", f"`{x}` is listed in two rows")
                got |= row
        for x in sorted(want - got):
            err.add(f"navigation.md {title}", f"`{x}` missing")
        for x in sorted(got - want):
            err.add(f"navigation.md {title}", f"`{x}` is not such an exception in the graph")


def main():
    parser = argparse.ArgumentParser(description="Check the navigation graph.")
    parser.add_argument("graph", type=Path, help="the navigation.toml to check")
    parser.add_argument("--doc", type=Path, help="navigation.md, for its tables (default: beside the graph)")
    args = parser.parse_args()
    path, doc = args.graph, args.doc or args.graph.with_name("navigation.md")
    if not doc.is_file():
        sys.exit(f"{doc}: no such file; name navigation.md with --doc")
    try:
        with path.open("rb") as f:
            d = tomllib.load(f)
    except (OSError, tomllib.TOMLDecodeError) as e:
        sys.exit(f"{path}: {getattr(e, 'strerror', None) or e}")
    md = doc.read_text(encoding="utf-8")
    words = doc_values(md)
    err = Errors()
    for key in sorted(k for k, v in words.items() if not v):
        err.add("navigation.md", f"no table of {key} values")
    check_schema(d, err, words)
    ids = [n.get("id") for n in d.get("node", [])]
    for i in sorted({i for i in ids if ids.count(i) > 1}):
        err.add(i, "duplicate id")
    if not err:
        check_ids(d, err)
    if not err:
        gr = Graph(d)
        opener, flow_opener = openers(gr)
        check_nodes(gr, err, opener)
        check_families(gr, err, md)
        check_flows(gr, err)
        check_event_nodes(gr, err)
        check_event_tables(gr, err)
        check_ends_with_game(gr, err)
        check_pop_to(gr, err, opener)
        check_reachability(gr, err)
        counts = check_back_chains(gr, err, opener, flow_opener)
        check_exception_tables(gr, err, md)
        print(f"{len(gr.nodes)} nodes, {len(gr.events)} global events; "
              f"{len(back_exceptions(gr.nodes))} exceptions to B, {len(home_exceptions(gr.nodes))} to HOME, "
              f"{len(menu_exceptions(gr.nodes))} to the quick menu")
        print(f"return to Home: by B {counts['B']}, by B then HOME, their own events or the flow's rule "
              f"{counts['HOME']}, by their own events {counts['events']}")
    for e in err:
        print("  " + e)
    print("ERRORS" if err else "OK")
    sys.exit(1 if err else 0)


if __name__ == "__main__":
    main()
