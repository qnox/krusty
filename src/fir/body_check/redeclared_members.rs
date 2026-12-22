//! Exact relinking of common-fragment external member selections to module redeclarations.
//!
//! When a multiplatform module redeclares a class that a common fragment also saw on its
//! dependency classpath, the common fragment's references bound in Pass 2 to the library's
//! declarations because the refining platform fragment was hidden from it. At FIR construction,
//! whole-module facts resolve those constructors, member callables, and member properties directly
//! to the platform fragment's matching module declarations so emitted code and KLIB support link
//! to the single program class.

use crate::fir::{
    CallableId, DeclarationFlags, DeclarationId, DeclarationKind, ResolvedModuleIndex,
};
use crate::types::{SemanticCallableOwner, Ty, TypeName};

/// The non-`expect` module classifier declaration for `owner` when it was declared in a refining
/// fragment hidden from `source_file` during Pass 2.
fn redeclaring_classifier(
    index: &ResolvedModuleIndex,
    source_file: u32,
    owner: TypeName,
) -> Option<DeclarationId> {
    let declaration = index.classifier_declaration(owner)?;
    if index
        .declaration_header(declaration)?
        .flags
        .has(DeclarationFlags::EXPECT)
    {
        return None;
    }
    let declared_in = index.declaration_anchor(declaration)?.source.raw();
    (!index.source_sees(Some(source_file), Some(declared_in), Some(declaration)))
        .then_some(declaration)
}

/// The module constructor declaration of `owner` with `declared_parameters` replacing a common
/// fragment's external selection of a library constructor.
pub(super) fn redeclared_constructor_declaration(
    index: &ResolvedModuleIndex,
    source_file: u32,
    owner: TypeName,
    declared_parameters: &[Ty],
) -> Option<DeclarationId> {
    redeclaring_classifier(index, source_file, owner)?;
    index.unique_constructor_declaration(owner, declared_parameters)
}

/// The module constructor callable of `owner` with `declared_parameters` replacing a common
/// fragment's external selection of a library constructor.
pub(super) fn redeclared_constructor(
    index: &ResolvedModuleIndex,
    source_file: u32,
    owner: TypeName,
    declared_parameters: &[Ty],
) -> Option<CallableId> {
    let declaration =
        redeclared_constructor_declaration(index, source_file, owner, declared_parameters)?;
    index
        .callable_for_declaration(declaration)
        .map(|callable| callable.id)
}

/// The unique module member function named `name` on `owner` whose signature matches
/// `(declared_parameters, context_count)` with no extension receiver or own type parameters.
pub(super) fn redeclared_member_callable(
    index: &ResolvedModuleIndex,
    source_file: u32,
    owner: TypeName,
    name: &str,
    declared_parameters: &[Ty],
    context_count: usize,
) -> Option<CallableId> {
    let classifier = redeclaring_classifier(index, source_file, owner)?;
    let mut matched = None;
    for &member in index.owned_declarations(classifier) {
        if index
            .declaration_header(member)
            .is_none_or(|header| header.kind != DeclarationKind::Function)
            || index.declaration_name(member) != Some(name)
            || index.type_parameter(member, 0).is_some()
        {
            continue;
        }
        let Some(callable) = index.callable_for_declaration(member) else {
            continue;
        };
        if callable.shape.extension_receiver.is_some()
            || callable.shape.context_parameter_count as usize != context_count
        {
            continue;
        }
        let Some(signature) = index.signature(member) else {
            continue;
        };
        if signature.parameters.len() != declared_parameters.len()
            || !signature
                .parameters
                .iter()
                .zip(declared_parameters)
                .all(|(param, expected)| param.get() == *expected)
        {
            continue;
        }
        if matched.is_some() {
            return None;
        }
        matched = Some(callable.id);
    }
    matched
}

/// The `(declaration, callable)` pair on the module's redeclaring class when `member` is a member
/// selected on a library class that a refining fragment redeclares.
pub(super) fn redeclared_library_member(
    index: &ResolvedModuleIndex,
    source_file: u32,
    member: &crate::libraries::LibraryMember,
    context_count: usize,
) -> Option<(DeclarationId, CallableId)> {
    if member.stable_declaration.is_some() {
        return None;
    }
    let Some(SemanticCallableOwner::Classifier(owner)) = member.declaration_owner else {
        return None;
    };
    let declared_parameters = member.declared_params.as_deref().unwrap_or(&member.params);
    let callable = redeclared_member_callable(
        index,
        source_file,
        owner,
        &member.name,
        declared_parameters,
        context_count,
    )?;
    let declaration = index.callable(callable)?.declaration;
    Some((declaration, callable))
}

