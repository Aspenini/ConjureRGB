# Hardware

## Rules every driver follows

- A device is recognized by its bus identifiers, never by its name. For HID that means vendor,
  product, interface, usage page and usage; for graphics cards all four PCI identifiers. Where
  different mainboards share a controller, the board's name and the USB revision must match too.
- Finding devices sends them nothing. HID collections are opened without read or write access, and
  graphics cards are read from Windows' device list.
- Nothing is sent until you switch a device on. An experimental driver also asks for confirmation. The
  one exception is a [hardware report](reports.md), which can put a few questions to devices without a
  driver, if you want that. They change nothing.
- A driver checks that the device answers as documented before it changes anything, where the
  protocol can answer. If it does not, the driver stops.
- Only lighting commands exist in the code. There is none for firmware, BIOS, voltages, clocks,
  power limits or fans, and none that is known to save to a device's permanent memory. Whether the
  switch for the logo in [`asus-neo`](asus-aura.md) outlasts a power-off has not been checked.
- The PC's SMBus is not accessed at all.

## Status

| Driver | Devices | Status |
| --- | --- | --- |
| [`logitech-color-leds`](logitech-color-leds.md) | G502 HERO | Verified |
| [`msi-blackwell`](msi-blackwell.md) | RTX 5090 Gaming Trio OC | Verified |
| [`msi-blackwell`](msi-blackwell.md) | RTX 5070 / 5070 Ti / 5080 Gaming Trio | Experimental |
| [`hid-lamp-array`](lamp-array.md) | Any HID LampArray without its own entry | Experimental |
| [`asus-neo`](asus-aura.md) | Logo and ARGB headers of the ROG Strix B850-F Gaming WiFi7 Neo | Experimental |
| none | [ASUS Aura `0B05:1CD2`](asus-aura.md) on other boards | Not supported |
| none | [Sonix keyboard `0C45:652F`](sonix-keyboard.md) | Not supported |

To have another device supported, make a [hardware report](reports.md).

A driver becomes *verified* when colors, zones and every exit action have been checked by eye on that
exact model. Until then its registry entry says `Experimental`.

## What each ending does

| Driver | Turn off | Release | Keep last color | Set a color | Restore previous |
| --- | --- | --- | --- | --- | --- |
| `logitech-color-leds` | yes | yes | yes | yes | no |
| `msi-blackwell` | yes | no | yes | yes | no |
| `hid-lamp-array` | yes | yes | yes | yes | no |
| `asus-neo` | yes | no, see below | yes | yes | no |

*Release* hands the lights back to the device's own firmware. `asus-neo` cannot do that and offers a
*still rainbow* instead, which it also shows where *Release* is chosen for all devices. *Restore previous* is offered by no
driver, because none of these protocols can read back what was shown before.

Memory without LEDs, such as Corsair Vengeance LPX, has nothing to control. RGB memory would need
SMBus writes, which this program does not do.
