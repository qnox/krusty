//! What the records of an LLVM module mean: its types, global values, constants and the straight-line
//! function bodies that only call and return. Anything else in a function body is reported against
//! the function, so a helper this decoder does not know is an error that names it and never a wrong
//! translation.

use super::bitstream::{parse, BitcodeError, Block, Record};
use std::fmt;

const IDENTIFICATION_BLOCK: u32 = 13;
const MODULE_BLOCK: u32 = 8;
const CONSTANTS_BLOCK: u32 = 11;
const FUNCTION_BLOCK: u32 = 12;
const TYPE_BLOCK: u32 = 17;
const PARAMATTR_BLOCK: u32 = 9;
const PARAMATTR_GROUP_BLOCK: u32 = 10;
const STRTAB_BLOCK: u32 = 23;

const MODULE_CODE_VERSION: u32 = 1;
const MODULE_CODE_GLOBALVAR: u32 = 7;
const MODULE_CODE_FUNCTION: u32 = 8;
/// The operand of a function record that names its attribute list, 1-based, 0 for none.
const FUNCTION_PARAMATTR_OPERAND: usize = 6;
/// `PARAMATTR_CODE_ENTRY`: the groups an attribute list holds.
const PARAMATTR_CODE_ENTRY: u32 = 2;
/// `PARAMATTR_GRP_CODE_ENTRY`: a group's id, the position it applies to, then its attributes.
const PARAMATTR_GRP_CODE_ENTRY: u32 = 3;

/// The attributes whose presence changes how a call is made on a C target: where an argument
/// travels or how it is extended. A helper carrying one is refused rather than translated as if
/// the value were passed plainly. `(LLVM attribute kind, name)`.
const CALLING_CONVENTION_ATTRIBUTES: &[(u64, &str)] = &[
    (3, "byval"),
    (5, "inreg"),
    (8, "nest"),
    (24, "signext"),
    (29, "sret"),
    (34, "zeroext"),
    (38, "inalloca"),
    (65, "preallocated"),
    (69, "byref"),
];
const STRTAB_BLOB: u32 = 1;

const TYPE_CODE_VOID: u32 = 2;
const TYPE_CODE_FLOAT: u32 = 3;
const TYPE_CODE_DOUBLE: u32 = 4;
const TYPE_CODE_INTEGER: u32 = 7;
const TYPE_CODE_ARRAY: u32 = 11;
const TYPE_CODE_STRUCT_ANON: u32 = 18;
const TYPE_CODE_STRUCT_NAME: u32 = 19;
const TYPE_CODE_STRUCT_NAMED: u32 = 20;
const TYPE_CODE_FUNCTION: u32 = 21;
const TYPE_CODE_OPAQUE_POINTER: u32 = 25;

const CST_CODE_SETTYPE: u32 = 1;
const CST_CODE_NULL: u32 = 2;
const CST_CODE_UNDEF: u32 = 3;
const CST_CODE_INTEGER: u32 = 4;
const CST_CODE_POISON: u32 = 26;
/// `CST_CODE_INLINEASM`: function type, flags, asm string and constraint string. Older encodings
/// of it (18, 23, 28) stay unread.
const CST_CODE_INLINEASM: u32 = 30;

const FUNC_CODE_DECLAREBLOCKS: u32 = 1;
const FUNC_CODE_INST_BINOP: u32 = 2;
const FUNC_CODE_INST_CAST: u32 = 3;
const FUNC_CODE_INST_RET: u32 = 10;
const FUNC_CODE_INST_LOAD: u32 = 20;
const FUNC_CODE_INST_VSELECT: u32 = 29;
const FUNC_CODE_INST_CMP2: u32 = 28;
const FUNC_CODE_INST_GEP: u32 = 43;
const FUNC_CODE_INST_STORE: u32 = 44;
const FUNC_CODE_DEBUG_LOC_AGAIN: u32 = 33;
const FUNC_CODE_INST_CALL: u32 = 34;
const FUNC_CODE_DEBUG_LOC: u32 = 35;

/// A call record's calling-convention word: the convention in bits 1 to 10, and flags above it.
const CALL_CCONV_SHIFT: u32 = 1;
const CALL_CCONV_MASK: u64 = 0x3ff;
const CALL_EXPLICIT_TYPE: u64 = 1 << 15;
const CALL_FMF: u64 = 1 << 17;
/// `CallingConv::C`, the only convention a plain helper uses.
const C_CALLING_CONVENTION: u64 = 0;

/// Why a module was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModuleError {
    /// The bytes are not a bitstream.
    Bitstream(BitcodeError),
    /// A module record or block that this decoder cannot read, or one that contradicts another.
    Unsupported(String),
}

