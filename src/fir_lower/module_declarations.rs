//! Referenced current-module declaration records.
//!
//! Checked FIR and common lowering keep stable identities while bodies stream. Before the file is
//! handed to a backend, this module copies the exact semantic facts needed to realize those edges;
//! target adapters therefore never reopen [`ResolvedModuleIndex`].

use crate::fx_hash::HashSet;

use crate::fir::{
    CallableId, DeclarationFlags, DeclarationId, FirPropertyReferenceTarget, PropertyId,
    ResolvedModuleIndex, ResolvedTy,
};
use crate::ir::{
    Callee, IrCheckedOperation, IrClassifierKind, IrExpr, IrFile, IrHeaderAnnotation,
    IrModuleCallable, IrModuleClassifier, IrModuleConstructor, IrModuleProperty, IrModuleSource,
};
use crate::types::TypeName;

use super::FirFileLoweringFailure;

pub(super) fn source(
    index: &ResolvedModuleIndex,
    declaration: DeclarationId,
) -> Result<IrModuleSource, FirFileLoweringFailure> {
    let anchor = index
        .declaration_anchor(declaration)
        .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
    let package = index
        .source_package(anchor.source)
        .ok_or(FirFileLoweringFailure::MissingSourcePackage(anchor.source))?;
    Ok(IrModuleSource {
        source: anchor.source,
        package,
    })
}

/// Every declaration `target` overrides, following override edges through module declarations to
/// the first dependency declaration on each path. Each edge is the one the overriding declaration's
/// own classifier publishes.
fn overridden_declarations(
    index: &ResolvedModuleIndex,
    target: CallableId,
) -> Box<[crate::ir::IrOverriddenFunction]> {
    let mut declarations = Vec::new();
    let mut pending = vec![target];
    let mut seen = HashSet::default();
    while let Some(current) = pending.pop() {
        if !seen.insert(current) {
            continue;
        }
        let Some(owner) = index
            .callable(current)
            .and_then(|callable| index.enclosing_classifier(callable.declaration))
        else {
            continue;
        };
        for edge in index.function_overrides(owner.declaration) {
            if edge.implementation != crate::fir::ResolvedFunctionOverrideTarget::Module(current) {
                continue;
            }
            if let crate::fir::ResolvedFunctionOverrideTarget::Module(overridden) = edge.overridden
            {
                pending.push(overridden);
            }
            declarations.push(crate::ir::IrOverriddenFunction {
                target: edge.overridden,
                owner: edge.overridden_owner,
                name: edge.name.clone(),
                parameters: edge.declared_parameters.iter().map(|ty| ty.get()).collect(),
                result: edge.declared_result.get(),
            });
        }
    }
    declarations.into_boxed_slice()
}

/// Every property declaration `target` overrides, following override edges through module
/// declarations to the first dependency declaration on each path. Each edge is the one the
/// overriding declaration's own classifier publishes.
fn overridden_property_declarations(
    index: &ResolvedModuleIndex,
    target: PropertyId,
) -> Box<[crate::ir::IrOverriddenProperty]> {
    let mut declarations = Vec::new();
    let mut pending = vec![target];
    let mut seen = HashSet::default();
    while let Some(current) = pending.pop() {
        if !seen.insert(current) {
            continue;
        }
        let Some(owner) = index
            .property(current)
            .and_then(|property| index.enclosing_classifier(property.declaration))
        else {
            continue;
        };
        for edge in index.property_overrides(owner.declaration) {
            if edge.implementation != crate::fir::ResolvedPropertyOverrideTarget::Module(current) {
                continue;
            }
            if let crate::fir::ResolvedPropertyOverrideTarget::Module(overridden) = edge.overridden
            {
                pending.push(overridden);
            }
            declarations.push(crate::ir::IrOverriddenProperty {
                target: edge.overridden,
                owner: edge.overridden_owner,
                name: edge.name.clone(),
                receiver: edge.declared_receiver.map(|ty| ty.get()),
                context_count: edge.declared_contexts.len(),
                ty: edge.declared_type.get(),
            });
        }
    }
    declarations.into_boxed_slice()
}

