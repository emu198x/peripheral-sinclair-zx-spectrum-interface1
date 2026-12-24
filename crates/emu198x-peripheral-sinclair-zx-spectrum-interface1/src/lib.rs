//! Sinclair's ZX Interface 1 with eight Microdrives.
//!
//! The model is written from two documents, cited by title throughout, and
//! from the code of the ROM's second edition:
//!
//! - Gianluca Carri's "The Shadow ROM Disassembly" (Melbourne House, 1985),
//!   a commented listing of the first edition of the interface's ROM.
//!   Addresses such as `$18A3` are places in it. Its Appendix 10 gives the
//!   second edition's labels.
//! - "Sinclair ZX Interface 1, Interface 2 and Microdrive Service Manual",
//!   called the service manual below.
//!
//! # Paging
//!
//! A fetch from `$0008` or `$1708` pages the interface's ROM in. Both ROMs
//! hold the same instruction at each address, so it does not matter which one
//! supplies it, and paging comes before the read. A fetch from `$0700` pages
//! it out. That instruction is the interface ROM's own RET, so paging comes
//! after the read.
//!
//! # Ports
//!
//! Section 1.1.4 of the service manual lists `$E7` (data), `$EF` (status and
//! control) and `$F7` (RS-232 and network). Only A3 and A4 tell them apart,
//! so only those two lines are decoded: A3 low is `$F7`, A4 low is `$EF`, both
//! low is `$E7`. Bits with no use read as 1.
//!
//! # Drive selection
//!
//! The drives form a shift register (service manual, section 1.2). SW-MOTOR
//! (`$182A`) sets COMMS DATA with COMMS CLK high, then takes the clock low.
//! That falling edge does the shift: SW-MOTOR's last write, at `$1863`, raises
//! the clock with DATA low and must not select another drive. A low DATA bit
//! selects. The first bit sent ends in drive 8 and the last in drive 1.
//!
//! # Tape movement
//!
//! No clock reaches this crate, so the tape moves when the ports are used:
//!
//! 1. Each data read or write moves the head one byte through the block. It
//!    stops at the end of the block. Reads there repeat the last byte, and
//!    writes are dropped.
//! 2. After that, whichever comes first of a status read and a control write
//!    with R/W low (the start of a write) moves on to the start of the next
//!    block, skipping whatever is left of this one.
//! 3. Status reads at the start of a block find GAP and SYNC high eight times,
//!    then both low eight times, and then repeat.
//! 4. A block with no good preamble gives only the eight high reads. The next
//!    status read goes on to the block after it.
//! 5. Starting a motor runs the tape on to the next header.
//!
//! This is how each loop in the two editions of the ROM is met. Addresses are
//! first edition / second edition.
//!
//! - TURN-ON (`$180E` / `$1549`) wants GAP low six times running and allows
//!   5000 high reads. A good block gives eight low reads after at most eight
//!   high ones. A blank tape never does, which gives "Microdrive not present".
//!   On a part-formatted tape at most 507 blocks of 508 are blank, and passing
//!   them takes 4056 high reads.
//! - GET-M-BLK (`$18AD` / `$15F2`) finds a block. CHK-AGAIN (`$18B1` /
//!   `$15F6`) wants GAP high eight times running, CHK-AG-2 (`$18BE` / `$1608`)
//!   then wants it low six times running, and DR-READY (`$18D2` / `$1620`)
//!   waits for SYNC low. After a block has been used, that is the eight high
//!   reads, six of the low ones and the seventh. Coming in part of the way
//!   through, the loop first uses up the rest of the round.
//! - The second edition gives up in time: after 499 GAP reads for a data block
//!   (`$15EF`) or 65535 for a header (`$15E6`), and it goes back to look for a
//!   gap after 60 reads without SYNC (`$161E`). Fifteen reads are enough here.
//! - INIR (`$18DE` / `$1633`) then reads 15 bytes for a header or 528 for a
//!   data block. GET-M-HD2 (`$12C4` / `$13A9`) and G-RDES (`$1E53` / `$1E5E`)
//!   read 15 bytes of either kind. Rule 2 drops the rest of a data block, so
//!   the next read finds a header.
//! - A block is written over a data block after its header has been read.
//!   Between the two the ROM reads the status port twice (`$1287` or `$1ABF`,
//!   then `$187C` / `$136C` or `$1FB3`, then `$15B7`), or once in ERASE
//!   (`$187C` / `$15B7`). The first read moves on to the data block and the
//!   second stays there, as does the start of the write.
//! - OTIR (`$1895` / `$15D0`) writes 30 bytes for a header or 543 for a data
//!   block. Each is a 12-byte preamble, the block, and three bytes too many.
//!   The three are dropped.
//! - FORMAT (`$1B6E` / `$1B5D`) reads the status port twice before its first
//!   header (`$1B7E`, `$187C` / `$1B6D`, `$15B7`). Rule 5 starts it on a
//!   header, and two reads are too few for rule 4 to move it off. It reads the
//!   port once before each later header.
//! - The first edition's FORMAT also reads the port before each data block. The
//!   second edition's does not: WR-BLK (`$16AF`) goes straight from the header
//!   to `$E2` in the control port. That is why rule 2 counts the start of a
//!   write.
//! - WR-BLK writes 641 bytes: a preamble, a record descriptor and 614 bytes of
//!   `$FC`. That is 101 more than a data block holds, and they are dropped.
//!   READ-BLK (`$165A`) finds the block with the same counts as GET-M-BLK but
//!   reads 627 bytes, and wants `$FC` in the last 612. The block ends in `$FC`,
//!   so the repeats of its last byte satisfy the extra 99.
//!
//! ERASE is not modelled, and neither is R/W beyond rule 2. A write to the data
//! port always writes.
//!
//! RS-232 and the network are ports and lines only: nothing is timed, and WAIT
//! does not hold the processor.

