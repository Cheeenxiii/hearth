"""Check docs/design/navigation.toml against the schema and invariants of navigation.md#navigation-graph.

    python3 -B tools/navigation/check.py docs/design/navigation.toml

The sets below are those of navigation.md#schema: a change to one is a change to both. The
invariants are numbered as in navigation.md#invariants. Exits with status 1 on any error.
"""

import argparse
import itertools
import re
import sys
import tomllib
from pathlib import Path

# Schema (navigation.md#schema).
TOP = {"meta", "global_event", "node"}
META_IDS = {"root", "start", "home_menu", "playing", "home_hint_node"}
META_ID_LISTS = {"writes", "back_exceptions", "home_exceptions"}
META = {"version"} | META_IDS | META_ID_LISTS
VERSION = 5
GLOBAL = {"event", "phases", "when", "target", "over", "effect"}
GLOBAL_REQUIRED = {"event", "phases", "target", "over"}
NODE = {"id", "kind", "template", "phase", "flow", "step", "trigger", "event", "spec", "entry", "back",
        "back_reason", "back_hint", "back_inner", "home", "home_else", "home_reason", "home_hint", "editing",
        "action"}
NODE_REQUIRED = {"id", "kind", "spec", "entry", "back", "home"}
OVERLAY = {"id", "kind", "template", "phase", "trigger", "event", "spec", "entry", "action"}
OVERLAY_REQUIRED = {"id", "kind", "spec", "entry", "trigger", "event"}
ENTRY = {"fresh", "return"}
ACTION = {"button", "on", "when", "target", "effect", "hint", "hint_in", "clears_stack", "closes_layers"}
ACTION_REQUIRED = {"button", "hint"}

KIND = {"screen", "layer", "step", "overlay"}
TEMPLATE = {f"T{i}" for i in range(1, 8)} | {"boot", "recovery", "plymouth", "layer", "none"}
PHASE = {"shell", "first-boot", "installer", "boot", "failure", "shutdown"}
EVENT_PHASES = {"shell", "first-boot", "installer"}
TRIGGER = {"action", "event"}
FRESH = {"first", "current-value", "safe-choice", "primary-action", "none"}
RETURN = {"opener", "current-value", "stable-id", "fresh", "none"}
BACK = {"pop", "previous-step", "flow-opener", "none"}
HOME = {"menu", "close", "close-all", "replace", "deferred", "none"}
HOME_ELSE = {"menu"}
BUTTONS = {"A", "Y", "option", "L1", "R1", "L2", "R2", "left-right", "up-down"}
ON_KINDS = {"game", "tile", "button", "entry", "row"}
ROW_ROLES = {"value", "toggle", "section", "field", "choice"}
ROW_FAMILIES = {"controller", "drive", "game", "save", "language", "region", "city", "component", "size", "output",
                "device-with-display", "keyboard", "gamepad"}
LABEL = re.compile(r"^[A-Z]")
TARGET_KEYWORDS = {"pop", "previous-step", "flow-opener", "menu-underlay-or-home"}
FIRST_INCOMPLETE = "first-incomplete-step:"
HINT_IN = {"header"}
OVER = {"current", "home-menu-if-playing"}
CONDITIONS = {"first-boot", "installer", "write-in-progress", "home-recent", "home-menu-open", "game-open",
              "game-paused", "game-suspended", "other-game-suspended", "playing", "launching", "two-screen-game",
              "backlight", "sleep-available", "battery-low", "several-drives", "no-internal-drive",
              "drive-with-games", "copy-running", "selection-fits", "update-stage-shown", "toggled-on",
              "focused-row-confirmed", "long-list"}
NAME = re.compile(r"^[a-z0-9]+(-[a-z0-9]+)*$")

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
         "editing": "true", "clears_stack": "true", "closes_layers": "true", "phases": "a list of strings",
         "phase": "a string or a list of strings", **{k: "a list of strings" for k in META_ID_LISTS}}

# Hints by role (navigation.md#hints-by-role): the labels A may read on a focused element, by its `on`
# value or its kind; a button reads its own label or "Open". The verb of A on a toggle row that is off,
# and on the same row once it is on; the hints of a field being edited.
TOGGLE_VERBS = {"Turn on": "Turn off", "Include": "Exclude", "Add to favourites": "Remove from favourites"}
ROLE_HINTS = {"game": {"Play", "Resume"}, "tile": {"Open"}, "entry": {"Choose"}, "row": {"Choose"},
              "row:toggle": set(TOGGLE_VERBS) | set(TOGGLE_VERBS.values()), "row:field": {"Edit"},
              "row:controller": {"Check", "Choose"}}
