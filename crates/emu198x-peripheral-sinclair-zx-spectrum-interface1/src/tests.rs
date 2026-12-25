//! Tests against "The Shadow ROM Disassembly" (`$` addresses) and the service
//! manual (section numbers). The tests in [`edition_2`] use addresses in the
//! second edition of the ROM.

use super::*;
use crate::drive::PREAMBLE;

const DATA_BLOCK_LEN: usize = SECTOR_LEN - HEADER_LEN;

/// What the ROM does with the interface, loop by loop.
struct Rom {
    interface: Interface1,
}

/// "Microdrive not present" (`$1828`).
#[derive(Debug, PartialEq, Eq)]
struct NotPresent;

/// `$1341`: the ROM's checksum, a sum with end-around carry.
fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |sum: u8, &byte| {
        let (low, carry) = sum.overflowing_add(byte);
        match low.wrapping_add(1).wrapping_add(u8::from(carry)) {
            0 => 0,
            total => total - 1,
        }
    })
}

fn header(number: u8, name: &[u8; 10]) -> Vec<u8> {
    let mut block = vec![0x01, number, 0, 0];
    block.extend_from_slice(name);
    block.push(checksum(&block));
    block
}

fn data_block(flag: u8, record: u8, length: u16, name: &[u8; 10], fill: u8) -> Vec<u8> {
    let [low, high] = length.to_le_bytes();
    let mut block = vec![flag, record, low, high];
    block.extend_from_slice(name);
    block.push(checksum(&block));
    block.extend_from_slice(&[fill; DATA_LEN]);
    block.push(checksum(&block[HEADER_LEN..]));
    block
}

/// A tape of good sectors, numbered downwards as FORMAT leaves them.
fn formatted_tape(sectors: u8) -> MicrodriveTape {
    let mut bytes = Vec::new();
    for number in (1..=sectors).rev() {
        bytes.extend(header(number, b"cartridge "));
        bytes.extend(data_block(0, number, 0, b"record    ", number));
    }
    MicrodriveTape::new(bytes, false).expect("whole sectors")
}

fn plugged_in() -> Interface1 {
    let mut interface = Interface1::new();
    interface
        .attach(&[0; INTERFACE1_ROM_BYTES])
        .expect("an 8 KB ROM");
    interface
}

impl Rom {
    /// Plugs in, and sends what START-4 sends (`$00BD`-`$00C3`).
    fn new() -> Self {
        let mut rom = Self {
            interface: plugged_in(),
        };
        rom.interface.write(0x01F7, 0x01);
        rom.interface.write(0xEEEF, 0xEE);
        rom
    }

    fn with_tape(tape: &MicrodriveTape) -> Self {
        let mut rom = Self::new();
        assert!(rom.interface.insert(0, tape));
        rom
    }

    fn status(&mut self) -> u8 {
        self.interface.read(0x7FEF)
    }

    fn control(&mut self, value: u8) {
        self.interface
            .write(u16::from_be_bytes([value, 0xEF]), value);
    }

    fn gap(&mut self) -> bool {
        self.status() & 0x04 != 0
    }

    /// `$182A`, SW-MOTOR: drive 1 to 8, or 0 for none.
    fn sw_motor(&mut self, drive: u8) {
        let mut c = 0u8.wrapping_sub(drive).wrapping_add(9);
        for _ in 0..8 {
            c = c.wrapping_sub(1);
            if c == 0 {
                self.interface.write(0x01F7, 0x01);
                self.control(0xEE);
                self.control(0xEC);
            } else {
                self.control(0xEF);
                self.interface.write(0x00F7, 0x00);
                self.control(0xED);
            }
        }
        self.interface.write(0x01F7, 0x01);
        self.control(0xEE);
    }

    /// `$17F7`, SEL-DRIVE.
    fn sel_drive(&mut self, drive: u8) -> Result<(), NotPresent> {
        self.sw_motor(drive);
        if drive == 0 {
            return Ok(());
        }
        for _ in 0..0x1388 {
            if (0..6).all(|_| !self.gap()) {
                return Ok(());
            }
        }
        self.sw_motor(0);
        Err(NotPresent)
    }

    /// `$18AD`, GET-M-BLK. The ROM would wait for ever; this gives up.
    fn get_m_blk(&mut self, length: usize) -> Vec<u8> {
        let mut patience = 0..20_000;
        let mut poll = |rom: &mut Self| {
            patience.next().expect("the ROM would hang here");
            rom.status()
        };
        // $18B1, CHK-AGAIN
        let mut run = 0;
        while run < 8 {
            run = if poll(self) & 0x04 != 0 { run + 1 } else { 0 };
        }
        // $18BE, CHK-AG-2
        run = 0;
        while run < 6 {
            run = if poll(self) & 0x04 == 0 { run + 1 } else { 0 };
        }
        self.control(0xEE);
        // $18D2, DR-READY
        while poll(self) & 0x02 != 0 {}
        // $18DE, INIR
        let bytes = (0..length)
            .map(|count| {
                let b = (length - count).to_le_bytes()[0];
                self.interface.read(u16::from_be_bytes([b, 0xE7]))
            })
            .collect();
        self.control(0xEE);
        bytes
    }

    /// `$12C4`, GET-M-HD2: the next good header's sector number.
    fn get_m_hd2(&mut self) -> u8 {
        for _ in 0..2 * 508 {
            let block = self.get_m_blk(0x0F);
            if checksum(&block[..14]) == block[14] && block[0] & 1 != 0 {
                return block[1];
            }
        }
        panic!("no header on the tape");
    }