/// The unique module member property named `name` on `owner` with `context_count` context
/// parameters and no extension receiver.
pub(super) fn redeclared_member_property(
    index: &ResolvedModuleIndex,
    source_file: u32,
    owner: TypeName,
    name: &str,
    context_count: usize,
) -> Option<DeclarationId> {
    let classifier = redeclaring_classifier(index, source_file, owner)?;
    let mut matched = None;
    for &member in index.owned_declarations(classifier) {
        if index
            .declaration_header(member)
            .is_none_or(|header| header.kind != DeclarationKind::Property)
            || index.declaration_name(member) != Some(name)
        {
            continue;
        }
        let Some(property_id) = index.property_for_declaration(member) else {
            continue;
        };
        let Some(property) = index.property(property_id) else {
            continue;
        };
        if property.extension_receiver.is_some()
            || property.context_parameter_count as usize != context_count
        {
            continue;
        }
        if matched.is_some() {
            return None;
        }
        matched = Some(member);
    }
    matched
}

#[cfg(test)]
mod tests {
    use super::super::test_support::root_expression;
    use crate::features::LangFeatures;
    use crate::fir::{
        BodyOwnerId, CheckedBodySink, ExternalCallableId, ExternalPropertyId, FirBody,
        FirCallTarget, FirConstructorTarget, FirExprKind, FirPropertyTarget,
    };
    use crate::libraries::{
        Callables, ClassifierDeclaration, FnKind, FunctionInfo, FunctionSet, LibraryCallable,
        LibraryMember, LibraryType, PropKind, PropertyInfo, PropertyProducer,
        PropertyReadStability, PropertySet, ResolvedSymbols, SemanticPlatform, TypeKind,
    };
    use crate::source::{SourceFragment, SourceInput};
    use crate::symbol_source::{SymbolNamespace, SymbolSource};
    use crate::types::{type_name, SemanticCallableOwner, Ty, TypeName, Visibility};
    use std::collections::HashMap;
    use std::sync::Arc;

    struct LibraryClassSource {
        boxed: Arc<LibraryType>,
        companion: Arc<LibraryType>,
    }

