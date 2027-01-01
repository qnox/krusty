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
    pub(super) iterator_site: bool,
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

    /// Whether `slot` was declared with one of the standard iterator interfaces, whose members
    /// none stores the iterator it is called on.
    fn is_iterator_typed(&self, _ir: &krusty::ir::IrFile, slot: u32) -> bool {
        self.types.get(&slot).is_some_and(|ty| {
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
        })
    }
}

impl BodyLowering<'_, '_, '_> {
    /// The objects and iterators of `body` that live in its frame.
    pub(super) fn frame_facts(&self, function: u32, body: ExprId) -> FrameFacts {
        let locals = LocalUses::of(self.file.ir, body);
        let objects = self.frame_constructions(body, &locals);
        FrameFacts {
            stacked: self.stack_constructions(function, &locals, &objects),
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
            let Some(class) = self.frame_class(construction, false) else {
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
            let Some(class) = self.frame_class(construction, true) else {
                continue;
            };
            let Some(uses) = locals.uses.get(&slot) else {
                continue;
            };
            let kept_in_frame = uses
                .iter()
                .all(|&(read, reader)| self.use_cannot_keep(locals, reader, read, class, 0));
            if kept_in_frame {
                constructions.insert(construction);
            }
        }
        constructions
    }

    /// Whether `reader`, the node that holds the local read `read`, cannot keep the object: a
    /// field access, or one argument of a direct call whose parameter never escapes.
    fn use_cannot_keep(
        &self,
        locals: &LocalUses,
        reader: ExprId,
        read: ExprId,
        class: ClassId,
        depth: u32,
    ) -> bool {
        use krusty::ir::{Callee, Escape};
        let ir = self.file.ir;
        let never = |function: krusty::ir::FunId, position: usize| {
            ir.function_flow(function)
                .and_then(|flow| flow.params.get(position))
                .is_some_and(|flow| flow.escape == Escape::Never)
        };
        match ir.expr(reader) {
            // A local that only copies the object, never reassigned: its reads are the object's.
            IrExpr::Variable {
                index,
                init: Some(init),
                ..
            } if *init == read
                && depth < 4
                && locals
                    .declarations
                    .get(index)
                    .is_some_and(|inits| inits.len() == 1)
                && !locals.assigned.contains(index) =>
            {
                locals.uses.get(index).is_some_and(|uses| {
                    uses.iter().all(|&(copy, holder)| {
                        self.use_cannot_keep(locals, holder, copy, class, depth + 1)
                    })
                })
            }
            IrExpr::GetField { receiver, .. } => *receiver == read,
            IrExpr::SetField {
                receiver, value, ..
            } => *receiver == read && *value != read,
            IrExpr::Call {
                callee,
                dispatch_receiver: None,
                args,
            } => {
                let (Callee::Local { function, .. } | Callee::ClassStatic { function, .. }) =
                    &**callee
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
            // A virtual call of a declaration of this module, as the checker selected it: the
            // fact on the declaration is what every implementation the program holds does.
            IrExpr::Call {
                callee,
                dispatch_receiver: Some(receiver),
                args,
            } => {
                let Callee::Virtual {
                    module_target: Some(target),
                    ..
                } = &**callee
                else {
                    return false;
                };
                let Some(&function) = ir.checked_callable_functions.get(target) else {
                    return false;
                };
                let held_as_argument = args.iter().filter(|&&arg| arg == read).count();
                let held_as_receiver = usize::from(*receiver == read);
                if held_as_argument + held_as_receiver != 1 {
                    return false;
                }
                let position = if held_as_receiver == 1 {
                    0
                } else {
                    1 + args.iter().position(|&arg| arg == read).expect("counted")
                };
                never(function, position)
            }
            // A member call of this file: the fact on the member is what every implementation the
            // program holds does, and a member something may extend has none unless they are all known.
            IrExpr::MethodCall {
                class: owner,
                index,
                receiver,
                args,
                ..
            } => {
                let Some(&function) = ir.classes[*owner as usize].methods.get(*index as usize)
                else {
                    return false;
                };
                let held_as_argument = args.iter().filter(|&&arg| arg == Some(read)).count();
                let held_as_receiver = usize::from(*receiver == read);
                if held_as_argument + held_as_receiver != 1 {
                    return false;
                }
                let position = if held_as_receiver == 1 {
                    if *owner != class {
                        return false;
                    }
                    0
                } else {
                    1 + args
                        .iter()
                        .position(|&arg| arg == Some(read))
                        .expect("counted")
                };
                never(function, position)
            }
            _ => false,
        }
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
                uses.iter().all(|&(read, reader)| {
                    matches!(
                        ir.expr(reader),
                        IrExpr::Call { dispatch_receiver: Some(receiver), args, .. }
                            if *receiver == read && !args.contains(&read)
                    )
                })
            });
            if only_member_receiver && locals.is_iterator_typed(ir, slot) {
                calls.insert(init);
            }
        }
        calls
    }

    /// The class `construction` builds, when its object could live in a frame: a final class
    /// directly under `Any`, built through its primary constructor with every argument supplied,
    /// whose constructor does nothing but store its parameters. Such a constructor never lets
    /// `this` out, so the object is reachable only through the local it initializes.
    fn frame_class(&self, construction: ExprId, runs_constructor: bool) -> Option<ClassId> {
        let IrExpr::New {
            internal,
            ctor_params: None,
            defaults,
            default_prefix_count: 0,
            ..
        } = self.file.ir.expr(construction)
        else {
            return None;
        };
        if !defaults.is_empty() || super::type_checks::is_runtime_constructed(self.file, *internal)
        {
            return None;
        }
        let class = self.file.ir.class_id_by_name(*internal)?;
        let declaration = &self.file.ir.classes[class as usize];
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
        // The constructor may run property initializers and `init` blocks as long as they only
        // read and write the object's own fields: `this` (value 0) never reaches a call.
        // Only a placement that calls the constructor itself (a stack slot) may leave initializers
        // to it; the scalar frame placement copies the arguments into fields and runs nothing.
        let init_keeps_this = declaration.init_body.is_none_or(|body| {
            runs_constructor
                && LocalUses::of(self.file.ir, body)
                    .uses
                    .get(&0)
                    .into_iter()
                    .flatten()
                    .all(|&(read, reader)| match self.file.ir.expr(reader) {
                        IrExpr::GetField { receiver, .. } => *receiver == read,
                        IrExpr::SetField {
                            receiver, value, ..
                        } => *receiver == read && *value != read,
                        _ => false,
                    })
        });
        let only_stores_parameters = init_keeps_this
            && declaration.constructor_prefix_count == 0
            && declaration.pre_super_param_fields.is_empty()
            && declaration.super_args.is_empty()
            && super::super::super::intrinsics::is_any(declaration.superclass);
        (plain
            && only_stores_parameters
            && !self.file.values.is_value_class(*internal)
            && self.file.classes[class as usize].constructor.is_some())
        .then_some(class)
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
