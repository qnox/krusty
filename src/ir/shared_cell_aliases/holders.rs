//! Shared mutable capture cells whose creator and consumers disagree on the element.
//!
//! Inlining substitutes a type parameter in the copied template, including `RefNew`/`RefGet`/
//! `RefSet`, so a cell of a `var accumulator: R` becomes a primitive cell at a call with `R = Long`.
//! An escaping lambda implementation is not cloned for an ordinary parameter, so it still reads and
//! writes the erased cell. One mutable source variable must live in one cell: this pass moves the
//! cell to the erased holder and adapts its accesses. What a holder is differs by backend, so the
//! backend names the holder of an element type.

use crate::fx_hash::{HashMap, HashSet};
use crate::ir::{ExprId, IrExpr, IrFile, IrTypeOp};
use crate::types::{Ty, TyKind, TypeName};

/// Each shared-cell slot's declared type and the expressions that declare it.
type DeclaredCells = HashMap<u32, (Ty, Vec<ExprId>)>;
/// A captured slot, the implementation parameter that carries it, and the holder it requires.
type CapturedCell = (u32, Option<(u32, u32)>, Ty);
/// One implementation parameter capturing a slot, with the holder that edge requires.
type SlotCapture = (Option<(u32, u32)>, Ty);
/// A read or write of a cell: the access, the cell expression and the accessed type.
type CellAccess = (ExprId, ExprId, Ty);

/// How a backend holds a shared cell.
pub struct CellHolders<'a> {
    /// The holder an element type selects. Two types with the same holder share a cell.
    pub holder: &'a dyn Fn(&Ty) -> &'static str,
    /// The holder of the erased (object) element.
    pub erased: &'static str,
    /// The element a constructor parameter already realized as a shared cell carries, if it is one.
    pub constructor_cell: &'a dyn Fn(Ty) -> Option<Ty>,
}

/// Put a specialized shared cell back on the holder an uncloned escaping lambda still takes.
///
/// Inlining substitutes a type parameter in the copied template, including `RefNew`/`RefGet`/
/// `RefSet`. That selects a primitive holder when the argument is `Int`. The lambda's
/// implementation is not cloned for an ordinary parameter, and its capture parameter stays the
/// erased `Ref$ObjectRef`. The cell has to use that holder; a primitive element is boxed into it
/// and unboxed on the way out. A capture whose recorded element already selects the same holder,
/// including a primitive cell an inlined lambda splices, is left alone.
pub fn restore_erased_escaping_capture_holders(ir: &mut IrFile, holders: &CellHolders<'_>) {
    let bodies = ir
        .functions
        .iter()
        .filter_map(|function| function.body)
        .collect::<Vec<_>>();
    for body in bodies {
        restore_body(ir, body, holders);
    }
    restore_class_capture_accesses(ir, holders);
}

/// A class's capture field of a shared cell holds the cell its construction passes, on the holder
/// its recorded element selects. An inline copy of a class body substitutes a type parameter in
/// its accesses, which selects a primitive holder, while the field keeps the erased one. The
/// accesses go through the field's holder: a primitive element is boxed into it and unboxed on the
/// way out, as for an escaping lambda's capture parameter.
fn restore_class_capture_accesses(ir: &mut IrFile, holders: &CellHolders<'_>) {
    if ir.shared_class_capture_fields.is_empty() {
        return;
    }
    let mut reads = Vec::new();
    let mut writes = Vec::new();
    for id in 0..ir.exprs.len() as ExprId {
        let (holder, element, is_write) = match ir.expr(id) {
            IrExpr::RefGet { holder, elem } => (*holder, *elem, false),
            IrExpr::RefSet { holder, elem, .. } => (*holder, *elem, true),
            _ => continue,
        };
        let IrExpr::GetField { class, index, .. } = ir.expr(holder) else {
            continue;
        };
        let Some(&field_element) = ir.shared_class_capture_fields.get(&(*class, *index)) else {
            continue;
        };
        if (holders.holder)(&element) == (holders.holder)(&field_element) {
            continue;
        }
        if is_write {
            writes.push((id, field_element));
        } else {
            reads.push((id, element, field_element));
        }
    }
    for (id, element, field_element) in reads {
        reread_through_erased_holder(ir, id, element, field_element);
    }
    for (id, field_element) in writes {
        box_into_erased_holder(ir, id, field_element);
    }
}

