# ASUS Aura motherboard controllers

**Not supported.** Nothing is sent to these controllers.

ROG Strix B850 boards carry a controller with the USB identifier `0B05:1CD2`. Other ASUS boards use
the same identifier, so it does not say which board it is on. It has a WinUSB interface (0) and a HID
interface (1) with usage page `FF0A`, usage `0001` and 64-byte reports.

## What is known

Two owners of a ROG Strix B850-F Gaming WiFi7 Neo have published recordings of ASUS's own software, or
notes on them. The second owner's two recordings were decoded offline for this project: 15,163
reports, all of them color updates.

| Offset | Meaning |
| --- | --- |
| 0 | Report id `41` |
| 1 | Command `05`, colors |
| 2 | `00` for an ARGB header, `01` for an onboard output |
| 4 | Header, 0 to 2 |
| 5 | `00` or `01`; see below |
| 6 | Onboard output, 0 or 1 |
| 8 | `00`; by the first owner's notes, `01` in reports sent before the first color |
| 14, 15 | First LED, low byte first |
| 16, 17 | Number of LEDs, at most 15 in what was recorded |
| 18 on | Green, red, blue for each LED |

### Confirmed

- Every recorded color report fits this layout, with zero in all other bytes.
- The first LED and the number of LEDs: a rainbow continues without a break from one report to the next.
- Green, red, blue: the first owner saw the right colors on the board's logo. In the recordings, the
  headers and the onboard outputs use the same order as each other.
- The onboard outputs are addressed separately, as ASUS's software gives them different colors.
- Colors need no repeating. ASUS's software sends nothing for seconds while they stay the same.

### Assumed

These come from the first owner's notes on a recording of the software starting, which is not public.
The recordings that are public began after that and contain none of these commands.

| Command | Probable use | Basis |
| --- | --- | --- |
| `03` | Reads the headers | The answers list three, with 120 LEDs each |
| `04` | Sets the number of LEDs on a header | The answers repeat the number |
| `10` | Reads version and configuration | The form of the answers |
| `05` with byte 8 set | Prepares an output | It comes before the first color and carries none |
| `21 00 01` | Turns the outputs on after that | Without it, the logo ignored colors that followed |
| `23`, `28` | Unknown | |

Byte 5 is `01` for one header in the public recordings, which has 12 LEDs, and `00` for the others,
which have the usual 120. It may mark a Gen2 device.

## What stands in the way

- **Onboard logo.** One owner has controlled it with a driver of their own. That needs the command
  `21`, whose full effect is not known.
- **ARGB headers.** No report was found of a light on a header following anything but ASUS's software.
  In the one attempt found, the attached devices had not followed ASUS's software either, so it shows
  nothing about the protocol.
- **Giving the lights back.** No command for it is known.

A recording of ASUS's software starting would settle most of this, if it includes the controller's
answers and is made with a device on a header that visibly works.

## The documented controllers

The Aura controllers that OpenRGB supports are different: `0B05:18F3`, `1939`, `19AF`, `1AA6` and
`1BED`, all with usage page `FF72`, usage `00A1` and 65-byte reports starting with `EC`. Their commands
do not apply to `1CD2`.

There is no driver for these either. Their setup differs between firmware versions, and none was
available to test.

## Sources

- First owner: [notes](https://github.com/valer23/OpenRGB/blob/883e3131957c5818c06c40144a16f1bed37b7b27/RGB-investigation/ASUS-1CD2-protocol.md)
  and [OpenRGB merge request 3726](https://gitlab.com/CalcProgrammer1/OpenRGB/-/merge_requests/3726),
  for the logo
- Second owner: [OpenRGB issue 6046](https://gitlab.com/CalcProgrammer1/OpenRGB/-/work_items/6046),
  with both recordings
- [OpenRGB merge request 3810](https://gitlab.com/CalcProgrammer1/OpenRGB/-/merge_requests/3810), a
  draft. It disagrees with the recordings on the order of colors and the address of the logo