    /// `$187C`, OUT-M-BLK: the count is from `$1873` or `$1879`.
    fn out_m_blk(&mut self, block: &[u8], count: usize) {
        assert_eq!(PREAMBLE.len() + block.len() + 3, count);
        assert_eq!(self.status() & 0x01, 1, "write protected");
        self.control(0xE2);
        let bytes = PREAMBLE.iter().chain(block).chain(&[0xA5; 3]);
        for (sent, &byte) in bytes.enumerate() {
            let b = (count - sent).to_le_bytes()[0];
            self.interface.write(u16::from_be_bytes([b, 0xE7]), byte);
        }
        self.control(0xE6);
    }

    fn out_m_hd(&mut self, block: &[u8]) {
        self.out_m_blk(block, 0x001E);
    }

    fn out_m_buf(&mut self, block: &[u8]) {
        self.out_m_blk(block, 0x021F);
    }

    /// `$1286`-`$12A4`, the write in SEND-BLK; also `$1ABF` in WR-SECTOR.
    fn send_after_header(&mut self, block: &[u8]) {
        assert_eq!(self.status() & 0x01, 1, "write protected");
        self.control(0xE6);
        self.out_m_buf(block);
        self.control(0xEE);
    }

    /// `$1B74`-`$1C08`, the writing half of FORMAT, stopping after `sectors`.
    fn format_write(&mut self, drive: u8, sectors: usize) {
        self.sw_motor(drive);
        assert_eq!(self.status() & 0x01, 1, "write protected");
        self.control(0xE6);
        for number in (1..=254).rev().take(sectors) {
            self.out_m_hd(&header(number, b"new tape  "));
            self.out_m_buf(&data_block(0x02, 0, 0, b"\0         ", 0xFC));
        }
        self.control(0xEE);
    }

    /// `$1B6E`, FORMAT. Returns the sectors it found usable.
    fn format(&mut self, drive: u8) -> Vec<u8> {
        self.format_write(drive, 254);
        self.sel_drive(drive).expect("$1C11");

        // $1C1B, CHK-SCT
        let mut usable = Vec::new();
        for _ in 0..255 {
            let number = self.get_m_hd2();
            if usable.contains(&number) {
                continue;
            }
            let block = self.get_m_blk(0x210);
            if checksum(&block[..14]) == block[14] && checksum(&block[15..527]) == block[527] {
                usable.push(number);
            }
        }

        // $1C46, MARK-FREE
        let mut to_mark = usable.clone();
        while !to_mark.is_empty() {
            let number = self.get_m_hd2();
            if let Some(found) = to_mark.iter().position(|&n| n == number) {
                to_mark.swap_remove(found);
                self.send_after_header(&data_block(0, 0, 0, b"\0         ", 0xFC));
            }
        }
        self.sel_drive(0).expect("motors off");
        usable
    }
}

fn motors(interface: &Interface1) -> Vec<usize> {
    (0..MICRODRIVE_COUNT)
        .filter(|&drive| interface.motor_on(drive))
        .collect()
}

// Tapes

#[test]
fn a_tape_is_1_to_254_whole_sectors() {
    assert_eq!(SECTOR_LEN, 543);
    assert!(MicrodriveTape::new(vec![], false).is_none());
    assert!(MicrodriveTape::new(vec![0; SECTOR_LEN - 1], false).is_none());
    assert!(MicrodriveTape::new(vec![0; SECTOR_LEN + 1], false).is_none());
    assert!(MicrodriveTape::new(vec![0; SECTOR_LEN * 255], false).is_none());

    let tape = MicrodriveTape::new(vec![7; SECTOR_LEN * 254], true).expect("254 sectors");
    assert_eq!(tape.sector_count(), 254);
    assert!(tape.write_protected);
    assert_eq!(tape.sectors().len(), SECTOR_LEN * 254);
    assert_eq!(tape.sector(253), Some(&[7; SECTOR_LEN][..]));
    assert_eq!(tape.sector(254), None);
    assert!(MicrodriveTape::new(vec![0; SECTOR_LEN], false).is_some());
}

#[test]
fn a_blank_tape_is_all_ones_and_10_to_254_sectors() {
    assert_eq!(MicrodriveTape::blank(0).sector_count(), MIN_SECTORS);
    assert_eq!(MicrodriveTape::blank(180).sector_count(), 180);
    assert_eq!(MicrodriveTape::blank(999).sector_count(), MAX_SECTORS);
    let tape = MicrodriveTape::blank(10);
    assert!(!tape.write_protected);
    assert!(tape.sectors().iter().all(|&byte| byte == 0xFF));
}

// ROM and paging

#[test]
fn attach_refuses_a_rom_of_the_wrong_size_and_changes_nothing() {
    let mut interface = Interface1::new();
    let error = interface.attach(&[0; 100]).expect_err("too short");
    assert_eq!(error, Interface1RomError { actual: 100 });
    assert!(error.to_string().contains("100"));
    assert_eq!(interface, Interface1::new());
}

#[test]
fn unplugged_it_does_nothing() {
    let mut interface = Interface1::new();
    interface.on_m1(0x0008);
    interface.after_m1(0x0008);
    interface.write(0x00F7, 0x01);
    interface.write(0x00EF, 0xFE);
    interface.write(0x00EF, 0xEC);
    assert!(!interface.claims_port(0x00EF));
    assert_eq!(interface.read(0x00EF), 0xFF);
    assert_eq!(interface.read_memory(0), None);
    assert!(!interface.write_memory(0, 0));
    assert_eq!(interface, Interface1::new());
}

