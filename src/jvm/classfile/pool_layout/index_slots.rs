//! Every constant-pool index a serialized class file holds, and what holds it.
//!
//! A class is read once, front to back: its pool entries with the indices each one names, then
//! every index slot of the rest of the class, attributed either to a method's `Code` (by the part
//! of it ASM interns in turn) or to the class itself. A class holding an attribute this reader does
//! not know is not read, since an index inside it would go unseen.

use crate::jvm::bytecode::instruction_len;
use std::ops::Range;

/// A pool entry: where its bytes are, and the entries it names, in the order ASM interns them.
pub(super) struct Entry {
    pub(super) range: std::ops::Range<usize>,
    /// Each named entry, with its offset from the entry's first byte.
    pub(super) components: Vec<(usize, u16)>,
    /// A `long` or `double`, which takes two indices.
    pub(super) wide: bool,
    /// For a `CONSTANT_InvokeDynamic` or `CONSTANT_Dynamic`, its `BootstrapMethods` entry's
    /// arguments then method handle: ASM's `addBootstrapMethod` interns them, in that order,
    /// before the entry and its name and type.
    pub(super) bootstrap: Vec<u16>,
}

impl Entry {
    /// Every entry this one names, in the order ASM interns them before it.
    pub(super) fn named(&self) -> impl Iterator<Item = u16> + '_ {
        self.bootstrap
            .iter()
            .copied()
            .chain(self.components.iter().map(|&(_, component)| component))
    }
}

/// The part of a method's `Code` holding an index, in the order ASM interns them: the exception
/// table's catch types, the instructions' operands, the local-variable tables, then the frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Catch,
    Operand,
    Local,
    Frame,
}

impl Part {
    /// Every part, in the order ASM interns them.
    pub(super) const ASM_ORDER: [Part; 4] = [Part::Catch, Part::Operand, Part::Local, Part::Frame];
}

/// Trailing class attributes whose ASM visit order differs from their serialized attribute order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LateClassVisit {
    EnclosingMethod,
    InnerClasses,
    SourceFile,
    SourceMapAnnotation,
}

impl LateClassVisit {
    /// Every late class visit stage, in the order ASM visits them.
    pub(super) const ASM_ORDER: [LateClassVisit; 4] = [
        LateClassVisit::EnclosingMethod,
        LateClassVisit::InnerClasses,
        LateClassVisit::SourceFile,
        LateClassVisit::SourceMapAnnotation,
    ];
}

/// What holds an index slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Holder {
    /// An operand ASM visits with the class header although it lives in a trailing attribute.
    EarlyClass,
    /// The class, a field, a method's header, or an attribute's contents outside `Code`.
    Class,
    /// A trailing class attribute whose ASM visit order differs from its serialized attribute order.
    LateClass(LateClassVisit),
    /// An attribute's name, which the writer interns when it writes the attribute.
    AttributeName,
    /// A method's `Code` attribute name: the observable visit boundary before its body, even when
    /// that body contains no constant-pool operands.
    CodeAttribute(usize),
    /// The `Code` of the method at this position in the class's method table.
    Code(usize, Part),
    /// A `MethodParameters` name of the method at this position: ASM interns it in
    /// `visitParameter`, which a transformed method's node replays after the transformer ran.
    Parameter(usize),
    /// An annotation of the method at this position: ASM interns it in `visitAnnotation`, which a
    /// transformed method's node replays after its parameters and before its code.
    Annotation(usize),
}

impl Holder {
    /// Whether `self` is a header or class slot whose fresh entries update header/named bounds.
    pub(super) fn is_header_or_class(self) -> bool {
        matches!(
            self,
            Holder::Class | Holder::LateClass(_) | Holder::Parameter(_) | Holder::Annotation(_)
        )
    }
}

/// An index slot outside the pool.
pub(super) struct Slot {
    /// Offset of the slot in the class file.
    pub(super) at: usize,
    /// A one-byte `ldc` operand, rather than a two-byte index.
    pub(super) narrow: bool,
    pub(super) index: u16,
    pub(super) holder: Holder,
}

