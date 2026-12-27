//! Protobuf wire reading and the per-file table layout of serialized KLIB IR.
//!
//! Every `default/ir/` table is a sequence of per-file blobs, and every blob is either an entry
//! table or the declaration index; entries are protobuf messages read field by field. This module
//! owns that container format so declaration and body decoding read only message semantics.

use std::sync::Arc;

use crate::fx_hash::HashMap;

use crate::klib::KlibArchive;

use super::KlibIrDecodeError;

const IR_PREFIX: &str = "default/ir/";
const INLINABLE_IR_PREFIX: &str = "default/ir_inlinable_functions/";

/// A protobuf `int32` read through a varint: negative values arrive sign-extended to 64 bits.
pub(super) fn int32(value: u64) -> i32 {
    value as i64 as i32
}

/// `BinaryLattice`: two ints interleaved bit by bit, the first in the even bits.
pub(super) fn lattice(code: u64) -> (u64, u64) {
    fn deinterleave(mut x: u64) -> u64 {
        x &= 0x5555_5555_5555_5555;
        x = (x ^ (x >> 1)) & 0x3333_3333_3333_3333;
        x = (x ^ (x >> 2)) & 0x0f0f_0f0f_0f0f_0f0f;
        x = (x ^ (x >> 4)) & 0x00ff_00ff_00ff_00ff;
        x = (x ^ (x >> 8)) & 0x0000_ffff_0000_ffff;
        (x ^ (x >> 16)) & 0x0000_0000_ffff_ffff
    }
    (deinterleave(code), deinterleave(code >> 1))
}

/// The pre-2.4 `IrOperationPre_2_4_0` alternative's number in today's `IrExpression` oneof.
pub(super) fn current_operation(legacy: u64) -> Option<u64> {
    const CURRENT: [u64; 39] = [
        10, 22, 8, 19, 21, 5, 23, 26, 25, 27, 39, 18, 20, 15, 17, 6, 28, 40, 12, 16, 7, 29, 30, 31,
        14, 32, 13, 24, 33, 34, 35, 9, 36, 37, 38, 11, 43, 41, 42,
    ];
    let index = usize::try_from(legacy.checked_sub(1)?).ok()?;
    CURRENT.get(index).copied()
}

pub(super) struct DeclarationTreeTables {
    pub(super) files: PerFileTable,
    pub(super) strings: PerFileTable,
    pub(super) signatures: PerFileTable,
    pub(super) declarations: PerFileTable,
    pub(super) bodies: PerFileTable,
    pub(super) types: PerFileTable,
    pub(super) file_entries: Option<PerFileTable>,
}

/// Read and count-check every parallel table used by one declaration-tree component.
pub(super) fn read_declaration_tree_tables(
    archive: &KlibArchive,
    inlinable: bool,
) -> Result<DeclarationTreeTables, KlibIrDecodeError> {
    let table = |name| {
        if inlinable {
            read_inlinable_per_file_table(archive, name)
        } else {
            read_per_file_table(archive, name)
        }
    };
    let file_entries = if inlinable
        || archive
            .entries()
            .iter()
            .any(|entry| entry.as_str() == "default/ir/fileEntries.knf")
    {
        Some(table("fileEntries.knf")?)
    } else {
        // Older ordinary-IR components omit both the IrFile reference and its table.
        None
    };
    let tables = DeclarationTreeTables {
        files: table("files.knf")?,
        strings: table("strings.knt")?,
        signatures: table("signatures.knt")?,
        declarations: table("irDeclarations.knd")?,
        bodies: table("bodies.knb")?,
        types: table("types.knt")?,
        file_entries,
    };
    let expected = tables.files.len();
    let counts = [
        tables.strings.len(),
        tables.signatures.len(),
        tables.declarations.len(),
        tables.bodies.len(),
        tables.types.len(),
    ];
    let file_entries_disagree = tables
        .file_entries
        .as_ref()
        .is_some_and(|entries| entries.len() != expected);
    if counts.iter().any(|count| *count != expected) || file_entries_disagree {
        return Err(KlibIrDecodeError::malformed(
            if inlinable {
                "default/ir_inlinable_functions"
            } else {
                "default/ir"
            },
            0,
            format!(
                "per-file table counts disagree: files={expected}, tables={counts:?}, file entries={:?}",
                tables.file_entries.as_ref().map(PerFileTable::len)
            ),
        ));
    }
    Ok(tables)
}

