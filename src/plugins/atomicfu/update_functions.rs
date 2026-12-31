//! The JVM lowering of atomicfu's update functions (`loop`, `update`, `getAndUpdate`,
//! `updateAndGet`) on an atomic property, as kotlinc's `AtomicfuJvmIrTransformer` lowers them.
//!
//! The library's functions operate on the atomic wrapper, which has no run-time class once the
//! file's atomics are lowered. kotlinc gives the class that calls one a private synthetic inline
//! function per update function and value representation, operating through the property's field
//! updater instead, and calls it with the updater and the instance:
//!
//! ```text
//! private final synthetic inline void loop$atomicfu$ATOMIC_FIELD_UPDATER$Int(
//!     AtomicIntegerFieldUpdater handler$atomicfu, Object obj$atomicfu,
//!     Function1<? super Integer, Unit> action$atomicfu) {
//!     while (true) { val cur = handler$atomicfu.get(obj$atomicfu); action$atomicfu(cur) }
//! }
//! ```
//!
//! `update` and its siblings read the value, compute the new one, and return once
//! `compareAndSet` stores it: `update` with no value, `getAndUpdate` with the old one and
//! `updateAndGet` with the new. On an atomic array's element the function takes the array and the
//! element's index in the updater's and the instance's place (`loop$atomicfu$ATOMIC_ARRAY$Int`).
//! The generated functions have no source lines.

use super::field_updaters::{call, member, operation_result, LoweredUpdater};
use super::source_facts::{AtomicValue, ExtensionHandler};
use crate::fx_hash::HashMap;
use crate::ir::{ExprId, FunId, IrConst, IrExpr, IrFile, IrParameterIdentity};
use crate::plugins::runtime_declarations::BoundRuntimeFunction;
use crate::types::{InlineExpansionMode, InlineParameterModifier, Ty};

/// An update function of `kotlinx.atomicfu`, which takes the atomic as its receiver and a
/// function of its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum UpdateFunction {
    Loop,
    Update,
    GetAndUpdate,
    UpdateAndGet,
}

