//! The LLVM bitstream container: abbreviation-coded blocks of records, as `llvm-bcanalyzer` reads
//! it. The format is documented in LLVM's "Bitstream Format" reference.

use std::collections::HashMap;
use std::fmt;

const BITCODE_MAGIC: [u8; 4] = [b'B', b'C', 0xC0, 0xDE];
const WRAPPER_MAGIC: u32 = 0x0B17_C0DE;

const END_BLOCK: u64 = 0;
const ENTER_SUBBLOCK: u64 = 1;
const DEFINE_ABBREV: u64 = 2;
const UNABBREV_RECORD: u64 = 3;
const FIRST_APPLICATION_ABBREV: u64 = 4;

const BLOCKINFO_BLOCK_ID: u32 = 0;
const BLOCKINFO_SETBID: u32 = 1;

/// How deeply blocks may nest. Real modules nest a handful of levels.
const MAX_NESTING: usize = 32;

/// A malformed or unsupported bitstream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BitcodeError {
    /// The bytes do not start with the bitcode magic, or a wrapper header names a range outside them.
    NotBitcode,
    /// The stream ended inside a structure.
    Truncated,
    /// A block's length, an abbreviation, an operand or a nesting level that no valid stream has.
    Malformed(&'static str),
}

impl fmt::Display for BitcodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotBitcode => f.write_str("the bytes are not LLVM bitcode"),
            Self::Truncated => f.write_str("the LLVM bitcode ends inside a block"),
            Self::Malformed(what) => write!(f, "malformed LLVM bitcode: {what}"),
        }
    }
}

impl std::error::Error for BitcodeError {}

/// One record: its code, its operands in the stream's order, and the blob an abbreviation
/// attached, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub code: u32,
    pub operands: Vec<u64>,
    pub blob: Option<Vec<u8>>,
}

/// What a block holds, in stream order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Record(Record),
    Block(Block),
}

/// A block and everything inside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub id: u32,
    pub items: Vec<Item>,
}

impl Block {
    /// The records directly inside this block, without those of nested blocks.
    pub fn records(&self) -> impl Iterator<Item = &Record> {
        self.items.iter().filter_map(|item| match item {
            Item::Record(record) => Some(record),
            Item::Block(_) => None,
        })
    }

    /// The blocks directly inside this block.
    pub fn blocks(&self) -> impl Iterator<Item = &Block> {
        self.items.iter().filter_map(|item| match item {
            Item::Block(block) => Some(block),
            Item::Record(_) => None,
        })
    }
}

/// Read the top-level blocks of a bitcode file or of a bitcode wrapper.
pub fn parse(bytes: &[u8]) -> Result<Vec<Block>, BitcodeError> {
    let body = strip_wrapper(bytes)?;
    let Some(stream) = body.strip_prefix(&BITCODE_MAGIC) else {
        return Err(BitcodeError::NotBitcode);
    };
    let mut parser = Parser {
        reader: BitReader::new(stream),
        block_info: HashMap::new(),
    };
    let mut blocks = Vec::new();
    while !parser.reader.at_end() {
        let id = parser.reader.read(2)?;
        if id != ENTER_SUBBLOCK {
            return Err(BitcodeError::Malformed("a top-level item is not a block"));
        }
        blocks.push(parser.block(0)?);
    }
    Ok(blocks)
}

/// The bitcode inside a Darwin-style wrapper header (`0x0B17C0DE`, version, offset, size, cpu
/// type), or the bytes themselves.
fn strip_wrapper(bytes: &[u8]) -> Result<&[u8], BitcodeError> {
    let word = |at: usize| {
        bytes
            .get(at..at + 4)
            .map(|word| u32::from_le_bytes([word[0], word[1], word[2], word[3]]))
    };
    if word(0) != Some(WRAPPER_MAGIC) {
        return Ok(bytes);
    }
    let (Some(offset), Some(size)) = (word(8), word(12)) else {
        return Err(BitcodeError::NotBitcode);
    };
    let start = offset as usize;
    let end = start
        .checked_add(size as usize)
        .ok_or(BitcodeError::NotBitcode)?;
    bytes.get(start..end).ok_or(BitcodeError::NotBitcode)
}

/// One operand of an abbreviation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AbbrevOp {
    Literal(u64),
    Fixed(u32),
    Vbr(u32),
    Array,
    Char6,
    Blob,
}

type Abbrev = Vec<AbbrevOp>;

struct Parser<'a> {
    reader: BitReader<'a>,
    /// The abbreviations a BLOCKINFO block declared for each block id.
    block_info: HashMap<u32, Vec<Abbrev>>,
}