#[derive(Clone, Copy)]
pub(super) enum WireValue<'a> {
    Varint(u64),
    Fixed32(u32),
    Fixed64(u64),
    Bytes(&'a [u8]),
}

#[derive(Clone, Copy)]
pub(super) struct WireField<'a> {
    pub(super) number: u64,
    pub(super) offset: usize,
    pub(super) value_offset: usize,
    pub(super) value: WireValue<'a>,
}

impl<'a> WireField<'a> {
    pub(super) fn bytes(&self, context: &str, entry: &str) -> Result<&'a [u8], KlibIrDecodeError> {
        match self.value {
            WireValue::Bytes(value) => Ok(value),
            _ => Err(wire_error(entry, self.offset, context, 2)),
        }
    }

    pub(super) fn varint(&self, context: &str, entry: &str) -> Result<u64, KlibIrDecodeError> {
        match self.value {
            WireValue::Varint(value) => Ok(value),
            _ => Err(wire_error(entry, self.offset, context, 0)),
        }
    }

    pub(super) fn fixed32(&self, context: &str, entry: &str) -> Result<u32, KlibIrDecodeError> {
        match self.value {
            WireValue::Fixed32(value) => Ok(value),
            _ => Err(wire_error(entry, self.offset, context, 5)),
        }
    }

    pub(super) fn fixed64(&self, context: &str, entry: &str) -> Result<u64, KlibIrDecodeError> {
        match self.value {
            WireValue::Fixed64(value) => Ok(value),
            _ => Err(wire_error(entry, self.offset, context, 1)),
        }
    }
}

fn wire_error(entry: &str, offset: usize, context: &str, expected: u64) -> KlibIrDecodeError {
    KlibIrDecodeError::malformed(
        entry,
        offset,
        format!("{context} has the wrong wire type; expected {expected}"),
    )
}

/// The fields of one protobuf message. [`message`] checks the whole message once, and each walk
/// decodes the fields from its bytes again, so reading a message allocates nothing.
#[derive(Clone, Copy)]
pub(super) struct Fields<'a> {
    bytes: &'a [u8],
    base: usize,
}

impl<'a> IntoIterator for Fields<'a> {
    type Item = WireField<'a>;
    type IntoIter = FieldIter<'a>;

    fn into_iter(self) -> FieldIter<'a> {
        FieldIter {
            fields: self,
            cursor: 0,
        }
    }
}

pub(super) struct FieldIter<'a> {
    fields: Fields<'a>,
    cursor: usize,
}

impl<'a> Iterator for FieldIter<'a> {
    type Item = WireField<'a>;

    fn next(&mut self) -> Option<WireField<'a>> {
        let Fields { bytes, base } = self.fields;
        (self.cursor < bytes.len()).then(|| {
            // The entry only names an error, and `message` already rejected every malformed field.
            field(bytes, &mut self.cursor, "", base).expect("the message was checked when read")
        })
    }
}

pub(super) fn message<'a>(
    bytes: &'a [u8],
    entry: &str,
    base: usize,
) -> Result<Fields<'a>, KlibIrDecodeError> {
    let mut cursor = 0usize;
    while cursor < bytes.len() {
        field(bytes, &mut cursor, entry, base)?;
    }
    Ok(Fields { bytes, base })
}