EDITING_HINTS = {"A": "Keep", "up-down": "Adjust"}
EDITING_BACK_HINT = "Cancel"


class Errors(list):
    def add(self, where, message):
        line = f"{where}: {message}"
        if line not in self:
            self.append(line)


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


# ---- schema: keys, required keys and values (invariants 9 and 13)

def check_schema(d, err):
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
        check_when(err, where, g.get("when"))
        check_enum(err, where, "over", g.get("over"), OVER)
    for n in d.get("node", []):
        check_node_schema(err, n)


def check_keys(err, where, table, allowed, required):
    for k in sorted(set(table) - allowed):
        err.add(where, f"undocumented key `{k}`")
    for k in sorted(required - set(table)):
        err.add(where, f"missing required key `{k}`")


def check_types(err, where, table):
    """Invariant 13: each key has its type, and a boolean is not a number. True when all do."""
    ok = True
    for k, v in table.items():
        kind = TYPES.get(k, "a string")
        if not IS[kind](v):
            err.add(where, f"{k} = {v!r} is not {kind}")
            ok = False
    return ok


def check_enum(err, where, key, v, allowed):
    if v is not None and v not in allowed:
        err.add(where, f"undocumented value {key} = {v!r}")


def check_when(err, where, when):
    for atom, _ in atoms(when):
        if atom not in CONDITIONS:
            err.add(where, f"undocumented condition {atom!r}")


def valid_on(on):
    """A kind alone, or a kind and a label; on a row, a role or a list family instead of a label."""
    kind, sep, name = on.partition(":")
    if kind not in ON_KINDS:
        return False
    if not sep:
        return True
    if kind == "game":
        return False
    return (kind == "row" and name in ROW_ROLES | ROW_FAMILIES) or bool(LABEL.match(name))


def check_node_schema(err, n):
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
        if fresh not in FRESH and not fresh.startswith("fixed:"):
            err.add(i, f"undocumented value entry.fresh = {fresh!r}")
        check_enum(err, i, "entry.return", entry.get("return"), RETURN)
    check_enum(err, i, "back", n.get("back"), BACK)
    check_enum(err, i, "home", n.get("home"), HOME)
    check_enum(err, i, "home_else", n.get("home_else"), HOME_ELSE)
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
        check_when(err, where, a.get("when"))
        check_enum(err, where, "hint_in", a.get("hint_in"), HINT_IN)


# ---- the graph

class Graph:
    def __init__(self, d):
        self.meta = d["meta"]
        self.nodes = {n["id"]: n for n in d["node"]}
        self.events = d.get("global_event", [])
        self.root, self.start = self.meta["root"], self.meta["start"]
        self.home_menu, self.playing = self.meta["home_menu"], self.meta["playing"]
        self.event_targets = {g["target"] for g in self.events}

    def actions(self, i):
        return self.nodes[i].get("action", [])

    def in_shell(self, i):
        return "shell" in phases(self.nodes[i])

    def can_menu(self, i):
        n = self.nodes[i]
        return n.get("home") in ("menu", "replace") or n.get("home_else") == "menu"

    def facts(self, i, phase):
        """What the node and the phase decide about the conditions of navigation.md#schema."""
        f = {"first-boot": phase == "first-boot", "installer": phase == "installer",
             "playing": i == self.playing, "home-menu-open": i == self.home_menu}
        if i in self.meta["writes"]:
            f["write-in-progress"] = True
        elif phase != "shell":
            f["write-in-progress"] = False
        if phase != "shell":
            f["sleep-available"] = False
        return f

    def applies(self, g, i):
        """A global event applies to every node of its phases where its condition can hold, except
        overlays, its own target and the nodes that handle the event with an action of their own."""
        n = self.nodes[i]
        if is_overlay(n) or i == g["target"]:
            return False
        if any(a["button"] == "event:" + g["event"] for a in self.actions(i)):
            return False
        return any(holds(g.get("when"), self.facts(i, p)) is not False
                   for p in phases(n) if p in g["phases"])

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

    def covered(self):
        """The nodes that the HOME menu or a global event opens over. A node whose `home` is `replace`
        closes first, so they open over the node under it instead."""
        out = {i for i, n in self.nodes.items() if n.get("home") == "menu"}
        for g in self.events:
            for i, n in self.nodes.items():
                if self.applies(g, i) and n["home"] != "replace":
                    over_menu = g["over"] == "home-menu-if-playing" and i == self.playing
                    out.add(self.home_menu if over_menu else i)
        return out