impl Parser<'_> {
    /// A block whose ENTER_SUBBLOCK abbreviation id was just read.
    fn block(&mut self, depth: usize) -> Result<Block, BitcodeError> {
        if depth >= MAX_NESTING {
            return Err(BitcodeError::Malformed("blocks nest too deeply"));
        }
        let id = self.reader.read_vbr(8)?;
        let width = self.reader.read_vbr(4)?;
        if width == 0 || width > 32 {
            return Err(BitcodeError::Malformed("an abbreviation id width"));
        }
        self.reader.align32()?;
        let words = self.reader.read(32)? as usize;
        let id = u32::try_from(id).map_err(|_| BitcodeError::Malformed("a block id"))?;
        let end = self
            .reader
            .position()
            .checked_add(words.saturating_mul(32))
            .ok_or(BitcodeError::Malformed("a block length"))?;
        if end > self.reader.length() {
            return Err(BitcodeError::Truncated);
        }
        let mut abbrevs = self.block_info.get(&id).cloned().unwrap_or_default();
        let mut items = Vec::new();
        let mut info_target = None;
        loop {
            match self.reader.read(width as u32)? {
                END_BLOCK => {
                    self.reader.align32()?;
                    if self.reader.position() != end {
                        return Err(BitcodeError::Malformed("a block ends off its length"));
                    }
                    return Ok(Block { id, items });
                }
                ENTER_SUBBLOCK => items.push(Item::Block(self.block(depth + 1)?)),
                DEFINE_ABBREV => {
                    let abbrev = self.define_abbrev()?;
                    if id == BLOCKINFO_BLOCK_ID {
                        let target = info_target
                            .ok_or(BitcodeError::Malformed("an abbreviation before SETBID"))?;
                        self.block_info.entry(target).or_default().push(abbrev);
                    } else {
                        abbrevs.push(abbrev);
                    }
                }
                UNABBREV_RECORD => {
                    let record = self.unabbreviated_record()?;
                    if id == BLOCKINFO_BLOCK_ID && record.code == BLOCKINFO_SETBID {
                        let target = record
                            .operands
                            .first()
                            .and_then(|target| u32::try_from(*target).ok())
                            .ok_or(BitcodeError::Malformed("a SETBID without a block id"))?;
                        info_target = Some(target);
                    }
                    items.push(Item::Record(record));
                }
                abbrev_id => {
                    let index = abbrev_id
                        .checked_sub(FIRST_APPLICATION_ABBREV)
                        .and_then(|index| usize::try_from(index).ok())
                        .ok_or(BitcodeError::Malformed("an abbreviation id"))?;
                    let abbrev = abbrevs
                        .get(index)
                        .ok_or(BitcodeError::Malformed("an undefined abbreviation"))?
                        .clone();
                    items.push(Item::Record(self.abbreviated_record(&abbrev)?));
                }
            }
        }
    }

    fn define_abbrev(&mut self) -> Result<Abbrev, BitcodeError> {
        let count = self.reader.read_vbr(5)?;
        let mut ops = Abbrev::new();
        for _ in 0..count {
            if self.reader.read(1)? == 1 {
                ops.push(AbbrevOp::Literal(self.reader.read_vbr(8)?));
                continue;
            }
            let op = match self.reader.read(3)? {
                1 => AbbrevOp::Fixed(self.operand_width()?),
                2 => AbbrevOp::Vbr(self.operand_width()?),
                3 => AbbrevOp::Array,
                4 => AbbrevOp::Char6,
                5 => AbbrevOp::Blob,
                _ => return Err(BitcodeError::Malformed("an abbreviation encoding")),
            };
            ops.push(op);
        }
        validate_abbrev(&ops)?;
        Ok(ops)
    }

    fn operand_width(&mut self) -> Result<u32, BitcodeError> {
        let width = self.reader.read_vbr(5)?;
        if width > 64 {
            return Err(BitcodeError::Malformed("an operand width"));
        }
        Ok(width as u32)
    }

    fn unabbreviated_record(&mut self) -> Result<Record, BitcodeError> {
        let code = self.reader.read_vbr(6)?;
        let code = self.record_code(code)?;
        let count = self.reader.read_vbr(6)?;
        self.reader.require_bits(count)?;
        let mut operands = Vec::with_capacity(count as usize);
        for _ in 0..count {
            operands.push(self.reader.read_vbr(6)?);
        }
        Ok(Record {
            code,
            operands,
            blob: None,
        })
    }

    fn record_code(&self, code: u64) -> Result<u32, BitcodeError> {
        u32::try_from(code).map_err(|_| BitcodeError::Malformed("a record code"))
    }

    fn abbreviated_record(&mut self, abbrev: &Abbrev) -> Result<Record, BitcodeError> {
        let mut values = Vec::new();
        let mut blob = None;
        let mut ops = abbrev.iter();
        while let Some(op) = ops.next() {
            match op {
                AbbrevOp::Array => {
                    let element = ops
                        .next()
                        .ok_or(BitcodeError::Malformed("an array without an element type"))?;
                    let count = self.reader.read_vbr(6)?;
                    self.reader.require_bits(count)?;
                    for _ in 0..count {
                        values.push(self.scalar(element)?);
                    }
                }
                AbbrevOp::Blob => {
                    let length = self.reader.read_vbr(6)?;
                    self.reader.align32()?;
                    blob = Some(self.reader.read_bytes(length)?);
                    self.reader.align32()?;
                }
                scalar => values.push(self.scalar(scalar)?),
            }
        }
        let mut values = values.into_iter();
        let code = values
            .next()
            .ok_or(BitcodeError::Malformed("a record without a code"))?;
        Ok(Record {
            code: self.record_code(code)?,
            operands: values.collect(),
            blob,
        })
    }

    fn scalar(&mut self, op: &AbbrevOp) -> Result<u64, BitcodeError> {
        match *op {
            AbbrevOp::Literal(value) => Ok(value),
            AbbrevOp::Fixed(width) => self.reader.read(width),
            AbbrevOp::Vbr(width) => self.reader.read_vbr(width),
            AbbrevOp::Char6 => Ok(u64::from(decode_char6(self.reader.read(6)? as u8))),
            AbbrevOp::Array | AbbrevOp::Blob => Err(BitcodeError::Malformed(
                "an aggregate where a scalar belongs",
            )),
        }
    }
}