/// The field that starts at `cursor`, which is left after it.
fn field<'a>(
    bytes: &'a [u8],
    cursor: &mut usize,
    entry: &str,
    base: usize,
) -> Result<WireField<'a>, KlibIrDecodeError> {
    let offset = *cursor;
    let tag = varint(bytes, cursor, entry, base, "field tag")?;
    let number = tag >> 3;
    let wire = tag & 7;
    if number == 0 {
        return Err(KlibIrDecodeError::malformed(
            entry,
            base + offset,
            "protobuf field number is zero",
        ));
    }
    let mut value_offset = *cursor;
    let value = match wire {
        0 => WireValue::Varint(varint(bytes, cursor, entry, base, "varint field")?),
        1 => {
            let value = take(bytes, cursor, 8, entry, base, "fixed64 field")?;
            WireValue::Fixed64(u64::from_le_bytes(
                value.try_into().expect("eight bytes were read"),
            ))
        }
        2 => {
            let length = varint(bytes, cursor, entry, base, "field length")?;
            let length = usize::try_from(length).map_err(|_| {
                KlibIrDecodeError::malformed(
                    entry,
                    base + value_offset,
                    "length-delimited field exceeds the host range",
                )
            })?;
            value_offset = *cursor;
            WireValue::Bytes(take(bytes, cursor, length, entry, base, "field payload")?)
        }
        5 => {
            let value = take(bytes, cursor, 4, entry, base, "fixed32 field")?;
            WireValue::Fixed32(u32::from_le_bytes(
                value.try_into().expect("four bytes were read"),
            ))
        }
        _ => {
            return Err(KlibIrDecodeError::malformed(
                entry,
                base + offset,
                format!("unsupported protobuf wire type {wire}"),
            ));
        }
    };
    Ok(WireField {
        number,
        offset: base + offset,
        value_offset: base + value_offset,
        value,
    })
}

fn unique_bytes_field<'a>(
    bytes: &'a [u8],
    entry: &str,
    base: usize,
    number: u64,
    context: &str,
) -> Result<Option<&'a [u8]>, KlibIrDecodeError> {
    let fields = message(bytes, entry, base)?;
    Ok(unique_bytes(fields, number, context, entry)?.map(|field| field.value))
}

pub(super) fn required_bytes_field<'a>(
    bytes: &'a [u8],
    entry: &str,
    base: usize,
    number: u64,
    context: &str,
) -> Result<&'a [u8], KlibIrDecodeError> {
    unique_bytes_field(bytes, entry, base, number, context)?
        .ok_or_else(|| KlibIrDecodeError::malformed(entry, base, format!("missing {context}")))
}

pub(super) fn unique_bytes<'a>(
    fields: Fields<'a>,
    number: u64,
    context: &str,
    entry: &str,
) -> Result<Option<BytesField<'a>>, KlibIrDecodeError> {
    let mut found = None;
    for field in fields.into_iter().filter(|field| field.number == number) {
        let value = field.bytes(context, entry)?;
        if found
            .replace(BytesField {
                value,
                value_offset: field.value_offset,
            })
            .is_some()
        {
            return Err(KlibIrDecodeError::malformed(
                entry,
                field.offset,
                format!("duplicate {context}"),
            ));
        }
    }
    Ok(found)
}

#[derive(Clone, Copy)]
pub(super) struct BytesField<'a> {
    pub(super) value: &'a [u8],
    pub(super) value_offset: usize,
}

pub(super) fn unique_varint(
    fields: Fields<'_>,
    number: u64,
    context: &str,
    entry: &str,
) -> Result<Option<u64>, KlibIrDecodeError> {
    let mut found = None;
    for field in fields.into_iter().filter(|field| field.number == number) {
        let value = field.varint(context, entry)?;
        if found.replace(value).is_some() {
            return Err(KlibIrDecodeError::malformed(
                entry,
                field.offset,
                format!("duplicate {context}"),
            ));
        }
    }
    Ok(found)
}

