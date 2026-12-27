# References

What was consulted, what it was used for, and its license. No code, image or preset from any of these
is part of this repository, apart from the libraries listed at the end.

| Source | License | Used for |
| --- | --- | --- |
| [OpenRGB](https://gitlab.com/CalcProgrammer1/OpenRGB) | GPL-2.0-or-later | Facts about protocols: identifiers, registers, the order of commands |
| [libratbag](https://github.com/libratbag/libratbag) | MIT | Meaning of HID++ feature `8070`, above all its persistence byte |
| [NVAPI](https://github.com/NVIDIA/nvapi) | MIT | Layout of `NV_I2C_INFO_V3`, functions for finding cards |
| [HID Usage Tables](https://www.usb.org/hid) | Published specification | LampArray |
| SignalRGB, an installed copy, read only | Proprietary | Facts: the MSI cards' per-LED registers, timing and colors of "Neon Shift" |
| [Rune](https://github.com/anomalyco/rune) | MIT | The window |

The drivers were written from notes of such facts, not by translating code. The installed copy of
SignalRGB was not changed, and nothing of it is redistributed.

- [How "Neon Shift" was rebuilt](neon-shift.md)

## Libraries in the finished programs

Rune, serde, serde_json, windows-sys and what they depend on. `cargo xtask package` collects the
license texts of all of them into `THIRD-PARTY-LICENSES.txt` beside the programs.
