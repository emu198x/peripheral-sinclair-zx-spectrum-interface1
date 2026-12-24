# peripheral-sinclair-zx-spectrum-interface1

Sinclair's ZX Interface 1 and up to eight ZX Microdrives, as a Rust crate you
can use on its own.

| Crate | Registry |
|---|---|
| [`emu198x-peripheral-sinclair-zx-spectrum-interface1`](https://github.com/emu198x/peripheral-sinclair-zx-spectrum-interface1/tree/main/crates/emu198x-peripheral-sinclair-zx-spectrum-interface1) | [crates.io](https://crates.io/crates/emu198x-peripheral-sinclair-zx-spectrum-interface1) |

Part of [Emu198x](https://emu198x.github.io/), a family of cycle-accurate
retro-computing emulators. The Spectrum machines that accept one use it.

## What it models

The Interface 1 adds an 8 KB shadow ROM, a Microdrive controller, an RS-232
port and the ZX Net. Its ROM extends BASIC by catching the errors the Spectrum
ROM raises for the new syntax. The crate models:

- **Shadow ROM paging:** the ROM pages in over the bottom 16 KB, mirrored at
  `$0000` and `$2000`, when the CPU fetches an opcode from `$0008` or
  `$1708`. It pages out after the fetch from `$0700`.
- **Ports:** `$E7` Microdrive data, `$EF` status and control, and `$F7` for
  the ZX Net and RS-232 lines. The interface decodes A3 and A4 only. The status
  bits are active low.
- **The drive chain:** up to eight Microdrives. Each falling edge of the comms
  clock shifts the motor state one drive along.
- **Cartridges:** a `MicrodriveTape` holds the sectors on a tape loop, in tape
  order, with the write-protect tab. It is the layout the drive needs, not a
  file format. A host reads an `.mdr` file with a format crate and hands the
  sectors over.
- **RS-232 and ZX Net:** at register level. The control bits are kept, the
  output line is latched, and the input lines read whatever the host last set.

The ROM is Sinclair's firmware. It comes from the user and is never part of
this crate. The crate implements the `Peripheral` trait and its
`MemoryIntercept` from
[`emu198x-bus-sinclair-zx-spectrum`](https://crates.io/crates/emu198x-bus-sinclair-zx-spectrum).
A machine that owns one calls its hooks from its own bus handler. The crate
depends on no machine.

It models a single Interface 1. The source does not distinguish hardware
issues, and I have not checked whether any behaves differently.

## Using it

```rust
use emu198x_bus_sinclair_zx_spectrum::Peripheral;
use emu198x_peripheral_sinclair_zx_spectrum_interface1::{
    Interface1, INTERFACE1_ROM_BYTES,
};

let mut if1 = Interface1::new();
let rom = vec![0u8; INTERFACE1_ROM_BYTES]; // the user's own 8 KB image
if1.attach(&rom).expect("an 8 KB ROM attaches");
assert!(if1.insert_blank(0, 10));

if1.on_m1(0x0008); // the CPU fetches the RST 8 error restart
assert!(if1.is_paged());
```

The [API documentation](https://docs.rs/emu198x-peripheral-sinclair-zx-spectrum-interface1)
is on docs.rs.

## How it is checked

The tests are unit tests in
[`src/tests.rs`](https://github.com/emu198x/peripheral-sinclair-zx-spectrum-interface1/blob/main/crates/emu198x-peripheral-sinclair-zx-spectrum-interface1/src/tests.rs).
They act out the loops in Sinclair's ROM with its real byte and polling counts,
for both editions, and name the ROM address or manual section they follow.

| Area | Checked against |
|---|---|
| Ports, status and control bits, drive chain, write protection | Sinclair's *ZX Interface 1, Interface 2 and Microdrive Service Manual* |
| Paging, gap and sync, block layout, first edition | Gianluca Carri's *The Shadow ROM Disassembly* (Melbourne House, 1985) |
| Gap, sync, writing and formatting, second edition | The ROM's own code |
| The whole interface | Both editions of the real ROM format a cartridge, save, list, load, run and erase a program on an emulated 48K Spectrum. I ran this by hand; the ROM isn't ours to include |

No test here compares the crate with a real Interface 1 or Microdrive.

## Known accuracy bugs

Every Emu198x chip shares one issue tracker, in the
[emulator's repository](https://github.com/emu198x/emu198x/issues?q=is%3Aissue%20is%3Aopen%20label%3Achip%3Asinclair-zx-spectrum-interface1),
where this crate's issues carry the
`chip:sinclair-zx-spectrum-interface1` label. This list was last
checked against it on 10 December 2026.

No accuracy bugs are open against this crate.

## Uncertainties

These are places where I don't know that the crate is right.

- **Nothing here has been measured.** The rules come from Sinclair's manual and
  ROM. I have no measurement from a real Interface 1 to check them.
- **Tape timing.** The tape moves when a program uses the ports, not with time.
  The real tape runs at a fixed speed, so a program that times its polling
  would see a difference. Both editions of the ROM work without it.

## Not modelled

- **Erasing without writing.** The erase line is ignored, so a block keeps its
  old data until something is written over it.
- **The ZX Net as a network.** The crate keeps the register bits and nothing
  is connected to the line. Networking between machines is open as
  [emu198x#61](https://github.com/emu198x/emu198x/issues/61).
- **RS-232 as a serial link.** The crate keeps the control bits and latches the
  output line. It goes no further than register level.

## Reporting a difference from real hardware

Open an issue on
[emu198x/emu198x](https://github.com/emu198x/emu198x/issues/new/choose),
whether you use this crate on its own or inside the emulator. This
repository takes pull requests but not issues, so that every report is in
one place and nobody has to know which chip is at fault before filing.

The most useful reports name the Spectrum model and the Interface 1 ROM
version, include the program or command sequence, and say what real hardware
does and how you know: a manual page, a recording, or a test from a suite.

## Contributing

See the [contributing guide](https://github.com/emu198x/.github/blob/main/CONTRIBUTING.md).
A fix should cite the hardware source it follows and come with a test that
fails without it.

## Releases and licence

The crate is versioned on its own and bumps only when it changes; see the
[changelog](https://github.com/emu198x/peripheral-sinclair-zx-spectrum-interface1/blob/main/crates/emu198x-peripheral-sinclair-zx-spectrum-interface1/CHANGELOG.md).
Releases go through release-plz: merging its release pull request tags the
crate and publishes it.

Licensed under MIT or Apache-2.0, whichever you prefer. The repository's
`docs/provenance.md` says how we checked the code.
