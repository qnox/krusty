//! A decoded KLIB body as checked common IR.
//!
//! Each modelled KLIB IR form lowers to exactly the common IR checked FIR lowering produces for the
//! equivalent source, with the same per-expression facts (logical types, return depths, binding
//! stability, `when` facts), so a backend compiles a dependency body as it compiles a module one.
//! The match over KLIB expression forms is exhaustive: every form either has a lowering here or
//! declines by its name. The forms are lowered by responsibility: blocks and the source block
//! shape of a body ([`blocks`]), the blocks of calls a prepared body inlined
//! ([`compiler_blocks`]), calls of built-in operators and dependency functions
//! ([`calls`]), constructor calls ([`constructions`]), `if`/`when` chains and `&&`/`||` ([`conditionals`]), loops and their jumps
//! ([`loops`]), string templates ([`string_templates`]) and type operators
//! ([`type_operators`]).

use crate::fx_hash::{HashMap, HashSet};

mod arrays;
mod atomic_array_elements;
mod blocks;
mod call_result_types;
mod callable_references;
mod calls;
mod class_initializers;
mod class_literals;
mod closures;
mod compiler_blocks;
mod conditionals;
mod constructions;
mod elvis_blocks;
mod enum_members;
mod instance_storage;
pub(super) use instance_storage::EnclosingStorage;
mod local_functions;
mod loops;
mod null_proofs;
mod object_literals;
mod property_references;
mod safe_calls;
mod sam_conversions;
mod shared_cells;
use safe_calls::NullProvenRead;
mod string_templates;
pub(super) mod termination;
mod try_catch;
mod type_operators;

pub(super) use blocks::{
    lower_parameter_defaults, publish_parameter_defaults, DefaultMemberFields,
};
pub(super) use enum_members::ImplicitEnumMember;

use super::decline::KlibBodyDeclineReason;
use super::function_lowering::FunctionHeader;
use super::ir_builtins::IrBuiltinOperators;
use super::klib_types::KlibTypeParameters;
use super::local_values::LocalValues;
use crate::ir::{
    complete_bottom_value, Callee, ExprId, FunId, IrBindingStability, IrConst, IrExpr, IrFile,
    IrTypeOp,
};
use crate::metadata::id_signature::{KlibAccessorIdSignature, KlibPublicIdSignature};
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrExpr, KlibIrExprId, KlibIrExprKind, KlibIrStatement, KlibIrTypeId,
    KlibIrTypeOperator, KlibIrVariableId,
};
use crate::metadata::klib_ir::{KlibIrConstant, KlibIrSymbol};
use crate::types::{Ty, TypeName, TypeVariance};

type Lowered<T> = Result<T, KlibBodyDeclineReason>;

/// The unit function a call of a dependency declaration invokes, with its declared parameters
/// and result.
pub(super) struct LinkedCallee {
    pub(super) callee: Callee,
    pub(super) receiver: Option<Ty>,
    pub(super) params: Vec<Ty>,
    pub(super) ret: Ty,
    pub(super) context_count: usize,
    /// Exact classifier of an external singleton dispatch selected by an earlier support unit.
    pub(super) singleton_dispatch: Option<TypeName>,
    /// The semantic identities of the callee's own type parameters, which the receiver,
    /// parameters and result name and a call's type arguments bind, in declaration order.
    pub(super) type_parameters: Vec<crate::types::TyParamName>,
    /// The complete declared upper bounds of each of [`Self::type_parameters`], as the selected
    /// declaration authenticates them (an empty slot is the implicit `Any?`). `None` when the
    /// selection carries no generic signature to read them from.
    pub(super) type_parameter_bounds: Option<Vec<Vec<Ty>>>,
    /// The semantic identities of the type parameters of a member's generic class, which the
    /// receiver (the class applied to them), parameters and result name and a call binds from its
    /// dispatch receiver's type, in declaration order.
    pub(super) class_type_parameters: Vec<String>,
    /// Whether each of [`Self::params`] declares a default a call may leave it to, for a function
    /// this unit lowers; empty for every other callee, which no call may omit an argument of.
    pub(super) parameter_defaults: Vec<bool>,
    /// The vararg parameter of a function this unit lowers: a call that leaves it out without a
    /// default passes an empty pack.
    pub(super) vararg: Option<usize>,
    /// The facts a target dispatches the call by, as for a source call of the same declaration.
    pub(super) edge: super::CallEdge,
}

pub(super) struct LinkedCallableReference {
    pub(super) target: LinkedReferenceTarget,
    pub(super) kind: crate::libraries::ExternalCallableKind,
    pub(super) extension_receiver_parameter: Option<usize>,
    pub(super) call: LinkedCallee,
}

/// The declaration a callable reference names.
pub(super) enum LinkedReferenceTarget {
    /// A dependency declaration its provider records.
    External(crate::fir::ExternalCallableId),
    /// A private member of a class the unit lowers, which no provider records: the unit emits it
    /// as `function`, a member of `owner` named `name`.
    PrivateMember {
        owner: TypeName,
        name: Box<str>,
        function: FunId,
    },
    /// A top-level function private to its file, which the unit emits as `function`.
    PrivateFunction { name: Box<str>, function: FunId },
}

impl LinkedCallableReference {
    pub(super) fn new(
        declaration: crate::fir::ExternalCallableId,
        callable: crate::libraries::KlibBodyCallable<'_>,
        call: LinkedCallee,
    ) -> Self {
        Self {
            target: LinkedReferenceTarget::External(declaration),
            kind: callable.kind(),
            extension_receiver_parameter: callable.parameter_identities().iter().position(|role| {
                matches!(
                    role,
                    crate::fir::ResolvedParameterIdentity::ExtensionReceiver
                )
            }),
            call,
        }
    }
}

/// The getter bounding a counted loop over indices, with the type its declaration answers.
pub(super) struct IndicesBound {
    pub(super) accessor: crate::metadata::id_signature::KlibAccessorIdSignature,
    pub(super) ty: Ty,
}

/// The exact provider-selected `suspendCoroutineUninterceptedOrReturn<T>` call shape.
pub(super) struct UninterceptedSuspensionCall {
    pub(super) parameter: Ty,
    pub(super) result: Ty,
    pub(super) formal: crate::types::TyParamName,
}

/// Joins the calls a body makes of public dependency declarations to the functions they invoke.
pub(super) trait CallLinker {
    /// Bind in `types` the type parameters the types of `arena` name that none of its
    /// declarations declares, as [`super::foreign_type_parameters::bind`] reads them for the
    /// library of the body being lowered.
    fn bind_foreign_type_parameters(
        &self,
        arena: &KlibIrArena,
        types: &mut KlibTypeParameters,
    ) -> Lowered<()>;

    /// Read the checked declaration selected for this serialized SAM target, without lookup.
    fn sam_declaration(
        &self,
        _classifier: &KlibPublicIdSignature,
    ) -> Lowered<crate::ir::CheckedKlibSamDeclaration> {
        unsupported("a SAM conversion without a checked declaration")
    }

    /// Whether this exact provider-assigned dependency callable is declared `suspend`. A selected
    /// suspend call in a KLIB body keeps its source result type in common IR; the common coroutine
    /// preparation later supplies the target continuation ABI.
    fn is_suspend_callable(&self, _target: crate::fir::ExternalCallableId) -> bool {
        false
    }

    /// The declaration `callee` overrides that supplies the defaults `callee` itself does not
    /// declare, which a call leaving such a parameter out goes through: an override inherits its
    /// overridden declaration's defaults. `None` when `callee` or no declaration it overrides
    /// declares a default.
    fn defaults_supplier(
        &mut self,
        _callee: &KlibPublicIdSignature,
    ) -> Lowered<Option<KlibPublicIdSignature>> {
        Ok(None)
    }

    /// The static function that fills the arguments a call of the dependency member `callee`
    /// leaves out and calls the member through its dispatch receiver, when the member is bodyless
    /// (an interface function) and so exports no default-argument entry of its own. `linked` is
    /// the call's link of `callee`.
    fn default_forwarder(
        &mut self,
        _ir: &mut IrFile,
        _callee: &KlibPublicIdSignature,
        _linked: &LinkedCallee,
    ) -> Lowered<Option<FunId>> {
        Ok(None)
    }

    /// The same authenticated primitive call shape that dependency planning treats as a leaf.
    /// Template linkers retain their ordinary checked external-call boundary by default.
    fn common_primitive(
        &self,
        _callee: &crate::libraries::KlibDeclarationSignature,
    ) -> Lowered<Option<super::primitive_calls::CommonPrimitiveCall>> {
        Ok(None)
    }

    /// The range operation a call of `callee` builds through its declaration, on a target that
    /// does not lay out the range class. Template linkers keep the call's ordinary boundary.
    fn called_range_construction(
        &self,
        _callee: &crate::libraries::KlibDeclarationSignature,
    ) -> Lowered<Option<crate::fir::FirRangeOperation>> {
        Ok(None)
    }

    /// The enum class whose implicit `values`, `valueOf` or `entries` getter a call of
    /// `callee` names, which the linker has materialized, and that member. Template linkers keep
    /// the call's ordinary declaration boundary.
    fn implicit_enum_member(
        &mut self,
        _ir: &mut IrFile,
        _callee: &crate::libraries::KlibDeclarationSignature,
    ) -> Lowered<Option<(TypeName, ImplicitEnumMember)>> {
        Ok(None)
    }

    /// The provider-selected compiler suspension intrinsic, if this template linker owns its
    /// identity and has authenticated its serialized header.
    fn unintercepted_suspension(
        &self,
        _callee: &crate::libraries::KlibDeclarationSignature,
    ) -> Lowered<Option<UninterceptedSuspensionCall>> {
        Ok(None)
    }

    /// The continuation interception this linker's selected declaration of `callee` is:
    /// Kotlin/Wasm's `interceptedIntrinsic`, which a body expands to its coroutine class's own
    /// interception.
    fn intercepted_continuation(
        &self,
        _callee: &crate::libraries::KlibDeclarationSignature,
    ) -> Lowered<Option<super::intercepted_continuation::InterceptedContinuationExpansion>> {
        Ok(None)
    }

    /// The continuation intrinsic this linker's selected declaration of `callee` is: Native's
    /// `getContinuation`/`returnIfSuspended`, which a body realizes as its suspension point.
    fn continuation_intrinsic(
        &self,
        _callee: &crate::libraries::KlibDeclarationSignature,
    ) -> Lowered<Option<super::continuation_intrinsics::ContinuationIntrinsicCall>> {
        Ok(None)
    }

    /// Whether this linker's selected declaration of `callee` is the `coroutineContext`
    /// intrinsic, which a body realizes as a read of its own continuation's context.
    fn coroutine_context(
        &self,
        _callee: &crate::libraries::KlibDeclarationSignature,
    ) -> Lowered<bool> {
        Ok(false)
    }

    /// The enum reflection operation this linker's selected declaration of `callee` is:
    /// `enumValueOf` or `enumValues`, which a body realizes as the common operation
    /// on its type argument.
    fn enum_reflection(
        &self,
        _callee: &crate::libraries::KlibDeclarationSignature,
    ) -> Lowered<Option<super::enum_reflection::EnumReflectionCall>> {
        Ok(None)
    }

    /// What decides whether a call of an inline function never returns. A linker that expands
    /// no dependency inline function proves none.
    fn inline_completion(&self) -> &dyn termination::InlineCompletion {
        &termination::NoInlineExpansion
    }

    /// Whether a checked source edge or retained external export needs this exact declaration.
    /// Such calls must remain callable edges; only a compiler builtin without either obligation
    /// may be folded into a common-IR operation.
    fn requires_declaration(&self, callee: &KlibPublicIdSignature) -> Lowered<bool>;

    /// The positions, among a call's receivers and arguments, of the operands that `callee`'s
    /// declared contract promises non-null once the call returns normally
    /// (`returns() implies (value != null)`), which kotlinc's smart cast reads as the bare value
    /// afterwards. A linker that knows no contract proves none.
    fn non_null_after_return(&self, _callee: &KlibPublicIdSignature) -> Lowered<Vec<usize>> {
        Ok(Vec::new())
    }