mod drive;
mod tape;

#[cfg(test)]
mod tests;

use std::error::Error;
use std::fmt;

use emu198x_bus_sinclair_zx_spectrum::{MemoryIntercept, Peripheral};
use serde::{Deserialize, Deserializer, Serialize, de};

use drive::{Drive, Status};
pub use tape::{DATA_LEN, HEADER_LEN, MAX_SECTORS, MIN_SECTORS, MicrodriveTape, SECTOR_LEN};

/// Size of the interface's ROM.
pub const INTERFACE1_ROM_BYTES: usize = 0x2000;
/// Microdrives in the chain.
pub const MICRODRIVE_COUNT: usize = 8;

/// Where the main ROM, and so the paged area, ends.
const PAGED_END: u16 = 0x4000;

/// Fetches that page the ROM in: ST-SHADOW and CLOSE-CL.
const PAGE_IN: [u16; 2] = [0x0008, 0x1708];
/// The fetch that pages it out: UNPAGE.
const PAGE_OUT: u16 = 0x0700;

// Port $EF, read. Service manual, section 1.1.4.
const STATUS_WRITE_PROTECT: u8 = 1 << 0;
const STATUS_SYNC: u8 = 1 << 1;
const STATUS_GAP: u8 = 1 << 2;
const STATUS_DTR: u8 = 1 << 3;
const STATUS_BUSY: u8 = 1 << 4;
const STATUS_UNUSED: u8 = 0b1110_0000;

// Port $EF, written.
const CONTROL_COMMS_DATA: u8 = 1 << 0;
const CONTROL_COMMS_CLK: u8 = 1 << 1;
/// Low to write, high to read (service manual, section 1.2).
const CONTROL_READ: u8 = 1 << 2;
const CONTROL_CTS: u8 = 1 << 4;
const CONTROL_WAIT: u8 = 1 << 5;

// Port $F7.
const SERIAL_NET: u8 = 1 << 0;
const SERIAL_TX: u8 = 1 << 7;
const SERIAL_UNUSED: u8 = 0b0111_1110;

/// A ROM image that is not [`INTERFACE1_ROM_BYTES`] long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interface1RomError {
    /// The length given.
    pub actual: usize,
}

impl fmt::Display for Interface1RomError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Interface 1 ROM must be {INTERFACE1_ROM_BYTES} bytes, not {}",
            self.actual
        )
    }
}