pub(crate) fn module_callable_record(
    index: &ResolvedModuleIndex,
    target: CallableId,
) -> Result<(IrModuleCallable, bool), FirFileLoweringFailure> {
    let callable = index
        .callable(target)
        .ok_or(FirFileLoweringFailure::MissingCallable(
            DeclarationId::from_raw(target.raw()),
        ))?;
    let declaration_source = source(index, callable.declaration)?;
    let declaration_header = index.declaration_header(callable.declaration).ok_or(
        FirFileLoweringFailure::MissingCallable(callable.declaration),
    )?;
    let flags = declaration_header.flags;
    let owner = index.enclosing_classifier(callable.declaration);
    let owner_kind = owner
        .map(|classifier| {
            index
                .declaration_header(classifier.declaration)
                .map(|header| classifier_kind(header.flags))
                .ok_or(FirFileLoweringFailure::MissingModuleClassifier(
                    classifier.classifier,
                ))
        })
        .transpose()?;
    // Only the edges the owner publishes for its own declaration say what this one overrides: a
    // subclass's edge for an inherited implementation belongs to the subclass.
    let overridden_results = owner
        .map(|classifier| {
            index
                .function_overrides(classifier.declaration)
                .iter()
                .filter(|edge| {
                    edge.implementation
                        == crate::fir::ResolvedFunctionOverrideTarget::Module(target)
                })
                .map(|edge| edge.declared_result.get())
                .collect()
        })
        .unwrap_or_default();
    let owner_type_parameters = owner_type_parameters(index, owner);
    let owner = owner.map(|classifier| classifier.classifier);
    let placement = super::companion_blocks::static_placement(
        flags,
        callable.shape.extension_receiver.map(ResolvedTy::get),
        FirFileLoweringFailure::MissingCallable(callable.declaration),
    )?;
    let signature =
        index
            .signature(callable.declaration)
            .ok_or(FirFileLoweringFailure::MissingCallable(
                callable.declaration,
            ))?;
    let mut parameters = signature
        .parameters
        .iter()
        .map(|parameter| parameter.get())
        .collect::<Vec<_>>();
    let mut defaulted =
        index
            .callable_default_bitmap(target)
            .ok_or(FirFileLoweringFailure::MissingCallable(
                callable.declaration,
            ))?;
    // A companion-associated declaration (a block member or a `companion fun C.f()`) is looked up
    // as an extension on its classifier, but that association is a name-resolution coordinate,
    // not a parameter: its calls pass no receiver value, exactly as for a same-file declaration.
    let declared_receiver = index.callable_receiver(callable);
    let companion_associated = declared_receiver.is_some_and(|receiver| receiver.value().is_none());
    let extension_receiver = declared_receiver.and_then(crate::fir::DeclaredReceiver::value);
    let mut varargs =
        index
            .callable_vararg_bitmap(target)
            .ok_or(FirFileLoweringFailure::MissingCallable(
                callable.declaration,
            ))?;
    if let Some(receiver) = extension_receiver {
        let position = callable.shape.context_parameter_count as usize;
        if position > parameters.len() || position > defaulted.len() || position > varargs.len() {
            return Err(FirFileLoweringFailure::MissingCallable(
                callable.declaration,
            ));
        }
        parameters.insert(position, receiver.get());
        defaulted.insert(position, false);
        varargs.insert(position, false);
    }
    let publish_singleton_owner = owner_kind == Some(IrClassifierKind::Object);
    let record = IrModuleCallable {
        source: declaration_source,
        name: index
            .callable_name(target)
            .ok_or(FirFileLoweringFailure::MissingCallable(
                callable.declaration,
            ))?
            .into(),
        owner,
        owner_kind,
        visibility: declaration_header.visibility,
        flags,
        parameter_identities: module_parameter_identities(
            index,
            target,
            parameters.len(),
            companion_associated,
        )
        .ok_or(FirFileLoweringFailure::MissingCallable(
            callable.declaration,
        ))?,
        parameters: parameters.into_boxed_slice(),
        vararg_parameter: varargs.iter().position(|&vararg| vararg),
        default_parameters: defaulted
            .iter()
            .enumerate()
            .filter_map(|(position, &default)| default.then_some(position))
            .collect(),
        type_parameters: callable_type_parameters(super::generics::declaration_type_parameters(
            index,
            callable.declaration,
        )),
        owner_type_parameters,
        result: signature.result.get(),
        annotations: header_annotations(index, callable.declaration),
        placement,
        overridden_results,
        overridden_declarations: overridden_declarations(index, target),
    };
    Ok((record, publish_singleton_owner))
}

/// The checked annotation identities and constant string operands retained for realization.
pub(super) fn header_annotations(
    index: &ResolvedModuleIndex,
    declaration: DeclarationId,
) -> Box<[IrHeaderAnnotation]> {
    index
        .declaration_annotations(declaration)
        .iter()
        .enumerate()
        .map(|(ordinal, identity)| IrHeaderAnnotation {
            identity: *identity,
            string_arguments: index
                .declaration_annotation_string_arguments(declaration, ordinal as u32)
                .to_vec()
                .into_boxed_slice(),
        })
        .collect()
}

pub(crate) fn publish_callable(
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
    target: CallableId,
) -> Result<(), FirFileLoweringFailure> {
    if ir.referenced_module_callables.contains_key(&target) {
        return Ok(());
    }
    let (record, publish_singleton_owner) = module_callable_record(index, target)?;
    let owner = record.owner;
    ir.referenced_module_callables.insert(target, record);
    // A member of a singleton is realized from its owner's shape (a named object or a
    // companion), which the declaring classifier publishes with the member.
    match owner {
        Some(owner) if publish_singleton_owner => publish_classifier(index, ir, owner),
        _ => Ok(()),
    }
}