#[test]
fn fetches_from_0008_and_1708_page_the_rom_in_before_the_read() {
    for address in [0x0008, 0x1708] {
        let mut interface = plugged_in();
        interface.after_m1(address);
        assert_eq!(interface.read_memory(address), None);
        interface.on_m1(address);
        assert!(interface.is_paged());
        assert_eq!(interface.read_memory(address), Some(0));
    }
    let mut interface = plugged_in();
    for address in (0..=0xFFFF).filter(|a| ![0x0008, 0x1708].contains(a)) {
        interface.on_m1(address);
        assert!(!interface.is_paged(), "{address:04X}");
    }
}

#[test]
fn the_ret_at_0700_comes_from_the_interface_rom() {
    let mut image = [0; INTERFACE1_ROM_BYTES];
    image[0x0700] = 0xC9;
    let mut interface = Interface1::new();
    interface.attach(&image).expect("an 8 KB ROM");
    interface.on_m1(0x0008);
    interface.on_m1(0x0700);
    assert_eq!(interface.read_memory(0x0700), Some(0xC9));
    interface.after_m1(0x0700);
    assert!(!interface.is_paged());
    assert_eq!(interface.read_memory(0x0700), None);
}

#[test]
fn the_paged_rom_covers_the_main_rom_and_swallows_writes() {
    let mut image = [0; INTERFACE1_ROM_BYTES];
    image[0x1FFF] = 0x42;
    let mut interface = Interface1::new();
    interface.attach(&image).expect("an 8 KB ROM");
    assert!(!interface.write_memory(0x1FFF, 1));
    interface.on_m1(0x0008);
    assert!(interface.write_memory(0x1FFF, 1));
    assert!(interface.write_memory(0x3FFF, 1));
    assert!(!interface.write_memory(0x4000, 1));
    assert_eq!(interface.read_memory(0x1FFF), Some(0x42));
    assert_eq!(interface.read_memory(0x3FFF), Some(0x42));
    assert_eq!(interface.read_memory(0x4000), None);
}

// Ports: service manual, section 1.1.4

#[test]
fn only_a3_and_a4_are_decoded() {
    assert_eq!(Port::decode(0xE7), Some(Port::Data));
    assert_eq!(Port::decode(0xEF), Some(Port::Control));
    assert_eq!(Port::decode(0xF7), Some(Port::Serial));
    let interface = plugged_in();
    for port in 0..=0xFFFF {
        assert_eq!(Port::decode(port), Port::decode(port & 0x18));
        assert_eq!(interface.claims_port(port), port & 0x18 != 0x18);
    }
    // TEST-BRK's keyboard ports ($18E9).
    assert!(!interface.claims_port(0x7FFE));
    assert!(!interface.claims_port(0xFEFE));
}

#[test]
fn input_lines_reach_their_bits() {
    let mut interface = plugged_in();
    // GAP and SYNC are high and WRITE PROTECT low with no drive turning.
    assert_eq!(interface.read(0xEF) & 0x1F, 0b0_0110);
    assert_eq!(interface.read(0xF7) & 0x81, 0);
    interface.dtr = true;
    assert_eq!(interface.read(0xEF) & 0x1F, 0b0_1110);
    interface.busy = true;
    assert_eq!(interface.read(0xEF) & 0x1F, 0b1_1110);
    interface.net_in = true;
    assert_eq!(interface.read(0xF7) & 0x81, 0x01);
    interface.tx = true;
    assert_eq!(interface.read(0xF7) & 0x81, 0x81);
}

#[test]
fn output_lines_follow_their_bits() {
    let mut interface = plugged_in();
    interface.write(0xEF, 0xFE); // $0BAD, CTS high
    assert!(interface.cts());
    interface.write(0xEF, 0xEE); // $0BCB, CTS low
    assert!(!interface.cts());
    interface.write(0xF7, 0x01); // $0F89
    assert!(interface.net_out());
    interface.write(0xF7, 0xFE);
    assert!(!interface.net_out());
}

#[test]
fn the_data_port_floats_with_no_drive_or_no_cartridge() {
    let mut rom = Rom::new();
    assert_eq!(rom.interface.read(0xE7), 0xFF);
    rom.interface.write(0xE7, 0);
    rom.sw_motor(1);
    assert_eq!(rom.interface.read(0xE7), 0xFF);
    rom.interface.write(0xE7, 0);
    assert_eq!(rom.status() & 0x07, 0x06);
}

// Drive selection

#[test]
fn sw_motor_at_182a_turns_only_the_drive_asked_for() {
    let mut rom = Rom::new();
    for drive in [1, 2, 3, 4, 5, 6, 7, 8, 8, 3, 1, 1] {
        rom.sw_motor(drive);
        assert_eq!(motors(&rom.interface), [usize::from(drive) - 1]);
    }
    rom.sw_motor(0);
    assert!(motors(&rom.interface).is_empty());
    assert!(!rom.interface.motor_on(8));
}

#[test]
fn sel_drive_at_17f7_accepts_a_formatted_tape() {
    let mut rom = Rom::with_tape(&formatted_tape(10));
    assert_eq!(rom.sel_drive(1), Ok(()));
    assert_eq!(rom.sel_drive(1), Ok(()));
    assert!(rom.interface.motor_on(0));
}

#[test]
fn sel_drive_at_17f7_reports_an_empty_drive_or_a_blank_tape() {
    let mut rom = Rom::new();
    assert_eq!(rom.sel_drive(1), Err(NotPresent));
    assert!(rom.interface.insert_blank(0, 254));
    assert_eq!(rom.sel_drive(1), Err(NotPresent));
    assert!(motors(&rom.interface).is_empty());
}

#[test]
fn sel_drive_at_17f7_finds_the_one_sector_of_a_broken_off_format() {
    let mut rom = Rom::new();
    assert!(rom.interface.insert_blank(0, 254));
    rom.format_write(1, 1);
    assert_eq!(rom.sel_drive(1), Ok(()));
    assert_eq!(rom.get_m_hd2(), 254);
    assert_eq!(rom.get_m_hd2(), 254);
}

