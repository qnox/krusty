//! Objects that live in the frame of the function that creates them.
//!
//! A construction bound to a local `val` that is only ever read for its fields cannot be seen once
//! the function returns: nothing stores it, passes it, returns it or captures it. Such an object
//! is never materialized: each of its fields becomes a variable of the function, the construction
//! assigns them, and a read of a field reads its variable. The collector needs nothing new: a
//! reference a field holds is a value of the function like any local's, found the same way.
//!
//! The analysis is one walk over the body and decides only from the IR the lowering already has:
//! which local each construction initializes, and the node that reads each use of that local.

use super::*;
use krusty::fx_hash::{HashMap, HashSet};
use krusty::ir::{ClassId, ExprId};

/// Where a construction puts its object.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Placement {
    Heap,
    /// In the variables of this frame, as the object `local` holds.
    Frame {
        local: u32,
    },
    /// In a stack slot of this frame, built like any object: every use of the local is one the
    /// callee's recorded parameter flow (`krusty::ir::FunctionFlow`) proves cannot keep it.
    Stack,
    /// At `offset` bytes into the instance of the suspend function's machine this body runs on
    /// (`machine_objects`).
    Machine {
        offset: u32,
    },
}

/// What of a function body lives in its frame.
#[derive(Default)]
pub(super) struct FrameFacts {
    /// The constructions whose object lives in this frame, each with the local it initializes.
    pub(super) objects: HashMap<ExprId, u32>,
    /// The field variables of each local that holds a frame object.
    pub(super) fields: HashMap<u32, Vec<Variable>>,
    /// The `iterator()` calls whose iterator may live in this frame.
    pub(super) iterators: HashSet<ExprId>,
    /// The constructions whose object lives in a stack slot of this frame.
    pub(super) stacked: HashSet<ExprId>,
    /// Whether the interface call being lowered is an `iterator()` call of `iterators`: the runtime
    /// arm of that call builds its iterator in the frame, the arm of a program's own class answers
    /// through its stub as before.
    pub(super) iterator_site: Option<super::lists::IteratorSpace>,
}

/// What one walk over a function body learns about its locals: every declaration, every read with
/// the node that reads it, and which locals are assigned after they are declared.
struct LocalUses {
    declarations: HashMap<u32, Vec<Option<ExprId>>>,
    uses: HashMap<u32, Vec<(ExprId, ExprId)>>,
    assigned: HashSet<u32>,
    types: HashMap<u32, Ty>,
}

impl LocalUses {
    fn of(ir: &krusty::ir::IrFile, body: ExprId) -> Self {
        let mut declarations: HashMap<u32, Vec<Option<ExprId>>> = HashMap::default();
        let mut uses: HashMap<u32, Vec<(ExprId, ExprId)>> = HashMap::default();
        let mut assigned: HashSet<u32> = HashSet::default();
        let mut types: HashMap<u32, Ty> = HashMap::default();
        let mut pending = vec![body];
        let mut seen = HashSet::default();
        while let Some(parent) = pending.pop() {
            if !seen.insert(parent) {
                continue;
            }
            match ir.expr(parent) {
                IrExpr::Variable {
                    index, init, ty, ..
                } => {
                    declarations.entry(*index).or_default().push(*init);
                    types.insert(*index, *ty);
                }
                IrExpr::SetValue { var, .. } => {
                    assigned.insert(*var);
                }
                _ => {}
            }
            krusty::ir::for_each_child(&ir.exprs, parent, &mut |child| {
                if let IrExpr::GetValue(slot) = ir.expr(child) {
                    uses.entry(*slot).or_default().push((child, parent));
                }
                pending.push(child);
            });
        }
        Self {
            declarations,
            uses,
            assigned,
            types,
        }
    }

    fn is_iterator_typed(&self, slot: u32) -> bool {
        self.types.get(&slot).is_some_and(is_iterator_type)
    }
}

