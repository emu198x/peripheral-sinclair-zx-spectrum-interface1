# Where this code comes from

We checked `emu198x-peripheral-sinclair-zx-spectrum-interface1` on 24 December
2026, before moving it from GPL-2.0-or-later to MIT OR Apache-2.0.

**What we read:** all of the source, and the headings and comments of its tests.
An earlier version followed Fuse's `if1.c` (GPL-2.0-or-later). It has been
replaced, by a writer who worked only from the documents below and had not been
shown the old code. We found no code taken from a copyleft program.

**What is left from before:** the saved state. It still stores the same list of
values, in the same order, as Fuse's Microdrive structure, so that existing
saved states load. The code that reads and writes it is ours. Every 48K and 128K
saved state contains it, so we'll replace it the next time a change stops older
Spectrum saves loading anyway.

**Where its facts come from:** Gianluca Carri's *The Shadow ROM Disassembly*
(1985), Sinclair's Interface 1 and Microdrive service manual, and the second
edition of the Interface 1 ROM. The ROM isn't included.

That is a reader's judgement, not proof that the code is original, and we don't
claim a clean room: the code was written with the help of language models, which
may have seen other people's programs. Facts about hardware aren't code.

Versions published before the change keep the licence they came with.