impl Error for Interface1RomError {}

/// The interface's ports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Port {
    /// `$E7`
    Data,
    /// `$EF`
    Control,
    /// `$F7`
    Serial,
}

impl Port {
    const fn decode(port: u16) -> Option<Self> {
        let a3 = port & (1 << 3) != 0;
        let a4 = port & (1 << 4) != 0;
        match (a4, a3) {
            (false, false) => Some(Self::Data),
            (false, true) => Some(Self::Control),
            (true, false) => Some(Self::Serial),
            (true, true) => None,
        }
    }
}

/// A ZX Interface 1 and its eight Microdrives.
///
/// The field order is the saved form.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Interface1 {
    attached: bool,
    #[serde(deserialize_with = "rom_image")]
    rom: Vec<u8>,
    paged: bool,
    drives: [Drive; MICRODRIVE_COUNT],
    comms_clk: bool,
    comms_data: bool,
    cts: bool,
    wait: bool,
    net_out: bool,
    /// Network input, port `$F7` bit 0.
    pub net_in: bool,
    /// RS-232 Tx DATA, which the Spectrum receives: port `$F7` bit 7.
    pub tx: bool,
    /// RS-232 DTR, port `$EF` bit 3.
    pub dtr: bool,
    /// BUSY, port `$EF` bit 4.
    pub busy: bool,
}

/// Reads a saved ROM: none, or a whole one.
fn rom_image<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
    let rom = Vec::<u8>::deserialize(deserializer)?;
    if rom.is_empty() || rom.len() == INTERFACE1_ROM_BYTES {
        Ok(rom)
    } else {
        Err(de::Error::custom(Interface1RomError { actual: rom.len() }))
    }
}

impl Interface1 {
    /// An unplugged interface with eight empty drives.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Plugs the interface in with the given ROM, and resets it.
    ///
    /// # Errors
    ///
    /// Returns [`Interface1RomError`], and changes nothing, unless the ROM is
    /// [`INTERFACE1_ROM_BYTES`] long.
    pub fn attach(&mut self, rom: &[u8]) -> Result<(), Interface1RomError> {
        if rom.len() != INTERFACE1_ROM_BYTES {
            return Err(Interface1RomError { actual: rom.len() });
        }
        self.rom = rom.to_vec();
        self.attached = true;
        self.reset();
        Ok(())
    }

    /// True once a ROM has been attached.
    #[must_use]
    pub const fn is_attached(&self) -> bool {
        self.attached
    }

    /// True while the interface's ROM covers the main ROM.
    #[must_use]
    pub const fn is_paged(&self) -> bool {
        self.attached && self.paged
    }

    /// The CTS level last written. The ROM raises it to ask for a byte
    /// (`$0BAD`).
    #[must_use]
    pub const fn cts(&self) -> bool {
        self.cts
    }

    /// The level last written to the network and Rx DATA output.
    #[must_use]
    pub const fn net_out(&self) -> bool {
        self.net_out
    }

    /// True while drive `index`, counted from 0, is turning.
    #[must_use]
    pub fn motor_on(&self, index: usize) -> bool {
        self.drives.get(index).is_some_and(Drive::motor)
    }

    /// Pages the ROM out, stops the motors, takes the output lines low and
    /// puts each tape at its start. Cartridges stay in their drives.
    pub fn reset(&mut self) {
        self.paged = false;
        self.comms_clk = false;
        self.comms_data = false;
        self.cts = false;
        self.wait = false;
        self.net_out = false;
        self.drives.iter_mut().for_each(Drive::reset);
    }

    /// Puts a copy of a formatted tape in drive `index`, replacing any
    /// cartridge there. Returns false if there is no such drive.
    pub fn insert(&mut self, index: usize, tape: &MicrodriveTape) -> bool {
        self.drives
            .get_mut(index)
            .map(|drive| drive.insert(tape.clone()))
            .is_some()
    }

    /// Puts an unformatted tape in drive `index`, replacing any cartridge
    /// there. The size is as for [`MicrodriveTape::blank`]. Returns false if
    /// there is no such drive.
    pub fn insert_blank(&mut self, index: usize, sector_count: usize) -> bool {
        self.drives
            .get_mut(index)
            .map(|drive| drive.insert_blank(sector_count))
            .is_some()
    }

