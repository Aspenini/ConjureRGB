# Hardware reports

A hardware report is a JSON file about the devices in one PC. Its purpose is that somebody who does not
have a device can write a driver for it.

Whether that works depends on what is known about the device already:

| The device | What the report has to contain |
| --- | --- |
| speaks a protocol that is published | Its identifiers and its answers to a few questions |
| speaks one that is described nowhere | A recording of its own software changing the lights |
| is a graphics card | Its four PCI identifiers. Its bus cannot be recorded this way, so support needs a published source |
| is RGB memory | Nothing helps, as this program does not use the PC's SMBus |

**Send a report without a recording first.** *Not known yet* only means that this program does not know the
device. OpenRGB, libratbag, OpenRazer, Linux or others may have described it, and then the report is enough.

## Making a report

In the window, open **Devices** and choose **Report a missing device**, or **Help to support it** on a device
that is listed as not supported. **Add a device** takes as many as you like, or all unsupported ones at once.
From a terminal:

```powershell
conjure hardware                                     # lists the devices and what each one needs
conjure hardware report.json --about=1234:ABCD --ask "--note=every key and a logo, with iCUE"
conjure hardware report.json --about=all --ask       # or several ids with commas between them
conjure hardware report.json --about=1234:ABCD --ask --recording=lights.pcapng
```

A report with a recording is about one device. All devices are listed in every report; `about` says which ones
need support. The file is saved on the PC and sent nowhere. To hand it in, attach it to an
[issue](https://github.com/Aspenini/ConjureRGB/issues), which is public.

### Making a recording, if one is needed

1. Install [Wireshark](https://www.wireshark.org) with its USBPcap part, and restart the PC.
2. Turn the device off in ConjureRGB, and quit the device's own software, from the notification area too.
3. In Wireshark, select all interfaces called *USBPcap* and start recording. Leave the option
   *Inject already connected devices descriptors into capture data* on. It tells which device is which.
4. Start the device's own software. What it sends when it starts matters as much as the colors.
5. Set everything to red, then green, then blue, for about five seconds each.
6. Change each part of the device by itself: the logo, one key, the first and last LED of a strip.
7. Change the brightness, choose one moving effect, then turn the lights off.
8. Stop, and save as `.pcapng` without compression. Two or three minutes are enough.
9. Write down the order of what you did, and put it in the report's note.

Type no passwords meanwhile: the recording itself has everything that went over USB. Keep that file, and
hand in only the report.

## What is in it, and what is not

- The lists come from what Windows already knows. Nothing is sent to a device for them.
- With *Ask devices about their lights*, or `--ask`, the questions below are sent, and only to devices
  without a driver here.
- All USB devices are listed by model, with the mainboard, the graphics cards, the Windows build and other
  lighting software that is running. Names of users, files and the PC are not in it.
- Windows' device paths can have serial numbers in them and are left out.
- From a recording, only the traffic of the one device is kept. Input is kept only if a collection of the
  maker's own sent it and no keyboard, mouse or other ordinary collection could have. `private` counts what
  was left out for that reason.
- In answers, text that looks like a serial number is replaced by `*` (`2a`). **A number that identifies one
  device but is not text cannot be recognized**, so an answer may still have one.

### The questions

| Devices | Sent | Sources |
| --- | --- | --- |
| Logitech, HID++ long reports on usage page `FF00` or `FF43` | Protocol version, list of features, name; then zones and effects of `8070` and `8071`, and which keys `8081` has | libratbag, Solaar |
| ASUS `0B05:18F3`, `1939`, `19AF`, `1AA6`, `1BED` | `EC 82`, firmware, and `EC B0`, configuration | OpenRGB |
| ASUS `0B05:1CD2` on boards other than the known one | `41 03 01 hh`, the length of a header | [Recordings](asus-aura.md) |

These programs ask the same each time they start. None of the questions sets anything, and a test holds the
list of functions that may be called. The Logitech questions have been tried on a real G502 HERO. A real
`19AF` has answered both of its questions. The one for `1CD2` has only been tried on stand-ins.

## Reading a report

| Part | Meaning |
| --- | --- |
| `about`, `note` | Ids of the devices in question, and what their owner says about them |
| `usb[].next` | `works`, `known` protocol, `ask`: it was not asked or did not answer, `record`: not known here, so a recording is needed unless it is described elsewhere, `unlikely` |
| `usb[].interfaces` | Interface number, Windows' driver, and USB class as class/subclass/protocol |
| `usb[].collections` | What a registry entry matches: interface, usage page, usage, report lengths with the id |
| `collections[].fields` | The parts of each report: its id, usages, bits and count |
| `usb[].asked` | Each question with the bytes sent and answered, and what the answer means |
| `recording.transfers` | One line for each transfer; `columns` says how to read it |

All numbers in quotes are hexadecimal, and zeros at the end of data are left out. For example

```text
2650 > output:41 if1 64 41210001
```

is an output report with id `41`, sent to interface 1 after 2650 ms. It has 64 bytes: `41 21 00 01`, then
zeros.

Of transfers whose first three bytes are the same, 100 are kept in each five seconds, and `thinned` counts the
rest. That is enough for a few pictures of a moving effect, and each later step still has its beginning.
`interface` is `if?` if the recording has no descriptors.

## From a report to a driver

1. Find the devices by `about`. Compare its identifiers with the published sources in
   [references](../references/README.md).
2. If a driver here speaks its protocol, add an entry to `crates/rgb-devices/src/registry.rs`. A driver may
   be made for one model: `logitech-color-leds` expects exactly two zones, for example.
3. Otherwise read the recording. What was sent before the first color is the setup. Find the reports that
   change between red, green and blue, which gives the order of the channels, then those that change with
   each part, which gives the addresses.
4. Look for commands that save to the device's memory, and leave them out.
5. Use the recorded bytes in the driver's tests, as `asus_neo.rs` does.
6. Mark the entry `Experimental`. Only the owner of a real one can confirm it.