pub(super) fn packed_field(
    bytes: &[u8],
    entry: &str,
    number: u64,
    context: &str,
) -> Result<Vec<u64>, KlibIrDecodeError> {
    packed_values(message(bytes, entry, 0)?, number, entry, context)
}

/// Every value of a repeated scalar field, whether the serializer packed it or not.
pub(super) fn packed_values(
    fields: Fields<'_>,
    number: u64,
    entry: &str,
    context: &str,
) -> Result<Vec<u64>, KlibIrDecodeError> {
    let repeated = || fields.into_iter().filter(|field| field.number == number);
    // One value per unpacked field, and per byte that ends a varint of a packed one.
    let count = repeated()
        .map(|field| match field.value {
            WireValue::Bytes(packed) => packed.iter().filter(|byte| **byte < 0x80).count(),
            _ => 1,
        })
        .sum();
    let mut values = Vec::with_capacity(count);
    for field in repeated() {
        match field.value {
            WireValue::Varint(value) => values.push(value),
            WireValue::Bytes(packed) => {
                let mut cursor = 0;
                while cursor < packed.len() {
                    values.push(varint(
                        packed,
                        &mut cursor,
                        entry,
                        field.value_offset,
                        context,
                    )?);
                }
            }
            _ => return Err(wire_error(entry, field.offset, context, 0)),
        }
    }
    Ok(values)
}

fn varint(
    bytes: &[u8],
    cursor: &mut usize,
    entry: &str,
    base: usize,
    context: &str,
) -> Result<u64, KlibIrDecodeError> {
    let start = *cursor;
    let mut value = 0u64;
    for shift in (0..=63).step_by(7) {
        let byte = *bytes.get(*cursor).ok_or_else(|| {
            KlibIrDecodeError::malformed(entry, base + start, format!("truncated {context}"))
        })?;
        *cursor += 1;
        if shift == 63 && byte > 1 {
            return Err(KlibIrDecodeError::malformed(
                entry,
                base + start,
                format!("overflowing {context}"),
            ));
        }
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err(KlibIrDecodeError::malformed(
        entry,
        base + start,
        format!("overflowing {context}"),
    ))
}

fn take<'a>(
    bytes: &'a [u8],
    cursor: &mut usize,
    length: usize,
    entry: &str,
    base: usize,
    context: &str,
) -> Result<&'a [u8], KlibIrDecodeError> {
    let start = *cursor;
    let end = start.checked_add(length).ok_or_else(|| {
        KlibIrDecodeError::malformed(entry, base + start, format!("oversized {context}"))
    })?;
    let value = bytes.get(start..end).ok_or_else(|| {
        KlibIrDecodeError::malformed(entry, base + start, format!("truncated {context}"))
    })?;
    *cursor = end;
    Ok(value)
}

/// One table of an IR component: the bytes the archive holds for it, and where each serialized
/// file's blob lies in them.
pub(super) struct PerFileTable {
    bytes: Arc<Vec<u8>>,
    files: Vec<(usize, usize)>,
}

impl PerFileTable {
    pub(super) fn len(&self) -> usize {
        self.files.len()
    }

    /// The blob of the file at `index`, for an owner that outlives this table.
    pub(super) fn blob(&self, index: usize) -> Blob {
        let (start, end) = self.files[index];
        Blob {
            bytes: Arc::clone(&self.bytes),
            start,
            end,
        }
    }
}

impl std::ops::Index<usize> for PerFileTable {
    type Output = [u8];

    fn index(&self, index: usize) -> &[u8] {
        let (start, end) = self.files[index];
        &self.bytes[start..end]
    }
}

/// One file's blob of a [`PerFileTable`], sharing the table's bytes.
pub(super) struct Blob {
    bytes: Arc<Vec<u8>>,
    start: usize,
    end: usize,
}