/// The identities of a module callable's `count` parameters. A companion-associated declaration
/// has no receiver parameter, so each of its parameters is a published value parameter.
fn module_parameter_identities(
    index: &ResolvedModuleIndex,
    target: CallableId,
    count: usize,
    companion_associated: bool,
) -> Option<Box<[crate::ir::IrParameterIdentity]>> {
    let identities = if companion_associated {
        (index.callable_parameter_name_count(target) == count)
            .then(|| {
                (0..count as u32)
                    .map(|ordinal| index.callable_parameter_identity(target, ordinal))
                    .collect::<Option<Vec<_>>>()
            })
            .flatten()?
            .into_boxed_slice()
    } else {
        index.callable_parameter_identities(target, count)?
    };
    Some(
        identities
            .iter()
            .map(super::resolved_parameter_identity)
            .collect(),
    )
}

/// The declared type parameters a referenced module callable carries into backend lowering.
fn callable_type_parameters(
    parameters: Vec<crate::ir::IrTypeParameter>,
) -> Box<[crate::ir::IrCallableTypeParameter]> {
    parameters
        .into_iter()
        .map(|parameter| crate::ir::IrCallableTypeParameter {
            name: parameter.name,
            semantic_name: parameter.semantic_name,
            bounds: parameter.bounds.into_boxed_slice(),
            variance: parameter.variance,
            reified: parameter.reified,
            captured_from_enclosing: parameter.captured_from_enclosing,
        })
        .collect()
}

/// The complete type-parameter layout of a member's declaring classifier, none for a top-level
/// declaration.
fn owner_type_parameters(
    index: &ResolvedModuleIndex,
    owner: Option<&crate::fir::ResolvedClassifierHeader>,
) -> Box<[crate::ir::IrCallableTypeParameter]> {
    owner.map_or_else(Box::default, |owner| {
        callable_type_parameters(super::generics::classifier_type_parameters(
            index,
            owner.declaration,
        ))
    })
}

fn classifier_kind(flags: DeclarationFlags) -> IrClassifierKind {
    if flags.has(DeclarationFlags::ANNOTATION_CLASS) {
        IrClassifierKind::Annotation
    } else if flags.has(DeclarationFlags::SINGLETON) {
        IrClassifierKind::Object
    } else if flags.has(DeclarationFlags::ENUM) {
        IrClassifierKind::Enum
    } else if flags.has(DeclarationFlags::INTERFACE) {
        IrClassifierKind::Interface
    } else {
        IrClassifierKind::Class
    }
}

/// The checked applications on one accessor of `property`, as identities with their constant
/// string arguments in argument order.
fn accessor_annotations(
    index: &ResolvedModuleIndex,
    property: DeclarationId,
    accessor: crate::fir::PropertyAccessor,
) -> Box<[IrHeaderAnnotation]> {
    index
        .property_accessor_applied_annotations(property, accessor)
        .iter()
        .map(|annotation| IrHeaderAnnotation {
            identity: annotation.annotation,
            string_arguments: annotation
                .arguments
                .iter()
                .filter_map(|(_, value)| match value {
                    crate::types::AnnotationValue::String(value) => value.as_str().map(Box::from),
                    _ => None,
                })
                .collect(),
        })
        .collect()
}

/// The construction a compiler plugin wrote with a primary constructor of the module: every
/// argument given, in parameter order.
pub(crate) fn publish_module_construction(
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
    constructor: DeclarationId,
    args: Vec<crate::ir::ExprId>,
) -> Option<crate::ir::ExprId> {
    let classifier = index.enclosing_classifier(constructor)?.classifier;
    let parameters = index
        .signature(constructor)?
        .parameters
        .iter()
        .map(|parameter| parameter.get())
        .collect::<Vec<_>>();
    let in_current_file = ir.class_id_by_name(classifier).is_some();
    // This file may name the constructor for the first time here, after the pass that records the
    // constructors its sources reference.
    publish_constructible(index, ir, constructor).ok()?;
    let target = super::constructors::module_constructor_target(index, constructor)?;
    let construction = ir.add_expr(crate::ir::IrExpr::New {
        internal: classifier,
        args,
        ctor_params: (!in_current_file).then(|| parameters.clone()),
        declared_params: Some(parameters.into_boxed_slice()),
        ctor_desc: None,
        external_target: None,
        defaults: Box::default(),
        default_prefix_count: 0,
    });
    ir.construction_targets.insert(construction, target);
    ir.module_constructions
        .selected
        .insert(construction, constructor);
    Some(construction)
}

/// Publish the module facts a construction with `constructor` needs: its class and itself. For a
/// construction a compiler plugin writes, which no source in this file names.
pub(crate) fn publish_constructible(
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
    constructor: DeclarationId,
) -> Result<(), FirFileLoweringFailure> {
    let classifier = index
        .enclosing_classifier(constructor)
        .ok_or(FirFileLoweringFailure::MissingCallable(constructor))?
        .classifier;
    publish_classifier(index, ir, classifier)?;
    publish_constructor(index, ir, constructor)
}

