use crate::fir::{
    CallableId, ControlTargetId, FirExprId, FirLocalCallableRef, FirStatementId, LocalValueId,
    OriginId, PropertyId,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FirLoweringFailure {
    MissingExpression(FirExprId),
    MissingStatement(FirStatementId),
    RecursiveExpression(FirExprId),
    RecursiveStatement(FirStatementId),
    MissingControlTarget {
        target: ControlTargetId,
        target_depth: u32,
    },
    MissingBodyLocalCallable(crate::fir::BodyOwnerId),
    MalformedDestructureLowering {
        origin: OriginId,
    },
    /// A `withIndex()` loop whose nested loop is not one a loop over the receiver is checked as,
    /// or whose consumed destructuring is not a destructuring.
    MalformedWithIndexLoop(FirStatementId),
    UnsupportedConversion {
        origin: OriginId,
    },
    InvalidIntegerConstant {
        origin: OriginId,
    },
    InvalidCatchType {
        origin: OriginId,
    },
    InvalidRangeCounter {
        origin: OriginId,
        ty: crate::types::Ty,
    },
    /// A member a counted or indexed loop reads that is not a dependency property; the checker
    /// only selects `kotlin.ranges` and `kotlin.CharSequence` members, which are.
    UnsupportedLoopMember,
    MissingCallable(CallableId),
    MissingDelegatedForwarder(crate::fir::ResolvedDelegatedMemberId),
    /// A same-module inline call whose checked template could not be expanded at this call site.
    /// kotlinc always inlines it, so there is no ordinary call to lower instead.
    InlineExpansionDeclined(CallableId),
    /// A directly invoked synchronous source lambda whose checked template cannot be expanded.
    ImmediateLambdaExpansionDeclined {
        origin: OriginId,
    },
    UnsupportedCallableReference(CallableId),
    UnsupportedExternalCallableReference(crate::fir::ExternalCallableId),
    UnsupportedClassifierCallableReference(crate::types::TypeName),
    UnsupportedExternalCall(crate::fir::ExternalCallableId),
    UnsupportedExternalProperty(crate::fir::ExternalPropertyId),
    UnsupportedExternalConstructor(crate::fir::ExternalCallableId),
    UnsupportedModuleConstructor(CallableId),
    UnsupportedIntrinsicCall,
    MissingProperty(PropertyId),
    MissingLocalClass(crate::fir::DeclarationId),
    /// A declaration with no source file or no place in its source's declaration order.
    MissingDeclarationSource(crate::fir::DeclarationId),
    InvalidConstructorCapture {
        owner: crate::fir::DeclarationId,
        field: u32,
    },
    InvalidConstructorCaptureArgument(FirExprId),
    /// A local class's capture order is not a permutation of its capture fields.
    InvalidCaptureOrder(crate::fir::DeclarationId),
    /// A read of the field of a capture that only constructor code reads, which has none.
    UnstoredCaptureRead {
        class: crate::ir::ClassId,
        field: u32,
    },
    MissingEnumClassifier(crate::types::TypeName),
    MissingEnumEntryClass(crate::fir::DeclarationId),
    UnsupportedPropertyReferenceTarget,
    MissingParameter {
        target: CallableId,
        parameter: u32,
    },
    MissingExternalParameter {
        parameter: u32,
    },
    MissingImplicitReceiver {
        origin: OriginId,
    },
    MissingWhenSubject {
        origin: OriginId,
    },
    /// Checked FIR attached a declared subject identity to a subjectless `when`.
    MalformedWhenSubjectVariable(LocalValueId),
    MissingLocalCallable(FirLocalCallableRef),
    /// A same-module call to a generic function must supply one type argument per own formal.
    MissingLocalTypeArguments {
        function: crate::ir::FunId,
        expected: usize,
        actual: usize,
    },
    /// Checked substitutions for a same-module call bound one declared formal more than once.
    DuplicateLocalTypeArgument {
        function: crate::ir::FunId,
        parameter: String,
    },
    /// Checked value parameters must match the declaration after removing captures and receiver.
    MalformedLocalCallParameters {
        target: FirLocalCallableRef,
        checked: usize,
        declared: usize,
    },
    UnsupportedLocalCallableReference(FirLocalCallableRef),
    MissingLocalDefault {
        function: crate::ir::FunId,
        parameter: u32,
    },
    MissingCapture {
        enclosing_depth: u32,
        source: crate::fir::FirCaptureSource,
    },
    UnsharedCaptureWrite {
        origin: OriginId,
        enclosing_depth: u32,
        source: LocalValueId,
    },
    MissingBodyResult {
        origin: OriginId,
    },
    /// A lifted local function whose physical parameter list is SHORTER than its leading own
    /// receivers and captures. That is an invalid checked shape, not a function with no value
    /// parameters, so the tail-call frame refuses rather than counting zero of them.
    MalformedLocalFrame {
        function: crate::ir::FunId,
        parameters: usize,
        captures_end: usize,
    },
    ValueIdentityOverflow,
    InvalidLocalDelegatePlan(crate::fir::BodyOwnerId),
    /// An anonymous object inside an inline function uses a reified parameter, but the call-site
    /// copy could not keep that object's accessors. Leaving the construction on the declaration
    /// class would erase the parameter.
    MalformedReifiedAnonymousObject {
        class: crate::types::TypeName,
        /// Source line of the failed invariant in `escaping_anonymous`; internal failures must
        /// identify the broken ownership check instead of collapsing every copy error together.
        invariant_line: u32,
    },
}
