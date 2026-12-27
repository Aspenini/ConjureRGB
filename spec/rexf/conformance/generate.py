"""A small REXF 1.0 reader written from SPECIFICATION.md, used to produce cases.json.

It favours closeness to the text over speed and assumes valid documents.
"""

import json
import math
import pathlib
import random
import sys

HERE = pathlib.Path(__file__).parent


def frac(v):
    return v - math.floor(v)


def clamp(v, lo=0.0, hi=1.0):
    return max(lo, min(hi, v))


# --- §5 colours, §8.3 easing, §8.4 mixing -----------------------------------------------------

def parse(text):
    parts = [int(text[i:i + 2], 16) / 255 for i in range(1, len(text), 2)]
    return parts if len(parts) == 4 else parts + [1.0]


def linear(c):
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def encode(c):
    return 12.92 * c if c <= 0.0031308 else 1.055 * c ** (1 / 2.4) - 0.055


def cbrt(v):
    return math.copysign(abs(v) ** (1 / 3), v)


def to_space(space, c):
    if space == "srgb":
        return c[:3]
    r, g, b = map(linear, c[:3])
    if space == "linear-srgb":
        return [r, g, b]
    l = cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b)
    m = cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b)
    s = cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b)
    return [0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
            1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
            0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s]


def from_space(space, v):
    if space == "srgb":
        return v
    if space == "oklab":
        L, a, b = v
        l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3
        m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3
        s = (L - 0.0894841775 * a - 1.2914855480 * b) ** 3
        v = [4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
             -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
             -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s]
    return [encode(clamp(c)) for c in v]


def mix(space, a, b, k):
    pairs = zip(to_space(space, a), to_space(space, b))
    return from_space(space, [p + (q - p) * k for p, q in pairs]) + [a[3] + (b[3] - a[3]) * k]


def ease(e, p):
    if isinstance(e, str):
        return {
            "linear": p,
            "hold": 1.0 if p >= 1 else 0.0,
            "ease-in": p ** 2,
            "ease-out": p * (2 - p),
            "ease-in-out": p ** 2 * (3 - 2 * p),
            "sine": 0.5 - 0.5 * math.cos(math.pi * p),
        }[e]
    if e["type"] == "exponential":
        return (1 - math.exp(-e["rate"] * p)) / (1 - math.exp(-e["rate"]))
    if e["type"] == "steps":
        return math.floor(p * e["count"]) / e["count"]
    x1, y1, x2, y2 = e["points"]
    curve = lambda a, b, s: 3 * (1 - s) ** 2 * s * a + 3 * (1 - s) * s * s * b + s ** 3
    lo, hi = 0.0, 1.0
    while hi - lo > 1e-12:
        mid = (lo + hi) / 2
        lo, hi = (mid, hi) if curve(x1, x2, mid) < p else (lo, mid)
    return curve(y1, y2, lo)


