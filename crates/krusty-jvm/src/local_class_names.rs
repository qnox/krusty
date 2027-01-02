//! JVM realization of backend-neutral local-class naming provenance.

use krusty::fx_hash::HashMap;

mod continuations;

pub(crate) use continuations::{
    continuation_class_name, continuation_ordinal, continuation_source_name, name_continuation,
};

use krusty::ir::local_class_names::push_declaration_tail;
use krusty::ir::{
    ClassId, EnclosingDeclaration, IrEnclosure, IrFile, IrLocalClassNameProvenance,
    IrLocalClassOwner, IrModuleSource,
};
use krusty::types::{type_name_nested_child, TypeName};

fn physical_name(
    class: ClassId,
    facade: &impl Fn(IrModuleSource) -> TypeName,
    ir: &IrFile,
    cache: &mut HashMap<ClassId, TypeName>,
) -> TypeName {
    if let Some(name) = cache.get(&class) {
        return *name;
    }
    // An owner declared outside executable code (a top-level or member classifier) already has its
    // physical identity; only local and anonymous classifiers are named from provenance.
    let Some(provenance) = ir.local_class_name_provenance.get(&class) else {
        return ir.classes[class as usize].fq_name;
    };
    let name = provenance_name(provenance, facade, ir, cache);
    cache.insert(class, name);
    name
}

/// The JVM name a naming provenance describes: its lexical owner's physical name (or its source's
/// facade), then its source segments and generated ordinal.
fn provenance_name(
    provenance: &IrLocalClassNameProvenance,
    facade: &impl Fn(IrModuleSource) -> TypeName,
    ir: &IrFile,
    cache: &mut HashMap<ClassId, TypeName>,
) -> TypeName {
    let mut name = match provenance.lexical_owner {
        Some(IrLocalClassOwner::Class(owner)) => physical_name(owner, facade, ir, cache),
        Some(IrLocalClassOwner::External(owner)) => owner,
        None => provenance.source.facade(facade),
    };
    for segment in provenance.segments.iter() {
        name = type_name_nested_child(name, segment);
    }
    if let Some(ordinal) = provenance.ordinal {
        name = type_name_nested_child(name, &ordinal.to_string());
    }
    name
}

/// kotlinc's `fqNameWhenAvailable` of the class a provenance describes: its lexical owner's, then
/// the declarations enclosing it, then its own name (`<no name provided>` for an unnamed one).
/// A companion's static initialization runs in its outer class's `<clinit>`, so kotlinc nests a
/// class declared there under the outer class.
fn declaration_path(
    provenance: &IrLocalClassNameProvenance,
    facade: &impl Fn(IrModuleSource) -> TypeName,
    ir: &IrFile,
) -> String {
    let mut path = match provenance.lexical_owner {
        Some(IrLocalClassOwner::Class(owner)) => match ir.local_class_name_provenance.get(&owner) {
            Some(owner) => declaration_path(owner, facade, ir),
            None => {
                let class = &ir.classes[owner as usize];
                let static_initializer =
                    provenance.parents.first() == Some(&EnclosingDeclaration::StaticInitializer);
                match class.fq_name.nested_owner() {
                    Some(outer)
                        if class.is_companion
                            && static_initializer
                            && !interface_companion_keeps_initializer(ir, outer, owner) =>
                    {
                        qualified_name(outer)
                    }
                    _ => qualified_name(class.fq_name),
                }
            }
        },
        Some(IrLocalClassOwner::External(owner)) => qualified_name(owner),
        None => qualified_name(provenance.source.facade(facade)),
    };
    push_declaration_tail(&mut path, provenance, row_parents(&provenance.parents));
    path
}

/// The declarations a row's qualified name runs through. kotlinc lifts a class written in a member
/// initializer to the class itself before it names the row, so only a constructor's own classes
/// keep `<init>` there.
fn row_parents(parents: &[EnclosingDeclaration]) -> &[EnclosingDeclaration] {
    match parents.split_first() {
        Some((EnclosingDeclaration::MemberInitializer, nested)) => nested,
        _ => parents,
    }
}

fn interface_companion_keeps_initializer(ir: &IrFile, outer: TypeName, companion: ClassId) -> bool {
    ir.class_id_by_name(outer).is_some_and(|id| {
        let outer = &ir.classes[id as usize];
        (outer.is_interface || outer.is_annotation)
            && !crate::companion::outer_runs_source_companion_initializer(ir, outer, companion)
    })
}

/// Record kotlinc's `fqNameWhenAvailable` of `class`, which the backend generates as a direct
/// child of `host` (of the file facade when `None`) under the simple name `segment`.
pub(crate) fn record_generated_child_path(
    ir: &mut IrFile,
    class: TypeName,
    host: Option<TypeName>,
    facade: &str,
    segment: &str,
) {
    let path = format!("{}.{segment}", host_path(ir, host, facade));
    ir.declaration_paths.insert(class, path);
}

