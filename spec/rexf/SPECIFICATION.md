# RGB Effect Exchange Format (REXF)

**Version 1.0** · File extension `.rexf` · Media type `application/vnd.rexf+json` (unregistered)

REXF describes an RGB lighting effect as data: which colours appear, where and when. It says
nothing about the application that plays it, the hardware that shows it or the operating system.
A reader needs only a JSON parser and the arithmetic in this document.

This specification text is available under [CC-BY-4.0](https://creativecommons.org/licenses/by/4.0/).
The schema, examples and conformance data beside it are dedicated to the public domain under
[CC0-1.0](https://creativecommons.org/publicdomain/zero/1.0/).

## Contents

1. [Conventions](#1-conventions)
2. [What is not in a file](#2-what-is-not-in-a-file)
3. [Encoding](#3-encoding)
4. [Document](#4-document)
5. [Colours](#5-colours)
6. [Parameters](#6-parameters)
7. [Palettes](#7-palettes)
8. [Time](#8-time)
9. [Layers and space](#9-layers-and-space)
10. [Output](#10-output)
11. [Validity](#11-validity)
12. [Versions and extensions](#12-versions-and-extensions)
13. [Conformance](#13-conformance)

## 1. Conventions

**MUST**, **MUST NOT**, **SHOULD** and **MAY** are used as in RFC 2119. A *writer* produces files. A
*reader* loads and samples them. The *host* is the application around a reader.

All arithmetic is on real numbers; readers SHOULD use IEEE 754 binary64. `frac(v)` is `v - floor(v)`,
which is never negative. `clamp(v, lo, hi)` limits `v` to `lo..hi`. `lerp(a, b, k)` is `a + (b - a) * k`.
Ranges written `a..b` include both ends.

## 2. What is not in a file

A file MUST NOT carry anything specific to one machine: hardware identifiers, which devices are on,
communication protocols, per-device brightness or colour correction, LED layouts, or what happens
when an application exits. Hosts keep those in their own configuration.

Playback speed, overall brightness and pausing also belong to the host. A host changes speed by
scaling the time it passes to the reader, and brightness by scaling the reader's output.

Files contain no code. Version 1 has no scripts, expressions, includes, or references to other files
or network resources. Loading a file never causes a reader to fetch or run anything.

## 3. Encoding

A file is one JSON value (RFC 8259) encoded as UTF-8. Writers MUST NOT write a byte-order mark;
readers SHOULD ignore one. Readers MUST accept files of up to 1 MiB (1 048 576 bytes) and MAY reject
larger ones. Member names are case-sensitive. If an object repeats a member name the file is invalid
in principle, but readers are not required to detect it.

## 4. Document

| Member | Type | Default | Meaning |
| --- | --- | --- | --- |
| `rexf` | string | required | Specification version, `"1.0"` |
| `metadata` | object | required | See §4.1 |
| `colorSpace` | string | `"srgb"` | Space of all colours; `"srgb"` is the only value in version 1 |
| `duration` | number | required | Length of one pass in seconds; greater than 0, at most 86 400 |
| `loop` | object | repeat forever | See §8.1 |
| `parameters` | array | `[]` | See §6; order is the order to present them in |
| `palettes` | object | `{}` | Named palettes (§7) |
| `background` | colour source | `"#000000"` | What the first layer is composited onto |
| `layers` | array | required | 1 to 32 layers (§9), bottom first |
| `extensionsUsed`, `extensionsRequired`, `extensions` | | empty | See §12.3 |

### 4.1 Metadata

| Member | Type | Meaning |
| --- | --- | --- |
| `name` | string, required | Display name; not empty |
| `id` | string | Stable identifier, reverse-DNS style, e.g. `org.example.sunset` |
| `description` | string | One or two sentences |
| `authors` | array of `{ "name", "url"? }` | Who made the effect |
| `license` | string | SPDX licence expression covering the effect itself. Writers SHOULD include it |
| `version` | string | The author's own revision label |
| `tags` | array of strings | Free-form keywords |

Metadata never affects the colours produced. Readers MUST treat every string as plain text.

## 5. Colours

A colour is written `#RRGGBB` or `#RRGGBBAA` in hexadecimal, either case. Each pair divided by 255
gives a component in `0..1`. `R`, `G` and `B` are gamma-encoded sRGB (IEC 61966-2-1). Alpha is
*straight* (not premultiplied) and is 1 when absent.

A **colour source** is any of:

| Form | Value |
| --- | --- |
| `"#ff8000"` | That colour |
| `{ "param": id }` | The value of a `color` parameter |
| `{ "palette": palette, "at": number source }` | The palette (§7) read at that position |
| `{ "keyframes": […], "repeat"?, "interpolation"? }` | A colour that changes over time (§8.2) |

## 6. Parameters

A parameter is a setting its author exposes. Every parameter has:

| Member | Meaning |
| --- | --- |
| `id` | 1–64 characters of `A–Z a–z 0–9 - _`, starting with a letter; unique in the file |
| `type` | One of the types below |
| `label`, `description` | Optional display text; the label defaults to the id |
| `default` | Required; the value used until someone picks another |

| `type` | Other members | A value is | Used as |
| --- | --- | --- | --- |
| `number` | `min`, `max` (required, `min < max`), `step`, `unit` | a number | number |
| `boolean` | | `true` or `false` | number: 1 or 0 |
| `choice` | `options`: 1–32 of `{ "id", "label"?, "value" }` | an option's `id` | number: its `value` |
| `color` | | a colour string | colour |
| `palette` | `minStops` (default 1), `maxStops` (default 64) | a list of stops (§7.1) | palette stops |

### 6.1 Number sources

A **number source** is any of:

| Form | Value |
| --- | --- |
| `0.5` | That number |
| `{ "param": id, "scale"?: s, "offset"?: o }` | `p * s + o`, where `p` is the parameter as a number; `s` defaults to 1 and `o` to 0 |
| `{ "keyframes": […], "repeat"? }` | A number that changes over time (§8.2) |

### 6.2 Supplied values

Hosts MAY supply a value for any parameter. A number outside `min..max` is clamped to it. A value of
the wrong type, an unknown option, or a list of stops that breaks §7.1 or the stop limits is replaced
by the default. `step` and `unit` are presentation hints and MUST NOT change a supplied value.

## 7. Palettes

A palette is an object, or the name of a member of the document's `palettes`.

| Member | Type | Default | Meaning |
| --- | --- | --- | --- |
| `stops` | list of stops, or `{ "param": id }` | required | The colours |
| `interpolation` | string | `"srgb"` | Space to mix neighbours in (§8.4) |
| `easing` | easing | `"linear"` | Shapes the blend between each pair of neighbours (§8.3) |
| `wrap` | string | `"repeat"` | What happens outside `0..1`: `repeat`, `mirror` or `clamp` |

### 7.1 Stops

A stop is a colour string, or `{ "color": colour, "at": position }` with a position in `0..1`. A list
has 1 to 64 stops. Either all stops have positions, which MUST NOT decrease, or none do.

Without positions, stop `i` of `n` (counting from 0) is at:

- `i / n` when `wrap` is `repeat`, leaving room for the last colour to blend back into the first;
- `i / max(n - 1, 1)` otherwise, so the first and last colours sit at the two ends.

### 7.2 Reading a palette

To read a palette at any real position `s`:

1. Bring `s` into range. `repeat`: `s = frac(s)`. `clamp`: `s = clamp(s, 0, 1)`.
   `mirror`: `m = s - 2 * floor(s / 2)`, then `s = m` if `m <= 1`, otherwise `2 - m`.
2. Let `A` be the last stop whose position is `<= s`, and `B` the stop after it.
3. If `A` or `B` does not exist:
   - `clamp` and `mirror`: the result is the first stop's colour if there is no `A`, and the last
     stop's colour if there is no `B`.
   - `repeat`: `A` is the last stop and `B` is the first stop with 1 added to its position. If there
     was no `A`, add 1 to `s` as well.
4. `p = (s - A.at) / (B.at - A.at)`, or 0 if the two positions are equal.
5. The result is `A` mixed with `B` by `easing(p)` in the palette's space (§8.4).

## 8. Time

A reader is sampled at `t`, in seconds since the effect started. `t` is never negative; readers treat
a negative `t` as 0. The same file, parameter values and `t` always give the same colours: sampling
has no memory and no randomness, so frames may be skipped, repeated or computed out of order.

### 8.1 Loops

`loop` is `{ "mode": "repeat" | "ping-pong" | "once", "count"?: n }`, with `mode` defaulting to `repeat`.
`count` is a whole number of at least 1; absent means forever. `once` ignores it.

With `v = t / duration`, the **progress** `u` is:

| Mode | `u` |
| --- | --- |
| `repeat` | `frac(v)`. With a `count`, `1` once `v >= count` |
| `ping-pong` | `m = v - 2 * floor(v / 2)`; `m` if `m <= 1`, otherwise `2 - m`. With a `count`, once `v >= count`, `1` if `count` is odd and `0` if it is even |
| `once` | `min(v, 1)` |

So for `repeat`, the instant `t = duration` belongs to the start of the second pass. One `ping-pong`
pass is a single crossing: there and back is two.

### 8.2 Keyframes

A track is `{ "keyframes": [k0, k1, …], "repeat"?: n }`. `repeat` is a whole number in `1..1000`, default
1: the keyframes run through that many times in each pass.

A keyframe is `{ "at": position, "value": value, "easing"?: easing }`. There are 1 to 256 of them,
with positions in `0..1` that MUST NOT decrease. A value is a constant or a parameter; for colours it
may also be a palette read at a constant or parameter position. Keyframes MUST NOT be nested.

To evaluate a track at progress `u`:

1. `w = 1` if `u >= 1`, otherwise `w = frac(u * repeat)`.
2. Let `A` be the last keyframe whose position is `<= w`. If there is none, the result is the first
   keyframe's value.
3. Let `B` be the keyframe after `A`. If there is none, the result is `A`'s value.
4. `p = (w - A.at) / (B.at - A.at)` and `k = A.easing(p)`.
5. Numbers: `lerp(A, B, k)`. Colours: `A` mixed with `B` by `k` in the space named by the track's
   `interpolation`, default `"srgb"` (§8.4).

Two keyframes at the same position make a jump: the later one applies from that instant on.

### 8.3 Easing

An easing maps `p` in `0..1` to a new `p`. It belongs to the segment that *starts* at its keyframe.

| Easing | Result |
| --- | --- |
| `"linear"` | `p` |
| `"hold"` | `0` while `p < 1`, then `1` |
| `"ease-in"` | `p²` |
| `"ease-out"` | `p (2 - p)` |
| `"ease-in-out"` | `p² (3 - 2p)` |
| `"sine"` | `0.5 - 0.5 cos(πp)` |
| `{ "type": "exponential", "rate": r }` | `(1 - e^(-r p)) / (1 - e^(-r))`; `r` in `-100..100`, not 0. Positive rates start fast and settle |
| `{ "type": "steps", "count": n }` | `floor(p n) / n`; `n` a whole number in `1..1000` |
| `{ "type": "cubic-bezier", "points": [x1, y1, x2, y2] }` | `y` of the cubic Bézier curve (0,0) (x1,y1) (x2,y2) (1,1) where its `x` equals `p`; all four in `0..1`. Solve to within 10⁻⁶ in `x` |

### 8.4 Mixing colours

To mix colours `A` and `B` by `k`: convert both to the space, `lerp` each of the three components and
alpha, clamp to the range of the space where noted, and convert back.

- **`srgb`** mixes the gamma-encoded components as they are.
- **`linear-srgb`** converts each component with
  `L(c) = c / 12.92` if `c <= 0.04045`, otherwise `((c + 0.055) / 1.055)^2.4`, and back with
  `E(c) = 12.92 c` if `c <= 0.0031308`, otherwise `1.055 c^(1/2.4) - 0.055`.
- **`oklab`** converts to linear light with `L`, then

  ```
  l = cbrt(0.4122214708 r + 0.5363325363 g + 0.0514459929 b)
  m = cbrt(0.2119034982 r + 0.6806995451 g + 0.1073969566 b)
  s = cbrt(0.0883024619 r + 0.2817188376 g + 0.6299787005 b)
  L = 0.2104542553 l + 0.7936177850 m - 0.0040720468 s
  a = 1.9779984951 l - 2.4285922050 m + 0.4505937099 s
  b = 0.0259040371 l + 0.7827717662 m - 0.8086757660 s
  ```

  and back with

  ```
  l = (L + 0.3963377774 a + 0.2158037573 b)³
  m = (L - 0.1055613458 a - 0.0638541728 b)³
  s = (L - 0.0894841775 a - 1.2914855480 b)³
  r =  4.0767416621 l - 3.3077115913 m + 0.2309699292 s
  g = -1.2684380046 l + 2.6097574011 m - 0.3413193965 s
  b = -0.0041960863 l - 0.7034186147 m + 1.7076147010 s
  ```

  Clamp `r`, `g` and `b` to `0..1`, then apply `E`.

Alpha is mixed as it is in every space.

## 9. Layers and space

### 9.1 Coordinates

Effects are drawn on a canvas with `x` growing to the right and `y` growing **down**. The canvas is
the square from (0, 0), top left, to (1, 1), bottom right. Units are canvas widths and heights; there
are no pixels. Coordinates outside the square are valid and follow the same formulas.

How LEDs are placed on the canvas is up to the host. A host without layout information SHOULD spread
a device's LEDs evenly from `x = 0` to `x = 1` at `y = 0.5`, and place a single LED at (0.5, 0.5).

### 9.2 Layers

| Member | Type | Default | Meaning |
| --- | --- | --- | --- |
| `type` | string | required | `solid` or `gradient` |
| `name` | string | | Label for editors |
| `opacity` | number source | `1` | Clamped to `0..1` |
| `blend` | string | `"normal"` | `normal`, `add`, `multiply` or `screen` |
| `visible` | `true`, `false` or a number source without keyframes | `true` | The layer is skipped when this is below 0.5 |

Compositing starts from the background colour drawn over opaque black, then applies layers in order.
For a backdrop component `B`, the layer's component `S` and `a = clamp(S.alpha * opacity, 0, 1)`:

```
blended = S                      normal
          min(B + S, 1)          add
          B * S                  multiply
          1 - (1 - B)(1 - S)     screen
result  = clamp(B (1 - a) + blended * a, 0, 1)
```

This is done on gamma-encoded sRGB components. The result is always opaque.

### 9.3 `solid`

`color` (a colour source, required) covers the whole canvas.

### 9.4 `gradient`

| Member | Type | Default | Meaning |
| --- | --- | --- | --- |
| `palette` | palette or name | required | What to lay out |
| `shape` | string | `"linear"` | `linear`, `radial` or `angular` |
| `angle` | number source | `0` | Degrees; 0 points right, 90 points down |
| `frequency` | number source | `1` | Palette lengths across the canvas |
| `phase` | number source | `0` | Palette lengths to shift by |
| `center` | two number sources | `[0.5, 0.5]` | The gradient's centre |

With `dx = x - center[0]`, `dy = y - center[1]` and `θ` the angle:

| Shape | `d` |
| --- | --- |
| `linear` | `dx cos θ + dy sin θ + 0.5` |
| `radial` | `2 sqrt(dx² + dy²)`; `angle` has no effect |
| `angular` | `frac((atan2(dy, dx) - θ) / 360°)`, with `atan2(0, 0) = 0` |

The colour is the palette read at `d * frequency - phase` (§7.2). Increasing `phase` therefore moves
the pattern in the direction of `angle`, outwards, or clockwise. Whole-number changes of `phase` over
a pass loop without a seam when `wrap` is `repeat`.

## 10. Output

The result for a point is an opaque sRGB colour with components in `0..1`. A reader that delivers
8-bit components MUST use `floor(255 c + 0.5)`. Readers MAY deliver higher precision. Hosts apply
brightness, colour correction and channel order after this step.

## 11. Validity

### 11.1 Handling invalid files

A reader MUST reject a file that breaks a MUST in this document, that has a member of the wrong type,
or that refers to a parameter or palette that does not exist or has the wrong type. It MUST NOT play
part of it. Enumerated strings (`type`, `blend`, `wrap`, easing names and so on) outside the listed
values are errors.

Members a reader does not know MUST be ignored, and SHOULD be reported to authors as a warning. That
is what lets a 1.0 reader play a 1.3 file (§12).

### 11.2 Limits

| Item | Limit |
| --- | --- |
| Layers | 32 |
| Parameters | 32 |
| Stops in a palette | 64 |
| Keyframes in a track | 256 |
| Magnitude of any number source constant, `scale`, `offset`, `min`, `max` or option `value` | 1 000 000 |

Readers MUST support documents up to these limits and MUST reject documents beyond them.

### 11.3 Schema

[`schema.json`](schema.json) is a JSON Schema (draft 2020-12) for editors and quick checks. It cannot
express every rule here: ordering of positions and existence of references, for example. This text
is normative where they differ.

## 12. Versions and extensions

### 12.1 Version numbers

`rexf` is `"major.minor"`, both decimal without leading zeros. Readers MUST reject an unknown major
version, and MUST accept any minor version of a major version they know.

### 12.2 What a minor version may do

A minor version may add optional members whose absence means what it means today. It may add new
enumerated values; older readers reject files that use them (§11.1), so writers SHOULD state the
lowest version that covers what a file uses. Anything that changes the colours of an existing file
needs a new major version.

### 12.3 Extensions

An extension has a name of the form `VENDOR_name`, such as `ACME_audio`. Its data goes in the member
of `extensions` with that name. Files list every extension they use in `extensionsUsed`, and those
without which they would play wrongly in `extensionsRequired` as well.

A reader MUST reject a file that requires an extension it does not support, and MUST otherwise ignore
extensions it does not know. Software that edits a file SHOULD keep unknown extension data.

Programmable effects, if they are ever standardised, will be an extension with its own sandbox rules.
They will always appear in `extensionsRequired`, so every version 1 reader refuses them cleanly.

## 13. Conformance

A conforming reader produces every colour in [`conformance/cases.json`](conformance/cases.json) to
within the `tolerance` given there, per 8-bit component, and rejects every document listed as invalid.
See [`conformance/README.md`](conformance/README.md) for the file's layout.
