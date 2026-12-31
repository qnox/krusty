//! What the atomicfu transform needs from one checked file, recorded at the handoff.
//!
//! An atomic is a property whose type is one of `kotlinx.atomicfu`'s atomic classes. Each one the
//! transform lowers is recorded with the store that initializes it and every operation the file
//! applies to it. A JVM compilation also records the field-updater declarations those operations
//! become; Wasm and Native record the value field itself. A file
//! that uses an atomic in any form this implementation does not lower is rejected here, with the
//! construct's position, so it is never compiled to a different program than kotlinc's.

use crate::compilation_target::CompilationTarget;
use crate::diag::Span;
use crate::fx_hash::HashMap;
use crate::ir::{
    for_each_child, Callee, ClassId, ExprId, FunId, IrCheckedOperation, IrExpr, IrFile,
};
use crate::plugins::runtime_declarations::{
    BoundRuntimeFunction, PluginRuntime, RuntimeDeclaration, RuntimeFunction, RuntimeRequirement,
};
use crate::plugins::{PluginRejection, PluginSourceView};
use crate::types::{type_name, wk, Ty, TypeName, Visibility};

pub(super) const PACKAGE: &str = "kotlinx/atomicfu";
const FIELD_UPDATERS: &str = "java/util/concurrent/atomic";

/// The atomicfu facts of one file.
pub struct AtomicfuFileFacts {
    pub(super) updaters: Vec<JvmAtomic>,
    pub(super) operations: Vec<UpdaterOperation>,
    pub(super) extensions: Vec<AtomicExtension>,
    pub(super) extension_calls: Vec<ExtensionCall>,
    pub(super) update_calls: Vec<super::update_functions::UpdateCall>,
}

/// An inline extension function of an atomic, which the JVM transform replaces by one function
/// per representation its receiver can have, as kotlinc's does.
pub(super) struct AtomicExtension {
    pub(super) function: FunId,
    pub(super) value: AtomicValue,
    /// The operations its body applies to its receiver, on the JVM.
    pub(super) operations: Vec<ExtensionOperation>,
    /// The update functions (`loop`, `update`, …) its body applies to its receiver.
    pub(super) updates: Vec<ExtensionUpdate>,
    /// The calls its body makes of another atomic extension on its receiver.
    pub(super) forwards: Vec<ExtensionForward>,
}

/// A call of an atomic extension made on another atomic extension's own receiver. Each
/// specialization of the caller calls the same specialization of the callee with its own handler
/// and selector.
pub(super) struct ExtensionForward {
    pub(super) expression: ExprId,
    /// The called extension, an index into [`AtomicfuFileFacts::extensions`].
    pub(super) callee: usize,
    /// The call's read of the caller's receiver, or of a lambda's capture of it.
    pub(super) receiver: ExprId,
    /// The lambdas of the caller's body that enclose the read, outermost first.
    pub(super) lambdas: Vec<ExprId>,
}

/// One operation an atomic extension applies to its receiver.
pub(super) struct ExtensionOperation {
    pub(super) expression: ExprId,
    /// Its receiver's read, which is the extension's receiver or a lambda's capture of it.
    pub(super) receiver: ExprId,
    /// The lambdas of the extension's body that enclose the receiver's read, outermost first.
    pub(super) lambdas: Vec<ExprId>,
    pub(super) arguments: Vec<ExprId>,
    /// The function each of [`EXTENSION_HANDLERS`] calls for it, in that order.
    pub(super) functions: Vec<BoundRuntimeFunction>,
}

/// A read of an atomic extension's receiver: the receiver itself, or the capture of it a lambda of
/// the extension's body reads.
#[derive(Clone)]
struct ExtensionReceiver {
    /// The extension, an index into [`AtomicfuFileFacts::extensions`].
    extension: usize,
    read: ExprId,
    /// The lambdas of the extension's body that enclose the read, outermost first.
    lambdas: Vec<ExprId>,
    /// Whether the read is in a lambda's implementation function, which copies of the extension's
    /// body do not map expression by expression.
    implementation: bool,
    /// Whether a lambda enclosing the read is passed where the callee does not inline it, so it
    /// stays a function value that keeps the atomicfu runtime's wrapper.
    materialized: bool,
}

/// One update function an atomic extension applies to its receiver.
pub(super) struct ExtensionUpdate {
    pub(super) expression: ExprId,
    pub(super) receiver: ExprId,
    pub(super) lambdas: Vec<ExprId>,
    pub(super) function: super::update_functions::UpdateFunction,
    /// The function of the atomic's value the call passes.
    pub(super) action: ExprId,
    /// The `get` and `compareAndSet` each of [`EXTENSION_HANDLERS`] calls, in that order.
    pub(super) get: Vec<BoundRuntimeFunction>,
    pub(super) compare_and_set: Vec<BoundRuntimeFunction>,
}

/// A call of an atomic extension on an atomic property, which calls the extension's field-updater
/// function with the property's updater and instance.
pub(super) struct ExtensionCall {
    pub(super) expression: ExprId,
    /// Its extension, an index into [`AtomicfuFileFacts::extensions`].
    pub(super) extension: usize,
    /// Its atomic, an index into [`AtomicfuFileFacts::updaters`].
    pub(super) updater: usize,
    /// The call's read of the atomic, which becomes the read of its handler.
    pub(super) read: ExprId,
    pub(super) instance: ExprId,
    /// The element of an atomic array the call's receiver is.
    pub(super) index: Option<ExprId>,
}

/// A representation the JVM transform gives an atomic extension's receiver: a field updater with
/// the instance it updates, a boxed `java.util.concurrent.atomic` atomic, or an atomic array with
/// an index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum ExtensionHandler {
    FieldUpdater,
    Boxed,
    Array,
}

/// The functions kotlinc makes of an atomic extension, in the order it declares them.
pub(super) const EXTENSION_HANDLERS: [ExtensionHandler; 3] = [
    ExtensionHandler::FieldUpdater,
    ExtensionHandler::Boxed,
    ExtensionHandler::Array,
];

impl ExtensionHandler {
    /// The part of the function's name that names the handler.
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::FieldUpdater => "ATOMIC_FIELD_UPDATER",
            Self::Boxed => "BOXED_ATOMIC",
            Self::Array => "ATOMIC_ARRAY",
        }
    }

    /// The `java.util.concurrent.atomic` class of the handler for `value`.
    pub(super) fn class(self, value: AtomicValue) -> TypeName {
        if self == Self::FieldUpdater {
            return value.updater();
        }
        let element = match value {
            AtomicValue::Int => "Integer",
            AtomicValue::Long => "Long",
            // There is no `java.util.concurrent.atomic` array of Booleans: kotlinc stores a
            // Boolean array's elements as the Int 1 or 0, as it stores a Boolean atomic's value.
            AtomicValue::Boolean if self == Self::Array => "Integer",
            AtomicValue::Boolean => "Boolean",
            AtomicValue::Reference(_) => "Reference",
        };
        let suffix = if self == Self::Array { "Array" } else { "" };
        type_name(&format!("{FIELD_UPDATERS}/Atomic{element}{suffix}"))
    }

    /// The parameter the handler's functions take before an operation's own, and the function
    /// takes after the handler: the instance a field updater updates, or an array's index.
    pub(super) fn selector(self) -> Option<(&'static str, Ty)> {
        match self {
            Self::FieldUpdater => {
                Some(("obj$atomicfu", Ty::platform_nullable(Ty::obj("kotlin/Any"))))
            }
            Self::Boxed => None,
            Self::Array => Some(("index$atomicfu", Ty::Int)),
        }
    }
}

/// How a non-JVM target stores an `Int` or `Long` atomic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SelectedRepresentation {
    Jvm,
    Direct(FieldRepresentation),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FieldRepresentation {
    /// A plain value field, as the wasm atomicfu runtime updates `AtomicInt.value`.
    WasmValue,
    /// A naturally aligned integer field updated with atomic instructions.
    NativeAtomic,
}

/// An atomic property lowered to its value field, or an atomic array lowered to a field holding
/// an array of its elements' values.
#[derive(Clone, Copy)]
pub(super) struct DirectAtomic {
    pub(super) class: ClassId,
    pub(super) field: u32,
    pub(super) value: AtomicValue,
    pub(super) array: bool,
    /// The constructor's store of the property's initializer, and the value the `atomic(…)` call
    /// it stores wraps, or the size of the array.
    pub(super) initializer: (ExprId, ExprId),
}

/// One operation on an atomic, with the receiver and arguments still in call order.
pub(super) struct DirectOperation {
    pub(super) expression: ExprId,
    pub(super) instance: ExprId,
    /// The element of an atomic array the operation applies to, evaluated after the instance.
    pub(super) index: Option<ExprId>,
    pub(super) arguments: Vec<ExprId>,
    pub(super) class: ClassId,
    pub(super) field: u32,
    pub(super) value: AtomicValue,
    pub(super) op: AtomicOp,
    /// A delegated property's accessor applies the operation to its own instance and parameter,
    /// which nothing can change between naming and using them.
    pub(super) delegated: bool,
}

/// An atomic class's operation, independent of the target representation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AtomicOp {
    Get,
    Set,
    CompareAndSet,
    GetAndSet,
    GetAndAdd,
    AddAndGet,
    GetAndIncrement,
    IncrementAndGet,
    GetAndDecrement,
    DecrementAndGet,
    /// The size of an atomic array, which only the Wasm runtime's class answers
    /// ([`crate::kotlin_version::Quirk::WasmAtomicArrayAnswersItsSize`]): kotlinc's transforms
    /// lower no other read of an atomic array but its elements'.
    Size,
}

/// An atomic property of a class lowered on the JVM: an atomic, which becomes a volatile field and
/// a static field updater, or an atomic array, which becomes a `java.util.concurrent.atomic` array.
pub(super) struct JvmAtomic {
    pub(super) class: ClassId,
    /// Its index among the class's properties.
    pub(super) property: usize,
    /// The atomic's value, or each element's of an atomic array.
    pub(super) value: AtomicValue,
    /// The constructor's store of the property's initializer, and the value the `atomic(…)` call
    /// it stores wraps, or the size of the array.
    pub(super) initializer: (ExprId, ExprId),
    pub(super) handler: JvmHandler,
}