/// Whether `ty` is one of the standard iterator interfaces, whose members none stores the
/// iterator it is called on.
pub(super) fn is_iterator_type(ty: &Ty) -> bool {
    ty.non_null().obj_internal().is_some_and(|name| {
        [
            "Iterator",
            "MutableIterator",
            "ListIterator",
            "MutableListIterator",
        ]
        .iter()
        .any(|candidate| name.matches(&format!("kotlin/collections/{candidate}")))
    })
}

/// Whether `reader` reads or writes the element of the cell `read` and does nothing else with it.
pub(super) fn is_element_access(ir: &krusty::ir::IrFile, reader: ExprId, read: ExprId) -> bool {
    match ir.expr(reader) {
        IrExpr::RefGet { holder, .. } => *holder == read,
        IrExpr::RefSet { holder, value, .. } => *holder == read && *value != read,
        _ => false,
    }
}

/// Whether `reader` uses the iterator `read` only as the receiver of a member call.
pub(super) fn is_member_receiver(ir: &krusty::ir::IrFile, reader: ExprId, read: ExprId) -> bool {
    matches!(
        ir.expr(reader),
        IrExpr::Call { dispatch_receiver: Some(receiver), args, .. }
            if *receiver == read && !args.contains(&read)
    )
}

impl BodyLowering<'_, '_, '_> {
    /// The objects and iterators of `body` that live in its frame.
    pub(super) fn frame_facts(&self, function: u32, body: ExprId) -> FrameFacts {
        let locals = LocalUses::of(self.file.ir, body);
        let objects = self.frame_constructions(body, &locals);
        FrameFacts {
            stacked: self.stack_objects_of(function, body, &locals, &objects),
            objects,
            iterators: self.frame_iterator_calls(&locals),
            ..FrameFacts::default()
        }
    }

    /// The constructions in `body` whose object may live in this frame, each with the local it
    /// initializes.
    fn frame_constructions(&self, body: ExprId, locals: &LocalUses) -> HashMap<ExprId, u32> {
        let mut constructions = HashMap::default();
        for (&slot, inits) in &locals.declarations {
            let [Some(construction)] = inits[..] else {
                continue;
            };
            let Some(class) = frame_class(self.file, construction) else {
                continue;
            };
            if locals.assigned.contains(&slot) {
                continue;
            }
            let only_fields_read = locals.uses.get(&slot).is_none_or(|uses| {
                uses.iter()
                    .all(|&(read, reader)| self.reads_a_field(reader, read, class))
            });
            if only_fields_read {
                constructions.insert(construction, slot);
            }
        }
        let _ = body;
        constructions
    }

    /// The constructions of `function`, whose body is `body`, whose object may live in a stack
    /// slot of this frame: those a local holds and the lambdas handed straight to a call. No local
    /// holds such a lambda, so a suspend function keeps it in the frame too: the call it is an
    /// argument of ends before the function can suspend.
    fn stack_objects_of(
        &self,
        function: u32,
        body: ExprId,
        locals: &LocalUses,
        framed: &HashMap<ExprId, u32>,
    ) -> HashSet<ExprId> {
        let mut objects = self.stack_constructions(function, locals, framed);
        objects.extend(stack_lambda_arguments(self.file.ir, body));
        objects
    }

    /// The constructions whose object may live in a stack slot of this frame: each initializes a
    /// local that is never assigned again, and every use of it is a field access, or an argument
    /// or receiver of a call to a function whose parameter never escapes
    /// (`IrFile::compute_function_flows`). The collector scans the frame word by word, so a
    /// reference the object holds keeps its referent alive, and a pointer to the slot itself
    /// resolves to no heap object and is ignored.
    fn stack_constructions(
        &self,
        function: u32,
        locals: &LocalUses,
        in_frame: &HashMap<ExprId, u32>,
    ) -> HashSet<ExprId> {
        let mut constructions = HashSet::default();
        // A suspend function's locals live in its continuation across a suspension, and a pointer
        // into the frame would not survive one.
        if self.file.ir.suspend_funs.contains(&function) {
            return constructions;
        }
        for (&slot, inits) in &locals.declarations {
            let [Some(construction)] = inits[..] else {
                continue;
            };
            if in_frame.contains_key(&construction) || locals.assigned.contains(&slot) {
                continue;
            }
            if matches!(self.file.ir.expr(construction), IrExpr::RefNew { .. }) {
                // A captured `var`'s cell that no closure took: the only uses of its local read
                // and write the element, so nothing can keep the cell.
                let element_only = locals.uses.get(&slot).is_none_or(|uses| {
                    uses.iter()
                        .all(|&(read, reader)| is_element_access(self.file.ir, reader, read))
                });
                if element_only {
                    constructions.insert(construction);
                }
                continue;
            }
            let Some(class) = frame_class(self.file, construction) else {
                continue;
            };
            let Some(uses) = locals.uses.get(&slot) else {
                continue;
            };
            let kept_in_frame = uses
                .iter()
                .all(|&(read, reader)| use_cannot_keep(self.file.ir, reader, read, class, false));
            if kept_in_frame {
                constructions.insert(construction);
            }
        }
        constructions
    }

    /// The `iterator()` calls in `body` whose iterator may live in this frame: each initializes a
    /// local of an iterator type that is never assigned again and is only ever the receiver of a
    /// member call, so no member can let it out. A `for` loop's own iterator is one, and so is the
    /// `val iterator = iterator()` a library function writes by hand.
    fn frame_iterator_calls(&self, locals: &LocalUses) -> HashSet<ExprId> {
        let ir = self.file.ir;
        let mut calls = HashSet::default();
        for (&slot, inits) in &locals.declarations {
            let [Some(init)] = inits[..] else {
                continue;
            };
            let init = match ir.expr(init) {
                IrExpr::NotNullAssert { operand, .. } => *operand,
                _ => init,
            };
            if !matches!(ir.expr(init), IrExpr::Call { .. }) || locals.assigned.contains(&slot) {
                continue;
            }
            let only_member_receiver = locals.uses.get(&slot).is_some_and(|uses| {
                uses.iter()
                    .all(|&(read, reader)| is_member_receiver(ir, reader, read))
            });
            if only_member_receiver && locals.is_iterator_typed(slot) {
                calls.insert(init);
            }
        }
        calls
    }

    /// Whether `reader` reads one of `class`'s fields out of `read` and nothing else: a field
    /// read.
    fn reads_a_field(&self, reader: ExprId, read: ExprId, class: ClassId) -> bool {
        match self.file.ir.expr(reader) {
            IrExpr::GetField {
                receiver,
                class: owner,
                ..
            } => *receiver == read && *owner == class,
            _ => false,
        }
    }

    /// Build a frame object of `class` held by `local`: one variable per field, zero to begin
    /// with, then assigned the constructor's `arguments` (in the physical types `params`) exactly
    /// as its constructor stores them. The local itself holds no object, only null: every use of
    /// it is a field read, and those read the variables.
    pub(super) fn frame_object(
        &mut self,
        class: ClassId,
        local: u32,
        arguments: &[Value],
        params: &[Ty],
    ) -> Result<Option<Value>, Unsupported> {
        // What constructing the class would run first: its companion's creation.
        if let Some(getter) = self.file.ir.classes[class as usize]
            .companion_class
            .and_then(|companion| self.file.ir.class_id_by_name(companion))
            .and_then(|companion| self.file.classes[companion as usize].singleton)
            .map(|(_, getter)| getter)
        {
            let func_ref = self.func_ref(getter);
            self.emit_call(func_ref, &[])?;
        }
        let declaration = &self.file.ir.classes[class as usize];
        let field_count = declaration.fields.len() as u32;
        let stored: Vec<(Option<u32>, bool)> = declaration
            .ctor_args
            .iter()
            .map(|argument| (argument.field_index, argument.is_field))
            .collect();
        let mut fields = Vec::new();
        for field in 0..field_count {
            let ty = model::field_storage_ty(self.file.values, self.file.ir, class, field)?;
            let Some(clif) = self.carrier(ty).clif() else {
                return Err("a `Unit` field".into());
            };
            let variable = self.builder.declare_var(clif);
            let zero = self.zero_of(ty);
            self.builder.def_var(variable, zero);
            fields.push(variable);
        }
        let mut next_field = 0;
        for (index, (field_index, is_field)) in stored.into_iter().enumerate() {
            if !is_field {
                continue;
            }
            let field = field_index.unwrap_or(next_field);
            next_field = field + 1;
            let field_type = model::field_storage_ty(self.file.values, self.file.ir, class, field)?;
            let Some(value) = self.convert(arguments[index], Some(params[index]), field_type)?
            else {
                return Err("a `Unit` field".into());
            };
            self.builder.def_var(fields[field as usize], value);
        }
        self.frame.fields.insert(local, fields);
        Ok(Some(self.builder.ins().iconst(types::I64, 0)))
    }

    /// Field `index` of `class` read out of `receiver` at `ty`, when `receiver` is a local
    /// holding a frame object.
    pub(super) fn frame_field_read(
        &mut self,
        receiver: ExprId,
        class: ClassId,
        index: u32,
        ty: Ty,
    ) -> Result<Option<Option<Value>>, Unsupported> {
        let IrExpr::GetValue(local) = self.file.ir.expr(receiver) else {
            return Ok(None);
        };
        let Some(fields) = self.frame.fields.get(local) else {
            return Ok(None);
        };
        let value = self.builder.use_var(fields[index as usize]);
        self.field_value(value, class, index, ty).map(Some)
    }
}