pub(crate) fn publish_property(
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
    target: PropertyId,
) -> Result<(), FirFileLoweringFailure> {
    if ir.referenced_module_properties.contains_key(&target) {
        return Ok(());
    }
    let property = index
        .property(target)
        .ok_or(FirFileLoweringFailure::MissingProperty(
            DeclarationId::from_raw(target.raw()),
        ))?;
    let signature =
        index
            .signature(property.declaration)
            .ok_or(FirFileLoweringFailure::MissingProperty(
                property.declaration,
            ))?;
    let context_count = property.context_parameter_count as usize;
    let context_parameters = signature
        .parameters
        .get(..context_count)
        .ok_or(FirFileLoweringFailure::UnsupportedPropertyShape(
            property.declaration,
        ))?
        .iter()
        .map(|parameter| parameter.get())
        .collect();
    let owner = index.enclosing_classifier(property.declaration);
    let owner_flags = owner
        .and_then(|classifier| index.declaration_header(classifier.declaration))
        .map(|header| header.flags)
        .unwrap_or_default();
    let companion_owner = owner
        .filter(|_| owner_flags.has(DeclarationFlags::COMPANION))
        .and_then(|companion| {
            index
                .declaration_header(companion.declaration)
                .and_then(|header| header.owner)
                .and_then(|outer| index.classifier_header(outer))
                .map(|outer| outer.classifier)
        });
    let header = index.declaration_header(property.declaration).ok_or(
        FirFileLoweringFailure::MissingProperty(property.declaration),
    )?;
    let entry_class = index
        .declaration_anchor(property.declaration)
        .and_then(|anchor| anchor.owner)
        .and_then(|entry| ir.checked_enum_entry_classes.get(&entry).copied());
    // As for a function, only the owner's edges for its own declaration say what it overrides.
    let overridden_types = owner
        .map(|classifier| {
            index
                .property_overrides(classifier.declaration)
                .iter()
                .filter(|edge| {
                    edge.implementation
                        == crate::fir::ResolvedPropertyOverrideTarget::Module(target)
                })
                .map(|edge| edge.declared_type.get())
                .collect()
        })
        .unwrap_or_default();
    ir.referenced_module_properties.insert(
        target,
        IrModuleProperty {
            source: source(index, property.declaration)?,
            name: index
                .declaration_name(property.declaration)
                .ok_or(FirFileLoweringFailure::MissingProperty(
                    property.declaration,
                ))?
                .to_owned(),
            // A property always produces/stores a value. Source `Unit` is therefore the singleton
            // value type here, never the void effect type used for a function result.
            ty: crate::types::stored_value_ty(signature.result.get()),
            context_parameters,
            extension_receiver: property.extension_receiver.map(crate::fir::ResolvedTy::get),
            mutable: property.mutable,
            // An entry body's property is declared by the entry's subclass, which its delegate
            // metadata names and whose array holds it.
            owner: entry_class
                .map(|class| ir.classes[class as usize].fq_name)
                .or_else(|| owner.map(|classifier| classifier.classifier)),
            owner_kind: owner.map(|_| classifier_kind(owner_flags)),
            companion_associated: header.flags.has(DeclarationFlags::COMPANION),
            companion_owner,
            visibility: header.visibility,
            setter_visibility: super::properties::setter_visibility(
                index,
                property.declaration,
                header.visibility,
            ),
            setter_parameter: index.property_setter_parameter_identity(target).cloned(),
            annotations: index
                .declaration_annotations(property.declaration)
                .to_vec()
                .into_boxed_slice(),
            property_annotations: index
                .declaration_applied_annotations(property.declaration)
                .iter()
                .filter(|annotation| {
                    annotation.written.as_ref().is_none_or(|written| {
                        matches!(
                            written.use_site,
                            None | Some(crate::types::PropertyAnnotationSite::Property)
                        )
                    })
                })
                .map(|annotation| annotation.annotation)
                .collect(),
            getter_annotations: accessor_annotations(
                index,
                property.declaration,
                crate::fir::PropertyAccessor::Getter,
            ),
            setter_annotations: accessor_annotations(
                index,
                property.declaration,
                crate::fir::PropertyAccessor::Setter,
            ),
            flags: header.flags,
            actualized_expect: super::within_actualized_expect(index, property.declaration),
            compile_time_constant: index
                .compile_time_constant(property.declaration)
                .and_then(crate::ir::IrConst::from_library_constant),
            placement: super::companion_blocks::static_placement(
                header.flags,
                property.extension_receiver.map(ResolvedTy::get),
                FirFileLoweringFailure::MissingProperty(property.declaration),
            )?,
            overridden_types,
            overridden_declarations: overridden_property_declarations(index, target),
            type_parameters: callable_type_parameters(
                super::generics::declaration_type_parameters(index, property.declaration),
            ),
            owner_type_parameters: owner_type_parameters(index, owner),
        },
    );
    Ok(())
}

