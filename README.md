# ConjureRGB

RGB lighting control for Windows 11, written entirely in Rust. It works offline and has no account. The only
thing it uses the internet for is looking for updates, which can be turned off.

Effects are plain `.rexf` files, an open format specified in [`spec/rexf`](spec/rexf/SPECIFICATION.md).
Three of the built-in ones follow more than time: *Music* the sound the PC plays, *GPU Temperature* an
NVIDIA card's temperature, and *CPU Power* what the processor uses. Any effect can, with a small [extension](spec/rexf/extensions/CONJURE_live.md).

## What it controls today

| Hardware | Status |
| --- | --- |
| Logitech G502 HERO | Verified |
| MSI GeForce RTX 5090 Gaming Trio OC | Verified |
| MSI GeForce RTX 5070, 5070 Ti and 5080 Gaming Trio | Experimental |
| Other devices that follow the HID LampArray standard (Windows Dynamic Lighting) | Experimental |
| Logo and ARGB headers of the ASUS ROG Strix B850-F Gaming WiFi7 Neo | Experimental |
| ARGB headers of the ASUS B860M MAX GAMING AX | Experimental |
| iBUYPOWER Chimera KM10 keyboard and mouse | Experimental |
| Other ASUS boards with the Aura controller `0B05:1CD2` | Recognized, not supported |
| Keyboards with the Sonix controller `0C45:652F` | Recognized, not supported |

"Verified" means someone has confirmed the driver on that exact model. "Experimental" means the
protocol is known but this program has not been confirmed on that hardware; such a driver runs only
after you confirm it. [`docs/hardware`](docs/hardware/README.md) gives the sources, limits and safety
notes for each.

