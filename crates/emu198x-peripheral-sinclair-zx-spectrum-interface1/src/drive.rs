//! One Microdrive: a motor, a head and perhaps a cartridge.
//!
//! The tape is a ring of blocks: header, data, header, data. The head is in
//! one of them, some bytes in. See the crate documentation for how status
//! reads and data accesses move it.

use serde::{Deserialize, Serialize};

use crate::tape::{HEADER_LEN, MAX_SECTORS, MicrodriveTape, SECTOR_LEN};

/// Bytes in a data block (GET-M-BUF, `$18AA`).
const DATA_BLOCK_LEN: usize = SECTOR_LEN - HEADER_LEN;

/// The bytes written before every block (the PREAMBLE DATA table, `$13E5`).
pub(crate) const PREAMBLE: [u8; 12] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF, 0xFF];

/// Status reads that find GAP high. CHK-AGAIN (`$18B1`, or `$15F6` in the
/// second edition) needs eight in a row.
pub(crate) const GAP_READS: u8 = 8;
/// Status reads that find GAP and SYNC low. CHK-AG-2 (`$18BE`, `$1608`) needs
/// six in a row and DR-READY (`$18D2`, `$1620`) one more.
pub(crate) const SYNC_READS: u8 = 8;

/// Entries in the saved preamble list.
const PREAMBLE_STATES: usize = 512;
/// Where the data blocks' entries start in that list.
const DATA_STATES: usize = 256;
/// The entry of a block whose whole preamble is on the tape.
const PREAMBLE_GOOD: u8 = 0xFF;

/// What the status port sees of a drive, as line levels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Status {
    pub gap: bool,
    pub sync: bool,
    /// High when the tape may be written (service manual, section 1.2).
    pub write_protect: bool,
}

impl Status {
    /// The levels with no tape to read.
    pub const IDLE: Self = Self {
        gap: true,
        sync: true,
        write_protect: false,
    };
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "SavedCartridge", into = "SavedCartridge")]
struct Cartridge {
    tape: MicrodriveTape,
    /// One entry a block, headers from 0 and data blocks from 256: `$FF` for
    /// a good preamble, 0 for none, otherwise the bytes written so far.
    preambles: Vec<u8>,
    modified: bool,
}

impl Cartridge {
    fn formatted(tape: MicrodriveTape) -> Self {
        let mut cartridge = Self::unformatted(tape);
        for block in 0..cartridge.block_count() {
            cartridge.preambles[preamble_index(block)] = PREAMBLE_GOOD;
        }
        cartridge
    }

    fn unformatted(tape: MicrodriveTape) -> Self {
        Self {
            tape,
            preambles: vec![0; PREAMBLE_STATES],
            modified: false,
        }
    }

    const fn block_count(&self) -> usize {
        self.tape.sector_count() * 2
    }

    /// True when the block can be found by its preamble.
    fn readable(&self, block: usize) -> bool {
        self.preambles[preamble_index(block)] == PREAMBLE_GOOD
    }

    /// Records the preamble byte written at `position`. A wrong byte spoils
    /// the preamble, since the count then stops matching the position.
    fn write_preamble(&mut self, block: usize, position: usize, value: u8) {
        let state = &mut self.preambles[preamble_index(block)];
        let follows = position == 0 || usize::from(*state) == position;
        *state = if !follows || value != PREAMBLE[position] {
            0
        } else if position + 1 == PREAMBLE.len() {
            PREAMBLE_GOOD
        } else {
            // `position` is under 12, so this fits.
            position as u8 + 1
        };
    }
}

/// The sector a block is in, and 1 if it is the data block.
const fn split(block: usize) -> (usize, usize) {
    (block / 2, block % 2)
}

const fn preamble_index(block: usize) -> usize {
    let (sector, data) = split(block);
    sector + data * DATA_STATES
}

const fn block_start(block: usize) -> usize {
    let (sector, data) = split(block);
    sector * SECTOR_LEN + data * HEADER_LEN
}