fn restore_body(ir: &mut IrFile, body: ExprId, holders: &CellHolders<'_>) {
    let declarations = crate::ir::value_namespace_expressions(ir, body)
        .into_iter()
        .filter_map(|expression| match ir.expr(expression) {
            IrExpr::Variable { index, .. } => Some((*index, expression)),
            _ => None,
        })
        .collect::<HashMap<_, _>>();
    let mut declared: DeclaredCells = HashMap::default();
    let mut captured: Vec<CapturedCell> = Vec::new();
    let mut reads: Vec<CellAccess> = Vec::new();
    let mut writes: Vec<CellAccess> = Vec::new();
    collect_body(
        ir,
        holders,
        body,
        &mut declared,
        &mut captured,
        &mut reads,
        &mut writes,
    );

    // One slot can be captured by several implementations. Each implementation's current
    // parameter is the holder that edge requires. The semantic type recorded when the capture
    // was built is not that holder: value-class lowering may already have specialized both the
    // cell and the parameter to `IntRef` while the record still names the value class.
    let mut captures_by_slot: HashMap<u32, Vec<SlotCapture>> = HashMap::default();
    for (slot, parameter, required) in captured {
        captures_by_slot
            .entry(slot)
            .or_default()
            .push((parameter, required));
    }
    let mut erased_of = HashMap::default();
    let mut retargeted = Vec::new();
    for (slot, edges) in captures_by_slot {
        let Some((specialized, _)) = declared.get(&slot) else {
            continue;
        };
        let specialized_holder = (holders.holder)(specialized);
        if edges
            .iter()
            .all(|(_, required)| (holders.holder)(required) == specialized_holder)
        {
            continue;
        }
        // A shared implementation over an erased type parameter requires ObjectRef. If another
        // implementation was specialized to a primitive holder, move that exact capture contract
        // to the erased holder too; two holder objects could not represent one mutable source var.
        let Some(erased) = edges
            .iter()
            .map(|(_, required)| *required)
            .find(|required| (holders.holder)(required) == holders.erased)
        else {
            continue;
        };
        for (parameter, required) in edges {
            // A constructor's holder is its class's ABI and is never moved.
            if let Some((function, ordinal)) = parameter {
                if (holders.holder)(&required) != holders.erased {
                    retargeted.push((function, ordinal, erased));
                }
            }
        }
        erased_of.insert(slot, erased);
    }
    if erased_of.is_empty() {
        return;
    }
    for (function, ordinal, erased) in retargeted {
        retarget_capture_parameter(ir, function, ordinal, erased, holders);
    }
    for (id, holder, element) in reads {
        let Some(slot) = value_slot(ir, holder) else {
            continue;
        };
        let Some(erased) = erased_of.get(&slot).copied() else {
            continue;
        };
        if (holders.holder)(&element) == (holders.holder)(&erased) {
            continue;
        }
        crate::trace_compiler!(
            "lower",
            "erased shared-cell read slot={slot} element={element:?} holder={erased:?}"
        );
        reread_through_erased_holder(ir, id, element, erased);
    }
    for (id, holder, element) in writes {
        let Some(slot) = value_slot(ir, holder) else {
            continue;
        };
        let Some(erased) = erased_of.get(&slot).copied() else {
            continue;
        };
        if (holders.holder)(&element) == (holders.holder)(&erased) {
            continue;
        }
        box_into_erased_holder(ir, id, erased);
    }
    for (slot, (_, cells)) in declared {
        let Some(erased) = erased_of.get(&slot).copied() else {
            continue;
        };
        for holder in cells {
            let IrExpr::RefNew { elem, init } = ir.expr(holder) else {
                continue;
            };
            let operand_declaration = init
                .and_then(|init| value_slot(ir, init))
                .and_then(|slot| declarations.get(&slot).copied())
                .filter(|declaration| ir.call_operand_bindings.contains(declaration))
                .filter(|declaration| ir.inline_declared_type(*declaration).is_some());
            if (holders.holder)(elem) == (holders.holder)(&erased) {
                continue;
            }
            crate::trace_compiler!(
                "lower",
                "erased shared-cell slot={slot} element={elem:?} holder={erased:?}"
            );
            box_into_erased_holder(ir, holder, erased);
            // The holder crosses an escaping closure's declaration-erased capture boundary. Its
            // initializer is the exact materialized inline operand recorded by common lowering;
            // preserve that declaration type in the physical slot too, so boxing happens at the
            // inline-call boundary rather than later at the holder write.
            if let Some(declaration) = operand_declaration {
                let declared = ir
                    .inline_declared_type(declaration)
                    .expect("filtered inline declaration type");
                if let IrExpr::Variable { ty, .. } = &mut ir.exprs[declaration as usize] {
                    *ty = declared;
                }
            }
        }
    }
}