Something missing? **Report a missing device**, under **Devices**, or `conjure hardware` saves a JSON file for
adding support. Attach it to an [issue](https://github.com/Aspenini/ConjureRGB/issues). If the device's protocol is
described nowhere, a recording of its own software is needed too; [`reports.md`](docs/hardware/reports.md)
explains how.

## Using it

There are two ways to get it, both under [Releases](https://github.com/Aspenini/ConjureRGB/releases):

- `ConjureRGB-…-setup.exe` installs it for you alone, in `%LOCALAPPDATA%\Programs\ConjureRGB`, with a
  shortcut in the Start menu. It asks for no administrator rights. Running a newer one updates it.
- `ConjureRGB-…-portable.zip` runs from any folder it is unpacked to, and keeps its settings, effects
  and log there, in `Data`.

Neither is signed yet, so Windows may warn about an unknown publisher.

When the window opens, it asks GitHub whether there is a newer version, and shows a button if there is. An
installed copy then updates itself: it loads the installer, compares its SHA-256 with the one GitHub gives,
runs it and opens again. For a portable copy, the button leads to the download. **Look for updates**, under
**Settings**, turns the question off. As with any visit, GitHub sees your IP address; nothing about you or
your PC is sent.

`ConjureRGB.exe` is the window. It starts the engine, `conjured.exe`, which does the lighting and puts an
icon in the notification area.

- Found devices stay untouched until you switch them on under **Devices**.
- Close other lighting software first. Two programs driving one device make it flicker.
- **Close ASUS's lighting service**, under **Settings**, is off at first and shown only where that service
  (`LightingService`) is installed. While a device is on, the engine then stops the service whenever it
  finds it running, and says so in a notification. It asks the service to stop, as Windows itself does, and
  never ends it by force. If it comes back three times in ten minutes, it is left alone. No other program is
  ever closed. Windows asks once for permission, which lets your account stop this one service and nothing
  else; turning the setting off takes that back. Do so before uninstalling.
- Closing the window leaves the lights running, unless you turn that off under **Settings**.
- **Profiles**, under **Settings**, are whole setups: the effects with their colors, speed and brightness, and
  which devices are on. Changes go into the one in use. Switch in the window or from the icon.
- **From a picture**, beside an effect's colors, takes the main ones of a picture. You can also drop one
  on the window. The colors are made stronger, as pale ones look white on lights, and the picture itself
  is not kept. *Image* is an effect made for this.
- **New** and **Edit a copy** open the effect editor. An effect is a stack of layers: one color, stripes,
  rings or a wheel, each with its colors, movement, pulse and way of mixing with those below. The preview
  and the lights follow every change, and changes are kept as they are made. Built-in effects stay as
  they are.
- *Screen* shows the colors of the main screen, from left to right or as one color.
- **Sensitivity**, for *Music*, is how strongly the lights react. Raise it if quiet parts do too little,
  and lower it if the lights are always bright. The volume does not matter, as it is evened out first.
- *Music* can take its colors from the cover of what is playing, under **Colors from**. That needs a player
  that shares its covers with Windows; without a cover the chosen colors are used.
- **Test colors**, on a device that is on, shows plain red, green, blue and amber. It helps to set
  that device's gamma, and to tell a wrong color from a wrong effect.
- `conjure.exe` does the same from a terminal: `conjure devices`, `conjure enable 2`,
  `conjure apply rainbow`, `conjure --help`.

Settings of the installed copy are kept in `%APPDATA%\ConjureRGB\config.json`, imported effects in
`%APPDATA%\ConjureRGB\effects`, and the log in `%LOCALAPPDATA%\ConjureRGB\engine.log`. Uninstalling
leaves them there.

What a device does when the engine quits, the PC shuts down or it sleeps is set per device, from
what its driver can really do. If the engine crashes or is ended from Task Manager, the lights keep
whatever they last showed.

The engine follows sound only while an effect that needs it is playing on a device that is on. It uses
what the PC plays, or only one app of your choice, and never a microphone. While that app is closed
nothing else is followed in its place. It turns that into a few loudness values
at once, and stores or sends none of it.

The same goes for the screen and for album covers: they are looked at only while an effect that is
playing needs them. The graphics card makes the screen's picture small, the engine reduces it to 16 colors,
and nothing else is kept. Of a cover, only the main colors are kept. Only the main screen is followed, and
video that is protected against copying appears black.

## What it costs

Measured on 2026-12-27 on Windows 11 with the release build, three simulated devices and 30 updates a
second. Real devices add the cost of their drivers.

| | CPU, of one core | Private memory |
| --- | --- | --- |
| Engine, Neon Shift | 0.17 % | 1.5 MB |
| Engine, static color | not measurable | 1.6 MB |
| Window with live preview | 5.1 % | 132 MB |

The *Screen* effect adds 1.3 to 1.8 % of one core, 0.4 % of the graphics card and 135 MB of memory, most of it
for the graphics driver, while it is playing. That was measured with one 4K screen in HDR mode and an RTX 5090.

Otherwise the engine does not use the graphics processor. With the window closed, only the engine runs.

## Building

Rust is all that building needs; `rust-toolchain.toml` picks the version. The installer also needs
[Inno Setup 7](https://jrsoftware.org/isinfo.php).

```powershell
cargo test --workspace
cargo xtask package
```

The second command makes the installer and the portable zip in `target/dist`.

To release a version, raise `version` in `Cargo.toml`, commit and push, then:

```powershell
cargo xtask package
gh release create v0.2.0 (Get-Item target/dist/ConjureRGB-0.2.0-*) --title "ConjureRGB 0.2.0" --notes "What is new"
```

The tag has to be `v` and the version, and the files have to keep their names, as installed copies look for them.
Drafts and pre-releases are not offered to anyone.

To work without hardware, start the engine with `conjured --simulate`. It offers made-up devices and
looks for no real ones. Set `CONJURE_HOME` to a folder to keep that apart from your own settings.
Build the window with `--features scenes` for snapshots: `ConjureRGB --snap out.png --scene devices`.

## How it is put together

| Crate | Role |
| --- | --- |
| `rexf` | The effect format: parsing, checking and sampling. Depends on nothing else here |
| `rgb-core` | What a device and a driver are, settings, and messages between the programs |
| `rgb-devices` | The registry of known hardware IDs, and simulated devices |
| `rgb-effects` | Effect library, clock, and mapping colors onto LEDs |
| `rgb-backends` | Drivers: protocols, and Windows access to HID and NVIDIA's I²C bus |
| `rgb-platform-windows` | Named pipe, tray icon, power events, start at sign-in, sound, screen, album covers, temperature and power |
| `rgb-daemon` | `conjured`, the engine |
| `rgb-cli` | `conjure`, the command line |
| `rgb-gui` | `ConjureRGB`, the window, made with [Rune](https://github.com/anomalyco/rune) |
| `xtask` | Project tasks such as packaging; not shipped |

To add a device that an existing driver can handle, add an entry to
`crates/rgb-devices/src/registry.rs`. A new protocol is a module in `rgb-backends`. Neither touches
the engine or the window.

## License

MIT, see [LICENSE](LICENSE). The built-in effects are CC0. [`docs/references`](docs/references/README.md)
lists what was consulted and under which licenses.