    /// The positions among `callee`'s operands of the boolean arguments its declared contract
    /// promises are true once the call returns normally (`returns() implies value`, as `require`
    /// declares). A linker that knows no contract proves none.
    fn true_after_return(&self, _callee: &KlibPublicIdSignature) -> Lowered<Vec<usize>> {
        Ok(Vec::new())
    }

    /// Whether the serialized declaration of `member`, a function or a property accessor, carries
    /// a body. A function this unit declares gets its body only when its queued entry is lowered,
    /// so the declaration, not the lowered function, proves a member concrete. A linker that
    /// cannot read it declines.
    fn declares_implementation(
        &self,
        _member: &crate::libraries::KlibDeclarationSignature,
    ) -> Lowered<bool> {
        unsupported("a `super` call whose member's implementation this linker cannot read")
    }

    /// The range literal kotlinc's `ForLoopsLowering` counts through when a `for` loop iterates
    /// the progression a call of `callee` builds: a builtin scalar's `rangeTo`/`rangeUntil`, or
    /// the `until`/`downTo` builder. `None` keeps the loop an iterator-protocol loop over the
    /// call, as template linkers do; a linker whose dependency preparation omits the loop's
    /// protocol edges declines a call it does not prove instead.
    fn range_literal(
        &self,
        _callee: &KlibPublicIdSignature,
    ) -> Lowered<Option<crate::fir::FirRangeOperation>> {
        Ok(None)
    }

    /// The receiver kind of the `indices` getter `getter` is, when its provider declaration is
    /// kotlinc's counted-loop bound (`IndicesHandler`). `None` keeps the iterator protocol, which
    /// a linker whose dependency preparation omits the protocol edges declines instead.
    fn indices_receiver(
        &self,
        _getter: &crate::metadata::id_signature::KlibAccessorIdSignature,
    ) -> Lowered<Option<crate::libraries::IndicesReceiver>> {
        Ok(None)
    }

    /// The getter of the receiver property that bounds a counted loop over the indices `getter`
    /// is: a collection's `size` or a text's `length`. `None` when the bound is no member read
    /// (an array's intrinsic size), or the linker does not model it.
    fn indices_bound(
        &self,
        _getter: &crate::metadata::id_signature::KlibAccessorIdSignature,
    ) -> Lowered<Option<IndicesBound>> {
        Ok(None)
    }

    /// Whether `callee` is kotlinc's progression `reversed`, by its provider declaration. A
    /// linker that does not model it keeps the iterator protocol.
    fn reverses_progression(
        &self,
        _callee: &crate::metadata::id_signature::KlibPublicIdSignature,
    ) -> Lowered<bool> {
        Ok(false)
    }

    /// The atomic field access `callee` is, when its exact declaration is the target stdlib's
    /// authenticated intrinsic over a property reference. Template linkers keep an ordinary call.
    fn atomic_field(
        &self,
        _callee: &KlibPublicIdSignature,
    ) -> Lowered<Option<crate::libraries::AtomicOperation>> {
        Ok(None)
    }

    /// Whether `callee` is `kotlin.isInitialized`, the extension property of `KProperty0<*>`
    /// that tests a `lateinit` property. Template linkers keep an ordinary call.
    fn lateinit_initialization(
        &self,
        _callee: &crate::libraries::KlibDeclarationSignature,
    ) -> Lowered<bool> {
        Ok(false)
    }

    /// The atomic array element access `callee` is, when its exact declaration is the target
    /// stdlib's authenticated intrinsic over an array. Template linkers keep an ordinary call.
    fn atomic_array_element(
        &self,
        _callee: &KlibPublicIdSignature,
    ) -> Lowered<Option<crate::libraries::AtomicOperation>> {
        Ok(None)
    }

    /// Where the code of the body being lowered stands, for a SAM conversion in it. A template
    /// is expanded into the file being compiled, whose placement is its own.
    fn sam_placement(&self) -> Lowered<crate::ir::IrSamPlacement> {
        Ok(crate::ir::IrSamPlacement::ThisFile)
    }

    /// The function a call of the public declaration `callee` invokes.
    fn link(&mut self, ir: &mut IrFile, callee: &KlibPublicIdSignature) -> Lowered<LinkedCallee>;

    /// The member `callee` a `super` call runs without dispatch. It links as any call of the
    /// member does, except that a body the unit emits for the call itself is the one it names.
    fn link_super(
        &mut self,
        ir: &mut IrFile,
        callee: &KlibPublicIdSignature,
    ) -> Lowered<LinkedCallee> {
        self.link(ir, callee)
    }

    fn link_super_accessor(
        &mut self,
        ir: &mut IrFile,
        callee: &KlibAccessorIdSignature,
    ) -> Lowered<LinkedAccessorCall> {
        self.link_accessor(ir, callee)
    }

    /// Whether `callee`, a member no library serializes, is the invocation at `arity` of a
    /// builtin function classifier its class inherits: `ComposableLambda.invoke` inherits the
    /// invocation of the `Function2` its class declares. Common lowering realizes it as a
    /// function-value invocation.
    fn inherits_function_invocation(&self, _callee: &KlibPublicIdSignature, _arity: usize) -> bool {
        false
    }

    fn link_reference(
        &mut self,
        _ir: &mut IrFile,
        _callee: &KlibPublicIdSignature,
    ) -> Lowered<LinkedCallableReference> {
        unsupported("a callable reference without an exact provider declaration")
    }

    /// The dependency constructor a constructor call of the public declaration `callee` invokes:
    /// one allocating its class, or a subclass delegating to it.
    fn link_constructor(
        &mut self,
        ir: &mut IrFile,
        callee: &KlibPublicIdSignature,
        role: ConstructorRole,
    ) -> Lowered<LinkedConstructor>;

    /// The classifier a file-local signature names in the library of the body being lowered.
    /// `Ok(None)` refuses the type, including a class that exists only in another library.
    fn local_class(
        &self,
        _signature: &crate::metadata::klib_ir::KlibIrSignature,
    ) -> Lowered<Option<crate::types::TypeName>> {
        Ok(None)
    }

    /// The declaration that names the local classifiers of the body being lowered: the package
    /// of a top-level function, or the classifier a member belongs to. `None` when the linker
    /// lowers no declared body or that body belongs to a classifier with no member name.
    fn site_container(&self) -> Option<crate::ir::IrSiteClassContainer> {
        None
    }

    /// Whether `callee`, a public or accessor signature, is a constructor or member of a class private to the
    /// library of the body being lowered. Such a call links as a file-local one does.
    fn links_privately(&self, _callee: &crate::metadata::klib_ir::KlibIrSignature) -> bool {
        false
    }

    /// Whether `callee`, the getter of a member property, answers the same value each time the
    /// library of the body being lowered reads it: the default getter of an immutable final
    /// property that library declares. kotlinc smart casts a read of one after a `null` test.
    fn reads_stable_property(&self, _callee: &crate::metadata::klib_ir::KlibIrSignature) -> bool {
        false
    }

    /// Whether `callee` is the getter of a shared storage cell's element holding a captured local
    /// variable.
    fn reads_shared_storage(&self, _callee: &crate::metadata::klib_ir::KlibIrSignature) -> bool {
        false
    }

    /// The classifier of the object a non-public object read names, installed in the unit with
    /// its one instance. Template linkers keep the refusal.
    fn link_local_object(
        &mut self,
        _ir: &mut IrFile,
        _signature: &crate::metadata::klib_ir::KlibIrSignature,
    ) -> Lowered<crate::types::TypeName> {
        unsupported("a file-private object value")
    }

    /// Declare, on the object literal `owner` this library's body serializes at `signature`, the
    /// members it inherits without overriding them, interface defaults among them, so dispatch
    /// through the interface members they implement reaches them. A linker that cannot declare
    /// a dependency body refuses an object literal that inherits one.
    fn implement_inherited_members(
        &mut self,
        _ir: &mut IrFile,
        _signature: &crate::metadata::klib_ir::KlibIrSignature,
        _owner: crate::types::TypeName,
    ) -> Lowered<()> {
        unsupported("an object literal inheriting a member body")
    }

    /// Whether `signature` names a non-public interface of the library of the body being lowered.
    fn is_local_interface(&self, _signature: &crate::metadata::klib_ir::KlibIrSignature) -> bool {
        false
    }

    /// The non-public interface a type test or a cast of this library's body names, installed in
    /// the unit with its abstract members. Template linkers keep the refusal.
    fn link_local_interface(
        &mut self,
        _ir: &mut IrFile,
        _signature: &crate::metadata::klib_ir::KlibIrSignature,
    ) -> Lowered<()> {
        unsupported("a type of a file-private interface")
    }

    /// The host operation that constructs an instance of the external class private to this
    /// library's file that `callee` names, linked as a call. `None` for any other constructor.
    fn link_js_external_constructor(
        &mut self,
        _ir: &mut IrFile,
        _callee: &crate::metadata::klib_ir::KlibIrSignature,
    ) -> Lowered<Option<LinkedCallee>> {
        Ok(None)
    }

    /// The constructor a file-local construction invokes. Template linkers keep the refusal.
    fn link_local_constructor(
        &mut self,
        _ir: &mut IrFile,
        _callee: &crate::metadata::klib_ir::KlibIrSignature,
    ) -> Lowered<super::same_library_class::LocalConstructor> {
        unsupported("a call of a file-private constructor")
    }

    /// The member a call of the file-local `callee` inherits when `callee` is a fake override of
    /// a class private to its file, which no declaration defines: the call is one of that member,
    /// dispatched on its receiver. `None` for any other callee; template linkers find none.
    fn inherited_member(
        &self,
        _callee: &crate::metadata::klib_ir::KlibIrSignature,
    ) -> Result<Option<crate::metadata::klib_ir::KlibIrSignature>, KlibBodyDeclineReason> {
        Ok(None)
    }

    /// The function a file-local call invokes: a top-level function private to the lowered
    /// body's file, or a member of a file-local class. Template linkers keep the refusal.
    /// The member function or property accessor that a call of the fake override `callee` of a
    /// local class stands for. `None` when `callee` is no such fake override.
    fn inherited_local_member(
        &self,
        _callee: &crate::metadata::klib_ir::KlibIrSignature,
    ) -> Lowered<Option<crate::metadata::klib_ir::KlibIrSignature>> {
        Ok(None)
    }

    /// The name this unit gives the class private to its file `signature`. Template linkers
    /// lower no such class.
    fn file_private_class_name(
        &self,
        _signature: &crate::metadata::klib_ir::KlibIrSignature,
    ) -> Option<crate::types::TypeName> {
        None
    }

    fn link_local_function(
        &mut self,
        _ir: &mut IrFile,
        _callee: &crate::metadata::klib_ir::KlibIrSignature,
    ) -> Lowered<LinkedCallee> {
        unsupported("a call of a file-private declaration")
    }

    /// Declare the formals of the generic function `function`, which `link_local_function` linked
    /// and a callable reference to it reflects.
    fn reflect_local_formals(&mut self, _ir: &mut IrFile, _function: FunId) -> Lowered<()> {
        unsupported("a reference to a file-private declaration")
    }

    /// What a call of the property accessor `callee` reaches: the dependency property it reads or
    /// writes, or the accessor function the unit emits.
    fn link_accessor(
        &mut self,
        ir: &mut IrFile,
        callee: &KlibAccessorIdSignature,
    ) -> Lowered<LinkedAccessorCall>;

    /// The dependency property a property reference names through its accessor `callee`, as its
    /// provider declares it: the reference reflects the declaration and reads and writes it
    /// through the accessors the provider selects, whatever body the unit emits for them.
    fn link_reflected_accessor(
        &mut self,
        _ir: &mut IrFile,
        _callee: &KlibAccessorIdSignature,
    ) -> Lowered<LinkedAccessor> {
        unsupported("a property reference without an exact provider property")
    }

    /// The read-only property of a dependency class that the unit emits the getter of, which a
    /// property reference names through its getter `callee`: the delegate handle of such a
    /// property's own getter. `None` for a property the provider declares.
    fn link_emitted_property(
        &mut self,
        _ir: &mut IrFile,
        _callee: &KlibAccessorIdSignature,
        _types: &KlibTypeParameters,
    ) -> Lowered<Option<EmittedProperty>> {
        Ok(None)
    }