/// Whether the recorded flow of `function` proves its parameter `position` is never kept.
fn parameter_never_escapes(
    ir: &krusty::ir::IrFile,
    function: krusty::ir::FunId,
    position: usize,
    across_suspension: bool,
) -> bool {
    ir.function_flow(function).is_some_and(|flow| {
        (across_suspension || !flow.suspends)
            && flow
                .params
                .get(position)
                .is_some_and(|param| param.escape == krusty::ir::Escape::Never)
    })
}

/// The lambdas in `body` passed directly as an argument that a direct call's callee never keeps,
/// each of which may live in a stack slot of this frame: the call ends before the frame does. A
/// callee with a recorded flow does not suspend, so the frame is alive for the whole call.
fn stack_lambda_arguments(ir: &krusty::ir::IrFile, body: ExprId) -> HashSet<ExprId> {
    use krusty::ir::Callee;
    let mut lambdas = HashSet::default();
    let mut pending = vec![body];
    let mut seen = HashSet::default();
    while let Some(parent) = pending.pop() {
        if !seen.insert(parent) {
            continue;
        }
        if let IrExpr::Call {
            callee,
            dispatch_receiver: None,
            args,
        } = ir.expr(parent)
        {
            if let Callee::Local { function, .. } | Callee::ClassStatic { function, .. } = &**callee
            {
                let function_ir = &ir.functions[*function as usize];
                if function_ir.dispatch_receiver.is_none() && args.len() == function_ir.params.len()
                {
                    for (position, &argument) in args.iter().enumerate() {
                        if matches!(
                            ir.expr(argument),
                            IrExpr::Lambda { captures, sam: None, impl_fn, .. }
                                if !captures.is_empty()
                                    && !ir.suspend_funs.contains(impl_fn)
                        ) && args.iter().filter(|&&other| other == argument).count() == 1
                            && parameter_never_escapes(ir, *function, position, false)
                        {
                            lambdas.insert(argument);
                        }
                    }
                }
            }
        }
        krusty::ir::for_each_child(&ir.exprs, parent, &mut |child| pending.push(child));
    }
    lambdas
}

