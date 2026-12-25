use super::*;

/// Writes a bitstream the way LLVM does, so the reader is tested against streams whose every bit is
/// known.
struct BitWriter {
    bytes: Vec<u8>,
    bit: usize,
}

impl BitWriter {
    fn new() -> Self {
        Self {
            bytes: BITCODE_MAGIC.to_vec(),
            bit: 0,
        }
    }

    fn emit(&mut self, value: u64, width: u32) {
        for index in 0..width {
            if self.bit.is_multiple_of(8) {
                self.bytes.push(0);
            }
            let last = self.bytes.len() - 1;
            self.bytes[last] |= (((value >> index) & 1) as u8) << (self.bit % 8);
            self.bit += 1;
        }
    }

    fn emit_vbr(&mut self, mut value: u64, width: u32) {
        let continuation = 1u64 << (width - 1);
        while value >= continuation {
            self.emit((value & (continuation - 1)) | continuation, width);
            value >>= width - 1;
        }
        self.emit(value, width);
    }

    fn align32(&mut self) {
        while !self.bit.is_multiple_of(32) {
            self.emit(0, 1);
        }
    }

    /// Enter a block with abbreviation ids `width` bits wide; the returned index finishes it.
    fn enter(&mut self, outer_width: u32, id: u64, width: u64) -> usize {
        self.emit(ENTER_SUBBLOCK, outer_width);
        self.emit_vbr(id, 8);
        self.emit_vbr(width, 4);
        self.align32();
        let length_at = self.bytes.len();
        self.emit(0, 32);
        length_at
    }

    fn end(&mut self, width: u32, length_at: usize) {
        self.emit(END_BLOCK, width);
        self.align32();
        let words = (self.bytes.len() - length_at - 4) / 4;
        self.bytes[length_at..length_at + 4].copy_from_slice(&(words as u32).to_le_bytes());
    }

    fn unabbreviated(&mut self, width: u32, code: u64, operands: &[u64]) {
        self.emit(UNABBREV_RECORD, width);
        self.emit_vbr(code, 6);
        self.emit_vbr(operands.len() as u64, 6);
        for operand in operands {
            self.emit_vbr(*operand, 6);
        }
    }
}

fn block_of(items: Vec<Item>, id: u32) -> Block {
    Block { id, items }
}

fn record(code: u32, operands: &[u64]) -> Item {
    Item::Record(Record {
        code,
        operands: operands.to_vec(),
        blob: None,
    })
}

#[test]
fn bytes_without_the_bitcode_magic_are_refused() {
    assert_eq!(parse(b"\x7fELF...."), Err(BitcodeError::NotBitcode));
    assert_eq!(parse(&[]), Err(BitcodeError::NotBitcode));
}

#[test]
fn a_magic_alone_has_no_blocks() {
    assert_eq!(parse(&BITCODE_MAGIC), Ok(Vec::new()));
}

#[test]
fn unabbreviated_records_keep_their_code_and_operands_in_order() {
    let mut writer = BitWriter::new();
    let outer = writer.enter(2, 8, 3);
    writer.unabbreviated(3, 1, &[]);
    writer.unabbreviated(3, 7, &[0, 31, 32, 1 << 40, u64::MAX]);
    writer.end(3, outer);
    assert_eq!(
        parse(&writer.bytes),
        Ok(vec![block_of(
            vec![record(1, &[]), record(7, &[0, 31, 32, 1 << 40, u64::MAX])],
            8
        )])
    );
}

#[test]
fn a_block_nests_in_a_block_and_the_outer_one_goes_on() {
    let mut writer = BitWriter::new();
    let outer = writer.enter(2, 8, 3);
    writer.unabbreviated(3, 1, &[5]);
    let inner = writer.enter(3, 17, 4);
    writer.unabbreviated(4, 2, &[6]);
    writer.end(4, inner);
    writer.unabbreviated(3, 3, &[7]);
    writer.end(3, outer);
    let blocks = parse(&writer.bytes).expect("a valid stream");
    let [module] = blocks.as_slice() else {
        panic!("one top-level block, got {blocks:?}");
    };
    assert_eq!(module.records().map(|r| r.code).collect::<Vec<_>>(), [1, 3]);
    assert_eq!(
        module.blocks().cloned().collect::<Vec<_>>(),
        [block_of(vec![record(2, &[6])], 17)]
    );
}