/// kotlinc's `fqNameWhenAvailable` of the class a suspend function's continuation class is
/// declared in: `host`'s, or the file facade's when the function has no dispatch receiver.
fn host_path(ir: &IrFile, host: Option<TypeName>, facade: &str) -> String {
    match host {
        Some(host) => ir
            .declaration_paths
            .get(&host)
            .cloned()
            .unwrap_or_else(|| qualified_name(host)),
        None => facade.replace('/', "."),
    }
}

/// The dotted qualified name of a classifier declared outside executable code, as kotlinc's
/// `FqName` spells it.
pub(super) fn qualified_name(name: TypeName) -> String {
    if let Some(owner) = name.nested_owner() {
        if let Some(nested) = name.nested_segment_within(owner) {
            return format!("{}.{nested}", qualified_name(owner));
        }
    }
    match name.parent().filter(|parent| *parent != TypeName::ROOT) {
        Some(parent) => format!("{}.{}", qualified_name(parent), name.segment_ref()),
        None => name.segment(),
    }
}

/// Rename every local classifier to its JVM name and name every source callable reference's
/// class. `facade` names the file facade of a source, which roots a local classifier or reference
/// declared outside any classifier.
pub(crate) fn realize(ir: &mut IrFile, facade: impl Fn(IrModuleSource) -> TypeName) {
    let classes = ir
        .local_class_name_provenance
        .keys()
        .copied()
        .collect::<Vec<_>>();
    let mut physical = HashMap::default();
    let mut paths = HashMap::default();
    for class in classes {
        let name = physical_name(class, &facade, ir, &mut physical);
        paths.insert(
            name,
            declaration_path(&ir.local_class_name_provenance[&class], &facade, ir),
        );
    }
    let references = ir
        .callable_reference_provenance
        .iter()
        .map(|(&expression, provenance)| {
            let name = provenance_name(provenance, &facade, ir, &mut physical);
            paths.insert(name, declaration_path(provenance, &facade, ir));
            (expression, name)
        })
        .collect();
    ir.callable_reference_names = references;
    // A lambda spliced at an inline call writes no class, but its inline-depth marker is spelled
    // after the one it would have been.
    let lambdas = ir
        .lambda_origins
        .iter()
        .filter_map(|(&function, origin)| {
            let provenance = origin.class_provenance.as_ref()?;
            Some((
                function,
                provenance_name(provenance, &facade, ir, &mut physical),
            ))
        })
        .collect::<Vec<_>>();
    ir.lambda_class_names = lambdas.into_iter().collect();
    ir.declaration_paths = paths;
    let identities = physical
        .into_iter()
        .map(|(class, physical)| (ir.classes[class as usize].fq_name, physical))
        .collect();
    ir.remap_classifier_identities(&identities);
}

/// Name the class each lambda would compile to that [`realize`] did not see: a compiler plugin
/// that copies a body after realization gives every lambda in the copy an origin of its own.
pub(crate) fn realize_copied_lambda_class_names(
    ir: &mut IrFile,
    facade: impl Fn(IrModuleSource) -> TypeName,
) {
    let mut physical = HashMap::default();
    let lambdas = ir
        .lambda_origins
        .iter()
        .filter(|(function, _)| !ir.lambda_class_names.contains_key(function))
        .filter_map(|(&function, origin)| {
            let provenance = origin.class_provenance.as_ref()?;
            Some((
                function,
                provenance_name(provenance, &facade, ir, &mut physical),
                declaration_path(provenance, &facade, ir),
            ))
        })
        .collect::<Vec<_>>();
    for (function, name, path) in lambdas {
        ir.lambda_class_names.insert(function, name);
        ir.declaration_paths.insert(name, path);
    }
    let references = ir
        .callable_reference_provenance
        .iter()
        .filter(|(expression, _)| !ir.callable_reference_names.contains_key(expression))
        .map(|(&expression, provenance)| {
            let name = provenance_name(provenance, &facade, ir, &mut physical);
            let path = declaration_path(provenance, &facade, ir);
            (expression, name, path)
        })
        .collect::<Vec<_>>();
    for (expression, name, path) in references {
        ir.callable_reference_names.insert(expression, name);
        ir.declaration_paths.insert(name, path);
    }
}