#[test]
fn write_protect_is_high_for_a_tape_that_can_be_written() {
    // Section 1.2, and the test at $1287.
    let mut tape = formatted_tape(10);
    let mut rom = Rom::with_tape(&tape);
    rom.sw_motor(1);
    assert_eq!(rom.status() & 0x01, 1);
    tape.write_protected = true;
    assert!(rom.interface.insert(0, &tape));
    assert_eq!(rom.status() & 0x01, 0);
}

// Reading

#[test]
fn a_block_gives_eight_gap_reads_then_eight_sync_reads() {
    let mut rom = Rom::with_tape(&formatted_tape(10));
    rom.sw_motor(1);
    for _ in 0..3 {
        for _ in 0..8 {
            assert_eq!(rom.status() & 0x06, 0x06);
        }
        for _ in 0..8 {
            assert_eq!(rom.status() & 0x06, 0x00);
        }
    }
}

#[test]
fn g_hd_rc_at_11a5_reads_every_sector_in_turn() {
    let tape = formatted_tape(10);
    let mut rom = Rom::with_tape(&tape);
    rom.sel_drive(1).expect("a formatted tape");
    for pass in 0..25 {
        let sector = tape.sector(pass % 10).expect("ten sectors");
        assert_eq!(rom.get_m_blk(0x0F), sector[..HEADER_LEN]);
        assert_eq!(rom.get_m_blk(0x210), sector[HEADER_LEN..]);
    }
    assert!(!rom.interface.cartridge_modified(0));
}

#[test]
fn g_rdes_at_1e53_leaves_the_rest_of_the_data_block() {
    // CAT reads a header, then only 15 bytes of the data block.
    let mut rom = Rom::with_tape(&formatted_tape(12));
    rom.sel_drive(1).expect("a formatted tape");
    for number in (1..=12).rev().cycle().take(30) {
        assert_eq!(rom.get_m_hd2(), number);
        assert_eq!(rom.get_m_blk(0x0F)[..2], [0, number]);
    }
}

#[test]
fn get_m_hd2_at_12c4_steps_over_data_blocks() {
    // RD-SECTOR ($1A51) asks for header after header.
    let mut rom = Rom::with_tape(&formatted_tape(12));
    rom.sel_drive(1).expect("a formatted tape");
    for number in (1..=12).rev().cycle().take(30) {
        assert_eq!(rom.get_m_hd2(), number);
    }
}

#[test]
fn get_m_blk_at_18ad_works_from_any_point_in_the_status_cycle() {
    let tape = formatted_tape(10);
    for early_reads in 0..40 {
        let mut rom = Rom::with_tape(&tape);
        rom.sw_motor(1);
        for _ in 0..early_reads {
            rom.status();
        }
        assert_eq!(rom.get_m_blk(0x0F), tape.sectors()[..HEADER_LEN]);
    }
}

#[test]
fn reads_past_a_block_repeat_its_last_byte() {
    let tape = formatted_tape(10);
    let mut rom = Rom::with_tape(&tape);
    rom.sel_drive(1).expect("a formatted tape");
    let block = rom.get_m_blk(0x0F + 2);
    assert_eq!(block[15..], [block[14]; 2]);
    assert_eq!(
        rom.get_m_blk(0x210),
        tape.sectors()[HEADER_LEN..SECTOR_LEN],
        "the tape did not run on"
    );
}

// Writing

#[test]
fn send_blk_at_1275_replaces_only_the_data_block() {
    let tape = formatted_tape(10);
    let mut rom = Rom::with_tape(&tape);
    let block = data_block(0x02, 5, 300, b"file      ", 0x55);
    rom.sel_drive(1).expect("a formatted tape");
    while rom.get_m_hd2() != 7 {}
    rom.send_after_header(&block);
    assert_eq!(rom.get_m_hd2(), 6);

    let mut expected = tape.sectors().to_vec();
    let start = 3 * SECTOR_LEN + HEADER_LEN;
    expected[start..start + DATA_BLOCK_LEN].copy_from_slice(&block);
    let written = rom.interface.cartridge(0).expect("still in the drive");
    assert_eq!(written.sectors(), expected);
    assert!(rom.interface.cartridge_modified(0));

    while rom.get_m_hd2() != 7 {}
    assert_eq!(rom.get_m_blk(0x210), block);
}

#[test]
fn erase_mk2_at_1dfb_writes_with_no_status_read_of_its_own() {
    // From header to data block, ERASE reads only the status at $187C.
    let mut rom = Rom::with_tape(&formatted_tape(10));
    let block = data_block(0, 0, 0, b"          ", 0);
    rom.sel_drive(1).expect("a formatted tape");
    for number in (1..=10).rev() {
        assert_eq!(rom.get_m_hd2(), number);
        rom.control(0xE6);
        rom.out_m_buf(&block);
        rom.control(0xEE);
    }
    let tape = rom.interface.eject(0).expect("still in the drive");
    for (index, number) in (1..=10).rev().enumerate() {
        let sector = tape.sector(index).expect("ten sectors");
        assert_eq!(sector[..HEADER_LEN], header(number, b"cartridge "));
        assert_eq!(sector[HEADER_LEN..], block);
    }
}

#[test]
fn a_protected_tape_keeps_its_contents() {
    let mut tape = formatted_tape(10);
    tape.write_protected = true;
    let mut rom = Rom::with_tape(&tape);
    rom.sel_drive(1).expect("a formatted tape");
    for byte in PREAMBLE.into_iter().chain([0x99; 20]) {
        rom.interface.write(0xE7, byte);
    }
    assert_eq!(rom.interface.cartridge(0), Some(tape));
    assert!(!rom.interface.cartridge_modified(0));
    assert_eq!(rom.get_m_blk(0x210)[..2], [0, 10], "the tape moved on");
}

