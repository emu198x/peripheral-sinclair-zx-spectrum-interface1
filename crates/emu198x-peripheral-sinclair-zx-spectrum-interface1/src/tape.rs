//! A Microdrive cartridge: a loop of tape cut into sectors.
//!
//! "The Shadow ROM Disassembly" gives the layout. FORMAT (`$1B6E`) writes
//! each sector as a header block and then a data block. Without their
//! preambles they are:
//!
//! - header, 15 bytes: flag, sector number, two unused bytes, the ten
//!   character cartridge name, checksum (read whole by GET-M-HD, `$18A3`)
//! - data block, 528 bytes: a 15-byte record descriptor laid out like the
//!   header, 512 bytes of data, checksum (read whole by GET-M-BUF, `$18A9`)

/// Bytes in a header, and in the record descriptor that starts a data block.
pub const HEADER_LEN: usize = 15;
/// Bytes of user data in a sector.
pub const DATA_LEN: usize = 512;
/// Bytes kept for one sector: header, record descriptor, data, checksum.
pub const SECTOR_LEN: usize = HEADER_LEN + HEADER_LEN + DATA_LEN + 1;
/// Most sectors on a tape. FORMAT numbers them from 254 down to 1
/// (`$1B8A`-`$1C08`).
pub const MAX_SECTORS: usize = 254;
/// Fewest sectors [`MicrodriveTape::blank`] makes.
pub const MIN_SECTORS: usize = 10;

/// The contents of a cartridge, as sectors in tape order.
///
/// Preambles and gaps are not held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MicrodriveTape {
    sectors: Vec<u8>,
    /// True when the write-protect tab has been removed.
    pub write_protected: bool,
}

impl MicrodriveTape {
    /// Makes a tape from whole sectors of [`SECTOR_LEN`] bytes.
    ///
    /// Returns `None` unless there are 1 to [`MAX_SECTORS`] of them.
    #[must_use]
    pub fn new(sectors: Vec<u8>, write_protected: bool) -> Option<Self> {
        let whole = sectors.len().is_multiple_of(SECTOR_LEN);
        let count = sectors.len() / SECTOR_LEN;
        (whole && (1..=MAX_SECTORS).contains(&count)).then_some(Self {
            sectors,
            write_protected,
        })
    }

    /// Makes an unformatted tape: every byte `$FF`, not write protected.
    ///
    /// The count is held to [`MIN_SECTORS`]..=[`MAX_SECTORS`].
    #[must_use]
    pub fn blank(sector_count: usize) -> Self {
        let count = sector_count.clamp(MIN_SECTORS, MAX_SECTORS);
        Self {
            sectors: vec![0xFF; count * SECTOR_LEN],
            write_protected: false,
        }
    }

    /// How many sectors the tape holds.
    #[must_use]
    pub const fn sector_count(&self) -> usize {
        self.sectors.len() / SECTOR_LEN
    }

    /// Every sector's bytes, in tape order.
    #[must_use]
    pub fn sectors(&self) -> &[u8] {
        &self.sectors
    }

    /// One sector's bytes, counted from the start of the tape.
    #[must_use]
    pub fn sector(&self, index: usize) -> Option<&[u8]> {
        let (sectors, _) = self.sectors.as_chunks::<SECTOR_LEN>();
        sectors.get(index).map(|sector| &sector[..])
    }

    pub(crate) fn sectors_mut(&mut self) -> &mut [u8] {
        &mut self.sectors
    }
}