pub(crate) fn publish_module_classifier(
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
    classifier: TypeName,
) -> Result<(), FirFileLoweringFailure> {
    publish_classifier(index, ir, classifier)
}

fn publish_classifier(
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
    classifier: TypeName,
) -> Result<(), FirFileLoweringFailure> {
    if ir.referenced_module_classifiers.contains_key(&classifier) {
        return Ok(());
    }
    let declaration = index
        .classifier_declaration(classifier)
        .ok_or(FirFileLoweringFailure::MissingModuleClassifier(classifier))?;
    let header = index
        .declaration_header(declaration)
        .ok_or(FirFileLoweringFailure::MissingModuleClassifier(classifier))?;
    let companion_owner = header
        .flags
        .has(DeclarationFlags::COMPANION)
        .then(|| {
            header
                .owner
                .and_then(|owner| index.classifier_header(owner))
                .map(|owner| owner.classifier)
        })
        .flatten();
    ir.referenced_module_classifiers.insert(
        classifier,
        IrModuleClassifier {
            singleton: header.flags.has(DeclarationFlags::SINGLETON),
            companion_owner,
            kind: classifier_kind(header.flags),
        },
    );
    Ok(())
}

/// Copy one module constructor's declaration facts. The declaring file and every constructing
/// file publish the record through this one function, from the same checked declaration.
fn publish_constructor(
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
    constructor: DeclarationId,
) -> Result<(), FirFileLoweringFailure> {
    if ir.module_constructions.records.contains_key(&constructor) {
        return Ok(());
    }
    let missing = || FirFileLoweringFailure::MissingCallable(constructor);
    let callable = index
        .callable_for_declaration(constructor)
        .ok_or_else(missing)?;
    let header = index.declaration_header(constructor).ok_or_else(missing)?;
    let owner = index
        .declaration_anchor(constructor)
        .ok_or_else(missing)?
        .owner
        .ok_or_else(missing)?;
    // A classifier with no module header is local to the body that declares it: no other file can
    // name it, so it has no module constructor record and no file realizes one.
    let Some(owner) = index.classifier_header(owner) else {
        return Ok(());
    };
    let owner_flags = index
        .declaration_header(owner.declaration)
        .ok_or(FirFileLoweringFailure::MissingModuleClassifier(
            owner.classifier,
        ))?
        .flags;
    let outer = if owner_flags.has(DeclarationFlags::INNER) {
        let outer = index.enclosing_owner_classifier(owner.declaration).ok_or(
            FirFileLoweringFailure::MissingModuleClassifier(owner.classifier),
        )?;
        Some(outer.classifier)
    } else {
        None
    };
    let parameters = index
        .signature(constructor)
        .ok_or_else(missing)?
        .parameters
        .iter()
        .map(|parameter| crate::types::stored_value_ty(parameter.get()))
        .collect();
    ir.module_constructions.records.insert(
        constructor,
        IrModuleConstructor {
            owner: owner.classifier,
            owner_flags,
            flags: header.flags,
            visibility: header.visibility,
            context_parameter_count: callable.shape.context_parameter_count,
            parameters,
            outer,
            owner_type_parameters: callable_type_parameters(
                super::generics::classifier_type_parameters(index, owner.declaration),
            ),
        },
    );
    Ok(())
}

/// The module declarations a property reference names: its property, and the classifier the
/// reference was written on.
fn referenced_property(
    index: &ResolvedModuleIndex,
    target: &FirPropertyReferenceTarget,
    properties: &mut HashSet<PropertyId>,
    classifiers: &mut HashSet<TypeName>,
) {
    match target {
        FirPropertyReferenceTarget::Module(property) => {
            properties.insert(*property);
        }
        FirPropertyReferenceTarget::SpecializedModule {
            property,
            reflection_owner,
            ..
        } => {
            properties.insert(*property);
            // The classifier the reference was written on may be a subtype of the declaring
            // class, and it may live in another file. Realization names the member on that
            // classifier.
            if let Some(class) = *reflection_owner {
                if index.classifier_declaration(class).is_some() {
                    classifiers.insert(class);
                }
            }
        }
        FirPropertyReferenceTarget::Classifier { .. }
        | FirPropertyReferenceTarget::External { .. }
        | FirPropertyReferenceTarget::Emitted { .. } => {}
    }
}

