//! Temporary projection from the finalized stable signature index into the legacy checker model.
//!
//! Pass 2 is being migrated to consume [`ResolvedModuleIndex`] directly. Until the legacy
//! `SymbolTable` disappears from that pass, every declaration-backed type it exposes must agree
//! with the compact solver. This adapter is deliberately keyed only by stable declaration identity;
//! it performs no source lookup and no spelling-based matching.

mod plugin_declared_classes;

use super::{Signature, SymbolTable};
use crate::fir::{DeclarationId, ResolvedModuleIndex};
use crate::spelling::Spelled;

fn resolved_result(
    index: &ResolvedModuleIndex,
    declaration: Option<DeclarationId>,
) -> Option<crate::types::Ty> {
    index
        .signature(declaration?)
        .map(|signature| signature.result.get())
}

fn project_callable(index: &ResolvedModuleIndex, signature: &mut Signature) {
    let Some(declaration) = signature.stable_declaration else {
        return;
    };
    let Some(result) = resolved_result(index, Some(declaration)) else {
        return;
    };
    signature.set_inferred_return(result);
    signature.contract = index
        .contract(declaration)
        .map(|contract| contract.to_arc());
}

fn project_class_callable(
    index: &ResolvedModuleIndex,
    signature: &mut Signature,
    anonymous: bool,
    class_formals: &[String],
) {
    project_callable(index, signature);
    if anonymous {
        signature.set_inferred_return(classifier_relative_type(signature.ret, class_formals));
    }
}

/// Convert a contextually solved anonymous-member type back to the anonymous classifier's own
/// declaration variables. The parser copies visible lexical parameter spellings into an anonymous
/// classifier's compact header because the classifier is hoisted out of its expression arena. The
/// solver correctly sees the enclosing declaration identities while checking the expression, but
/// the provider template stored on the synthetic classifier must use its own copied formals so an
/// applied receiver can specialize it normally.
fn classifier_relative_type(ty: crate::types::Ty, formals: &[String]) -> crate::types::Ty {
    let mut occurrences = Vec::new();
    super::ty_param_names_into(ty, &mut occurrences);
    let mut identities = crate::fx_hash::HashMap::default();
    for occurrence in occurrences {
        let source = crate::types::type_parameter_source_name(occurrence);
        let Some(formal) = formals
            .iter()
            .find(|formal| crate::types::type_parameter_source_name(formal) == source)
        else {
            continue;
        };
        if occurrence != formal {
            identities.insert(occurrence, crate::types::intern(formal));
        }
    }
    crate::types::ty_rename_params(ty, &identities)
}

/// Project the compact solver's already-finalized direct parents into the temporary legacy class
/// view. Applied-hierarchy publication still walks `SymbolTable` during the migration, so leaving
/// provisional parser/checker parent shapes here would let `Ty::Error` escape into stable FIR
/// metadata. This is a structural copy of resolved facts, not another supertype-resolution path.
fn project_classifier_parents(
    index: &ResolvedModuleIndex,
    class: &mut super::ClassSig,
    anonymous: bool,
) {
    let Some(header) = class
        .stable_declaration
        .and_then(|declaration| index.classifier_header(declaration))
    else {
        return;
    };
    let relative = |ty: crate::types::Ty| {
        if anonymous {
            classifier_relative_type(ty, &class.type_parameters.type_params)
        } else {
            ty
        }
    };
    let object_parent_parts = |ty: crate::types::Ty| {
        let ty = relative(ty);
        let owner = ty
            .obj_internal()
            .expect("a finalized superclass must name a classifier");
        (owner, ty.type_args().to_vec())
    };

    let superclass = header
        .superclass
        .map(|parent| object_parent_parts(parent.get()));
    class.super_internal = superclass.as_ref().map(|(owner, _)| *owner);
    class.super_type_args = superclass
        .map(|(_, arguments)| arguments)
        .unwrap_or_default();

    let mut interfaces = Vec::new();
    let mut callable_signatures = Vec::new();
    for parent in &header.interfaces {
        let parent = relative(parent.get());
        if let Some(owner) = parent.obj_internal() {
            interfaces.push((owner, parent.type_args().to_vec()));
        } else if parent.is_fun() {
            // A function supertype is a complete semantic callable shape, not an applied nominal
            // classifier. Keep it in the dedicated source-model channel; a target backend may later
            // choose its own nominal representation without that identity entering stable FIR.
            callable_signatures.push(parent);
        } else {
            panic!("a finalized direct interface must name a classifier or function type");
        }
    }
    // The legacy view keeps function supertypes out of `interfaces`, so count only nominal ones.
    let written_before = header
        .interfaces_written_before_superclass()
        .iter()
        .filter(|parent| relative(parent.get()).obj_internal().is_some())
        .count();
    class.interfaces_before_superclass =
        u32::try_from(written_before).expect("a classifier's interface count fits u32");
    class.callable_signature = callable_signatures.first().copied();
    class.callable_signatures = callable_signatures;
    let mut names = crate::types::TypeNameList::new();
    for (owner, _) in &interfaces {
        names.push_name(*owner);
    }
    class.interfaces = names;
    class.interface_type_args = interfaces
        .into_iter()
        .map(|(_, arguments)| arguments)
        .collect();
}