class Reader:
    def __init__(self, doc, values):
        self.doc = doc
        self.params = {p["id"]: (p, values.get(p["id"], p["default"])) for p in doc.get("parameters", [])}

    # --- §6 parameters ---
    def parameter_number(self, name):
        p, v = self.params[name]
        if p["type"] == "number":
            ok = isinstance(v, (int, float)) and not isinstance(v, bool)
            return clamp(v if ok else p["default"], p["min"], p["max"])
        if p["type"] == "boolean":
            return float(v if isinstance(v, bool) else p["default"])
        options = {o["id"]: o["value"] for o in p["options"]}
        return options.get(v if isinstance(v, str) else None, options[p["default"]])

    # --- §8.2 tracks ---
    def track(self, spec, u, read, blend):
        keys = spec["keyframes"]
        w = 1.0 if u >= 1 else frac(u * spec.get("repeat", 1))
        i = max((i for i, k in enumerate(keys) if k["at"] <= w), default=None)
        if i is None:
            return read(keys[0]["value"], u)
        if i + 1 == len(keys):
            return read(keys[i]["value"], u)
        a, b = keys[i], keys[i + 1]
        k = ease(a.get("easing", "linear"), (w - a["at"]) / (b["at"] - a["at"]))
        return blend(read(a["value"], u), read(b["value"], u), k)

    def number(self, spec, u):
        if isinstance(spec, dict) and "param" in spec:
            return self.parameter_number(spec["param"]) * spec.get("scale", 1) + spec.get("offset", 0)
        if isinstance(spec, dict):
            return self.track(spec, u, self.number, lambda a, b, k: a + (b - a) * k)
        return float(spec)

    def color(self, spec, u):
        if isinstance(spec, str):
            return parse(spec)
        if "param" in spec:
            return parse(self.params[spec["param"]][1])
        if "palette" in spec:
            return self.palette(spec["palette"], self.number(spec["at"], u))
        space = spec.get("interpolation", "srgb")
        return self.track(spec, u, self.color, lambda a, b, k: mix(space, a, b, k))

    # --- §7 palettes ---
    def palette(self, p, s):
        if isinstance(p, str):
            p = self.doc["palettes"][p]
        stops, wrap = p["stops"], p.get("wrap", "repeat")
        if isinstance(stops, dict):
            stops = self.params[stops["param"]][1]
        n = len(stops)
        spacing = n if wrap == "repeat" else max(n - 1, 1)
        stops = [(c["at"], parse(c["color"])) if isinstance(c, dict) else (i / spacing, parse(c))
                 for i, c in enumerate(stops)]
        if wrap == "repeat":
            s = frac(s)
        elif wrap == "clamp":
            s = clamp(s)
        else:
            m = s - 2 * math.floor(s / 2)
            s = m if m <= 1 else 2 - m
        before = [c for c in stops if c[0] <= s]
        a = before[-1] if before else None
        b = stops[len(before)] if len(before) < n else None
        if a is None or b is None:
            if wrap != "repeat":
                return stops[0][1] if a is None else stops[-1][1]
            if a is None:
                s += 1
            a, b = stops[-1], (stops[0][0] + 1, stops[0][1])
        p01 = (s - a[0]) / (b[0] - a[0]) if b[0] != a[0] else 0.0
        return mix(p.get("interpolation", "srgb"), a[1], b[1], ease(p.get("easing", "linear"), p01))

    # --- §8.1 loops ---
    def progress(self, t):
        v = max(t, 0) / self.doc["duration"]
        loop = self.doc.get("loop", {})
        mode, count = loop.get("mode", "repeat"), loop.get("count")
        if mode == "once":
            return min(v, 1.0)
        if mode == "repeat":
            return 1.0 if count and v >= count else frac(v)
        if count and v >= count:
            return float(count % 2)
        m = v - 2 * math.floor(v / 2)
        return m if m <= 1 else 2 - m

    # --- §9 layers ---
    def layer_color(self, layer, u, x, y):
        if layer["type"] == "solid":
            return self.color(layer["color"], u)
        cx, cy = (self.number(c, u) for c in layer.get("center", [0.5, 0.5]))
        dx, dy = x - cx, y - cy
        degrees = self.number(layer.get("angle", 0), u)
        shape = layer.get("shape", "linear")
        if shape == "linear":
            d = dx * math.cos(math.radians(degrees)) + dy * math.sin(math.radians(degrees)) + 0.5
        elif shape == "radial":
            d = 2 * math.sqrt(dx * dx + dy * dy)
        else:
            d = frac((math.degrees(math.atan2(dy, dx)) - degrees) / 360)
        s = d * self.number(layer.get("frequency", 1), u) - self.number(layer.get("phase", 0), u)
        return self.palette(layer["palette"], s)

    def sample(self, t, x, y):
        u = self.progress(t)
        background = self.color(self.doc.get("background", "#000000"), u)
        out = [c * background[3] for c in background[:3]]
        for layer in self.doc["layers"]:
            if self.number(layer.get("visible", 1), u) < 0.5:
                continue
            c = self.layer_color(layer, u, x, y)
            a = clamp(c[3] * clamp(self.number(layer.get("opacity", 1), u)))
            blend = {
                "normal": lambda b, s: s,
                "add": lambda b, s: min(b + s, 1),
                "multiply": lambda b, s: b * s,
                "screen": lambda b, s: 1 - (1 - b) * (1 - s),
            }[layer.get("blend", "normal")]
            out = [clamp(b * (1 - a) + blend(b, s) * a) for b, s in zip(out, c)]
        return "#" + "".join("%02x" % math.floor(255 * c + 0.5) for c in out)


