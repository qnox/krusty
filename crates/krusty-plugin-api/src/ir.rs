//! A module's own declarations in kotlinc's IR shape ([`ModuleIr`]) and the identities of the
//! dependency declarations they use ([`CallableIdentity`]), as plain data. krusty builds it from
//! checked code for a plugin that transforms IR, and reads back the module the plugin leaves.

mod identity;
mod module;

pub use identity::{
    CallableIdentity, CallableKind, ClassName, Classifier, TypeArgument, TypeIdentity,
    TypeParameterOwner,
};
pub use module::{
    AnnotationArgumentIr, AnnotationIr, AnnotationValueIr, AnnotationValueKind, BlockIr,
    BlockOrigin, BodyIr, BranchIr, CallIr, CallOrigin, Callee, CatchIr, ClassIr, ClassKind,
    Constant, ConstructorIr, ExpressionIr, ExpressionKind, FieldWriteIr, FileIr,
    FunctionExpressionIr, FunctionIr, InitializerIr, LoopBodyIr, LoopIr, Modality, ModuleIr,
    ParameterIr, PropertyIr, SecondaryConstructorIr, Span, StatementIr, TryIr, TypeOperator,
    TypeOperatorIr, UpdateOrigin, ValueId, VariableIr, Visibility, WhenIr, WhenOrigin,
};