impl std::ops::Deref for Blob {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.bytes[self.start..self.end]
    }
}

pub(super) fn read_per_file_table(
    archive: &KlibArchive,
    name: &str,
) -> Result<PerFileTable, KlibIrDecodeError> {
    read_per_file_table_at(archive, IR_PREFIX, name)
}

pub(super) fn read_inlinable_per_file_table(
    archive: &KlibArchive,
    name: &str,
) -> Result<PerFileTable, KlibIrDecodeError> {
    read_per_file_table_at(archive, INLINABLE_IR_PREFIX, name)
}

fn read_per_file_table_at(
    archive: &KlibArchive,
    prefix: &str,
    name: &str,
) -> Result<PerFileTable, KlibIrDecodeError> {
    let entry = format!("{prefix}{name}");
    if !archive
        .entries()
        .iter()
        .any(|candidate| candidate == &entry)
    {
        return Err(KlibIrDecodeError::Missing { entry });
    }
    per_file(archive.read(&entry)?, name)
}

fn per_file(bytes: Arc<Vec<u8>>, entry: &str) -> Result<PerFileTable, KlibIrDecodeError> {
    let count = usize::try_from(u32_at(&bytes, 0, entry, "per-file count")?).expect("u32 fits");
    let header = 4usize
        .checked_add(count.checked_mul(4).ok_or_else(|| {
            KlibIrDecodeError::malformed(entry, 0, "per-file size table overflows")
        })?)
        .ok_or_else(|| KlibIrDecodeError::malformed(entry, 0, "per-file header overflows"))?;
    if header > bytes.len() {
        return Err(KlibIrDecodeError::malformed(
            entry,
            bytes.len(),
            "truncated per-file size table",
        ));
    }
    let mut offset = header;
    let mut files = Vec::with_capacity(count);
    for index in 0..count {
        let size =
            usize::try_from(u32_at(&bytes, 4 + index * 4, entry, "file size")?).expect("u32 fits");
        let end = offset.checked_add(size).ok_or_else(|| {
            KlibIrDecodeError::malformed(entry, offset, format!("file {index} size overflows"))
        })?;
        if end > bytes.len() {
            return Err(KlibIrDecodeError::malformed(
                entry,
                offset,
                format!("truncated file {index}"),
            ));
        }
        files.push((offset, end));
        offset = end;
    }
    require_end(&bytes, offset, entry)?;
    Ok(PerFileTable { bytes, files })
}

pub(super) fn entries<'a>(
    bytes: &'a [u8],
    entry: &str,
) -> Result<Vec<&'a [u8]>, KlibIrDecodeError> {
    Ok(entry_ranges(bytes, entry)?
        .into_iter()
        .map(|(start, end)| &bytes[start..end])
        .collect())
}

/// Where each entry of an entry table lies in `bytes`, so a caller that keeps the bytes can
/// address an entry later without holding a borrow of them.
pub(super) fn entry_ranges(
    bytes: &[u8],
    entry: &str,
) -> Result<Vec<(usize, usize)>, KlibIrDecodeError> {
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    let raw = u32_at(bytes, 0, entry, "entry count")? as i32;
    let count = usize::try_from(raw.unsigned_abs()).expect("u32 fits");
    let mut cursor = 4usize;
    let mut sizes = Vec::with_capacity(count.min(bytes.len()));
    if raw < 0 {
        if count > bytes.len().saturating_sub(cursor) {
            return Err(KlibIrDecodeError::malformed(
                entry,
                cursor,
                "entry count exceeds the possible varint size table",
            ));
        }
        for index in 0..count {
            let size = varint(bytes, &mut cursor, entry, 0, "entry size")?;
            sizes.push(usize::try_from(size).map_err(|_| {
                KlibIrDecodeError::malformed(
                    entry,
                    cursor,
                    format!("entry {index} size exceeds the host range"),
                )
            })?);
        }
    } else {
        let table_size = count.checked_mul(4).ok_or_else(|| {
            KlibIrDecodeError::malformed(entry, cursor, "entry size table overflows")
        })?;
        if cursor.saturating_add(table_size) > bytes.len() {
            return Err(KlibIrDecodeError::malformed(
                entry,
                cursor,
                "truncated entry size table",
            ));
        }
        for index in 0..count {
            sizes.push(
                usize::try_from(u32_at(bytes, cursor + index * 4, entry, "entry size")?)
                    .expect("u32 fits"),
            );
        }
        cursor += table_size;
    }
    let mut output = Vec::with_capacity(count);
    for (index, size) in sizes.into_iter().enumerate() {
        let end = cursor.checked_add(size).ok_or_else(|| {
            KlibIrDecodeError::malformed(entry, cursor, format!("entry {index} size overflows"))
        })?;
        if end > bytes.len() {
            return Err(KlibIrDecodeError::malformed(
                entry,
                cursor,
                format!("truncated entry {index}"),
            ));
        }
        output.push((cursor, end));
        cursor = end;
    }
    require_end(bytes, cursor, entry)?;
    Ok(output)
}