    impl LibraryClassSource {
        fn new() -> Self {
            let owner = type_name("Boxed");
            let companion_owner = type_name("Boxed$Companion");
            let mut ctor = LibraryMember::new(
                "<init>".to_owned(),
                Vec::new(),
                Ty::obj_name(owner),
                "()V".to_owned(),
            );
            ctor.owner = Some(owner);
            ctor.external_identity = Some(ExternalCallableId::from_raw(9001));
            ctor.declaration_owner = Some(SemanticCallableOwner::Classifier(owner));

            let mut ctor_int = LibraryMember::new(
                "<init>".to_owned(),
                vec![Ty::Int],
                Ty::obj_name(owner),
                "(I)V".to_owned(),
            );
            ctor_int.owner = Some(owner);
            ctor_int.external_identity = Some(ExternalCallableId::from_raw(9005));
            ctor_int.declaration_owner = Some(SemanticCallableOwner::Classifier(owner));

            let mut origin = LibraryCallable::library(
                "Boxed",
                "origin",
                Vec::new(),
                Ty::String,
                Ty::String,
                "()Ljava/lang/String;",
            );
            origin.external_identity = Some(ExternalCallableId::from_raw(9002));
            origin.declaration_owner = Some(SemanticCallableOwner::Classifier(owner));

            let mut to_string = LibraryCallable::library(
                "kotlin/Any",
                "toString",
                Vec::new(),
                Ty::String,
                Ty::String,
                "()Ljava/lang/String;",
            );
            to_string.external_identity = Some(ExternalCallableId::from_raw(9003));
            to_string.declaration_owner =
                Some(SemanticCallableOwner::Classifier(type_name("kotlin/Any")));

            let mut getter = LibraryCallable::library(
                "Boxed",
                "<get-tag>",
                Vec::new(),
                Ty::String,
                Ty::String,
                "()Ljava/lang/String;",
            );
            getter.external_property_identity = Some(ExternalPropertyId::from_raw(9004));
            getter.declaration_owner = Some(SemanticCallableOwner::Classifier(owner));
            let mut setter = LibraryCallable::library(
                "Boxed",
                "<set-tag>",
                vec![Ty::String],
                Ty::Unit,
                Ty::Unit,
                "(Ljava/lang/String;)V",
            );
            setter.external_property_identity = Some(ExternalPropertyId::from_raw(9004));
            setter.declaration_owner = Some(SemanticCallableOwner::Classifier(owner));
            let tag = PropertyInfo {
                name: "tag".to_owned(),
                kind: PropKind::Member,
                receiver: Some(Ty::obj_name(owner)),
                associated_classifier: None,
                associated_access_owner: None,
                companion_associated: false,
                formals: Vec::new(),
                formal_bounds: Vec::new(),
                ty: Ty::String,
                context_count: 0,
                context_param_names: Vec::new(),
                context_parameter_identities: Vec::new(),
                getter,
                setter: Some(Box::new(setter)),
                setter_visibility: Visibility::Public,
                setter_parameter_name: Some("value".to_owned()),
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
                stable_declaration: None,
                source_visible: true,
                getter_declaration: None,
                setter_declaration: None,
                source_member: None,
                producer: PropertyProducer::KotlinAccessor,
                read_stability: PropertyReadStability::Unstable,
                stores_backing_field: false,
                return_value_status: None,
            };

            let mut class = LibraryType::declaration_header();
            class.is_kotlin = true;
            class.kind = TypeKind::Class;
            class.methods_as_declarations = true;
            class.constructors = vec![ctor, ctor_int];
            class.companion_object = Some(("Companion".to_owned(), companion_owner));
            let receiver = Some(Ty::obj_name(owner));
            class.insert_declared_callables(
                "origin".to_owned(),
                Callables::Functions(FunctionSet {
                    overloads: vec![FunctionInfo::plain(FnKind::Member, receiver, origin)],
                }),
            );
            class.insert_declared_callables(
                "toString".to_owned(),
                Callables::Functions(FunctionSet {
                    overloads: vec![FunctionInfo::plain(FnKind::Member, receiver, to_string)],
                }),
            );
            class.insert_declared_callables(
                "tag".to_owned(),
                Callables::Properties(PropertySet {
                    overloads: vec![tag],
                }),
            );

            let mut create = LibraryCallable::library(
                companion_owner,
                "create",
                Vec::new(),
                Ty::String,
                Ty::String,
                "()Ljava/lang/String;",
            );
            create.external_identity = Some(ExternalCallableId::from_raw(9006));
            create.declaration_owner = Some(SemanticCallableOwner::Classifier(companion_owner));
            let mut companion = LibraryType::declaration_header();
            companion.is_kotlin = true;
            companion.kind = TypeKind::Object;
            companion.methods_as_declarations = true;
            companion.insert_declared_callables(
                "create".to_owned(),
                Callables::Functions(FunctionSet {
                    overloads: vec![FunctionInfo::plain(
                        FnKind::Member,
                        Some(Ty::obj_name(companion_owner)),
                        create,
                    )],
                }),
            );

            Self {
                boxed: Arc::new(class),
                companion: Arc::new(companion),
            }
        }
    }

    impl SymbolSource for LibraryClassSource {
        fn declared_classifier(
            &self,
            internal: crate::types::TypeName,
        ) -> Option<Arc<LibraryType>> {
            if internal == type_name("Boxed") {
                Some(Arc::clone(&self.boxed))
            } else if internal == type_name("Boxed$Companion") {
                Some(Arc::clone(&self.companion))
            } else {
                None
            }
        }

        fn symbols(&self, namespace: SymbolNamespace, name: &str) -> Arc<ResolvedSymbols> {
            let mut symbols = ResolvedSymbols::default();
            if namespace == SymbolNamespace::Package(TypeName::ROOT) && name == "Boxed" {
                let boxed = type_name("Boxed");
                symbols.classifier_name = Some(boxed);
                symbols.classifier_declaration = Some(ClassifierDeclaration::Ordinary(boxed));
                symbols.classifier = Some(Arc::clone(&self.boxed));
            } else if namespace == SymbolNamespace::Classifier(type_name("Boxed"))
                && name == "Companion"
            {
                let companion = type_name("Boxed$Companion");
                symbols.classifier_name = Some(companion);
                symbols.classifier_declaration = Some(ClassifierDeclaration::Ordinary(companion));
                symbols.classifier = Some(Arc::clone(&self.companion));
            }
            Arc::new(symbols)
        }
    }

    impl SemanticPlatform for LibraryClassSource {}

