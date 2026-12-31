//! The checked operations common lowering carries from checked FIR to the backend: each names a
//! semantic target and call shape the frontend already selected.

use super::{
    ExprId, IrCheckedArgument, IrCheckedConstructorTarget, IrCheckedSubstitution, IrLoopIndex,
    IrProgressionSource, IrPropertyDispatch, IrRuntimeFunction,
};
use crate::types::Ty;

/// The exact storage location selected for an atomic field operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrAtomicFieldStorage {
    Instance {
        receiver: ExprId,
        class: crate::ir::ClassId,
        index: u32,
    },
    Static(u32),
}

/// Operations whose semantic target and call shape were finalized in checked FIR. Common lowering
/// translates body-local operands only; target realization belongs to the backend/module emitter.
#[derive(Clone, Debug, PartialEq)]
pub enum IrCheckedOperation {
    Call {
        target: crate::fir::CallableId,
        dispatch_receiver: Option<ExprId>,
        extension_receiver: Option<ExprId>,
        arguments: Vec<IrCheckedArgument>,
        substitutions: Vec<IrCheckedSubstitution>,
    },
    ConstructorDelegation {
        target: IrCheckedConstructorTarget,
        outer_parameter: Option<Ty>,
        outer_receiver: Option<ExprId>,
        /// The selected local superclass's hidden captures, projected in its constructor order.
        /// `None` belongs to declarations without a checked local-class capture environment.
        capture_arguments: Option<Vec<(ExprId, Ty)>>,
        arguments: Vec<IrCheckedArgument>,
        substitutions: Vec<IrCheckedSubstitution>,
    },
    PropertyRead {
        target: crate::fir::PropertyId,
        dispatch_receiver: Option<ExprId>,
        extension_receiver: Option<ExprId>,
        context_arguments: Vec<ExprId>,
        substitutions: Vec<IrCheckedSubstitution>,
    },
    PropertyWrite {
        target: crate::fir::PropertyId,
        dispatch_receiver: Option<ExprId>,
        extension_receiver: Option<ExprId>,
        context_arguments: Vec<ExprId>,
        value: ExprId,
        substitutions: Vec<IrCheckedSubstitution>,
    },
    /// A direct C call that passes or returns a struct by value (`CValue<S>`), selected by checked
    /// FIR together with the stdlib functions that move a `CValue` to and from memory. The target
    /// backend decides how the C ABI carries the struct; the checker has chosen the declarations
    /// that convert it.
    ForeignStructCall {
        target: crate::fir::ExternalCallableId,
        /// The address of the C function when the call goes through a `CPointer<CFunction<…>>`
        /// (`kotlinx.cinterop.invoke`, which `target` then names); `None` for a direct C call.
        pointer: Option<ExprId>,
        arguments: Vec<ExprId>,
        parameters: Vec<Ty>,
        result: Ty,
        /// The local that holds the address of the call's scratch memory, which the target
        /// allocates for the struct bytes: an argument is written there before the call and a
        /// result is read from there after it.
        slot: u32,
        /// The same address, held in a local typed as the struct class the result reads it as,
        /// when the C function returns a `CValue`.
        result_slot: Option<u32>,
        /// Per argument, the call that writes a `CValue` argument to the scratch memory
        /// (`CValue.write(location)`), or `None` for an argument that crosses as it is.
        argument_writes: Vec<Option<ExprId>>,
        /// The call that builds a `CValue` result from the scratch memory
        /// (`CPointed.readValue(size, align)`), when the C function returns one.
        result_read: Option<ExprId>,
    },
    /// `kotlinx.cinterop.staticCFunction(function)` over a function that takes or returns a struct
    /// by value (`CValue<S>`). The target's C-callable entry receives each such parameter as the
    /// bytes the C ABI passes, so `reads` builds the `CValue` the function takes from the memory
    /// the entry holds them in, and `returned` writes the `CValue` it returns back to memory. Both
    /// are ordinary stdlib calls selected by the checker's preparation, over the locals named here.
    StaticCStructEntry {
        target: crate::fir::ExternalCallableId,
        function: ExprId,
        result: Ty,
        /// The function's value parameter types and its result type.
        parameters: Vec<Ty>,
        function_result: Ty,
        /// Per parameter, how a `CValue` parameter is built from memory.
        reads: Vec<Option<IrStructReceive>>,
        /// How a `CValue` result is written to memory.
        returned: Option<IrStructReturn>,
    },
    /// An indirect C call: `kotlinx.cinterop.invoke` of a `CPointer<CFunction<…>>`, whose C
    /// signature is the type arguments checked FIR bound the function type's parameters and result
    /// to. The target backend calls through the address `pointer` holds.
    IndirectCCall {
        target: crate::fir::ExternalCallableId,
        pointer: ExprId,
        arguments: Vec<ExprId>,
        parameters: Vec<Ty>,
        result: Ty,
    },
    /// Read a dependency property selected by checked FIR. `target` is an opaque provider-owned
    /// declaration identity; common lowering deliberately does not interpret it as a method or a
    /// field. The target backend realizes that choice after common IR has been produced.
    ExternalPropertyRead {
        target: crate::fir::ExternalPropertyId,
        dispatch: IrPropertyDispatch,
        receiver: Option<ExprId>,
        arguments: Vec<ExprId>,
        parameters: Vec<Ty>,
        result: Ty,
        /// Declaration-owned type arguments selected for the exact accessor that this property
        /// identity resolves to. The backend carries these into the ordinary checked external
        /// call contract; it must not infer generic bindings from the receiver or property name.
        substitutions: Vec<IrCheckedSubstitution>,
        source_receiver: Option<Ty>,
    },
    /// Write a dependency property selected by checked FIR. As with `ExternalPropertyRead`, the
    /// physical storage/accessor choice belongs exclusively to the target backend.
    ExternalPropertyWrite {
        target: crate::fir::ExternalPropertyId,
        dispatch: IrPropertyDispatch,
        receiver: Option<ExprId>,
        arguments: Vec<ExprId>,
        parameters: Vec<Ty>,
        result: Ty,
        /// Declaration-owned type arguments selected for the exact accessor that this property
        /// identity resolves to. The backend carries these into the ordinary checked external
        /// call contract; it must not infer generic bindings from the receiver or property name.
        substitutions: Vec<IrCheckedSubstitution>,
        source_receiver: Option<Ty>,
    },
    LateinitFieldRead {
        target: crate::fir::PropertyId,
        dispatch_receiver: Option<ExprId>,
    },
    BackingFieldRead {
        target: crate::fir::PropertyId,
        dispatch_receiver: Option<ExprId>,
    },
    BackingFieldWrite {
        target: crate::fir::PropertyId,
        dispatch_receiver: Option<ExprId>,
        value: ExprId,
    },
    RangeConstruction {
        operation: crate::fir::FirRangeOperation,
        start: ExprId,
        start_type: Ty,
        end: ExprId,
        end_type: Ty,
        result: Ty,
        /// The selected dependency declaration building the range (`Int.rangeTo`). A target that
        /// does not lay out `result`'s class realizes the construction as a call of it.
        declaration: Option<crate::fir::ExternalCallableId>,
    },
    /// One atomic access to checked field storage. The receiver of an instance field and then the
    /// operation's operands are evaluated in order. The target realizes the instruction.
    AtomicField {
        operation: crate::libraries::AtomicOperation,
        storage: IrAtomicFieldStorage,
        operands: Vec<ExprId>,
    },
    /// A property reference whose only use is to designate the instance field `index` of `class`
    /// on `receiver`, of storage type `ty`, for an atomic access ([`Self::AtomicFieldThrough`]).
    /// A library lambda that returns such a reference to an inline atomic helper is expanded
    /// into the helper's accesses; KLIB body lowering then resolves each access to
    /// [`Self::AtomicField`] and no designation remains. No target realizes one.
    FieldDesignation {
        receiver: ExprId,
        class: crate::ir::ClassId,
        index: u32,
        ty: crate::types::Ty,
        final_: bool,
    },
    /// The atomic access `operation` through the property reference `reference` evaluates to,
    /// before inline expansion has made that reference a [`Self::FieldDesignation`]. KLIB body
    /// lowering resolves it to [`Self::AtomicField`] after expansion, as kotlinc lowers an atomic
    /// intrinsic only after inlining; one it cannot resolve declines. No target realizes one.
    AtomicFieldThrough {
        operation: crate::libraries::AtomicOperation,
        reference: ExprId,
        operands: Vec<ExprId>,
    },
    /// One atomic access to the element `index` of `array`, which the target stdlib declares as an
    /// intrinsic over that array. `operands` follow [`crate::libraries::AtomicOperation`] and are
    /// the array's element; the array, the index and then each operand are evaluated in order.
    /// The target realizes the instruction.
    AtomicArrayElement {
        operation: crate::libraries::AtomicOperation,
        array: ExprId,
        index: ExprId,
        operands: Vec<ExprId>,
    },
    RangeLoop {
        variable: u32,
        /// Source identity of the loop variable. A representation backend attaches it to the
        /// declaration it creates; it must not recover the name from a slot or generated spelling.
        variable_name: Option<Box<str>>,
        /// Whether `variable` holds a compiler-generated destructuring container (`<destruct>`)
        /// rather than a source-named loop variable.
        destructuring_container: bool,
        /// The loop variable's declared semantic type (widened if source wrote `for (i: T in …)`).
        variable_ty: Ty,
        counter: Ty,
        source: IrProgressionSource,
        /// The selected comparison ordering an unsigned counter; `None` for any other counter.
        unsigned_compare: Option<IrRuntimeFunction>,
        body: ExprId,
        label: String,
        /// The index a destructured `withIndex()` loop over the progression counts beside it.
        with_index: Option<IrLoopIndex>,
    },
    PropertyReference {
        target: crate::fir::FirPropertyReferenceTarget,
        /// This reference is the compiler-generated `KProperty` metadata argument of a delegated
        /// property, not a source-written callable-reference value. Backends may realize the two
        /// checked semantic shapes differently; common lowering still retains only the selected
        /// property identity and never chooses a platform representation.
        delegated: bool,
        binding: crate::fir::FirCallableReferenceBinding,
        dispatch_receiver: Option<ExprId>,
        extension_receiver: Option<ExprId>,
        /// Values the reference site bound for the declaration's leading context parameters, in
        /// declaration order (`CallableReferencesToContextual`).
        context_arguments: Vec<ExprId>,
        mutable: bool,
        substitutions: Vec<IrCheckedSubstitution>,
        adaptation: Option<Box<crate::fir::FirReferenceAdaptation>>,
        /// The function type the reference is a value of (`(T) -> V` for a `KProperty1<T, V>`
        /// one), as the checker selected it. A delegated property's metadata carries the one the
        /// checker recorded for the unbound reference its delegate is handed.
        function_type: Option<Ty>,
    },
}

/// A `CValue` parameter of a `staticCFunction` entry: the local that holds the address of its
/// bytes, typed as the struct class, and the call that builds the `CValue` from them.
#[derive(Clone, Debug, PartialEq)]
pub struct IrStructReceive {
    pub local: u32,
    pub read: ExprId,
}

/// A `CValue` result of a `staticCFunction` entry: the local that holds the returned `CValue`, the
/// local that holds the address to write its bytes to, and the call that writes them.
#[derive(Clone, Debug, PartialEq)]
pub struct IrStructReturn {
    pub object_local: u32,
    pub pointer_local: u32,
    pub write: ExprId,
}