#[test]
fn an_abbreviation_defines_literals_fixed_vbr_char6_arrays_and_blobs() {
    let mut writer = BitWriter::new();
    let block = writer.enter(2, 9, 4);
    // Abbreviation 4: [literal 6, fixed(3), vbr(6), array of char6].
    writer.emit(DEFINE_ABBREV, 4);
    writer.emit_vbr(5, 5);
    writer.emit(1, 1);
    writer.emit_vbr(6, 8);
    writer.emit(0, 1);
    writer.emit(1, 3);
    writer.emit_vbr(3, 5);
    writer.emit(0, 1);
    writer.emit(2, 3);
    writer.emit_vbr(6, 5);
    writer.emit(0, 1);
    writer.emit(3, 3);
    writer.emit(0, 1);
    writer.emit(4, 3);
    writer.emit(4, 4);
    writer.emit(5, 3);
    writer.emit_vbr(200, 6);
    writer.emit_vbr(5, 6);
    writer.emit(0, 6); // 'a'
    writer.emit(27, 6); // 'B'
    writer.emit(53, 6); // '1'
    writer.emit(62, 6); // '.'
    writer.emit(63, 6); // '_'
                        // Abbreviation 5: [literal 11, blob].
    writer.emit(DEFINE_ABBREV, 4);
    writer.emit_vbr(2, 5);
    writer.emit(1, 1);
    writer.emit_vbr(11, 8);
    writer.emit(0, 1);
    writer.emit(5, 3);
    writer.emit(5, 4);
    writer.emit_vbr(3, 6);
    writer.align32();
    for byte in *b"xyz" {
        writer.emit(u64::from(byte), 8);
    }
    writer.align32();
    writer.end(4, block);
    let blocks = parse(&writer.bytes).expect("a valid stream");
    let [block] = blocks.as_slice() else {
        panic!("one block, got {blocks:?}");
    };
    let records = block.records().cloned().collect::<Vec<_>>();
    assert_eq!(
        records,
        [
            Record {
                code: 6,
                operands: vec![
                    5,
                    200,
                    u64::from(b'a'),
                    u64::from(b'B'),
                    u64::from(b'1'),
                    u64::from(b'.'),
                    u64::from(b'_')
                ],
                blob: None,
            },
            Record {
                code: 11,
                operands: vec![],
                blob: Some(b"xyz".to_vec()),
            },
        ]
    );
}

#[test]
fn an_abbreviation_from_blockinfo_applies_to_the_block_it_names() {
    let mut writer = BitWriter::new();
    let info = writer.enter(2, 0, 2);
    writer.unabbreviated(2, 1, &[12]);
    // [literal 4, fixed(5)] for block 12.
    writer.emit(DEFINE_ABBREV, 2);
    writer.emit_vbr(2, 5);
    writer.emit(1, 1);
    writer.emit_vbr(4, 8);
    writer.emit(0, 1);
    writer.emit(1, 3);
    writer.emit_vbr(5, 5);
    writer.end(2, info);
    let user = writer.enter(2, 12, 3);
    writer.emit(4, 3);
    writer.emit(21, 5);
    writer.end(3, user);
    let blocks = parse(&writer.bytes).expect("a valid stream");
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks[1], block_of(vec![record(4, &[21])], 12));
}

#[test]
fn a_wrapper_header_names_where_the_bitcode_is() {
    let mut writer = BitWriter::new();
    let block = writer.enter(2, 8, 3);
    writer.unabbreviated(3, 1, &[9]);
    writer.end(3, block);
    let bitcode = writer.bytes;
    let mut wrapped = Vec::new();
    for word in [WRAPPER_MAGIC, 0, 20, bitcode.len() as u32, 7] {
        wrapped.extend_from_slice(&word.to_le_bytes());
    }
    wrapped.extend_from_slice(&bitcode);
    assert_eq!(parse(&wrapped), parse(&bitcode));
    wrapped[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(parse(&wrapped), Err(BitcodeError::NotBitcode));
}

#[test]
fn a_stream_cut_short_is_truncated_not_misread() {
    let mut writer = BitWriter::new();
    let block = writer.enter(2, 8, 3);
    writer.unabbreviated(3, 1, &[9, 10, 11]);
    writer.end(3, block);
    for cut in 5..writer.bytes.len() {
        assert!(
            parse(&writer.bytes[..cut]).is_err(),
            "a stream cut at {cut} bytes must not parse"
        );
    }
}

#[test]
fn an_abbreviation_id_nothing_defined_is_malformed() {
    let mut writer = BitWriter::new();
    let block = writer.enter(2, 8, 3);
    writer.emit(6, 3);
    writer.end(3, block);
    assert_eq!(
        parse(&writer.bytes),
        Err(BitcodeError::Malformed("an undefined abbreviation"))
    );
}

#[test]
fn a_block_that_ends_off_its_length_is_malformed() {
    let mut writer = BitWriter::new();
    let block = writer.enter(2, 8, 3);
    writer.unabbreviated(3, 1, &[9]);
    writer.end(3, block);
    writer.bytes[block] += 1;
    writer.bytes.extend_from_slice(&[0; 4]);
    assert!(parse(&writer.bytes).is_err());
}

#[test]
fn a_count_larger_than_the_input_cannot_allocate_it() {
    let mut writer = BitWriter::new();
    let block = writer.enter(2, 8, 3);
    writer.emit(UNABBREV_RECORD, 3);
    writer.emit_vbr(1, 6);
    writer.emit_vbr(u64::from(u32::MAX), 6);
    writer.end(3, block);
    assert_eq!(parse(&writer.bytes), Err(BitcodeError::Truncated));
}

#[test]
fn a_vbr_value_wider_than_64_bits_is_malformed() {
    let mut writer = BitWriter::new();
    let block = writer.enter(2, 8, 3);
    writer.emit(UNABBREV_RECORD, 3);
    writer.emit_vbr(1, 6);
    writer.emit_vbr(1, 6);
    for _ in 0..13 {
        writer.emit(0b11_1111, 6);
    }
    writer.emit(1, 6);
    writer.end(3, block);
    assert_eq!(
        parse(&writer.bytes),
        Err(BitcodeError::Malformed("a VBR value wider than 64 bits"))
    );
}

#[test]
fn blocks_nested_without_end_are_refused_at_the_nesting_limit() {
    let mut writer = BitWriter::new();
    let mut open = Vec::new();
    for _ in 0..=MAX_NESTING {
        open.push(writer.enter(if open.is_empty() { 2 } else { 3 }, 8, 3));
    }
    assert_eq!(
        parse(&writer.bytes),
        Err(BitcodeError::Malformed("blocks nest too deeply"))
    );
}