    #[test]
    fn common_fragment_relinks_library_members_of_platform_redeclared_class_to_module() {
        let common = SourceFragment::new(0, []).with_name("common");
        let platform = SourceFragment::new(1, [0]).with_name("platform");
        let inputs = [
            SourceInput::kotlin(
                "fun make(): Boxed = Boxed()\n\
                 fun makeSecondary(): Boxed = Boxed(1)\n\
                 fun callMember(b: Boxed): String = b.origin()\n\
                 fun readProp(b: Boxed): String = b.tag\n\
                 fun writeProp(b: Boxed) { b.tag = \"updated\" }\n\
                 fun callCompanion(): String = Boxed.create()\n\
                 fun inheritedAny(b: Boxed): String = b.toString()\n",
            )
            .with_file_stem("Common")
            .common()
            .with_fragment(common),
            SourceInput::kotlin(
                "class Boxed() {\n\
                     constructor(x: Int) : this()\n\
                     var tag: String = \"platform\"\n\
                     fun origin(): String = \"platform\"\n\
                     companion object {\n\
                         fun create(): String = \"platform\"\n\
                     }\n\
                 }\n",
            )
            .with_file_stem("Platform")
            .with_fragment(platform),
        ];

        #[derive(Default)]
        struct Collect(HashMap<BodyOwnerId, FirBody>);
        impl CheckedBodySink for Collect {
            fn accept_finalized(&mut self, owner: BodyOwnerId, body: FirBody) {
                self.0.insert(owner, body);
            }
        }

        let mut prepared = super::super::test_support::prepare_fir_source(
            &inputs,
            0,
            Box::new(LibraryClassSource::new()),
            &LangFeatures::default(),
        );
        let mut sink = Collect::default();
        prepared
            .check_all_bodies(&mut sink)
            .expect("common fragment bodies must become checked FIR");

        let mut bodies = HashMap::new();
        for work in &prepared.ordinary {
            let name = prepared
                .index
                .declaration_name(crate::fir::DeclarationId::from_raw(work.owner.raw()))
                .unwrap_or_default()
                .to_owned();
            if let Some(body) = sink.0.remove(&work.owner) {
                bodies.insert(name, body);
            }
        }

        let make = &bodies["make"];
        let root = root_expression(make);
        let FirExprKind::ConstructorCall(ref primary_call) = make.expr(root).expect("expr").kind
        else {
            panic!("make must lower as a constructor call");
        };
        let FirConstructorTarget::Module {
            declaration: primary_decl,
            ..
        } = primary_call.target
        else {
            panic!("make must target the platform primary constructor");
        };

        let make_secondary = &bodies["makeSecondary"];
        let root = root_expression(make_secondary);
        let FirExprKind::ConstructorCall(ref secondary_call) =
            make_secondary.expr(root).expect("expr").kind
        else {
            panic!("makeSecondary must lower as a constructor call");
        };
        let FirConstructorTarget::Module {
            declaration: secondary_decl,
            ..
        } = secondary_call.target
        else {
            panic!("makeSecondary must target the platform secondary constructor");
        };
        assert_ne!(secondary_decl, primary_decl);

        let call_member = &bodies["callMember"];
        let root = root_expression(call_member);
        assert!(matches!(
            call_member.expr(root).expect("expr").kind,
            FirExprKind::Call(ref call) if matches!(call.target, FirCallTarget::Module(_))
        ));

        let read_prop = &bodies["readProp"];
        let root = root_expression(read_prop);
        assert!(matches!(
            read_prop.expr(root).expect("expr").kind,
            FirExprKind::PropertyRead {
                target: FirPropertyTarget::Module { .. },
                ..
            }
        ));

        let write_prop = &bodies["writeProp"];
        let FirExprKind::Block { statements, .. } = &write_prop
            .expr(root_expression(write_prop))
            .expect("block")
            .kind
        else {
            panic!("writeProp body must be a FIR block");
        };
        let crate::fir::FirStatementKind::Expression(write_expr) = write_prop
            .statement(statements[0])
            .expect("assignment")
            .kind
        else {
            panic!("assignment must be an expression statement");
        };
        assert!(matches!(
            write_prop.expr(write_expr).expect("expr").kind,
            FirExprKind::PropertyWrite {
                target: FirPropertyTarget::Module { .. },
                ..
            }
        ));

        let call_companion = &bodies["callCompanion"];
        let root = root_expression(call_companion);
        assert!(matches!(
            call_companion.expr(root).expect("expr").kind,
            FirExprKind::Call(ref call) if matches!(call.target, FirCallTarget::Module(_))
        ));

        let inherited = &bodies["inheritedAny"];
        let root = root_expression(inherited);
        assert!(matches!(
            inherited.expr(root).expect("expr").kind,
            FirExprKind::Call(ref call) if matches!(call.target, FirCallTarget::External { .. })
        ));
    }
}