const fn block_len(block: usize) -> usize {
    if block.is_multiple_of(2) {
        HEADER_LEN
    } else {
        DATA_BLOCK_LEN
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "SavedDrive", into = "SavedDrive")]
pub(crate) struct Drive {
    cartridge: Option<Cartridge>,
    motor: bool,
    /// The block under the head: even for headers, odd for data blocks.
    block: usize,
    /// Bytes of that block passed, not counting a preamble.
    offset: usize,
    /// Bytes moved since the block began, counting a written preamble.
    moved: usize,
    last_read: u8,
    gap: u8,
    sync: u8,
}

impl Default for Drive {
    fn default() -> Self {
        Self {
            cartridge: None,
            motor: false,
            block: 0,
            offset: 0,
            moved: 0,
            last_read: 0xFF,
            gap: GAP_READS,
            sync: SYNC_READS,
        }
    }
}

impl Drive {
    pub fn insert(&mut self, tape: MicrodriveTape) {
        self.load(Some(Cartridge::formatted(tape)));
    }

    pub fn insert_blank(&mut self, sector_count: usize) {
        let tape = MicrodriveTape::blank(sector_count);
        self.load(Some(Cartridge::unformatted(tape)));
    }

    pub fn eject(&mut self) -> Option<MicrodriveTape> {
        self.load(None).map(|cartridge| cartridge.tape)
    }

    /// Swaps the cartridge, leaving the motor as it was.
    fn load(&mut self, cartridge: Option<Cartridge>) -> Option<Cartridge> {
        let old = std::mem::replace(&mut self.cartridge, cartridge);
        self.enter_block(0);
        old
    }

    pub fn tape(&self) -> Option<&MicrodriveTape> {
        self.cartridge.as_ref().map(|cartridge| &cartridge.tape)
    }

    pub fn modified(&self) -> bool {
        self.cartridge.as_ref().is_some_and(|c| c.modified)
    }

    pub const fn motor(&self) -> bool {
        self.motor
    }

    /// Stops the motor and puts the tape at its start.
    pub fn reset(&mut self) {
        self.motor = false;
        self.last_read = 0xFF;
        self.enter_block(0);
    }

    /// Switches the motor. Starting it runs the tape on to the next header,
    /// because FORMAT writes a header first (`$1BEC`).
    pub fn set_motor(&mut self, on: bool) {
        if on && !self.motor {
            self.leave_used_block();
            if !self.block.is_multiple_of(2) {
                self.next_block();
            }
            self.enter_block(self.block);
        }
        self.motor = on;
    }

    fn enter_block(&mut self, block: usize) {
        self.block = block;
        self.offset = 0;
        self.moved = 0;
        self.gap = GAP_READS;
        self.sync = SYNC_READS;
    }

    fn next_block(&mut self) {
        let blocks = self.cartridge.as_ref().map_or(1, Cartridge::block_count);
        self.enter_block((self.block + 1) % blocks);
    }

    /// Leaves a block that has been used, in part or in full.
    fn leave_used_block(&mut self) {
        if self.moved > 0 {
            self.next_block();
        }
    }

    /// Starts a write. The second edition's FORMAT writes a data block straight
    /// after a header (`$16B5`), with no status read to move the tape on.
    pub fn start_write(&mut self) {
        self.leave_used_block();
    }

    /// Reads the status lines, which takes one step through gap and sync.
    pub fn read_status(&mut self) -> Status {
        self.leave_used_block();
        let Some(cartridge) = &self.cartridge else {
            return Status::IDLE;
        };
        let write_protect = !cartridge.tape.write_protected;
        let readable = cartridge.readable(self.block);

        if self.gap == 0 && !readable {
            self.next_block();
        } else if self.gap == 0 && self.sync == 0 {
            self.enter_block(self.block);
        }
        // An unreadable block never gets past its gap.
        let in_gap = self.gap > 0;
        if in_gap {
            self.gap -= 1;
        } else {
            self.sync -= 1;
        }
        Status {
            gap: in_gap,
            sync: in_gap,
            write_protect,
        }
    }

    /// Reads the byte under the head and moves on. Past the end of the block
    /// the last byte repeats.
    pub fn read_data(&mut self) -> u8 {
        let Some(cartridge) = &self.cartridge else {
            return 0xFF;
        };
        if self.offset < block_len(self.block) {
            let index = block_start(self.block) + self.offset;
            self.last_read = cartridge.tape.sectors()[index];
            self.offset += 1;
        }
        self.moved = self.moved.saturating_add(1);
        self.last_read
    }

