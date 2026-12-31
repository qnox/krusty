//! The `toString`, `hashCode` and `equals` a data class or a final value class generates.
//!
//! Kotlin's generated object overrides are ordinary final declarations with a written member's
//! stable identity and callable shape; common IR owns their bodies. A member the class writes
//! itself is not generated. Under `StrictEquals`, from the release with strict equality for
//! structural classes, kotlinc binds the generated `equals` to its own class and records that
//! bound in the class metadata.
//!
//! The header records a stub for each from syntax; the collected signatures decide which of those
//! stubs a class does not get.

use crate::fx_hash::{HashMap, HashSet};
use crate::resolve::streaming_signature_bridge::stable_function_signature;

use super::*;

/// The class whose `Any` overrides are generated.
pub(super) struct GeneratedAnyOverrides<'a> {
    pub(super) owner: TypeName,
    /// Whether the generated `equals` is bound to [`Self::owner`].
    pub(super) equality_bound: bool,
    pub(super) compact_headers: Option<&'a crate::fir::StreamedHeaderModule>,
    pub(super) compact_owner: Option<crate::fir::DeclarationId>,
}

/// Add each generated override the class does not declare to its methods, in declaration order.
pub(super) fn publish_generated_any_overrides(
    methods: &mut MethodMap,
    declared_callable_order: &mut Vec<String>,
    class: &GeneratedAnyOverrides<'_>,
) {
    for (name, params, ret) in [
        ("toString", Vec::new(), Ty::String),
        ("hashCode", Vec::new(), Ty::Int),
        (
            "equals",
            vec![Ty::nullable(Ty::obj("kotlin/Any"))],
            Ty::Boolean,
        ),
    ] {
        // Only the signature `Any` declares replaces the generated member: an `equals` taking
        // another type is an overload beside it, even when written `override`.
        let already_declared = methods.get(name).is_some_and(|overloads| {
            overloads
                .iter()
                .any(|signature| signature.is_override() && signature.params == params)
        });
        if already_declared {
            continue;
        }
        if !declared_callable_order
            .iter()
            .any(|declared| declared == name)
        {
            declared_callable_order.push(name.to_string());
        }
        let parameter_count = params.len();
        methods.entry(name.into()).or_default().push(Signature {
            params,
            ret,
            generic_sig: None,
            projected_return_hazard: false,
            flags: SigFlags::default()
                .with_is_operator(name == "equals")
                .with_is_override(true)
                .with_is_final(true),
            annotations: Vec::new(),
            equality_bound: (name == "equals" && class.equality_bound)
                .then(|| Ty::obj_name(class.owner)),
            vararg_index: None,
            required: parameter_count,
            param_defaults: vec![false; parameter_count].into(),
            exact_params: vec![false; parameter_count].into(),
            no_infer_params: vec![false; parameter_count].into(),
            implicit_integer_coercion: vec![false; parameter_count].into(),
            param_default_values: vec![None; parameter_count],
            param_names: if name == "equals" {
                vec!["other".into()]
            } else {
                Vec::new()
            },
            parameter_identities: Vec::new(),
            lambda_param_types: vec![Vec::new(); parameter_count],
            lambda_recv: vec![false; parameter_count].into(),
            inline_modifiers: Vec::new(),
            visibility: Visibility::Public,
            context_count: 0,
            source_decl: None,
            stable_declaration: compact_generated_member_declaration(
                class.compact_headers,
                class.compact_owner,
                name,
            ),
            source_file: None,
            source_member: None,
            source_receiver: None,
            package: TypeName::ROOT,
            contract: None,
            plugin_expression: None,
        });
    }
}

/// The generated member stubs that are not part of their class.
pub(in crate::resolve) fn suppressed_generated_callables(
    headers: &crate::fir::StreamedHeaderModule,
    table: &SymbolTable,
    classifier_types: &HashMap<crate::fir::DeclarationId, TypeName>,
) -> HashSet<crate::fir::DeclarationId> {
    headers
        .stubs
        .iter()
        .filter(|stub| {
            generated_method_is_written(headers, table, classifier_types, stub)
                || generated_data_object_method_is_suppressed(
                    headers,
                    table,
                    classifier_types,
                    stub,
                )
                || generated_value_keyword_method_is_suppressed(
                    headers,
                    table,
                    classifier_types,
                    stub,
                )
        })
        .map(|stub| stub.id)
        .collect()
}