/// Whether `reader`, the node that holds the local read `read`, cannot keep an object of `class`:
/// a field access, or one argument of a direct call whose parameter never escapes.
///
/// A call to a suspend function ends only after the caller's frame is gone, so a stack slot may not
/// be passed to one; `across_suspension` says the object lives in the caller's machine, which stays.
pub(super) fn use_cannot_keep(
    ir: &krusty::ir::IrFile,
    reader: ExprId,
    read: ExprId,
    class: ClassId,
    across_suspension: bool,
) -> bool {
    use krusty::ir::Callee;
    let never = |function: krusty::ir::FunId, position: usize| {
        parameter_never_escapes(ir, function, position, across_suspension)
    };
    match ir.expr(reader) {
        IrExpr::GetField { receiver, .. } => *receiver == read,
        IrExpr::SetField {
            receiver, value, ..
        } => *receiver == read && *value != read,
        IrExpr::Call {
            callee,
            dispatch_receiver: None,
            args,
        } => {
            let (Callee::Local { function, .. } | Callee::ClassStatic { function, .. }) = &**callee
            else {
                return false;
            };
            let function_ir = &ir.functions[*function as usize];
            function_ir.dispatch_receiver.is_none()
                && args.len() == function_ir.params.len()
                && args.iter().filter(|&&arg| arg == read).count() == 1
                && args
                    .iter()
                    .position(|&arg| arg == read)
                    .is_some_and(|position| never(*function, position))
        }
        IrExpr::MethodCall {
            class: owner,
            index,
            receiver,
            args,
            ..
        } => {
            let declaration = &ir.classes[*owner as usize];
            let Some(&function) = declaration.methods.get(*index as usize) else {
                return false;
            };
            *owner == class
                && krusty::ir::is_dispatch_final(declaration)
                && *receiver == read
                && !args.contains(&Some(read))
                && never(function, 0)
        }
        _ => false,
    }
}