/// Move one implementation's exact shared-capture parameter to `erased`, including every access
/// through that parameter. This keeps all consumers of one mutable source cell on the same holder.
fn retarget_capture_parameter(
    ir: &mut IrFile,
    function: u32,
    ordinal: u32,
    erased: Ty,
    holders: &CellHolders<'_>,
) {
    let Some(parameter) = ir
        .functions
        .get_mut(function as usize)
        .and_then(|function| function.params.get_mut(ordinal as usize))
    else {
        return;
    };
    // A parameter that already has the erased holder can still be read through a specialized
    // access: the copy of a lambda keeps the declaration's capture parameter.
    if (holders.holder)(parameter) != (holders.holder)(&erased) {
        *parameter = erased;
        if let Some(element) = ir.shared_capture_parameters.get_mut(&(function, ordinal)) {
            *element = erased;
        }
    }
    let Some(body) = ir
        .functions
        .get(function as usize)
        .and_then(|function| function.body)
    else {
        return;
    };
    let expressions = crate::ir::value_namespace_expressions(ir, body);
    let mut reads = Vec::new();
    let mut writes = Vec::new();
    for id in expressions {
        match ir.expr(id) {
            IrExpr::RefGet { holder, elem } if value_slot(ir, *holder) == Some(ordinal) => {
                reads.push((id, *elem));
            }
            IrExpr::RefSet { holder, elem, .. } if value_slot(ir, *holder) == Some(ordinal) => {
                writes.push((id, *elem));
            }
            _ => {}
        }
    }
    for (id, specialized) in reads {
        if (holders.holder)(&specialized) != (holders.holder)(&erased) {
            reread_through_erased_holder(ir, id, specialized, erased);
        }
    }
    for (id, specialized) in writes {
        if (holders.holder)(&specialized) != (holders.holder)(&erased) {
            box_into_erased_holder(ir, id, erased);
        }
    }
}

/// Reconcile a lambda class's captured parameters with their exact shared-cell contracts before
/// class realization consumes the parameter ordinals. An inline specialization may specialize the
/// body access to a primitive while the declaration-owned capture edge remains erased; reads and
/// writes must be adapted while that stable `(function, ordinal)` identity is still available.
pub fn realize_lambda_capture_parameters(
    ir: &mut IrFile,
    function: u32,
    captured: usize,
    holders: &CellHolders<'_>,
) {
    let contracts = (0..captured)
        .filter_map(|ordinal| {
            let ordinal = u32::try_from(ordinal).expect("lambda capture ordinal fits u32");
            ir.shared_capture_parameters
                .get(&(function, ordinal))
                .copied()
                .map(|element| (ordinal, element))
        })
        .collect::<Vec<_>>();
    for (ordinal, element) in contracts {
        retarget_capture_parameter(ir, function, ordinal, element, holders);
    }
}

fn reread_through_erased_holder(ir: &mut IrFile, id: ExprId, specialized: Ty, erased: Ty) {
    let moved = ir.exprs[id as usize].clone();
    let moved_id = ir.add_expr(moved);
    if let IrExpr::RefGet { elem, .. } = &mut ir.exprs[moved_id as usize] {
        *elem = erased;
    }
    ir.exprs[id as usize] = IrExpr::type_op(IrTypeOp::ImplicitCoercion, moved_id, specialized);
}