# --- cases ------------------------------------------------------------------------------------

def solid(name, color, duration=2, **document):
    return {"rexf": "1.0", "metadata": {"name": name}, "duration": duration, **document,
            "layers": [{"type": "solid", "color": color}]}


def grey(easing="linear", **track):
    return {"keyframes": [{"at": 0, "value": "#000000", "easing": easing},
                          {"at": 1, "value": "#ffffff"}], **track}


def cases():
    rng = random.Random(1)
    spots = lambda duration, n: [(round(rng.uniform(0, duration * 2.5), 3), round(rng.random(), 3),
                                  round(rng.random(), 3)) for _ in range(n)]
    file = lambda name, n, duration, **parameters: {
        "name": f"{name} example" + (" with parameters" if parameters else ""),
        "file": f"../examples/{name}.rexf", "parameters": parameters, "samples": spots(duration, n)}
    yield file("minimal", 2, 1)
    yield file("keyframes", 16, 4)
    yield file("layers", 40, 8)
    yield file("layers", 30, 8, bands=99, direction="down", glow=False, tint="#ff00ff",
               colors=["#ff0000", "#00ff00", "#0000ff", "#ffffff"])
    yield file("layers", 10, 8, bands="wrong type", direction="unknown", glow=1)

    here = lambda *times: [(t, 0.5, 0.5) for t in times]
    boundary = here(0, 0.5, 1.5, 2, 2.5, 4, 5.5, 6, 7)
    for loop in ({"mode": "repeat"}, {"mode": "ping-pong"}, {"mode": "once"},
                 {"mode": "repeat", "count": 2}, {"mode": "ping-pong", "count": 2},
                 {"mode": "ping-pong", "count": 3}):
        name = "loop " + " ".join(str(v) for v in loop.values())
        yield {"name": name, "document": solid(name, grey(), loop=loop), "samples": boundary}
    yield {"name": "track repeat", "document": solid("r", grey(repeat=4), loop={"mode": "once"}),
           "samples": here(0, 0.125, 0.25, 0.5, 0.8, 1.99, 2, 3)}
    for easing in ("linear", "hold", "ease-in", "ease-out", "ease-in-out", "sine",
                   {"type": "exponential", "rate": 2.5}, {"type": "exponential", "rate": -6},
                   {"type": "steps", "count": 5},
                   {"type": "cubic-bezier", "points": [0.25, 0.1, 0.25, 1]}):
        name = "easing " + (easing if isinstance(easing, str) else easing["type"])
        yield {"name": name, "document": solid(name, grey(easing)),
               "samples": here(0, 0.15, 0.51, 0.93, 1.3, 1.77, 1.99)}
    for space in ("srgb", "linear-srgb", "oklab"):
        track = {"interpolation": space, "keyframes": [
            {"at": 0, "value": "#ff0000"}, {"at": 0.5, "value": "#00ff40"}, {"at": 1, "value": "#2000ff"}]}
        yield {"name": f"mixing {space}", "document": solid(space, track),
               "samples": here(0, 0.2, 0.5, 0.8, 1, 1.2, 1.5, 1.8)}
    jump = {"keyframes": [{"at": 0.25, "value": "#204060"}, {"at": 0.5, "value": "#ffffff"},
                          {"at": 0.5, "value": "#000000"}, {"at": 0.75, "value": "#804020"}]}
    yield {"name": "keyframes that start late, jump and end early", "document": solid("jump", jump),
           "samples": here(0, 0.3, 0.7, 0.95, 1, 1.2, 1.6, 1.9)}
    for wrap in ("repeat", "mirror", "clamp"):
        for stops in (["#ff0000", "#00ff00", "#0000ff"], ["#8040c0"],
                      [{"color": "#ff8000", "at": 0.2}, {"color": "#0080ff", "at": 0.6}]):
            document = {"rexf": "1.0", "metadata": {"name": wrap}, "duration": 1, "layers": [
                {"type": "gradient", "palette": {"stops": stops, "wrap": wrap}, "frequency": 3, "phase": 1.1}]}
            kind = "positioned" if isinstance(stops[0], dict) else f"{len(stops)} colours"
            yield {"name": f"palette {wrap}, {kind}", "document": document,
                   "samples": [(0, round(i * 0.137 - 0.2, 3), 0.5) for i in range(11)]}