/// The entries of one per-file table, addressed by index. Either borrowed slices, or ranges into
/// bytes the owner keeps (the form a lazily decoded module holds between decodes).
#[derive(Clone)]
pub(super) enum EntryTable<'a> {
    Slices(Vec<&'a [u8]>),
    Ranges {
        bytes: &'a [u8],
        ranges: &'a [(usize, usize)],
    },
}

impl<'a> EntryTable<'a> {
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Slices(slices) => slices.len(),
            Self::Ranges { ranges, .. } => ranges.len(),
        }
    }

    pub(super) fn get(&self, index: usize) -> Option<&'a [u8]> {
        match self {
            Self::Slices(slices) => slices.get(index).copied(),
            Self::Ranges { bytes, ranges } => {
                let &(start, end) = ranges.get(index)?;
                Some(&bytes[start..end])
            }
        }
    }
}

impl<'a> From<Vec<&'a [u8]>> for EntryTable<'a> {
    fn from(slices: Vec<&'a [u8]>) -> Self {
        Self::Slices(slices)
    }
}

impl<'a> From<&[&'a [u8]]> for EntryTable<'a> {
    fn from(slices: &[&'a [u8]]) -> Self {
        Self::Slices(slices.to_vec())
    }
}

impl<'a, const N: usize> From<&[&'a [u8]; N]> for EntryTable<'a> {
    fn from(slices: &[&'a [u8]; N]) -> Self {
        Self::Slices(slices.to_vec())
    }
}

impl<'a> From<&Vec<&'a [u8]>> for EntryTable<'a> {
    fn from(slices: &Vec<&'a [u8]>) -> Self {
        Self::Slices(slices.clone())
    }
}

impl std::ops::Index<usize> for EntryTable<'_> {
    type Output = [u8];

    fn index(&self, index: usize) -> &[u8] {
        self.get(index).expect("entry index in range")
    }
}

pub(super) fn declaration_index(bytes: &[u8]) -> Result<HashMap<u64, &[u8]>, KlibIrDecodeError> {
    Ok(declaration_ranges(bytes)?
        .into_iter()
        .map(|(id, (start, end))| (id, &bytes[start..end]))
        .collect())
}

