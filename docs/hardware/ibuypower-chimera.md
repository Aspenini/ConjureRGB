# iBUYPOWER Chimera KM10

| | |
| --- | --- |
| Driver | `ibuypower-chimera`, [`chimera.rs`](../../crates/rgb-backends/src/chimera.rs) |
| Devices | USB `3402:0305` (keyboard) and `3402:0201` (mouse), sold as a set |
| Status | Experimental |
| Sources | [Nexus](https://github.com/hello-nexus/nexus-service), whose makers sell the set; [Polychrome](https://github.com/toasty-wheeler/Polychrome) and [SystemLights](https://github.com/alezzanderg/SystemLights) agree with it |

Nexus took the commands from the maker's earlier software, and had no hardware at hand when it did. Polychrome
follows Nexus and is untested. SystemLights drives the older KM7 set, which has the same commands. A
[hardware report](reports.md) from a real KM10 set confirms the identifiers and that both devices have the
collection these commands are for. Nothing has been sent to one by this program yet.

## Protocol

Both devices take feature reports with id `08` and 33 bytes, on interface 1, usage page `FF00`, usage `0001`.
Each has other collections with the same usage, so the length of the feature reports has to match too.

| Report | Purpose |
| --- | --- |
| `08 09 F9 00`, `08 09 F9 01` | Keyboard: show colors from software, or its own effect |
| `08 08 F8 nn 00 00`, then red, green, blue nine times | Keyboard: colors, with `nn` from 1 to 3 |
| `08 2D 00`, `08 2D 01` | Mouse: show colors from software, or its own effect |
| `08 1D 01`, then red, green, blue three times | Mouse: colors |

- The keyboard has 24 lights around its edge, clockwise from the right end of the bottom, and not one for each
  key. The last report has only six.
- The mouse has three lights in a row along its middle.

## The driver

- It can send the reports above and no others. None is known to save anything.
- The devices cannot be asked what they are, so it relies on the identifiers alone.
- Pictures are sent when a color changes, at most 30 times a second. Nexus repeats them all the time. Whether
  the lights keep a color without that is not known.
- Close HYTE Nexus first, as it drives the same lights.

## What to check on a real one

1. *Test colors* shows red, green and blue as named.
2. *Rainbow* goes around the edge of the keyboard without a jump.
3. A still color stays for some minutes.
4. Typing and moving the mouse work as before while an effect is playing. Another keyboard of the maker, the
   MEK 4, misses keys while it takes colors.
5. *Release control* brings back the device's own effect.