INVALID = [
    ("no version", {"metadata": {"name": "x"}, "duration": 1, "layers": [{"type": "solid", "color": "#000000"}]}),
    ("future major version", {**solid("x", "#000000"), "rexf": "2.0"}),
    ("empty name", solid(" ", "#000000")),
    ("zero duration", solid("x", "#000000", duration=0)),
    ("negative duration", solid("x", "#000000", duration=-1)),
    ("no layers", {**solid("x", "#000000"), "layers": []}),
    ("too many layers", {**solid("x", "#000000"), "layers": [{"type": "solid", "color": "#000000"}] * 33}),
    ("unknown layer type", {**solid("x", "#000000"), "layers": [{"type": "script", "code": "x"}]}),
    ("short colour", solid("x", "#fff")),
    ("named colour", solid("x", "red")),
    ("missing parameter", solid("x", {"param": "nope"})),
    ("parameter of the wrong type", solid("x", {"param": "n"}, parameters=[
        {"id": "n", "type": "number", "min": 0, "max": 1, "default": 0}])),
    ("default out of range", solid("x", "#000000", parameters=[
        {"id": "n", "type": "number", "min": 0, "max": 1, "default": 2}])),
    ("duplicate parameter", solid("x", "#000000", parameters=[
        {"id": "a", "type": "boolean", "default": True}] * 2)),
    ("missing palette", solid("x", {"palette": "nope", "at": 0})),
    ("some stops without positions", solid("x", {"palette": {"stops": ["#000000", {"color": "#ffffff", "at": 1}]}, "at": 0})),
    ("empty palette", solid("x", {"palette": {"stops": []}, "at": 0})),
    ("keyframes out of order", solid("x", {"keyframes": [
        {"at": 0.5, "value": "#000000"}, {"at": 0.2, "value": "#ffffff"}]})),
    ("keyframe outside the pass", solid("x", {"keyframes": [{"at": 1.5, "value": "#000000"}]})),
    ("nested keyframes", solid("x", {"keyframes": [{"at": 0, "value": grey()}]})),
    ("unknown easing", solid("x", grey("bounce"))),
    ("exponential rate of zero", solid("x", grey({"type": "exponential", "rate": 0}))),
    ("zero loop count", solid("x", "#000000", loop={"count": 0})),
    ("unsupported required extension", solid("x", "#000000", extensionsRequired=["ACME_script"])),
]


def main():
    out = {"specification": "1.0", "tolerance": 1, "cases": [], "invalid": [
        {"name": name, "document": document} for name, document in INVALID]}
    for case in cases():
        document = case.get("document") or json.loads((HERE / case["file"]).read_text("utf-8"))
        values = {k: v for k, v in case.get("parameters", {}).items()}
        # §6.2: colour and palette values of the wrong type fall back; none are used here.
        reader = Reader(document, values)
        case["samples"] = [[t, x, y, reader.sample(t, x, y)] for t, x, y in case["samples"]]
        if not case.get("parameters"):
            case.pop("parameters", None)
        out["cases"].append(case)
    rows = lambda items: ",\n".join("    " + json.dumps(i, separators=(", ", ": ")) for i in items)
    text = ('{\n  "specification": "1.0",\n  "tolerance": 1,\n  "cases": [\n' + rows(out["cases"])
            + '\n  ],\n  "invalid": [\n' + rows(out["invalid"]) + "\n  ]\n}\n")
    target = HERE / "cases.json"
    if "--check" in sys.argv:
        sys.exit(0 if target.read_text("utf-8") == text else "cases.json is out of date")
    target.write_text(text, "utf-8", newline="\n")
    print(sum(len(c["samples"]) for c in out["cases"]), "samples,", len(INVALID), "invalid documents")


main()