/// A class file's pool and index slots.
pub(super) struct ClassSlots {
    /// The pool by index; `None` at index 0 and at the second index of a wide entry.
    pub(super) entries: Vec<Option<Entry>>,
    /// Offset of the byte after the pool.
    pub(super) pool_end: usize,
    pub(super) slots: Vec<Slot>,
    /// The positions in `slots` of the fields' slots.
    fields: Range<usize>,
    /// The position in `slots` where each method's slots start.
    method_starts: Vec<usize>,
    /// The position in `slots` past the methods' slots.
    methods_end: usize,
    /// Offset of the `InnerClasses` attribute's row count, when the class has one.
    pub(super) inner_class_rows: Option<usize>,
}

impl ClassSlots {
    fn early_class_slots(&self) -> impl Iterator<Item = &Slot> {
        self.slots[self.methods_end..]
            .iter()
            .filter(|slot| matches!(slot.holder, Holder::EarlyClass))
    }

    /// The slots in the order kotlinc's writer visits what holds them: the class header, the
    /// methods, the fields, then the class attributes. A method's header and attributes precede
    /// its code: kotlinc interns them before it visits the body. Its code is visited part by part
    /// ([`Part::ASM_ORDER`]): ASM computes the frames after the local-variable tables are visited.
    pub(super) fn visit_order(&self) -> impl Iterator<Item = &Slot> {
        let slots = &self.slots;
        let method_ends = self.method_starts.iter().skip(1).copied();
        let methods = self
            .method_starts
            .iter()
            .zip(method_ends.chain([self.methods_end]))
            .flat_map(move |(&start, end)| {
                let method = &slots[start..end];
                let is_code = |slot: &&Slot| matches!(slot.holder, Holder::Code(..));
                let is_code_attribute =
                    |slot: &&Slot| matches!(slot.holder, Holder::CodeAttribute(_));
                let code_part = move |part: Part| {
                    method.iter().filter(
                        move |slot| matches!(slot.holder, Holder::Code(_, at) if at == part),
                    )
                };
                method
                    .iter()
                    .filter(move |slot| !is_code(slot) && !is_code_attribute(slot))
                    .chain(method.iter().filter(is_code_attribute))
                    .chain(Part::ASM_ORDER.into_iter().flat_map(code_part))
            });
        let trailing = &slots[self.methods_end..];
        let late_class = trailing
            .iter()
            .filter(|slot| matches!(slot.holder, Holder::Class))
            .chain(
                LateClassVisit::ASM_ORDER
                    .into_iter()
                    .flat_map(move |stage| {
                        trailing.iter().filter(
                            move |slot| matches!(slot.holder, Holder::LateClass(at) if at == stage),
                        )
                    }),
            )
            .chain(
                trailing
                    .iter()
                    .filter(|slot| matches!(slot.holder, Holder::AttributeName)),
            );
        slots[..self.fields.start]
            .iter()
            .chain(self.early_class_slots())
            .chain(methods)
            .chain(&slots[self.fields.clone()])
            .chain(late_class)
    }
}

/// Why a class was not read.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Unread {
    Truncated,
    UnknownPoolTag(u8),
    UnknownAttribute(String),
    /// An attribute whose contents do not fill its declared length.
    AttributeLength(String),
    UnknownInstruction(usize),
    UnknownElementTag(u8),
    UnknownTarget(u8),
    UnknownFrame(u8),
}

/// Where an attribute sits, which decides what it may be and who holds its indices.
#[derive(Clone, Copy)]
enum Scope {
    Class,
    Member,
    Method(usize),
    Code(usize),
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    entries: Vec<Option<Entry>>,
    slots: Vec<Slot>,
    fields: Range<usize>,
    method_starts: Vec<usize>,
    methods_end: usize,
    /// Each `BootstrapMethods` entry: its method handle, then its arguments.
    bootstrap_methods: Vec<Vec<u16>>,
    inner_class_rows: Option<usize>,
}

