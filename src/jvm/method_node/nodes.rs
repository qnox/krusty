//! The node types: ASM's tree API reduced to what a method body needs.

use super::operand::Operand;
use crate::kt_string::KtString;
use std::collections::BTreeSet;

/// A position in a [`MethodNode`]'s instruction list. It is placed by a [`Node::Label`] and named
/// by jumps, switches, line numbers, try/catch ranges and local-variable ranges. Ids are only
/// meaningful within their own node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LabelId(pub(super) u32);

impl LabelId {
    /// The label's position among its method's labels, `0..MethodNode::label_count()`: a key for
    /// tables that follow a body's labels.
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// One entry of the instruction list.
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    /// Places `LabelId` before the next instruction.
    Label(LabelId),
    /// `line` starts at `start` (ASM's `LineNumberNode`, which follows its label).
    Line {
        line: u16,
        start: LabelId,
    },
    Insn(Insn),
}

/// An instruction with every constant-pool operand resolved to its symbolic form and every branch
/// target to a label. Short and wide encodings are not distinguished: `iload_1`, `iload 1` and
/// `wide iload 1` are all `Var { op: ILOAD, slot: 1 }`, `ldc`/`ldc_w`/`ldc2_w` are all `Ldc`, and
/// `goto_w`/`jsr_w` are `Jump` with `goto`/`jsr`. The assembler picks the encoding.
#[derive(Clone, Debug, PartialEq)]
pub enum Insn {
    /// An instruction with no operand (`iadd`, `areturn`, `dup`, …).
    Op(u8),
    /// `bipush`, `sipush` or `newarray` with its immediate operand.
    Int {
        op: u8,
        operand: i32,
    },
    /// A local load or store (`iload`…`astore`, in their long-form opcodes) or `ret`.
    Var {
        op: u8,
        slot: u16,
    },
    Iinc {
        slot: u16,
        delta: i16,
    },
    /// `new`, `anewarray`, `checkcast` or `instanceof`; `class` is an internal name or, for an
    /// array class, its descriptor.
    Type {
        op: u8,
        class: Operand,
    },
    Field {
        op: u8,
        owner: Operand,
        name: Operand,
        desc: Operand,
    },
    Method {
        op: u8,
        owner: Operand,
        name: Operand,
        desc: Operand,
        /// Whether `owner` is an interface (`InterfaceMethodref`).
        interface: bool,
    },
    InvokeDynamic {
        name: Operand,
        desc: Operand,
        bootstrap: Handle,
        arguments: Vec<Constant>,
    },
    /// A conditional branch, `goto` or `jsr`.
    Jump {
        op: u8,
        target: LabelId,
    },
    Ldc(Constant),
    TableSwitch {
        low: i32,
        high: i32,
        default: LabelId,
        labels: Vec<LabelId>,
    },
    LookupSwitch {
        default: LabelId,
        keys: Vec<i32>,
        labels: Vec<LabelId>,
    },
    MultiANewArray {
        desc: Operand,
        dims: u8,
    },
}

/// A loadable constant: an `ldc` operand or a bootstrap-method argument.
#[derive(Clone, Debug, PartialEq)]
pub enum Constant {
    Int(i32),
    /// Raw IEEE bits, so that NaN payloads and `-0.0` survive and constants compare exactly.
    Float(u32),
    Long(i64),
    Double(u64),
    String(KtString),
    /// A class constant: an internal name or an array descriptor.
    Class(Operand),
    MethodType(Operand),
    Handle(Handle),
}

impl Constant {
    /// Whether the constant takes two stack words (`ldc2_w`).
    pub fn is_wide(&self) -> bool {
        matches!(self, Constant::Long(_) | Constant::Double(_))
    }
}

/// A `CONSTANT_MethodHandle`: a reference kind (JVMS 4.4.8) onto a field or method.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Handle {
    pub kind: u8,
    pub owner: Operand,
    pub name: Operand,
    pub desc: Operand,
    /// Whether the member is named through an `InterfaceMethodref`.
    pub interface: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TryCatchBlock {
    pub start: LabelId,
    pub end: LabelId,
    pub handler: LabelId,
    /// The caught class, or `None` for a catch-all (`finally`) handler.
    pub catch_type: Option<Operand>,
}

/// A `LocalVariableTable` entry: `name` of type `desc` lives in `slot` over `[start, end)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalVariable {
    pub name: String,
    pub desc: String,
    pub start: LabelId,
    pub end: LabelId,
    pub slot: u16,
}

/// A structurally spliced lambda's local slots occupy a separate allocation scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct InlineLocalRange {
    pub start: LabelId,
    pub end: LabelId,
    pub first_local: u16,
}