impl fmt::Display for ModuleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bitstream(error) => error.fmt(f),
            Self::Unsupported(what) => write!(f, "unsupported LLVM module: {what}"),
        }
    }
}

impl std::error::Error for ModuleError {}

impl From<BitcodeError> for ModuleError {
    fn from(error: BitcodeError) -> Self {
        Self::Bitstream(error)
    }
}

fn unsupported<T>(what: impl Into<String>) -> Result<T, ModuleError> {
    Err(ModuleError::Unsupported(what.into()))
}

/// An index into [`Module::types`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TypeId(pub u32);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    Void,
    Integer(u32),
    Float,
    Double,
    /// A pointer in any address space; LLVM 17 and later have no other kind.
    Pointer,
    Array {
        length: u64,
        element: TypeId,
    },
    Struct {
        packed: bool,
        fields: Vec<TypeId>,
    },
    Function {
        vararg: bool,
        result: TypeId,
        parameters: Vec<TypeId>,
    },
    /// A type this decoder has no use for (labels, metadata, vectors, and the like).
    Other(u32),
}

/// An index into the value numbering of a module: global values first, then module constants, then
/// a function's arguments, constants and results.
pub type ValueId = u32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConstantValue {
    /// A zero of the type; `ptr null` included.
    Null,
    Undefined,
    Integer(i64),
    /// Inline assembly: what a call to it executes is its string, read together with the
    /// constraints that bind its operands.
    InlineAsm {
        function_type: TypeId,
        asm: String,
        constraints: String,
    },
    /// A constant of a kind this decoder does not read (a string, an aggregate, an expression):
    /// it keeps its place in the value numbering, and a body that uses it is the error.
    Unsupported(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValueKind {
    /// Index into [`Module::globals`].
    Global(usize),
    /// Index into [`Module::functions`].
    Function(usize),
    Constant(ConstantValue),
    Argument(usize),
    /// The result of the instruction at this index of the body.
    Instruction(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Value {
    pub ty: TypeId,
    pub kind: ValueKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Global {
    pub name: String,
    pub is_constant: bool,
    /// The value the global starts as, when it has one.
    pub initializer: Option<ValueId>,
}

/// A binary operation of the function block's BINOP record, in LLVM's numbering of the operation
/// (the floating-point forms share the numbers of the integer ones they parallel).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    UDiv,
    SDiv,
    URem,
    SRem,
    Shl,
    LShr,
    AShr,
    And,
    Or,
    Xor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CastOp {
    Trunc,
    ZExt,
    SExt,
    FpToUi,
    FpToSi,
    UiToFp,
    SiToFp,
    FpTrunc,
    FpExt,
    PtrToInt,
    IntToPtr,
    Bitcast,
}

/// The predicate of a comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Predicate {
    /// Integer predicates.
    Eq,
    Ne,
    Ugt,
    Uge,
    Ult,
    Ule,
    Sgt,
    Sge,
    Slt,
    Sle,
    /// Ordered or unordered floating-point predicates, by LLVM's names.
    FOeq,
    FOgt,
    FOge,
    FOlt,
    FOle,
    FOne,
    FOrd,
    FUno,
    FUeq,
    FUgt,
    FUge,
    FUlt,
    FUle,
    FUne,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Instruction {
    Call {
        callee: ValueId,
        function_type: TypeId,
        arguments: Vec<ValueId>,
        /// The value of the call, absent for a void one.
        result: Option<ValueId>,
    },
    Return(Option<ValueId>),
    Binary {
        op: BinaryOp,
        left: ValueId,
        right: ValueId,
        result: ValueId,
    },
    Cast {
        op: CastOp,
        value: ValueId,
        to: TypeId,
        result: ValueId,
    },
    Compare {
        predicate: Predicate,
        left: ValueId,
        right: ValueId,
        result: ValueId,
    },
    Select {
        condition: ValueId,
        if_true: ValueId,
        if_false: ValueId,
        result: ValueId,
    },
    GetElementPtr {
        source_type: TypeId,
        base: ValueId,
        indices: Vec<ValueId>,
        result: ValueId,
    },
    Load {
        ty: TypeId,
        pointer: ValueId,
        result: ValueId,
        /// The access must happen exactly as written.
        volatile: bool,
    },
    Store {
        pointer: ValueId,
        value: ValueId,
        /// The access must happen exactly as written.
        volatile: bool,
    },
}

/// A function body: values by id, then instructions in order. Only straight-line bodies are read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Body {
    /// The values of the module followed by this body's, indexed by [`ValueId`].
    pub values: Vec<Value>,
    pub instructions: Vec<Instruction>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Function {
    pub name: String,
    pub function_type: TypeId,
    /// `Err` holds why a body this decoder cannot read is unreadable; a declaration has `Ok(None)`.
    pub body: Result<Option<Body>, String>,
    pub calling_convention: u64,
}

/// A decoded LLVM module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Module {
    pub types: Vec<Type>,
    pub globals: Vec<Global>,
    pub functions: Vec<Function>,
    /// The values of the module level: globals, functions, then constants.
    pub values: Vec<Value>,
}

impl Module {
    pub fn parse(bytes: &[u8]) -> Result<Self, ModuleError> {
        let blocks = parse(bytes)?;
        let module = blocks
            .iter()
            .find(|block| block.id == MODULE_BLOCK)
            .ok_or_else(|| ModuleError::Unsupported("no module block".into()))?;
        if blocks.iter().all(|block| block.id != IDENTIFICATION_BLOCK) {
            return unsupported("no identification block");
        }
        let strtab = blocks
            .iter()
            .find(|block| block.id == STRTAB_BLOCK)
            .and_then(|block| block.records().find(|record| record.code == STRTAB_BLOB))
            .and_then(|record| record.blob.clone())
            .ok_or_else(|| ModuleError::Unsupported("no string table".into()))?;
        Decoder::new(strtab).module(module)
    }

    pub fn type_of(&self, id: TypeId) -> &Type {
        &self.types[id.0 as usize]
    }

    /// Every global that is initialized to a function, with that function: how a stub-mode cinterop
    /// library names its helpers (`knifunptr_…` points at the wrapper a call reaches).
    pub fn function_globals(&self) -> impl Iterator<Item = (&str, &Function)> + '_ {
        self.globals.iter().filter_map(|global| {
            let value = self.values.get(global.initializer? as usize)?;
            match value.kind {
                ValueKind::Function(index) => {
                    Some((global.name.as_str(), self.functions.get(index)?))
                }
                _ => None,
            }
        })
    }

    /// The function with this name, defined or only declared.
    pub fn function(&self, name: &str) -> Option<&Function> {
        self.functions.iter().find(|function| function.name == name)
    }

    /// The function a global's initializer names: the form a stub-mode `@CCall` id resolves through.
    pub fn function_initializing(&self, global: &str) -> Option<&Function> {
        let global = self
            .globals
            .iter()
            .find(|candidate| candidate.name == global)?;
        match self.values.get(global.initializer? as usize)?.kind {
            ValueKind::Function(index) => self.functions.get(index),
            _ => None,
        }
    }
}

struct Decoder {
    strtab: Vec<u8>,
    types: Vec<Type>,
    globals: Vec<Global>,
    functions: Vec<(Function, bool)>,
    /// Why each function's attribute list refuses it, parallel to `functions`.
    function_refusals: Vec<Option<String>>,
    /// For each attribute list, 0-based: the attribute that changes the calling convention, or why
    /// the list cannot be read.
    attribute_lists: Vec<Result<Option<&'static str>, String>>,
    values: Vec<Value>,
}

impl Decoder {
    fn new(strtab: Vec<u8>) -> Self {
        Self {
            strtab,
            types: Vec::new(),
            globals: Vec::new(),
            functions: Vec::new(),
            function_refusals: Vec::new(),
            attribute_lists: Vec::new(),
            values: Vec::new(),
        }
    }

    /// Read the attribute groups and lists, which stand ahead of the function records.
    fn attributes(&mut self, module: &Block) {
        let mut groups = std::collections::HashMap::new();
        for block in module
            .blocks()
            .filter(|block| block.id == PARAMATTR_GROUP_BLOCK)
        {
            for record in block
                .records()
                .filter(|r| r.code == PARAMATTR_GRP_CODE_ENTRY)
            {
                if let Some(&group) = record.operands.first() {
                    groups.insert(group, group_attribute(&record.operands));
                }
            }
        }
        for block in module.blocks().filter(|block| block.id == PARAMATTR_BLOCK) {
            for record in block.records().filter(|r| r.code == PARAMATTR_CODE_ENTRY) {
                let mut changing = Ok(None);
                for group in &record.operands {
                    match groups.get(group) {
                        Some(Ok(Some(name))) if changing == Ok(None) => changing = Ok(Some(*name)),
                        Some(Err(why)) if changing == Ok(None) => changing = Err(why.clone()),
                        None if changing == Ok(None) => {
                            changing = Err("an attribute group it does not define".into());
                        }
                        _ => {}
                    }
                }
                self.attribute_lists.push(changing);
            }
        }
    }

    /// Why the attribute list `id` (1-based, 0 for none) refuses a function or a call.
    fn attribute_refusal(&self, id: u64) -> Option<String> {
        let list = usize::try_from(id.checked_sub(1)?).ok()?;
        match self.attribute_lists.get(list) {
            Some(Ok(None)) => None,
            Some(Ok(Some(name))) => Some(format!(
                "it passes or returns a value with the `{name}` attribute, which changes the calling convention"
            )),
            Some(Err(why)) => Some(format!("its attributes cannot be read ({why})")),
            None => Some("it names an attribute list the module does not hold".into()),
        }
    }

    fn module(mut self, module: &Block) -> Result<Module, ModuleError> {
        let version = module
            .records()
            .find(|record| record.code == MODULE_CODE_VERSION)
            .and_then(|record| record.operands.first().copied());
        if version != Some(2) {
            return unsupported(format!("module version {version:?} (only 2 is read)"));
        }
        let mut initializers = Vec::new();
        for block in module.blocks().filter(|block| block.id == TYPE_BLOCK) {
            self.types(block)?;
        }
        self.attributes(module);
        for record in module.records() {
            match record.code {
                MODULE_CODE_GLOBALVAR => initializers.push(self.global(record)?),
                MODULE_CODE_FUNCTION => self.function(record)?,
                _ => {}
            }
        }
        for block in module.blocks().filter(|block| block.id == CONSTANTS_BLOCK) {
            let constants = self.constants(block)?;
            self.values.extend(constants);
        }
        for (global, initializer) in self.globals.iter_mut().zip(initializers) {
            global.initializer = initializer;
        }
        let mut bodies = module.blocks().filter(|block| block.id == FUNCTION_BLOCK);
        let mut functions = Vec::new();
        let refusals = std::mem::take(&mut self.function_refusals);
        for ((mut function, defined), refusal) in std::mem::take(&mut self.functions)
            .into_iter()
            .zip(refusals)
        {
            if let (true, Some(why)) = (defined, refusal) {
                // A body is still one block of the stream for each defined function.
                bodies.next();
                function.body = Err(why);
            } else if defined {
                let block = bodies
                    .next()
                    .ok_or_else(|| ModuleError::Unsupported("a function without a body".into()))?;
                function.body = self.body(&function, block).map(Some);
            }
            functions.push(function);
        }
        Ok(Module {
            types: self.types,
            globals: self.globals,
            functions,
            values: self.values,
        })
    }

    fn types(&mut self, block: &Block) -> Result<(), ModuleError> {
        for record in block.records() {
            let op = |index: usize| -> Result<u64, ModuleError> {
                record
                    .operands
                    .get(index)
                    .copied()
                    .ok_or_else(|| ModuleError::Unsupported("a short type record".into()))
            };
            let ty = match record.code {
                1 | TYPE_CODE_STRUCT_NAME => continue,
                TYPE_CODE_VOID => Type::Void,
                TYPE_CODE_FLOAT => Type::Float,
                TYPE_CODE_DOUBLE => Type::Double,
                TYPE_CODE_INTEGER => Type::Integer(op(0)? as u32),
                TYPE_CODE_OPAQUE_POINTER => Type::Pointer,
                TYPE_CODE_ARRAY => Type::Array {
                    length: op(0)?,
                    element: TypeId(op(1)? as u32),
                },
                TYPE_CODE_STRUCT_ANON | TYPE_CODE_STRUCT_NAMED => Type::Struct {
                    packed: op(0)? != 0,
                    fields: record.operands[1..]
                        .iter()
                        .map(|field| TypeId(*field as u32))
                        .collect(),
                },
                TYPE_CODE_FUNCTION => Type::Function {
                    vararg: op(0)? != 0,
                    result: TypeId(op(1)? as u32),
                    parameters: record.operands[2..]
                        .iter()
                        .map(|parameter| TypeId(*parameter as u32))
                        .collect(),
                },
                other => Type::Other(other),
            };
            self.types.push(ty);
        }
        Ok(())
    }

    fn name(&self, record: &Record) -> Result<String, ModuleError> {
        let (Some(&offset), Some(&size)) = (record.operands.first(), record.operands.get(1)) else {
            return unsupported("a global value record without a name");
        };
        let bytes = usize::try_from(offset)
            .ok()
            .and_then(|start| Some(start..start.checked_add(usize::try_from(size).ok()?)?))
            .and_then(|range| self.strtab.get(range))
            .ok_or_else(|| ModuleError::Unsupported("a name outside the string table".into()))?;
        String::from_utf8(bytes.to_vec())
            .map_err(|_| ModuleError::Unsupported("a name that is not UTF-8".into()))
    }

    /// A global variable; answers the value id of its initializer.
    fn global(&mut self, record: &Record) -> Result<Option<ValueId>, ModuleError> {
        let name = self.name(record)?;
        let flags = record.operands.get(3).copied().unwrap_or(0);
        let initializer = record.operands.get(4).copied().unwrap_or(0);
        let ty = record
            .operands
            .get(2)
            .copied()
            .ok_or_else(|| ModuleError::Unsupported("a short global variable record".into()))?;
        self.values.push(Value {
            ty: TypeId(ty as u32),
            kind: ValueKind::Global(self.globals.len()),
        });
        self.globals.push(Global {
            name,
            is_constant: flags & 1 != 0,
            initializer: None,
        });
        Ok((initializer != 0).then(|| (initializer - 1) as ValueId))
    }

    fn function(&mut self, record: &Record) -> Result<(), ModuleError> {
        let name = self.name(record)?;
        let operand = |index: usize| record.operands.get(index).copied();
        let (Some(ty), Some(calling_convention), Some(is_prototype)) =
            (operand(2), operand(3), operand(4))
        else {
            return unsupported("a short function record");
        };
        self.function_refusals
            .push(operand(FUNCTION_PARAMATTR_OPERAND).and_then(|id| self.attribute_refusal(id)));
        self.values.push(Value {
            ty: TypeId(ty as u32),
            kind: ValueKind::Function(self.functions.len()),
        });
        self.functions.push((
            Function {
                name,
                function_type: TypeId(ty as u32),
                body: Ok(None),
                calling_convention,
            },
            is_prototype == 0,
        ));
        Ok(())
    }

    fn constants(&self, block: &Block) -> Result<Vec<Value>, ModuleError> {
        let mut values = Vec::new();
        let mut ty = None;
        for record in block.records() {
            let constant = match record.code {
                CST_CODE_SETTYPE => {
                    ty = record.operands.first().map(|ty| TypeId(*ty as u32));
                    continue;
                }
                CST_CODE_NULL => ConstantValue::Null,
                CST_CODE_UNDEF | CST_CODE_POISON => ConstantValue::Undefined,
                CST_CODE_INTEGER => {
                    let encoded = record.operands.first().copied().unwrap_or(0);
                    // Sign in the low bit, magnitude above it; a negative zero is the minimum.
                    let magnitude = (encoded >> 1) as i64;
                    ConstantValue::Integer(match (encoded & 1, magnitude) {
                        (1, 0) => i64::MIN,
                        (1, _) => -magnitude,
                        _ => magnitude,
                    })
                }
                CST_CODE_INLINEASM => inline_asm(&record.operands)?,
                other => ConstantValue::Unsupported(other),
            };
            let Some(ty) = ty else {
                return unsupported("a constant before its type");
            };
            values.push(Value {
                ty,
                kind: ValueKind::Constant(constant),
            });
        }
        Ok(values)
    }

    /// The straight-line body of `function`, or why it cannot be read.
    fn body(&self, function: &Function, block: &Block) -> Result<Body, String> {
        let Type::Function { parameters, .. } = &self.types[function.function_type.0 as usize]
        else {
            return Err("its type is not a function type".into());
        };
        let mut values = self.values.clone();
        for (index, parameter) in parameters.iter().enumerate() {
            values.push(Value {
                ty: *parameter,
                kind: ValueKind::Argument(index),
            });
        }
        for constants in block.blocks().filter(|block| block.id == CONSTANTS_BLOCK) {
            values.extend(
                self.constants(constants)
                    .map_err(|error| error.to_string())?,
            );
        }
        let mut instructions = Vec::new();
        let mut blocks = None;
        for record in block.records() {
            match record.code {
                FUNC_CODE_DECLAREBLOCKS => blocks = record.operands.first().copied(),
                FUNC_CODE_DEBUG_LOC | FUNC_CODE_DEBUG_LOC_AGAIN => {}
                FUNC_CODE_INST_RET => {
                    let value = match record.operands.first() {
                        Some(&relative) => Some(self.operand(&values, relative)?),
                        None => None,
                    };
                    instructions.push(Instruction::Return(value));
                }
                FUNC_CODE_INST_CALL => {
                    let mut call = self.call(&values, record)?;
                    if let Some(ty) = self.call_result(&call)? {
                        let id = push_result(&mut values, ty, instructions.len());
                        if let Instruction::Call { result, .. } = &mut call {
                            *result = Some(id);
                        }
                    }
                    instructions.push(call);
                }
                FUNC_CODE_INST_BINOP => {
                    let (left, right, op) = {
                        let operands = &record.operands;
                        let word = |index: usize| {
                            operands
                                .get(index)
                                .copied()
                                .ok_or_else(|| "a short binary operation record".to_string())
                        };
                        let left = self.operand(&values, word(0)?)?;
                        let right = self.operand(&values, word(1)?)?;
                        let floating = self.is_floating(values[left as usize].ty);
                        (left, right, binary_op(word(2)?, floating)?)
                    };
                    let ty = values[left as usize].ty;
                    let result = push_result(&mut values, ty, instructions.len());
                    instructions.push(Instruction::Binary {
                        op,
                        left,
                        right,
                        result,
                    });
                }
                FUNC_CODE_INST_CAST => {
                    let word = |index: usize| {
                        record
                            .operands
                            .get(index)
                            .copied()
                            .ok_or_else(|| "a short cast record".to_string())
                    };
                    let value = self.operand(&values, word(0)?)?;
                    let to = TypeId(word(1)? as u32);
                    let op = cast_op(word(2)?)?;
                    let result = push_result(&mut values, to, instructions.len());
                    instructions.push(Instruction::Cast {
                        op,
                        value,
                        to,
                        result,
                    });
                }
                FUNC_CODE_INST_CMP2 => {
                    let word = |index: usize| {
                        record
                            .operands
                            .get(index)
                            .copied()
                            .ok_or_else(|| "a short comparison record".to_string())
                    };
                    let left = self.operand(&values, word(0)?)?;
                    let right = self.operand(&values, word(1)?)?;
                    let predicate = predicate(word(2)?)?;
                    let Some(boolean) = self.types.iter().position(|ty| *ty == Type::Integer(1))
                    else {
                        return Err("it compares, but the module has no i1 type".into());
                    };
                    let result =
                        push_result(&mut values, TypeId(boolean as u32), instructions.len());
                    instructions.push(Instruction::Compare {
                        predicate,
                        left,
                        right,
                        result,
                    });
                }
                FUNC_CODE_INST_VSELECT => {
                    let word = |index: usize| {
                        record
                            .operands
                            .get(index)
                            .copied()
                            .ok_or_else(|| "a short select record".to_string())
                    };
                    let if_true = self.operand(&values, word(0)?)?;
                    let if_false = self.operand(&values, word(1)?)?;
                    let condition = self.operand(&values, word(2)?)?;
                    let ty = values[if_true as usize].ty;
                    let result = push_result(&mut values, ty, instructions.len());
                    instructions.push(Instruction::Select {
                        condition,
                        if_true,
                        if_false,
                        result,
                    });
                }
                FUNC_CODE_INST_GEP => {
                    let word = |index: usize| {
                        record
                            .operands
                            .get(index)
                            .copied()
                            .ok_or_else(|| "a short getelementptr record".to_string())
                    };
                    let source_type = TypeId(word(1)? as u32);
                    let base = self.operand(&values, word(2)?)?;
                    let indices = (3..record.operands.len())
                        .map(|index| self.operand(&values, word(index)?))
                        .collect::<Result<Vec<_>, _>>()?;
                    let ty = values[base as usize].ty;
                    let result = push_result(&mut values, ty, instructions.len());
                    instructions.push(Instruction::GetElementPtr {
                        source_type,
                        base,
                        indices,
                        result,
                    });
                }
                FUNC_CODE_INST_LOAD => {
                    let word = |index: usize| {
                        record
                            .operands
                            .get(index)
                            .copied()
                            .ok_or_else(|| "a short load record".to_string())
                    };
                    let pointer = self.operand(&values, word(0)?)?;
                    let ty = TypeId(word(1)? as u32);
                    // `[pointer, type, alignment, volatile]`.
                    let volatile = word(3)? != 0;
                    let result = push_result(&mut values, ty, instructions.len());
                    instructions.push(Instruction::Load {
                        ty,
                        pointer,
                        result,
                        volatile,
                    });
                }
                FUNC_CODE_INST_STORE => {
                    let word = |index: usize| {
                        record
                            .operands
                            .get(index)
                            .copied()
                            .ok_or_else(|| "a short store record".to_string())
                    };
                    let pointer = self.operand(&values, word(0)?)?;
                    let value = self.operand(&values, word(1)?)?;
                    // `[pointer, value, alignment, volatile]`.
                    let volatile = word(3)? != 0;
                    instructions.push(Instruction::Store {
                        pointer,
                        value,
                        volatile,
                    });
                }
                other => {
                    return Err(format!(
                        "its {} is not supported yet",
                        instruction_name(other)
                    ));
                }
            }
        }
        if blocks != Some(1) {
            return Err(format!("it has {blocks:?} basic blocks (only one is read)"));
        }
        Ok(Body {
            values,
            instructions,
        })
    }

    fn is_floating(&self, ty: TypeId) -> bool {
        matches!(self.types[ty.0 as usize], Type::Float | Type::Double)
    }

    /// The value a relative operand names. A forward reference carries no meaning in a
    /// straight-line body, so it is refused.
    fn operand(&self, values: &[Value], relative: u64) -> Result<ValueId, String> {
        let next = values.len() as u32;
        let id = next.wrapping_sub(relative as u32);
        if id >= next {
            return Err("it uses a value before it is defined".into());
        }
        Ok(id)
    }

    fn call(&self, values: &[Value], record: &Record) -> Result<Instruction, String> {
        let operands = &record.operands;
        let word = |index: usize| {
            operands
                .get(index)
                .copied()
                .ok_or_else(|| "a short call record".to_string())
        };
        if let Some(why) = self.attribute_refusal(word(0)?) {
            return Err(why);
        }
        let flags = word(1)?;
        if (flags >> CALL_CCONV_SHIFT) & CALL_CCONV_MASK != C_CALLING_CONVENTION {
            return Err("it calls with a calling convention other than C".into());
        }
        if flags & CALL_EXPLICIT_TYPE == 0 {
            return Err("it calls without an explicit function type".into());
        }
        let mut at = 2;
        if flags & CALL_FMF != 0 {
            at += 1;
        }
        let function_type = TypeId(word(at)? as u32);
        let callee = self.operand(values, word(at + 1)?)?;
        let Type::Function {
            vararg, parameters, ..
        } = &self.types[function_type.0 as usize]
        else {
            return Err("it calls through a type that is not a function type".into());
        };
        if *vararg {
            return Err("it calls a variadic function".into());
        }
        let arguments = (0..parameters.len())
            .map(|index| self.operand(values, word(at + 2 + index)?))
            .collect::<Result<Vec<_>, _>>()?;
        if operands.len() != at + 2 + parameters.len() {
            return Err("a call with operands its type does not take".into());
        }
        Ok(Instruction::Call {
            callee,
            function_type,
            arguments,
            result: None,
        })
    }

    /// The type of the value a call yields, `None` for a void call.
    fn call_result(&self, call: &Instruction) -> Result<Option<TypeId>, String> {
        let Instruction::Call { function_type, .. } = call else {
            return Ok(None);
        };
        let Type::Function { result, .. } = &self.types[function_type.0 as usize] else {
            return Err("a call through a type that is not a function type".into());
        };
        Ok((self.types[result.0 as usize] != Type::Void).then_some(*result))
    }
}

/// The attribute of a group record that changes the calling convention, or why the group cannot
/// be read. The record is the group id, the position it applies to, then each attribute: an enum
/// attribute `0, kind`, an integer one `1, kind, value`, a string one `3, key, 0` or
/// `4, key, 0, value, 0`, a type one `5, kind` or `6, kind, type`, a constant-range one
/// `7, kind, bit width, lower, upper` (the bounds of a width over 64 bits are a packed pair of word
/// counts, then those words of the lower bound and of the upper bound).
fn group_attribute(operands: &[u64]) -> Result<Option<&'static str>, String> {
    let mut at = 2;
    let mut found = None;
    while at < operands.len() {
        let kind = match operands[at] {
            0 | 5 => {
                at += 2;
                operands.get(at - 1)
            }
            1 | 6 => {
                at += 3;
                operands.get(at - 2)
            }
            3 | 4 => {
                let strings = if operands[at] == 3 { 1 } else { 2 };
                at += 1;
                for _ in 0..strings {
                    let end = operands[at.min(operands.len())..]
                        .iter()
                        .position(|&character| character == 0)
                        .ok_or("a string attribute without its end")?;
                    at += end + 1;
                }
                None
            }
            7 => {
                let width = *operands
                    .get(at + 2)
                    .ok_or("a constant range attribute without its bit width")?;
                let kind = operands.get(at + 1);
                at += if width > 64 {
                    let words = *operands
                        .get(at + 3)
                        .ok_or("a constant range attribute without its word counts")?;
                    4 + (words & 0xffff_ffff) as usize + (words >> 32) as usize
                } else {
                    5
                };
                kind
            }
            other => return Err(format!("an attribute record of kind {other}")),
        };
        if at > operands.len() {
            return Err("a short attribute record".into());
        }
        if let Some(kind) = kind {
            if found.is_none() {
                found = CALLING_CONVENTION_ATTRIBUTES
                    .iter()
                    .find(|(id, _)| id == kind)
                    .map(|(_, name)| *name);
            }
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests;

/// Whether the module's string table mentions any of `names`, from the container alone: the cheap
/// question that decides whether the module is worth decoding at all.
pub fn mentions_any(
    bytes: &[u8],
    names: &std::collections::HashSet<String>,
) -> Result<bool, ModuleError> {
    let blocks = parse(bytes)?;
    let strtab = blocks
        .iter()
        .find(|block| block.id == STRTAB_BLOCK)
        .and_then(|block| block.records().find(|record| record.code == STRTAB_BLOB))
        .and_then(|record| record.blob.as_deref())
        .ok_or_else(|| ModuleError::Unsupported("no string table".into()))?;
    Ok(names.iter().any(|name| {
        let name = name.as_bytes();
        !name.is_empty() && strtab.windows(name.len()).any(|window| window == name)
    }))
}

/// `[function type, flags, asm length, asm bytes…, constraints length, constraint bytes…]`.
fn inline_asm(operands: &[u64]) -> Result<ConstantValue, ModuleError> {
    let short = || ModuleError::Unsupported("a short inline assembly record".into());
    let text = |at: usize| -> Result<(String, usize), ModuleError> {
        let length = *operands.get(at).ok_or_else(short)? as usize;
        let bytes = operands.get(at + 1..at + 1 + length).ok_or_else(short)?;
        let bytes = bytes.iter().map(|byte| *byte as u8).collect::<Vec<_>>();
        let text = String::from_utf8(bytes)
            .map_err(|_| ModuleError::Unsupported("inline assembly that is not UTF-8".into()))?;
        Ok((text, at + 1 + length))
    };
    let function_type = TypeId(*operands.first().ok_or_else(short)? as u32);
    let (asm, next) = text(2)?;
    let (constraints, _) = text(next)?;
    Ok(ConstantValue::InlineAsm {
        function_type,
        asm,
        constraints,
    })
}

fn push_result(values: &mut Vec<Value>, ty: TypeId, instruction: usize) -> ValueId {
    values.push(Value {
        ty,
        kind: ValueKind::Instruction(instruction),
    });
    (values.len() - 1) as ValueId
}

fn binary_op(code: u64, floating: bool) -> Result<BinaryOp, String> {
    if floating {
        // A floating-point operation shares the number of the integer one it parallels: fadd 0,
        // fsub 1, fmul 2, fdiv 4. Remainder (6) has no machine instruction.
        return Ok(match code {
            0 => BinaryOp::Add,
            1 => BinaryOp::Sub,
            2 => BinaryOp::Mul,
            4 => BinaryOp::SDiv,
            _ => return Err("its floating-point remainder is not supported yet".into()),
        });
    }
    Ok(match code {
        0 => BinaryOp::Add,
        1 => BinaryOp::Sub,
        2 => BinaryOp::Mul,
        3 => BinaryOp::UDiv,
        4 => BinaryOp::SDiv,
        5 => BinaryOp::URem,
        6 => BinaryOp::SRem,
        7 => BinaryOp::Shl,
        8 => BinaryOp::LShr,
        9 => BinaryOp::AShr,
        10 => BinaryOp::And,
        11 => BinaryOp::Or,
        12 => BinaryOp::Xor,
        other => return Err(format!("its binary operation {other} is not supported yet")),
    })
}

fn cast_op(code: u64) -> Result<CastOp, String> {
    Ok(match code {
        0 => CastOp::Trunc,
        1 => CastOp::ZExt,
        2 => CastOp::SExt,
        3 => CastOp::FpToUi,
        4 => CastOp::FpToSi,
        5 => CastOp::UiToFp,
        6 => CastOp::SiToFp,
        7 => CastOp::FpTrunc,
        8 => CastOp::FpExt,
        9 => CastOp::PtrToInt,
        10 => CastOp::IntToPtr,
        11 => CastOp::Bitcast,
        other => return Err(format!("its cast {other} is not supported yet")),
    })
}

fn predicate(code: u64) -> Result<Predicate, String> {
    Ok(match code {
        1 => Predicate::FOeq,
        2 => Predicate::FOgt,
        3 => Predicate::FOge,
        4 => Predicate::FOlt,
        5 => Predicate::FOle,
        6 => Predicate::FOne,
        7 => Predicate::FOrd,
        8 => Predicate::FUno,
        9 => Predicate::FUeq,
        10 => Predicate::FUgt,
        11 => Predicate::FUge,
        12 => Predicate::FUlt,
        13 => Predicate::FUle,
        14 => Predicate::FUne,
        32 => Predicate::Eq,
        33 => Predicate::Ne,
        34 => Predicate::Ugt,
        35 => Predicate::Uge,
        36 => Predicate::Ult,
        37 => Predicate::Ule,
        38 => Predicate::Sgt,
        39 => Predicate::Sge,
        40 => Predicate::Slt,
        41 => Predicate::Sle,
        other => {
            return Err(format!(
                "its comparison predicate {other} is not supported yet"
            ))
        }
    })
}

/// How a function-block record that is not read is named in an error: the instruction when it is
/// a common one, its record code otherwise.
fn instruction_name(code: u32) -> String {
    let name = match code {
        11 => "branch",
        12 => "switch",
        15 => "unreachable",
        16 => "phi",
        19 => "alloca",
        26 => "extractvalue",
        36 => "fence",
        59 => "atomicrmw",
        other => return format!("instruction record {other}"),
    };
    name.to_string()
}