def check_nodes(gr, err):
    """Invariants 2, 3, 6, 7, 8 and 9."""
    m, N = gr.meta, gr.nodes
    for k in sorted(META_IDS):
        if m[k] not in N:
            err.add("meta", f"{k} names no node {m[k]!r}")
    for k in sorted(META_ID_LISTS):
        for i in m[k]:
            if i not in N:
                err.add("meta", f"{k} names no node {i!r}")
    for g in gr.events:
        if g["target"] not in N:
            err.add(f"global_event {g['event']}", f"target missing {g['target']}")
    covered = gr.covered()
    for i, n in N.items():
        if n["entry"]["return"] == "none" and i in covered:
            err.add(i, "entry.return = none, but the HOME menu or a global event opens over it")
        if n["kind"] == "step" and n["entry"]["return"] not in ("opener", "current-value"):
            err.add(i, "a flow state returns to its opener or, single-choice, to its current value")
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
        b, h = n["back"], n["home"]
        if b == "none" and not n.get("back_reason"):
            err.add(i, "back = none without back_reason")
        if (b == "none") != (i in m["back_exceptions"]):
            err.add(i, "back_exceptions mismatch")
        if b in ("flow-opener", "previous-step") and not n.get("flow"):
            err.add(i, f"back = {b} outside a flow")
        if h in ("none", "deferred") and not n.get("home_reason"):
            err.add(i, f"home = {h} without home_reason")
        if (h in ("none", "deferred")) != (i in m["home_exceptions"]):
            err.add(i, "home_exceptions mismatch")
        if "home_else" in n and h != "close-all":
            err.add(i, "home_else on a node whose home is not close-all")
        if (h == "close") != (i == gr.home_menu):
            err.add(i, "home = close belongs to the HOME menu, and only to it")
        if ("home_hint" in n) != (i == m["home_hint_node"]):
            err.add(i, "home_hint belongs to meta.home_hint_node, and only to it")
        uses_previous = b == "previous-step" or any(a.get("target") == "previous-step" for a in gr.actions(i))
        if uses_previous and gr.in_shell(i):
            err.add(i, "previous-step in the shell")
        if n.get("editing"):
            check_editing(gr, err, i)
        check_toggles(gr, err, i)
        check_hint_count(gr, err, i)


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
    ids = pop_to_ids(t) if t else None
    if ids is not None:
        for x in ids:
            if x not in N:
                err.add(i, f"pop-to names no node {x!r}")
    elif t and t.startswith(FIRST_INCOMPLETE):
        if not gr.resolve(t):
            err.add(i, f"{t} names no flow with steps")
    elif t and t not in TARGET_KEYWORDS and t not in N:
        err.add(i, f"target missing {t}")
    if t == "menu-underlay-or-home" and n["kind"] != "layer":
        err.add(i, "menu-underlay-or-home on a node that is not a layer")
    if t in ("flow-opener", "previous-step") and not n.get("flow"):
        err.add(i, f"target {t} outside a flow")
    if (a.get("clears_stack") or a.get("closes_layers")) and t not in N:
        err.add(i, "clears_stack or closes_layers without a node target")
    if is_event(a):
        if hint:
            err.add(i, f"{b} has a hint")
        return
    if b in ("A", "Y", "option") and not hint:
        if not (b in ("Y", "option") and t == "pop" and n["kind"] == "layer"):
            err.add(i, f"{b} without a hint")
    if b in ("left-right", "up-down") and hint not in ("", "Adjust"):
        err.add(i, f"{b} hint {hint!r} is not Adjust")
    if b == "A" and "on" in a:
        kind, _, name = a["on"].partition(":")
        allowed = {name, "Open"} if kind == "button" else ROLE_HINTS.get(a["on"], ROLE_HINTS[kind])
        if hint not in allowed:
            err.add(i, f"A on {a['on']} reads {hint!r}, not one of {sorted(allowed)}")


def compatible(when, other):
    """Two conditions can both hold: neither requires an atom that the other negates."""
    wanted = dict(atoms(when))
    return all(wanted.get(atom, value) == value for atom, value in atoms(other))


def check_meanings(gr, err, i):
    """Invariant 7: no two actions of one button accept a common element under conditions that can both hold."""
    acts = [a for a in gr.actions(i) if not is_event(a)]
    for a, b in itertools.combinations(acts, 2):
        on, other = a.get("on"), b.get("on")
        if (a["button"] == b["button"] and (accepts(on, other) or accepts(other, on))
                and compatible(a.get("when"), b.get("when"))):
            err.add(i, f"{a['button']} on {on or 'any focus'} and on {other or 'any focus'} can both act")


