"""Check docs/design/navigation.toml against the schema and invariants of navigation.md#navigation-graph.

    python3 tools/navigation/check.py docs/design/navigation.toml

The sets below are those of navigation.md#schema: a change to one is a change to both. The
invariants are numbered as in navigation.md#invariants. Exits with status 1 on any error.
"""

import itertools
import re
import sys
import tomllib
from pathlib import Path

# Schema (navigation.md#schema).
TOP = {"meta", "global_event", "node"}
META = {"version", "root", "start", "home_menu", "playing", "writes", "back_exceptions", "home_exceptions"}
VERSION = 3
GLOBAL = {"event", "phases", "when", "target", "over", "effect"}
GLOBAL_REQUIRED = {"event", "phases", "target", "over"}
NODE = {"id", "kind", "template", "phase", "flow", "step", "trigger", "event", "spec", "entry", "back",
        "back_reason", "back_exception_if", "back_exception_reason", "back_hint", "back_inner", "home",
        "home_else", "home_reason", "home_hint", "action"}
NODE_REQUIRED = {"id", "kind", "spec", "entry", "back", "home"}
ENTRY = {"fresh", "return"}
ACTION = {"button", "on", "when", "target", "effect", "hint", "hint_in", "clears_stack", "closes_layers"}
ACTION_REQUIRED = {"button", "hint"}

KIND = {"screen", "layer", "step"}
TEMPLATE = {f"T{i}" for i in range(1, 8)} | {"boot", "recovery", "plymouth", "layer", "none"}
PHASE = {"shell", "first-boot", "installer", "boot", "failure", "shutdown"}
EVENT_PHASES = {"shell", "first-boot", "installer"}
TRIGGER = {"action", "event"}
FRESH = {"first", "current-value", "safe-choice", "primary-action", "none"}
RETURN = {"opener", "current-value", "stable-id", "fresh", "none"}
BACK = {"pop", "previous-step", "flow-opener", "none"}
HOME = {"menu", "close", "close-all", "deferred", "none"}
HOME_ELSE = {"menu"}
BACK_EXCEPTION_IF = {"first shown step"}
BUTTONS = {"A", "Y", "option", "L1", "R1", "L2", "R2", "left-right", "up-down"}
ON_KINDS = {"game", "tile", "button", "entry", "row"}
GAME_STATES = {"not-suspended", "suspended", "other-while-suspended"}
TARGET_KEYWORDS = {"pop", "previous-step", "flow-opener", "menu-underlay-or-home"}
HINT_IN = {"header"}
OVER = {"current", "home-menu-if-playing"}
CONDITIONS = {"first-boot", "installer", "shutting-down", "write-in-progress", "home-recent", "home-menu-open",
              "game-open", "game-paused", "playing", "launching", "two-screen-game", "backlight",
              "sleep-available", "battery-low", "several-drives", "no-internal-drive", "drive-with-games",
              "copy-running", "selection-fits", "update-stage-shown", "toggled-on", "controller-confirmed"}
NAME = re.compile(r"^[a-z0-9]+(-[a-z0-9]+)*$")

# The one node that hints HOME (navigation.md#button-grammar).
HOME_HINT_NODE = "Controller test"
# Hints of A by the role of the focused element (navigation.md#button-grammar).
TOGGLE_FORBIDDEN = {"Choose", "Edit"}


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


# ---- schema: keys, required keys and values (invariants 9 and 13)

def check_schema(d, err):
    for k in sorted(set(d) - TOP):
        err.add("file", f"undocumented table `{k}`")
    meta = d.get("meta", {})
    check_keys(err, "meta", meta, META, META)
    if meta.get("version") != VERSION:
        err.add("meta", f"version {meta.get('version')!r} is not {VERSION}")
    for g in d.get("global_event", []):
        where = f"global_event {g.get('event')}"
        check_keys(err, where, g, GLOBAL, GLOBAL_REQUIRED)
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


def check_enum(err, where, key, v, allowed):
    if v is not None and v not in allowed:
        err.add(where, f"undocumented value {key} = {v!r}")


def check_when(err, where, when):
    for atom, _ in atoms(when):
        if atom not in CONDITIONS:
            err.add(where, f"undocumented condition {atom!r}")


