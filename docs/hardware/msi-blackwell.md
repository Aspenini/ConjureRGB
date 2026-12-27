# MSI GeForce RTX 50 Gaming Trio

| | |
| --- | --- |
| Driver | `msi-blackwell`, [`msi.rs`](../../crates/rgb-backends/src/msi.rs) |
| Devices | PCI `10DE:2B85` `1462:5303` (5090), `10DE:2C02` `1462:5315` (5080), `10DE:2C05` `1462:5315` (5070 Ti), `10DE:2F04` `1462:5322` (5070) |
| Status | Experimental |
| Sources | OpenRGB (`MSIGPUv2Controller`) and SignalRGB's shipped plug-in |

The two sources agree on the cards, the controller's address and the meaning of register `46`.
The per-LED commands used here come from SignalRGB alone; OpenRGB sets the same controller through
its one-color registers. Lighting software in wide use therefore sends exactly these bytes to exactly
these cards, but they have no second written source.

## Protocol

The controller is at address `68` on the card's own I²C port 1.

| Register | Value | Use |
| --- | --- | --- |
| `46` | `01` | Accept colors from software |
| `06` | `00` | One color per LED |
| `20` | `00` | No built-in effect |
| `04` | `01`, then `index, R, G, B, 01` six times | Colors, as one block of 31 bytes |

LEDs 0 to 2 are the logo and 3 to 5 the fan strips.

## Safety

- The registers above are the only ones the driver's types can express. Register `3F`, which saves to
  the card, is not among them, so nothing survives a power cycle.
- The bus, port and address are fixed in the one function that writes. This is the card's own bus and
  not the PC's SMBus.
- The card is found again by all four PCI identifiers through NVIDIA's driver before the first write.
  With two identical cards the driver refuses, as it could not tell them apart.
- From NVAPI only four functions are looked up: initialize, list cards, read PCI identifiers, and
  I²C write. The last, `NvAPI_I2CWriteEx`, is not in NVIDIA's public header; OpenRGB documents its use.
- The controller cannot be asked what it is, so this driver relies on the identifiers alone.

## Tested so far

On 2026-12-27 the driver ran for 15 seconds on one RTX 5090 Gaming Trio OC, and NVIDIA's driver
accepted every write. The controller does not answer, so only a look at the card can tell whether the
colors were right. That has not been recorded yet. The other three cards are untested.

## Limits

- At most 30 updates a second.
- How to give the lights back to the card's own effect is not known, so *Release* is not offered.
  A power cycle brings the card's own effect back.