pub(super) fn read(bytes: &[u8]) -> Result<ClassSlots, Unread> {
    let mut reader = Reader {
        bytes,
        at: 8,
        entries: Vec::new(),
        slots: Vec::new(),
        fields: 0..0,
        method_starts: Vec::new(),
        methods_end: 0,
        bootstrap_methods: Vec::new(),
        inner_class_rows: None,
    };
    reader.pool()?;
    let pool_end = reader.at;
    reader.class()?;
    if reader.at != bytes.len() {
        return Err(Unread::Truncated);
    }
    reader.link_bootstrap_methods()?;
    Ok(ClassSlots {
        entries: reader.entries,
        pool_end,
        slots: reader.slots,
        fields: reader.fields,
        method_starts: reader.method_starts,
        methods_end: reader.methods_end,
        inner_class_rows: reader.inner_class_rows,
    })
}

impl Reader<'_> {
    fn u1(&mut self) -> Result<u8, Unread> {
        let value = *self.bytes.get(self.at).ok_or(Unread::Truncated)?;
        self.at += 1;
        Ok(value)
    }

    fn u2(&mut self) -> Result<u16, Unread> {
        Ok(u16::from_be_bytes([self.u1()?, self.u1()?]))
    }

    fn u4(&mut self) -> Result<u32, Unread> {
        Ok(u32::from(self.u2()?) << 16 | u32::from(self.u2()?))
    }

    fn skip(&mut self, len: usize) -> Result<(), Unread> {
        let end = self.at.checked_add(len).ok_or(Unread::Truncated)?;
        if end > self.bytes.len() {
            return Err(Unread::Truncated);
        }
        self.at = end;
        Ok(())
    }

    /// A two-byte index held by `holder`; `0` (no entry) is not a slot.
    fn index(&mut self, holder: Holder) -> Result<u16, Unread> {
        let at = self.at;
        let index = self.u2()?;
        if index != 0 {
            self.slots.push(Slot {
                at,
                narrow: false,
                index,
                holder,
            });
        }
        Ok(index)
    }

    fn indices(&mut self, holder: Holder) -> Result<(), Unread> {
        for _ in 0..self.u2()? {
            self.index(holder)?;
        }
        Ok(())
    }

    fn pool(&mut self) -> Result<(), Unread> {
        let count = self.u2()?;
        self.entries.push(None);
        while self.entries.len() < usize::from(count) {
            let start = self.at;
            let tag = self.u1()?;
            let (components, wide): (&[usize], bool) = match tag {
                1 => {
                    let len = self.u2()?;
                    self.skip(usize::from(len))?;
                    (&[], false)
                }
                3 | 4 => (&[], false),
                5 | 6 => (&[], true),
                7 | 8 | 16 | 19 | 20 => (&[1], false),
                9..=12 => (&[1, 3], false),
                15 => (&[2], false),
                17 | 18 => (&[3], false),
                _ => return Err(Unread::UnknownPoolTag(tag)),
            };
            let len = match tag {
                1 => self.at - start,
                3 | 4 | 9..=12 | 17 | 18 => 5,
                5 | 6 => 9,
                7 | 8 | 16 | 19 | 20 => 3,
                _ => 4,
            };
            self.at = start;
            self.skip(len)?;
            let components = components
                .iter()
                .map(|&offset| {
                    let at = start + offset;
                    (
                        offset,
                        u16::from_be_bytes([self.bytes[at], self.bytes[at + 1]]),
                    )
                })
                .collect();
            self.entries.push(Some(Entry {
                range: start..self.at,
                components,
                wide,
                bootstrap: Vec::new(),
            }));
            if wide {
                self.entries.push(None);
            }
        }
        Ok(())
    }

    /// Give each dynamic entry the bootstrap method entry it names by attribute index.
    fn link_bootstrap_methods(&mut self) -> Result<(), Unread> {
        for entry in self.entries.iter_mut().flatten() {
            let start = entry.range.start;
            if !matches!(self.bytes[start], 17 | 18) {
                continue;
            }
            let method = u16::from_be_bytes([self.bytes[start + 1], self.bytes[start + 2]]);
            let Some((handle, arguments)) = self
                .bootstrap_methods
                .get(usize::from(method))
                .and_then(|method| method.split_first())
            else {
                return Err(Unread::Truncated);
            };
            entry.bootstrap = arguments.iter().copied().chain([*handle]).collect();
        }
        Ok(())
    }

    fn utf8(&self, index: u16) -> Option<&str> {
        let entry = self.entries.get(usize::from(index))?.as_ref()?;
        let bytes = self.bytes.get(entry.range.clone())?;
        (bytes.first() == Some(&1))
            .then(|| std::str::from_utf8(&bytes[3..]).ok())
            .flatten()
    }

    fn class(&mut self) -> Result<(), Unread> {
        self.skip(2)?;
        self.index(Holder::Class)?;
        self.index(Holder::Class)?;
        self.indices(Holder::Class)?;
        let fields_start = self.slots.len();
        for _ in 0..self.u2()? {
            self.member(Scope::Member)?;
        }
        self.fields = fields_start..self.slots.len();
        for method in 0..usize::from(self.u2()?) {
            self.method_starts.push(self.slots.len());
            self.member(Scope::Method(method))?;
        }
        self.methods_end = self.slots.len();
        self.attributes(Scope::Class)
    }

    fn member(&mut self, scope: Scope) -> Result<(), Unread> {
        self.skip(2)?;
        self.index(Holder::Class)?;
        self.index(Holder::Class)?;
        self.attributes(scope)
    }

    fn attributes(&mut self, scope: Scope) -> Result<(), Unread> {
        for _ in 0..self.u2()? {
            let name_index = self.index(Holder::AttributeName)?;
            let len = self.u4()? as usize;
            let end = self.at.checked_add(len).ok_or(Unread::Truncated)?;
            let name = self.utf8(name_index).unwrap_or_default().to_string();
            if let ("Code", Scope::Method(method)) = (name.as_str(), scope) {
                self.slots
                    .last_mut()
                    .expect("the attribute name slot was just read")
                    .holder = Holder::CodeAttribute(method);
            }
            self.attribute(&name, scope, len)?;
            if self.at != end {
                return Err(Unread::AttributeLength(name));
            }
        }
        Ok(())
    }

    fn attribute(&mut self, name: &str, scope: Scope, len: usize) -> Result<(), Unread> {
        let class = Holder::Class;
        match (name, scope) {
            ("Code", Scope::Method(method)) => self.code(method)?,
            ("StackMapTable", Scope::Code(method)) => self.frames(method)?,
            ("LocalVariableTable" | "LocalVariableTypeTable", Scope::Code(method)) => {
                for _ in 0..self.u2()? {
                    self.skip(4)?;
                    self.index(Holder::Code(method, Part::Local))?;
                    self.index(Holder::Code(method, Part::Local))?;
                    self.skip(2)?;
                }
            }
            ("LineNumberTable", Scope::Code(_))
            | ("SourceDebugExtension", Scope::Class)
            | ("Deprecated" | "Synthetic", _) => self.skip(len)?,
            ("Signature", Scope::Class) => {
                self.index(Holder::EarlyClass)?;
            }
            ("PermittedSubclasses", Scope::Class) => self.indices(Holder::EarlyClass)?,
            ("SourceFile", Scope::Class) => {
                self.index(Holder::LateClass(LateClassVisit::SourceFile))?;
            }
            ("ConstantValue" | "Signature", Scope::Member | Scope::Method(_))
            | ("NestHost", Scope::Class) => {
                self.index(class)?;
            }
            ("Exceptions", Scope::Method(_)) | ("NestMembers", Scope::Class) => {
                self.indices(class)?;
            }
            ("InnerClasses", Scope::Class) => {
                self.inner_class_rows = Some(self.at);
                for _ in 0..self.u2()? {
                    let holder = Holder::LateClass(LateClassVisit::InnerClasses);
                    self.index(holder)?;
                    self.index(holder)?;
                    self.index(holder)?;
                    self.skip(2)?;
                }
            }
            ("EnclosingMethod", Scope::Class) => {
                let holder = Holder::LateClass(LateClassVisit::EnclosingMethod);
                self.index(holder)?;
                self.index(holder)?;
            }
            ("BootstrapMethods", Scope::Class) => {
                for _ in 0..self.u2()? {
                    let mut method = vec![self.index(class)?];
                    for _ in 0..self.u2()? {
                        method.push(self.index(class)?);
                    }
                    self.bootstrap_methods.push(method);
                }
            }
            ("MethodParameters", Scope::Method(method)) => {
                for _ in 0..self.u1()? {
                    self.index(Holder::Parameter(method))?;
                    self.skip(2)?;
                }
            }
            ("RuntimeInvisibleAnnotations", Scope::Class) => {
                self.class_invisible_annotations()?;
            }
            (
                "RuntimeVisibleAnnotations" | "RuntimeInvisibleAnnotations",
                Scope::Method(method),
            ) => {
                self.annotations(Holder::Annotation(method))?;
            }
            ("RuntimeVisibleAnnotations" | "RuntimeInvisibleAnnotations", _) => {
                self.annotations(class)?;
            }
            (
                "RuntimeVisibleParameterAnnotations" | "RuntimeInvisibleParameterAnnotations",
                Scope::Method(method),
            ) => {
                for _ in 0..self.u1()? {
                    self.annotations(Holder::Annotation(method))?;
                }
            }
            ("AnnotationDefault", Scope::Method(method)) => {
                self.element(Holder::Annotation(method))?;
            }
            ("RuntimeVisibleTypeAnnotations" | "RuntimeInvisibleTypeAnnotations", _) => {
                for _ in 0..self.u2()? {
                    self.type_annotation(class)?;
                }
            }
            ("Record", Scope::Class) => {
                for _ in 0..self.u2()? {
                    self.index(class)?;
                    self.index(class)?;
                    self.attributes(Scope::Member)?;
                }
            }
            _ => return Err(Unread::UnknownAttribute(name.to_string())),
        }
        Ok(())
    }

    fn code(&mut self, method: usize) -> Result<(), Unread> {
        self.skip(4)?;
        let len = self.u4()? as usize;
        let start = self.at;
        self.skip(len)?;
        let code = &self.bytes[start..self.at];
        let mut pc = 0;
        let mut operands = Vec::new();
        while pc < code.len() {
            let op = code[pc];
            match op {
                0x12 => operands.push((pc + 1, true)),
                0x13 | 0x14 | 0xb2..=0xbb | 0xbd | 0xc0 | 0xc1 | 0xc5 => {
                    operands.push((pc + 1, false));
                }
                _ => {}
            }
            pc += instruction_len(code, pc).ok_or(Unread::UnknownInstruction(pc))?;
        }
        for (offset, narrow) in operands {
            let at = start + offset;
            let index = if narrow {
                u16::from(code[offset])
            } else {
                u16::from_be_bytes([code[offset], code[offset + 1]])
            };
            self.slots.push(Slot {
                at,
                narrow,
                index,
                holder: Holder::Code(method, Part::Operand),
            });
        }
        for _ in 0..self.u2()? {
            self.skip(6)?;
            self.index(Holder::Code(method, Part::Catch))?;
        }
        self.attributes(Scope::Code(method))
    }

    fn frames(&mut self, method: usize) -> Result<(), Unread> {
        for _ in 0..self.u2()? {
            let kind = self.u1()?;
            let (skip, types) = match kind {
                0..=63 => (0, 0),
                64..=127 => (0, 1),
                247 => (2, 1),
                248..=251 => (2, 0),
                252..=254 => (2, usize::from(kind - 251)),
                255 => {
                    self.skip(2)?;
                    let locals = self.u2()?;
                    self.verification_types(method, usize::from(locals))?;
                    let stack = self.u2()?;
                    (0, usize::from(stack))
                }
                _ => return Err(Unread::UnknownFrame(kind)),
            };
            self.skip(skip)?;
            self.verification_types(method, types)?;
        }
        Ok(())
    }

    fn verification_types(&mut self, method: usize, count: usize) -> Result<(), Unread> {
        for _ in 0..count {
            match self.u1()? {
                7 => {
                    self.index(Holder::Code(method, Part::Frame))?;
                }
                8 => self.skip(2)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn class_invisible_annotations(&mut self) -> Result<(), Unread> {
        for _ in 0..self.u2()? {
            let at = self.at;
            let type_index = self.u2()?;
            let holder =
                if self.utf8(type_index) == Some("Lkotlin/jvm/internal/SourceDebugExtension;") {
                    Holder::LateClass(LateClassVisit::SourceMapAnnotation)
                } else {
                    Holder::Class
                };
            if type_index != 0 {
                self.slots.push(Slot {
                    at,
                    narrow: false,
                    index: type_index,
                    holder,
                });
            }
            self.annotation_elements(holder)?;
        }
        Ok(())
    }

    fn annotations(&mut self, holder: Holder) -> Result<(), Unread> {
        for _ in 0..self.u2()? {
            self.annotation(holder)?;
        }
        Ok(())
    }

    fn annotation(&mut self, holder: Holder) -> Result<(), Unread> {
        self.index(holder)?;
        self.annotation_elements(holder)
    }

    fn annotation_elements(&mut self, holder: Holder) -> Result<(), Unread> {
        for _ in 0..self.u2()? {
            self.index(holder)?;
            self.element(holder)?;
        }
        Ok(())
    }

    fn element(&mut self, holder: Holder) -> Result<(), Unread> {
        match self.u1()? {
            b'B' | b'C' | b'D' | b'F' | b'I' | b'J' | b'S' | b'Z' | b's' | b'c' => {
                self.index(holder)?;
            }
            b'e' => {
                self.index(holder)?;
                self.index(holder)?;
            }
            b'@' => self.annotation(holder)?,
            b'[' => {
                for _ in 0..self.u2()? {
                    self.element(holder)?;
                }
            }
            tag => return Err(Unread::UnknownElementTag(tag)),
        }
        Ok(())
    }

    fn type_annotation(&mut self, holder: Holder) -> Result<(), Unread> {
        let target = self.u1()?;
        match target {
            0x00 | 0x01 | 0x16 => self.skip(1)?,
            0x10 | 0x17 | 0x42..=0x46 => self.skip(2)?,
            0x11 | 0x12 => self.skip(2)?,
            0x13..=0x15 => {}
            0x40 | 0x41 => {
                let len = self.u2()?;
                self.skip(usize::from(len) * 6)?;
            }
            0x47..=0x4b => self.skip(3)?,
            _ => return Err(Unread::UnknownTarget(target)),
        }
        let path = self.u1()?;
        self.skip(usize::from(path) * 2)?;
        self.annotation(holder)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jvm::classfile::{ClassWriter, CodeBuilder, ACC_PUBLIC, ACC_STATIC};

    fn utf8_pool_index(read: &ClassSlots, bytes: &[u8], target: &str) -> u16 {
        (1..read.entries.len())
            .find_map(|index| {
                let entry = read.entries[index].as_ref()?;
                let raw = &bytes[entry.range.clone()];
                (raw[0] == 1 && raw.get(3..) == Some(target.as_bytes())).then_some(index as u16)
            })
            .unwrap_or_else(|| panic!("utf8 {target:?} not found in pool"))
    }

    #[test]
    fn visit_order_places_method_signature_before_code_attribute() {
        let mut writer = ClassWriter::new("T", "java/lang/Object");
        let mut code = CodeBuilder::new(0);
        code.aconst_null();
        code.areturn();
        code.link();
        writer.add_method_sig(
            ACC_PUBLIC | ACC_STATIC,
            "nullableFun",
            "()Ljava/lang/Object;",
            &code,
            Some("<T:Ljava/lang/Object;>()TT;"),
        );
        let bytes = writer.finish();
        let slots = read(&bytes).expect("class reads");
        let sig_index = utf8_pool_index(&slots, &bytes, "<T:Ljava/lang/Object;>()TT;");

        let mut visit = slots.visit_order().enumerate();
        let sig_pos = visit
            .find_map(|(pos, slot)| (slot.index == sig_index).then_some(pos))
            .expect("signature slot in visit_order");
        let code_attr_pos = slots
            .visit_order()
            .enumerate()
            .find_map(|(pos, slot)| matches!(slot.holder, Holder::CodeAttribute(0)).then_some(pos))
            .expect("CodeAttribute(0) slot in visit_order");
        assert!(
            sig_pos < code_attr_pos,
            "method signature ({sig_pos}) must precede CodeAttribute(0) ({code_attr_pos})"
        );
    }

    #[test]
    fn rewritten_operandless_generic_method_keeps_signature_in_header_order() {
        let mut writer = ClassWriter::new("T", "java/lang/Object");

        let sig = "<T:Ljava/lang/Object;>()TT;";
        let desc = "()Ljava/lang/Object;";
        writer.reserve_method_pool("nullableFun", desc, Some(sig), &[]);
        let mut code = CodeBuilder::new(0);
        code.aconst_null();
        code.checkcast(writer.class_ref("java/lang/Object"));
        code.areturn();
        code.link();
        writer.add_method_sig(
            ACC_PUBLIC | ACC_STATIC,
            "nullableFun",
            desc,
            &code,
            Some(sig),
        );

        let mut box_code = CodeBuilder::new(0);
        box_code.push_string("OK", &mut writer);
        box_code.areturn();
        box_code.link();
        writer.add_method(
            ACC_PUBLIC | ACC_STATIC,
            "box",
            "()Ljava/lang/String;",
            &box_code,
        );

        let bytes = writer.finish();
        let slots = read(&bytes).expect("class reads");
        let desc_idx = utf8_pool_index(&slots, &bytes, desc);
        let sig_idx = utf8_pool_index(&slots, &bytes, sig);
        let box_idx = utf8_pool_index(&slots, &bytes, "box");
        assert!(
            desc_idx < sig_idx && sig_idx < box_idx,
            "expected descriptor ({desc_idx}) < signature ({sig_idx}) < box ({box_idx})"
        );
    }

    #[test]
    fn visit_order_matches_asm_trailing_class_attribute_order() {
        let mut writer = ClassWriter::new("T", "java/lang/Object");
        writer.set_source_file(Some("T.kt".to_string()));
        writer.start_inline_origin_source_map(1);
        writer.add_inner_class(crate::jvm::classfile::InnerClassSpec {
            inner: "T$Nested".to_string(),
            outer: Some("T".to_string()),
            name: Some("Nested".to_string()),
            access: ACC_PUBLIC | ACC_STATIC,
        });
        writer.set_enclosure("Outer", Some(("run", "()V")));
        writer.set_kotlin_metadata(
            2,
            crate::jvm::classfile::MetadataStamp {
                version: [2, 5, 0],
                pre_release: false,
            },
            48,
            &["d1".to_string()],
            &["d2".to_string()],
        );
        let bytes = writer.finish();
        let slots = read(&bytes).expect("class reads");
        assert_eq!(slots.visit_order().count(), slots.slots.len());

        let visit_pos = |utf8: &str| {
            let target = utf8_pool_index(&slots, &bytes, utf8);
            slots
                .visit_order()
                .enumerate()
                .find_map(|(pos, slot)| {
                    let direct = slot.index == target;
                    let component = slots
                        .entries
                        .get(usize::from(slot.index))
                        .and_then(|entry| entry.as_ref())
                        .is_some_and(|entry| entry.components.iter().any(|&(_, c)| c == target));
                    (direct || component).then_some(pos)
                })
                .unwrap_or_else(|| panic!("utf8 {utf8:?} not visited in visit_order"))
        };
        let meta = visit_pos("Lkotlin/Metadata;");
        let enclosing = visit_pos("run");
        let inner = visit_pos("Nested");
        let source_value = visit_pos("T.kt");
        let source_map = visit_pos("Lkotlin/jvm/internal/SourceDebugExtension;");
        let source_attr = visit_pos("SourceFile");
        assert!(
            meta < enclosing
                && enclosing < inner
                && inner < source_value
                && source_value < source_map
                && source_map < source_attr,
            "unexpected visit order: meta={meta}, enclosing={enclosing}, inner={inner}, source_value={source_value}, source_map={source_map}, source_attr={source_attr}"
        );
    }
}
