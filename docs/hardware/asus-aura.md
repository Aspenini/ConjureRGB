# ASUS Aura motherboard controllers

| Board | Status |
| --- | --- |
| ROG Strix B850-F Gaming WiFi7 Neo, controller `0B05:1CD2` revision `0100` | Experimental: the logo and the three ARGB headers |
| Any other board or revision with `0B05:1CD2` | Not supported, nothing is sent |
| B860M MAX GAMING AX, controller `0B05:19AF` revision `0100` | Experimental: the three ARGB headers. See [the documented controllers](#the-documented-controllers) |

The driver for `0B05:1CD2` is `asus-neo`. Test programs that sent the same reports have shown the right colors on the
logo of a real board and on the lights attached to two of its headers. The driver itself
has run on that board for over five minutes and ended without reporting a problem. How its effects and exit
actions look there has not been recorded yet, and the LED finder has only been tested on simulated boards.

ROG Strix B850 boards carry a controller with the USB identifier `0B05:1CD2`. Other ASUS boards use
the same identifier, so it does not say which board it is on. It has a WinUSB interface (0) and a HID
interface (1) with usage page `FF0A`, usage `0001` and 64-byte reports.

## What is known

Two owners of a ROG Strix B850-F Gaming WiFi7 Neo have published recordings of ASUS's own software, or
notes on them. The second owner's two recordings were decoded offline for this project: 15,163
reports, all of them color updates.

A third recording was made for this project on a board of that model, with controller revision `0100`
and ASUS's AURA Service 3.11.12. It has two starts of the software with the controller's answers, and
7,956 color reports. The lights attached to the ARGB headers visibly followed ASUS's software.

A fourth recording, of the same board, shows a start and then the effects *Smart* and *Starry Night*, music
sync and the reset to defaults in ASUS's software. After the start it has color reports only, up to about
13 updates a second. So the software draws these effects itself, the default one included.

| Offset | Meaning |
| --- | --- |
| 0 | Report id `41` |
| 1 | Command `05`, colors |
| 2 | `00` for an ARGB header, `01` for an onboard output |
| 4 | Header, 0 to 2 |
| 5 | `00` or `01`; see below |
| 6 | Onboard output, 0 or 1 |
| 8 | `00`; `01` in the reports sent before the first color |
| 14, 15 | First LED, low byte first |
| 16, 17 | Number of LEDs, at most 15 in what was recorded |
| 18 on | Green, red, blue for each LED |

### Confirmed

- Every color report in the four recordings fits this layout, with zero in all other bytes.
- The first LED and the number of LEDs: a rainbow continues without a break from one report to the next.
- Green, red, blue: seen on the logo with this driver, and in the recording for each color that was
  chosen.
- The headers, and each LED on them: with a test pattern, fans on header 1 and a light bar on header 3 showed
  the colors sent to those LEDs. Header 2 was sent colors, but nothing was attached to it.
- The onboard outputs are addressed separately, as ASUS's software gives them different colors.
- Colors need no repeating. ASUS's software sends nothing for seconds while they stay the same.

### Commands

`Confirmed` here means that the third recording shows it. The purpose is read from what was sent and
answered, as there is no documentation.

| Command | Purpose | Basis |
| --- | --- | --- |
| `03` | Reads the headers | Confirmed: the answers list three, with 120 LEDs each |
| `04 hh 00 78` | Sets the number of LEDs on header `hh` | Confirmed: the answer `84` repeats it. ASUS's software sets the 120 that is there already |
| `05` with byte 8 set | Prepares an output | Confirmed: once for each header and onboard output, before the first color |
| `21 00 01`, `21 00 00` | Turns the onboard lights on and off | `00` was sent when *off* was chosen, and byte 4 of the answer to `24` changed with it |
| `24` | Reads a status with that switch in it | As above |
| `25`, `29` | Read settings of the outputs | The answers name them |
| `23`, `28` | Write those settings | All 24 times, they repeated what `25` or `29` had just answered |
| `10` | Reads version and configuration | The form of the answers |
| `08`, `09` | Unknown, only reads were seen | |

- Between the two starts, the 191 commands and answers of the setup were the same, except for the
  switch of `21`. That stayed as it was left while the software was not running.
- Whether anything outlasts turning the PC off has not been checked.

Byte 5 is `01` for one header in the public recordings, which has 12 LEDs, and `00` for the others,
which have the usual 120. It may mark a Gen2 device.

## The driver

It runs only if the USB identifiers, the revision, the board name that Windows read from the firmware
and the report lengths all match. It can send these reports and no others:

| Report | When |
| --- | --- |
| `41 05 00 00 hh 00 00 00 01`, `41 05 01 00 00 00 nn 00 01` | Once for each header `hh` and onboard output `nn`, when it starts |
| `41 04 hh 00 78`, `41 03 01 hh` | After preparing a header. Any answer but the recorded one stops the driver |
| `41 21 00 01` | Once, 2.65 seconds later; colors follow after 0.2 seconds |
| `41 05 01 00 00 00 nn …` with one LED | For each onboard output, when the color of the logo changes |
| `41 05 00 00 hh …` with 15 LEDs, eight times | For a header, when any LED on it changes |

The setup is that of ASUS's software, in the same order. For solid colors, every report the driver makes
is byte for byte in the third recording.

- The controller cannot tell how many LEDs are attached, so that is set in the app. A header is sent no
  colors until then. LEDs beyond that number are kept dark. *Find the last LED* lights one LED at a time
  and asks whether it is on. It uses the same color reports as any effect.
- Fans that share a header through a splitter all show the same LEDs. A fan with fewer LEDs shows only the
  first part of what is sent.
- The LEDs show the weaker channels of a mixed color too brightly, so orange looked pale and effects had
  bursts of white. On the Fractal Torrent fans a gamma of 2.5 fixed that, found by eye with *Test colors*
  on 2026-12-27, so the board starts with it. Other fans may need another value.
- The engine can stop ASUS's `LightingService` if the user turns that on. The board is then set up again from
  the start, as the service may have left its own colors. Tried only with stand-ins so far, not with the
  real service.
- Both onboard outputs always get the same color, as which part of the logo each one lights is not known.
- The controller does not answer color reports, so the driver cannot tell whether they worked.
- Reports are 3 ms apart, as in ASUS's software. There are at most 12.8 updates a second, which is the rate in
  the fourth recording. Earlier versions sent up to 15 when not all headers were in use.
- If the engine quits while the driver is still starting, the chosen ending reaches only the logo.
- *Release* is not offered, as no command for it is known. Instead there is a *still rainbow*: one moment of
  the rainbow that ASUS's software moves along the LEDs by default, with the colors repeating every 22 LEDs
  as in the fourth recording. It cannot move once the engine has ended. It has not been seen on a real board
  yet. Whether turning the PC off brings back the
  board's own lighting has not been checked.
- Left out on purpose: `23` and `28`, which write settings and are not needed, and all commands that only
  read, apart from `03`.

## What is not supported

- **Other boards.** They share the controller, but may use its outputs differently.
- **Giving the lights back** to the board's own effect. No command for it is known. ASUS's software sent
  nothing when its service was stopped, and only colors when it was reset to defaults.
- **Gen2 devices** that need byte 5 set. None was available to test.

## The documented controllers

The Aura controllers that OpenRGB supports are different: `0B05:18F3`, `1939`, `19AF`, `1AA6` and
`1BED`, all with usage page `FF72`, usage `00A1` and 65-byte reports starting with `EC`. Their commands
do not apply to `1CD2`.

Their setup differs between firmware versions, and none was available to test. So the driver `asus-aura` runs on
one board only, the B860M MAX GAMING AX, whose owner sent a [hardware report](reports.md). It answered:

| Question | Answer |
| --- | --- |
| `EC 82`, firmware | `AULA3-AR32-0309` |
| `EC B0`, configuration | 3 addressable headers, no lights on the board |

ASUS's specifications list the same three headers, for up to 120 LEDs each. The commands come from OpenRGB, which
uses them for all boards with these controllers:

| Report | When |
| --- | --- |
| `EC 82`, `EC B0` | First. With another firmware than `AULA3-AR32`, or other headers, nothing more is sent |
| `EC 31 cc`, `EC B1` | For each channel `cc`, until one has type `00`. Type `2h` is header `h` |
| `EC 52 53 00 01` | Once. Has the headers speak to ordinary ARGB lights and not to Gen2 ones |
| `EC 35 cc 00 00 FF` | For the channel of each header: show colors from software |
| `EC 40 hh ff 14`, then red, green, blue 20 times | Six for a header when any LED on it changes. `ff` is the first LED, and `80` is added to `hh` in the last one |

- If the controller lists no channels, 0 to 2 are used, as OpenRGB does with this firmware. If it lists some but not
  all three headers, the driver stops.
- `EC 3F`, which saves to the controller, is not in the code. Whether the switch to Gen1 outlasts turning the PC off
  is not known; ASUS's software can set it again.
- As with `asus-neo`, the number of LEDs has to be set in the app, and LEDs beyond it are kept dark.
- *Release* is not offered, as what the headers showed before cannot be read.
- It has only been tested on a simulated controller, which gives the answers of the real one. Which channels the real
  one lists is not known yet.

## Sources

- First owner: [notes](https://github.com/valer23/OpenRGB/blob/883e3131957c5818c06c40144a16f1bed37b7b27/RGB-investigation/ASUS-1CD2-protocol.md)
  and [OpenRGB merge request 3726](https://gitlab.com/CalcProgrammer1/OpenRGB/-/merge_requests/3726),
  for the logo
- Second owner: [OpenRGB issue 6046](https://gitlab.com/CalcProgrammer1/OpenRGB/-/work_items/6046),
  with both recordings
- The third and fourth recordings are not published, as the answers contain what may be serial numbers
- OpenRGB's `AuraMainboardController`, for the documented controllers
- [OpenRGB merge request 3810](https://gitlab.com/CalcProgrammer1/OpenRGB/-/merge_requests/3810), a
  draft. It disagrees with the recordings on the order of colors and the address of the logo