def check_node_schema(err, n):
    i = n.get("id", "?")
    check_keys(err, i, n, NODE, NODE_REQUIRED)
    check_enum(err, i, "kind", n.get("kind"), KIND)
    check_enum(err, i, "template", n.get("template"), TEMPLATE)
    for p in phases(n):
        check_enum(err, i, "phase", p, PHASE)
    check_enum(err, i, "trigger", n.get("trigger"), TRIGGER)
    if (n.get("trigger") == "event") != ("event" in n):
        err.add(i, "`trigger = \"event\"` and `event` go together")
    entry = n.get("entry", {})
    check_keys(err, f"{i} entry", entry, ENTRY, ENTRY)
    fresh = entry.get("fresh", "")
    if fresh not in FRESH and not fresh.startswith("fixed:"):
        err.add(i, f"undocumented value entry.fresh = {fresh!r}")
    check_enum(err, i, "entry.return", entry.get("return"), RETURN)
    check_enum(err, i, "back", n.get("back"), BACK)
    check_enum(err, i, "home", n.get("home"), HOME)
    check_enum(err, i, "home_else", n.get("home_else"), HOME_ELSE)
    check_enum(err, i, "back_exception_if", n.get("back_exception_if"), BACK_EXCEPTION_IF)
    if "step" in n and not (isinstance(n["step"], int) and n["step"] >= 1):
        err.add(i, "step is a number from 1")
    for a in n.get("action", []):
        where = f"{i} action {a.get('button')}"
        check_keys(err, where, a, ACTION, ACTION_REQUIRED)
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
        if "on" in a:
            kind, _, name = a["on"].partition(":")
            if kind not in ON_KINDS or (kind == "game" and name and name not in GAME_STATES):
                err.add(where, f"undocumented value on = {a['on']!r}")
        check_when(err, where, a.get("when"))
        check_enum(err, where, "hint_in", a.get("hint_in"), HINT_IN)
        for k in ("clears_stack", "closes_layers"):
            if k in a and a[k] is not True:
                err.add(where, f"{k} is true or absent")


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
        return n["home"] == "menu" or n.get("home_else") == "menu"

    def facts(self, i, phase):
        """What the node and the phase decide about the conditions of navigation.md#schema."""
        f = {"first-boot": phase == "first-boot", "installer": phase == "installer",
             "shutting-down": phase == "shutdown", "playing": i == self.playing,
             "home-menu-open": i == self.home_menu}
        if i in self.meta["writes"]:
            f["write-in-progress"] = True
        elif phase != "shell":
            f["write-in-progress"] = False
        if phase != "shell":
            f["sleep-available"] = False
        return f

    def applies(self, g, i):
        """A global event applies to every node of its phases where its condition can hold, except
        the nodes that events open and its own target."""
        n = self.nodes[i]
        if n.get("trigger") == "event" or i == g["target"]:
            return False
        return any(holds(g.get("when"), self.facts(i, p)) is not False
                   for p in phases(n) if p in g["phases"])

    def opened_over(self, g, i):
        return self.home_menu if g["over"] == "home-menu-if-playing" and i == self.playing else i


def check_nodes(gr, err):
    """Invariants 2, 3, 6, 7 and 8, and the hint rules by role."""
    m, N = gr.meta, gr.nodes
    for k in ("root", "start", "home_menu", "playing"):
        if m[k] not in N:
            err.add("meta", f"{k} names no node")
    for i in m["writes"]:
        if i not in N:
            err.add("meta", f"writes names no node {i!r}")
    for g in gr.events:
        if g["target"] not in N:
            err.add(f"global_event {g['event']}", f"target missing {g['target']}")
    for i, n in N.items():
        b, h = n["back"], n["home"]
        if b == "none" and not n.get("back_reason"):
            err.add(i, "back = none without back_reason")
        if (b == "none") != (i in m["back_exceptions"]):
            err.add(i, "back_exceptions mismatch")
        if "back_exception_if" in n:
            if b == "none":
                err.add(i, "conditional exception on a node whose B does nothing")
            if not n.get("back_exception_reason"):
                err.add(i, "back_exception_if without back_exception_reason")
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
        if "home_hint" in n and i != HOME_HINT_NODE:
            err.add(i, f"home_hint outside {HOME_HINT_NODE}")
        if (n["kind"] == "step") != bool(n.get("flow")):
            err.add(i, "kind = step and flow go together")
        if "step" in n and not n.get("flow"):
            err.add(i, "step outside a flow")
        uses_previous = b == "previous-step" or any(a.get("target") == "previous-step" for a in gr.actions(i))
        if uses_previous and gr.in_shell(i):
            err.add(i, "previous-step in the shell")
        for a in gr.actions(i):
            check_action(gr, err, i, a)
        check_hint_count(gr, err, i)


def check_action(gr, err, i, a):
    n, N = gr.nodes[i], gr.nodes
    t, b, hint = a.get("target"), a["button"], a["hint"]
    ids = pop_to_ids(t) if t else None
    if ids is not None:
        for x in ids:
            if x not in N:
                err.add(i, f"pop-to names no node {x!r}")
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
        expected = role_hint(a)
        if expected is not None and not expected(hint):
            err.add(i, f"A on {a['on']} reads {hint!r}")