#[test]
fn format_at_1b6e_makes_every_sector_usable() {
    for sectors in [10, 180, 254] {
        let mut rom = Rom::new();
        assert!(rom.interface.insert_blank(2, sectors));
        let mut usable = rom.format(3);
        assert_eq!(usable.len(), sectors);
        usable.sort_unstable();
        usable.dedup();
        assert_eq!(usable.len(), sectors, "no number is used twice");

        // Every sector is now free, so CAT ($1C76) counts them all.
        rom.sel_drive(3).expect("a formatted tape");
        for _ in 0..sectors {
            let number = rom.get_m_hd2();
            assert!(usable.contains(&number));
            let descriptor = rom.get_m_blk(0x0F);
            assert_eq!((descriptor[0] | descriptor[3]) & 0x02, 0);
        }
        assert!(rom.interface.cartridge_modified(2));
    }
}

#[test]
fn format_works_again_on_a_used_tape_with_the_motor_already_on() {
    let mut rom = Rom::with_tape(&formatted_tape(20));
    rom.sel_drive(1).expect("a formatted tape");
    rom.get_m_blk(0x0F);
    assert_eq!(rom.format(1).len(), 20);
}

#[test]
fn a_block_needs_the_whole_preamble_at_13e5() {
    let tape = formatted_tape(10);
    let good = PREAMBLE.to_vec();
    let mut spoiled = good.clone();
    spoiled[4] = 0x01;
    for (preamble, readable) in [(&good[..], true), (&good[..11], false), (&spoiled, false)] {
        let mut rom = Rom::with_tape(&tape);
        rom.sw_motor(1);
        for &byte in preamble {
            rom.interface.write(0xE7, byte);
        }
        // Go all the way round. The first header is only found if it is good.
        let mut found = Vec::new();
        for _ in 0..10 {
            found.push(rom.get_m_hd2());
        }
        assert_eq!(found.contains(&10), readable);
    }
}

// Cartridges

#[test]
fn cartridges_go_in_and_come_out() {
    let mut interface = Interface1::new();
    let tape = formatted_tape(10);
    assert!(interface.insert(7, &tape));
    assert!(!interface.insert(8, &tape));
    assert!(!interface.insert_blank(8, 10));
    assert_eq!(interface.cartridge(7), Some(tape.clone()));
    assert_eq!(interface.cartridge(6), None);
    assert_eq!(interface.cartridge(8), None);
    assert_eq!(interface.eject(7), Some(tape));
    assert_eq!(interface.eject(7), None);
    assert_eq!(interface.eject(8), None);
    assert!(!interface.cartridge_modified(7));
    assert!(!interface.cartridge_modified(8));
}

#[test]
fn reset_rewinds_and_stops_but_keeps_cartridges() {
    let tape = formatted_tape(10);
    let mut rom = Rom::with_tape(&tape);
    rom.sel_drive(1).expect("a formatted tape");
    rom.get_m_hd2();
    rom.get_m_hd2();
    rom.interface.on_m1(0x0008);
    rom.interface.write(0xF7, 1);
    rom.interface.reset();
    assert!(!rom.interface.is_paged());
    assert!(!rom.interface.net_out());
    assert!(motors(&rom.interface).is_empty());
    assert!(rom.interface.is_attached());
    rom.sel_drive(1).expect("the cartridge is still there");
    assert_eq!(rom.get_m_blk(0x0F), tape.sectors()[..HEADER_LEN]);
}

// The saved form

fn varint(mut value: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    while value >= 0x80 {
        bytes.push(value.to_le_bytes()[0] | 0x80);
        value >>= 7;
    }
    bytes.push(value.to_le_bytes()[0]);
    bytes
}

fn save(interface: &Interface1) -> Vec<u8> {
    postcard::to_allocvec(interface).expect("it can be saved")
}

fn load(bytes: &[u8]) -> Result<Interface1, postcard::Error> {
    postcard::from_bytes(bytes)
}

/// One drive's fields, for writing out by hand.
struct RawDrive {
    block: usize,
    offset: usize,
    moved: usize,
    counts: [u8; 3],
    sectors: Vec<u8>,
    preambles: Vec<u8>,
}

impl RawDrive {
    fn bytes(&self) -> Vec<u8> {
        let mut bytes = vec![1]; // motor on
        bytes.extend(varint(self.block));
        bytes.extend(varint(self.offset));
        bytes.extend(varint(self.moved));
        bytes.extend(self.counts); // gap, sync, last byte
        bytes.push(1); // a cartridge
        bytes.extend(varint(self.sectors.len()));
        bytes.extend(&self.sectors);
        bytes.push(0); // not protected
        bytes.extend(varint(self.preambles.len()));
        bytes.extend(&self.preambles);
        bytes.push(1); // modified
        bytes
    }
}

/// An attached interface with `drive` as drive 1 and the rest empty.
fn saved(rom: &[u8], drive: &[u8]) -> Vec<u8> {
    let mut bytes = vec![1]; // attached
    bytes.extend(varint(rom.len()));
    bytes.extend(rom);
    bytes.push(1); // paged
    bytes.extend(drive);
    for _ in 1..MICRODRIVE_COUNT {
        bytes.extend([0, 0, 0, 0, 8, 8, 0xFF, 0]);
    }
    bytes.extend([1, 0, 1, 0]); // CLK, DATA, CTS, WAIT
    bytes.push(1); // output line
    bytes.extend([0, 1, 0, 1]); // net_in, tx, dtr, busy
    bytes
}

