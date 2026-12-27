# ASUS Aura motherboard controllers

**Not supported.** Nothing is sent to these controllers.

ROG Strix B850 boards carry a controller with the USB identifier `0B05:1CD2`. It has a WinUSB
interface (0) and a HID interface (1) with usage page `FF0A`, usage `0001` and 64-byte reports.

The Aura controllers that OpenRGB documents are different: `0B05:18F3`, `1939`, `19AF`, `1AA6` and
`1BED`, all with usage page `FF72`, usage `00A1` and 65-byte reports starting with `EC`. No public
source describes `1CD2`; OpenRGB has open requests for it without a protocol. Sending it commands made
for the others would be guesswork, which this program does not do.

There is no driver for the documented controllers either. Their setup differs between firmware
versions, and none was available to test.

## What it would take

A recording of the USB traffic while ASUS's own software sets known colors on this controller, enough
to tell lighting commands from the rest, and a second source or test that confirms the result.
