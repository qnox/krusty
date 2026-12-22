//! Provider-boundary classification of the `kotlin.Char(Int)` factory and the `kotlin.Char.code`
//! property kotlinc's constant evaluator knows by name.
//!
//! With `IntrinsicConstEvaluation`, kotlinc evaluates `kotlin.Char(code)` once `code` is a
//! constant, and it evaluates a read of `kotlin.Char.code`. Each recognizer matches the complete
//! declaration package (FQN) and signature.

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

/// Whether the selected callable matches `kotlin.Char(code: Int): Char`.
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

/// Whether the selected property matches `kotlin.Char.code: Int`.
pub(crate) fn is_selected_character_code(property: &crate::libraries::PropertyInfo) -> bool {
    let Some(crate::types::SemanticCallableOwner::Package(package)) =
        property.getter.declaration_owner
    else {
        return false;
    };
    is_character_code(&BuiltinPropertyDeclaration {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fir::DeclarationId;
    use crate::libraries::{
        LibraryCallable, PropertyInfo, PropertyProducer, PropertyReadStability,
    };
    use crate::types::{type_name, SemanticCallableOwner, Visibility};

    fn sample_property(package: &str, stable_declaration: Option<DeclarationId>) -> PropertyInfo {
        let owner = type_name(&format!("{package}/CharKt"));
        let mut getter =
            LibraryCallable::library(owner, "getCode", vec![Ty::Char], Ty::Int, Ty::Int, "");
        getter.declaration_owner = Some(SemanticCallableOwner::Package(type_name(package)));
        PropertyInfo {
            stores_backing_field: false,
            return_value_status: None,
            name: "code".to_owned(),
            kind: PropKind::Extension,
            receiver: Some(Ty::Char),
            associated_classifier: None,
            associated_access_owner: None,
            companion_associated: false,
            formals: Vec::new(),
            formal_bounds: Vec::new(),
            ty: Ty::Int,
            context_count: 0,
            context_param_names: Vec::new(),
            context_parameter_identities: Vec::new(),
            getter,
            setter: None,
            setter_visibility: Visibility::Private,
            setter_parameter_name: None,
            is_const: false,
            implicit_integer_coercion: false,
            compile_time_constant: None,
            metadata_constant_read: false,
            deprecated_hidden: false,
            accessor_availability: Default::default(),
            is_final: true,
            visibility: Visibility::Public,
            owner,
            receiver_rank: 0,
            source_key: None,
            stable_declaration,
            source_visible: true,
            getter_declaration: None,
            setter_declaration: None,
            source_member: None,
            producer: PropertyProducer::KotlinAccessor,
            read_stability: PropertyReadStability::Unstable,
        }
    }

    #[test]
    fn matches_kotlin_character_code_regardless_of_declaration_origin() {
        let library_prop = sample_property("kotlin", None);
        let source_prop = sample_property("kotlin", Some(DeclarationId::from_raw(1)));
        let custom_prop = sample_property("custom", Some(DeclarationId::from_raw(2)));

        assert!(is_selected_character_code(&library_prop));
        assert!(is_selected_character_code(&source_prop));
        assert!(!is_selected_character_code(&custom_prop));
    }

    #[test]
    fn matches_kotlin_character_factory_by_package_and_signature() {
        let owner = type_name("kotlin/CharsKt");
        let mut kotlin_factory =
            LibraryCallable::library(owner, "Char", vec![Ty::Int], Ty::Char, Ty::Char, "");
        kotlin_factory.declaration_owner =
            Some(SemanticCallableOwner::Package(type_name("kotlin")));

        let mut custom_factory = kotlin_factory.clone();
        custom_factory.declaration_owner =
            Some(SemanticCallableOwner::Package(type_name("custom")));

        assert!(is_selected_character_factory(&kotlin_factory));
        assert!(!is_selected_character_factory(&custom_factory));
    }
}