    /// The read-only property private to its file that a property reference names through its
    /// getter `getter` and its `property` symbol: the delegate handle of such a property's own
    /// getter, which the unit emits as a function of its own. A getter that does not prove the
    /// property declines with the reason it fails; a template linker emits no such function.
    fn link_file_private_property(
        &mut self,
        _ir: &mut IrFile,
        _getter: &crate::metadata::klib_ir::KlibIrSignature,
        _property: &KlibIrSymbol,
    ) -> Lowered<EmittedProperty> {
        unsupported("a reference to a property private to its file")
    }

    /// The static storage of the top-level property whose backing field is `field`, which a body
    /// of that property's own library reads or writes. `None` leaves the access to the body's
    /// instance storage frame. Template linkers materialize no storage.
    fn static_field(
        &mut self,
        _ir: &mut IrFile,
        _field: &KlibIrSymbol,
    ) -> Lowered<Option<StaticField>> {
        Ok(None)
    }

    /// The getter of the class property whose backing field is `field`, for a body that reads the
    /// field of a class this unit does not materialize. A linker that knows none says so.
    fn field_getter(
        &mut self,
        _function: &KlibIrSymbol,
        _field: &KlibIrSymbol,
    ) -> Option<KlibIrSymbol> {
        None
    }

    /// Proves that `classifier` is a dependency object, whose value a body may read, and
    /// materializes it in `ir` when its instance is the linker's to create.
    fn singleton(&mut self, ir: &mut IrFile, classifier: TypeName) -> Lowered<()>;

    /// Whether the target owns the representation of `classifier`, which a class of this unit
    /// extends without the unit materializing it. A linker that knows no such class says no.
    fn target_represents(&self, _classifier: TypeName) -> bool {
        false
    }

    /// The dependency enum class whose constant `entry` a body reads, with that constant's name.
    /// A linker that materializes no class declines the read.
    fn enum_entry(
        &mut self,
        _ir: &mut IrFile,
        _entry: &KlibPublicIdSignature,
    ) -> Lowered<(TypeName, String)> {
        unsupported("an enum entry")
    }

    /// `sub` as the class `owner` it is a subtype of, with the type arguments its hierarchy applies
    /// to `owner`.
    fn applied_supertype(&self, sub: Ty, owner: TypeName) -> Option<Ty>;

    /// Whether `sub` is a subtype of `sup` in the calling compilation's semantic model, which a
    /// producer-checked body uses a value of the one where the other is expected for.
    fn is_subtype(&self, parameters: &KlibTypeParameters, sub: Ty, sup: Ty) -> bool;

    /// [`Self::is_subtype`] with the hierarchy of the classes the body declares itself: `local`
    /// gives the direct supertypes of one, and the model has no other evidence of it.
    fn is_subtype_over(
        &self,
        parameters: &KlibTypeParameters,
        sub: Ty,
        sup: Ty,
        _local: &dyn Fn(Ty) -> Option<Vec<Ty>>,
    ) -> bool {
        self.is_subtype(parameters, sub, sup)
    }

    /// Whether `left` and `right` are one type in the calling compilation's class model, apart
    /// from projections that restate their parameter's declaration-site variance.
    fn same_type(&self, left: Ty, right: Ty) -> bool;

    /// The declared upper bounds of the classifier `owner`'s type parameter at `index` in the
    /// calling compilation's class model: what a star or `out` projection of that slot captures
    /// besides its own read type.
    fn classifier_parameter_bounds(&self, owner: TypeName, index: usize) -> Vec<Ty>;

    /// The declared variance of the classifier `owner`'s type parameter at `index` in the calling
    /// compilation's class model.
    fn classifier_parameter_variance(&self, owner: TypeName, index: usize) -> TypeVariance;

    /// Constructor generic bounds consume explicit hierarchy/full-formal evidence without
    /// changing the independent operand-coercion capability.
    fn constructor_bound(&self, parameters: &KlibTypeParameters, argument: Ty, bound: Ty) -> bool;

    /// The dependency declarations a prepared object's member overrides, when `symbol` names
    /// them.
    ///
    /// Each record is a shared override: the declaring classifier, and the declared and applied
    /// signatures. A symbol naming a fake override yields one record for each declaration it
    /// inherits. `supertypes` are the object's, `declared_supertypes` its serialized ones. `accessor` selects the
    /// edges of that accessor role rather than function edges. No record leaves the member without an edge.
    fn dependency_overrides(
        &self,
        symbol: &KlibIrSymbol,
        supertypes: &[Ty],
        declared_supertypes: &[crate::metadata::id_signature::KlibPublicIdSignature],
        accessor: Option<crate::libraries::KlibAccessorRole>,
    ) -> Lowered<Vec<super::same_library_class::MemberOverride>> {
        let _ = (symbol, supertypes, declared_supertypes, accessor);
        Ok(Vec::new())
    }

    /// Publish the edge by which a member overrides the `invoke` of the function type `symbol`
    /// names, when it names one. A linker with no declaration source cannot realize that
    /// declaration.
    fn publish_function_type_invoke(
        &self,
        ir: &mut IrFile,
        symbol: &KlibIrSymbol,
        member: super::function_type_invoke::InvokeImplementation<'_>,
    ) -> Lowered<()> {
        let _ = (ir, symbol, member);
        Ok(())
    }

    /// The provider callable `identity` publishes an override edge as.
    fn external_override(
        &self,
        identity: &crate::libraries::KlibDependencyCallable,
    ) -> Lowered<crate::fir::ExternalCallableId> {
        let _ = identity;
        unsupported("an object literal override")
    }

    /// Whether the selected classifier `name` is an interface.
    fn is_interface(&self, name: TypeName) -> Lowered<bool> {
        let _ = name;
        unsupported("an object literal supertype")
    }

    /// Whether a cast's operand type and target erase to one classifier, by the rule the checker
    /// plans a source cast with ([`crate::erased_upper_bound::same_erased_upper_bound`]). A linker with no
    /// declaration source plans no such cast.
    fn same_erased_upper_bound(&self, operand: Ty, target: Ty) -> bool {
        let _ = (operand, target);
        false
    }

    /// Whether values of `ty` are references on every target, so a nullable value of its
    /// classifier and a non-null one share one representation: a class that is neither a
    /// primitive nor a value class. A linker with no declaration source cannot tell.
    fn held_as_reference(&self, ty: Ty) -> bool {
        let _ = ty;
        false
    }
}

/// What a constructor call does with the constructor it names.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ConstructorRole {
    /// Allocates an instance of the constructor's class.
    Allocation,
    /// Initializes a subclass instance another constructor allocated.
    Delegation,
}

/// The dependency constructor a constructor call invokes: the provider's identity, the class it
/// constructs and its declared value parameters, and, when the linking unit materializes that
/// class, the constructor of the materialized class the call selects.
pub(super) struct LinkedConstructor {
    pub(super) target: ConstructorTarget,
    pub(super) declaration: super::constructor_calls::ConstructorDeclaration,
    pub(super) materialized: Option<crate::ir::IrConstructorTarget>,
    /// The local allocating entry this unit runs for the selected constructor, either a value
    /// class construction or the template of a constructor whose storage the target lays out.
    pub(super) body: Option<crate::ir::FunId>,
}

/// A read-only property of a dependency class whose getter the unit emits.
pub(super) struct EmittedProperty {
    /// The property's declared spelling.
    pub(super) name: Box<str>,
    /// The emitted getter: a member of `owner`, or a top-level function when there is none.
    pub(super) getter: crate::ir::FunId,
    pub(super) owner: Option<Ty>,
    pub(super) ret: Ty,
}

/// Where a linked constructor call constructs.
#[derive(Clone, Copy, Debug)]
pub(super) enum ConstructorTarget {
    /// The dependency constructor the provider realizes.
    External(crate::fir::ExternalCallableId),
    /// The constructor of a class the module being compiled redeclares, which the program links
    /// the library's constructor signature to.
    Program(crate::fir::DeclarationId),
}

/// The dependency property a call of one of its accessors reads or writes, as a source access of
/// the property is checked: the provider's property identity, whether the accessor is its setter,
/// and the accessor's dispatch receiver, parameters (context parameters, extension receiver, and a
/// setter's value) and result.
pub(super) struct LinkedAccessor {
    pub(super) property: crate::fir::ExternalPropertyId,
    pub(super) write: bool,
    pub(super) receiver: Option<Ty>,
    pub(super) params: Vec<Ty>,
    pub(super) ret: Ty,
    pub(super) context_count: usize,
    /// The accessor's leading parameter after its context parameters is the property's extension
    /// receiver.
    pub(super) extension_receiver: bool,
    /// As [`LinkedCallee::class_type_parameters`].
    pub(super) class_type_parameters: Vec<String>,
    /// The exact provider-selected external accessor called by this property operation, when the
    /// target is a dependency property.
    pub(super) callable: Option<crate::fir::ExternalCallableId>,
    /// This accessor's own formal identities and bounds, distinct from declaring-class formals.
    pub(super) type_parameters: Vec<crate::types::TyParamName>,
    pub(super) type_parameter_bounds: Vec<Vec<Ty>>,
    pub(super) reified_type_parameters: Vec<u32>,
}

/// The value of a serialized constant typed `ty`, and the type the lowered constant has: `null`
/// is the null value, typed `Nothing?`; an unsigned constant is typed its unsigned type; any other
/// constant has its value's own type.
pub(super) fn constant_value(constant: &KlibIrConstant, ty: Ty) -> Lowered<(IrConst, Ty)> {
    let (value, constant_ty) = match constant {
        KlibIrConstant::Null => {
            if ty != Ty::nullable(Ty::Nothing) {
                return Err(mismatch("a `null` is not typed `Nothing?`"));
            }
            return Ok((IrConst::Null, Ty::Null));
        }
        KlibIrConstant::Boolean(value) => (IrConst::Boolean(*value), Ty::Boolean),
        KlibIrConstant::Char(value) => (IrConst::Char(*value), Ty::Char),
        KlibIrConstant::Byte(value) => (IrConst::Byte(*value), Ty::Byte),
        KlibIrConstant::Short(value) => (IrConst::Short(*value), Ty::Short),
        KlibIrConstant::Int(value) => (IrConst::Int(*value), Ty::Int),
        KlibIrConstant::Long(value) => (IrConst::Long(*value), Ty::Long),
        KlibIrConstant::Float(value) => (IrConst::Float(*value), Ty::Float),
        KlibIrConstant::Double(value) => (IrConst::Double(*value), Ty::Double),
        KlibIrConstant::String(value) => (IrConst::String(value.as_str().into()), Ty::String),
    };
    if constant_ty != ty {
        // An unsigned constant is serialized as its signed value of the same width, typed
        // `UByte`, `UShort`, `UInt` or `ULong`: the bits are the unsigned value's.
        let unsigned = match (&value, ty) {
            (IrConst::Byte(bits), Ty::UByte) => IrConst::UByte(*bits as u8),
            (IrConst::Short(bits), Ty::UShort) => IrConst::UShort(*bits as u16),
            (IrConst::Int(bits), Ty::UInt) => IrConst::UInt(*bits as u32),
            (IrConst::Long(bits), Ty::ULong) => IrConst::ULong(*bits as u64),
            _ => return unsupported("a constant of another type than its value's"),
        };
        return Ok((unsigned, ty));
    }
    Ok((value, ty))
}

/// Where a dependency top-level property's backing field lives.
#[derive(Clone)]
pub(super) enum StaticStorage {
    /// Stored in `ir.statics[index]` of this unit.
    Local(u32),
    /// Materialized in an earlier dependency support unit and reached through its published entry.
    External {
        module: Box<str>,
        file: u32,
        slot: u32,
    },
}

/// The static storage a top-level property's backing field is realized as in a unit.
#[derive(Clone)]
pub(super) struct StaticField {
    pub(super) storage: StaticStorage,
    pub(super) ty: Ty,
    /// Whether a body may store to it: the field is not final.
    pub(super) writable: bool,
}

