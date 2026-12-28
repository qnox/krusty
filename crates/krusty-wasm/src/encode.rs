//! The WebAssembly binary format: a module builder and an instruction writer.
//!
//! This knows nothing about Kotlin. It writes the type forms Kotlin/Wasm needs — the GC proposal's
//! structs, arrays, packed fields and recursion groups — beside the MVP sections, and leaves every
//! decision about what a Kotlin value is to the code generator.
//!
//! Every type the module declares lives in ONE recursion group. That is what kotlinc emits too: a
//! class may name a type declared after it (a field of its own subclass's type, a method taking a
//! later class), and only a recursion group lets a type section refer forward. The price is that the
//! group's types are canonicalized together, which nothing here relies on.

/// Unsigned LEB128.
pub(super) fn uleb(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// Signed LEB128.
pub(super) fn sleb(out: &mut Vec<u8>, mut value: i64) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        let done = (value == 0 && byte & 0x40 == 0) || (value == -1 && byte & 0x40 != 0);
        if done {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// `value` as an unsigned LEB128 of exactly [`FUNCTION_INDEX_WIDTH`] bytes.
fn padded_uleb(mut value: u32) -> [u8; FUNCTION_INDEX_WIDTH] {
    let mut bytes = [0; FUNCTION_INDEX_WIDTH];
    for (position, slot) in bytes.iter_mut().enumerate() {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        *slot = if position + 1 < FUNCTION_INDEX_WIDTH {
            byte | 0x80
        } else {
            byte
        };
    }
    bytes
}

fn name(out: &mut Vec<u8>, text: &str) {
    uleb(out, text.len() as u64);
    out.extend_from_slice(text.as_bytes());
}

/// A heap type: a type this module declares, or one of the abstract ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum HeapType {
    Concrete(u32),
    /// `none`, the bottom of the internal (struct/array/i31) hierarchy: what `null` of any struct
    /// or array type is.
    None,
    /// `eq`: every struct, array and `i31` — the values `ref.eq` compares.
    Eq,
    /// `any`: every internal reference, including an internalized host reference.
    Any,
    /// `struct` and `array`: the two kinds of GC objects Kotlin allocates.
    Struct,
    Array,
    /// `func`: every function reference.
    Func,
    /// `extern`: an opaque host value.
    Extern,
}

impl HeapType {
    fn encode(self, out: &mut Vec<u8>) {
        match self {
            Self::Concrete(index) => sleb(out, i64::from(index)),
            Self::None => out.push(0x71),
            Self::Eq => out.push(0x6d),
            Self::Any => out.push(0x6e),
            Self::Struct => out.push(0x6b),
            Self::Array => out.push(0x6a),
            Self::Func => out.push(0x70),
            Self::Extern => out.push(0x6f),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum ValType {
    I32,
    I64,
    F32,
    F64,
    Ref { nullable: bool, heap: HeapType },
}

impl ValType {
    pub(super) fn reference(index: u32) -> Self {
        Self::Ref {
            nullable: false,
            heap: HeapType::Concrete(index),
        }
    }

    pub(super) fn nullable(index: u32) -> Self {
        Self::Ref {
            nullable: true,
            heap: HeapType::Concrete(index),
        }
    }

    fn encode(self, out: &mut Vec<u8>) {
        match self {
            Self::I32 => out.push(0x7f),
            Self::I64 => out.push(0x7e),
            Self::F32 => out.push(0x7d),
            Self::F64 => out.push(0x7c),
            Self::Ref { nullable, heap } => {
                out.push(if nullable { 0x63 } else { 0x64 });
                heap.encode(out);
            }
        }
    }
}

/// What a struct field or array element holds: a value, or one of the packed integer widths.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum StorageType {
    Val(ValType),
    I8,
    I16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct FieldType {
    pub(super) storage: StorageType,
    pub(super) mutable: bool,
}

impl FieldType {
    fn encode(self, out: &mut Vec<u8>) {
        match self.storage {
            StorageType::Val(value) => value.encode(out),
            StorageType::I8 => out.push(0x78),
            StorageType::I16 => out.push(0x77),
        }
        out.push(u8::from(self.mutable));
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum CompositeType {
    Func {
        params: Vec<ValType>,
        results: Vec<ValType>,
    },
    Struct(Vec<FieldType>),
    Array(FieldType),
}

impl CompositeType {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::Func { params, results } => {
                out.push(0x60);
                uleb(out, params.len() as u64);
                params.iter().for_each(|param| param.encode(out));
                uleb(out, results.len() as u64);
                results.iter().for_each(|result| result.encode(out));
            }
            Self::Struct(fields) => {
                out.push(0x5f);
                uleb(out, fields.len() as u64);
                fields.iter().for_each(|field| field.encode(out));
            }
            Self::Array(element) => {
                out.push(0x5e);
                element.encode(out);
            }
        }
    }
}

/// A type definition: its structure, the type it is declared a subtype of, and whether further
/// types may be declared subtypes of it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct SubType {
    pub(super) composite: CompositeType,
    pub(super) supertype: Option<u32>,
    pub(super) open: bool,
}

impl SubType {
    /// A type nothing extends and that extends nothing: what the short form of a type names.
    fn plain(composite: CompositeType) -> Self {
        Self {
            composite,
            supertype: None,
            open: false,
        }
    }

    fn encode(&self, out: &mut Vec<u8>) {
        out.push(if self.open { 0x50 } else { 0x4f });
        match self.supertype {
            Some(supertype) => {
                uleb(out, 1);
                uleb(out, u64::from(supertype));
            }
            None => uleb(out, 0),
        }
        self.composite.encode(out);
    }
}

/// A global: its type, whether the program may assign it, and the constant expression it starts
/// as — the type's default value when there is none.
struct Global {
    ty: ValType,
    mutable: bool,
    init: Option<Code>,
}

/// An import of a function; the only kind of import the hosts krusty targets need.
pub(super) struct FunctionImport {
    pub(super) module: String,
    pub(super) name: String,
    pub(super) ty: u32,
}

/// One entry of the module's function index space, in the order it was reserved.
enum FunctionSlot {
    /// Reserved by [`Module::declare`]; [`Module::define`] or [`Module::define_import`] fills it.
    Declared,
    Defined(Function),
    Imported(FunctionImport),
}

/// A function body under construction: its declared locals and its instruction bytes.
pub(super) struct Function {
    pub(super) ty: u32,
    pub(super) locals: Vec<ValType>,
    pub(super) code: Code,
}

/// A module, assembled in index order. A function index handed out while the module is built is
/// the order it was reserved in, whether it is defined here or imported. The format numbers
/// imports first, so [`Module::encode`] renumbers: imports, then defined functions, each in
/// reservation order. A function's body can therefore turn out to be the host's after other
/// functions were declared, as a declaration whose body is JavaScript does.
#[derive(Default)]
pub(super) struct Module {
    types: Vec<SubType>,
    functions: Vec<FunctionSlot>,
    /// One page-granular linear memory, exported as `memory`, when the host ABI needs one.
    memory_pages: Option<u32>,
    exports: Vec<(String, u32)>,
    globals: Vec<Global>,
    /// Exception tags, each naming a function type with payload parameters and no results.
    tags: Vec<u32>,
    /// Functions the code names by `ref.func`, which the format requires a module to declare.
    referenced: Vec<u32>,
    /// One passive data segment: the bytes `array.new_data` copies constants out of.
    data: Vec<u8>,
    /// The source name of a function, by reserved index, for the name section a trap's stack reads.
    function_names: Vec<(u32, String)>,
}

impl Module {
    /// The index of `ty`, declaring it if it is new. Function types are deduplicated so that two
    /// functions of one signature share an index, which `call_ref` would need them to.
    pub(super) fn ty(&mut self, ty: CompositeType) -> u32 {
        let ty = SubType::plain(ty);
        if let Some(index) = self.types.iter().position(|known| *known == ty) {
            return index as u32;
        }
        self.types.push(ty);
        (self.types.len() - 1) as u32
    }

    /// Declare a NEW type, never shared with an existing one of the same structure: a class's
    /// type is its identity, which `ref.test` distinguishes. Its supertype, if any, is declared
    /// before it.
    pub(super) fn subtype(&mut self, ty: SubType) -> u32 {
        if let Some(supertype) = ty.supertype {
            assert!(
                (supertype as usize) < self.types.len() && self.types[supertype as usize].open,
                "a supertype is an open type declared earlier"
            );
        }
        self.types.push(ty);
        (self.types.len() - 1) as u32
    }

    pub(super) fn func_type(&mut self, params: Vec<ValType>, results: Vec<ValType>) -> u32 {
        self.ty(CompositeType::Func { params, results })
    }

    /// The parameters and results of function type `ty`; `None` when `ty` is no function type.
    pub(super) fn func_signature(&self, ty: u32) -> Option<(Vec<ValType>, Vec<ValType>)> {
        match &self.types.get(ty as usize)?.composite {
            CompositeType::Func { params, results } => Some((params.clone(), results.clone())),
            _ => None,
        }
    }

    pub(super) fn exception_tag(&mut self, payload: Vec<ValType>) -> u32 {
        let ty = self.func_type(payload, Vec::new());
        let index = self.tags.len() as u32;
        self.tags.push(ty);
        index
    }

    /// Declare an imported function.
    pub(super) fn import(&mut self, import: FunctionImport) -> u32 {
        self.functions.push(FunctionSlot::Imported(import));
        (self.functions.len() - 1) as u32
    }

    /// Reserve the index of a function whose body is supplied later by [`Module::define`], or
    /// which [`Module::define_import`] imports.
    pub(super) fn declare(&mut self) -> u32 {
        self.functions.push(FunctionSlot::Declared);
        (self.functions.len() - 1) as u32
    }

    /// Record `name` as the debug name of the reserved function `index`.
    pub(super) fn name_function(&mut self, index: u32, name: String) {
        self.function_names.push((index, name));
    }

    pub(super) fn define(&mut self, index: u32, function: Function) {
        let slot = &mut self.functions[index as usize];
        assert!(
            matches!(slot, FunctionSlot::Declared),
            "function {index} defined twice"
        );
        *slot = FunctionSlot::Defined(function);
    }

    /// Supply a reserved function from the host: its calls call `import`.
    pub(super) fn define_import(&mut self, index: u32, import: FunctionImport) {
        let slot = &mut self.functions[index as usize];
        assert!(
            matches!(slot, FunctionSlot::Declared),
            "function {index} defined twice"
        );
        *slot = FunctionSlot::Imported(import);
    }

    /// Whether a reserved function index already has its physical body. Imported functions are
    /// complete by definition; a local declaration remains incomplete until [`Module::define`].
    pub(super) fn function_is_defined(&self, index: u32) -> bool {
        self.functions
            .get(index as usize)
            .is_some_and(|slot| !matches!(slot, FunctionSlot::Declared))
    }

    /// The actual type of a defined local function. A reserved declaration is not evidence of
    /// a physical frame; imported entries are owned by their separate import contract.
    pub(super) fn defined_function_type(&self, index: u32) -> Option<u32> {
        match self.functions.get(index as usize)? {
            FunctionSlot::Defined(function) => Some(function.ty),
            FunctionSlot::Declared | FunctionSlot::Imported(_) => None,
        }
    }

    /// The format's index of every reserved function: the imports, then the defined functions,
    /// each in the order they were reserved.
    fn function_numbering(&self) -> Vec<u32> {
        let imports = self
            .functions
            .iter()
            .filter(|slot| matches!(slot, FunctionSlot::Imported(_)))
            .count() as u32;
        let (mut import, mut defined) = (0, imports);
        self.functions
            .iter()
            .map(|slot| {
                let next = if matches!(slot, FunctionSlot::Imported(_)) {
                    &mut import
                } else {
                    &mut defined
                };
                *next += 1;
                *next - 1
            })
            .collect()
    }

    pub(super) fn memory(&mut self, pages: u32) {
        self.memory_pages = Some(pages);
    }

    /// Declare a mutable global holding `ty`'s default value: zero, or null.
    pub(super) fn global(&mut self, ty: ValType) -> u32 {
        self.globals.push(Global {
            ty,
            mutable: true,
            init: None,
        });
        (self.globals.len() - 1) as u32
    }

    /// Declare an immutable global holding the value the constant expression `init` computes.
    pub(super) fn constant_global(&mut self, ty: ValType, init: Code) -> u32 {
        self.globals.push(Global {
            ty,
            mutable: false,
            init: Some(init),
        });
        (self.globals.len() - 1) as u32
    }

    /// Replace the constant expression immutable global `global` starts as: for a value only the
    /// whole program decides, written once every file has been lowered.
    pub(super) fn set_constant_init(&mut self, global: u32, init: Code) {
        let global = &mut self.globals[global as usize];
        assert!(!global.mutable, "only a constant global's init is replaced");
        global.init = Some(init);
    }

    /// Record that the code takes a reference to `function`, which `ref.func` requires.
    pub(super) fn reference_function(&mut self, function: u32) {
        if !self.referenced.contains(&function) {
            self.referenced.push(function);
        }
    }

    pub(super) fn export_function(&mut self, name: &str, index: u32) {
        self.exports.push((name.to_string(), index));
    }

    /// Append `bytes` to the passive data segment; the offset they start at.
    pub(super) fn data(&mut self, bytes: &[u8]) -> u32 {
        let offset = self.data.len() as u32;
        self.data.extend_from_slice(bytes);
        offset
    }

    pub(super) fn encode(&self) -> Vec<u8> {
        let numbering = self.function_numbering();
        let imports = self
            .functions
            .iter()
            .filter_map(|slot| match slot {
                FunctionSlot::Imported(import) => Some(import),
                FunctionSlot::Declared | FunctionSlot::Defined(_) => None,
            })
            .collect::<Vec<_>>();
        let defined = self
            .functions
            .iter()
            .filter_map(|slot| match slot {
                FunctionSlot::Defined(function) => Some(function),
                FunctionSlot::Imported(_) => None,
                FunctionSlot::Declared => panic!("every declared function is defined"),
            })
            .collect::<Vec<_>>();
        let mut out = b"\0asm".to_vec();
        out.extend_from_slice(&1u32.to_le_bytes());
        section(&mut out, 1, |body| {
            uleb(body, 1);
            body.push(0x4e);
            uleb(body, self.types.len() as u64);
            for ty in &self.types {
                ty.encode(body);
            }
        });
        section(&mut out, 2, |body| {
            uleb(body, imports.len() as u64);
            for import in &imports {
                name(body, &import.module);
                name(body, &import.name);
                body.push(0x00);
                uleb(body, u64::from(import.ty));
            }
        });
        section(&mut out, 3, |body| {
            uleb(body, defined.len() as u64);
            for function in &defined {
                uleb(body, u64::from(function.ty));
            }
        });
        if let Some(pages) = self.memory_pages {
            section(&mut out, 5, |body| {
                uleb(body, 1);
                body.push(0x00);
                uleb(body, u64::from(pages));
            });
        }
        // The exception-handling proposal places section 13 before globals, not in numeric order.
        if !self.tags.is_empty() {
            section(&mut out, 13, |body| {
                uleb(body, self.tags.len() as u64);
                for ty in &self.tags {
                    body.push(0x00);
                    uleb(body, u64::from(*ty));
                }
            });
        }
        if !self.globals.is_empty() {
            section(&mut out, 6, |body| {
                uleb(body, self.globals.len() as u64);
                for global in &self.globals {
                    global.ty.encode(body);
                    body.push(u8::from(global.mutable));
                    match &global.init {
                        Some(init) => init.append_numbered(body, &numbering),
                        None => {
                            let mut init = Code::default();
                            match global.ty {
                                ValType::I32 => init.i32_const(0),
                                ValType::I64 => init.i64_const(0),
                                ValType::F32 => init.f32_const(0.0),
                                ValType::F64 => init.f64_const(0.0),
                                ValType::Ref { heap, .. } => init.ref_null(heap),
                            };
                            body.extend_from_slice(&init.bytes);
                        }
                    }
                    body.push(0x0b);
                }
            });
        }
        section(&mut out, 7, |body| {
            let memory = usize::from(self.memory_pages.is_some());
            uleb(body, (self.exports.len() + memory) as u64);
            for (export, index) in &self.exports {
                name(body, export);
                body.push(0x00);
                uleb(body, u64::from(numbering[*index as usize]));
            }
            if memory == 1 {
                name(body, "memory");
                body.push(0x02);
                uleb(body, 0);
            }
        });
        if !self.referenced.is_empty() {
            // One declarative segment: it places nothing in a table and only declares the
            // functions `ref.func` names.
            section(&mut out, 9, |body| {
                uleb(body, 1);
                uleb(body, 3);
                body.push(0x00);
                uleb(body, self.referenced.len() as u64);
                for function in &self.referenced {
                    uleb(body, u64::from(numbering[*function as usize]));
                }
            });
        }
        // `array.new_data` names a data segment from the code section, which the format only
        // permits once the data count section has announced how many there are.
        section(&mut out, 12, |body| uleb(body, 1));
        section(&mut out, 10, |body| {
            uleb(body, defined.len() as u64);
            let mut locals = Vec::new();
            let mut runs: Vec<(u32, ValType)> = Vec::new();
            for function in &defined {
                locals.clear();
                runs.clear();
                for local in &function.locals {
                    match runs.last_mut() {
                        Some((count, ty)) if ty == local => *count += 1,
                        _ => runs.push((1, *local)),
                    }
                }
                uleb(&mut locals, runs.len() as u64);
                for &(count, ty) in &runs {
                    uleb(&mut locals, u64::from(count));
                    ty.encode(&mut locals);
                }
                let size = locals.len() + function.code.bytes.len() + 1;
                uleb(body, size as u64);
                body.extend_from_slice(&locals);
                function.code.append_numbered(body, &numbering);
                body.push(0x0b);
            }
        });
        section(&mut out, 11, |body| {
            uleb(body, 1);
            body.push(0x01);
            uleb(body, self.data.len() as u64);
            body.extend_from_slice(&self.data);
        });
        if !self.function_names.is_empty() {
            let mut names: Vec<(u32, &str)> = self
                .function_names
                .iter()
                .map(|(index, text)| (numbering[*index as usize], text.as_str()))
                .collect();
            names.sort_by_key(|(index, _)| *index);
            names.dedup_by_key(|(index, _)| *index);
            section(&mut out, 0, |body| {
                name(body, "name");
                let mut map = Vec::new();
                uleb(&mut map, names.len() as u64);
                for (index, text) in &names {
                    uleb(&mut map, u64::from(*index));
                    name(&mut map, text);
                }
                body.push(1);
                uleb(body, map.len() as u64);
                body.extend_from_slice(&map);
            });
        }
        out
    }
}

fn section(out: &mut Vec<u8>, id: u8, write: impl FnOnce(&mut Vec<u8>)) {
    let mut body = Vec::new();
    write(&mut body);
    out.push(id);
    uleb(out, body.len() as u64);
    out.extend_from_slice(&body);
}

/// The result of a structured control instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BlockType {
    Empty,
    Value(ValType),
}

/// One function's instruction stream. Each method appends one instruction; the names are the
/// text format's, so a reader can check a sequence against the specification directly.
#[derive(Default)]
pub(super) struct Code {
    bytes: Vec<u8>,
    /// Where `bytes` names a function: each offset starts a [`FUNCTION_INDEX_WIDTH`]-byte index
    /// in the module's reservation order, which [`Code::numbered`] rewrites to the format's.
    functions: Vec<usize>,
}

/// A function index is written in a fixed width, so the format's index replaces the reserved one
/// in place once the module knows which functions are imported.
const FUNCTION_INDEX_WIDTH: usize = 5;

impl Code {
    fn function_index(&mut self, function: u32) -> &mut Self {
        self.functions.push(self.bytes.len());
        self.bytes.extend_from_slice(&padded_uleb(function));
        self
    }

    /// Append the instruction bytes and relocate the appended function indices.
    fn append_numbered(&self, out: &mut Vec<u8>, numbering: &[u32]) {
        let start = out.len();
        out.extend_from_slice(&self.bytes);
        let bytes = &mut out[start..];
        for &offset in &self.functions {
            let slot = &mut bytes[offset..offset + FUNCTION_INDEX_WIDTH];
            let reserved = slot
                .iter()
                .enumerate()
                .fold(0u32, |value, (position, byte)| {
                    value | (u32::from(byte & 0x7f) << (7 * position))
                });
            slot.copy_from_slice(&padded_uleb(numbering[reserved as usize]));
        }
    }

    pub(super) fn op(&mut self, opcode: u8) -> &mut Self {
        self.bytes.push(opcode);
        self
    }

    /// A saturating truncation (`i32.trunc_sat_f32_s` is 0), behind the `0xfc` prefix.
    pub(super) fn trunc_sat(&mut self, opcode: u8) -> &mut Self {
        self.bytes.push(0xfc);
        uleb(&mut self.bytes, u64::from(opcode));
        self
    }

    fn gc(&mut self, opcode: u8) -> &mut Self {
        self.bytes.push(0xfb);
        uleb(&mut self.bytes, u64::from(opcode));
        self
    }

    fn index(&mut self, index: u32) -> &mut Self {
        uleb(&mut self.bytes, u64::from(index));
        self
    }

    fn block_type(&mut self, ty: BlockType) -> &mut Self {
        match ty {
            BlockType::Empty => self.bytes.push(0x40),
            BlockType::Value(value) => value.encode(&mut self.bytes),
        }
        self
    }

    pub(super) fn block(&mut self, ty: BlockType) -> &mut Self {
        self.op(0x02).block_type(ty)
    }

    pub(super) fn loop_(&mut self, ty: BlockType) -> &mut Self {
        self.op(0x03).block_type(ty)
    }

    pub(super) fn if_(&mut self, ty: BlockType) -> &mut Self {
        self.op(0x04).block_type(ty)
    }

    /// A `try_table` with one tag-specific handler. The handler label is relative to the
    /// enclosing context, before the try itself opens its body label.
    pub(super) fn try_table(&mut self, ty: BlockType, tag: u32, handler: u32) -> &mut Self {
        self.op(0x1f)
            .block_type(ty)
            .index(1)
            .op(0x00)
            .index(tag)
            .index(handler)
    }

    pub(super) fn throw(&mut self, tag: u32) -> &mut Self {
        self.op(0x08).index(tag)
    }

    pub(super) fn else_(&mut self) -> &mut Self {
        self.op(0x05)
    }

    pub(super) fn end(&mut self) -> &mut Self {
        self.op(0x0b)
    }

    pub(super) fn br(&mut self, depth: u32) -> &mut Self {
        self.op(0x0c).index(depth)
    }

    pub(super) fn br_if(&mut self, depth: u32) -> &mut Self {
        self.op(0x0d).index(depth)
    }

    pub(super) fn unreachable(&mut self) -> &mut Self {
        self.op(0x00)
    }

    pub(super) fn return_(&mut self) -> &mut Self {
        self.op(0x0f)
    }

    pub(super) fn call(&mut self, function: u32) -> &mut Self {
        self.op(0x10).function_index(function)
    }

    /// `select`: the first of two values when the condition is non-zero, else the second.
    pub(super) fn select(&mut self) -> &mut Self {
        self.op(0x1b)
    }

    pub(super) fn drop_(&mut self) -> &mut Self {
        self.op(0x1a)
    }

    pub(super) fn local_get(&mut self, local: u32) -> &mut Self {
        self.op(0x20).index(local)
    }

    pub(super) fn local_set(&mut self, local: u32) -> &mut Self {
        self.op(0x21).index(local)
    }

    pub(super) fn local_tee(&mut self, local: u32) -> &mut Self {
        self.op(0x22).index(local)
    }

    pub(super) fn global_get(&mut self, global: u32) -> &mut Self {
        self.op(0x23).index(global)
    }

    pub(super) fn global_set(&mut self, global: u32) -> &mut Self {
        self.op(0x24).index(global)
    }

    /// `i32.store8` with alignment 0 at `offset`.
    pub(super) fn i32_store8(&mut self, offset: u32) -> &mut Self {
        self.op(0x3a).index(0).index(offset)
    }

    /// `i32.store` with natural alignment at `offset`.
    pub(super) fn i32_store(&mut self, offset: u32) -> &mut Self {
        self.op(0x36).index(2).index(offset)
    }

    /// The memory access `opcode` with alignment exponent `align` and no offset.
    pub(super) fn memory_access(&mut self, opcode: u8, align: u32) -> &mut Self {
        self.op(opcode).index(align).index(0)
    }

    /// `memory.size` of memory 0.
    pub(super) fn memory_size(&mut self) -> &mut Self {
        self.op(0x3f).index(0)
    }

    /// `memory.grow` of memory 0.
    pub(super) fn memory_grow(&mut self) -> &mut Self {
        self.op(0x40).index(0)
    }

    pub(super) fn i32_const(&mut self, value: i32) -> &mut Self {
        self.op(0x41);
        sleb(&mut self.bytes, i64::from(value));
        self
    }

    pub(super) fn i64_const(&mut self, value: i64) -> &mut Self {
        self.op(0x42);
        sleb(&mut self.bytes, value);
        self
    }

    pub(super) fn f32_const(&mut self, value: f32) -> &mut Self {
        self.op(0x43);
        self.bytes.extend_from_slice(&value.to_bits().to_le_bytes());
        self
    }

    pub(super) fn f64_const(&mut self, value: f64) -> &mut Self {
        self.op(0x44);
        self.bytes.extend_from_slice(&value.to_bits().to_le_bytes());
        self
    }

    pub(super) fn ref_null(&mut self, heap: HeapType) -> &mut Self {
        self.op(0xd0);
        heap.encode(&mut self.bytes);
        self
    }

    pub(super) fn any_convert_extern(&mut self) -> &mut Self {
        self.gc(0x1a)
    }

    pub(super) fn extern_convert_any(&mut self) -> &mut Self {
        self.gc(0x1b)
    }

    pub(super) fn ref_is_null(&mut self) -> &mut Self {
        self.op(0xd1)
    }

    pub(super) fn ref_eq(&mut self) -> &mut Self {
        self.op(0xd3)
    }

    pub(super) fn ref_as_non_null(&mut self) -> &mut Self {
        self.op(0xd4)
    }

    pub(super) fn ref_func(&mut self, function: u32) -> &mut Self {
        self.op(0xd2).function_index(function)
    }

    pub(super) fn call_ref(&mut self, ty: u32) -> &mut Self {
        self.op(0x14).index(ty)
    }

    /// `ref.test`: whether the reference on the stack is of `heap`, a null passing only when
    /// `nullable`.
    pub(super) fn ref_test(&mut self, nullable: bool, heap: HeapType) -> &mut Self {
        self.gc(if nullable { 0x15 } else { 0x14 });
        heap.encode(&mut self.bytes);
        self
    }

    /// `ref.cast`: the reference on the stack as `heap`, trapping when it is not one (or is null
    /// and `nullable` is false).
    pub(super) fn ref_cast(&mut self, nullable: bool, heap: HeapType) -> &mut Self {
        self.gc(if nullable { 0x17 } else { 0x16 });
        heap.encode(&mut self.bytes);
        self
    }

    pub(super) fn struct_set(&mut self, ty: u32, field: u32) -> &mut Self {
        self.gc(0x05).index(ty).index(field)
    }

    pub(super) fn struct_new(&mut self, ty: u32) -> &mut Self {
        self.gc(0x00).index(ty)
    }

    /// `struct.new_default`: a struct of `ty` whose every field holds its type's default.
    pub(super) fn struct_new_default(&mut self, ty: u32) -> &mut Self {
        self.gc(0x01).index(ty)
    }

    pub(super) fn struct_get(&mut self, ty: u32, field: u32) -> &mut Self {
        self.gc(0x02).index(ty).index(field)
    }

    pub(super) fn array_new_default(&mut self, ty: u32) -> &mut Self {
        self.gc(0x07).index(ty)
    }

    pub(super) fn array_new_fixed(&mut self, ty: u32, length: u32) -> &mut Self {
        self.gc(0x08).index(ty).index(length)
    }

    pub(super) fn array_new_data(&mut self, ty: u32, segment: u32) -> &mut Self {
        self.gc(0x09).index(ty).index(segment)
    }

    pub(super) fn array_get(&mut self, ty: u32) -> &mut Self {
        self.gc(0x0b).index(ty)
    }

    pub(super) fn array_get_s(&mut self, ty: u32) -> &mut Self {
        self.gc(0x0c).index(ty)
    }

    pub(super) fn array_get_u(&mut self, ty: u32) -> &mut Self {
        self.gc(0x0d).index(ty)
    }

    pub(super) fn array_set(&mut self, ty: u32) -> &mut Self {
        self.gc(0x0e).index(ty)
    }

    pub(super) fn array_len(&mut self) -> &mut Self {
        self.gc(0x0f)
    }

    pub(super) fn array_fill(&mut self, ty: u32) -> &mut Self {
        self.gc(0x10).index(ty)
    }

    pub(super) fn array_copy(&mut self, destination: u32, source: u32) -> &mut Self {
        self.gc(0x11).index(destination).index(source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exception_instructions_keep_the_tag_and_enclosing_handler_label() {
        let mut code = Code::default();
        code.try_table(BlockType::Empty, 128, 2).throw(128).end();
        assert_eq!(
            code.bytes,
            [0x1f, 0x40, 1, 0, 0x80, 1, 2, 0x08, 0x80, 1, 0x0b]
        );
    }

    #[test]
    fn the_exception_tag_section_precedes_globals() {
        let mut module = Module::default();
        assert_eq!(module.exception_tag(vec![ValType::I32]), 0);
        module.global(ValType::I32);
        assert_eq!(
            module.encode(),
            [
                0, 0x61, 0x73, 0x6d, 1, 0, 0, 0, // header
                1, 9, 1, 0x4e, 1, 0x4f, 0, 0x60, 1, 0x7f, 0, // type
                2, 1, 0, 3, 1, 0, // imports, functions
                13, 3, 1, 0, 0, // one tag of type zero
                6, 6, 1, 0x7f, 1, 0x41, 0, 0x0b, // one global
                7, 1, 0, 12, 1, 1, 10, 1, 0, 11, 3, 1, 1, 0,
            ]
        );
    }

    #[test]
    fn the_name_section_numbers_functions_as_the_format_does_with_imports_first() {
        let mut module = Module::default();
        let defined = module.declare();
        let imported = module.declare();
        let signature = module.func_type(Vec::new(), Vec::new());
        module.define(
            defined,
            Function {
                ty: signature,
                locals: Vec::new(),
                code: Code::default(),
            },
        );
        module.define_import(
            imported,
            FunctionImport {
                module: "env".to_string(),
                name: "host".to_string(),
                ty: signature,
            },
        );
        module.name_function(defined, "a.F".to_string());
        module.name_function(imported, "h".to_string());
        let bytes = module.encode();
        let names = [
            0, 16, 4, b'n', b'a', b'm', b'e', 1, 9, 2, 0, 1, b'h', 1, 3, b'a', b'.', b'F',
        ];
        assert!(bytes.ends_with(&names), "{bytes:?}");
    }

    #[test]
    fn physical_function_type_is_available_only_after_definition() {
        let mut module = Module::default();
        let constructor = module.declare();
        let signature = module.func_type(vec![ValType::I32], Vec::new());
        assert_eq!(module.defined_function_type(constructor), None);
        module.define(
            constructor,
            Function {
                ty: signature,
                locals: Vec::new(),
                code: Code::default(),
            },
        );
        assert_eq!(module.defined_function_type(constructor), Some(signature));
        assert_eq!(module.defined_function_type(constructor + 1), None);
    }

    #[test]
    fn leb128_matches_the_specification_examples() {
        let mut out = Vec::new();
        uleb(&mut out, 624_485);
        assert_eq!(out, [0xe5, 0x8e, 0x26]);
        out.clear();
        sleb(&mut out, -123_456);
        assert_eq!(out, [0xc0, 0xbb, 0x78]);
        out.clear();
        sleb(&mut out, 64);
        assert_eq!(out, [0xc0, 0x00]);
        out.clear();
        sleb(&mut out, -64);
        assert_eq!(out, [0x40]);
    }

    #[test]
    fn an_empty_module_is_the_header_and_its_fixed_sections() {
        let bytes = Module::default().encode();
        assert_eq!(
            bytes,
            [
                0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, // header
                0x01, 0x03, 0x01, 0x4e, 0x00, // one empty recursion group
                0x02, 0x01, 0x00, // no imports
                0x03, 0x01, 0x00, // no functions
                0x07, 0x01, 0x00, // no exports
                0x0c, 0x01, 0x01, // one data segment
                0x0a, 0x01, 0x00, // no code
                0x0b, 0x03, 0x01, 0x01, 0x00, // an empty passive segment
            ]
        );
    }

    #[test]
    fn locals_of_one_type_are_declared_as_one_run() {
        let mut module = Module::default();
        let ty = module.func_type(Vec::new(), Vec::new());
        let index = module.declare();
        module.define(
            index,
            Function {
                ty,
                locals: vec![ValType::I32, ValType::I32, ValType::I64],
                code: Code::default(),
            },
        );
        let bytes = module.encode();
        let code = [0x0a, 0x08, 0x01, 0x06, 0x02, 0x02, 0x7f, 0x01, 0x7e, 0x0b];
        assert!(
            bytes.windows(code.len()).any(|window| window == code),
            "{bytes:02x?}"
        );
    }

    #[test]
    fn code_entries_keep_distinct_local_declarations() {
        let mut module = Module::default();
        let ty = module.func_type(Vec::new(), Vec::new());
        for locals in [vec![ValType::I32, ValType::I32, ValType::I64], Vec::new()] {
            let index = module.declare();
            module.define(
                index,
                Function {
                    ty,
                    locals,
                    code: Code::default(),
                },
            );
        }
        let bytes = module.encode();
        let code = [
            0x0a, 0x0b, 0x02, 0x06, 0x02, 0x02, 0x7f, 0x01, 0x7e, 0x0b, 0x02, 0x00, 0x0b,
        ];
        assert!(
            bytes.windows(code.len()).any(|window| window == code),
            "{bytes:02x?}"
        );
    }

    #[test]
    fn late_imports_relocate_function_calls_and_global_references() {
        let mut module = Module::default();
        let ty = module.func_type(Vec::new(), Vec::new());
        let local = module.declare();
        let host = module.declare();
        let mut code = Code::default();
        code.call(local).call(host);
        module.define(
            local,
            Function {
                ty,
                locals: vec![ValType::I32],
                code,
            },
        );
        module.define_import(
            host,
            FunctionImport {
                module: "h".to_owned(),
                name: "f".to_owned(),
                ty,
            },
        );
        let mut init = Code::default();
        init.ref_func(local);
        module.reference_function(local);
        module.constant_global(ValType::reference(ty), init);
        let expected = [
            0, 0x61, 0x73, 0x6d, 1, 0, 0, 0, // header
            1, 8, 1, 0x4e, 1, 0x4f, 0, 0x60, 0, 0, // type
            2, 7, 1, 1, b'h', 1, b'f', 0, 0, // imports
            3, 2, 1, 0, // functions
            6, 11, 1, 0x64, 0, 0, 0xd2, 0x81, 0x80, 0x80, 0x80, 0, 0x0b, // global
            7, 1, 0, 9, 5, 1, 3, 0, 1, 1, 12, 1, 1, // exports, elements and data count
            10, 18, 1, 16, 1, 1, 0x7f, // code and locals
            0x10, 0x81, 0x80, 0x80, 0x80, 0, // local function moved to index one
            0x10, 0x80, 0x80, 0x80, 0x80, 0, 0x0b, // import moved to index zero
            11, 3, 1, 1, 0,
        ];
        assert_eq!(module.encode(), expected);
        assert_eq!(module.encode(), expected);
    }
}
