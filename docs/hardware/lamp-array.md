# HID LampArray

| | |
| --- | --- |
| Driver | `hid-lamp-array`, [`lamp_array.rs`](../../crates/rgb-backends/src/lamp_array.rs) |
| Devices | Any HID collection with usage page `59`, usage `01`, whose USB identifiers have no entry of their own |
| Status | Experimental |
| Source | USB-IF, *HID Usage Tables*, section "Lighting and Illumination" |

This is the open standard behind Windows Dynamic Lighting. The driver speaks it directly, as Windows'
own interface serves only packaged apps and the program in front.

It reads the number and places of the lamps, turns `AutonomousMode` off, and sends `LampRangeUpdate`
reports. Windows' HID parser places each value, since report layouts differ between devices.
*Release* turns `AutonomousMode` on again.

## Limits

- Neighboring lamps of one color share a report. An effect with a different color on every lamp needs
  one report each, so a keyboard with a hundred lamps updates slowly.
- If Windows Dynamic Lighting is on, it drives the same devices. The program says so but changes
  nothing; turn it off in Windows' settings.