    /// Writes a byte and moves on. The first twelve in a block are its
    /// preamble, and any past its end are dropped. A protected tape moves but
    /// keeps its contents.
    pub fn write_data(&mut self, value: u8) {
        let Some(cartridge) = &mut self.cartridge else {
            return;
        };
        let writable = !cartridge.tape.write_protected;
        if self.moved < PREAMBLE.len() {
            if writable {
                cartridge.write_preamble(self.block, self.moved, value);
                cartridge.modified = true;
            }
        } else if self.offset < block_len(self.block) {
            if writable {
                let index = block_start(self.block) + self.offset;
                cartridge.tape.sectors_mut()[index] = value;
                cartridge.modified = true;
            }
            self.offset += 1;
        }
        self.moved = self.moved.saturating_add(1);
    }
}

/// A cartridge as saved.
#[derive(Serialize, Deserialize)]
struct SavedCartridge {
    sectors: Vec<u8>,
    write_protected: bool,
    preambles: Vec<u8>,
    modified: bool,
}

impl From<Cartridge> for SavedCartridge {
    fn from(cartridge: Cartridge) -> Self {
        Self {
            sectors: cartridge.tape.sectors().to_vec(),
            write_protected: cartridge.tape.write_protected,
            preambles: cartridge.preambles,
            modified: cartridge.modified,
        }
    }
}

impl TryFrom<SavedCartridge> for Cartridge {
    type Error = String;

    fn try_from(saved: SavedCartridge) -> Result<Self, Self::Error> {
        if saved.preambles.len() != PREAMBLE_STATES {
            return Err(format!(
                "a cartridge has {PREAMBLE_STATES} preamble states, not {}",
                saved.preambles.len()
            ));
        }
        let length = saved.sectors.len();
        let tape = MicrodriveTape::new(saved.sectors, saved.write_protected).ok_or_else(|| {
            format!("{length} bytes is not 1 to {MAX_SECTORS} sectors of {SECTOR_LEN}")
        })?;
        Ok(Self {
            tape,
            preambles: saved.preambles,
            modified: saved.modified,
        })
    }
}

/// A drive as saved.
#[derive(Serialize, Deserialize)]
struct SavedDrive {
    cartridge: Option<Cartridge>,
    motor: bool,
    head: usize,
    moved: usize,
    block_len: usize,
    last_read: u8,
    gap: u8,
    sync: u8,
}

impl From<Drive> for SavedDrive {
    fn from(drive: Drive) -> Self {
        // Past the last block, the head is back at the start of the loop.
        let head = drive.cartridge.as_ref().map_or(0, |cartridge| {
            (block_start(drive.block) + drive.offset) % cartridge.tape.sectors().len()
        });
        Self {
            cartridge: drive.cartridge,
            motor: drive.motor,
            head,
            moved: drive.moved,
            block_len: block_len(drive.block),
            last_read: drive.last_read,
            gap: drive.gap,
            sync: drive.sync,
        }
    }
}

impl From<SavedDrive> for Drive {
    fn from(saved: SavedDrive) -> Self {
        let mut drive = Self {
            cartridge: saved.cartridge,
            motor: saved.motor,
            last_read: saved.last_read,
            gap: saved.gap,
            sync: saved.sync,
            ..Self::default()
        };
        let Some(cartridge) = &drive.cartridge else {
            return drive;
        };
        let head = saved.head % cartridge.tape.sectors().len();
        let within = head % SECTOR_LEN;
        drive.block = head / SECTOR_LEN * 2 + usize::from(within >= HEADER_LEN);
        drive.offset = head - block_start(drive.block);
        // At the end of a block the head is on the first byte of the next.
        // The two are of different kinds, so the saved length says which one
        // it belongs to.
        if drive.offset == 0 && saved.moved > 0 && saved.block_len != block_len(drive.block) {
            let blocks = cartridge.block_count();
            drive.block = (drive.block + blocks - 1) % blocks;
            drive.offset = block_len(drive.block);
        }
        drive.moved = saved.moved.max(drive.offset);
        drive
    }
}
