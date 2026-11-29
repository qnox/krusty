//! The kotlinc-native platform behaviors a body reproduces, decided from its file's quirk profile.

use super::BodyLowering;
use krusty::kotlin_version::Quirk;

impl BodyLowering<'_, '_, '_> {
    /// Whether an array literal reads its spread arrays when the result is filled, after its last
    /// element, as kotlinc-native builds it ([`Quirk::ArrayLiteralReadsSpreadsWhenFilled`]).
    pub(super) fn array_literal_reads_spreads_when_filled(&self) -> bool {
        self.file
            .ir
            .reference
            .has(Quirk::ArrayLiteralReadsSpreadsWhenFilled)
    }
}

/// The suspend arity kotlinc-native also gives a value of an ordinary function type whose last
/// parameter is a `Continuation`: such a function is a `SuspendFunction` of one parameter fewer,
/// so an `as` to that suspend function type
/// ([`Quirk::SuspendFunctionCastChecksSuspendInterface`]) accepts it. Without the quirk an `as`
/// to a suspend function type checks the physical `FunctionN` only, and no marker is needed.
pub(super) fn continuation_function_suspend_arity(
    ir: &krusty::ir::IrFile,
    parameters: &[krusty::types::Ty],
) -> Option<u8> {
    if !ir
        .reference
        .has(Quirk::SuspendFunctionCastChecksSuspendInterface)
    {
        return None;
    }
    let last = parameters.last()?.non_null();
    if last.obj_internal() != Some(krusty::types::wk::continuation()) {
        return None;
    }
    u8::try_from(parameters.len() - 1).ok()
}

/// [`continuation_function_suspend_arity`] for a class's function supertype `ty`, written as an
/// arrow type or as a `FunctionN` classifier.
pub(super) fn continuation_supertype_suspend_arity(
    ir: &krusty::ir::IrFile,
    ty: krusty::types::Ty,
) -> Option<u8> {
    use krusty::ir::TypeCheckRole;
    use krusty::types::TyKind;
    let ty = ty.non_null();
    match ty.kind() {
        TyKind::Fun(signature) if !signature.suspend => {
            continuation_function_suspend_arity(ir, &signature.params)
        }
        TyKind::Obj(..) => match ir.type_check_role(ty)? {
            TypeCheckRole::FunctionOfArity(arity) => {
                continuation_function_suspend_arity(ir, ty.type_args().get(..usize::from(arity))?)
            }
            _ => None,
        },
        _ => None,
    }
}