fn box_into_erased_holder(ir: &mut IrFile, id: ExprId, erased: Ty) {
    match ir.expr(id) {
        IrExpr::RefNew { init, .. } => {
            let init = *init;
            let init = init.map(|value| coerce_to(ir, value, erased));
            if let IrExpr::RefNew { elem, init: slot } = &mut ir.exprs[id as usize] {
                *elem = erased;
                *slot = init;
            }
        }
        IrExpr::RefSet { value, .. } => {
            let value = *value;
            let value = coerce_to(ir, value, erased);
            if let IrExpr::RefSet {
                elem, value: slot, ..
            } = &mut ir.exprs[id as usize]
            {
                *elem = erased;
                *slot = value;
            }
        }
        _ => {}
    }
}

fn coerce_to(ir: &mut IrFile, value: ExprId, target: Ty) -> ExprId {
    ir.add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, value, target))
}

fn value_slot(ir: &IrFile, expr: ExprId) -> Option<u32> {
    match ir.expr(expr) {
        IrExpr::GetValue(slot) => Some(*slot),
        _ => None,
    }
}

enum BodyNode {
    Lambda {
        function: u32,
        captures: Vec<ExprId>,
    },
    /// An instance of a class whose constructor takes shared cells, such as a lambda class another
    /// declaration wrote: its constructor fixes each cell's holder.
    Construct {
        arguments: Vec<ExprId>,
        parameters: Vec<Ty>,
    },
    Variable {
        index: u32,
        init: Option<ExprId>,
    },
    Read {
        holder: ExprId,
        element: Ty,
    },
    Write {
        holder: ExprId,
        element: Ty,
    },
    Descend,
}

/// The constructor parameters of a lambda class this file declares: one per field.
fn lambda_class_constructor(ir: &IrFile, internal: TypeName) -> Option<Vec<Ty>> {
    let class = &ir.classes[ir.class_id_by_name(internal)? as usize];
    class.lambda.as_ref()?;
    Some(class.fields.iter().map(|field| field.ty).collect())
}