/// A method: its identity and its body as a node list plus the tables that refer into it.
#[derive(Clone, Debug, PartialEq)]
pub struct MethodNode {
    pub access: u16,
    pub name: String,
    pub desc: String,
    pub nodes: Vec<Node>,
    /// In exception-table order, which is also handler priority.
    pub try_catch_blocks: Vec<TryCatchBlock>,
    pub local_variables: Vec<LocalVariable>,
    pub(crate) inline_local_ranges: Vec<InlineLocalRange>,
    /// The labels standing where a loop ends. kotlinc's closing inline marker
    /// follows such a label, so a line number that starts at one does not describe an instruction
    /// a rewrite inserts right after it.
    pub(crate) marker_ends: Vec<LabelId>,
    /// Targets of dead jumps recorded during emission, kept as arrivals for temporary cleanup.
    pub(crate) dead_arrival_labels: Vec<LabelId>,
    /// Labels a dead `goto` stood in front of: kotlinc's body has that `goto` until dead code is
    /// removed, so nothing falls into these labels while the temporaries rules run.
    pub(crate) flow_ended_labels: BTreeSet<LabelId>,
    /// The labels standing right after a return copied out of an inlined lambda's body, which
    /// kotlinc's inliner leaves without the `nop` its code generator put after it.
    pub(crate) inlined_return_ends: Vec<LabelId>,
    /// The labels standing where the builder dropped no dead instruction. A body without that
    /// provenance leaves this empty, which keeps every label as one kotlinc may have retained
    /// from deleted dead code.
    pub(crate) labels_without_dropped_dead_code: BTreeSet<LabelId>,
    /// Labels kotlinc's code generator and inliner placed that no table names. They stay out of
    /// every pattern, but the temporaries pass's first sweep sees them in the raw list.
    pub(crate) unnamed_labels: Vec<LabelId>,
    pub max_stack: u16,
    pub max_locals: u16,
    pub(super) label_count: u32,
}

impl MethodNode {
    /// This method with `nodes` as its body: a copy for a rewrite or an analysis that replaces
    /// the instruction list, which leaves the list it replaces uncopied.
    pub(crate) fn with_nodes(&self, nodes: Vec<Node>) -> MethodNode {
        MethodNode {
            access: self.access,
            name: self.name.clone(),
            desc: self.desc.clone(),
            nodes,
            try_catch_blocks: self.try_catch_blocks.clone(),
            local_variables: self.local_variables.clone(),
            inline_local_ranges: self.inline_local_ranges.clone(),
            marker_ends: self.marker_ends.clone(),
            dead_arrival_labels: self.dead_arrival_labels.clone(),
            labels_without_dropped_dead_code: self.labels_without_dropped_dead_code.clone(),
            unnamed_labels: self.unnamed_labels.clone(),
            flow_ended_labels: self.flow_ended_labels.clone(),
            inlined_return_ends: self.inlined_return_ends.clone(),
            max_stack: self.max_stack,
            max_locals: self.max_locals,
            label_count: self.label_count,
        }
    }

    /// An empty body, the start of a node built from scratch rather than read.
    pub fn new(access: u16, name: &str, desc: &str) -> MethodNode {
        MethodNode {
            access,
            name: name.to_string(),
            desc: desc.to_string(),
            nodes: Vec::new(),
            try_catch_blocks: Vec::new(),
            local_variables: Vec::new(),
            inline_local_ranges: Vec::new(),
            marker_ends: Vec::new(),
            dead_arrival_labels: Vec::new(),
            flow_ended_labels: BTreeSet::new(),
            inlined_return_ends: Vec::new(),
            labels_without_dropped_dead_code: BTreeSet::new(),
            unnamed_labels: Vec::new(),
            max_stack: 0,
            max_locals: 0,
            label_count: 0,
        }
    }

    /// A label no node of this method names yet.
    pub fn new_label(&mut self) -> LabelId {
        let label = LabelId(self.label_count);
        self.label_count += 1;
        label
    }

    /// How many labels this method has handed out; every [`LabelId::index`] is below it.
    pub fn label_count(&self) -> usize {
        self.label_count as usize
    }

    /// The instructions alone, in order.
    pub fn instructions(&self) -> impl Iterator<Item = &Insn> {
        self.nodes.iter().filter_map(|node| match node {
            Node::Insn(insn) => Some(insn),
            _ => None,
        })
    }

    /// The first slot above every local an instruction reads or writes: kotlinc's
    /// `MaxLocalsCalculator`, without the parameters a method declares.
    pub fn locals_top(&self) -> u16 {
        self.instructions()
            .filter_map(|insn| match insn {
                Insn::Var { op, slot } => {
                    let words = if matches!(op, 0x16 | 0x18 | 0x37 | 0x39) {
                        2
                    } else {
                        1
                    };
                    Some(slot + words)
                }
                Insn::Iinc { slot, .. } => Some(slot + 1),
                _ => None,
            })
            .max()
            .unwrap_or(0)
    }
}