/// The body of the function that stores `value`, a top-level property's initial value, in the
/// property's static.
pub(super) fn static_store_body(ir: &mut IrFile, field: StaticField, value: ExprId) -> ExprId {
    let store = match field.storage {
        StaticStorage::Local(index) => ir.add_expr(IrExpr::SetStatic { index, value }),
        StaticStorage::External { module, file, slot } => ir.add_expr(IrExpr::Call {
            callee: Box::new(crate::ir::Callee::DependencySupportEntry {
                entry: crate::ir::DependencySupportEntry::StaticWrite { module, file, slot },
                params: vec![field.ty],
                ret: Ty::Unit,
            }),
            dispatch_receiver: None,
            args: vec![value],
        }),
    };
    ir.set_logical_type(store, Ty::Unit);
    let body = ir.add_expr(IrExpr::Block {
        stmts: vec![store],
        value: None,
    });
    ir.callable_scopes.insert(body);
    body
}

/// What an accessor call reaches.
pub(super) enum LinkedAccessorCall {
    /// The provider's property, read or written through its accessor.
    Property(LinkedAccessor),
    /// The accessor function this unit emits, called as any function of the unit is: a member of
    /// a class the unit materializes, or a top-level accessor, generic ones among them.
    Function(Box<LinkedCallee>),
    /// The property `property` of `owner`, a class the module being compiled redeclares, which
    /// the program links the library's accessor to: read or written, as `write` says, as another
    /// file of the module accesses it. `ty` is the property's type.
    Program {
        property: crate::fir::PropertyId,
        write: bool,
        owner: TypeName,
        ty: Ty,
    },
}

/// The function a body is lowered into: its serialized symbol, the only target its `return`s may
/// name, and the unit function that holds it.
#[derive(Clone, Copy)]
pub(super) struct LoweredFunction<'a> {
    pub(super) symbol: &'a KlibIrSymbol,
    pub(super) function: FunId,
}

/// Lowers the body of one function into `ir`.
pub(super) struct BodyLowering<'a> {
    arena: &'a KlibIrArena,
    function: LoweredFunction<'a>,
    header: &'a FunctionHeader,
    /// The header's type parameters, with the type parameters of other declarations the body
    /// names bound to their erasure.
    types: KlibTypeParameters,
    builtins: &'a IrBuiltinOperators,
    ir: &'a mut IrFile,
    linker: &'a mut dyn CallLinker,
    locals: LocalValues,
    /// Compiler temporaries that name another immutable value, by the initializer each read of
    /// them lowers as.
    compiler_aliases: HashMap<KlibIrSymbol, crate::metadata::klib_ir::tree::KlibIrVariableId>,
    /// Reads proven non-null where they are lowered: safe-call receiver temporaries inside the
    /// selector their `null` test guards, and fields a compiler-generated `when` tests.
    null_proven: HashSet<NullProvenRead>,
    /// The `lateinit` local variables this body, or the body enclosing it, declared.
    lateinit_locals: HashSet<KlibIrSymbol>,
    /// All enclosing return-target declarations, including tail-only blocks without a frame.
    returnable_targets: Vec<KlibIrSymbol>,
    /// Enclosing serialized returnable blocks, whose exact symbols own their local exits.
    returnable_frames: Vec<compiler_blocks::ReturnableFrame>,
    /// The loops enclosing the expression being lowered, innermost last: each serialized loop
    /// identity with the label its `break`s and `continue`s name.
    loops: Vec<(u32, String)>,
    /// Loops whose lowered bodies contain a `break` that names that loop.
    breakable_loops: HashSet<u32>,
    /// The coercions of an erased body's values to their erasure, which a conversion back to the
    /// declared type cancels.
    erasure_coercions: HashSet<ExprId>,
    /// The precise result type of a lowered call whose serialized type approximates an
    /// intersection of bounds, which the call is typed by instead.
    approximated_calls: HashMap<ExprId, Ty>,
    instance_storage: Option<instance_storage::InstanceStorageFrame<'a>>,
    /// Enclosing values a member of an object literal reads through its constructor fields.
    captures: HashMap<KlibIrSymbol, object_literals::CaptureField>,
    /// The members of the object literals being lowered, by serialized signature.
    object_members:
        HashMap<crate::metadata::klib_ir::KlibIrSignature, object_literals::ObjectMember>,
    /// The local classes declared as statements of this body, by constructor signature.
    local_classes: HashMap<crate::metadata::klib_ir::KlibIrSignature, object_literals::LocalClass>,
    /// The local functions declared as statements of this body or an enclosing one, by
    /// signature.
    local_functions:
        HashMap<crate::metadata::klib_ir::KlibIrSignature, local_functions::LocalFunction>,
    /// The member function whose `return`s are being lowered, when that is not the template.
    member_return: Option<KlibIrSymbol>,
    /// The result type of [`Self::member_return`].
    member_result: Option<Ty>,
    /// The declarations enclosing this closure whose `return`s its body may name, innermost last,
    /// with their result types: a non-local return, valid only where the closure is inlined.
    enclosing_returns: Vec<(KlibIrSymbol, Ty)>,
    constructed_return: Option<blocks::ConstructedReturn>,
    /// The values the closures and local declarations nested in this body mention.
    nested_reads: HashSet<&'a KlibIrSymbol>,
    /// The values the closures and local declarations nested in this body assign.
    nested_writes: HashSet<&'a KlibIrSymbol>,
    /// The assignments of this frame, by the value they assign, and the ones lowered so far.
    frame_stores: HashMap<&'a KlibIrSymbol, Vec<KlibIrExprId>>,
    lowered_stores: HashSet<KlibIrExprId>,
    /// `nested_reads` was computed for this body's statements, so a local absent from it is known
    /// to be captured by no nested declaration.
    frame_values_recorded: bool,
    /// Whether this body is a closure's own, lowered inside the body that declares it.
    nested_closure: bool,
    /// The values this body and the declarations nested in it assign.
    assigned: HashSet<&'a KlibIrSymbol>,
    /// The closure parameters its function type proves non-null, which hold that proof while
    /// the body assigns none of them.
    proven_parameters: Vec<KlibIrSymbol>,
}

impl<'a> BodyLowering<'a> {
    pub(super) fn new(
        arena: &'a KlibIrArena,
        function: LoweredFunction<'a>,
        header: &'a FunctionHeader,
        builtins: &'a IrBuiltinOperators,
        ir: &'a mut IrFile,
        linker: &'a mut dyn CallLinker,
    ) -> Lowered<Self> {
        let mut types = header.type_parameters().clone();
        linker.bind_foreign_type_parameters(arena, &mut types)?;
        Ok(Self {
            arena,
            function,
            header,
            types,
            builtins,
            ir,
            linker,
            locals: LocalValues::after(header.parameter_count()),
            compiler_aliases: HashMap::default(),
            null_proven: HashSet::default(),
            lateinit_locals: HashSet::default(),
            returnable_targets: Vec::new(),
            returnable_frames: Vec::new(),
            loops: Vec::new(),
            breakable_loops: HashSet::default(),
            erasure_coercions: HashSet::default(),
            approximated_calls: HashMap::default(),
            instance_storage: None,
            captures: HashMap::default(),
            member_return: None,
            member_result: None,
            object_members: HashMap::default(),
            enclosing_returns: Vec::new(),
            constructed_return: None,
            local_classes: HashMap::default(),
            local_functions: HashMap::default(),
            nested_reads: HashSet::default(),
            nested_writes: HashSet::default(),
            frame_stores: HashMap::default(),
            lowered_stores: HashSet::default(),
            frame_values_recorded: false,
            nested_closure: false,
            assigned: HashSet::default(),
            proven_parameters: Vec::new(),
        })
    }