/// The class `construction` builds, when its object could live in a frame: a final class
/// directly under `Any`, built through its primary constructor with every argument supplied,
/// whose constructor does nothing but store its parameters. Such a constructor never lets
/// `this` out, so the object is reachable only through the local it initializes.
pub(super) fn frame_class(file: &FileLowering<'_>, construction: ExprId) -> Option<ClassId> {
    let IrExpr::New {
        internal,
        ctor_params: None,
        defaults,
        default_prefix_count: 0,
        ..
    } = file.ir.expr(construction)
    else {
        return None;
    };
    if !defaults.is_empty() || super::type_checks::is_runtime_constructed(file, *internal) {
        return None;
    }
    let class = file.ir.class_id_by_name(*internal)?;
    let declaration = &file.ir.classes[class as usize];
    let plain = !(declaration.is_open
        || declaration.is_abstract
        || declaration.is_sealed
        || declaration.is_interface
        || declaration.is_object
        || declaration.is_enum
        || declaration.is_value
        || declaration.is_inner_class
        || declaration.is_local_class
        || declaration.is_anonymous_object);
    let only_stores_parameters = declaration.init_body.is_none()
        && !declaration.explicit_param_stores
        && declaration.constructor_prefix_count == 0
        && declaration.pre_super_param_fields.is_empty()
        && declaration.super_args.is_empty()
        // A class implementing a function type could be the value a callee only invokes, and its
        // `invoke` is free to keep `this`.
        && declaration.interfaces.is_empty()
        && super::super::super::intrinsics::is_any(declaration.superclass);
    (plain
        && only_stores_parameters
        && !file.values.is_value_class(*internal)
        && declaration.has_primary_ctor
        && declaration.ownership != krusty::ir::ClassOwnership::EarlierUnit)
        .then_some(class)
}