/// Make the still-active legacy checker view agree with the pending-free Pass-1 product.
///
/// This function may shrink as checker queries move to `ResolvedModuleIndex`; it must never grow
/// lookup or inference behavior. The compact solver has already made every semantic decision.
pub(crate) fn project_finalized_signatures(index: &ResolvedModuleIndex, table: &mut SymbolTable) {
    let anonymous_classifiers = table
        .anonymous_object_types
        .values()
        .copied()
        .collect::<crate::fx_hash::HashSet<_>>();

    // Signature collection may already have populated the derived ModuleSymbols cache with the
    // provisional `Pending` shapes needed by demand-driven solving. Projection changes those
    // declarations in place, so invalidate that cache as one atomic module mutation before any
    // Pass-2 checker can observe it.
    table.begin_module_mutation();
    for signature in table.funs.values_mut().flatten() {
        project_callable(index, signature);
    }
    for signature in table
        .ext_funs
        .values_mut()
        .flat_map(crate::fx_hash::HashMap::values_mut)
        .flatten()
    {
        project_callable(index, signature);
    }

    for property in table.source_props.values_mut() {
        let Some(signature) = property
            .stable_declaration
            .and_then(|declaration| index.signature(declaration))
        else {
            continue;
        };
        crate::trace_compiler!(
            "signature",
            "project top-level property name={} declaration={:?} prior={:?} resolved={:?}",
            property.name,
            property.stable_declaration,
            property.ty,
            signature.result.get(),
        );
        property.ty = signature.result.get();
        property.storage_ty = index
            .property_for_declaration(property.stable_declaration.expect("checked above"))
            .and_then(|property| index.property(property))
            .and_then(|property| property.storage_type)
            .map(|storage| storage.get())
            .or(property
                .storage_ty
                .filter(|storage| *storage != crate::types::Ty::Pending));
        property.context_params = signature
            .parameters
            .iter()
            .map(|parameter| parameter.get())
            .collect();
        // `source_props` is the stable declaration-backed provider view. The legacy Pass-2
        // checker still has one top-level value cache keyed by spelling; keep that migration view
        // synchronized after the compact solver has made the semantic decision. This is a pure
        // projection of the already-selected declaration result, not a second inference path.
        // Contextual properties do not inhabit this cache, matching signature collection.
        if property.context_params.is_empty() {
            if let Some((legacy, _, _)) = table.props.get_mut(&property.name) {
                *legacy = signature.result.get();
            }
        }
    }
    for property in table.ext_props.values_mut().flatten() {
        let Some(declaration) = property.stable_declaration else {
            continue;
        };
        let Some(signature) = index.signature(declaration) else {
            continue;
        };
        property.ty = signature.result.get();
        property.context_params = signature
            .parameters
            .iter()
            .map(|parameter| parameter.get())
            .collect();
        if let Some(receiver) = index
            .property_for_declaration(declaration)
            .and_then(|property| index.property(property))
            .and_then(|property| property.extension_receiver)
        {
            property.receiver = receiver.get();
        }
    }

    for class in table.classes.values_mut() {
        let anonymous = anonymous_classifiers.contains(&class.internal);
        project_classifier_parents(index, class, anonymous);
        for plan in &mut class.source_methods {
            project_class_callable(
                index,
                &mut plan.signature,
                anonymous,
                &class.type_parameters.type_params,
            );
        }
        for signature in class.methods.values_mut().flatten() {
            project_class_callable(
                index,
                signature,
                anonymous,
                &class.type_parameters.type_params,
            );
        }
        for function in class.member_ext_funs.values_mut().flatten() {
            project_class_callable(
                index,
                &mut function.signature,
                anonymous,
                &class.type_parameters.type_params,
            );
        }
        for (name, property) in &mut class.declared_props {
            crate::trace_compiler!(
                "signature",
                "project member property owner={:?} name={} declaration={:?} prior={:?} resolved={:?}",
                class.internal,
                name,
                property.stable_declaration,
                property.ty,
                resolved_result(index, property.stable_declaration),
            );
            let Some(mut result) = resolved_result(index, property.stable_declaration) else {
                continue;
            };
            if anonymous {
                result = classifier_relative_type(result, &class.type_parameters.type_params);
            }
            property.ty = result;
            property.storage_ty = property
                .stable_declaration
                .and_then(|declaration| index.property_for_declaration(declaration))
                .and_then(|property| index.property(property))
                .and_then(|property| property.storage_type)
                .map(|storage| storage.get())
                .map(|storage| {
                    if anonymous {
                        classifier_relative_type(storage, &class.type_parameters.type_params)
                    } else {
                        storage
                    }
                })
                .or(property
                    .storage_ty
                    .filter(|storage| *storage != crate::types::Ty::Pending));
            if result.mentions_ty_param() {
                class.generic_property_shapes.insert(name.clone(), result);
            } else {
                class.generic_property_shapes.remove(name);
            }
            if let Some((_, ty, _)) = class
                .props
                .iter_mut()
                .find(|(candidate, _, _)| candidate == name)
            {
                *ty = property.storage_ty.unwrap_or(result);
            }
        }
        for (name, properties) in &mut class.contextual_props {
            for property in properties {
                crate::trace_compiler!(
                    "signature",
                    "project contextual member property owner={:?} name={} declaration={:?} prior={:?} resolved={:?}",
                    class.internal,
                    name,
                    property.stable_declaration,
                    property.ty,
                    resolved_result(index, property.stable_declaration),
                );
                let Some(mut result) = resolved_result(index, property.stable_declaration) else {
                    continue;
                };
                if anonymous {
                    result = classifier_relative_type(result, &class.type_parameters.type_params);
                }
                property.ty = result;
            }
        }
        for property in class.member_ext_props.values_mut().flatten() {
            let Some(declaration) = property.stable_declaration else {
                continue;
            };
            let Some(signature) = index.signature(declaration) else {
                continue;
            };
            property.ret = if anonymous {
                classifier_relative_type(signature.result.get(), &class.type_parameters.type_params)
            } else {
                signature.result.get()
            };
            property.context_params = signature
                .parameters
                .iter()
                .map(|parameter| parameter.get())
                .collect();
            if let Some(receiver) = index
                .property_for_declaration(declaration)
                .and_then(|property| index.property(property))
                .and_then(|property| property.extension_receiver)
            {
                property.receiver = receiver.get();
            }
        }
    }
    table.finish_module_mutation();
}