/// The `java.util.concurrent.atomic` handler of a [`JvmAtomic`].
pub(super) enum JvmHandler {
    /// A field updater, made by `newUpdater(Class, String)` of the updater class.
    FieldUpdater {
        new_updater: BoundRuntimeFunction,
    },
    Array,
}

impl JvmHandler {
    pub(super) fn kind(&self) -> ExtensionHandler {
        match self {
            Self::FieldUpdater { .. } => ExtensionHandler::FieldUpdater,
            Self::Array => ExtensionHandler::Array,
        }
    }
}

/// One operation on an atomic property or an atomic array's element, which becomes a call of its
/// handler.
pub(super) struct UpdaterOperation {
    /// The operation, which the transform replaces in place.
    pub(super) expression: ExprId,
    /// Its atomic, an index into [`AtomicfuFileFacts::updaters`].
    pub(super) updater: usize,
    /// The operation's read of the atomic, or of the array's element, which becomes the read of
    /// its handler.
    pub(super) read: ExprId,
    /// The instance whose atomic the operation applies to.
    pub(super) instance: ExprId,
    /// The index of the array element the operation applies to.
    pub(super) index: Option<ExprId>,
    /// The operation's own arguments.
    pub(super) arguments: Vec<ExprId>,
    /// The updater function the operation calls.
    pub(super) function: BoundRuntimeFunction,
    /// Whether the operation is the read of the atomic's `value`.
    pub(super) value_read: bool,
    /// The class whose member the operation is: the atomic's class, or a class nested in it,
    /// which reaches the updater through the atomic's class's `access$` accessor.
    pub(super) caller: ClassId,
}

/// The value an atomic holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AtomicValue {
    Int,
    Long,
    /// An `AtomicBoolean`'s value, stored as the `Int` 1 or 0, as kotlinc's transform stores it.
    Boolean,
    /// An `AtomicRef<T>`'s value, of the type argument `T`.
    Reference(Ty),
}

impl AtomicValue {
    /// The type of the atomic's value, as the source reads and writes it.
    pub(super) fn ty(self) -> Ty {
        match self {
            Self::Int => Ty::Int,
            Self::Long => Ty::Long,
            Self::Boolean => Ty::Boolean,
            Self::Reference(value) => value,
        }
    }

    /// The type of the field that stores the value: a reference is stored as the `Any?` it is
    /// whatever its type argument, boxed when that is a primitive, as the atomicfu runtimes store
    /// it, and an updater's reads return it.
    pub(super) fn storage(self) -> Ty {
        match self {
            Self::Int | Self::Long => self.ty(),
            Self::Boolean => Ty::Int,
            Self::Reference(_) => Ty::nullable(Ty::obj("kotlin/Any")),
        }
    }

    /// The type a field updater's functions take and return the value as: a reference updater's
    /// are generic Java functions, whose value is a platform `Any`.
    fn updater_operand(self) -> Ty {
        match self {
            Self::Int | Self::Long | Self::Boolean => self.storage(),
            Self::Reference(_) => Ty::platform_nullable(Ty::obj("kotlin/Any")),
        }
    }

    /// The `java.util.concurrent.atomic` field updater for a field holding the value.
    pub(super) fn updater(self) -> TypeName {
        type_name(&format!(
            "{FIELD_UPDATERS}/{}",
            match self {
                Self::Int | Self::Boolean => "AtomicIntegerFieldUpdater",
                Self::Long => "AtomicLongFieldUpdater",
                Self::Reference(_) => "AtomicReferenceFieldUpdater",
            }
        ))
    }

    /// `value` as the field stores it: a reference atomic's value widened to the `Any?` it is
    /// stored as, which boxes a primitive type argument, and a Boolean's as
    /// `if (value) 1 else 0`.
    pub(super) fn stored(self, ir: &mut IrFile, value: ExprId) -> ExprId {
        match self {
            Self::Int | Self::Long => value,
            Self::Boolean => {
                if let IrExpr::Const(crate::ir::IrConst::Boolean(constant)) =
                    ir.exprs[value as usize]
                {
                    return ir.add_expr(IrExpr::Const(crate::ir::IrConst::Int(constant.into())));
                }
                let one = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Int(1)));
                let zero = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Int(0)));
                let stored = ir.add_expr(IrExpr::When {
                    branches: vec![(Some(value), one), (None, zero)],
                    origin: crate::ir::IrWhenOrigin::Synthesized,
                });
                ir.set_logical_type(stored, Ty::Int);
                stored
            }
            Self::Reference(_) => ir.add_expr(IrExpr::type_op(
                crate::ir::IrTypeOp::ImplicitCoercion,
                value,
                self.storage(),
            )),
        }
    }

    /// A Boolean atomic's stored `Int` `value` read as the Boolean it stands for, `value == 1`,
    /// as kotlinc's transform reads it. Any other atomic's value is read as it is stored.
    pub(super) fn boolean_read(self, ir: &mut IrFile, value: ExprId) -> ExprId {
        if self != Self::Boolean {
            return value;
        }
        // The stored value is the `Int` a backend compares as that scalar.
        ir.set_logical_type_if_absent(value, Ty::Int);
        let one = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Int(1)));
        ir.add_expr(IrExpr::primitive_bin_op(crate::ir::IrBinOp::Eq, value, one))
    }

    /// The part of an atomic extension's function names that names the value's representation.
    pub(super) fn jvm_suffix(self) -> &'static str {
        match self {
            Self::Int => "Int",
            Self::Long => "Long",
            Self::Boolean => "Boolean",
            Self::Reference(_) => "Any",
        }
    }

    /// Whether the value is a number the arithmetic operations apply to.
    fn is_numeric(self) -> bool {
        matches!(self, Self::Int | Self::Long)
    }

    /// Whether this is an `AtomicRef<T>`, whose updater stores an erased `Any?`.
    pub(super) fn is_reference(self) -> bool {
        matches!(self, Self::Reference(_))
    }
}

/// How the transform treats a type of `kotlinx.atomicfu`.
enum AtomicType {
    Lowered(AtomicValue),
    /// An atomic array, with the value of each of its elements.
    Array(AtomicValue),
}

/// The atomic classes of `kotlinx.atomicfu`.
const ATOMIC_CLASSES: [&str; 8] = [
    "AtomicInt",
    "AtomicLong",
    "AtomicBoolean",
    "AtomicRef",
    "AtomicIntArray",
    "AtomicLongArray",
    "AtomicBooleanArray",
    "AtomicArray",
];

fn is_atomic_class(classifier: TypeName) -> bool {
    ATOMIC_CLASSES
        .into_iter()
        .any(|name| classifier == type_name(&format!("{PACKAGE}/{name}")))
}

/// Whether `owner` is one of atomicfu's atomic classes, whose members the plugin replaces at every
/// call, as kotlinc's plugin does before its inliner runs. A function of the package that takes an
/// atomic (`loop`, `update`, …) operates through those members.
/// Whether `owner` is the `kotlinx.atomicfu` package, whose inline functions (`loop`, `update`, …)
/// operate on an atomic the plugin lowers.
pub(super) fn is_atomicfu_package(owner: crate::types::SemanticCallableOwner) -> bool {
    matches!(owner, crate::types::SemanticCallableOwner::Package(package) if package == type_name(PACKAGE))
}

pub(super) fn declares_atomics(owner: crate::types::SemanticCallableOwner) -> bool {
    matches!(
        owner,
        crate::types::SemanticCallableOwner::Classifier(classifier) if is_atomic_class(classifier)
    )
}

fn atomic_type(ty: Ty) -> Option<AtomicType> {
    let classifier = ty.obj_internal()?;
    let atomic = |name: &str| classifier == type_name(&format!("{PACKAGE}/{name}"));
    Some(if atomic("AtomicInt") {
        AtomicType::Lowered(AtomicValue::Int)
    } else if atomic("AtomicLong") {
        AtomicType::Lowered(AtomicValue::Long)
    } else if atomic("AtomicBoolean") {
        AtomicType::Lowered(AtomicValue::Boolean)
    } else if atomic("AtomicRef") {
        match ty.type_args() {
            [value] => AtomicType::Lowered(AtomicValue::Reference(*value)),
            _ => return None,
        }
    } else if atomic("AtomicIntArray") {
        AtomicType::Array(AtomicValue::Int)
    } else if atomic("AtomicLongArray") {
        AtomicType::Array(AtomicValue::Long)
    } else if atomic("AtomicBooleanArray") {
        AtomicType::Array(AtomicValue::Boolean)
    } else if atomic("AtomicArray") {
        // An `AtomicArray<T>`'s elements are `AtomicRef<T?>`s.
        match ty.type_args() {
            [element] => AtomicType::Array(AtomicValue::Reference(Ty::nullable(*element))),
            _ => return None,
        }
    } else {
        return None;
    })
}

/// An operation of an atomic class, by the updater function it becomes and the parameters that
/// function takes after the updated instance. `value` is the atomic's property: a read with no
/// arguments, a write with one.
/// The operation a delegated property's accessor applies to its atomic: `getValue(thisRef,
/// property)` reads the value, `setValue(thisRef, property, value)` writes it. The receiver and
/// the property reference only identify the property, whose storage the atomic already is.
fn delegated_operation(name: &str, arguments: &[ExprId]) -> Option<(AtomicOp, Vec<ExprId>)> {
    match (name, arguments) {
        ("getValue", [_, _]) => Some((AtomicOp::Get, Vec::new())),
        ("setValue", [_, _, value]) => Some((AtomicOp::Set, vec![*value])),
        _ => None,
    }
}