/// An array is followed by exactly its element type, a blob is last, and neither is an element.
fn validate_abbrev(ops: &[AbbrevOp]) -> Result<(), BitcodeError> {
    for (index, op) in ops.iter().enumerate() {
        match op {
            AbbrevOp::Array => {
                let element = ops.get(index + 1);
                let last = index + 2 == ops.len();
                if !last || matches!(element, None | Some(AbbrevOp::Array) | Some(AbbrevOp::Blob)) {
                    return Err(BitcodeError::Malformed("an array abbreviation"));
                }
            }
            AbbrevOp::Blob if index + 1 != ops.len() => {
                return Err(BitcodeError::Malformed("a blob that is not last"));
            }
            _ => {}
        }
    }
    if ops.is_empty() {
        return Err(BitcodeError::Malformed("an empty abbreviation"));
    }
    Ok(())
}

fn decode_char6(value: u8) -> u8 {
    match value {
        0..=25 => b'a' + value,
        26..=51 => b'A' + (value - 26),
        52..=61 => b'0' + (value - 52),
        62 => b'.',
        _ => b'_',
    }
}

/// Reads bits least significant first from little-endian bytes.
struct BitReader<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> BitReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }

    /// The position, in bits.
    fn position(&self) -> usize {
        self.position
    }

    /// The length of the input, in bits.
    fn length(&self) -> usize {
        self.bytes.len() * 8
    }

    fn at_end(&self) -> bool {
        self.position >= self.length()
    }

    /// Fail unless at least `count` more bits remain, so a count read from the stream cannot ask
    /// for more elements than the input could hold.
    fn require_bits(&self, count: u64) -> Result<(), BitcodeError> {
        let remaining = (self.length() - self.position.min(self.length())) as u64;
        if count > remaining {
            return Err(BitcodeError::Truncated);
        }
        Ok(())
    }

    fn read(&mut self, width: u32) -> Result<u64, BitcodeError> {
        if width == 0 {
            return Ok(0);
        }
        if width > 64 || self.position + width as usize > self.length() {
            return Err(BitcodeError::Truncated);
        }
        let mut value = 0u64;
        let mut produced = 0u32;
        while produced < width {
            let byte = u64::from(self.bytes[self.position / 8]);
            let offset = (self.position % 8) as u32;
            let take = (8 - offset).min(width - produced);
            let bits = (byte >> offset) & ((1u64 << take) - 1);
            value |= bits << produced;
            produced += take;
            self.position += take as usize;
        }
        Ok(value)
    }

    /// A variable bit rate value: chunks of `width` bits, the top bit of each saying another follows.
    fn read_vbr(&mut self, width: u32) -> Result<u64, BitcodeError> {
        if !(2..=32).contains(&width) {
            return Err(BitcodeError::Malformed("a VBR width"));
        }
        let continuation = 1u64 << (width - 1);
        let mut value = 0u64;
        let mut shift = 0u32;
        loop {
            let chunk = self.read(width)?;
            let payload = chunk & (continuation - 1);
            if shift >= 64 || (payload << shift) >> shift != payload {
                return Err(BitcodeError::Malformed("a VBR value wider than 64 bits"));
            }
            value |= payload << shift;
            if chunk & continuation == 0 {
                return Ok(value);
            }
            shift += width - 1;
        }
    }

    fn align32(&mut self) -> Result<(), BitcodeError> {
        let aligned = self.position.div_ceil(32) * 32;
        if aligned > self.length() {
            return Err(BitcodeError::Truncated);
        }
        self.position = aligned;
        Ok(())
    }

    fn read_bytes(&mut self, count: u64) -> Result<Vec<u8>, BitcodeError> {
        let count = usize::try_from(count).map_err(|_| BitcodeError::Truncated)?;
        let start = self.position / 8;
        let end = start.checked_add(count).ok_or(BitcodeError::Truncated)?;
        let bytes = self.bytes.get(start..end).ok_or(BitcodeError::Truncated)?;
        self.position = end * 8;
        Ok(bytes.to_vec())
    }
}

#[cfg(test)]
mod tests;