/// Publish the source spellings of every declaration whose semantic header Pass 1 published.
///
/// Pass 2 checks a finalized declaration type against its recorded spelling (the alias it was
/// written through, its written arguments). A declaration whose signature failed has no header and
/// no spelling; every finalized one has both, whether or not the module as a whole finalized, so
/// diagnostic recovery checks the same facts as a successful compilation.
pub(crate) fn publish_declared_spellings(index: &mut ResolvedModuleIndex, table: &SymbolTable) {
    let mut spellings = table
        .stable_declared_spellings
        .iter()
        .filter(|(&declaration, _)| index.declaration_header(declaration).is_some())
        .map(|(&declaration, spellings)| (declaration, spellings.clone()))
        .collect::<crate::fx_hash::HashMap<_, _>>();
    for (declaration, abbreviation) in index.result_abbreviations() {
        if index.declaration_header(declaration).is_none() {
            continue;
        }
        let record = spellings.entry(declaration).or_default();
        // A declared result keeps its own spelling; only an inferred one takes the abbreviation
        // its type was reached through.
        if record.ret.is_none() {
            let result = index
                .signature(declaration)
                .expect("an abbreviation belongs to a published signature")
                .result
                .get();
            record.ret = abbreviation_spelling(table, result, abbreviation);
        }
    }
    for (declaration, spellings) in spellings {
        index.publish_declaration_spellings(declaration, spellings);
    }
}