    /// This body as a member of the materialized class `class`, which `declaring` declares and
    /// which reads its receiver's
    /// `fields`, the backing fields of `properties`. A value class member reads its one value
    /// and writes nothing.
    pub(super) fn reading_through(
        mut self,
        class: crate::ir::ClassId,
        declaring: &'a KlibIrSymbol,
        fields: &[&'a crate::metadata::klib_ir::tree::KlibIrField],
        properties: Vec<(&'a KlibIrSymbol, &'a KlibIrSymbol)>,
        value: bool,
        explicit_receiver: Option<Ty>,
    ) -> Self {
        let declared = &self.ir.classes[class as usize].fields;
        self.instance_storage = Some(instance_storage::InstanceStorageFrame::member(
            class,
            declaring,
            fields
                .iter()
                .zip(declared)
                .map(|(field, declared)| (&field.base.symbol, declared.ty, declared.is_final())),
            properties,
            explicit_receiver.or_else(|| self.header.value_receiver()),
            value,
        ));
        self
    }

    /// This member body as one of an inner class, whose property references may designate the
    /// fields of the class holding its instance, `enclosing`.
    pub(super) fn designating_within(mut self, enclosing: Option<EnclosingStorage<'a>>) -> Self {
        self.instance_storage = self
            .instance_storage
            .take()
            .map(|frame| frame.within(enclosing));
        self
    }

    fn statement(&mut self, statement: &KlibIrStatement) -> Lowered<ExprId> {
        match statement {
            KlibIrStatement::Expression(expression) => self.discarded(*expression),
            KlibIrStatement::Variable(variable) => self.variable(*variable),
            KlibIrStatement::Function(function) => self.local_function_statement(*function),
            KlibIrStatement::Class(class) => self.local_class_statement(*class),
            KlibIrStatement::LocalDelegatedProperty(_) => unsupported("a local delegated property"),
            KlibIrStatement::TypeAlias(_) => unsupported("a local type alias"),
        }
    }

    /// `id` evaluated for its effect alone: a statement of a block, a block's trailing value or a
    /// branch of a `Unit` `when`. A KLIB coerces a value of another type to `Unit` there; the
    /// source states no conversion, and checked FIR lowering lowers the value itself.
    fn discarded(&mut self, id: KlibIrExprId) -> Lowered<ExprId> {
        let expression = self.arena.expr(id);
        if let KlibIrExprKind::TypeOperator {
            operator: KlibIrTypeOperator::ImplicitCoercionToUnit,
            operand,
            argument,
        } = &expression.kind
        {
            if self.semantic(*operand)? != Ty::Unit
                || self.ty(expression, "coercion to `Unit`")? != Ty::Unit
            {
                return Err(mismatch("a coercion to `Unit` is typed apart from `Unit`"));
            }
            return self.expression(*argument);
        }
        self.expression(id)
    }

    fn expression(&mut self, id: KlibIrExprId) -> Lowered<ExprId> {
        let arena = self.arena;
        let expression = arena.expr(id);
        let (lowered, ty) = match &expression.kind {
            KlibIrExprKind::Const(constant) => {
                let ty = self.ty(expression, "constant")?;
                self.constant(constant, ty)?
            }
            KlibIrExprKind::GetValue { symbol, origin: _ } => {
                let ty = self.ty(expression, "value read")?;
                let read = self.read(symbol)?;
                (read, self.read_type(symbol, ty))
            }
            KlibIrExprKind::Call {
                access,
                super_qualifier,
            } => {
                let ty = expression
                    .ty
                    .ok_or(KlibBodyDeclineReason::UntypedExpression("call"))?;
                let ty = self.call_result_semantic(arena, ty, access)?;
                let (lowered, ty) = if let Some(qualifier) = super_qualifier {
                    (self.super_call(qualifier, access, ty)?, ty)
                } else {
                    let call = self.call(access, ty)?;
                    // A result the producer wrote at the top type keeps the type the call applied.
                    let ty = match self.ir.expr(call) {
                        IrExpr::Call { callee, .. } => match &**callee {
                            Callee::External { ret, .. } => {
                                call_result_types::narrowed_top_result(ty, *ret)
                            }
                            _ => ty,
                        },
                        _ => ty,
                    };
                    (call, ty)
                };
                let ty = self.approximated_calls.remove(&lowered).unwrap_or(ty);
                (lowered, ty)
            }
            KlibIrExprKind::Return { target, value } => {
                let ty = self.ty(expression, "`return`")?;
                (self.return_value(target, *value)?, ty)
            }
            KlibIrExprKind::When { branches, origin } => {
                let ty = self.ty(expression, "`when`")?;
                (self.conditional(branches, origin.as_deref(), ty)?, ty)
            }
            KlibIrExprKind::SetValue {
                symbol,
                value,
                origin: _,
            } => {
                let ty = self.ty(expression, "assignment")?;
                self.lowered_stores.insert(id);
                (self.assignment(symbol, *value, ty)?, ty)
            }
            KlibIrExprKind::ConstructorCall {
                access,
                constructor_type_arguments,
            } => {
                if self.local_classes.contains_key(&access.symbol.signature) {
                    return self.construct_declared_local_class(id);
                }
                let ty = self.ty(expression, "constructor call")?;
                return self.constructor_call(access, *constructor_type_arguments, ty);
            }
            KlibIrExprKind::DelegatingConstructorCall(_) => {
                return unsupported("a delegating constructor call")
            }
            KlibIrExprKind::EnumConstructorCall(_) => {
                return unsupported("an enum constructor call")
            }
            KlibIrExprKind::FunctionReference { .. } => return unsupported("a function reference"),
            KlibIrExprKind::RichFunctionReference {
                bound_values,
                invoke,
                overridden,
                origin,
                ..
            } => {
                if let Some(reference) =
                    super::callable_references::declaration_reference(self.arena, expression)
                {
                    let ty = self.ty(expression, "callable reference")?;
                    let lowered = self.callable_reference(reference, ty)?;
                    return Ok(self.typed(lowered, ty));
                }
                if !super::closure_forms::unbound_rich_reference(&expression.kind)
                    && !super::closure_forms::adapted_rich_reference(self.arena, expression)
                    && !super::closure_forms::inlined_declaration_reference(self.arena, expression)
                {
                    return unsupported("a bound or reflective rich function reference");
                }
                let ty = self.ty(expression, "closure")?;
                // A reference to a declaration is typed as its reflective function class, which
                // applies the function type's parameters and result; its inlined wrapper is the
                // function of that function type.
                let ty = match ty.kind() {
                    crate::types::TyKind::Obj(_, arguments)
                        if !arguments.is_empty()
                            && super::closure_forms::inlined_declaration_reference(
                                self.arena, expression,
                            ) =>
                    {
                        let (result, parameters) =
                            arguments.split_last().expect("a non-empty application");
                        if self.arena.function(*invoke).base.flags
                            & crate::metadata::function_flags::IS_SUSPEND
                            != 0
                        {
                            Ty::fun_suspend(parameters.to_vec(), *result)
                        } else {
                            Ty::fun(parameters.to_vec(), *result)
                        }
                    }
                    _ => ty,
                };
                let crate::types::TyKind::Fun(signature) = ty.kind() else {
                    // A lambda converted to a functional interface implements the interface's
                    // one abstract method, the declaration the reference overrides.
                    let ty_id = expression
                        .ty
                        .ok_or_else(|| mismatch("a converted lambda has no serialized type"))?;
                    return self.converted_closure(
                        ty_id,
                        *invoke,
                        overridden,
                        ty,
                        super::closure_forms::closure_origin(self.arena, expression, origin),
                    );
                };
                // A suspend lambda overrides `SuspendFunctionN.invoke`, any other `FunctionN.invoke`.
                let invocation = match &overridden.signature {
                    crate::metadata::klib_ir::KlibIrSignature::Public(invoke)
                        if overridden.kind
                            == crate::metadata::klib_ir::KlibIrSymbolKind::Function =>
                    {
                        // A reference to a declaration overrides the invocation its reflective
                        // function class inherits.
                        if super::closure_forms::inlined_declaration_reference(
                            self.arena, expression,
                        ) {
                            super::klib_types::reference_invocation_arity(invoke, signature.suspend)
                        } else if signature.suspend {
                            super::klib_types::suspend_function_invocation_arity(invoke)
                        } else {
                            super::klib_types::function_invocation_arity(invoke)
                        }
                    }
                    _ => None,
                };
                if invocation != Some(signature.params.len()) {
                    return Err(mismatch(
                        "a rich closure does not override its function invocation",
                    ));
                }
                let form = super::closure_forms::closure_origin(self.arena, expression, origin);
                (self.closure(*invoke, ty, form, bound_values)?, ty)
            }
            // A reference to a property of this member's class designates its field for the
            // atomic access that consumes it, directly or as a lambda's result; the class's
            // properties are this unit's storage, not dependency properties. A reference to any
            // other property is a `KProperty` value.
            KlibIrExprKind::RichPropertyReference { .. }
            | KlibIrExprKind::PropertyReference { .. } => {
                let ty = self.ty(expression, "property reference")?;
                return if self.designates_field(expression) {
                    self.field_designation(expression, ty)
                } else {
                    self.property_reference(expression, ty)
                };
            }
            KlibIrExprKind::LocalDelegatedPropertyReference { .. } => {
                return unsupported("a local delegated property reference")
            }
            KlibIrExprKind::Block {
                statements,
                origin: None,
            } => {
                // A block's type is its source block's, which checked FIR lowering records itself.
                let ty = self.ty(expression, "block")?;
                return self.block_of_type(statements, ty);
            }
            KlibIrExprKind::Block {
                statements,
                origin: Some(origin),
            } if origin == "ELVIS" => {
                let ty = self.ty(expression, "Elvis block")?;
                return self.elvis_block(statements, ty);
            }
            KlibIrExprKind::Block {
                statements,
                origin: Some(origin),
            } if matches!(
                origin.as_str(),
                "INLINE_ARGS_CONTAINER"
                    | "ARGUMENTS_REORDERING_FOR_CALL"
                    | "WHEN"
                    | "PLUSEQ"
                    | "MINUSEQ"
                    | "MULTEQ"
                    | "DIVEQ"
                    | "PERCEQ"
                    | "POSTFIX_INCR"
                    | "POSTFIX_DECR"
                    | "PREFIX_INCR"
                    | "PREFIX_DECR"
            ) =>
            {
                let ty = self.ty(expression, "compiler expression block")?;
                return self.temporary_expression_block(statements, ty);
            }
            KlibIrExprKind::Block {
                statements,
                origin: Some(origin),
            } if origin == "SAFE_CALL" => {
                let ty = self.ty(expression, "safe call")?;
                return self.safe_call_block(statements, ty);
            }
            KlibIrExprKind::Block {
                statements,
                origin: Some(origin),
            } if origin == "FOR_LOOP" => {
                let ty = self.ty(expression, "`for` loop")?;
                return self.for_loop(statements, ty);
            }
            KlibIrExprKind::Block {
                statements,
                origin: Some(origin),
            } if origin == "OBJECT_LITERAL" => return self.object_literal(statements),
            KlibIrExprKind::Block { .. } => {
                return unsupported("a block of a compiler-introduced form");
            }
            // A composite is a block that opens no scope: the variables it declares stay visible
            // after it. A body's locals are declared by their symbols, so the block lowers as a
            // block does. A destructuring declaration is one: its temporary and the variables it
            // binds are plain declarations in order.
            KlibIrExprKind::Composite { statements, origin }
                if origin
                    .as_deref()
                    .is_none_or(|origin| origin == "DESTRUCTURING_DECLARATION") =>
            {
                self.ty(expression, "composite block")?;
                return self.block(statements);
            }
            KlibIrExprKind::Composite { .. } => return unsupported("a composite block"),
            KlibIrExprKind::ReturnableBlock {
                symbol,
                statements,
                origin: None,
            } => {
                let ty = self.ty(expression, "returnable block")?;
                return self.returnable_block(symbol, statements, ty);
            }
            KlibIrExprKind::ReturnableBlock { .. } => {
                return unsupported("a returnable block of a compiler-introduced form")
            }
            KlibIrExprKind::InlinedFunctionBlock { .. } => {
                return unsupported("an inlined function block")
            }
            KlibIrExprKind::TypeOperator {
                operator,
                operand,
                argument,
            } => {
                let ty = self.ty(expression, "type operator")?;
                return self.type_operator(*operator, *operand, *argument, ty);
            }
            KlibIrExprKind::GetField {
                symbol,
                receiver,
                super_qualifier,
                ..
            } => {
                let ty = self.ty(expression, "field read")?;
                return self.initialized_field(
                    symbol,
                    super_qualifier.as_ref(),
                    *receiver,
                    None,
                    ty,
                );
            }
            KlibIrExprKind::SetField {
                symbol,
                receiver,
                value,
                super_qualifier,
                ..
            } => {
                let ty = self.ty(expression, "field write")?;
                return self.initialized_field(
                    symbol,
                    super_qualifier.as_ref(),
                    *receiver,
                    Some(*value),
                    ty,
                );
            }
            KlibIrExprKind::GetObject(symbol) => {
                let ty = self.ty(expression, "object value")?;
                return self.object_value(symbol, ty);
            }
            KlibIrExprKind::GetClass(value) => {
                let ty = self.ty(expression, "class literal")?;
                return self.value_class_literal(*value, ty);
            }
            KlibIrExprKind::ClassReference { class, class_type } => {
                let ty = self.ty(expression, "class literal")?;
                return self.class_reference(class, *class_type, ty);
            }
            KlibIrExprKind::GetEnumValue(symbol) => {
                let ty = self.ty(expression, "enum entry")?;
                return self.enum_entry_value(symbol, ty);
            }
            KlibIrExprKind::Break { loop_id, label: _ } => {
                let ty = self.ty(expression, "`break`")?;
                (self.jump(*loop_id, ty, false)?, ty)
            }
            KlibIrExprKind::Continue { loop_id, label: _ } => {
                let ty = self.ty(expression, "`continue`")?;
                (self.jump(*loop_id, ty, true)?, ty)
            }
            KlibIrExprKind::While(serialized) => {
                // A loop is a statement: checked FIR lowering records no type for it.
                let ty = self.ty(expression, "loop")?;
                return self.loop_statement(serialized, false, ty);
            }
            KlibIrExprKind::DoWhile(serialized) => {
                let ty = self.ty(expression, "loop")?;
                return self.loop_statement(serialized, true, ty);
            }
            KlibIrExprKind::InstanceInitializerCall(_) => {
                return unsupported("an instance initializer call")
            }
            KlibIrExprKind::StringConcat(parts) => {
                let ty = self.ty(expression, "string template")?;
                (self.string_template(parts, ty)?, ty)
            }
            KlibIrExprKind::Throw(value) => {
                let ty = self.ty(expression, "`throw`")?;
                (self.throw(*value, ty)?, ty)
            }
            KlibIrExprKind::Try {
                result,
                catches,
                finally,
            } => {
                // A KLIB types a `try` by where it is used; checked FIR types one whose block and
                // every `catch` leave the function as `Nothing`.
                let ty = self.ty(expression, "`try`")?;
                let leaves = ty == Ty::Unit && self.terminates(id);
                let lowered = self.try_expression(*result, catches, *finally, ty, leaves)?;
                (lowered, if leaves { Ty::Nothing } else { ty })
            }
            KlibIrExprKind::Vararg {
                element_type,
                elements,
            } => {
                let ty = self.ty(expression, "a vararg array")?;
                (self.vararg_array(*element_type, elements, ty)?, ty)
            }
            KlibIrExprKind::FunctionExpression { function, origin } => {
                let ty = self.ty(expression, "closure")?;
                (self.closure(*function, ty, origin.as_deref(), &[])?, ty)
            }
            KlibIrExprKind::DynamicMember { .. } => return unsupported("a dynamic member access"),
            KlibIrExprKind::DynamicOperator { .. } => return unsupported("a dynamic operator"),
            KlibIrExprKind::Error { .. } => return unsupported("an error expression"),
            KlibIrExprKind::ErrorCall { .. } => return unsupported("an error call"),
            KlibIrExprKind::Missing => return unsupported("an omitted argument"),
        };
        Ok(self.typed(lowered, ty))
    }

    /// Record `ty` as the checked type of the freshly lowered `lowered`, as checked FIR lowering
    /// records the type of every expression it lowers, around the bottom-value completion it
    /// attaches to a `Nothing` producer.
    fn typed(&mut self, lowered: ExprId, ty: Ty) -> ExprId {
        self.ir.set_logical_type(lowered, ty);
        let completed = complete_bottom_value(self.ir, lowered, ty);
        self.ir.set_logical_type(completed, ty);
        completed
    }

    /// The type serialized for `expression`, a `form`.
    fn ty(&self, expression: &KlibIrExpr, form: &'static str) -> Lowered<Ty> {
        let ty = expression
            .ty
            .ok_or(KlibBodyDeclineReason::UntypedExpression(form))?;
        self.semantic(ty)
    }

    /// A type used in this body, including a non-public class of the body's own library.
    fn semantic(&self, id: KlibIrTypeId) -> Lowered<Ty> {
        super::klib_types::semantic_type_in(self.arena, &self.types, id, &|signature| {
            self.linker.local_class(signature)
        })
    }

    /// Whether `actual` is an anonymous or local class declared in this body and `expected` is
    /// one of the supertypes that class was lowered with.
    fn local_class_subtype(&self, actual: Ty, expected: Ty) -> bool {
        if actual.is_nullable() && !expected.is_nullable() {
            return false;
        }
        // A serialized type of such a class applies the type parameters of the declaration it is
        // local to, which the class itself does not declare: it names the same class.
        if self.local_class(actual).is_some()
            && actual.non_null().kotlin_class_internal()
                == expected.non_null().kotlin_class_internal()
        {
            return true;
        }
        let parameters = self.header.type_parameters();
        self.local_class_supertypes(actual)
            .is_some_and(|mut supertypes| {
                supertypes.any(|supertype| self.linker.is_subtype(parameters, supertype, expected))
            })
    }

    /// The direct supertypes recorded for the local or anonymous class lowered in this body that
    /// the non-null `actual` names; `None` when it names no such class.
    fn local_class_supertypes(&self, actual: Ty) -> Option<impl Iterator<Item = Ty> + '_> {
        let class = self.local_class(actual)?;
        Some(
            class
                .supertypes
                .iter()
                .copied()
                .chain(std::iter::once(Ty::obj_name(class.superclass))),
        )
    }