fn collect_body(
    ir: &IrFile,
    holders: &CellHolders<'_>,
    root: ExprId,
    declared: &mut DeclaredCells,
    captured: &mut Vec<CapturedCell>,
    reads: &mut Vec<CellAccess>,
    writes: &mut Vec<CellAccess>,
) {
    let mut pending = vec![root];
    let mut seen = HashSet::default();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let node = match ir.expr(id) {
            IrExpr::Lambda {
                impl_fn, captures, ..
            } => BodyNode::Lambda {
                function: *impl_fn,
                captures: captures.clone(),
            },
            IrExpr::New {
                internal,
                args,
                ctor_params,
                ..
            // A foreign class publishes its physical constructor parameters on the expression;
            // a lambda class realized in this file owns the same contract in its capture fields.
            } => match ctor_params
                .clone()
                .or_else(|| lambda_class_constructor(ir, *internal))
            {
                Some(parameters) => BodyNode::Construct {
                    arguments: args.clone(),
                    parameters,
                },
                None => BodyNode::Descend,
            },
            IrExpr::Variable { index, init, .. } => BodyNode::Variable {
                index: *index,
                init: *init,
            },
            IrExpr::RefGet { holder, elem } => BodyNode::Read {
                holder: *holder,
                element: *elem,
            },
            IrExpr::RefSet { holder, elem, .. } => BodyNode::Write {
                holder: *holder,
                element: *elem,
            },
            _ => BodyNode::Descend,
        };
        match node {
            BodyNode::Lambda { function, captures } => {
                for (ordinal, capture) in captures.iter().copied().enumerate() {
                    let ordinal = u32::try_from(ordinal).expect("capture ordinal fits u32");
                    if ir
                        .shared_capture_parameters
                        .contains_key(&(function, ordinal))
                    {
                        let parameter = ir
                            .functions
                            .get(function as usize)
                            .and_then(|function| function.params.get(ordinal as usize))
                            .copied();
                        // A copy of a lambda that consumed an inline capture keeps the
                        // declaration's contract while its own parameter may already be
                        // specialized; the contract is what the copy's class field holds. Any
                        // other implementation's parameter is the holder its edge requires.
                        let contract = ir
                            .specialized_functions
                            .get(&function)
                            .filter(|specialization| specialization.consumed_inline_capture)
                            .and_then(|_| ir.shared_capture_parameters.get(&(function, ordinal)))
                            .copied();
                        let required = contract.or(parameter);
                        if let (Some(slot), Some(required)) = (value_slot(ir, capture), required) {
                            captured.push((slot, Some((function, ordinal)), required));
                        }
                    }
                    pending.push(capture);
                }
            }
            BodyNode::Construct {
                arguments,
                parameters,
            } => {
                for (argument, parameter) in arguments.iter().copied().zip(parameters) {
                    if let (Some(slot), Some(element)) = (
                        value_slot(ir, argument),
                        (holders.constructor_cell)(parameter),
                    ) {
                        captured.push((slot, None, element));
                    }
                }
                pending.extend(arguments);
            }
            BodyNode::Variable { index, init } => {
                if let Some(init) = init {
                    if let IrExpr::RefNew { elem, .. } = ir.expr(init) {
                        declared
                            .entry(index)
                            .or_insert_with(|| (*elem, Vec::new()))
                            .1
                            .push(init);
                    }
                    pending.push(init);
                }
            }
            BodyNode::Read { holder, element } => {
                reads.push((id, holder, element));
                pending.push(holder);
            }
            BodyNode::Write { holder, element } => {
                writes.push((id, holder, element));
                pending.push(holder);
                if let IrExpr::RefSet { value, .. } = ir.expr(id) {
                    pending.push(*value);
                }
            }
            BodyNode::Descend => {
                crate::ir::for_each_child(&ir.exprs, id, &mut |child| pending.push(child));
            }
        }
    }
}

/// What kind of cell holds a captured variable of an element type: one per primitive and one for
/// every other (or nullable) element.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ElementCell {
    Int,
    Long,
    Float,
    Double,
    Boolean,
    Char,
    Byte,
    Short,
    Object,
}

impl ElementCell {
    /// A stable name of the cell kind, for a backend that keys holders by it.
    pub fn key(self) -> &'static str {
        match self {
            Self::Int => "int",
            Self::Long => "long",
            Self::Float => "float",
            Self::Double => "double",
            Self::Boolean => "boolean",
            Self::Char => "char",
            Self::Byte => "byte",
            Self::Short => "short",
            Self::Object => "object",
        }
    }

    pub fn of(element: &Ty) -> Self {
        if element.is_nullable() {
            return Self::Object;
        }
        let name = |names: &[&str]| match element.non_null().kind() {
            TyKind::Obj(name, _) => names.iter().any(|candidate| name.matches(candidate)),
            _ => false,
        };
        match element.non_null().kind() {
            TyKind::INT | TyKind::UINT => Self::Int,
            TyKind::LONG | TyKind::ULONG => Self::Long,
            TyKind::FLOAT => Self::Float,
            TyKind::DOUBLE => Self::Double,
            TyKind::BOOLEAN => Self::Boolean,
            TyKind::CHAR => Self::Char,
            TyKind::BYTE | TyKind::UBYTE => Self::Byte,
            TyKind::SHORT | TyKind::USHORT => Self::Short,
            _ if name(&["kotlin/Int", "kotlin/UInt"]) => Self::Int,
            _ if name(&["kotlin/Long", "kotlin/ULong"]) => Self::Long,
            _ if name(&["kotlin/Float"]) => Self::Float,
            _ if name(&["kotlin/Double"]) => Self::Double,
            _ if name(&["kotlin/Boolean"]) => Self::Boolean,
            _ if name(&["kotlin/Char"]) => Self::Char,
            _ if name(&["kotlin/Byte", "kotlin/UByte"]) => Self::Byte,
            _ if name(&["kotlin/Short", "kotlin/UShort"]) => Self::Short,
            _ => Self::Object,
        }
    }
}