/// Seal serialization-only declaration facts into the stable Pass-1 product.
///
/// The legacy symbol table still owns source-spelling collection and bounded constant evaluation
/// during this migration. This is its final permitted handoff: Pass 2 and every later phase consume
/// these facts through stable declaration identity and never receive the table itself for metadata.
pub(crate) fn publish_stable_declaration_metadata(
    index: &mut ResolvedModuleIndex,
    table: &SymbolTable,
) {
    let classifier_hierarchies = table
        .classes
        .values()
        .filter_map(|class| {
            class.stable_declaration.and_then(|declaration| {
                // An undemanded ordinary body-local classifier may use lexical aliases unavailable
                // at the module boundary. Its declaration inventory survives Pass 1, but its
                // checked classifier header and applied hierarchy are both published from the same
                // authoritative Pass-2 body unit. Never attach the provisional legacy hierarchy to
                // a declaration whose semantic header was deliberately deferred.
                index.classifier_header(declaration)?;
                Some((
                    declaration,
                    table.applied_hierarchy(index.classifier_self_type(declaration)?),
                ))
            })
        })
        .collect::<Vec<_>>();
    for (declaration, hierarchy) in classifier_hierarchies {
        index.publish_classifier_hierarchy(declaration, hierarchy);
    }
    publish_declared_spellings(index, table);
    for class in table.classes.values() {
        if let Some(declaration) = class.stable_declaration {
            index.publish_declaration_applied_annotations(
                declaration,
                class.applied_annotations.iter().cloned(),
            );
            if class.is_annotation() {
                let constructor = class
                    .primary_constructor_declaration
                    .and_then(|constructor| index.callable_for_declaration(constructor));
                if let Some(constructor) = constructor {
                    index.publish_annotation_constructor_defaults(
                        constructor.id,
                        class.ctor_defaults.iter().cloned(),
                    );
                }
            }
        }
        let (Some(declaration), Some(companion)) =
            (class.stable_declaration, class.companion_internal)
        else {
            continue;
        };
        let Some(companion_class) = table.classes.get(&companion) else {
            continue;
        };
        let generated_accessor = companion_class
            .methods
            .values()
            .flatten()
            .find(|signature| {
                signature
                    .plugin_expression
                    .as_ref()
                    .is_some_and(|expression| {
                        expression.plugin == "serialization" && expression.operation == "serializer"
                    })
            });
        let Some(accessor) = generated_accessor else {
            continue;
        };
        let field = companion
            .nested_segment_within(class.internal)
            .map(Box::<str>::from)
            .or_else(|| {
                class
                    .generated_nested_classifiers
                    .iter()
                    .find(|generated| {
                        generated.classifier == companion
                            && generated.purpose
                                == crate::types::GeneratedClassifierPurpose::SerializationCompanion
                    })
                    .map(|generated| generated.source_name.clone())
            });
        let Some(field) = field else {
            continue;
        };
        index.publish_serialization_companion_accessor(
            declaration,
            field,
            companion,
            accessor.params.len(),
        );
    }
    for (declaration, suppressions) in table.visibility_suppressed_declarations() {
        index.publish_visibility_suppression(
            declaration,
            suppressions.invisible_reference,
            suppressions.invisible_member,
            suppressions.optional_declaration_usage,
        );
    }
    publish_compile_time_constants(index, table);
    plugin_declared_classes::publish_plugin_class_records(index, table);
}

/// Publish every source `const val` payload the table has folded to its stable declaration.
///
/// Signature finalization can return before source property shapes are published, after the
/// solver has already published a `const val` signature. The constant is stored on the property
/// identity, so that identity is published from the finalized signature before the payload.
pub(crate) fn publish_compile_time_constants(index: &mut ResolvedModuleIndex, table: &SymbolTable) {
    for property in table.source_props.values() {
        let (Some(declaration), Some(constant)) = (
            property.stable_declaration,
            property.compile_time_constant.as_ref(),
        ) else {
            continue;
        };
        if publish_property_identity_for_constant(
            index,
            ConstantPropertyIdentity {
                declaration,
                context_names: &property.context_param_names,
                context_identities: &property.context_parameter_identities,
                mutable: property.is_var,
                setter_parameter_name: property.setter_parameter_name.as_deref(),
                storage_ty: property.storage_ty,
            },
        ) {
            index.publish_compile_time_constant(declaration, constant.clone());
        }
    }
    for class in table.classes.values() {
        for (name, constant) in &class.constants {
            let Some(property) = class.declared_props.get(name) else {
                continue;
            };
            let Some(declaration) = property.stable_declaration else {
                continue;
            };
            if publish_property_identity_for_constant(
                index,
                ConstantPropertyIdentity {
                    declaration,
                    context_names: &property.context_param_names,
                    context_identities: &property.context_parameter_identities,
                    mutable: false,
                    setter_parameter_name: property.setter_parameter_name.as_deref(),
                    storage_ty: property.storage_ty,
                },
            ) {
                index.publish_compile_time_constant(declaration, constant.clone());
            }
        }
    }
}