    /// The generic class `owner` as `sub` applies it through its hierarchy: through the supertypes
    /// recorded for a local or anonymous class lowered in this body, or the calling compilation's
    /// class model otherwise.
    fn applied_supertype(&self, sub: Ty, owner: TypeName) -> Option<Ty> {
        match self.local_class_supertypes(sub) {
            Some(mut supertypes) => {
                supertypes.find_map(|supertype| self.linker.applied_supertype(supertype, owner))
            }
            None => match sub.non_null().kind() {
                // A type parameter is a subtype of `owner` through its declared bounds.
                crate::types::TyKind::TyParam(name, _) => self
                    .header
                    .type_parameters()
                    .declared_bounds(name.as_str())?
                    .iter()
                    .find_map(|&bound| self.applied_supertype(bound, owner)),
                _ => self.linker.applied_supertype(sub, owner),
            },
        }
    }

    /// The anonymous or local class lowered in this body that `ty` names.
    fn local_class(&self, ty: Ty) -> Option<&crate::ir::IrClass> {
        let name = ty.non_null().kotlin_class_internal()?;
        self.ir.classes.iter().find(|class| {
            class.fq_name == name && (class.is_anonymous_object || class.is_local_class)
        })
    }

    /// Whether `supertype` counts as a supertype of `subtype`: one recorded for a local or
    /// anonymous class lowered in this body, or one the calling compilation's class model proves.
    fn is_supertype_of(&self, supertype: Ty, subtype: Ty) -> bool {
        self.local_class_subtype(subtype, supertype)
            || self
                .linker
                .is_subtype(self.header.type_parameters(), subtype, supertype)
            || self.linker.is_subtype_over(
                self.header.type_parameters(),
                subtype,
                supertype,
                &|ty| self.local_class_supertypes(ty).map(Iterator::collect),
            )
    }

    /// Lower `id` as a value used where `expected` is. The serialized body states every
    /// conversion explicitly but the two Kotlin leaves implicit, as checked FIR does: a value is
    /// one of each of its supertypes, with no conversion, and the widening of a non-null value to
    /// a nullable type is marked with the coercion checked FIR lowering places. `null` is a value
    /// of every nullable type. Any other use, such as an erased body's value where its declared
    /// type is expected, is a conversion the body must state.
    fn operand(&mut self, id: KlibIrExprId, expected: Ty) -> Lowered<ExprId> {
        self.operand_capturing(id, expected, None)
    }

    /// [`Self::operand`] for an argument of a call, whose callee declaration `site` names: a
    /// star-projected argument is also a value of the parameter when the call binds the type
    /// parameter the parameter applies there to the capture of that star.
    fn operand_capturing(
        &mut self,
        id: KlibIrExprId,
        expected: Ty,
        site: Option<CaptureSite<'_>>,
    ) -> Lowered<ExprId> {
        let lowered = self.expression(id)?;
        let actual = self.lowered_type(lowered);
        if is_value_of(actual, expected) {
            return Ok(lowered);
        }
        // A function value crosses into its own erasure unchanged: a prepared inline body passes
        // one of its generic function values at the declaration's erasures, and a body that
        // binds another declaration's type parameter to its erasure passes a generated atomicfu
        // helper's action at `Any?` where its caller's lambda keeps the element type it reads.
        // This is a representation boundary, not a Kotlin function subtype conversion; the value
        // is used at the type it was declared with.
        let erased_function = matches!(actual.non_null().kind(), crate::types::TyKind::Fun(_))
            && self.header.erased(actual) == expected;
        if erased_function
            || (self.types.binds_any_erasure() && erases_function_positions(actual, expected))
        {
            let erased = self.coercion(lowered, expected);
            self.erasure_coercions.insert(erased);
            return Ok(erased);
        }
        if let Some(widened) = self.nullable_widening(lowered, actual, expected) {
            return Ok(widened);
        }
        if let Some(narrowed) = self.null_proven_read(id, lowered, actual, expected)? {
            return Ok(narrowed);
        }
        if site.is_some_and(|site| captures_star_projection(actual, expected, site)) {
            return Ok(lowered);
        }
        // A value typed through `out` projections of the arguments the call binds exactly (a
        // lambda of `(K) -> Box<out Any>?` where the call bound `T` to `Any` expects
        // `(K) -> Box<Any>?`) has the representation of the expected type.
        if actual != expected && super::type_evidence::same_representation(actual, expected) {
            let coerced = self.coercion(lowered, expected);
            return Ok(self.typed(coerced, expected));
        }
        // A body a compiler plugin generates may use a value of a type parameter's declared bound
        // as a value of the parameter, as an atomicfu helper initializes a `T` from the `Any?` its
        // field intrinsic reads. kotlinc's backends represent both by the parameter's erasure; the
        // value crosses with the coercion a generic declaration's boundary places.
        // The parameter may be used nullable (`T?`): its erasure is its bound, made nullable.
        let parameter = expected.non_null();
        let erasure = parameter.ty_param_bound().map(|bound| {
            if expected.is_nullable() {
                Ty::nullable(bound)
            } else {
                bound
            }
        });
        if parameter.is_ty_param() && erasure == Some(actual) {
            let coerced = self.coercion(lowered, expected);
            return Ok(self.typed(coerced, expected));
        }
        if let Some(read) = self.atomic_reference_read(lowered, actual, expected) {
            return Ok(read);
        }
        let Some(upcast) = self.upcast(lowered, actual, expected) else {
            return self.erased_use(id, lowered, expected);
        };
        if upcast != lowered {
            let IrExpr::TypeOp {
                klib_operand_coercion,
                ..
            } = &mut self.ir.exprs[upcast as usize]
            else {
                unreachable!("a converted subtype operand is a type operation");
            };
            *klib_operand_coercion = true;
        }
        Ok(upcast)
    }

    /// `value`, of the type `actual`, as a value of its supertype `expected`: the value itself, or
    /// the coercion checked FIR lowering places when nullability or value/reference shape changes.
    /// `None` when `expected` is not a supertype of `actual`.
    fn upcast(&mut self, value: ExprId, actual: Ty, expected: Ty) -> Option<ExprId> {
        if !self.is_supertype_of(expected, actual) {
            return None;
        }
        Some(
            if actual.is_nullable() == expected.is_nullable()
                && actual.is_reference() == expected.is_reference()
            {
                value
            } else {
                let coerced = self.coercion(value, expected);
                self.typed(coerced, expected)
            },
        )
    }

    /// The type recorded for an expression this lowering produced.
    fn lowered_type(&self, expression: ExprId) -> Ty {
        self.ir
            .checked_type(expression)
            .expect("every lowered value is typed")
    }

    /// The constant `constant` the KLIB types `ty`, with the type checked FIR lowering records for
    /// it: `null` is serialized as `Nothing?` and typed as the null literal.
    fn constant(&mut self, constant: &KlibIrConstant, ty: Ty) -> Lowered<(ExprId, Ty)> {
        let (value, constant_ty) = constant_value(constant, ty)?;
        Ok((self.ir.add_expr(IrExpr::Const(value)), constant_ty))
    }

    /// The field of the enclosing instance `capture` names, read from this frame's receiver.
    fn capture_field(&mut self, capture: object_literals::CaptureField) -> ExprId {
        let receiver = self.ir.add_expr(IrExpr::GetValue(0));
        self.ir
            .set_logical_type(receiver, Ty::obj_name(capture.class_name));
        self.ir.add_expr(IrExpr::GetField {
            receiver,
            class: capture.class,
            index: capture.index,
        })
    }

    fn read(&mut self, symbol: &KlibIrSymbol) -> Lowered<ExprId> {
        if let Some(capture) = self.captures.get(symbol).copied() {
            let field = self.capture_field(capture);
            return Ok(match capture.cell {
                Some(elem) => self.ir.add_expr(IrExpr::RefGet {
                    holder: field,
                    elem,
                }),
                None => field,
            });
        }
        if let Some((_, initializer)) = self.compiler_alias(symbol) {
            return self.expression(initializer);
        }
        let (index, stability, erased) = if let Some(local) = self.locals.get(symbol) {
            if local.shared {
                return Ok(self.cell_read(local.index, local.ty));
            }
            (local.index, Some(local.stability()), None)
        } else if let Some((index, element)) = self.captured_cell(symbol) {
            return Ok(self.cell_read(index, element));
        } else {
            let parameter = self
                .header
                .value(symbol)
                .ok_or(KlibBodyDeclineReason::ForeignValue)?;
            let stability = parameter.stable_read.then_some(IrBindingStability::Stable);
            (parameter.index, stability, parameter.erased)
        };
        let read = self.ir.add_expr(IrExpr::GetValue(index));
        if let Some(stability) = stability {
            self.ir.binding_read_stability.insert(read, stability);
        }
        Ok(match erased {
            Some(erased) => {
                // The read itself is of the declared type; its use is of the erasure.
                let declared = self.header.slot_type(index);
                self.ir.set_logical_type(read, declared);
                let coercion = self.coercion(read, erased);
                self.erasure_coercions.insert(coercion);
                coercion
            }
            None => read,
        })
    }

    /// The type a read of `symbol` the body types `serialized` has: a function-typed parameter of
    /// an erased body is read at its declared type, which its invocations convert from. The
    /// erasure also drops the markers of a function type's context parameters and receiver.
    fn read_type(&self, symbol: &KlibIrSymbol, serialized: Ty) -> Ty {
        if self.locals.get(symbol).is_some() {
            return serialized;
        }
        match self.header.value(symbol) {
            Some(parameter) if parameter.erased.is_none() => {
                let declared = self.header.slot_type(parameter.index);
                let erased = self.header.erased(declared);
                if erased == serialized
                    || super::function_lowering::plain_function_type(erased) == serialized
                {
                    declared
                } else {
                    serialized
                }
            }
            _ => serialized,
        }
    }

    /// `value` without the coercion of a declared value to its erasure this lowering placed on
    /// it: the value at its declared type.
    fn without_erasure_coercion(&self, value: ExprId) -> ExprId {
        match self.ir.expr(value) {
            IrExpr::TypeOp { arg, .. } if self.erasure_coercions.contains(&value) => *arg,
            _ => value,
        }
    }