/// Classes declared in a lifted lambda sort under its lifted declaration name. Lambdas inlined
/// at inline calls (both must-inline/module calls and external inline calls) keep their enclosing
/// declaration even after receiving a lifted name. Their classfile names still use the source
/// lambda's nominal name.
pub(crate) fn realize_lifted_declaration_paths(ir: &mut IrFile) {
    let inline_lambdas = crate::inline_parameters::inlined_lambda_implementations(ir);
    let mut lambda_classes = HashMap::<TypeName, Option<LiftedParent<'_>>>::default();
    for (&function, &class) in &ir.lambda_class_names {
        // A lambda written in a class's instance initializer (`<init>`) is lifted out of kotlinc's
        // `<init>` scope without leaving its lifted name in the path of what it declares. An `object`
        // or `companion object` initializes its properties in `<clinit>`, whose lifted lambdas sort
        // after methods like other lifted declarations.
        let in_instance_initializer = matches!(
            ir.lambda_written_in(function),
            Some(IrEnclosure::ClassInitializer(class_id))
                if !crate::ir_emit::storage_kind::has_static_class_initializer(
                    &ir.classes[class_id as usize]
                )
        );
        let parent = ir
            .lifted_names
            .get(&function)
            .filter(|_| !in_instance_initializer)
            .map(|name| LiftedParent {
                name,
                retains_parent: ir.inline_only_fns.contains(&function)
                    || inline_lambdas.contains(&function),
            });
        lambda_classes
            .entry(class)
            .and_modify(|previous| {
                if *previous != parent {
                    *previous = None;
                }
            })
            .or_insert(parent);
    }
    let mut local_classes = ir
        .local_class_name_provenance
        .iter()
        .map(|(&class, provenance)| {
            let class = &ir.classes[class as usize];
            (class.fq_name, provenance, class.enclosure)
        })
        .collect::<Vec<_>>();
    // A local owner's path is a strict prefix of its member's path. Update the owners before
    // using their paths for nested declarations and callable references.
    local_classes
        .sort_by_key(|(class, _, _)| ir.declaration_paths.get(class).map_or(0, String::len));
    let class_enclosures = ir
        .classes
        .iter()
        .map(|class| (class.fq_name, class.enclosure))
        .collect::<HashMap<_, _>>();
    let references =
        ir.callable_reference_provenance
            .iter()
            .filter_map(|(expression, provenance)| {
                let name = *ir.callable_reference_names.get(expression)?;
                let enclosure = ir
                    .callable_reference_enclosures
                    .get(expression)
                    .copied()
                    .or_else(|| class_enclosures.get(&name).copied().flatten());
                Some((name, provenance, enclosure))
            });
    let mut updated = HashMap::<TypeName, String>::default();
    for (class, provenance, enclosure) in local_classes.into_iter().chain(references) {
        // A lambda lifted to a method has no JVM class of its own; a class-backed or suspend
        // lambda does, and sorts under the lifted declarations enclosing it.
        if lambda_classes.get(&class).is_some_and(Option::is_some) {
            continue;
        }
        let lexical_owner = match provenance.lexical_owner {
            Some(IrLocalClassOwner::Class(owner)) => Some(ir.classes[owner as usize].fq_name),
            Some(IrLocalClassOwner::External(owner)) => Some(owner),
            None => None,
        };
        let in_member_initializer =
            provenance.parents.first() == Some(&EnclosingDeclaration::MemberInitializer);
        let lambdas = std::iter::successors(class.exact_nested_owner(), |owner| {
            owner.exact_nested_owner()
        })
        .take_while(|&owner| Some(owner) != lexical_owner)
        .filter_map(|owner| match lambda_classes.get(&owner).copied() {
            // Lifting a class out of a member initializer takes it out of that initializer's
            // lambdas too, whether they are inlined there or lifted to methods of their own.
            Some(Some(_)) if in_member_initializer => Some(LambdaParent::Elided),
            Some(Some(lifted)) => Some(LambdaParent::Lifted(lifted)),
            Some(None) => Some(if ir.class_id_by_name(owner).is_some() {
                LambdaParent::Class
            } else {
                LambdaParent::Elided
            }),
            // No lambda registered this owner, so it is a scope the class name passes through
            // (a function or property name), not a lambda whose class was inlined away.
            None => None,
        })
        .collect::<Vec<_>>();
        let parents = realized_parents(ir, &provenance.parents, enclosure, lambdas);
        let updated_owner = lexical_owner.and_then(|owner| updated.get(&owner));
        if updated_owner.is_none() && parents.is_none() {
            continue;
        }
        let Some(path) = ir.declaration_paths.get(&class) else {
            continue;
        };
        let mut lexical_tail = String::new();
        push_declaration_tail(
            &mut lexical_tail,
            provenance,
            row_parents(&provenance.parents),
        );
        if let Some(owner) = path.strip_suffix(&lexical_tail) {
            let mut path = updated_owner.map_or_else(|| owner.to_owned(), String::clone);
            push_declaration_tail(
                &mut path,
                provenance,
                row_parents(parents.as_deref().unwrap_or(&provenance.parents)),
            );
            updated.insert(class, path);
        }
    }
    ir.declaration_paths.extend(updated);
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum LambdaParent<'a> {
    Lifted(LiftedParent<'a>),
    Class,
    Elided,
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct LiftedParent<'a> {
    name: &'a str,
    retains_parent: bool,
}

/// The lowered IR function name `kotlinc`'s `ClassCodegen` uses when ordering `InnerClasses`
/// through `declaration_paths`: value-class mangling and `$suspendImpl` apply, whereas `@JvmName`
/// and internal module mangling do not.
pub(super) fn ir_declaration_function_name(ir: &IrFile, function: krusty::ir::FunId) -> &str {
    if matches!(
        crate::module_calls::applied_jvm_name(ir.function_annotations.get(&function)),
        Ok(Some(_))
    ) {
        return ir
            .facts(function)
            .source_name
            .as_deref()
            .unwrap_or_else(|| ir.name_before_part_suffix(function));
    }
    ir.name_before_part_suffix(function)
}

fn realized_enclosing_function_name(
    ir: &IrFile,
    mut enclosure: Option<IrEnclosure>,
) -> (Option<(&str, LiftedParent<'_>)>, bool) {
    while let Some(IrEnclosure::Lambda(function)) = enclosure {
        enclosure = ir.lambda_written_in(function);
    }
    let in_default_wrapper = matches!(enclosure, Some(IrEnclosure::DefaultFunction(_)));
    let Some(IrEnclosure::Function(function) | IrEnclosure::DefaultFunction(function)) = enclosure
    else {
        return (None, in_default_wrapper);
    };
    if let Some((_, site)) = ir.lifted_functions.get(&function) {
        let named = site
            .path
            .last()
            .and_then(|step| step.name.as_deref())
            .zip(ir.lifted_names.get(&function))
            .map(|(written, lifted)| {
                (
                    written,
                    LiftedParent {
                        name: lifted,
                        retains_parent: false,
                    },
                )
            });
        return (named, in_default_wrapper);
    }
    if ir.lambda_origins.contains_key(&function) {
        return (None, in_default_wrapper);
    }
    let named = ir
        .facts(function)
        .source_name
        .as_deref()
        .and_then(|written| {
            let realized = ir_declaration_function_name(ir, function);
            (realized != written || in_default_wrapper).then_some((
                written,
                LiftedParent {
                    name: realized,
                    retains_parent: true,
                },
            ))
        });
    (named, in_default_wrapper)
}

/// A lifted function is an immediate member of its class. An inline lambda keeps its enclosing
/// declaration even after it receives a lifted name. Immediate lambdas whose class was inlined
/// away leave no `<anonymous>` owner in kotlinc's qualified name. Default-argument declarations
/// belong to the `$default` stub rather than the body function, and value-class mangling and
/// `$suspendImpl` apply to enclosing function segments as in kotlinc's lowered IR.
fn realized_parents(
    ir: &IrFile,
    source: &[EnclosingDeclaration],
    enclosure: Option<IrEnclosure>,
    lambdas: Vec<LambdaParent<'_>>,
) -> Option<Vec<EnclosingDeclaration>> {
    let (mut named, mut apply_default_suffix) = realized_enclosing_function_name(ir, enclosure);
    let lambda_count = source
        .iter()
        .filter(|parent| **parent == EnclosingDeclaration::Lambda)
        .count();
    let mut lambdas = (lambda_count == lambdas.len()).then(|| lambdas.into_iter());
    let mut parents = Vec::new();
    let mut changed = false;
    for (position, declaration) in source.iter().enumerate().rev() {
        // A lambda that is a class of its own is `<no name provided>`, and the method its body
        // lowers into (`invokeSuspend`) is a segment below it. The function written around the
        // lambda keeps its own name above it.
        if let (EnclosingDeclaration::Lambda, Some(LambdaParent::Class)) = (
            declaration,
            lambdas.as_ref().and_then(|lambdas| lambdas.clone().next()),
        ) {
            let outer = position.checked_sub(1).and_then(|outer| source.get(outer));
            let method = match (named, outer) {
                (Some((written, method)), Some(EnclosingDeclaration::Function(outer)))
                    if written == outer =>
                {
                    Some(method)
                }
                _ => None,
            };
            if let Some(method) = method {
                named = None;
                lambdas.as_mut().and_then(Iterator::next);
                changed = true;
                parents.push(EnclosingDeclaration::Function(method.name.to_owned()));
                parents.push(EnclosingDeclaration::Function(
                    "<no name provided>".to_owned(),
                ));
                continue;
            }
        }
        let mut matched_elided_lambda = false;
        let parent = match declaration {
            EnclosingDeclaration::Lambda => match lambdas.as_mut().and_then(Iterator::next) {
                Some(LambdaParent::Lifted(lifted)) => Some(lifted),
                Some(LambdaParent::Class) | None => None,
                Some(LambdaParent::Elided) => {
                    matched_elided_lambda = true;
                    None
                }
            },
            EnclosingDeclaration::Function(written) => named
                .take()
                .filter(|(name, _)| *name == written)
                .map(|(_, parent)| parent),
            _ => None,
        };
        if matched_elided_lambda {
            changed = true;
            continue;
        }
        if let Some(parent) = parent {
            changed = true;
            let name = if apply_default_suffix {
                apply_default_suffix = false;
                format!("{}$default", parent.name)
            } else {
                parent.name.to_owned()
            };
            parents.push(EnclosingDeclaration::Function(name));
            if !parent.retains_parent {
                break;
            }
        } else if apply_default_suffix {
            if let EnclosingDeclaration::Function(written) = declaration {
                changed = true;
                apply_default_suffix = false;
                parents.push(EnclosingDeclaration::Function(format!("{written}$default")));
                continue;
            }
            parents.push(declaration.clone());
        } else {
            parents.push(declaration.clone());
        }
    }
    changed.then(|| {
        parents.reverse();
        parents
    })
}

/// The class a source callable reference at `expression` compiles to, as [`realize`] named it.
/// `None` for a reference the naming walk never saw, one lowering synthesized.
pub(crate) fn callable_reference_name(ir: &IrFile, expression: u32) -> Option<TypeName> {
    ir.callable_reference_names.get(&expression).copied()
}

/// The class the source naming walk gave the lambda implemented by `impl_fn`. A pass that rebuilt
/// the enclosing body may have moved the lambda to a fresh node; the name stays with the source
/// literal's own node, and both build the same implementation.
pub(crate) fn lambda_class_name(ir: &IrFile, impl_fn: u32) -> Option<TypeName> {
    let mut names = ir
        .callable_reference_names
        .iter()
        .filter(|(&node, _)| {
            matches!(ir.exprs.get(node as usize), Some(krusty::ir::IrExpr::Lambda { impl_fn: f, .. }) if *f == impl_fn)
        })
        .map(|(_, &name)| name);
    let name = names.next()?;
    names.all(|other| other == name).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::realize_lifted_declaration_paths;
    use krusty::fir::SourceFileId;
    use krusty::ir::{
        Callee, EnclosingDeclaration, IrCallableReference, IrClass, IrEnclosure, IrExpr, IrFile,
        IrFunction, IrLocalClassNameProvenance, IrLocalClassNameRoot, IrLocalClassOwner,
        IrModuleSource,
    };
    use krusty::types::{type_name, InlineParameterModifier, Ty, TypeName};

    fn source_root() -> IrLocalClassNameRoot {
        IrLocalClassNameRoot::Source(IrModuleSource {
            source: krusty::fir::SourceFileId::from_raw(0),
            package: type_name("sample"),
        })
    }

    #[test]
    fn default_argument_callable_reference_rewrites_enclosing_function_to_default_stub() {
        let mut ir = IrFile::default();
        let owner_name = type_name("sample/Owner");
        let default_ref_name = type_name("sample/Owner$f$1");
        let body_ref_name = type_name("sample/Owner$f$fromBody$1");

        let owner = ir.add_class(IrClass::synthetic(owner_name));
        let fid = ir.add_fun(IrFunction {
            name: "f".to_string(),
            params: vec![Ty::obj("java/lang/Object")],
            ret: Ty::Unit,
            body: None,
            is_static: false,
            dispatch_receiver: Some(owner_name),
            param_checks: Vec::new(),
        });
        ir.classes[owner as usize].methods.push(fid);
        let adapter = ir.add_fun(IrFunction {
            name: "helper".to_string(),
            params: Vec::new(),
            ret: Ty::Unit,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });

        let default_expr = ir.add_expr(IrExpr::CallableReference(Box::new(IrCallableReference {
            lifting: None,
            target: krusty::ir::IrCallableReferenceTarget::Local {
                owner: Some(owner_name),
                name: "helper".into(),
                function: adapter,
            },
            adapter,
            captures: Vec::new(),
            bound_receiver: None,
            bound_contexts: 0,
            function_type: Ty::obj("kotlin/jvm/functions/Function0"),
            declaration_parameters: Box::default(),
            declaration_result: Ty::Unit,
            declaration_suspend: false,
            adaptation: None,
            adapter_input_types: Box::default(),
            reflection_owner: None,
            reflective_classifiers: None,
        })));
        let body_expr = ir.add_expr(IrExpr::UnitInstance);

        let provenance = |segments: Vec<String>| IrLocalClassNameProvenance {
            source: source_root(),
            lexical_owner: Some(IrLocalClassOwner::Class(owner)),
            segments: segments.into_boxed_slice(),
            ordinal: Some(1),
            parents: vec![EnclosingDeclaration::Function("f".to_string())].into_boxed_slice(),
        };
        ir.callable_reference_provenance
            .insert(default_expr, provenance(vec!["f".into()]));
        ir.callable_reference_provenance
            .insert(body_expr, provenance(vec!["f".into(), "fromBody".into()]));
        ir.callable_reference_names
            .insert(default_expr, default_ref_name);
        ir.callable_reference_names.insert(body_expr, body_ref_name);
        ir.callable_reference_enclosures
            .insert(default_expr, IrEnclosure::DefaultFunction(fid));
        ir.callable_reference_enclosures
            .insert(body_expr, IrEnclosure::Function(fid));
        ir.declaration_paths.insert(
            default_ref_name,
            "sample.Owner.f.<no name provided>".to_string(),
        );
        ir.declaration_paths.insert(
            body_ref_name,
            "sample.Owner.f.<no name provided>".to_string(),
        );

        realize_lifted_declaration_paths(&mut ir);

        assert_eq!(
            ir.declaration_paths
                .get(&default_ref_name)
                .map(String::as_str),
            Some("sample.Owner.f$default.<no name provided>")
        );
        assert_eq!(
            ir.declaration_paths.get(&body_ref_name).map(String::as_str),
            Some("sample.Owner.f.<no name provided>")
        );
    }

    #[test]
    fn elided_immediate_lambda_drops_anonymous_parent_from_declaration_path() {
        let mut ir = IrFile::default();
        let owner_name = type_name("sample/Holder");
        let local_name = type_name("sample/Holder$2$Local");

        let owner = ir.add_class(IrClass::synthetic(owner_name));
        let mut local_class = IrClass::synthetic(local_name);
        local_class.enclosure = Some(IrEnclosure::Constructor {
            class: owner,
            ordinal: 0,
        });
        let local_id = ir.add_class(local_class);
        // The lambda whose class was inlined away still has its nominal class name registered.
        let lambda = ir.add_fun(IrFunction {
            name: "lambda".to_string(),
            params: Vec::new(),
            ret: Ty::Unit,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        ir.lambda_class_names
            .insert(lambda, type_name("sample/Holder$2"));

        ir.local_class_name_provenance.insert(
            local_id,
            IrLocalClassNameProvenance {
                source: source_root(),
                lexical_owner: Some(IrLocalClassOwner::Class(owner)),
                segments: vec!["2".to_string(), "Local".to_string()].into_boxed_slice(),
                ordinal: None,
                parents: vec![
                    EnclosingDeclaration::InstanceInitializer,
                    EnclosingDeclaration::Lambda,
                ]
                .into_boxed_slice(),
            },
        );
        ir.declaration_paths.insert(
            local_name,
            "sample.Holder.<init>.<anonymous>.Local".to_string(),
        );

        realize_lifted_declaration_paths(&mut ir);

        assert_eq!(
            ir.declaration_paths.get(&local_name).map(String::as_str),
            Some("sample.Holder.<init>.Local")
        );
    }

    #[test]
    fn external_inline_lambdas_retain_enclosing_declaration_while_noinline_lambdas_drop_it() {
        let mut ir = IrFile::default();
        let facade = type_name("demo/MainKt");
        let unit = ir.add_expr(IrExpr::UnitInstance);
        let add_lambda_fn = |ir: &mut IrFile, name: &str| {
            ir.add_fun(IrFunction {
                name: name.to_string(),
                params: Vec::new(),
                ret: Ty::Unit,
                body: Some(unit),
                is_static: true,
                dispatch_receiver: None,
                param_checks: Vec::new(),
            })
        };
        let cross_fn = add_lambda_fn(&mut ir, "cross_impl");
        let noinline_fn = add_lambda_fn(&mut ir, "noinline_impl");
        let cross_lambda = ir.add_expr(IrExpr::Lambda {
            impl_fn: cross_fn,
            arity: 0,
            captures: Vec::new(),
            sam: None,
            inline_body: Some(unit),
        });
        let noinline_lambda = ir.add_expr(IrExpr::Lambda {
            impl_fn: noinline_fn,
            arity: 0,
            captures: Vec::new(),
            sam: None,
            inline_body: Some(unit),
        });
        let callee = add_lambda_fn(&mut ir, "wrap");
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Local {
                function: callee,
                type_arguments: Box::default(),
            }),
            dispatch_receiver: None,
            args: vec![cross_lambda, noinline_lambda],
        });
        ir.inline_call_sites.insert(call);
        ir.call_inline_modifiers.insert(
            call,
            Box::new([
                InlineParameterModifier::Crossinline,
                InlineParameterModifier::Noinline,
            ]),
        );
        let fn_ty = Ty::fun(Vec::new(), Ty::Unit);
        ir.call_declared_params
            .insert(call, Box::new([fn_ty, fn_ty]));

        let cross_class = type_name("demo/MainKt$box$cross$1");
        let noinline_class = type_name("demo/MainKt$box$noinline$1");
        ir.lambda_class_names.insert(cross_fn, cross_class);
        ir.lambda_class_names.insert(noinline_fn, noinline_class);
        ir.lifted_names.insert(cross_fn, "box$lambda$0".to_string());
        ir.lifted_names
            .insert(noinline_fn, "box$lambda$1".to_string());

        let nested_in_cross = type_name("demo/MainKt$box$cross$1$Local");
        let nested_in_noinline = type_name("demo/MainKt$box$noinline$1$Local");
        for (nested_name, initial_path) in [
            (nested_in_cross, "demo.MainKt.box.<anonymous>.Local"),
            (nested_in_noinline, "demo.MainKt.box.<anonymous>.Local"),
        ] {
            let class_id = ir.add_class(IrClass::synthetic(nested_name));
            ir.local_class_name_provenance.insert(
                class_id,
                IrLocalClassNameProvenance {
                    source: IrLocalClassNameRoot::Source(IrModuleSource {
                        source: SourceFileId::from_raw(0),
                        package: type_name("demo"),
                    }),
                    lexical_owner: Some(IrLocalClassOwner::External(facade)),
                    segments: Box::new(["Local".to_string()]),
                    ordinal: None,
                    parents: Box::new([
                        EnclosingDeclaration::Function("box".to_string()),
                        EnclosingDeclaration::Lambda,
                    ]),
                },
            );
            ir.declaration_paths
                .insert(nested_name, initial_path.to_string());
        }

        realize_lifted_declaration_paths(&mut ir);

        assert_eq!(
            ir.declaration_paths[&nested_in_cross],
            "demo.MainKt.box.box$lambda$0.Local"
        );
        assert_eq!(
            ir.declaration_paths[&nested_in_noinline],
            "demo.MainKt.box$lambda$1.Local"
        );
    }

    #[test]
    fn realized_function_names_update_mangled_suspend_impl_default_and_preserve_jvm_name() {
        let mut ir = IrFile::default();
        let owner_name = type_name("sample/Host");
        let owner = ir.add_class(IrClass::synthetic(owner_name));

        let add_fn = |ir: &mut IrFile, realized_name: &str, source_name: &str| {
            let fid = ir.add_fun(IrFunction {
                name: realized_name.to_string(),
                params: Vec::new(),
                ret: Ty::Unit,
                body: None,
                is_static: false,
                dispatch_receiver: Some(owner_name),
                param_checks: Vec::new(),
            });
            ir.facts_mut(fid).source_name = Some(source_name.to_string());
            fid
        };

        let mangled_fn = add_fn(&mut ir, "obj-oo-pyAE", "obj");
        let suspend_impl_fn = add_fn(&mut ir, "f-iN4I1gs$suspendImpl", "f");
        let jvm_named_fn = add_fn(&mut ir, "aaaNamed", "zzzSource");
        ir.function_annotations.insert(
            jvm_named_fn,
            krusty::ir::DeclarationAnnotations::new(vec![krusty::ir::RetainedAnnotation {
                retention: krusty::ir::AnnoRetention::Binary,
                annotation: krusty::ir::AppliedAnnotation {
                    internal: krusty::types::wk::jvm_name(),
                    values: vec![(
                        "name".to_string(),
                        krusty::ir::AnnoValue::Const(krusty::ir::IrConst::String(
                            "aaaNamed".into(),
                        )),
                    )],
                    written_order: None,
                },
                facts: Default::default(),
            }]),
        );
        let defaulted_mangled_fn = add_fn(&mut ir, "wrap-svB_Fmo", "wrap");
        // A lambda implementation records its enclosing callable in `source_name` while its own
        // IR name is `invoke`; it must not replace its enclosing declaration name with `invoke`.
        let lambda_fn = add_fn(&mut ir, "invoke", "outer");
        ir.lambda_origins.insert(
            lambda_fn,
            krusty::ir::IrLambdaOrigin {
                identity: 0,
                lexical_owner: Some(owner_name),
                enclosing_name: "outer".to_string(),
                binding_name: None,
                ordinal: 0,
                implementation_name: "outer".to_string(),
                implementation_ordinal: 0,
                receiver_parameter: None,
                label: None,
                form: krusty::ir::IrLambdaForm::Literal,
                explicit_suspend: false,
                restricted_receiver: false,
                enhanced_result: false,
                result_spelling: Default::default(),
                class_provenance: None,
                deep_copy: false,
            },
        );

        let mangled_obj = type_name("sample/Host$obj$1");
        let suspend_obj = type_name("sample/Host$f$2");
        let jvm_named_obj = type_name("sample/Host$zzzSource$1");
        let default_mangled_ref = type_name("sample/Host$wrap$1");
        let lambda_inner_obj = type_name("sample/Host$outer$1$1");

        for (class_name, segments, parent_fn, enclosure, initial_path) in [
            (
                mangled_obj,
                vec!["obj".to_string()],
                "obj",
                IrEnclosure::Function(mangled_fn),
                "sample.Host.obj.<no name provided>",
            ),
            (
                suspend_obj,
                vec!["f".to_string()],
                "f",
                IrEnclosure::Function(suspend_impl_fn),
                "sample.Host.f.<no name provided>",
            ),
            (
                jvm_named_obj,
                vec!["zzzSource".to_string()],
                "zzzSource",
                IrEnclosure::Function(jvm_named_fn),
                "sample.Host.zzzSource.<no name provided>",
            ),
            (
                lambda_inner_obj,
                vec!["outer".to_string()],
                "outer",
                IrEnclosure::Function(lambda_fn),
                "sample.Host.outer.<no name provided>",
            ),
        ] {
            let mut cls = IrClass::synthetic(class_name);
            cls.enclosure = Some(enclosure);
            let id = ir.add_class(cls);
            ir.local_class_name_provenance.insert(
                id,
                IrLocalClassNameProvenance {
                    source: source_root(),
                    lexical_owner: Some(IrLocalClassOwner::Class(owner)),
                    segments: segments.into_boxed_slice(),
                    ordinal: Some(1),
                    parents: Box::new([EnclosingDeclaration::Function(parent_fn.to_string())]),
                },
            );
            ir.declaration_paths
                .insert(class_name, initial_path.to_string());
        }

        let default_expr = ir.add_expr(IrExpr::UnitInstance);
        ir.callable_reference_provenance.insert(
            default_expr,
            IrLocalClassNameProvenance {
                source: source_root(),
                lexical_owner: Some(IrLocalClassOwner::Class(owner)),
                segments: Box::new(["wrap".to_string()]),
                ordinal: Some(1),
                parents: Box::new([EnclosingDeclaration::Function("wrap".to_string())]),
            },
        );
        ir.callable_reference_names
            .insert(default_expr, default_mangled_ref);
        ir.callable_reference_enclosures.insert(
            default_expr,
            IrEnclosure::DefaultFunction(defaulted_mangled_fn),
        );
        ir.declaration_paths.insert(
            default_mangled_ref,
            "sample.Host.wrap.<no name provided>".to_string(),
        );

        realize_lifted_declaration_paths(&mut ir);

        assert_eq!(
            ir.declaration_paths[&mangled_obj],
            "sample.Host.obj-oo-pyAE.<no name provided>"
        );
        assert_eq!(
            ir.declaration_paths[&suspend_obj],
            "sample.Host.f-iN4I1gs$suspendImpl.<no name provided>"
        );
        assert_eq!(
            ir.declaration_paths[&jvm_named_obj],
            "sample.Host.zzzSource.<no name provided>"
        );
        assert_eq!(
            ir.declaration_paths[&default_mangled_ref],
            "sample.Host.wrap-svB_Fmo$default.<no name provided>"
        );
        assert_eq!(
            ir.declaration_paths[&lambda_inner_obj],
            "sample.Host.outer.<no name provided>"
        );
    }

    #[test]
    fn initializer_lambda_lifted_name_kept_only_for_static_initializers() {
        let mut ir = IrFile::default();
        let make_owner = |ir: &mut IrFile, fq: &str, is_object: bool, is_companion: bool| {
            let name = type_name(fq);
            let mut cls = IrClass::synthetic(name);
            cls.is_object = is_object;
            cls.is_companion = is_companion;
            let id = ir.add_class(cls);
            (id, name)
        };
        let (class_owner, class_name) = make_owner(&mut ir, "sample/Plain", false, false);
        let (object_owner, object_name) = make_owner(&mut ir, "sample/Obj", true, false);
        let host_name = type_name("sample/Host");
        let (companion_owner, companion_name) = {
            let name = host_name.nested_child("Companion");
            let mut cls = IrClass::synthetic(name);
            cls.is_object = true;
            cls.is_companion = true;
            (ir.add_class(cls), name)
        };
        let (anon_owner, anon_name) = make_owner(&mut ir, "sample/Plain$1", true, false);
        ir.classes[anon_owner as usize].is_local_class = true;

        let mut add_case = |owner: u32, owner_fq: TypeName, lambda_name: &str| {
            let lambda_fn = ir.add_fun(IrFunction {
                name: "lambda".to_string(),
                params: Vec::new(),
                ret: Ty::Unit,
                body: None,
                is_static: true,
                dispatch_receiver: None,
                param_checks: Vec::new(),
            });
            let lambda_class = owner_fq.nested_child("p").nested_child("2");
            let obj_name = lambda_class.nested_child("1");
            ir.lambda_class_names.insert(lambda_fn, lambda_class);
            ir.lifted_names.insert(lambda_fn, lambda_name.to_string());
            ir.facts_mut(lambda_fn).written_in = Some(IrEnclosure::ClassInitializer(owner));

            let mut obj_cls = IrClass::synthetic(obj_name);
            obj_cls.enclosure = Some(IrEnclosure::Lambda(lambda_fn));
            let obj_id = ir.add_class(obj_cls);
            ir.local_class_name_provenance.insert(
                obj_id,
                IrLocalClassNameProvenance {
                    source: source_root(),
                    lexical_owner: Some(IrLocalClassOwner::Class(owner)),
                    segments: Box::new(["p".to_string(), "2".to_string(), "1".to_string()]),
                    ordinal: Some(1),
                    parents: Box::new([EnclosingDeclaration::Lambda]),
                },
            );
            let owner_dotted = super::qualified_name(owner_fq);
            ir.declaration_paths.insert(
                obj_name,
                format!("{owner_dotted}.<anonymous>.<no name provided>"),
            );
            obj_name
        };

        let class_obj = add_case(class_owner, class_name, "p$lambda$0");
        let object_obj = add_case(object_owner, object_name, "p$lambda$0");
        let companion_obj = add_case(companion_owner, companion_name, "p$lambda$0");
        let anon_obj = add_case(anon_owner, anon_name, "p$lambda$0");

        realize_lifted_declaration_paths(&mut ir);

        assert_eq!(
            ir.declaration_paths[&class_obj],
            "sample.Plain.<no name provided>"
        );
        assert_eq!(
            ir.declaration_paths[&anon_obj],
            "sample.Plain.1.<no name provided>"
        );
        assert_eq!(
            ir.declaration_paths[&object_obj],
            "sample.Obj.p$lambda$0.<no name provided>"
        );
        assert_eq!(
            ir.declaration_paths[&companion_obj],
            "sample.Host.Companion.p$lambda$0.<no name provided>"
        );
    }
}
