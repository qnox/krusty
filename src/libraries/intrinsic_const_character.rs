//! Provider-boundary classification of the `kotlin.Char(Int)` factory and the `Char.code`
//! property kotlinc's constant evaluator knows by name.
//!
//! With `IntrinsicConstEvaluation`, kotlinc evaluates `Char(code)` once `code` is a constant, though
//! the stdlib declaration carries no marker, and it evaluates a read of `Char.code`. Each
//! recognizer matches the complete declaration of a selected library callable or property; a
//! same-shaped source declaration is never a library declaration.

use crate::libraries::builtin_declaration::{
    BuiltinFunctionDeclaration, BuiltinPropertyDeclaration,
};
use crate::libraries::FnKind;
use crate::libraries::PropKind;
use crate::types::Ty;

/// Whether `declaration` is the `kotlin.Char(code: Int): Char` factory.
pub(crate) fn is_character_factory(declaration: &BuiltinFunctionDeclaration<'_>) -> bool {
    declaration.package.matches("kotlin")
        && declaration.name == "Char"
        && declaration.kind == FnKind::TopLevel
        && declaration.receiver.is_none()
        && declaration.params == [Ty::Int]
        && declaration.ret == Ty::Char
        && declaration.context_count == 0
        && declaration.type_parameter_count == 0
        && declaration.vararg.is_none()
        && !declaration.is_suspend
        && !declaration.is_operator
        && !declaration.is_infix
}

/// Whether the selected library callable is the `kotlin.Char(code: Int): Char` factory.
pub(crate) fn is_selected_character_factory(callable: &crate::libraries::LibraryCallable) -> bool {
    let Some(crate::types::SemanticCallableOwner::Package(package)) = callable.declaration_owner
    else {
        return false;
    };
    is_character_factory(&BuiltinFunctionDeclaration {
        package,
        name: &callable.name,
        kind: FnKind::TopLevel,
        receiver: callable.source_receiver,
        params: &callable.params,
        ret: callable.ret,
        context_count: callable.context_count,
        type_parameter_count: callable
            .generic_sig
            .as_ref()
            .map_or(0, |signature| signature.formals.len()),
        vararg: callable.vararg_index,
        is_suspend: callable.suspend,
        is_operator: false,
        is_infix: false,
    })
}

/// Whether `declaration` is the `kotlin.Char.code: Int` extension property.
pub(crate) fn is_character_code(declaration: &BuiltinPropertyDeclaration<'_>) -> bool {
    declaration.package.matches("kotlin")
        && declaration.name == "code"
        && declaration.kind == PropKind::Extension
        && declaration.receiver == Some(Ty::Char)
        && declaration.ty == Ty::Int
        && declaration.context_count == 0
        && declaration.type_parameter_count == 0
        && !declaration.mutable
}

/// Whether the selected library property is the `kotlin.Char.code: Int` extension property.
pub(crate) fn is_selected_character_code(property: &crate::libraries::PropertyInfo) -> bool {
    let Some(crate::types::SemanticCallableOwner::Package(package)) =
        property.getter.declaration_owner
    else {
        return false;
    };
    property.stable_declaration.is_none()
        && is_character_code(&BuiltinPropertyDeclaration {
            package,
            name: &property.name,
            kind: property.kind,
            receiver: property.receiver,
            ty: property.ty,
            context_count: property.context_count,
            type_parameter_count: property.formals.len(),
            mutable: property.setter.is_some(),
        })
}