pub(super) fn publish_referenced(
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
    redeclares_dependency: impl Fn(TypeName) -> bool,
) -> Result<(), FirFileLoweringFailure> {
    let mut callables = HashSet::default();
    let mut properties = HashSet::default();
    let mut classifiers = HashSet::default();
    for expression in &ir.exprs {
        match expression {
            IrExpr::Call {
                callee: call_callee,
                ..
            } if let Callee::Module { target, .. } = &**call_callee => {
                callables.insert(*target);
            }
            IrExpr::Call {
                callee: call_callee,
                ..
            } if let Callee::ModuleWithDefaults {
                target,
                default_provider,
                ..
            } = &**call_callee =>
            {
                callables.insert(*target);
                if let crate::fir::ResolvedFunctionOverrideTarget::Module(default_provider) =
                    default_provider
                {
                    callables.insert(*default_provider);
                }
            }
            // A member call or `super` call a target may realize from the declaration's own facts.
            IrExpr::Call {
                callee: call_callee,
                ..
            } if let Callee::Virtual {
                module_target,
                target,
                ..
            } = &**call_callee =>
            {
                if let Some(target) = module_target {
                    callables.insert(*target);
                }
                match target {
                    Some(
                        crate::ir::IrVirtualTarget::Function(
                            crate::fir::ResolvedFunctionOverrideTarget::Module(callable),
                        )
                        | crate::ir::IrVirtualTarget::DelegatedFunction {
                            overridden: crate::fir::ResolvedFunctionOverrideTarget::Module(callable),
                            ..
                        },
                    ) => {
                        callables.insert(*callable);
                    }
                    Some(
                        crate::ir::IrVirtualTarget::PropertyGetter(
                            crate::fir::ResolvedPropertyOverrideTarget::Module(property),
                        )
                        | crate::ir::IrVirtualTarget::PropertySetter(
                            crate::fir::ResolvedPropertyOverrideTarget::Module(property),
                        )
                        | crate::ir::IrVirtualTarget::DelegatedPropertyGetter {
                            overridden: crate::fir::ResolvedPropertyOverrideTarget::Module(property),
                            ..
                        }
                        | crate::ir::IrVirtualTarget::DelegatedPropertySetter {
                            overridden: crate::fir::ResolvedPropertyOverrideTarget::Module(property),
                            ..
                        },
                    ) => {
                        properties.insert(*property);
                    }
                    _ => {}
                }
            }
            IrExpr::Call {
                callee: call_callee,
                ..
            } if let Callee::Super {
                declaration, kind, ..
            } = &**call_callee =>
            {
                if let Some(crate::fir::ResolvedFunctionOverrideTarget::Module(target)) =
                    declaration
                {
                    callables.insert(*target);
                }
                if let crate::ir::IrSuperCallKind::PropertyGetter(property)
                | crate::ir::IrSuperCallKind::PropertySetter(property) = kind
                {
                    properties.insert(*property);
                }
            }
            IrExpr::Checked(checked_op)
                if let IrCheckedOperation::PropertyRead { target, .. }
                | IrCheckedOperation::PropertyWrite { target, .. } = &**checked_op =>
            {
                properties.insert(*target);
            }
            IrExpr::Checked(checked_op)
                if let IrCheckedOperation::PropertyReference { target, .. } = &**checked_op =>
            {
                referenced_property(index, target, &mut properties, &mut classifiers);
            }
            IrExpr::CallableReference(reference) => {
                match &reference.target {
                    crate::ir::IrCallableReferenceTarget::Module(target) => {
                        callables.insert(*target);
                    }
                    // A function-valued property reference names its property, whose getter
                    // its adapter may splice rather than read.
                    crate::ir::IrCallableReferenceTarget::Property(property) => {
                        referenced_property(
                            index,
                            &property.target,
                            &mut properties,
                            &mut classifiers,
                        );
                    }
                    crate::ir::IrCallableReferenceTarget::Constructor { .. }
                    | crate::ir::IrCallableReferenceTarget::Local { .. }
                    | crate::ir::IrCallableReferenceTarget::External { .. }
                    | crate::ir::IrCallableReferenceTarget::FunctionValueConversion { .. }
                    | crate::ir::IrCallableReferenceTarget::FunctionInvoke
                    | crate::ir::IrCallableReferenceTarget::Classifier { .. } => {}
                }
            }
            IrExpr::SingletonValue { classifier }
                if index.classifier_declaration(*classifier).is_some() =>
            {
                classifiers.insert(*classifier);
            }
            // A generated `hashCode` dispatches on the property's classifier, an interface's
            // through `Object`, wherever in the module it is declared.
            IrExpr::Call {
                callee: call_callee,
                ..
            } if let Callee::Intrinsic {
                operation: crate::ir::IrIntrinsic::GeneratedPropertyHash { ty },
                ..
            } = &**call_callee =>
            {
                if let Some(classifier) = ty.non_null().obj_internal() {
                    if index.classifier_declaration(classifier).is_some() {
                        classifiers.insert(classifier);
                    }
                }
            }
            _ => {}
        }
    }
    for access in ir.module_member_accesses.values() {
        match access {
            crate::ir::IrModuleMemberAccess::Callable { target, .. } => {
                callables.insert(*target);
            }
            crate::ir::IrModuleMemberAccess::Property { target, .. } => {
                properties.insert(*target);
            }
        }
    }
    for class in &ir.classes {
        if let Some(target) = class
            .func_ref
            .as_ref()
            .and_then(|reference| reference.module_target)
        {
            callables.insert(target);
        }
    }
    // An override this file declares, whose calls a target realizes from what it overrides.
    callables.extend(ir.function_overrides.values().flatten().filter_map(|edge| {
        match edge.implementation {
            crate::fir::ResolvedFunctionOverrideTarget::Module(target) => Some(target),
            crate::fir::ResolvedFunctionOverrideTarget::External(_) => None,
        }
    }));
    // A declaration this file's classes override, which a target realizes an override against.
    callables.extend(ir.function_overrides.values().flatten().filter_map(|edge| {
        match edge.overridden {
            crate::fir::ResolvedFunctionOverrideTarget::Module(target) => Some(target),
            crate::fir::ResolvedFunctionOverrideTarget::External(_) => None,
        }
    }));
    // A declaration can need its selected default provider's header even if no body calls it.
    callables.extend(
        ir.checked_callable_functions
            .values()
            .filter_map(
                |&function| match ir.inherited_param_default_provider(function) {
                    Some(crate::fir::ResolvedFunctionOverrideTarget::Module(provider)) => {
                        Some(provider)
                    }
                    _ => None,
                },
            ),
    );
    let dispatch_classifiers: Vec<TypeName> = ir.dispatch_classes.values().copied().collect();
    for classifier in dispatch_classifiers {
        if ir.function_slot_families.contains_key(&classifier) {
            continue;
        }
        let Some(declaration) = index.classifier_declaration(classifier) else {
            continue;
        };
        let Some(families) = index
            .function_slot_families(declaration)
            .filter(|families| !families.is_empty())
        else {
            continue;
        };
        ir.function_slot_families
            .insert(classifier, families.to_vec());
    }
    // A member of a slot a target compares by the header its declaring file realizes.
    callables.extend(
        ir.function_slot_families
            .values()
            .flatten()
            .flat_map(|family| family.slots.iter().flatten())
            .filter_map(|function| match function.target {
                crate::fir::ResolvedFunctionOverrideTarget::Module(target) => Some(target),
                crate::fir::ResolvedFunctionOverrideTarget::External(_) => None,
            }),
    );
    // The same two ends of a property's override.
    properties.extend(ir.property_overrides.values().flatten().flat_map(|edge| {
        [edge.implementation.checked(), Some(edge.overridden)]
            .into_iter()
            .flatten()
            .filter_map(|target| match target {
                crate::fir::ResolvedPropertyOverrideTarget::Module(target) => Some(target),
                crate::fir::ResolvedPropertyOverrideTarget::External(_) => None,
            })
    }));
    // Declaration headers for overrides and delegations of sibling-file superclasses, so JVM bridge
    // inheritance deduplication reads the same internal/boxed facts as the superclass's own file.
    let local_classes: HashSet<TypeName> = ir.classes.iter().map(|class| class.fq_name).collect();
    let mut seen_superclasses = HashSet::default();
    let mut record_sibling_superclass = |superclass: TypeName| {
        let Some(declaration) = index.classifier_declaration(superclass) else {
            return;
        };
        let Some(header) = index.classifier_header(declaration) else {
            return;
        };
        for edge in index.function_overrides(declaration) {
            for target in [edge.implementation, edge.overridden] {
                if let crate::fir::ResolvedFunctionOverrideTarget::Module(callable) = target {
                    callables.insert(callable);
                }
            }
        }
        for edge in index.property_overrides(declaration) {
            for target in [edge.implementation, edge.overridden] {
                if let crate::fir::ResolvedPropertyOverrideTarget::Module(property) = target {
                    properties.insert(property);
                }
            }
        }
        for delegation in &header.interface_delegations {
            for member in &delegation.members {
                match member {
                    crate::fir::ResolvedDelegatedMember::Function(function) => {
                        for overridden in &function.overridden {
                            if let crate::fir::ResolvedFunctionOverrideTarget::Module(callable) =
                                overridden.target
                            {
                                callables.insert(callable);
                            }
                        }
                    }
                    crate::fir::ResolvedDelegatedMember::Property(property) => {
                        for overridden in &property.overridden {
                            if let crate::fir::ResolvedPropertyOverrideTarget::Module(property) =
                                overridden.target
                            {
                                properties.insert(property);
                            }
                        }
                    }
                }
            }
        }
    };
    for class in &ir.classes {
        for &superclass in ir.superclass_chain(class.fq_name) {
            if !local_classes.contains(&superclass) && seen_superclasses.insert(superclass) {
                record_sibling_superclass(superclass);
            }
        }
    }
    // A class this file declares in place of a KLIB dependency's class of its identity exports
    // its members, whose signatures the program links a library's references to.
    for &declaration in ir.checked_classifier_classes.keys() {
        let Some(header) = index
            .classifier_header(declaration)
            .filter(|header| redeclares_dependency(header.classifier))
        else {
            continue;
        };
        classifiers.insert(header.classifier);
        for &member in index.owned_declarations(declaration) {
            match index.declaration_header(member).map(|header| header.kind) {
                Some(crate::fir::DeclarationKind::Property) => {
                    properties.extend(index.property_for_declaration(member));
                }
                Some(crate::fir::DeclarationKind::Function) => {
                    callables.extend(
                        index
                            .callable_for_declaration(member)
                            .map(|callable| callable.id),
                    );
                }
                _ => {}
            }
        }
    }
    for callable in callables {
        publish_callable(index, ir, callable)?;
    }
    for property in properties {
        publish_property(index, ir, property)?;
    }
    for classifier in classifiers {
        publish_classifier(index, ir, classifier)?;
    }
    // Both sides of a module construction: what this file constructs, and what it declares and
    // therefore exports.
    let mut constructors = ir
        .module_constructions
        .selected
        .values()
        .chain(ir.checked_constructor_bodies.keys())
        .copied()
        .collect::<Vec<_>>();
    constructors.sort_unstable_by_key(|constructor| constructor.raw());
    constructors.dedup();
    for constructor in constructors {
        publish_constructor(index, ir, constructor)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_module_constructor_uses_the_realized_owner_and_carriers() {
        use crate::ir::{IrConst, IrTypeParameter};
        use crate::types::{type_name, Ty, TypeVariance, Visibility};

        let mut ir = crate::ir::IrFile::default();
        let declaration = crate::fir::DeclarationId::from_raw(1);
        let source_owner = type_name("sample/ExpectedInner");
        let actual_owner = type_name("sample/ActualInner");
        let source_outer = type_name("sample/ExpectedOuter");
        let actual_outer = type_name("sample/ActualOuter");
        let source_carrier = type_name("sample/Count");
        let value = ir.add_expr(IrExpr::Const(IrConst::Null));
        ir.module_constructions.selected.insert(value, declaration);
        ir.module_constructions.records.insert(
            declaration,
            IrModuleConstructor {
                owner: source_owner,
                owner_flags: Default::default(),
                flags: Default::default(),
                visibility: Visibility::Public,
                context_parameter_count: 0,
                parameters: vec![Ty::obj_name(source_carrier)].into_boxed_slice(),
                outer: Some(source_outer),
                owner_type_parameters: callable_type_parameters(vec![IrTypeParameter {
                    name: "T".into(),
                    semantic_name: "T".into(),
                    bounds: vec![(Ty::obj_name(source_carrier), false)],
                    variance: TypeVariance::Invariant,
                    reified: false,
                    captured_from_enclosing: false,
                    erased_upper_bound: None,
                }]),
            },
        );

        ir.remap_classifier_identities(&crate::fx_hash::HashMap::from_iter([
            (source_owner, actual_owner),
            (source_outer, actual_outer),
            (source_carrier, type_name("kotlin/UInt")),
        ]));

        assert_eq!(ir.module_constructions.selected[&value], declaration);
        let constructor = &ir.module_constructions.records[&declaration];
        assert_eq!(constructor.owner, actual_owner);
        assert_eq!(constructor.outer, Some(actual_outer));
        assert_eq!(&*constructor.parameters, &[Ty::UInt]);
        assert_eq!(
            &*constructor.owner_type_parameters[0].bounds,
            &[(Ty::UInt, false)]
        );
    }

    #[test]
    fn inner_class_member_reference_marks_captured_enclosing_parameters() {
        let only_inner = crate::fir_lower::tests::lower_single_source(
            "class Outer<E> {\n\
                 inner class Inner {\n\
                     fun innerGet(): E? = null\n\
                 }\n\
             }\n\
             fun refInner() = Outer<Int>.Inner::innerGet\n",
            "InnerOnlyCapturedTypeParam",
        );
        let inner_only = only_inner
            .referenced_module_callables
            .values()
            .find(|callable| &*callable.name == "innerGet")
            .expect("Inner::innerGet record");
        assert_eq!(inner_only.owner_type_parameters.len(), 1);
        assert!(inner_only.owner_type_parameters[0].captured_from_enclosing);
        let captured_param = crate::types::TyParamName::new(
            inner_only.owner_type_parameters[0].semantic_name.as_str(),
        );
        assert_eq!(
            only_inner.type_parameter_container(captured_param),
            Ok(None)
        );

        let both = crate::fir_lower::tests::lower_single_source(
            "class Outer<E> {\n\
                 fun outerGet(): E? = null\n\
                 inner class Inner {\n\
                     fun innerGet(): E? = null\n\
                 }\n\
             }\n\
             fun refInner() = Outer<Int>.Inner::innerGet\n\
             fun refOuter() = Outer<Int>::outerGet\n",
            "InnerAndOuterCapturedTypeParam",
        );
        let outer_get = both
            .referenced_module_callables
            .values()
            .find(|callable| &*callable.name == "outerGet")
            .expect("Outer::outerGet record");
        assert!(!outer_get.owner_type_parameters[0].captured_from_enclosing);
        let outer_param = crate::types::TyParamName::new(
            outer_get.owner_type_parameters[0].semantic_name.as_str(),
        );
        assert_eq!(
            both.type_parameter_container(outer_param),
            Ok(Some("Outer".to_owned()))
        );
    }
}