    /// `value`, of an erased type, as a value of the declared type `target`. A coercion of a
    /// declared value to its erasure cancels, and a conditional converts each branch, so the
    /// expanded body converts no value the source does not.
    fn declared_value(&mut self, value: ExprId, target: Ty) -> ExprId {
        let actual = self.lowered_type(value);
        if is_value_of(actual, target) || actual == Ty::Nothing {
            return value;
        }
        match self.ir.expr(value).clone() {
            IrExpr::TypeOp { arg, .. } if self.erasure_coercions.contains(&value) => {
                let inner = self.lowered_type(arg);
                if is_value_of(inner, target) {
                    return arg;
                }
                if let Some(widened) = self.nullable_widening(arg, inner, target) {
                    return widened;
                }
            }
            IrExpr::When { branches, origin } => {
                let branches = branches
                    .into_iter()
                    .map(|(condition, result)| (condition, self.declared_value(result, target)))
                    .collect();
                self.ir.exprs[value as usize] = IrExpr::When { branches, origin };
                self.ir.set_logical_type(value, target);
                if self.ir.whens.exhaustive.contains_key(&value) {
                    self.ir.whens.exhaustive.insert(value, target);
                }
                return value;
            }
            _ => {}
        }
        self.coercion(value, target)
    }

    /// `value` converted to `ty` by the coercion checked FIR lowering places at a generic
    /// declaration's boundary, which the target represents.
    fn coercion(&mut self, value: ExprId, ty: Ty) -> ExprId {
        self.ir
            .add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, value, ty))
    }

    /// Lower `id` as a value of the declared type `declared` where the body produces its erasure,
    /// as a prepared-inline copy passes an erased value to a function parameter's invocation.
    fn declared_operand(&mut self, id: KlibIrExprId, declared: Ty) -> Lowered<ExprId> {
        let lowered = self.expression(id)?;
        self.declared_lowered(lowered, declared)
    }

    /// The lowered `lowered` as a value of the declared type `declared`; see
    /// [`Self::declared_operand`].
    fn declared_lowered(&mut self, lowered: ExprId, declared: Ty) -> Lowered<ExprId> {
        let actual = self.lowered_type(lowered);
        if is_value_of(actual, declared) {
            return Ok(lowered);
        }
        let parameters = self.header.type_parameters();
        // A value of a subtype of `declared`, as `suspendCoroutine` passes its `SafeContinuation`
        // to a `(Continuation<T>) -> Unit` block, is one by subsumption, and so is an instance of
        // a local or anonymous class this body lowers, by its recorded supertypes. It crosses as
        // the checked source argument does, with the conversion the checker decides for the same
        // two types.
        if self.is_supertype_of(declared, actual) {
            return Ok(match crate::types::value_conversion(actual, declared) {
                None => lowered,
                Some(_) => self.coercion(lowered, declared),
            });
        }
        // A prepared copy also erases the type parameters of the inline functions it already
        // expanded, so the value may be typed with the erasure's bound: a supertype of `declared`.
        if actual != self.header.erased(declared)
            && !self.linker.is_subtype(parameters, declared, actual)
        {
            return Err(KlibBodyDeclineReason::ImplicitConversion);
        }
        Ok(self.declared_value(lowered, declared))
    }

    /// A local `val` or `var` with its initializer, lowered as checked FIR lowers the source
    /// declaration: a named variable in the next value slot, with no type of its own.
    fn variable(&mut self, id: KlibIrVariableId) -> Lowered<ExprId> {
        let variable = self.arena.variable(id);
        // A compiler temporary, such as the cast `other` of a data class's `equals`, is an unnamed
        // immutable local the source never names.
        if variable.base.origin == "IR_TEMPORARY_VARIABLE" {
            return self.unnamed_variable(id);
        }
        let ty = self.semantic(variable.ty)?;
        if variable.base.flags & super::local_values::IS_LATEINIT != 0 {
            self.lateinit_locals.insert(variable.base.symbol.clone());
        }
        let Some(initializer) = variable.initializer else {
            return self.deferred_variable(id, ty);
        };
        let init = self.operand(initializer, ty)?;
        // A `var` that copies a read the body proves non-null, and no code assigns, keeps that
        // proof: nothing can make it `null`.
        let copies_proven_read = ty.is_nullable()
            && !self.assigned.contains(&variable.base.symbol)
            && self
                .read_null_proof(initializer)
                .is_some_and(|proof| self.null_proven.contains(&proof));
        if copies_proven_read {
            self.null_proven
                .insert(NullProvenRead::Value(variable.base.symbol.clone()));
        }
        // Initializers can declare locals of their own. Allocate the enclosing declaration only
        // after those locals, as checked FIR does, and keep its symbol invisible until then.
        let local = self.shared_if_captured(variable, self.locals.slot(variable, ty)?);
        let init = self.cell_initializer(local, init);
        self.locals.declare(&variable.base.symbol, local)?;
        self.locals
            .record_name(&variable.base.symbol, &variable.name);
        Ok(self.named_local(local.index, ty, init, &variable.name))
    }

    /// Record the physical slot and spelling together, as checked FIR does for named locals.
    fn named_local(&mut self, slot: u32, ty: Ty, initializer: ExprId, name: &str) -> ExprId {
        let declaration = self.ir.add_expr(IrExpr::Variable {
            index: slot,
            ty,
            init: Some(initializer),
            named: true,
        });
        self.ir.value_names.insert(declaration, name.to_owned());
        declaration
    }

    /// A local declared without an initializer and assigned later (`val x: Int` followed by
    /// `x = …` on every path kotlinc's definite-assignment analysis proved). Checked FIR lowers the
    /// source declaration as a reassignable binding holding a target-neutral zero and records the
    /// declared type as deferred, so each backend chooses that type's physical zero.
    fn deferred_variable(&mut self, id: KlibIrVariableId, ty: Ty) -> Lowered<ExprId> {
        let variable = self.arena.variable(id);
        let local = self.shared_if_captured(variable, self.locals.deferred(variable, ty)?);
        self.locals.declare(&variable.base.symbol, local)?;
        self.locals
            .record_name(&variable.base.symbol, &variable.name);
        let lateinit = variable.base.flags & super::local_values::IS_LATEINIT != 0;
        let initializer = if local.shared {
            self.empty_cell(local)
        } else if lateinit {
            // A `lateinit` local holds `null` until its first assignment; kotlinc writes its reads as
            // explicit checks.
            self.ir.add_expr(IrExpr::Const(IrConst::Null))
        } else {
            let zero = self.ir.add_expr(IrExpr::Const(deferred_zero(ty)));
            self.ir.set_logical_type(zero, ty);
            zero
        };
        let declaration = self.named_local(local.index, ty, initializer, &variable.name);
        if !lateinit {
            self.ir.deferred_local_types.insert(declaration, ty);
        }
        Ok(declaration)
    }

    /// An assignment to a local `var`, typed `Unit` as the source assignment is.
    fn assignment(
        &mut self,
        symbol: &KlibIrSymbol,
        value: KlibIrExprId,
        ty: Ty,
    ) -> Lowered<ExprId> {
        let Some(local) = self.locals.get(symbol) else {
            if let Some(capture) = self.captures.get(symbol).copied() {
                // An object's member assigns a captured `var` through the cell its field holds.
                let Some(element) = capture.cell else {
                    return Err(mismatch("a body assigns a value its object captured"));
                };
                if ty != Ty::Unit {
                    return Err(mismatch("an assignment is not typed `Unit`"));
                }
                let value = self.operand(value, element)?;
                let holder = self.capture_field(capture);
                return Ok(self.ir.add_expr(IrExpr::RefSet {
                    holder,
                    elem: element,
                    value,
                }));
            }
            if let Some((index, element)) = self.captured_cell(symbol) {
                if ty != Ty::Unit {
                    return Err(mismatch("an assignment is not typed `Unit`"));
                }
                let value = self.operand(value, element)?;
                return Ok(self.cell_write(index, element, value));
            }
            return Err(match self.header.value(symbol) {
                Some(_) => mismatch("a body assigns a parameter"),
                None => KlibBodyDeclineReason::ForeignValue,
            });
        };
        if !local.mutable {
            return unsupported("an assignment that initializes a `val`");
        }
        if ty != Ty::Unit {
            return Err(mismatch("an assignment is not typed `Unit`"));
        }
        let value = self.operand(value, local.ty)?;
        if local.shared {
            return Ok(self.cell_write(local.index, local.ty, value));
        }
        Ok(self.ir.add_expr(IrExpr::SetValue {
            var: local.index,
            value,
        }))
    }

    fn return_value(&mut self, target: &KlibIrSymbol, value: KlibIrExprId) -> Lowered<ExprId> {
        if let Some(returned) = self.returnable_frame_exit(target, value)? {
            return Ok(returned);
        }
        let member = self
            .member_return
            .as_ref()
            .is_some_and(|member| member == target);
        if !member && target != self.function.symbol {
            return self.non_local_return(target, value);
        }
        let expected = self.member_result.unwrap_or(self.header.body_result());
        // A compiler plugin may return the call of an inline function it generated, typed `Unit`,
        // whose expansion never ends (an atomicfu `loop` whose action returns from the caller).
        // kotlinc inlines the call before it emits the return, which the expansion never
        // reaches, so the call stands in the return's place and no value converts. A call
        // already typed as the result returns as any value does.
        if matches!(self.arena.expr(value).kind, KlibIrExprKind::Call { .. })
            && self.terminates(value)
            && self
                .ty(self.arena.expr(value), "`return` value")
                .is_ok_and(|ty| !is_value_of(ty, expected))
        {
            return self.expression(value);
        }
        let mut value =
            if let Some(value) = self.constructed_return_value(target, value, expected)? {
                value
            } else if !member && self.header.erases_result() {
                // An erased body leaves the smart cast of its result to a type parameter out with the
                // parameter (`checkNotNull` returns its `value: T?` as `T` after its `null` test), and
                // Kotlin's inliner casts the inlined result to the call's result type implicitly.
                let lowered = self.expression(value)?;
                self.implicit_cast_of(lowered, expected, expected)?
            } else {
                self.operand(value, expected)?
            };
        if !member && self.header.body_result() != self.header.result() {
            value = self.declared_value(value, self.header.result());
        }
        let returned = self.ir.add_expr(IrExpr::Return(Some(value)));
        // The function's own return leaves the innermost callable.
        self.ir.checked_return_depths.insert(returned, 0);
        Ok(returned)
    }

    /// A closure's `return` from the enclosing declaration `target`, which checked FIR lowering
    /// records as a return as many lexical frames out as the closures it crosses. Inline expansion
    /// moves it a frame nearer at each one.
    fn non_local_return(&mut self, target: &KlibIrSymbol, value: KlibIrExprId) -> Lowered<ExprId> {
        let Some((frames, &(_, result))) = self
            .enclosing_returns
            .iter()
            .rev()
            .enumerate()
            .find(|(_, (symbol, _))| symbol == target)
        else {
            return Err(KlibBodyDeclineReason::ForeignReturnTarget);
        };
        let value = match self.constructed_return_value(target, value, result)? {
            Some(value) => value,
            None => self.operand(value, result)?,
        };
        let returned = self.ir.add_expr(IrExpr::Return(Some(value)));
        let depth = u32::try_from(frames + 1).expect("a closure nesting fits u32");
        self.ir.checked_return_depths.insert(returned, depth);
        Ok(returned)
    }

    /// `throw` of the value `value`, which checked FIR lowering lowers as the source operand.
    fn throw(&mut self, value: KlibIrExprId, ty: Ty) -> Lowered<ExprId> {
        if ty != Ty::Nothing {
            return Err(mismatch("a `throw` is not typed `Nothing`"));
        }
        let operand = self.expression(value)?;
        Ok(self.ir.add_expr(IrExpr::Throw { operand }))
    }
}

fn mismatch(detail: &str) -> KlibBodyDeclineReason {
    KlibBodyDeclineReason::SignatureMismatch(detail.to_owned())
}

fn unsupported<T>(form: &'static str) -> Lowered<T> {
    Err(KlibBodyDeclineReason::UnsupportedOperation(form))
}