#[test]
fn the_saved_form_is_these_bytes() {
    let mut image = [0; INTERFACE1_ROM_BYTES];
    image[0] = 0xE1;
    let tape = formatted_tape(10);
    let mut interface = Interface1::new();
    interface.attach(&image).expect("an 8 KB ROM");
    assert!(interface.insert(0, &tape));
    let mut rom = Rom { interface };
    rom.control(0xEE);
    rom.sel_drive(1).expect("a formatted tape");
    rom.get_m_blk(0x0F);
    // Twelve bytes of preamble and three of data, over the first data block.
    rom.status();
    for byte in PREAMBLE.into_iter().chain([1, 2, 3]) {
        rom.interface.write(0xE7, byte);
    }
    rom.control(0xDE); // CTS and CLK high, WAIT and DATA low
    rom.interface.on_m1(0x0008);
    rom.interface.tx = true;
    rom.interface.busy = true;

    let mut sectors = tape.sectors().to_vec();
    sectors[15..18].copy_from_slice(&[1, 2, 3]);
    let drive = RawDrive {
        block: 1,
        offset: 3,
        moved: 15,
        counts: [7, 8, sectors[14]],
        sectors,
        preambles: vec![0xFF; 20],
    };
    let expected = saved(&image, &drive.bytes());
    assert_eq!(save(&rom.interface), expected);
    assert_eq!(load(&expected), Ok(rom.interface));
}

#[test]
fn a_new_interface_saves_as_no_rom_and_eight_empty_drives() {
    let mut expected = vec![0, 0, 0];
    for _ in 0..MICRODRIVE_COUNT {
        expected.extend([0, 0, 0, 0, 8, 8, 0xFF, 0]);
    }
    expected.extend([0; 9]);
    assert_eq!(save(&Interface1::new()), expected);
}

#[test]
fn a_save_at_any_point_carries_on_where_it_was() {
    let mut rom = Rom::new();
    assert!(rom.interface.insert_blank(0, 10));
    let check = |rom: &Rom| {
        assert_eq!(load(&save(&rom.interface)), Ok(rom.interface.clone()));
    };
    rom.sw_motor(1);
    // Twice round the tape, so the head crosses the join while writing.
    for number in 0..20 {
        for block in [
            header(number, b"new tape  "),
            data_block(0, number, 0, b"          ", number),
        ] {
            rom.status();
            for byte in PREAMBLE.into_iter().chain(block).chain([0; 3]) {
                rom.interface.write(0xE7, byte);
                if rom.interface.cartridge_modified(0) && number % 9 == 0 {
                    check(&rom);
                }
            }
        }
    }
    for _ in 0..40 {
        rom.status();
        check(&rom);
    }
    for _ in 0..21 {
        rom.get_m_blk(0x0F);
        check(&rom);
    }
}

#[test]
fn files_with_other_gap_and_sync_counts_still_read() {
    let tape = formatted_tape(10);
    for gap in 0..=15 {
        for sync in 0..=15 {
            let drive = RawDrive {
                block: 2,
                offset: 0,
                moved: 0,
                counts: [gap, sync, 0],
                sectors: tape.sectors().to_vec(),
                preambles: vec![0xFF; 20],
            };
            let bytes = saved(&[0; INTERFACE1_ROM_BYTES], &drive.bytes());
            let interface = load(&bytes).expect("a good file");
            assert_eq!(save(&interface), bytes);
            let mut rom = Rom { interface };
            assert_eq!(
                rom.get_m_blk(0x0F),
                tape.sectors()[SECTOR_LEN..SECTOR_LEN + 15]
            );
        }
    }
}

#[test]
fn odd_values_in_a_file_never_panic() {
    let numbers = [0, 1, 11, 12, 14, 15, 16, 19, 20, 527, 528, 529, usize::MAX];
    for block in numbers {
        for offset in numbers {
            for moved in numbers {
                for state in [0, 5, 200, 255] {
                    let drive = RawDrive {
                        block,
                        offset,
                        moved,
                        counts: [state; 3],
                        sectors: vec![0x5A; SECTOR_LEN * 10],
                        preambles: vec![state; 20],
                    };
                    let bytes = saved(&[0; INTERFACE1_ROM_BYTES], &drive.bytes());
                    let length = if block % 2 == 0 { 15 } else { 528 };
                    let loaded = load(&bytes);
                    assert_eq!(loaded.is_ok(), block < 20 && offset <= length);
                    let Ok(loaded) = loaded else { continue };
                    let mut interface = loaded.clone();
                    for port in [0xE7, 0xE7, 0xEF, 0xE7, 0xEF, 0xEF] {
                        interface.read(port);
                    }
                    let mut interface = loaded;
                    for value in 0..=255 {
                        interface.write(0xE7, value);
                    }
                    for _ in 0..600 {
                        interface.read(0xE7);
                    }
                    interface.read(0xEF);
                    save(&interface);
                    interface.write(0xEF, 0xEC);
                    interface.reset();
                }
            }
        }
    }
}

#[test]
fn files_with_impossible_sizes_are_refused() {
    let image = [0; INTERFACE1_ROM_BYTES];
    let drive = |sectors: usize, preambles: usize| {
        RawDrive {
            block: 0,
            offset: 0,
            moved: 0,
            counts: [0; 3],
            sectors: vec![0; sectors],
            preambles: vec![0; preambles],
        }
        .bytes()
    };
    assert!(load(&saved(&image, &drive(SECTOR_LEN, 2))).is_ok());
    assert!(load(&saved(&image, &drive(0, 0))).is_err());
    assert!(load(&saved(&image, &drive(SECTOR_LEN - 1, 2))).is_err());
    assert!(load(&saved(&image, &drive(SECTOR_LEN * 255, 510))).is_err());
    assert!(load(&saved(&image, &drive(SECTOR_LEN, 1))).is_err());
    assert!(load(&saved(&image, &drive(SECTOR_LEN, 3))).is_err());
    assert!(load(&saved(&image[1..], &drive(SECTOR_LEN, 2))).is_err());
}