/// The byte range of each declaration of a declaration index, by declaration id.
pub(super) fn declaration_ranges(
    bytes: &[u8],
) -> Result<HashMap<u64, (usize, usize)>, KlibIrDecodeError> {
    if bytes.is_empty() {
        return Ok(HashMap::default());
    }
    let count = usize::try_from(u32_at(bytes, 0, "irDeclarations.knd", "declaration count")?)
        .expect("u32 fits");
    let header = 4usize
        .checked_add(count.checked_mul(12).ok_or_else(|| {
            KlibIrDecodeError::malformed("irDeclarations.knd", 0, "declaration index overflows")
        })?)
        .ok_or_else(|| {
            KlibIrDecodeError::malformed("irDeclarations.knd", 0, "declaration header overflows")
        })?;
    if header > bytes.len() {
        return Err(KlibIrDecodeError::malformed(
            "irDeclarations.knd",
            bytes.len(),
            "truncated declaration index",
        ));
    }
    let mut output = HashMap::with_capacity_and_hasher(count, Default::default());
    for index in 0..count {
        let at = 4 + index * 12;
        let id = u64::from(u32_at(bytes, at, "irDeclarations.knd", "declaration id")?);
        let offset = usize::try_from(u32_at(
            bytes,
            at + 4,
            "irDeclarations.knd",
            "declaration offset",
        )?)
        .expect("u32 fits");
        let size = usize::try_from(u32_at(
            bytes,
            at + 8,
            "irDeclarations.knd",
            "declaration size",
        )?)
        .expect("u32 fits");
        let end = offset.checked_add(size).ok_or_else(|| {
            KlibIrDecodeError::malformed(
                "irDeclarations.knd",
                at + 4,
                format!("declaration {id} range overflows"),
            )
        })?;
        if end > bytes.len() {
            return Err(KlibIrDecodeError::malformed(
                "irDeclarations.knd",
                offset,
                format!("truncated declaration {id}"),
            ));
        }
        if output.insert(id, (offset, end)).is_some() {
            return Err(KlibIrDecodeError::malformed(
                "irDeclarations.knd",
                at,
                format!("duplicate declaration id {id}"),
            ));
        }
    }
    Ok(output)
}

fn u32_at(
    bytes: &[u8],
    offset: usize,
    entry: &str,
    context: &str,
) -> Result<u32, KlibIrDecodeError> {
    let end = offset.checked_add(4).ok_or_else(|| {
        KlibIrDecodeError::malformed(entry, offset, format!("{context} offset overflows"))
    })?;
    let value = bytes.get(offset..end).ok_or_else(|| {
        KlibIrDecodeError::malformed(entry, offset, format!("truncated {context}"))
    })?;
    Ok(u32::from_be_bytes(
        value.try_into().expect("four bytes were read"),
    ))
}

fn require_end(bytes: &[u8], offset: usize, entry: &str) -> Result<(), KlibIrDecodeError> {
    if offset == bytes.len() {
        Ok(())
    } else {
        Err(KlibIrDecodeError::malformed(
            entry,
            offset,
            format!("{} trailing bytes", bytes.len() - offset),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(fields: Fields<'_>) -> Vec<(u64, usize, usize)> {
        fields
            .into_iter()
            .map(|field| (field.number, field.offset, field.value_offset))
            .collect()
    }

    #[test]
    fn every_walk_of_a_message_reads_the_same_fields_at_their_offsets() {
        // Field 1 is a varint, field 2 a two-byte payload, field 3 a fixed32.
        let bytes = [0x08, 0x96, 0x01, 0x12, 0x02, 0xAA, 0xBB, 0x1D, 1, 0, 0, 0];
        let fields = message(&bytes, "entry", 100).expect("a well-formed message");
        let expected = vec![(1, 100, 101), (2, 103, 105), (3, 107, 108)];
        assert_eq!(numbers(fields), expected);
        assert_eq!(numbers(fields), expected);
    }

    #[test]
    fn a_malformed_later_field_rejects_the_message_when_it_is_read() {
        // Field 1 is complete; field 2 claims five bytes and has one.
        let bytes = [0x08, 0x01, 0x12, 0x05, 0xAA];
        let error = message(&bytes, "entry", 100)
            .err()
            .expect("a truncated payload");
        assert_eq!(
            error.to_string(),
            KlibIrDecodeError::malformed("entry", 104, "truncated field payload").to_string()
        );
    }
}