    /// Takes the cartridge out of drive `index`.
    pub fn eject(&mut self, index: usize) -> Option<MicrodriveTape> {
        self.drives.get_mut(index)?.eject()
    }

    /// A copy of the cartridge in drive `index`.
    #[must_use]
    pub fn cartridge(&self, index: usize) -> Option<MicrodriveTape> {
        self.drives.get(index)?.tape().cloned()
    }

    /// True if the cartridge in drive `index` has been written to since it
    /// went in.
    #[must_use]
    pub fn cartridge_modified(&self, index: usize) -> bool {
        self.drives.get(index).is_some_and(Drive::modified)
    }

    /// The selected drive. The service manual allows one at a time; if
    /// software selects more, the lowest numbered one answers.
    fn selected(&mut self) -> Option<&mut Drive> {
        self.drives.iter_mut().find(|drive| drive.motor())
    }

    fn read_status(&mut self) -> u8 {
        let status = self.selected().map_or(Status::IDLE, Drive::read_status);
        STATUS_UNUSED
            | level(status.write_protect, STATUS_WRITE_PROTECT)
            | level(status.sync, STATUS_SYNC)
            | level(status.gap, STATUS_GAP)
            | level(self.dtr, STATUS_DTR)
            | level(self.busy, STATUS_BUSY)
    }

    fn write_control(&mut self, value: u8) {
        let clk = value & CONTROL_COMMS_CLK != 0;
        let data = value & CONTROL_COMMS_DATA != 0;
        if self.comms_clk && !clk {
            let mut select = !data;
            for drive in &mut self.drives {
                let passed_on = drive.motor();
                drive.set_motor(select);
                select = passed_on;
            }
        }
        if value & CONTROL_READ == 0
            && let Some(drive) = self.selected()
        {
            drive.start_write();
        }
        self.comms_clk = clk;
        self.comms_data = data;
        self.cts = value & CONTROL_CTS != 0;
        self.wait = value & CONTROL_WAIT != 0;
    }
}

/// The bit, if the line is high.
const fn level(high: bool, bit: u8) -> u8 {
    if high { bit } else { 0 }
}

impl Peripheral for Interface1 {
    fn claims_port(&self, port: u16) -> bool {
        self.attached && Port::decode(port).is_some()
    }

    fn read(&mut self, port: u16) -> u8 {
        if !self.attached {
            return 0xFF;
        }
        match Port::decode(port) {
            Some(Port::Data) => self.selected().map_or(0xFF, Drive::read_data),
            Some(Port::Control) => self.read_status(),
            Some(Port::Serial) => {
                SERIAL_UNUSED | level(self.net_in, SERIAL_NET) | level(self.tx, SERIAL_TX)
            }
            None => 0xFF,
        }
    }

    fn write(&mut self, port: u16, value: u8) {
        if !self.attached {
            return;
        }
        match Port::decode(port) {
            Some(Port::Data) => {
                if let Some(drive) = self.selected() {
                    drive.write_data(value);
                }
            }
            Some(Port::Control) => self.write_control(value),
            Some(Port::Serial) => self.net_out = value & SERIAL_NET != 0,
            None => {}
        }
    }

    fn on_m1(&mut self, addr: u16) {
        if self.attached && PAGE_IN.contains(&addr) {
            self.paged = true;
        }
    }
}

impl MemoryIntercept for Interface1 {
    /// The ROM appears twice in the 16 KB it covers, since neither document
    /// shows A13 being decoded.
    fn read_memory(&self, addr: u16) -> Option<u8> {
        (self.is_paged() && addr < PAGED_END).then(|| {
            let index = usize::from(addr) % INTERFACE1_ROM_BYTES;
            self.rom.get(index).copied().unwrap_or(0xFF)
        })
    }

    fn write_memory(&mut self, addr: u16, _val: u8) -> bool {
        self.is_paged() && addr < PAGED_END
    }

    fn after_m1(&mut self, addr: u16) {
        if addr == PAGE_OUT {
            self.paged = false;
        }
    }
}