fn direct_operation(name: &str, arguments: usize) -> Option<AtomicOp> {
    Some(match (name, arguments) {
        ("value", 0) => AtomicOp::Get,
        ("value", 1) | ("lazySet", 1) => AtomicOp::Set,
        ("compareAndSet", 2) => AtomicOp::CompareAndSet,
        ("getAndSet", 1) => AtomicOp::GetAndSet,
        ("getAndAdd", 1) => AtomicOp::GetAndAdd,
        ("addAndGet", 1) => AtomicOp::AddAndGet,
        ("getAndIncrement", 0) => AtomicOp::GetAndIncrement,
        ("incrementAndGet", 0) => AtomicOp::IncrementAndGet,
        ("getAndDecrement", 0) => AtomicOp::GetAndDecrement,
        ("decrementAndGet", 0) => AtomicOp::DecrementAndGet,
        _ => return None,
    })
}

fn updater_function(
    name: &str,
    arguments: usize,
    value: Ty,
) -> Option<(&'static str, Vec<Ty>, Ty)> {
    Some(match name {
        "value" if arguments == 0 => ("get", vec![], value),
        "value" => ("set", vec![value], Ty::Unit),
        "lazySet" => ("set", vec![value], Ty::Unit),
        "compareAndSet" => ("compareAndSet", vec![value, value], Ty::Boolean),
        "getAndSet" => ("getAndSet", vec![value], value),
        "getAndIncrement" => ("getAndIncrement", vec![], value),
        "getAndDecrement" => ("getAndDecrement", vec![], value),
        "incrementAndGet" => ("incrementAndGet", vec![], value),
        "decrementAndGet" => ("decrementAndGet", vec![], value),
        "getAndAdd" => ("getAndAdd", vec![value], value),
        "addAndGet" => ("addAndGet", vec![value], value),
        _ => return None,
    })
}

/// The operations an atomic's surface names, by name and argument count.
const SURFACE_OPERATIONS: [(&str, usize); 11] = [
    ("value", 0),
    ("value", 1),
    ("lazySet", 1),
    ("compareAndSet", 2),
    ("getAndSet", 1),
    ("getAndIncrement", 0),
    ("getAndDecrement", 0),
    ("incrementAndGet", 0),
    ("decrementAndGet", 0),
    ("getAndAdd", 1),
    ("addAndGet", 1),
];

/// The operations of an `AtomicRef`, which has no arithmetic.
const REFERENCE_OPERATIONS: [(&str, usize); 5] = [
    ("value", 0),
    ("value", 1),
    ("lazySet", 1),
    ("compareAndSet", 2),
    ("getAndSet", 1),
];

/// `newUpdater(Class, String)` of the updater class for `value`, or a reference updater's
/// `newUpdater(Class, Class, String)`, whose second class is the field's.
fn new_updater_function(value: AtomicValue) -> RuntimeFunction {
    let updater = value.updater();
    let class = Ty::platform_nullable(Ty::obj("java/lang/Class"));
    let classes = if value.is_reference() { 2 } else { 1 };
    // `static <U> newUpdater(Class<U>, String)` declares its result over its own type variables,
    // `<U, W>` for a reference updater, each bounded by the platform `Any`.
    let variables: Vec<Ty> = ["U", "W"][..classes]
        .iter()
        .map(|name| Ty::ty_param(name, Ty::platform_nullable(Ty::obj("kotlin/Any"))))
        .collect();
    RuntimeFunction {
        declaration: RuntimeDeclaration::Static(updater),
        name: "newUpdater",
        params: std::iter::repeat_n(class, classes)
            .chain([Ty::platform_nullable(Ty::String)])
            .collect(),
        ret: Ty::platform_nullable(Ty::obj_args_name(updater, &variables)),
        appended: Vec::new(),
    }
}

/// The function of `handler`'s class an atomic operation of `value` calls, with the parameter the
/// handler selects the value by.
fn handler_function(
    handler: ExtensionHandler,
    value: AtomicValue,
    name: &str,
    arguments: usize,
) -> Option<RuntimeFunction> {
    if !value.is_numeric() && !REFERENCE_OPERATIONS.contains(&(name, arguments)) {
        return None;
    }
    let operand = value.updater_operand();
    let (function, params, mut ret) = updater_function(name, arguments, operand)?;
    if value.is_reference() && ret == operand {
        // A reference handler's class declares the value it returns as its own type variable
        // (`AtomicReferenceFieldUpdater<T, V>` and `AtomicReference<V>` return `V`,
        // `AtomicReferenceArray<E>` returns `E`); its parameters are the erased `Any!`.
        let variable = if handler == ExtensionHandler::Array {
            "E"
        } else {
            "V"
        };
        ret = Ty::platform_nullable(Ty::ty_param(variable, Ty::nullable(Ty::obj("kotlin/Any"))));
    }
    let selector = handler.selector().map(|(_, ty)| ty);
    Some(RuntimeFunction {
        declaration: RuntimeDeclaration::Member(handler.class(value)),
        name: function,
        params: selector.into_iter().chain(params).collect(),
        ret,
        appended: Vec::new(),
    })
}

/// Every runtime function the lowering through field updaters may call.
pub(super) fn requirements() -> Vec<RuntimeRequirement> {
    let mut required = Vec::new();
    // A reference updater's functions take and return `Any?`, whatever the atomic's type argument.
    let reference = AtomicValue::Reference(Ty::nullable(Ty::obj("kotlin/Any")));
    for value in [AtomicValue::Int, AtomicValue::Long, reference] {
        required.push(new_updater_function(value).requirement());
        for handler in EXTENSION_HANDLERS {
            for (name, arguments) in SURFACE_OPERATIONS {
                let Some(function) = handler_function(handler, value, name, arguments) else {
                    continue;
                };
                let requirement = function.requirement();
                if !required.contains(&requirement) {
                    required.push(requirement);
                }
            }
        }
    }
    required
}

fn unsupported(what: &str) -> String {
    format!(
        "krusty's atomicfu compiler plugin does not support {what} yet; compile this module with \
         kotlinc"
    )
}