def role_hint(a):
    """The rule for the label of A on the focused element's role, or None when the role leaves it free."""
    kind, _, name = a["on"].partition(":")
    if kind == "entry" or (kind == "row" and name == "section"):
        return lambda h: h == "Choose"
    if kind == "row" and name == "field":
        return lambda h: h == "Edit"
    if kind == "row" and name == "toggle":
        return lambda h: h not in TOGGLE_FORBIDDEN
    if kind == "row" and "target" in a:
        return lambda h: h == "Choose"
    if kind == "button":
        return lambda h: h in (name, "Open")
    if kind == "tile":
        return lambda h: h == "Open"
    return None


def accepts(on, element):
    return on is None or on == element or (element is not None and on == element.partition(":")[0])


def check_hint_count(gr, err, i):
    """Invariant 8: at most three labels for any focused element, whatever the conditions."""
    n = gr.nodes[i]
    fixed = set()
    if n["back"] != "none":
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
        if gr.nodes[t]["back"] == "none" and not any(is_event(a) for a in gr.actions(t)):
            err.add(t, "opened by a global event, with no B and no event that closes it")
    event_action_targets = {a.get("target") for i in gr.nodes for a in gr.actions(i) if is_event(a)}
    for i, n in gr.nodes.items():
        if n.get("trigger") == "event" and i != gr.start:
            if i not in gr.event_targets and i not in event_action_targets:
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
                if not is_event(a) and not a.get("closes_layers"):
                    direct[t].add(gr.root if a.get("clears_stack") else i)
    opener = {i: set(o) for i, o in direct.items()}
    for g in gr.events:
        for i in N:
            if gr.applies(g, i):
                opener[g["target"]].add(gr.opened_over(g, i))
    for i, n in N.items():
        if n["home"] == "menu" and i != hm:
            opener[hm].add(i)
    for i, n in N.items():
        if n.get("home_else") == "menu":  # the dialog closes and the HOME menu opens in its place
            opener[hm] |= opener[i] - {hm}

    def under(i, seen=()):
        if N[i]["kind"] != "layer":
            return {i}
        return set().union(*(under(o, seen + (i,)) for o in opener[i] if o not in seen))

    for i in N:
        for a in gr.actions(i):
            if a.get("closes_layers") and a.get("target") in N and not is_event(a):
                opener[a["target"]] |= under(i)
    flow_opener = {}
    for flow in {n["flow"] for n in N.values() if n.get("flow")}:
        members = {i for i, n in N.items() if n.get("flow") == flow}
        flow_opener[flow] = set().union(*(direct[i] for i in members)) - members
        for i in members:
            if not opener[i]:
                opener[i] = set(flow_opener[flow])
    changed = True
    while changed:  # a state reached only by events replaces the one it came from
        changed = False
        for i, n in N.items():
            if not opener[i] and n.get("trigger") != "event" and pred[i]:
                opener[i] = set().union(*(opener[p] for p in pred[i]))
                changed = bool(opener[i]) or changed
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
    """A `pop-to` target names a node under this one on the stack."""
    for i in gr.nodes:
        for a in gr.actions(i):
            ids = pop_to_ids(a.get("target") or "")
            if ids and not set(ids) & ancestors(opener, i):
                err.add(i, f"pop-to {ids}: no such node under it")


def reachable(gr, start):
    seen, todo = {start}, [start]
    while todo:
        i = todo.pop()
        targets = [gr.root if a.get("target") == "menu-underlay-or-home" else a.get("target")
                   for a in gr.actions(i)]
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
        if n["back"] == "previous-step" and not previous_step(gr, pred, i):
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
        return not gr.in_shell(x) or gr.can_menu(x) or (N[x]["home"] == "deferred" and leaves(gr, x))

    counts = {"B": 0, "menu": 0, "events": 0}
    for i, n in N.items():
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
        "Exceptions to B": set(m["back_exceptions"]) | {i for i, n in N.items() if "back_exception_if" in n},
        "Exceptions to HOME": set(m["home_exceptions"]) | {i for i, n in N.items() if n["home"] == "close-all"},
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
    if len(sys.argv) != 2:
        sys.exit("usage: check.py <navigation.toml>")
    path = Path(sys.argv[1])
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
        print(f"return to Home: by B {counts['B']}, by B then HOME menu > Home or the flow's own rule "
              f"{counts['menu']}, by their own events {counts['events']}")
    for e in err:
        print("  " + e)
    print("ERRORS" if err else "OK")
    sys.exit(1 if err else 0)


if __name__ == "__main__":
    main()
