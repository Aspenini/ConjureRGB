# Logitech Color LED Effects

| | |
| --- | --- |
| Driver | `logitech-color-leds`, [`logitech.rs`](../../crates/rgb-backends/src/logitech.rs) |
| Devices | G502 HERO, USB `046D:C08B`, interface 1, usage page `FF00`, usage `0002` |
| Status | Experimental |
| Sources | OpenRGB (`LogitechController`), libratbag (`hidpp20`). They agree on every command used here |

## Protocol

HID++ 2.0 long reports of 20 bytes: `11 FF <feature> <function | software id> <16 parameters>`.
The feature's index is looked up with root feature 0, function 0, because it differs between devices.

| Function of feature `8070` | Use |
| --- | --- |
| `00` information | Number of zones; must be 2 |
| `10` zone information | Number of effects in a zone |
| `20` effect information | Finds the index of effect `0001`, fixed color |
| `30` set zone effect | `zone, effect, R, G, B`, and byte 12, persistence |
| `80` set software control | `1, 1` takes control, `0, 0` gives it back |

Zone 0 is the primary light and zone 1 the logo.

## Safety

- **Persistence is always 0.** That changes working memory only. A value of 1 would also write the
  mouse's flash, which wears out; a test checks that no such report can be made.
- DPI, buttons and onboard profiles are other features and are not used.
- Every write waits for the mouse's answer, so the mouse sets the pace. A color that has not changed
  is not sent again.

## Tested so far

On 2026-12-27 the driver ran for five minutes on one G502 HERO, which acknowledged the commands. That
the colors were right and that each exit action does what it says has not been recorded yet.

## Limits

- At most 30 updates a second.
- The mouse also appears to Windows as a LampArray, through a Logitech service. That copy is ignored,
  so the mouse is listed once. Windows Dynamic Lighting may still drive it if it is on.
- Answers to another program, such as G HUB, are told apart by the software id.