/// An atomic returned through an erased generic result (an element of an atomic array, the value
/// `atomic(null)` or `atomicArrayOfNulls` creates) is read at its declaration's slot; the plugin
/// recognizes the atomic itself, so the checked read over it becomes the atomic it reads.
fn release_atomic_result_coercions(ir: &mut IrFile) {
    let mut coercions = ir
        .declaration_result_coercions
        .iter()
        .copied()
        .collect::<Vec<_>>();
    coercions.sort_unstable();
    for coercion in coercions {
        let IrExpr::TypeOp {
            op: crate::ir::IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = &ir.exprs[coercion as usize]
        else {
            continue;
        };
        if atomic_type(*type_operand).is_none() {
            continue;
        }
        let arg = *arg;
        ir.exprs[coercion as usize] = ir.exprs[arg as usize].clone();
        ir.declaration_result_coercions.remove(&coercion);
        // The atomic is read at its own type, not at a declaration's erased slot.
        ir.call_declared_ret.remove(&arg);
    }
}

pub(super) fn record(
    ir: &mut IrFile,
    source: &PluginSourceView<'_>,
    runtime: &mut dyn PluginRuntime,
    rejections: &mut Vec<PluginRejection>,
    target: Option<CompilationTarget>,
) {
    release_atomic_result_coercions(ir);
    let mut recorder = Recorder {
        ir,
        source,
        runtime,
        rejections,
        target,
        updaters: Vec::new(),
        directs: Vec::new(),
        direct_operations: Vec::new(),
        direct_representation: None,
        by_property: HashMap::default(),
        by_delegate: HashMap::default(),
        delegates: Vec::new(),
        delegate_operations: Vec::new(),
        delegate_representation: None,
        bound: HashMap::default(),
        extensions: Vec::new(),
        bound_receivers: HashMap::default(),
        extension_calls: Vec::new(),
        update_calls: Vec::new(),
    };
    recorder.value_parameters();
    recorder.declarations();
    recorder.extension_declarations();
    let operations = recorder.operations();
    let delegates = std::mem::take(&mut recorder.delegates);
    let delegate_operations = std::mem::take(&mut recorder.delegate_operations);
    let delegate_representation = recorder.delegate_representation;
    let direct_representation = recorder.direct_representation;
    let directs = std::mem::take(&mut recorder.directs);
    let direct_operations = std::mem::take(&mut recorder.direct_operations);
    let updaters = std::mem::take(&mut recorder.updaters);
    let extensions = std::mem::take(&mut recorder.extensions);
    let extension_calls = std::mem::take(&mut recorder.extension_calls);
    let update_calls = std::mem::take(&mut recorder.update_calls);
    if let Some(representation) = delegate_representation {
        super::direct_fields::rewrite_delegates(
            ir,
            &delegates,
            &delegate_operations,
            representation,
            target == Some(CompilationTarget::Jvm),
        );
    }
    if let Some(representation) = direct_representation {
        // Every call of an atomic extension was expanded where it is made, so the declaration,
        // whose receiver no longer exists at run time, is not compiled.
        for extension in extensions {
            ir.inline_only_fns.insert(extension.function);
        }
        super::direct_fields::rewrite(ir, &directs, &direct_operations, representation);
        return;
    }
    if updaters.is_empty() && extensions.is_empty() {
        return;
    }
    ir.plugin_facts.record(AtomicfuFileFacts {
        updaters,
        operations,
        extensions,
        extension_calls,
        update_calls,
    });
}

/// The atomic an operation applies to: a lowered atomic of `instance`, or the element `index` of a
/// lowered atomic array.
#[derive(Clone, Copy)]
struct AtomicTarget {
    slot: usize,
    instance: ExprId,
    index: Option<ExprId>,
}

/// The atomic an operation's receiver binding held, and the read the binding held it by.
struct BoundRead {
    target: AtomicTarget,
    read: ExprId,
}

struct Recorder<'a, 'b> {
    ir: &'a mut IrFile,
    source: &'a PluginSourceView<'b>,
    runtime: &'a mut dyn PluginRuntime,
    rejections: &'a mut Vec<PluginRejection>,
    target: Option<CompilationTarget>,
    updaters: Vec<JvmAtomic>,
    directs: Vec<DirectAtomic>,
    direct_operations: Vec<DirectOperation>,
    direct_representation: Option<FieldRepresentation>,
    /// Each lowered atomic by its checked identity.
    by_property: HashMap<crate::ir::PropertyId, usize>,
    /// The atomics properties are delegated to (`var x by atomic(…)`), by the class and field
    /// holding the delegate, and the operations their accessors apply. A delegated atomic is its
    /// property's storage on every target, whatever representation the file's other atomics have.
    by_delegate: HashMap<(ClassId, u32), usize>,
    delegates: Vec<DirectAtomic>,
    delegate_operations: Vec<DirectOperation>,
    delegate_representation: Option<FieldRepresentation>,
    /// Each updater function selected so far.
    bound: HashMap<(TypeName, &'static str), BoundRuntimeFunction>,
    /// The file's inline extension functions of atomics.
    extensions: Vec<AtomicExtension>,
    /// Each operand binding of an atomic read retargeted to the atomic's instance, with the atomic,
    /// the read it held and the value holding the index of an atomic array's element.
    bound_receivers: HashMap<ExprId, (usize, ExprId, Option<u32>)>,
    extension_calls: Vec<ExtensionCall>,
    /// Each call of an atomicfu update function (`loop`, `update`, …) on an atomic property.
    update_calls: Vec<super::update_functions::UpdateCall>,
}

impl Recorder<'_, '_> {
    /// The representation this compilation lowers, or `None` when the target has none. A JVM
    /// compilation lowers through the `java.util.concurrent.atomic` class of `handler`.
    fn representation(
        &self,
        handler: ExtensionHandler,
        value: AtomicValue,
    ) -> Option<SelectedRepresentation> {
        match self.target {
            Some(CompilationTarget::WasmJs | CompilationTarget::WasmWasi) => Some(
                SelectedRepresentation::Direct(FieldRepresentation::WasmValue),
            ),
            Some(CompilationTarget::Native) => Some(SelectedRepresentation::Direct(
                FieldRepresentation::NativeAtomic,
            )),
            Some(CompilationTarget::Jvm)
                if self.runtime.classifier(handler.class(value)).is_some() =>
            {
                Some(SelectedRepresentation::Jvm)
            }
            Some(CompilationTarget::Jvm | CompilationTarget::Js) | None => None,
        }
    }

    fn reject(&mut self, span: Option<Span>, what: &str) {
        self.rejections.push(PluginRejection {
            refusal: true,
            span: span.unwrap_or(Span::new(0, 0)),
            message: unsupported(what),
        });
    }

    /// Whether a class permits its members to be published outside the module. The 2.4
    /// checker examines the immediate owner. The 2.5 checker uses the effective visibility of
    /// that owner, including every classifier that contains it.
    fn class_exports_atomics(&self, mut class_id: ClassId) -> bool {
        let effective = self.ir.atomicfu_checks_effective_property_visibility();
        loop {
            let class = &self.ir.classes[class_id as usize];
            let local = matches!(
                class.declaration_context,
                Some(
                    crate::ir::IrClassDeclarationContext::Executable
                        | crate::ir::IrClassDeclarationContext::ClassInitializer { .. }
                )
            ) || class.is_anonymous_object
                || class.is_enum_entry;
            let public = !local
                && self
                    .ir
                    .class_visibilities
                    .get(&class.fq_name_id())
                    .copied()
                    .unwrap_or(Visibility::Public)
                    .is_public_api();
            if !public && !class.applied_annotations.declares(wk::published_api()) {
                return false;
            }
            if !effective {
                return true;
            }
            let Some(crate::types::ClassifierDeclarationName::Nested { owner, .. }) =
                &class.declaration_name
            else {
                return true;
            };
            let Some(parent) = self
                .ir
                .classes
                .iter()
                .position(|candidate| candidate.fq_name_id() == *owner)
            else {
                return false;
            };
            class_id = u32::try_from(parent).expect("a class index fits its IR identity");
        }
    }

    fn reject_published(&mut self, id: crate::ir::PropertyId) -> bool {
        let property = &self.ir.checked_properties[&id];
        if property.is_script_result()
            || !(property.visibility.is_public_api()
                || property.annotations.contains(&wk::published_api()))
            || property
                .class
                .is_some_and(|class| !self.class_exports_atomics(class))
        {
            return false;
        }
        let source = property
            .declaration_source
            .expect("a checked source property retains its declaration coordinates");
        let declaration = self
            .source
            .text
            .get(source.declaration.lo as usize..source.declaration.hi as usize)
            .expect("checked declaration coordinates belong to the handoff source");
        self.rejections.push(PluginRejection {
            refusal: false,
            span: source.visibility_modifier.unwrap_or(source.name),
            message: publication_error(declaration),
        });
        // The official checker reports mutability independently, after publication.
        if property.is_mutable() {
            self.rejections.push(PluginRejection {
refusal: false,
                span: source.keyword,
                message: format!(
                    "Consider declaring `'{declaration}'` as a private val or internal val.\n\
                     If you need to declare a variable with accessors delegated to the atomic \
                     property value, you can use a delegated property declared within the same scope, e.g:\n\
                     ```\n\
                     private val _a = atomic<T>(initial) \n\
                     public var a: T by _a \n\
                     ```\n"
                ),
            });
        }
        true
    }

    fn value_parameters(&mut self) {
        if !self.ir.atomicfu_checks_value_parameters() {
            return;
        }
        for &(span, ty) in self.source.checked.value_parameters() {
            if matches!(ty.non_null().kind(), crate::types::TyKind::Obj(class, _) if is_atomic_class(class))
            {
                self.rejections.push(PluginRejection {
                    refusal: false,
                    span,
                    message:
                        "Function parameters with kotlinx.atomicfu.Atomic* types are unsupported."
                            .into(),
                });
            }
        }
    }

    /// Classify every atomic property the file declares.
    fn declarations(&mut self) {
        let mut checked = self
            .ir
            .checked_properties
            .iter()
            .map(|(&id, property)| (id, property.class, property.source_order))
            .collect::<Vec<_>>();
        checked.sort_by_key(|&(_, _, source_order)| source_order);
        for (id, class, source_order) in checked {
            let property = &self.ir.checked_properties[&id];
            let (span, ty, delegated) = (
                property.diagnostic_span,
                property.ty,
                property.delegate.is_some(),
            );
            let Some(atomic) = atomic_type(ty) else {
                continue;
            };
            // Publication is a source-language error even for an atomic representation this
            // partial transform does not lower. Do not replace it with a capability diagnostic.
            if self.reject_published(id) {
                continue;
            }
            let (value, array) = match atomic {
                AtomicType::Lowered(value) => (value, false),
                AtomicType::Array(value) => (value, true),
            };
            if delegated {
                self.reject(span, "a delegated atomic property");
                continue;
            }
            let Some(class) = class else {
                self.reject(span, "a top-level atomic property");
                continue;
            };
            let declaring = &self.ir.classes[class as usize];
            if declaring.is_object || declaring.is_interface {
                self.reject(span, "an atomic property of an object");
                continue;
            }
            let Some(index) = declaring
                .properties
                .iter()
                .position(|declared| declared.source_order == source_order)
            else {
                continue;
            };
            // kotlinc's checker refuses a `var` atomic: only the value inside it may change.
            if declaring.properties[index].is_var {
                self.reject(span, "a mutable atomic property");
                continue;
            }
            let Some(field) = declaring.properties[index].backing_field else {
                self.reject(span, "an atomic property without a backing field");
                continue;
            };
            let initializer = if array {
                super::atomic_arrays::initializer(self.ir, self.source, class, field)
            } else {
                self.initializer(class, field)
            };
            let Some(initializer) = initializer else {
                self.reject(
                    span,
                    if array {
                        "an atomic array not initialized by its constructor or atomicArrayOfNulls"
                    } else {
                        "an atomic property not initialized by atomic(value)"
                    },
                );
                continue;
            };
            // A JVM compilation with the `java.util.concurrent.atomic` field updaters and arrays
            // lowers through them. Wasm and Native lower the value field in their own
            // representations. Anything else is rejected.
            let handler = if array {
                ExtensionHandler::Array
            } else {
                ExtensionHandler::FieldUpdater
            };
            let Some(selected) = self.representation(handler, value) else {
                self.reject(
                    span,
                    if array {
                        "an atomic array without the JVM atomic array representation"
                    } else {
                        "an atomic property without the JVM field-updater representation"
                    },
                );
                continue;
            };
            if let SelectedRepresentation::Direct(representation) = selected {
                self.direct_representation = Some(representation);
                self.by_property.insert(id, self.directs.len());
                self.directs.push(DirectAtomic {
                    class,
                    field,
                    value,
                    array,
                    initializer,
                });
                continue;
            }
            let handler = if array {
                JvmHandler::Array
            } else {
                let Some(new_updater) = self.bind(new_updater_function(value), span) else {
                    continue;
                };
                JvmHandler::FieldUpdater { new_updater }
            };
            self.by_property.insert(id, self.updaters.len());
            self.updaters.push(JvmAtomic {
                class,
                property: index,
                value,
                initializer,
                handler,
            });
        }
        self.delegate_declarations();
    }

    /// Classify every property delegated to an atomic, `var x by atomic(initial)`. The delegate
    /// is the property's storage: kotlinc's transform keeps the value in that field, and the
    /// property's accessors read and write it directly.
    fn delegate_declarations(&mut self) {
        let representation = match self.target {
            Some(
                CompilationTarget::WasmJs | CompilationTarget::WasmWasi | CompilationTarget::Jvm,
            ) => Some(FieldRepresentation::WasmValue),
            Some(CompilationTarget::Native) => Some(FieldRepresentation::NativeAtomic),
            Some(CompilationTarget::Js) | None => None,
        };
        for class in 0..self.ir.classes.len() as ClassId {
            for field in 0..self.ir.classes[class as usize].fields.len() as u32 {
                let declared = &self.ir.classes[class as usize].fields[field as usize];
                if !declared.is_property_delegate() {
                    continue;
                }
                let Some(AtomicType::Lowered(value)) = atomic_type(declared.ty) else {
                    continue;
                };
                let Some(initializer) = self.initializer(class, field) else {
                    continue;
                };
                let Some(representation) = representation else {
                    let span = self.source.expression_span(self.ir, initializer.0);
                    self.reject(span, "a property delegated to an atomic on this target");
                    continue;
                };
                self.delegate_representation = Some(representation);
                self.by_delegate
                    .insert((class, field), self.delegates.len());
                self.delegates.push(DirectAtomic {
                    class,
                    field,
                    value,
                    array: false,
                    initializer,
                });
            }
        }
    }

    /// Classify every function the file declares on an atomic receiver. kotlinc's transform
    /// lowers an inline extension of a lowered atomic; anything else is rejected.
    fn extension_declarations(&mut self) {
        for function in 0..self.ir.functions.len() as FunId {
            if !self.ir.extension_receiver_fns.contains(&function) {
                continue;
            }
            let declaration = &self.ir.functions[function as usize];
            let Some(AtomicType::Lowered(value)) = declaration
                .params
                .first()
                .and_then(|&receiver| atomic_type(receiver))
            else {
                continue;
            };
            let span = self.function_span(function);
            if value == AtomicValue::Boolean {
                self.reject(span, "an extension function of an AtomicBoolean");
                continue;
            }
            if !self.ir.inline_fns.contains(&function) {
                self.reject(
                    span,
                    "an extension function of an atomic that is not inline",
                );
                continue;
            }
            if declaration.dispatch_receiver.is_some() || declaration.body.is_none() {
                self.reject(span, "an atomic extension function that is a member");
                continue;
            }
            let Some(selected) = self.representation(ExtensionHandler::FieldUpdater, value) else {
                self.reject(span, "an atomic extension function on this target");
                continue;
            };
            if let SelectedRepresentation::Direct(representation) = selected {
                self.direct_representation = Some(representation);
            }
            self.extensions.push(AtomicExtension {
                function,
                value,
                operations: Vec::new(),
                updates: Vec::new(),
                forwards: Vec::new(),
            });
        }
    }

    /// The source position of `function`'s declaration, for a diagnostic.
    fn function_span(&self, function: FunId) -> Option<Span> {
        let body = self.ir.functions[function as usize].body?;
        self.source.expression_span(self.ir, body)
    }

    /// The constructor's store of `field`, and the value of the `atomic(value)` call it stores.
    fn initializer(&self, class: ClassId, field: u32) -> Option<(ExprId, ExprId)> {
        let body = self.ir.classes[class as usize].init_body?;
        let IrExpr::Block { stmts, .. } = &self.ir.exprs[body as usize] else {
            return None;
        };
        stmts.iter().find_map(|&statement| {
            let IrExpr::SetField {
                class: stored,
                index,
                value,
                ..
            } = &self.ir.exprs[statement as usize]
            else {
                return None;
            };
            if (*stored, *index) != (class, field) {
                return None;
            }
            let IrExpr::Call { callee, args, .. } = &self.ir.exprs[*value as usize] else {
                return None;
            };
            let Callee::External { target, params, .. } = &**callee else {
                return None;
            };
            let declaration = self.source.checked.dependency_callable(*target)?;
            (declaration.owner == type_name(PACKAGE)
                && declaration.name == "atomic"
                && params.len() == 1
                && args.len() == 1)
                .then(|| (statement, args[0]))
        })
    }

    fn bind(
        &mut self,
        function: RuntimeFunction,
        span: Option<Span>,
    ) -> Option<BoundRuntimeFunction> {
        let owner = match function.declaration {
            RuntimeDeclaration::Package(owner)
            | RuntimeDeclaration::PackageExtension(owner)
            | RuntimeDeclaration::PackageExtensionGetter(owner)
            | RuntimeDeclaration::Member(owner)
            | RuntimeDeclaration::MemberGetter(owner)
            | RuntimeDeclaration::Static(owner)
            | RuntimeDeclaration::Constructor(owner) => owner,
        };
        if let Some(bound) = self.bound.get(&(owner, function.name)) {
            if bound.params == function.params {
                return Some(bound.clone());
            }
        }
        match self.runtime.function(&function) {
            Ok(bound) => {
                self.bound.insert((owner, function.name), bound.clone());
                Some(bound)
            }
            Err(error) => {
                self.rejections.push(PluginRejection {
                    refusal: true,
                    span: span.unwrap_or(Span::new(0, 0)),
                    message: format!("atomicfu cannot call `{}`: {error}", function.described()),
                });
                None
            }
        }
    }

    /// Whether `inner` is declared inside `outer`, at any depth.
    fn nested_in(&self, inner: ClassId, outer: ClassId) -> bool {
        let outer = self.ir.classes[outer as usize].fq_name;
        let mut owner = self.ir.classes[inner as usize].fq_name.exact_nested_owner();
        while let Some(name) = owner {
            if name == outer {
                return true;
            }
            owner = name.exact_nested_owner();
        }
        false
    }

    /// Every operation on a lowered atomic. An atomic read anywhere but as the receiver of an
    /// operation in a body of its own class is rejected, as is any operation this implementation
    /// does not lower.
    fn operations(&mut self) -> Vec<UpdaterOperation> {
        let live = live_expressions(self.ir);
        let ir = &*self.ir;
        let mut owner_of = vec![None; ir.exprs.len()];
        for (class, declaration) in ir.classes.iter().enumerate() {
            let roots = declaration
                .methods
                .iter()
                .filter_map(|&function| ir.functions[function as usize].body)
                .chain(declaration.init_body);
            for root in roots {
                let mut pending = vec![root];
                while let Some(expression) = pending.pop() {
                    owner_of[expression as usize] = Some(class as ClassId);
                    for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
                }
            }
        }
        let mut parents = HashMap::default();
        for parent in 0..ir.exprs.len() as ExprId {
            for_each_child(&ir.exprs, parent, &mut |child| {
                parents.insert(child, parent);
            });
        }
        // The extension each read of an atomic extension's receiver belongs to, and the lambdas of
        // its body that enclose the read: a lambda reaches the receiver through a capture of it.
        let mut extension_receivers = HashMap::default();
        for (extension, declaration) in self.extensions.iter().enumerate() {
            let Some(body) = ir.functions[declaration.function as usize].body else {
                continue;
            };
            for read in receiver_reads(ir, body) {
                extension_receivers.insert(
                    read.read,
                    ExtensionReceiver {
                        extension,
                        read: read.read,
                        materialized: read
                            .lambdas
                            .iter()
                            .any(|&lambda| !lambda_is_inlined(ir, lambda)),
                        lambdas: read.lambdas,
                        implementation: read.implementation,
                    },
                );
            }
        }
        let mut operations = Vec::new();
        let mut receivers = Vec::new();
        for expression in (0..self.ir.exprs.len() as ExprId)
            .filter(|&e| live.get(e as usize).copied().unwrap_or(false))
        {
            let Some((name, receiver, arguments)) = self.atomic_member(expression) else {
                continue;
            };
            let span = self.source.expression_span(self.ir, expression);
            if let Some(at) = extension_receivers.get(&receiver) {
                receivers.push(receiver);
                self.extension_operation(at.clone(), expression, &name, arguments, span);
                continue;
            }
            // A member of an atomic array itself: its element operator, whose atomic the
            // operation applying to it consumes, or its `size` where the release's platform
            // leaves the runtime's class in place (`WasmAtomicArrayAnswersItsSize`). kotlinc's
            // transforms reject any other.
            if let Some((slot, instance)) = self.array_read(receiver) {
                if self.element_read(expression).is_some() {
                    continue;
                }
                receivers.push(receiver);
                let size = (name.as_str(), arguments.len()) == ("size", 0)
                    && self
                        .target
                        .is_some_and(|target| self.ir.reproduces_atomic_array_size(target));
                if !size {
                    self.reject(span, &format!("the atomic array member `{name}`"));
                    continue;
                }
                let atomic = self.directs[slot];
                self.direct_operations.push(DirectOperation {
                    expression,
                    instance,
                    index: None,
                    arguments,
                    class: atomic.class,
                    field: atomic.field,
                    value: atomic.value,
                    op: AtomicOp::Size,
                    delegated: false,
                });
                continue;
            }
            // A property delegated to an atomic reaches it through `getValue` and `setValue`.
            if let Some((delegate, instance)) = self.delegate_read(receiver) {
                receivers.push(receiver);
                let Some((op, arguments)) = delegated_operation(&name, &arguments) else {
                    self.reject(span, &format!("the atomic operation `{name}`"));
                    continue;
                };
                let atomic = self.delegates[delegate];
                self.delegate_operations.push(DirectOperation {
                    expression,
                    instance,
                    index: None,
                    arguments,
                    class: atomic.class,
                    field: atomic.field,
                    value: atomic.value,
                    op,
                    delegated: true,
                });
                continue;
            }
            let bound = match self.bound_atomic_read(&parents, expression, receiver) {
                Some(bound) => Some(bound),
                None => self.captured_bound_read(&parents, expression, receiver),
            };
            if let Some(bound) = &bound {
                self.consume(&mut receivers, bound.read);
            }
            let target = bound
                .map(|bound| bound.target)
                .or_else(|| self.atomic_target(receiver));
            let Some(AtomicTarget {
                slot: updater,
                instance,
                index,
            }) = target
            else {
                // An atomic property this implementation does not lower is rejected where it is
                // declared.
                if !self.atomic_read_of_any(receiver) {
                    self.reject(
                        span,
                        "an operation on an atomic that is not a property read",
                    );
                }
                continue;
            };
            self.consume(&mut receivers, receiver);
            let class = self.class_of(updater);
            // A class nested in an atomic's class reaches a field updater through an accessor;
            // an atomic array's getter has none, so its element is not reached from a nested class
            // on any target.
            let array = self.is_array(updater);
            let caller = owner_of[expression as usize]
                .filter(|&caller| caller == class || (!array && self.nested_in(caller, class)));
            let Some(caller) = caller else {
                self.reject(
                    span,
                    "an atomic operation outside a member function of the atomic's class",
                );
                continue;
            };
            if self.direct_representation.is_some() {
                let Some(op) = direct_operation(&name, arguments.len()) else {
                    self.reject(span, &format!("the atomic operation `{name}`"));
                    continue;
                };
                let slot = self.directs[updater];
                self.direct_operations.push(DirectOperation {
                    expression,
                    instance,
                    index,
                    arguments,
                    class: slot.class,
                    field: slot.field,
                    value: slot.value,
                    op,
                    delegated: false,
                });
                continue;
            }
            let atomic = &self.updaters[updater];
            let Some(function) =
                handler_function(atomic.handler.kind(), atomic.value, &name, arguments.len())
            else {
                self.reject(span, &format!("the atomic operation `{name}`"));
                continue;
            };
            if function.params.len() != arguments.len() + 1 {
                self.reject(span, &format!("the atomic operation `{name}`"));
                continue;
            }
            let Some(bound) = self.bind(function, span) else {
                continue;
            };
            operations.push(UpdaterOperation {
                expression,
                read: receiver,
                updater,
                instance,
                index,
                value_read: (name.as_str(), arguments.len()) == ("value", 0),
                arguments,
                function: bound,
                caller,
            });
        }
        self.extension_calls(&owner_of, &live, &extension_receivers, &mut receivers);
        // A member function's own expressions, where `this` is its value 0, by that function.
        let mut member_expressions = crate::fx_hash::HashMap::default();
        for declaration in &self.ir.classes {
            for &member in &declaration.methods {
                let function = &self.ir.functions[member as usize];
                if let (false, Some(body)) = (function.is_static, function.body) {
                    member_expressions.extend(
                        crate::ir::value_namespace_expressions(self.ir, body)
                            .into_iter()
                            .map(|expression| (expression, member)),
                    );
                }
            }
        }
        // An atomicfu function an atomic is passed to: the update functions (`loop`, `update`, …)
        // on an atomic property are lowered on the JVM; any other has no lowering yet.
        for expression in (0..self.ir.exprs.len() as ExprId)
            .filter(|&e| live.get(e as usize).copied().unwrap_or(false))
        {
            let IrExpr::Call {
                callee,
                dispatch_receiver,
                args,
            } = &self.ir.exprs[expression as usize]
            else {
                continue;
            };
            let Callee::External { target, .. } = &**callee else {
                continue;
            };
            let Some(declaration) = self.source.checked.dependency_callable(*target) else {
                continue;
            };
            if declaration.owner == type_name(PACKAGE) {
                if let Some(at) = dispatch_receiver
                    .as_ref()
                    .and_then(|receiver| extension_receivers.get(receiver))
                {
                    receivers.push(at.read);
                    let span = self.source.expression_span(self.ir, expression);
                    let (at, name, arguments) = (at.clone(), declaration.name, args.clone());
                    self.extension_update(at, expression, name, &arguments, span);
                    continue;
                }
            }
            let atomics = dispatch_receiver
                .iter()
                .chain(args)
                .copied()
                .filter(|&argument| self.atomic_target(argument).is_some())
                .collect::<Vec<_>>();
            if declaration.owner != type_name(PACKAGE) || atomics.is_empty() {
                continue;
            }
            let what = format!("the atomic operation `{}`", declaration.name);
            let function = super::update_functions::UpdateFunction::named(declaration.name);
            // The library function's extension receiver is the call's receiver.
            let receiver = *dispatch_receiver;
            let arguments = args.clone();
            for atomic in atomics {
                self.consume(&mut receivers, atomic);
            }
            let span = self.source.expression_span(self.ir, expression);
            let (Some(function), Some(atomic), [action]) =
                (function, receiver.as_ref(), arguments.as_slice())
            else {
                self.reject(span, &what);
                continue;
            };
            if self.direct_representation.is_some() {
                self.reject(span, &what);
                continue;
            }
            let Some(AtomicTarget {
                slot: updater,
                instance,
                index,
            }) = self.atomic_target(*atomic)
            else {
                self.reject(span, &what);
                continue;
            };
            let class = self.updaters[updater].class;
            let Some(caller) = member_expressions
                .get(&expression)
                .copied()
                .filter(|_| owner_of[expression as usize] == Some(class))
            else {
                self.reject(
                    span,
                    "an atomic update function outside a member function of the atomic's class",
                );
                continue;
            };
            let (handler, value) = (
                self.updaters[updater].handler.kind(),
                self.updaters[updater].value,
            );
            let functions = [("value", 0), ("compareAndSet", 2)]
                .map(|(name, arguments)| handler_function(handler, value, name, arguments));
            let [Some(get), Some(compare_and_set)] = functions else {
                self.reject(span, &what);
                continue;
            };
            let (Some(get), Some(compare_and_set)) =
                (self.bind(get, span), self.bind(compare_and_set, span))
            else {
                continue;
            };
            self.update_calls.push(super::update_functions::UpdateCall {
                expression,
                caller,
                function,
                updater,
                read: *atomic,
                instance,
                index,
                action: *action,
                get,
                compare_and_set,
            });
        }
        // An extension's receiver anywhere but as an operation's would be the wrapper itself.
        let mut stray = extension_receivers
            .iter()
            .filter(|(read, _)| !receivers.contains(read))
            .map(|(_, at)| at.extension)
            .collect::<Vec<_>>();
        stray.sort_unstable();
        for extension in stray {
            let span = self.function_span(self.extensions[extension].function);
            self.reject(span, "an atomic extension's receiver used as a value");
        }
        // Every other read of a lowered atomic would observe the wrapper the transform removes.
        for expression in (0..self.ir.exprs.len() as ExprId)
            .filter(|&e| live.get(e as usize).copied().unwrap_or(false))
        {
            if receivers.contains(&expression) {
                continue;
            }
            if self.element_read(expression).is_some() {
                let span = self.source.expression_span(self.ir, expression);
                self.reject(span, "an atomic array element used as a value");
                self.consume(&mut receivers, expression);
            }
        }
        for expression in (0..self.ir.exprs.len() as ExprId)
            .filter(|&e| live.get(e as usize).copied().unwrap_or(false))
        {
            if receivers.contains(&expression) {
                continue;
            }
            if self.delegate_read(expression).is_some() {
                let span = self.source.expression_span(self.ir, expression);
                self.reject(span, "a property delegated to an atomic used as a value");
                continue;
            }
            if self.atomic_read(expression).is_some() || self.array_read(expression).is_some() {
                let span = self.source.expression_span(self.ir, expression);
                self.reject(span, "an atomic property used as a value");
            }
        }
        operations
    }

    /// The atomic an operation's receiver temporary holds, when the call's operands were bound to
    /// temporaries first: `{ val t = this.n; val u = next; t.compareAndSet(null, u) }`, or an
    /// expanded inline call's receiver binding, `{ val r = this.n; …; r.compareAndSet(c, u) }`. The
    /// temporary then holds the instance instead, which each operation on it reads in the atomic's
    /// place. A temporary holding an atomic array's element holds the instance too, and a
    /// temporary declared after it the element's index, evaluated where the element was.
    fn bound_atomic_read(
        &mut self,
        parents: &HashMap<ExprId, ExprId>,
        expression: ExprId,
        receiver: ExprId,
    ) -> Option<BoundRead> {
        let IrExpr::GetValue(temporary) = self.ir.exprs[receiver as usize] else {
            return None;
        };
        let (scope, binding) = self.receiver_binding(parents, expression, temporary)?;
        if let Some(&(slot, read, index)) = self.bound_receivers.get(&binding) {
            return Some(self.bound_read(slot, temporary, read, index));
        }
        let IrExpr::Variable {
            init: Some(read), ..
        } = self.ir.exprs[binding as usize]
        else {
            return None;
        };
        // An atomic bound twice, as an extension's receiver is when its call and the update
        // function it applies are both expanded: the inner binding holds what the outer one does.
        let (target, read) = match self.atomic_target(read) {
            Some(target) => (target, read),
            None => {
                let outer = self.bound_atomic_read(parents, binding, read)?;
                (outer.target, outer.read)
            }
        };
        let AtomicTarget {
            slot,
            instance,
            index,
        } = target;
        if assigns(&self.ir.exprs, scope, temporary) {
            return None;
        }
        let owner = Ty::obj_name(self.ir.classes[self.class_of(slot) as usize].fq_name);
        if let IrExpr::Variable { ty, init, .. } = &mut self.ir.exprs[binding as usize] {
            *ty = owner;
            *init = Some(instance);
        }
        let index = index.map(|index| {
            let slot = self.ir.next_value_slot();
            let declaration = self.ir.add_expr(IrExpr::Variable {
                index: slot,
                ty: Ty::Int,
                init: Some(index),
                named: false,
            });
            if let IrExpr::Block { stmts, .. } = &mut self.ir.exprs[scope as usize] {
                let at = stmts
                    .iter()
                    .position(|&statement| statement == binding)
                    .expect("the receiver binding is a statement of its block");
                stmts.insert(at + 1, declaration);
            }
            slot
        });
        self.bound_receivers.insert(binding, (slot, read, index));
        Some(self.bound_read(slot, temporary, read, index))
    }

    /// The operands of an operation on the atomic a receiver binding held.
    fn bound_read(
        &mut self,
        slot: usize,
        temporary: u32,
        read: ExprId,
        index: Option<u32>,
    ) -> BoundRead {
        let instance = self.ir.add_expr(IrExpr::GetValue(temporary));
        let index = index.map(|index| self.ir.add_expr(IrExpr::GetValue(index)));
        BoundRead {
            target: AtomicTarget {
                slot,
                instance,
                index,
            },
            read,
        }
    }

    /// The atomic an operation's receiver holds when the operation is in a lambda's inline body,
    /// and the lambda captures the temporary a call's operand binding holds: an atomic
    /// extension's receiver, as its call expanded where it is made binds it. The capture holds
    /// the instance once the binding does.
    fn captured_bound_read(
        &mut self,
        parents: &HashMap<ExprId, ExprId>,
        expression: ExprId,
        receiver: ExprId,
    ) -> Option<BoundRead> {
        let IrExpr::GetValue(captured) = self.ir.exprs[receiver as usize] else {
            return None;
        };
        let mut at = expression;
        let lambda = loop {
            let &parent = parents.get(&at)?;
            if matches!(
                &self.ir.exprs[parent as usize],
                IrExpr::Lambda { inline_body: Some(body), .. } if *body == at
            ) {
                break parent;
            }
            at = parent;
        };
        let IrExpr::Lambda { captures, .. } = &self.ir.exprs[lambda as usize] else {
            return None;
        };
        let capture = *captures.get(captured as usize)?;
        let outer = match self.bound_atomic_read(parents, lambda, capture) {
            Some(outer) => outer,
            None => self.captured_bound_read(parents, lambda, capture)?,
        };
        // An atomic array's element needs its index in the lambda too, which it does not capture.
        outer.target.index.is_none().then_some(())?;
        let instance = self.ir.add_expr(IrExpr::GetValue(captured));
        Some(BoundRead {
            target: AtomicTarget {
                instance,
                ..outer.target
            },
            read: outer.read,
        })
    }

    /// The block enclosing `expression` that binds `temporary` as a call's operand, and that
    /// binding. A source `val` is no operand binding: an atomic stored in one is a value.
    fn receiver_binding(
        &self,
        parents: &HashMap<ExprId, ExprId>,
        expression: ExprId,
        temporary: u32,
    ) -> Option<(ExprId, ExprId)> {
        let mut at = expression;
        while let Some(&parent) = parents.get(&at) {
            if let IrExpr::Block { stmts, .. } = &self.ir.exprs[parent as usize] {
                let binding = stmts.iter().copied().find(|&statement| {
                    matches!(
                        self.ir.exprs[statement as usize],
                        IrExpr::Variable { index, named, .. }
                            if index == temporary
                                && (!named || self.ir.call_operand_bindings.contains(&statement))
                    )
                });
                if let Some(binding) = binding {
                    return Some((parent, binding));
                }
            }
            at = parent;
        }
        None
    }

    /// Record an operation an atomic extension applies to its receiver, with the function each
    /// representation of the receiver calls for it.
    fn extension_operation(
        &mut self,
        at: ExtensionReceiver,
        expression: ExprId,
        name: &str,
        arguments: Vec<ExprId>,
        span: Option<Span>,
    ) {
        // The same operation is lowered where the lambda's body is inlined.
        if at.implementation {
            return;
        }
        if at.materialized {
            self.reject(span, "an atomic operation in a lambda that is not inlined");
            return;
        }
        let ExtensionReceiver {
            extension,
            read: receiver,
            lambdas,
            ..
        } = at;
        // Where atomics are direct fields, every call of the extension was expanded where it is
        // made, so its operations apply to the atomic the call's receiver binding holds. The
        // declaration itself keeps its operations on the atomicfu runtime's class.
        if self.direct_representation.is_some() {
            if direct_operation(name, arguments.len()).is_none() {
                self.reject(span, &format!("the atomic operation `{name}`"));
            }
            return;
        }
        let value = self.extensions[extension].value;
        let mut functions = Vec::new();
        for handler in EXTENSION_HANDLERS {
            let Some(function) = handler_function(handler, value, name, arguments.len()) else {
                self.reject(span, &format!("the atomic operation `{name}`"));
                return;
            };
            let Some(bound) = self.bind(function, span) else {
                return;
            };
            functions.push(bound);
        }
        self.extensions[extension]
            .operations
            .push(ExtensionOperation {
                expression,
                receiver,
                lambdas,
                arguments,
                functions,
            });
    }

    /// An update function (`loop`, `update`, …) an atomic extension applies to its receiver.
    fn extension_update(
        &mut self,
        at: ExtensionReceiver,
        expression: ExprId,
        name: &str,
        arguments: &[ExprId],
        span: Option<Span>,
    ) {
        // The same call is lowered where the lambda's body is inlined.
        if at.implementation {
            return;
        }
        if at.materialized {
            self.reject(span, "an atomic operation in a lambda that is not inlined");
            return;
        }
        let what = format!("the atomic operation `{name}`");
        let (Some(function), [action]) = (
            super::update_functions::UpdateFunction::named(name),
            arguments,
        ) else {
            self.reject(span, &what);
            return;
        };
        // Where atomics are direct fields, every call of the extension was expanded where it is
        // made.
        if self.direct_representation.is_some() {
            return;
        }
        let value = self.extensions[at.extension].value;
        let mut get = Vec::new();
        let mut compare_and_set = Vec::new();
        for handler in EXTENSION_HANDLERS {
            let functions = [("value", 0), ("compareAndSet", 2)]
                .map(|(name, arguments)| handler_function(handler, value, name, arguments));
            let [Some(read), Some(exchange)] = functions else {
                self.reject(span, &what);
                return;
            };
            let (Some(read), Some(exchange)) = (self.bind(read, span), self.bind(exchange, span))
            else {
                return;
            };
            get.push(read);
            compare_and_set.push(exchange);
        }
        self.extensions[at.extension].updates.push(ExtensionUpdate {
            expression,
            receiver: at.read,
            lambdas: at.lambdas,
            function,
            action: *action,
            get,
            compare_and_set,
        });
    }

    /// Every call of an atomic extension. Its receiver must be a lowered atomic of the class
    /// whose member makes the call.
    fn extension_calls(
        &mut self,
        owner_of: &[Option<ClassId>],
        live: &[bool],
        extension_receivers: &HashMap<ExprId, ExtensionReceiver>,
        receivers: &mut Vec<ExprId>,
    ) {
        for expression in (0..self.ir.exprs.len() as ExprId)
            .filter(|&e| live.get(e as usize).copied().unwrap_or(false))
        {
            let IrExpr::Call { callee, args, .. } = &self.ir.exprs[expression as usize] else {
                continue;
            };
            let Callee::Local { function, .. } = **callee else {
                continue;
            };
            let Some(extension) = self
                .extensions
                .iter()
                .position(|extension| extension.function == function)
            else {
                continue;
            };
            let Some(&read) = args.first() else {
                continue;
            };
            // An extension's own receiver handed to another extension: each specialization
            // calls the callee's with its own handler.
            if let Some(at) = extension_receivers.get(&read) {
                if !at.implementation && !at.materialized {
                    receivers.push(read);
                    self.extensions[at.extension]
                        .forwards
                        .push(ExtensionForward {
                            expression,
                            callee: extension,
                            receiver: at.read,
                            lambdas: at.lambdas.clone(),
                        });
                }
                continue;
            }
            let span = self.source.expression_span(self.ir, expression);
            let Some(AtomicTarget {
                slot: updater,
                instance,
                index,
            }) = self.atomic_target(read)
            else {
                self.reject(
                    span,
                    "an atomic extension function called on an atomic that is not a property read",
                );
                continue;
            };
            self.consume(receivers, read);
            if owner_of[expression as usize] != Some(self.class_of(updater)) {
                self.reject(
                    span,
                    "an atomic operation outside a member function of the atomic's class",
                );
                continue;
            }
            self.extension_calls.push(ExtensionCall {
                expression,
                extension,
                updater,
                read,
                instance,
                index,
            });
        }
    }

    /// A call of an atomic class's member, or an access of its `value`: the member's name, its
    /// receiver and its arguments.
    fn atomic_member(&self, expression: ExprId) -> Option<(String, ExprId, Vec<ExprId>)> {
        let checked = self.source.checked;
        let (declaration, receiver, arguments) = match &self.ir.exprs[expression as usize] {
            IrExpr::Call {
                callee,
                dispatch_receiver: Some(receiver),
                args,
            } => {
                let Callee::External { target, .. } = &**callee else {
                    return None;
                };
                (
                    checked.dependency_callable(*target)?,
                    *receiver,
                    args.clone(),
                )
            }
            IrExpr::Checked(operation) => match &**operation {
                IrCheckedOperation::ExternalPropertyRead {
                    target,
                    receiver: Some(receiver),
                    ..
                } => (checked.dependency_property(*target)?, *receiver, Vec::new()),
                IrCheckedOperation::ExternalPropertyWrite {
                    target,
                    receiver: Some(receiver),
                    arguments,
                    ..
                } => (
                    checked.dependency_property(*target)?,
                    *receiver,
                    arguments.clone(),
                ),
                _ => return None,
            },
            _ => return None,
        };
        let owner = declaration.owner;
        (owner.parent() == Some(type_name(PACKAGE)) && is_atomic_class(owner))
            .then(|| (declaration.name.to_string(), receiver, arguments))
    }

    /// The lowered atomic or atomic array property `expression` reads, and the instance it reads
    /// it from.
    fn property_read(&self, expression: ExprId) -> Option<(usize, ExprId)> {
        let IrExpr::Checked(operation) = &self.ir.exprs[expression as usize] else {
            return None;
        };
        let IrCheckedOperation::PropertyRead {
            target,
            dispatch_receiver: Some(instance),
            ..
        } = &**operation
        else {
            return None;
        };
        Some((*self.by_property.get(target)?, *instance))
    }

    /// The lowered atomic `expression` reads, and the instance it reads it from.
    fn atomic_read(&self, expression: ExprId) -> Option<(usize, ExprId)> {
        self.property_read(expression)
            .filter(|&(slot, _)| !self.is_array(slot))
    }

    /// The atomic a property is delegated to that `expression` reads, and the instance it reads
    /// it from.
    fn delegate_read(&self, expression: ExprId) -> Option<(usize, ExprId)> {
        let IrExpr::GetField {
            receiver,
            class,
            index,
        } = self.ir.exprs[expression as usize]
        else {
            return None;
        };
        Some((*self.by_delegate.get(&(class, index))?, receiver))
    }

    /// The lowered atomic array `expression` reads, and the instance it reads it from.
    fn array_read(&self, expression: ExprId) -> Option<(usize, ExprId)> {
        self.property_read(expression)
            .filter(|&(slot, _)| self.is_array(slot))
    }

    /// The element of a lowered atomic array `expression` reads, `array[index]`.
    fn element_read(&self, expression: ExprId) -> Option<AtomicTarget> {
        let (name, receiver, arguments) = self.atomic_member(expression)?;
        let (slot, instance) = self.array_read(receiver)?;
        match (name.as_str(), arguments.as_slice()) {
            ("get", &[index]) => Some(AtomicTarget {
                slot,
                instance,
                index: Some(index),
            }),
            _ => None,
        }
    }

    /// The atomic `expression` reads: a lowered atomic property, or an element of a lowered
    /// atomic array.
    fn atomic_target(&self, expression: ExprId) -> Option<AtomicTarget> {
        self.atomic_read(expression)
            .map(|(slot, instance)| AtomicTarget {
                slot,
                instance,
                index: None,
            })
            .or_else(|| self.element_read(expression))
    }

    /// Record that an operation consumes the atomic `read` reads, and the array an element read
    /// reads its element of.
    fn consume(&self, receivers: &mut Vec<ExprId>, read: ExprId) {
        receivers.push(read);
        if let Some((_, receiver, _)) = self
            .atomic_member(read)
            .filter(|_| self.element_read(read).is_some())
        {
            receivers.push(receiver);
        }
    }

    fn is_array(&self, slot: usize) -> bool {
        if self.direct_representation.is_some() {
            self.directs[slot].array
        } else {
            matches!(self.updaters[slot].handler, JvmHandler::Array)
        }
    }

    /// The class declaring the lowered atomic `slot`.
    fn class_of(&self, slot: usize) -> ClassId {
        if self.direct_representation.is_some() {
            self.directs[slot].class
        } else {
            self.updaters[slot].class
        }
    }

    /// Whether `expression` reads any property of an atomic type, lowered or not.
    fn atomic_read_of_any(&self, expression: ExprId) -> bool {
        // An atomic array's element is read through the array.
        if let Some(("get", receiver, _)) = self
            .atomic_member(expression)
            .as_ref()
            .map(|(name, receiver, arguments)| (name.as_str(), *receiver, arguments))
        {
            return self.atomic_read_of_any(receiver);
        }
        let IrExpr::Checked(operation) = &self.ir.exprs[expression as usize] else {
            return false;
        };
        let IrCheckedOperation::PropertyRead { target, .. } = &**operation else {
            return false;
        };
        self.ir
            .checked_properties
            .get(target)
            .is_some_and(|property| atomic_type(property.ty).is_some())
    }
}

/// The official atomicfu publication diagnostic renders the complete written declaration.
fn publication_error(declaration: &str) -> String {
    format!(
        "\nTo prevent atomic properties from being referenced outside the current Kotlin module, \
         they must be declared as either private or internal. Note, that `@kotlin.PublishedApi` \
         annotation, when applied to a class or a member with internal visibility, makes it \
         effectively public.\n\
         Consider setting the visibility of the property `'{declaration}'` to private or internal \
         or limit the scope of the containing class. \n\
         Alternatively, if you need to expose the atomic property value to the public, you can \
         use a delegated property declared within the same scope, e.g:\n\
         ```\n\
         private val _a = atomic<T>(initial) \n\
         public val a: T by _a \n\
         ```\n"
    )
}

/// Whether the subtree at `root` assigns the value `slot`.
fn assigns(exprs: &[IrExpr], root: ExprId, slot: u32) -> bool {
    let mut pending = vec![root];
    while let Some(expression) = pending.pop() {
        if matches!(exprs[expression as usize], IrExpr::SetValue { var, .. } if var == slot) {
            return true;
        }
        for_each_child(exprs, expression, &mut |child| pending.push(child));
    }
    false
}

/// Whether each expression is part of code the file declares: a function's body, a static's
/// initializer, a constructor's delegation and initialization, or a default argument. An inline
/// expansion leaves the nodes it replaced in the arena; no code reaches them, so no operation in
/// them is lowered or rejected.
fn live_expressions(ir: &IrFile) -> Vec<bool> {
    let mut live = vec![false; ir.exprs.len()];
    let functions = ir.functions.iter().filter_map(|function| function.body);
    let defaults = (0..ir.functions.len() as u32)
        .filter_map(|function| ir.param_defaults(function))
        .flat_map(|defaults| defaults.iter().flatten().copied())
        .collect::<Vec<_>>();
    let mut pending = functions
        .chain(ir.statics.iter().filter_map(|property| property.init))
        .chain(ir.classes.iter().flat_map(|class| {
            class
                .super_arg_prelude
                .iter()
                .chain(&class.super_args)
                .chain(&class.init_body)
                .chain(class.secondary_ctors.iter().flat_map(|constructor| {
                    constructor
                        .delegate_prelude
                        .iter()
                        .chain(&constructor.delegate_args)
                        .chain(&constructor.body)
                }))
                .copied()
        }))
        .chain(defaults)
        .chain(ir.class_ctor_default_roots())
        .collect::<Vec<_>>();
    while let Some(expression) = pending.pop() {
        if std::mem::replace(&mut live[expression as usize], true) {
            continue;
        }
        for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    live
}

/// Whether the declaration the call receiving `lambda` selects inlines it. kotlinc's plugin fails
/// on an atomic read in a lambda that is not inlined, which stays a function value.
fn lambda_is_inlined(ir: &IrFile, lambda: ExprId) -> bool {
    matches!(
        ir.exprs[lambda as usize],
        IrExpr::Lambda { impl_fn, .. } if ir.facts(impl_fn).inlined_by_callee
    )
}

/// The reads in `body`, an atomic extension's body, of the extension's receiver, each with the
/// lambdas that enclose it, outermost first. A lambda reaches the receiver through a capture of
/// it: the lambda's own values are its captures in order, then its parameters.
fn receiver_reads(ir: &IrFile, body: ExprId) -> Vec<ReceiverRead> {
    fn within(
        ir: &IrFile,
        root: ExprId,
        implementation: bool,
        is_receiver: &dyn Fn(u32) -> bool,
        lambdas: &mut Vec<ExprId>,
        reads: &mut Vec<ReceiverRead>,
    ) {
        let namespace = crate::ir::value_namespace_expressions(ir, root);
        // An expanded inline call binds its receiver to a temporary, which then is the receiver.
        let mut bound = crate::fx_hash::HashSet::default();
        let mut binding_inits = crate::fx_hash::HashSet::default();
        loop {
            let known = bound.len();
            for &expression in &namespace {
                let IrExpr::Variable {
                    index,
                    init: Some(init),
                    ..
                } = &ir.exprs[expression as usize]
                else {
                    continue;
                };
                if matches!(
                    ir.exprs[*init as usize],
                    IrExpr::GetValue(value) if is_receiver(value) || bound.contains(&value)
                ) {
                    bound.insert(*index);
                    binding_inits.insert(*init);
                }
            }
            if bound.len() == known {
                break;
            }
        }
        let reads_receiver = |expression: ExprId| {
            matches!(
                ir.exprs[expression as usize],
                IrExpr::GetValue(value) if is_receiver(value) || bound.contains(&value)
            )
        };
        // The capture of the receiver a lambda reads in its own body is not a use of it.
        let captured = namespace
            .iter()
            .filter_map(|&expression| match &ir.exprs[expression as usize] {
                IrExpr::Lambda {
                    captures,
                    inline_body: Some(_),
                    ..
                } => Some(captures),
                _ => None,
            })
            .flatten()
            .copied()
            .filter(|&capture| reads_receiver(capture))
            .chain(binding_inits.iter().copied())
            .collect::<crate::fx_hash::HashSet<_>>();
        for expression in namespace {
            match &ir.exprs[expression as usize] {
                IrExpr::GetValue(_) if reads_receiver(expression) => {
                    if !captured.contains(&expression) {
                        reads.push(ReceiverRead {
                            read: expression,
                            lambdas: lambdas.clone(),
                            implementation,
                        });
                    }
                }
                IrExpr::Lambda {
                    impl_fn,
                    captures,
                    inline_body,
                    ..
                } => {
                    let flags = captures
                        .iter()
                        .map(|&capture| reads_receiver(capture))
                        .collect::<Vec<_>>();
                    if !flags.contains(&true) {
                        continue;
                    }
                    let is_capture =
                        |value: u32| flags.get(value as usize).copied().unwrap_or(false);
                    // The lambda's implementation function has a body of its own, which the
                    // plugin sees too.
                    if let Some(body) = ir.functions[*impl_fn as usize].body {
                        within(ir, body, true, &is_capture, &mut Vec::new(), reads);
                    }
                    if let Some(inline_body) = *inline_body {
                        lambdas.push(expression);
                        within(ir, inline_body, implementation, &is_capture, lambdas, reads);
                        lambdas.pop();
                    }
                }
                _ => {}
            }
        }
    }
    let mut reads = Vec::new();
    within(
        ir,
        body,
        false,
        &|value| value == 0,
        &mut Vec::new(),
        &mut reads,
    );
    reads
}

/// A read of an atomic extension's receiver.
struct ReceiverRead {
    read: ExprId,
    /// The lambdas of the extension's body that enclose the read, outermost first.
    lambdas: Vec<ExprId>,
    /// Whether the read is in the body of a lambda's implementation function, which no copy of
    /// the extension reaches by its expressions.
    implementation: bool,
}

#[cfg(test)]
mod requirement_tests {
    use super::*;

    #[test]
    fn the_requirements_are_every_updater_function_the_lowering_binds() {
        let required = requirements();
        // Per value type, its `newUpdater` plus, for each of the three handlers an atomic
        // extension's copy takes (field updater, boxed atomic, atomic array), the ten distinct
        // functions the surface operations name for a numeric value, and `get`, `set`,
        // `compareAndSet` and `getAndSet` for a reference.
        assert_eq!(
            required.len(),
            2 * (1 + EXTENSION_HANDLERS.len() * 10) + (1 + EXTENSION_HANDLERS.len() * 4)
        );
        let reference = AtomicValue::Reference(Ty::String);
        for value in [AtomicValue::Int, AtomicValue::Long, reference] {
            assert!(required.contains(&new_updater_function(value).requirement()));
            for handler in EXTENSION_HANDLERS {
                for (name, arguments) in SURFACE_OPERATIONS {
                    let Some(function) = handler_function(handler, value, name, arguments) else {
                        assert!(
                            !value.is_numeric(),
                            "{name}/{arguments} has no updater function"
                        );
                        continue;
                    };
                    assert!(
                        required.contains(&function.requirement()),
                        "undeclared: {}",
                        function.described()
                    );
                }
            }
        }
    }
}