struct ConstantPropertyIdentity<'a> {
    declaration: DeclarationId,
    context_names: &'a [String],
    context_identities: &'a [crate::fir::ResolvedParameterIdentity],
    mutable: bool,
    setter_parameter_name: Option<&'a str>,
    storage_ty: Option<crate::types::Ty>,
}

/// Publish the property identity a folded constant needs when finalization stopped before the
/// ordinary property-shape loop. Returns whether the identity is present afterwards.
fn publish_property_identity_for_constant(
    index: &mut ResolvedModuleIndex,
    property: ConstantPropertyIdentity<'_>,
) -> bool {
    if index
        .property_for_declaration(property.declaration)
        .is_some()
    {
        return true;
    }
    let parameter_count = {
        let Some(signature) = index.signature(property.declaration) else {
            return false;
        };
        signature.parameters.len()
    };
    if property.context_names.len() != parameter_count
        || property.context_identities.len() != parameter_count
    {
        return false;
    }
    let kinds = property
        .context_identities
        .iter()
        .map(context_parameter_kind)
        .collect::<Vec<_>>();
    let named = kinds
        .iter()
        .filter(|kind| **kind == crate::types::ContextParameterKind::Named)
        .count() as u32;
    let header = index.declaration_header(property.declaration);
    let companion_block = header.is_some_and(|header| {
        header
            .flags
            .has(crate::fir::DeclarationFlags::COMPANION_BLOCK_MEMBER)
    });
    let receiver = if companion_block {
        let Some(owner) = header.and_then(|header| header.owner) else {
            return false;
        };
        let Some(classifier) = index.classifier_self_type(owner) else {
            return false;
        };
        match crate::fir::ResolvedTy::new(classifier) {
            Ok(classifier) => Some(classifier),
            Err(_) => return false,
        }
    } else {
        None
    };
    let id = crate::fir::PropertyId::from_raw(property.declaration.raw());
    index.publish_property_shape(
        id,
        property.declaration,
        u32::try_from(parameter_count).expect("too many property context parameters"),
        named,
        receiver,
        property.mutable,
    );
    index.publish_property_parameter_identities(
        id,
        property
            .context_names
            .iter()
            .zip(kinds)
            .map(|(name, kind)| (name.as_str(), kind)),
        property
            .mutable
            .then_some(property.setter_parameter_name)
            .flatten(),
    );
    if let Some(storage) = property
        .storage_ty
        .and_then(|storage| crate::fir::ResolvedTy::new(storage).ok())
    {
        index.publish_property_storage_type(id, storage);
    }
    true
}

fn context_parameter_kind(
    identity: &crate::fir::ResolvedParameterIdentity,
) -> crate::types::ContextParameterKind {
    use crate::fir::ResolvedParameterIdentity as Identity;
    use crate::types::ContextParameterKind;
    match identity {
        Identity::ContextValue { .. } => ContextParameterKind::Named,
        Identity::AnonymousContextParameter { .. } => ContextParameterKind::Anonymous,
        Identity::LegacyContextReceiver { .. } => ContextParameterKind::LegacyReceiver,
        Identity::Source(_)
        | Identity::Unnamed { .. }
        | Identity::InterfaceDelegationValue { .. }
        | Identity::ExtensionReceiver
        | Identity::PropertySetterValue
        | Identity::SuspendCompletion => ContextParameterKind::None,
    }
}

/// The spelling of a type reached through a typealias application, as if the alias had been
/// written: the alias with its arguments, and the expansion's argument spellings its right-hand
/// side supplies.
#[cfg(test)]
mod tests {
    use crate::features::Session;
    use crate::libraries::EmptySymbolSource;
    use crate::source::SourceInput;