impl UpdateFunction {
    pub(super) fn named(name: &str) -> Option<Self> {
        Some(match name {
            "loop" => Self::Loop,
            "update" => Self::Update,
            "getAndUpdate" => Self::GetAndUpdate,
            "updateAndGet" => Self::UpdateAndGet,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::Loop => "loop",
            Self::Update => "update",
            Self::GetAndUpdate => "getAndUpdate",
            Self::UpdateAndGet => "updateAndGet",
        }
    }
}

/// A call of an update function on an atomic property or an atomic array's element, in a member
/// function of its class.
pub(super) struct UpdateCall {
    pub(super) expression: ExprId,
    /// The member function the call is made in.
    pub(super) caller: FunId,
    pub(super) function: UpdateFunction,
    /// Its atomic, an index into the file's updaters.
    pub(super) updater: usize,
    /// The call's read of the atomic, which becomes the read of its handler.
    pub(super) read: ExprId,
    pub(super) instance: ExprId,
    /// The index of the array element the call updates.
    pub(super) index: Option<ExprId>,
    /// The function of the value the call passes.
    pub(super) action: ExprId,
    /// The handler's `get` and `compareAndSet`.
    pub(super) get: BoundRuntimeFunction,
    pub(super) compare_and_set: BoundRuntimeFunction,
}

pub(super) fn lower(ir: &mut IrFile, calls: &[UpdateCall], updaters: &[LoweredUpdater]) {
    let mut generated =
        HashMap::<(u32, UpdateFunction, ExtensionHandler, &'static str), FunId>::default();
    for update in calls {
        let updater = &updaters[update.updater];
        let key = (
            updater.class,
            update.function,
            updater.handler,
            updater.value.jvm_suffix(),
        );
        let function = match generated.get(&key) {
            Some(&function) => function,
            None => {
                let function = generate(ir, update, updater);
                generated.insert(key, function);
                function
            }
        };
        let selector = updater.read_handler(ir, update.read, update.instance, update.index);
        // The call is made in a member function of the atomic's class, whose `this` the generated
        // function is called on. kotlinc reads it at that function's declaration offsets.
        let this = ir.add_expr(IrExpr::GetValue(0));
        ir.clear_position(this);
        if let Some(line) = ir.function_position(update.caller).header_line() {
            ir.position_generated_tree(this, line);
        }
        let index = ir.classes[updater.class as usize]
            .methods
            .iter()
            .position(|&method| method == function)
            .expect("the generated function is a method of the atomic's class");
        ir.exprs[update.expression as usize] = IrExpr::MethodCall {
            class: updater.class,
            index: index as u32,
            receiver: this,
            args: vec![Some(update.read), Some(selector), Some(update.action)],
            type_arguments: Box::default(),
        };
        // The call passes the generated function's declared parameters.
        let declared = ir.functions[function as usize]
            .params
            .clone()
            .into_boxed_slice();
        ir.call_declared_params.insert(update.expression, declared);
        ir.call_declared_ret
            .insert(update.expression, ir.functions[function as usize].ret);
        ir.record_compiled_inline_call(update.expression, function);
    }
}

/// The function `update` calls, declared after the class's own functions as kotlinc adds it.
fn generate(ir: &mut IrFile, update: &UpdateCall, updater: &LoweredUpdater) -> FunId {
    let shape = shape(
        ir,
        update.function,
        updater.value,
        updater.handler,
        &update.get,
        &update.compare_and_set,
        Placement::Member,
    );
    let class = updater.class;
    let owner = ir.classes[class as usize].fq_name;
    let function = member(
        ir,
        owner,
        shape.name.clone(),
        shape.params.clone(),
        shape.ret,
        shape.body,
    );
    ir.classes[class as usize].methods.push(function);
    shape.declare(ir, function);
    function
}

/// Where an update function's generated function is declared, which numbers its values.
#[derive(Clone, Copy)]
pub(super) enum Placement {
    /// A member of the class whose atomic it updates, whose value 0 is its receiver.
    Member,
    /// A static function of a file.
    File,
}

/// An update function's generated function: its name, signature and body, before it is declared
/// as a member of a class or as a function of a file.
pub(super) struct UpdateShape {
    pub(super) name: String,
    pub(super) params: Vec<Ty>,
    pub(super) ret: Ty,
    pub(super) body: ExprId,
    identities: Vec<IrParameterIdentity>,
}

impl UpdateShape {
    /// Publish `function`, which has this shape, as kotlinc does: a private synthetic inline
    /// function whose lines are none, yet which names its parameters.
    pub(super) fn declare(&self, ir: &mut IrFile, function: FunId) {
        ir.set_method_visibility(function, crate::types::Visibility::Private);
        ir.inline_fns.insert(function);
        // kotlinc's generated function has no source line, yet it names its receiver and parameters.
        ir.facts_mut(function).debug_locals = true;
        let parameters = ir
            .facts_mut(function)
            .params
            .get_or_insert_with(Default::default);
        parameters.identities.clone_from(&self.identities);
        let count = self.params.len();
        parameters.inline_modifiers = vec![InlineParameterModifier::None; count];
        parameters.expansion_modes = (0..count)
            .map(|index| {
                if index + 1 == count {
                    InlineExpansionMode::Splice
                } else {
                    InlineExpansionMode::Materialize
                }
            })
            .collect();
    }
}

pub(super) fn shape(
    ir: &mut IrFile,
    function: UpdateFunction,
    value: AtomicValue,
    handler: ExtensionHandler,
    get: &BoundRuntimeFunction,
    compare_and_set: &BoundRuntimeFunction,
    placement: Placement,
) -> UpdateShape {
    // A member's values follow its receiver; a function of a file starts at its handler.
    let first = match placement {
        Placement::Member => 1,
        Placement::File => 0,
    };
    let selector_values = u32::from(handler.selector().is_some());
    let (handler_slot, selector_slot) = (first, first + 1);
    let action_slot = first + 1 + selector_values;
    let (current_slot, updated_slot) = (action_slot + 1, action_slot + 2);
    // A reference atomic's function takes and returns the `Any?` its updater stores.
    let operand = match value {
        AtomicValue::Reference(_) => Ty::nullable(Ty::obj("kotlin/Any")),
        _ => value.ty(),
    };
    let action_ret = match function {
        UpdateFunction::Loop => Ty::Unit,
        _ => operand,
    };
    let action_ty = Ty::fun(vec![operand], action_ret);
    let ret = match function {
        UpdateFunction::Loop | UpdateFunction::Update => Ty::Unit,
        UpdateFunction::GetAndUpdate | UpdateFunction::UpdateAndGet => operand,
    };

    let read = |ir: &mut IrFile, value: u32| {
        let read = ir.add_expr(IrExpr::GetValue(value));
        ir.clear_position(read);
        read
    };
    let handler_value = read(ir, handler_slot);
    let selected = handler.selector().map(|_| read(ir, selector_slot));
    let current = call(ir, get, Some(handler_value), selected.into_iter().collect());
    // A reference atomic's current value stays the exact reference its field holds: the action
    // takes it erased, and `compareAndSet` compares that reference by identity, so narrowing it
    // to a primitive value would box a different object and never match.
    let current = if value.is_reference() {
        ir.call_declared_ret.insert(current, get.ret);
        current
    } else {
        operation_result(ir, current, get, value)
    };
    let current = ir.add_expr(IrExpr::Variable {
        index: current_slot,
        ty: operand,
        init: Some(current),
        named: false,
    });
    let action = read(ir, action_slot);
    let argument = read(ir, current_slot);
    let invoked = ir.add_expr(IrExpr::InvokeFunction {
        func: action,
        args: vec![argument],
        params: vec![operand],
        ret: action_ret,
        owner: None,

        stray_argument_end: false,
    });
    let statements = if function == UpdateFunction::Loop {
        vec![current, invoked]
    } else {
        let updated = ir.add_expr(IrExpr::Variable {
            index: updated_slot,
            ty: operand,
            init: Some(invoked),
            named: false,
        });
        let handler_value = read(ir, handler_slot);
        let selected = handler.selector().map(|_| read(ir, selector_slot));
        let expected = read(ir, current_slot);
        let expected = value.stored(ir, expected);
        let next = read(ir, updated_slot);
        let next = value.stored(ir, next);
        let stored = call(
            ir,
            compare_and_set,
            Some(handler_value),
            selected.into_iter().chain([expected, next]).collect(),
        );
        let result = match function {
            UpdateFunction::GetAndUpdate => Some(read(ir, current_slot)),
            UpdateFunction::UpdateAndGet => Some(read(ir, updated_slot)),
            UpdateFunction::Loop | UpdateFunction::Update => None,
        };
        let returned = ir.add_expr(IrExpr::Return(result));
        let completed = ir.add_expr(IrExpr::When {
            branches: vec![(Some(stored), returned)],
            origin: crate::ir::IrWhenOrigin::Synthesized,
        });
        vec![current, updated, completed]
    };
    let iteration = ir.add_expr(IrExpr::Block {
        stmts: statements,
        value: None,
    });
    let forever = ir.add_expr(IrExpr::Const(IrConst::Boolean(true)));
    let repeated = ir.add_expr(IrExpr::While {
        cond: forever,
        body: iteration,
        update: None,
        post_test: false,
        label: None,
        inline_return_frame: false,
    });
    let body = ir.add_expr(IrExpr::Block {
        stmts: vec![repeated],
        value: None,
    });
    for expression in crate::ir::value_namespace_expressions(ir, body) {
        ir.clear_position(expression);
    }

    let name = format!(
        "{}$atomicfu${}${}",
        function.name(),
        handler.name(),
        value.jvm_suffix()
    );
    let handler_ty = Ty::obj_name(handler.class(value));
    let selector = handler.selector();
    UpdateShape {
        name,
        params: std::iter::once(handler_ty)
            .chain(selector.map(|(_, ty)| ty))
            .chain([action_ty])
            .collect(),
        ret,
        body,
        identities: std::iter::once(IrParameterIdentity::producer_value("handler$atomicfu"))
            .chain(selector.map(|(name, _)| IrParameterIdentity::producer_value(name)))
            .chain([IrParameterIdentity::producer_value("action$atomicfu")])
            .collect(),
    }
}