fn generated_data_object_method_is_suppressed(
    headers: &crate::fir::StreamedHeaderModule,
    table: &SymbolTable,
    classifier_types: &HashMap<crate::fir::DeclarationId, TypeName>,
    stub: &crate::fir::DeclarationStub,
) -> bool {
    if stub.kind != crate::fir::DeclarationKind::Function
        || !stub
            .flags
            .has(crate::fir::DeclarationFlags::GENERATED_STRUCTURAL_MEMBER)
    {
        return false;
    }
    let Some(name) = stub
        .lookup_name
        .and_then(|name| headers.lookup_names.get(name))
    else {
        return false;
    };
    let Some(owner) = headers
        .declarations
        .anchor(stub.id)
        .and_then(|anchor| anchor.owner)
    else {
        return false;
    };
    let Some(class) = classifier_types
        .get(&owner)
        .and_then(|classifier| table.class_with_declaration(*classifier, owner))
    else {
        return false;
    };
    let Some((generated, _)) = stable_function_signature(table, headers, classifier_types, stub.id)
    else {
        return false;
    };
    let mut current = class.super_internal;
    let mut visited = HashSet::default();
    while let Some(classifier) = current {
        if !visited.insert(classifier) {
            return false;
        }
        let Some(class) = table.class_in_source(classifier, Some(stub.source.raw())) else {
            return false;
        };
        if let Some(inherited) = class
            .methods_named(name)
            .iter()
            .find(|candidate| candidate.params == generated.params)
        {
            return inherited.is_final();
        }
        current = class.super_internal;
    }
    false
}

/// `equals`/`hashCode`/`toString` stubs are recorded for every final `value`/`inline` class. A
/// boxed or an unboxed value class generates them; a rejected one (`FullValueClasses` off, a
/// bad constructor shape) is an ordinary class and keeps `Any`'s members.
fn generated_value_keyword_method_is_suppressed(
    headers: &crate::fir::StreamedHeaderModule,
    table: &SymbolTable,
    classifier_types: &HashMap<crate::fir::DeclarationId, TypeName>,
    stub: &crate::fir::DeclarationStub,
) -> bool {
    if stub.kind != crate::fir::DeclarationKind::Function
        || !stub
            .flags
            .has(crate::fir::DeclarationFlags::GENERATED_STRUCTURAL_MEMBER)
    {
        return false;
    }
    let Some(owner) = headers
        .declarations
        .anchor(stub.id)
        .and_then(|anchor| anchor.owner)
    else {
        return false;
    };
    let Some(owner_stub) = headers.stubs.iter().find(|candidate| candidate.id == owner) else {
        return false;
    };
    let owner_flags = owner_stub.flags;
    if !(owner_flags.has(crate::fir::DeclarationFlags::VALUE_KEYWORD)
        || owner_flags.has(crate::fir::DeclarationFlags::VALUE))
        || owner_flags.has(crate::fir::DeclarationFlags::DATA)
    {
        return false;
    }
    let classifier = classifier_types.get(&owner).unwrap_or_else(|| {
        panic!(
            "value-keyword owner {owner:?} must have a compact classifier identity before generated method finalization"
        )
    });
    let class = table
        .class_with_declaration(*classifier, owner)
        .unwrap_or_else(|| {
            panic!(
                "value-keyword owner {owner:?} ({}) must have one collected classifier declaration",
                classifier.render(),
            )
        });
    !class.full_value && class.value_field.is_none()
}

/// A stub the class replaces with a written member of `Any`'s signature. Header extraction always
/// emits the structural trio stubs; signature finalization suppresses any stub replaced by a
/// written override whose resolved parameter types match `kotlin.Any`'s signature.
fn generated_method_is_written(
    headers: &crate::fir::StreamedHeaderModule,
    table: &SymbolTable,
    classifier_types: &HashMap<crate::fir::DeclarationId, TypeName>,
    stub: &crate::fir::DeclarationStub,
) -> bool {
    if stub.kind != crate::fir::DeclarationKind::Function
        || !stub
            .flags
            .has(crate::fir::DeclarationFlags::GENERATED_STRUCTURAL_MEMBER)
    {
        return false;
    }
    let Some(name) = stub
        .lookup_name
        .and_then(|name| headers.lookup_names.get(name))
    else {
        return false;
    };
    let Some(owner) = headers
        .declarations
        .anchor(stub.id)
        .and_then(|anchor| anchor.owner)
    else {
        return false;
    };
    let Some(class) = classifier_types
        .get(&owner)
        .and_then(|classifier| table.class_with_declaration(*classifier, owner))
    else {
        return false;
    };
    let parameters = match name {
        "equals" => vec![Ty::nullable(Ty::obj("kotlin/Any"))],
        _ => Vec::new(),
    };
    class.methods_named(name).iter().any(|written| {
        written.stable_declaration != Some(stub.id)
            && written.is_override()
            && written.params == parameters
    })
}