#[test]
fn an_empty_drive_away_from_the_start_is_refused() {
    let image = [0; INTERFACE1_ROM_BYTES];
    assert!(load(&saved(&image, &[0, 0, 0, 0, 8, 8, 0xFF, 0])).is_ok());
    assert!(load(&saved(&image, &[0, 1, 0, 0, 8, 8, 0xFF, 0])).is_err());
}

/// The loops that differ in the ROM's second edition. SW-MOTOR (`$1565`),
/// SEL-DRIVE (`$1532`), OUT-M-HD (`$15AD`), OUT-M-BUF (`$15B3`) and SEND-BLK
/// (`$135A`) use the port as the first edition does, so [`Rom`] serves both.
mod edition_2 {
    use super::*;

    const TEST_BYTE: u8 = 0xFC;

    #[derive(Debug, PartialEq, Eq)]
    struct TimedOut;

    /// `$15F6`-`$1628`, or with no limit on GAP reads `$165C`-`$1684`.
    fn find_block(rom: &mut Rom, mut hl: Option<u16>) -> Result<(), TimedOut> {
        let mut count = || {
            if let Some(hl) = &mut hl {
                *hl = hl.wrapping_sub(1);
                if *hl == 0 {
                    return Err(TimedOut);
                }
            }
            Ok(())
        };
        loop {
            // $15F6, CHK-AGAIN
            let mut run = 0;
            while run < 8 {
                count()?;
                run = if rom.gap() { run + 1 } else { 0 };
            }
            // $1608, CHK-AG-2
            run = 0;
            while run < 6 {
                count()?;
                run = if rom.gap() { 0 } else { run + 1 };
            }
            rom.control(0xEE);
            // $161E, DR-READY
            if (0..0x3C).any(|_| rom.status() & 0x02 == 0) {
                return Ok(());
            }
        }
    }

    fn read(rom: &mut Rom, length: usize) -> Vec<u8> {
        (0..length).map(|_| rom.interface.read(0x00E7)).collect()
    }

    /// `$15E2`, GET-M-HD.
    fn get_m_hd(rom: &mut Rom) -> Result<Vec<u8>, TimedOut> {
        find_block(rom, Some(0))?;
        let block = read(rom, 0x0F);
        rom.control(0xEE);
        Ok(block)
    }

    /// `$15EB`, GET-M-BUF.
    fn get_m_buf(rom: &mut Rom) -> Result<Vec<u8>, TimedOut> {
        find_block(rom, Some(0x01F4))?;
        let block = read(rom, 0x210);
        rom.control(0xEE);
        Ok(block)
    }

    /// `$13A9`, GET-M-HD2.
    fn get_m_hd2(rom: &mut Rom) -> u8 {
        for _ in 0..2 * 508 {
            let block = get_m_hd(rom).expect("a block within 65535 reads");
            if checksum(&block[..14]) == block[14] && block[0] & 1 != 0 {
                return block[1];
            }
        }
        panic!("no header on the tape");
    }

    /// `$16AF`, WR-BLK. It does not read the status port.
    fn wr_blk(rom: &mut Rom, descriptor: &[u8]) {
        rom.control(0xE2);
        assert_eq!(PREAMBLE.len() + descriptor.len(), 0x1B);
        for &byte in PREAMBLE.iter().chain(descriptor) {
            rom.interface.write(0x00E7, byte);
        }
        for _ in 0..256 + 256 + 0x66 {
            rom.interface.write(0x00E7, TEST_BYTE);
        }
        rom.control(0xE6);
    }

    /// `$165A`, READ-BLK, and the checksum at `$1C16`.
    fn read_blk(rom: &mut Rom) -> bool {
        find_block(rom, None).expect("no limit");
        let descriptor = read(rom, 0x0F);
        for _ in 0..256 + 256 + 0x64 {
            if rom.interface.read(0x00E7) != TEST_BYTE {
                return false;
            }
        }
        checksum(&descriptor[..14]) == descriptor[14]
    }

    /// `$1B5D`-`$1BE7`, the writing half of FORMAT.
    fn format_write(rom: &mut Rom, drive: u8) {
        rom.sw_motor(drive);
        assert_eq!(rom.status() & 0x01, 1, "write protected");
        rom.control(0xE6);
        for number in (1..=254).rev() {
            rom.out_m_hd(&header(number, b"new tape  "));
            wr_blk(rom, &data_block(0x02, 0, 0, b"\0         ", 0)[..15]);
        }
        rom.control(0xEE);
    }

    /// The byte pair at `$5CC9`: the number of headers to read, and the
    /// count so far. The first is the highest sector number seen plus 3.
    struct Pass {
        limit: u8,
        count: u8,
    }

    impl Pass {
        const START: Self = Self {
            limit: 0x32,
            count: 0,
        };

        fn saw(&mut self, number: u8) {
            self.limit = self.limit.max(number.wrapping_add(3));
        }

        /// `$1C1E`: true to go round again.
        fn again(&mut self) -> bool {
            self.count += 1;
            self.count < self.limit
        }
    }