/// Whether `expected` is `actual`'s function type with some parameter or result types erased to
/// `Any?`: the same `FunctionN` (or `SuspendFunctionN`) class and nullability, each position the
/// same type, the top type an erased type parameter reads as, or the same class whose type
/// arguments are erased the same way (`KMutableProperty0<Int>` as `KMutableProperty0<Any?>`).
fn erases_function_positions(actual: Ty, expected: Ty) -> bool {
    let (
        crate::types::TyKind::Fun(actual_signature),
        crate::types::TyKind::Fun(expected_signature),
    ) = (actual.non_null().kind(), expected.non_null().kind())
    else {
        return false;
    };
    let top = Ty::nullable(Ty::obj("kotlin/Any"));
    let position = |actual: Ty, expected: Ty| erases_type_arguments(actual, expected, top);
    actual.is_nullable() == expected.is_nullable()
        && actual_signature.params.len() == expected_signature.params.len()
        && actual_signature.suspend == expected_signature.suspend
        && actual_signature.context_count == expected_signature.context_count
        && actual_signature.has_receiver == expected_signature.has_receiver
        && position(actual_signature.ret, expected_signature.ret)
        && actual_signature
            .params
            .iter()
            .zip(&expected_signature.params)
            .all(|(actual, expected)| position(*actual, *expected))
}

/// Whether `expected` is `actual` with some type arguments, at any depth, erased to `top`.
fn erases_type_arguments(actual: Ty, expected: Ty, top: Ty) -> bool {
    if actual == expected || expected == top {
        return true;
    }
    let (
        crate::types::TyKind::Obj(actual_name, actual_arguments),
        crate::types::TyKind::Obj(expected_name, expected_arguments),
    ) = (actual.non_null().kind(), expected.non_null().kind())
    else {
        return false;
    };
    actual.is_nullable() == expected.is_nullable()
        && actual_name == expected_name
        && actual_arguments.len() == expected_arguments.len()
        && actual_arguments
            .iter()
            .zip(expected_arguments.iter())
            .all(|(actual, expected)| erases_type_arguments(*actual, *expected, top))
}

/// A value typed `actual` is one of `expected` without a conversion: the same type, or the null
/// literal where a nullable type is expected, which checked FIR lowering converts nothing for.
fn is_value_of(actual: Ty, expected: Ty) -> bool {
    actual == expected || (actual == Ty::Null && expected.is_nullable())
}

/// The callee declaration a call argument is passed to, as the callee declares it before the
/// call binds its type parameters.
#[derive(Clone, Copy)]
struct CaptureSite<'a> {
    /// The declared type of the parameter the argument is passed to.
    declared: Ty,
    /// Every declared parameter of the callee.
    parameters: &'a [Ty],
    /// The type parameters of the callee itself.
    formals: &'a [crate::types::TyParamName],
}

/// A value typed `actual` is one of `expected` through the capture of a star or `in` projection: the
/// call binds a type parameter of its callee to the star, which the serialized call states as
/// the type parameter's bound (`Key<*>` passed to `get<E : Element>(key: Key<E>)` is read at
/// `Key<Element>`).
///
/// Every slot where the types differ must be a star projection of `actual` against a type
/// parameter of the callee that the declaration applies in that slot alone, and `expected` must
/// state that parameter's bound there. A parameter the declaration fixes (`Key<Element>`) or a
/// type parameter the call does not bind is no capture and is read as written.
fn captures_star_projection(actual: Ty, expected: Ty, site: CaptureSite<'_>) -> bool {
    let (
        Some((class, actual_args)),
        Some((expected_class, expected_args)),
        Some((owner, declared_args)),
    ) = (
        actual.obj_parts(),
        expected.obj_parts(),
        site.declared.obj_parts(),
    )
    else {
        return false;
    };
    if class != expected_class
        || class != owner
        || actual_args.len() != expected_args.len()
        || actual_args.len() != declared_args.len()
    {
        return false;
    }
    let mut captured = false;
    for (slot, ((have, want), declared)) in actual_args
        .iter()
        .zip(expected_args)
        .zip(declared_args)
        .enumerate()
    {
        if have == want {
            continue;
        }
        let crate::types::TyKind::TyParam(name, bound) = declared.kind() else {
            return false;
        };
        let alone_in_declaration = !declared_args
            .iter()
            .enumerate()
            .any(|(other, argument)| other != slot && calls::names(*argument, name));
        // A star captures apart from every other use of the parameter, so it must be the call's
        // only one. An `in` projection is approximated by the bound alone, and the parameter's
        // other uses are each checked against that bound on their own.
        let capturable = if have.is_star_projection() {
            alone_in_declaration
                && site
                    .parameters
                    .iter()
                    .filter(|parameter| calls::names(**parameter, name))
                    .count()
                    == 1
        } else {
            have.is_in_projection() && alone_in_declaration
        };
        // A construction typed `Holder<out Any>` reads the class parameter through that
        // projection, which places the capture at its bound all the same.
        let placed = match want.kind() {
            crate::types::TyKind::OutProjection(inner) => inner,
            _ => *want,
        };
        if !capturable || !site.formals.contains(&name) || placed != bound {
            return false;
        }
        captured = true;
    }
    captured
}

/// The target-neutral zero a deferred local of type `ty` holds before its first assignment, as the
/// source parser supplies it: the primitive's zero, and `null` for every other type (a backend
/// reads the deferred type to choose the physical zero it stores).
fn deferred_zero(ty: Ty) -> IrConst {
    match ty {
        Ty::Boolean => IrConst::Boolean(false),
        Ty::Byte => IrConst::Byte(0),
        Ty::Short => IrConst::Short(0),
        Ty::Int => IrConst::Int(0),
        Ty::Long => IrConst::Long(0),
        Ty::Float => IrConst::Float(0.0),
        Ty::Double => IrConst::Double(0.0),
        Ty::Char => IrConst::Char(0),
        _ => IrConst::Null,
    }
}

#[cfg(test)]
mod capture_conversion_tests {
    use super::{captures_star_projection, CaptureSite};
    use crate::types::{Ty, TyParamName};

    fn key(argument: Ty) -> Ty {
        Ty::obj_args("demo/Key", &[argument])
    }

    fn star() -> Ty {
        Ty::star_projection(Ty::nullable(Ty::obj("kotlin/Any")))
    }

    fn formal() -> (TyParamName, Ty) {
        let name = TyParamName::from("E");
        (name, Ty::ty_param("E", Ty::obj("demo/Element")))
    }

    #[test]
    fn a_star_is_captured_by_a_type_parameter_of_the_callee_at_its_bound() {
        let (name, e) = formal();
        let declared = key(e);
        let site = CaptureSite {
            declared,
            parameters: &[declared],
            formals: &[name],
        };
        assert!(captures_star_projection(
            key(star()),
            key(Ty::obj("demo/Element")),
            site
        ));
    }

    #[test]
    fn an_in_projection_is_captured_by_a_type_parameter_of_the_callee_at_its_bound() {
        let (name, e) = formal();
        let declared = key(e);
        let site = CaptureSite {
            declared,
            parameters: &[declared],
            formals: &[name],
        };
        let contravariant = Ty::in_projection(Ty::obj("demo/Element"));
        assert!(captures_star_projection(
            key(contravariant),
            key(Ty::obj("demo/Element")),
            site
        ));
    }

    /// kotlinc-native binds `sortArrayWith<T>(array: Array<out T>, comparator: Comparator<T>)`,
    /// called with an `Array<out T>` and a `Comparator<in T>`, at `T := Any?`, the bound the
    /// capture of `in T` approximates to, although the array parameter applies `T` too.
    #[test]
    fn an_in_projection_is_captured_at_the_bound_beside_another_parameter_of_the_same_formal() {
        let name = TyParamName::from("T");
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let t = Ty::ty_param("T", any);
        let comparator = |argument| Ty::obj_args("kotlin/Comparator", &[argument]);
        let array = Ty::obj_args("kotlin/Array", &[Ty::out_projection(t)]);
        let site = CaptureSite {
            declared: comparator(t),
            parameters: &[array, comparator(t)],
            formals: &[name],
        };
        let caller = Ty::ty_param("S", any);
        assert!(captures_star_projection(
            comparator(Ty::in_projection(caller)),
            comparator(any),
            site
        ));
        // An `out` projection's capture approximates to its own argument, not to the bound.
        assert!(!captures_star_projection(
            comparator(Ty::out_projection(caller)),
            comparator(any),
            site
        ));
    }

    #[test]
    fn a_star_is_not_captured_where_the_declaration_fixes_or_does_not_bind_the_slot() {
        let (name, e) = formal();
        let element = Ty::obj("demo/Element");
        // The declared parameter is fixed to `Key<Element>`.
        let fixed = key(element);
        assert!(!captures_star_projection(
            key(star()),
            key(element),
            CaptureSite {
                declared: fixed,
                parameters: &[fixed],
                formals: &[name]
            }
        ));
        // The parameter applies a type parameter the callee does not declare.
        let rigid = key(e);
        assert!(!captures_star_projection(
            key(star()),
            key(element),
            CaptureSite {
                declared: rigid,
                parameters: &[rigid],
                formals: &[]
            }
        ));
        // Another parameter constrains the same type parameter too.
        let declared = key(e);
        assert!(!captures_star_projection(
            key(star()),
            key(element),
            CaptureSite {
                declared,
                parameters: &[declared, e],
                formals: &[name]
            }
        ));
    }

    #[test]
    fn a_capture_states_the_bound_and_only_a_star_is_captured() {
        let (name, e) = formal();
        let declared = key(e);
        let site = CaptureSite {
            declared,
            parameters: &[declared],
            formals: &[name],
        };
        let element = Ty::obj("demo/Element");
        // Another type argument than the bound.
        assert!(!captures_star_projection(
            key(star()),
            key(Ty::obj("demo/Other")),
            site
        ));
        // A concrete argument is not a capture.
        assert!(!captures_star_projection(
            key(Ty::obj("demo/Other")),
            key(element),
            site
        ));
        // Another class or another nullability.
        assert!(!captures_star_projection(
            Ty::obj_args("demo/Lock", &[star()]),
            key(element),
            site
        ));
        assert!(!captures_star_projection(
            key(star()),
            Ty::nullable(key(element)),
            site
        ));
    }
}

#[cfg(test)]
mod function_class_tests {
    use super::erases_function_positions;
    use crate::types::Ty;

    fn function(params: &[Ty], suspend: bool) -> Ty {
        Ty::fun_with_shape(params.to_vec(), Ty::Unit, 0, false, suspend)
    }

    #[test]
    fn a_function_value_crosses_into_a_function_type_of_its_function_class() {
        let node = Ty::obj("demo/Node");
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        // A legacy atomicfu helper takes its action at `(Any?) -> Unit`; the caller's lambda
        // reads a node.
        assert!(erases_function_positions(
            function(&[node], false),
            function(&[any], false)
        ));
        assert!(!erases_function_positions(
            function(&[node], false),
            function(&[any, any], false)
        ));
        assert!(!erases_function_positions(
            function(&[node], false),
            function(&[any], true)
        ));
        assert!(!erases_function_positions(
            Ty::nullable(function(&[node], false)),
            function(&[any], false)
        ));
        // A position that is neither the same type nor the erased top type is no erasure.
        assert!(!erases_function_positions(
            function(&[node], false),
            function(&[Ty::obj("demo/Other")], false)
        ));
        assert!(!erases_function_positions(node, any));
    }

    #[test]
    fn a_function_result_with_erased_type_arguments_crosses_into_its_erasure() {
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let property = |argument: Ty| Ty::obj_args("kotlin/reflect/KMutableProperty0", &[argument]);
        let getter = |result: Ty| Ty::fun_with_shape(Vec::new(), result, 0, false, false);
        // A legacy atomicfu helper takes its property reference getter at
        // `() -> KMutableProperty0<Any?>`; the caller's lambda reads an `Int` property.
        assert!(erases_function_positions(
            getter(property(Ty::Int)),
            getter(property(any))
        ));
        // Another class, a type argument that is not erased to the top type, or another
        // nullability is no erasure.
        assert!(!erases_function_positions(
            getter(property(Ty::Int)),
            getter(Ty::obj_args("kotlin/reflect/KMutableProperty1", &[any]))
        ));
        assert!(!erases_function_positions(
            getter(property(Ty::Int)),
            getter(property(Ty::String))
        ));
        assert!(!erases_function_positions(
            getter(property(Ty::Int)),
            getter(Ty::nullable(property(any)))
        ));
    }
}