def check_toggles(gr, err, i):
    """Invariant 8: A on a toggle row reads one of the documented verb pairs, by the row's state."""
    seen = set()
    for a in gr.actions(i):
        if a["button"] == "A" and a.get("on") == "row:toggle":
            state = dict(atoms(a.get("when"))).get("toggled-on")
            if state is None:
                err.add(i, f"toggle action {a['hint']!r} without the condition toggled-on")
            else:
                seen.add((state, a["hint"]))
    for state, hint in seen:
        verbs = TOGGLE_VERBS if not state else {v: k for k, v in TOGGLE_VERBS.items()}
        if hint not in verbs:
            err.add(i, f"toggle reads {hint!r}, not a documented verb for a row that is {'on' if state else 'off'}")
        elif (not state, verbs[hint]) not in seen:
            err.add(i, f"toggle reads {hint!r} without its pair {verbs[hint]!r}")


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
    """Invariant 8: at most three labels for any focused element, whatever the conditions."""
    n = gr.nodes[i]
    fixed = set()
    if n["back"] != "none" or "back_inner" in n:
        fixed.add(n.get("back_hint", "Back"))
    if "home_hint" in n:
        fixed.add(n["home_hint"])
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
        if not is_overlay(n) and n["back"] == "none" and not any(is_event(a) for a in gr.actions(t)):
            err.add(t, "opened by a global event, with no B and no event that closes it")
    event_action_targets = {a.get("target") for i in gr.nodes for a in gr.actions(i) if is_event(a)}
    for i, n in gr.nodes.items():
        if n.get("trigger") == "event" and i not in gr.event_targets and i not in event_action_targets:
            err.add(i, "trigger = event, but no event opens it")


# ---- openers: the places under a node on the stack (invariant 4)

def openers(gr):
    N, hm = gr.nodes, gr.home_menu
    direct = {i: set() for i in N}
    pred = {i: set() for i in N}
    for i in N:
        for a in gr.actions(i):
            t = a.get("target")
            if t in N:
                pred[t].add(i)
                if a.get("clears_stack"):
                    direct[t].add(gr.root)
                elif not is_event(a) and not a.get("closes_layers"):
                    direct[t].add(i)
    opener = {i: set(o) for i, o in direct.items()}

    def places(i):
        """Where HOME or an event at i opens: a node whose `home` is `replace` closes first."""
        return direct[i] if N[i].get("home") == "replace" else {i}

    for g in gr.events:
        for i in N:
            if gr.applies(g, i):
                over_menu = g["over"] == "home-menu-if-playing" and i == gr.playing
                opener[g["target"]] |= {hm} if over_menu else places(i)
    for i, n in N.items():
        if n.get("home") in ("menu", "replace") and i != hm:
            opener[hm] |= places(i)

    def under(i, seen=()):
        if N[i]["kind"] != "layer":
            return {i}
        return set().union(*(under(o, seen + (i,)) for o in opener[i] if o not in seen))

    closing = [(i, a["target"]) for i in N for a in gr.actions(i)
               if a.get("closes_layers") and a.get("target") in N]
    replacing = [(i, t) for i in N for a in gr.actions(i)  # a restart leaves nothing under the start
                 if is_event(a) and not (a.get("clears_stack") or a.get("closes_layers"))
                 for t in gr.resolve(a.get("target")) if t != gr.start]
    changed = True
    while changed:
        size = sum(map(len, opener.values()))
        for i, n in N.items():
            if n.get("home_else") == "menu":  # the dialog closes and the HOME menu opens in its place
                opener[hm] |= opener[i] - {hm}
        for i, t in closing:
            opener[t] |= under(i)
        for i, t in replacing:  # the target of an event replaces the node on the stack
            opener[t] |= opener[i]
        changed = sum(map(len, opener.values())) != size
    flow_opener = {}
    for flow in {n["flow"] for n in N.values() if n.get("flow")}:
        members = {i for i, n in N.items() if n.get("flow") == flow}
        flow_opener[flow] = set().union(*(opener[i] for i in members)) - members
    return opener, pred, flow_opener