    /// `$1B5D`, FORMAT. Returns the sectors left free.
    fn format(rom: &mut Rom, drive: u8) -> Vec<u8> {
        format_write(rom, drive);
        rom.sel_drive(drive).expect("$1BEC");

        // $1BF6-$1C26, checking
        let mut in_use = [true; 257];
        let mut pass = Pass::START;
        loop {
            let number = get_m_hd2(rom);
            pass.saw(number);
            if in_use[usize::from(number)] && read_blk(rom) {
                in_use[usize::from(number)] = false;
            }
            if !pass.again() {
                break;
            }
        }
        // $1C28-$1C3B: a sector is lost if the one numbered above it is bad.
        let free: Vec<u8> = (0..=255)
            .filter(|&n| !in_use[usize::from(n)] && !in_use[usize::from(n) + 1])
            .collect();

        // $1C40, MARK-FREE
        let mut to_mark = free.clone();
        while !to_mark.is_empty() {
            let number = get_m_hd2(rom);
            if let Some(found) = to_mark.iter().position(|&n| n == number) {
                to_mark.swap_remove(found);
                rom.send_after_header(&data_block(0, 0, 0, b"\0         ", TEST_BYTE));
            }
        }
        rom.sel_drive(0).expect("motors off");
        free
    }

    #[test]
    fn wr_blk_at_16af_follows_a_header_with_no_status_read() {
        let mut rom = Rom::new();
        assert!(rom.interface.insert_blank(0, 10));
        format_write(&mut rom, 1);
        let tape = rom.interface.cartridge(0).expect("still in the drive");
        let test_block = data_block(0x02, 0, 0, b"\0         ", TEST_BYTE);
        // 254 sectors on a tape of ten: the last ten stay, from the fifth.
        for (written, number) in (1..=254).rev().enumerate().skip(244) {
            let sector = tape.sector(written % 10).expect("ten sectors");
            assert_eq!(sector[..HEADER_LEN], header(number, b"new tape  "));
            assert_eq!(sector[HEADER_LEN..][..15], test_block[..15]);
            assert!(sector[HEADER_LEN + 15..].iter().all(|&b| b == TEST_BYTE));
        }
    }

    #[test]
    fn read_blk_at_165a_accepts_test_data_and_nothing_else() {
        let mut rom = Rom::new();
        assert!(rom.interface.insert_blank(0, 10));
        format_write(&mut rom, 1);
        rom.sel_drive(1).expect("a formatted tape");
        for _ in 0..20 {
            get_m_hd2(&mut rom);
            assert!(read_blk(&mut rom));
        }
        let mut rom = Rom::with_tape(&formatted_tape(10));
        rom.sel_drive(1).expect("a formatted tape");
        get_m_hd2(&mut rom);
        assert!(!read_blk(&mut rom));
    }

    #[test]
    fn format_at_1b5d_frees_all_but_the_highest_sector() {
        for sectors in [10, 180, 253] {
            let mut rom = Rom::new();
            assert!(rom.interface.insert_blank(1, sectors));
            let free = format(&mut rom, 2);
            assert_eq!(free.len(), sectors - 1);
            assert_eq!(free, (1..sectors as u8).collect::<Vec<_>>());

            // CAT ($1C68): each of those sectors is marked free.
            rom.sel_drive(2).expect("a formatted tape");
            for _ in 0..sectors {
                let number = get_m_hd2(&mut rom);
                let descriptor = get_m_hd(&mut rom).expect("$1E5E");
                let is_free = (descriptor[0] | descriptor[3]) & 0x02 == 0;
                assert_eq!(is_free, free.contains(&number));
            }
        }
    }

    #[test]
    fn save_and_load_go_round_in_step() {
        // SEND-BLK ($135A), then GET-M-HD2 and GET-M-BUF ($1280).
        let mut rom = Rom::new();
        assert!(rom.interface.insert_blank(0, 20));
        format(&mut rom, 1);
        rom.sel_drive(1).expect("a formatted tape");
        for record in 0..15 {
            while get_m_hd2(&mut rom) != 19 - record {}
            rom.send_after_header(&data_block(0x04, record, 512, b"file      ", record));
        }
        rom.sel_drive(1).expect("a formatted tape");
        for _ in 0..40 {
            let number = get_m_hd2(&mut rom);
            let block = get_m_buf(&mut rom).expect("a block within 499 reads");
            // Sector 20 was never freed, so it still holds the test data. Its
            // last byte is not a checksum.
            let good = checksum(&block[15..527]) == block[527];
            assert_eq!(good, number != 20);
            if (5..=19).contains(&number) {
                let record = 19 - number;
                let expected = data_block(0x04, record, 512, b"file      ", record);
                assert_eq!(block, expected);
            }
        }
    }

    #[test]
    fn a_read_times_out_at_15f8_when_the_tape_has_gone() {
        let mut rom = Rom::with_tape(&formatted_tape(10));
        rom.sel_drive(1).expect("a formatted tape");
        assert!(rom.interface.eject(0).is_some());
        assert_eq!(get_m_hd(&mut rom), Err(TimedOut));
        assert_eq!(get_m_buf(&mut rom), Err(TimedOut));
    }

    #[test]
    fn a_save_between_a_header_and_wr_blk_carries_on() {
        let mut rom = Rom::new();
        assert!(rom.interface.insert_blank(0, 10));
        rom.sw_motor(1);
        rom.out_m_hd(&header(9, b"new tape  "));
        rom.interface = load(&save(&rom.interface)).expect("a good file");
        wr_blk(&mut rom, &data_block(0x02, 0, 0, b"\0         ", 0)[..15]);
        rom.interface = load(&save(&rom.interface)).expect("a good file");
        rom.sel_drive(1).expect("one formatted sector");
        assert_eq!(get_m_hd2(&mut rom), 9);
        assert!(read_blk(&mut rom));
    }
}
