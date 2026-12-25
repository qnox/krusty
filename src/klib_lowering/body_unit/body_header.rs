//! The statements and header of a serialized body this unit emits.

use super::*;

/// The statements of the body `function` serializes.
pub(super) fn block_statements(
    function: &KlibIrFunction,
) -> Result<&[KlibIrStatement], KlibBodyDeclineReason> {
    match &function.body {
        None => Err(KlibBodyDeclineReason::NoBody),
        Some(KlibIrBody::Synthetic(_)) => Err(KlibBodyDeclineReason::SyntheticBody),
        Some(KlibIrBody::Block(statements)) => Ok(statements),
    }
}

/// The header of a body this unit emits. A member of a generic class names its class's type
/// parameters, bound from the class's own header.
pub(super) fn body_header(
    selected: Option<KlibBodyCallable<'_>>,
    arena: &KlibIrArena,
    function: &KlibIrFunction,
    bodies: &KlibDeclarationBodies,
) -> Result<super::super::function_lowering::FunctionHeader, KlibBodyDeclineReason> {
    match selected.filter(|selected| {
        selected
            .class_contract()
            .is_some_and(|class| !class.parameters.formals.is_empty())
    }) {
        Some(member) => {
            let class = super::super::class_headers::authenticate(member, bodies)?;
            super::super::function_lowering::raw_function_header_with_class(
                Some(member),
                HeaderPurpose::Body(None),
                arena,
                function,
                class.types,
            )
        }
        None => function_header(selected, arena, function),
    }
}