def previous_step(gr, pred, i):
    """The flow states before i, through layers and states with nothing focusable."""
    flow, out, seen, todo = gr.nodes[i].get("flow"), set(), {i}, list(pred[i])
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
            todo.extend(pred[x])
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
        targets += [gr.root] if any(a.get("target") == "menu-underlay-or-home" for a in gr.actions(i)) else []
        targets += [gr.home_menu] if gr.can_menu(i) else []
        targets += [g["target"] for g in gr.events if gr.applies(g, i)]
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


def check_back_chains(gr, err, opener, pred, flow_opener):
    """Invariants 4 and 5; returns the count of nodes by their way back to Home."""
    N, m = gr.nodes, gr.meta
    for i, n in N.items():
        if n.get("back") == "previous-step" and not previous_step(gr, pred, i):
            err.add(i, "previous-step resolves to no state")

    def next_places(i):
        b = N[i]["back"]
        if b == "previous-step":
            return previous_step(gr, pred, i)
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

    def left_by_menu_or_own_rule(x):
        if x not in m["back_exceptions"]:
            return False
        return not gr.in_shell(x) or gr.can_menu(x) or leaves(gr, x)
    counts = {"B": 0, "menu": 0, "events": 0}
    for i, n in N.items():
        if is_overlay(n):
            continue
        ends = chain_ends(i)
        if not gr.in_shell(i):
            if not ends <= set(m["back_exceptions"]):
                err.add(i, f"back chain ends outside the exceptions: {sorted(ends)}")
        elif n["home"] in ("none", "deferred"):
            if not leaves(gr, i):
                err.add(i, f"home = {n['home']} and no event leaves it")
            counts["events"] += 1
        elif ends == {gr.root}:
            counts["B"] += 1
        elif all(x == gr.root or left_by_menu_or_own_rule(x) for x in ends):
            counts["menu"] += 1
        else:
            err.add(i, f"cannot return to Home, back chain ends in {sorted(ends)}")
    if not any(a.get("target") == gr.root and a.get("clears_stack") for a in gr.actions(gr.home_menu)):
        err.add(gr.home_menu, "no Home action that clears the stack")
    return counts


def check_exception_tables(gr, err, md):
    """Invariant 12: the exceptions tables of navigation.md name exactly the exceptions of the graph."""
    N, m = gr.nodes, gr.meta
    wanted = {
        "Exceptions to B": set(m["back_exceptions"]),
        "Exceptions to HOME": set(m["home_exceptions"]) | {i for i, n in N.items()
                                                           if n.get("home") in ("close-all", "replace")},
    }
    for title, want in wanted.items():
        section = re.search(r"^### " + re.escape(title) + r"\n(.*?)(?=^#)", md, re.S | re.M)
        if not section:
            err.add("navigation.md", f"no section {title}")
            continue
        got = set()
        for line in section.group(1).splitlines():
            if line.startswith("|") and not line.startswith("|---"):
                got |= set(re.findall(r"`([^`]+)`", line.split("|")[1]))
        for x in sorted(want - got):
            err.add(f"navigation.md {title}", f"`{x}` missing")
        for x in sorted(got - want):
            err.add(f"navigation.md {title}", f"`{x}` is not such an exception in the graph")


def main():
    parser = argparse.ArgumentParser(description="Check the navigation graph.")
    parser.add_argument("graph", type=Path, help="the navigation.toml to check")
    path = parser.parse_args().graph
    with path.open("rb") as f:
        d = tomllib.load(f)
    err = Errors()
    check_schema(d, err)
    ids = [n.get("id") for n in d.get("node", [])]
    for i in sorted({i for i in ids if ids.count(i) > 1}):
        err.add(i, "duplicate id")
    if not err:
        gr = Graph(d)
        check_nodes(gr, err)
        check_flows(gr, err)
        check_event_nodes(gr, err)
        opener, pred, flow_opener = openers(gr)
        check_pop_to(gr, err, opener)
        check_reachability(gr, err)
        counts = check_back_chains(gr, err, opener, pred, flow_opener)
        check_exception_tables(gr, err, (path.parent / "navigation.md").read_text(encoding="utf-8"))
        print(f"{len(gr.nodes)} nodes, {len(gr.events)} global events; "
              f"{len(gr.meta['back_exceptions'])} exceptions to B, {len(gr.meta['home_exceptions'])} to HOME")
        print(f"return to Home: by B {counts['B']}, by B then HOME menu > Home, their own events or the flow's rule "
              f"{counts['menu']}, by their own events {counts['events']}")
    for e in err:
        print("  " + e)
    print("ERRORS" if err else "OK")
    sys.exit(1 if err else 0)


if __name__ == "__main__":
    main()