    /// An inline anonymous object whose supertype does not resolve stops signature finalization
    /// before source property shapes are published. A `const val` whose own signature already
    /// finalized still publishes the property identity its folded payload is stored on.
    #[test]
    fn a_finalized_const_keeps_its_property_identity_when_another_signature_fails() {
        let source = "\
const val EMPTY_CTOR_SIGNATURE: String = \"()V\"\n\
private inline fun visit(element: PsiElement, crossinline onCall: (PsiMethodCallExpression) -> Unit) {\n\
    element.accept(object : JavaRecursiveElementVisitor() {\n\
        override fun visitMethodCallExpression(expression: PsiMethodCallExpression) { onCall(expression) }\n\
    })\n\
}\n\
";
        let inputs = [SourceInput::kotlin(source).with_file_stem("ConstIdentity")];
        let mut diagnostics = crate::diag::DiagSink::new();
        let analysis = crate::frontend::analyze_source_set_in(
            &inputs,
            crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
            &Session::default(),
            &mut diagnostics,
        );
        let index = analysis
            .streamed
            .as_ref()
            .expect("recovery still publishes a stable index")
            .module
            .index();
        let property = index.property_headers().find(|header| {
            index.declaration_name(header.declaration) == Some("EMPTY_CTOR_SIGNATURE")
        });
        let property = property.expect("the const val publishes a property identity");
        assert!(
            index.compile_time_constant(property.declaration).is_some(),
            "the folded const payload is stored on that identity"
        );
    }
}

fn abbreviation_spelling(
    table: &SymbolTable,
    result: crate::types::Ty,
    abbreviations: &crate::fir::ResolvedTypeAbbreviations,
) -> Spelled {
    abbreviations
        .iter()
        .map(|abbreviation| single_abbreviation_spelling(table, result, abbreviation))
        .reduce(merge_spellings)
        .expect("a result's abbreviations are never empty")
}

/// Two spellings of one result, each carrying alias applications at its own nodes, as one: a node
/// takes the alias application either has, and the arguments below merge the same way.
fn merge_spellings(first: Spelled, second: Spelled) -> Spelled {
    let (mut base, other) = if first.alias.is_none() && second.alias.is_some() {
        (second, first)
    } else {
        (first, second)
    };
    let length = base.args.len().max(other.args.len());
    base.args.resize(length, Spelled::default());
    for (slot, other) in base.args.iter_mut().zip(other.args) {
        *slot = merge_spellings(std::mem::take(slot), other);
    }
    base
}

fn single_abbreviation_spelling(
    table: &SymbolTable,
    result: crate::types::Ty,
    abbreviation: &crate::fir::ResolvedTypeAbbreviation,
) -> Spelled {
    let alias_args = abbreviation
        .arguments
        .iter()
        .map(|&argument| (argument, Spelled::default()))
        .collect::<Vec<_>>();
    let library = table.libraries.type_alias_expansion(abbreviation.alias);
    let template = table
        .alias_expansion_spellings
        .get(&abbreviation.alias)
        .map(|(rhs, formals, expansion)| (rhs, formals.as_slice(), *expansion))
        .or_else(|| {
            library.as_ref().map(|alias| {
                (
                    &alias.expansion_spelling,
                    alias.formals.as_slice(),
                    alias.expansion,
                )
            })
        });
    let alias = Spelled {
        alias: Some(abbreviation.alias),
        args: super::type_spellings::expansion_arg_spellings(template, &alias_args),
        alias_args,
        alias_absorbs_nullability: !abbreviation.marked_nullable
            && template.is_some_and(|(_, _, expansion)| expansion.is_nullable()),
        unsafe_variance: template.is_some_and(|(rhs, _, _)| rhs.unsafe_variance),
        ..Spelled::default()
    };
    abbreviation
        .argument_path
        .iter()
        .try_fold(
            (result, Vec::<(usize, crate::types::Ty)>::new()),
            |(current, mut parents), &index| {
                let index = usize::try_from(index).ok()?;
                let child = *current.non_null().type_args().get(index)?;
                parents.push((index, current));
                Some((child, parents))
            },
        )
        .map(|(_, parents)| {
            parents
                .into_iter()
                .rev()
                .fold(alias, |child, (index, parent)| {
                    let mut args = vec![Spelled::default(); parent.non_null().type_args().len()];
                    args[index] = child;
                    Spelled {
                        args,
                        ..Spelled::default()
                    }
                })
        })
        .expect("an inferred abbreviation path must belong to its resolved result")
}
