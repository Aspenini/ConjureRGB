# References

What was consulted, what it was used for, and its license. No code, image or preset from any of these
is part of this repository, apart from the libraries listed at the end.

| Source | License | Used for |
| --- | --- | --- |
| [OpenRGB](https://gitlab.com/CalcProgrammer1/OpenRGB) | GPL-2.0-or-later | Facts about protocols: identifiers, registers, the order of commands |
| [libratbag](https://github.com/libratbag/libratbag) | MIT | Meaning of HID++ feature `8070`, above all its persistence byte, and the questions of `8070` and `8071` |
| [Solaar](https://github.com/pwr-Solaar/Solaar) | GPL-2.0-or-later | Facts for [hardware reports](../hardware/reports.md): the questions of HID++ feature `8081` and for a device's name |
| OpenRGB [issue 6046](https://gitlab.com/CalcProgrammer1/OpenRGB/-/work_items/6046) and [merge request 3726](https://gitlab.com/CalcProgrammer1/OpenRGB/-/merge_requests/3726), with the author's [notes](https://github.com/valer23/OpenRGB/blob/883e3131957c5818c06c40144a16f1bed37b7b27/RGB-investigation/ASUS-1CD2-protocol.md) | Recordings: none stated. Code: GPL-2.0-or-later | Facts about the [ASUS controller](../hardware/asus-aura.md) `0B05:1CD2` |
| [Nexus](https://github.com/hello-nexus/nexus-service) | AGPL-3.0 | Facts about the [Chimera KM10](../hardware/ibuypower-chimera.md): reports, places of the lights |
| [Polychrome](https://github.com/toasty-wheeler/Polychrome) | MIT | Compared with Nexus for the same |
| [SystemLights](https://github.com/alezzanderg/SystemLights) | None stated | Compared with Nexus for the same, for the older KM7 |
| [asusctl issue 502](https://github.com/OpenGamingCollective/asusctl/issues/502) and [G-Helper issue 3120](https://github.com/seerge/g-helper/issues/3120) | None stated | Compared with a recording of [Starry Night](starry-night.md) |
| [NVAPI](https://github.com/NVIDIA/nvapi) | MIT | Layout of `NV_I2C_INFO_V3`, functions for finding cards |
| [NVML](https://docs.nvidia.com/deploy/nvml-api/) | Published documentation | Reading the temperature of a graphics card |
| [WASAPI](https://learn.microsoft.com/windows/win32/coreaudio/loopback-recording) | Published documentation | Following the sound the PC plays |
| [Application loopback capture](https://learn.microsoft.com/windows/win32/api/audioclientactivationparams/) | Published documentation | Following the sound of one app |
| [Performance counters](https://learn.microsoft.com/windows/win32/perfctrs/performance-counters-portal) | Published documentation | Reading how much power the processor uses |
| [HID Usage Tables](https://www.usb.org/hid) | Published specification | LampArray |
| SignalRGB, an installed copy, read only | Proprietary | Facts: the MSI cards' per-LED registers, timing and colors of "Neon Shift" |
| [Rune](https://github.com/anomalyco/rune) | MIT | The window |

The drivers were written from notes of such facts, not by translating code. The installed copy of
SignalRGB was not changed, and nothing of it is redistributed.

- [How "Neon Shift" was rebuilt](neon-shift.md)
- [How "Starry Night" was rebuilt](starry-night.md)

## Libraries in the finished programs

Rune, serde, serde_json, windows, windows-sys and what they depend on. `cargo xtask package` collects the
license texts of all of them into `THIRD-PARTY-LICENSES.txt` beside the programs.
