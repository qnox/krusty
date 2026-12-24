//! The JVM class a lambda realized as a class of its own ([`LambdaMode::Class`]) is written to.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum LambdaClassIdentity {
    /// Source-lambda identity plus the exact specialized implementation when this class realizes a
    /// generated copy. Two copies of one source lambda do not share a class identity.
    Source {
        identity: u32,
        expansion: Option<u32>,
    },
    Synthetic(u32),
}

fn function_owner(ir: &IrFile, function: u32, facade: &str) -> Option<String> {
    let owners = ir.class_method_owners.get(&function);
    let first = owners.and_then(|owners| owners.first()).copied();
    if owners.is_some_and(|owners| owners.iter().any(|owner| Some(*owner) != first)) {
        return None;
    }
    match first {
        Some(class) => Some(ir.classes.get(class as usize)?.fq_name()),
        // Another file's inline function, whose template this file expands, belongs to the class
        // or facade that file declares it in.
        None if ir.foreign_inline_templates.contains(&function) => Some(
            match (
                ir.functions
                    .get(function as usize)?
                    .dispatch_receiver
                    .or_else(|| ir.companion_blocks.foreign_declaring_class(function)),
                ir.foreign_template_facade(function),
            ) {
                (Some(owner), _) | (None, Some(owner)) => {
                    krusty::jvm::names::classfile_internal_name_of(owner).to_owned()
                }
                (None, None) => facade.to_owned(),
            },
        ),
        None => Some(facade.to_owned()),
    }
}

fn semantic_owner(
    ir: &IrFile,
    specialization: &krusty::ir::IrSpecializedFunction,
    facade: &str,
) -> Option<String> {
    use krusty::ir::IrEnclosure;
    let class = match specialization.caller {
        Some(
            IrEnclosure::Function(function)
            | IrEnclosure::DefaultFunction(function)
            | IrEnclosure::VersionWrapper { function, .. }
            | IrEnclosure::Lambda(function),
        ) => {
            return function_owner(ir, function, facade);
        }
        Some(IrEnclosure::PropertyAccessor { property, .. }) => {
            ir.checked_properties.get(&property)?.class
        }
        Some(
            IrEnclosure::Constructor { class, .. }
            | IrEnclosure::DefaultConstructor { class, .. }
            | IrEnclosure::ClassInitializer(class)
            | IrEnclosure::Classifier(class),
        ) => Some(class),
        Some(IrEnclosure::File) | None => None,
    };
    match class {
        Some(class) => Some(ir.classes.get(class as usize)?.fq_name()),
        None => Some(facade.to_owned()),
    }
}

pub(crate) fn class_realized_function_location(
    ir: &IrFile,
    function: u32,
    facade: &str,
    lambda_classes: LambdaClassLookup<'_>,
) -> Option<(String, String)> {
    let method = ir
        .lambda_origins
        .contains_key(&function)
        .then(|| lambda_classes.method(ir, function))
        .flatten()?;
    let implementation = ir.functions.get(function as usize)?;
    let implementation_owner = function_owner(ir, function, facade)?;
    let (owner, _) = class_name(
        ir,
        function,
        &implementation.name,
        &implementation_owner,
        facade,
        lambda_classes,
    );
    Some((owner, method.to_string()))
}

fn class_realized_caller_location(
    ir: &IrFile,
    specialization: &krusty::ir::IrSpecializedFunction,
    facade: &str,
    lambda_classes: LambdaClassLookup<'_>,
) -> Option<(String, String)> {
    let Some(krusty::ir::IrEnclosure::Lambda(function)) = specialization.caller else {
        return None;
    };
    class_realized_function_location(ir, function, facade, lambda_classes)
}

/// Final physical class that owns a specialized closure's caller. A missing semantic enclosure is
/// the recorded file/root case and selects the current facade. A class-mode lambda selects its
/// generated class through the same finalized mode decision as [`specialization_location`].
pub(crate) fn specialization_owner(
    ir: &IrFile,
    specialization: &krusty::ir::IrSpecializedFunction,
    facade: &str,
    lambda_classes: LambdaClassLookup<'_>,
) -> Option<String> {
    if let Some((owner, _)) =
        class_realized_caller_location(ir, specialization, facade, lambda_classes)
    {
        Some(owner)
    } else {
        semantic_owner(ir, specialization, facade)
    }
}

fn semantic_caller_name(
    ir: &IrFile,
    specialization: &krusty::ir::IrSpecializedFunction,
) -> Option<String> {
    let name = match specialization.caller {
        Some(krusty::ir::IrEnclosure::Function(function)) => {
            let realized = ir.functions.get(function as usize)?.name.as_str();
            if ir
                .lifted_names
                .get(&function)
                .is_some_and(|lifted| lifted == realized)
            {
                realized
            } else {
                specialization.caller_source_name.as_str()
            }
        }
        Some(krusty::ir::IrEnclosure::Lambda(function)) => {
            ir.functions.get(function as usize)?.name.as_str()
        }
        Some(
            krusty::ir::IrEnclosure::PropertyAccessor { .. }
            | krusty::ir::IrEnclosure::Constructor { .. },
        ) => "special",
        Some(krusty::ir::IrEnclosure::ClassInitializer(_))
            if specialization.caller_source_name.is_empty() =>
        {
            "special"
        }
        _ => specialization.caller_source_name.as_str(),
    };
    if specialization.caller_is_default
        && matches!(
            specialization.caller,
            Some(krusty::ir::IrEnclosure::Function(_))
        )
    {
        Some(format!("{name}$default"))
    } else if specialization.caller_is_default && specialization.caller.is_none() {
        None
    } else {
        Some(name.to_string())
    }
}

pub(crate) fn specialization_location(
    ir: &IrFile,
    specialization: &krusty::ir::IrSpecializedFunction,
    facade: &str,
    lambda_classes: LambdaClassLookup<'_>,
) -> Option<(String, String)> {
    // A plain lambda realized as a class is only an emit plan, not an IrClass. Its specialized
    // child therefore nests under the generated caller class and its physical `invoke` method.
    // Suspend lowering removes the source lambda origin when it creates a real IrClass, so that
    // already-realized case continues through the ordinary owner/name path below.
    if let Some(location) =
        class_realized_caller_location(ir, specialization, facade, lambda_classes)
    {
        return Some(location);
    }
    Some((
        semantic_owner(ir, specialization, facade)?,
        semantic_caller_name(ir, specialization)?,
    ))
}

pub(crate) fn specialization_ordinal(
    ir: &IrFile,
    implementation: u32,
    facade: &str,
    lambda_classes: LambdaClassLookup<'_>,
) -> Option<u32> {
    let specialization = ir.specialized_functions.get(&implementation)?;
    let location = specialization_location(ir, specialization, facade, lambda_classes)?;
    let mut ordinal = 0u32;
    for function in 0..=implementation {
        let Some(candidate) = ir.specialized_functions.get(&function) else {
            continue;
        };
        let same_stem = match specialization.parent {
            Some(parent) => candidate.parent == Some(parent),
            None => {
                candidate.parent.is_none()
                    && specialization_location(ir, candidate, facade, lambda_classes).as_ref()
                        == Some(&location)
                    && inlined_method(candidate) == inlined_method(specialization)
            }
        };
        if same_stem {
            ordinal = ordinal.saturating_add(1);
        }
    }
    (ordinal != 0).then_some(ordinal)
}

/// Position of a specialized lambda class among the class artifacts created by one inline
/// expansion. Implementation methods use [`specialization_ordinal`] instead: an indy-only lambda
/// still has a method sibling, but it does not consume an anonymous-object/lambda class number.
fn specialized_class_ordinal(
    ir: &IrFile,
    implementation: u32,
    facade: &str,
    lambda_classes: LambdaClassLookup<'_>,
) -> Option<u32> {
    let specialization = ir.specialized_functions.get(&implementation)?;
    let location = specialization_location(ir, specialization, facade, lambda_classes)?;
    if specialization.parent.is_none()
        && ir.specialized_expansion_order.contains_key(&implementation)
        && anonymous_peer(
            ir,
            &location,
            &inlined_method(specialization),
            facade,
            lambda_classes,
        )
    {
        let order = ir
            .specialized_expansion_order
            .get(&implementation)
            .copied()
            .expect("a specialized lambda sharing an anonymous-object expansion records its order");
        return expansion_ordinal(
            ir,
            &location,
            &inlined_method(specialization),
            order,
            facade,
            lambda_classes,
            Some(implementation),
        );
    }
    specialization_ordinal(ir, implementation, facade, lambda_classes)
}

/// The name of the method an expansion inlined, which names the classes it regenerates
/// (`…$$inlined$<method>$N`): the callee's own name, or its `$default` entry when the call left an
/// argument to its default, as kotlinc's `NameGenerator` is keyed by the inlined method.
fn inlined_method(specialization: &krusty::ir::IrSpecializedFunction) -> String {
    if specialization.inline_callee_default_entry {
        format!("{}$default", specialization.inline_callee_source_name)
    } else {
        specialization.inline_callee_source_name.clone()
    }
}

fn anonymous_view(
    specialization: &krusty::ir::IrSpecializedAnonymousClass,
) -> krusty::ir::IrSpecializedFunction {
    krusty::ir::IrSpecializedFunction {
        source: 0,
        caller_declaration: specialization.caller_declaration,
        caller: specialization.caller,
        caller_is_default: specialization.caller_is_default,
        caller_source_name: specialization.caller_source_name.clone(),
        inline_callee: specialization.inline_callee,
        inline_callee_source_name: specialization.inline_callee_source_name.clone(),
        inline_callee_default_entry: specialization.inline_callee_default_entry,
        parent: None,
        consumed_inline_capture: false,
    }
}

/// The class whose code `function`, a method of a call-site copy of an inline declaration's
/// lambda or anonymous object, was copied into: the owner of the function that holds the call.
pub(crate) fn copy_caller_owner(ir: &IrFile, function: u32, facade: &str) -> Option<String> {
    if let Some(specialization) = ir.specialized_functions.get(&function) {
        return semantic_owner(ir, specialization, facade);
    }
    let class = ir
        .classes
        .iter()
        .position(|class| class.methods.contains(&function))?;
    let specialization = ir
        .specialized_anonymous_classes
        .get(&u32::try_from(class).ok()?)?;
    semantic_owner(ir, &anonymous_view(specialization), facade)
}

fn anonymous_peer(
    ir: &IrFile,
    location: &(String, String),
    callee: &str,
    facade: &str,
    lambda_classes: LambdaClassLookup<'_>,
) -> bool {
    ir.specialized_anonymous_classes
        .values()
        .any(|specialization| {
            specialization.parent.is_none()
                && inlined_method(&anonymous_view(specialization)) == callee
                && specialization_location(
                    ir,
                    &anonymous_view(specialization),
                    facade,
                    lambda_classes,
                )
                .as_ref()
                    == Some(location)
        })
}

fn expansion_ordinal(
    ir: &IrFile,
    location: &(String, String),
    callee: &str,
    order: u32,
    facade: &str,
    lambda_classes: LambdaClassLookup<'_>,
    current_lambda_class: Option<u32>,
) -> Option<u32> {
    let mut orders = Vec::new();
    for (function, specialization) in &ir.specialized_functions {
        // A representation pass can consume the source Lambda node after publishing its concrete
        // IrClass. Keep that class in the expansion's shared artifact sequence: asking only whether
        // the now-absent expression would use class strategy would make a later anonymous object
        // reuse its ordinal.
        let materialized = ir.classes.iter().any(|class| {
            class
                .lambda
                .as_ref()
                .is_some_and(|lambda| lambda.invoke == *function)
        });
        if specialization.parent.is_some()
            || (current_lambda_class != Some(*function)
                && !materialized
                && lambda_classes.method(ir, *function).is_none())
            || inlined_method(specialization) != callee
            || specialization_location(ir, specialization, facade, lambda_classes).as_ref()
                != Some(location)
        {
            continue;
        }
        if let Some(order) = ir.specialized_expansion_order.get(function).copied() {
            orders.push(order);
        }
    }
    for specialization in ir.specialized_anonymous_classes.values() {
        if specialization.parent.is_some()
            || inlined_method(&anonymous_view(specialization)) != callee
            || specialization_location(ir, &anonymous_view(specialization), facade, lambda_classes)
                .as_ref()
                != Some(location)
        {
            continue;
        }
        orders.push(specialization.order);
    }
    orders.sort_unstable();
    orders
        .iter()
        .position(|candidate| *candidate == order)
        .map(|position| u32::try_from(position).expect("expansion ordinal fits") + 1)
}

/// JVM class name of a specialized anonymous object, from the same expansion sequence as a
/// specialized lambda of that call.
pub(crate) fn anonymous_class_name(
    ir: &IrFile,
    class: krusty::ir::ClassId,
    facade: &str,
    lambda_classes: LambdaClassLookup<'_>,
) -> Option<String> {
    let specialization = ir.specialized_anonymous_classes.get(&class)?;
    // kotlinc regenerates an object nested in a regenerated object as a class of that copy:
    // `{copy}$N`, numbered after the copy's continuations in construction order.
    if let Some(parent) = specialization.parent {
        let mut siblings = ir
            .specialized_anonymous_classes
            .iter()
            .filter(|(_, sibling)| sibling.parent == Some(parent))
            .map(|(&sibling, record)| (record.order, sibling))
            .collect::<Vec<_>>();
        siblings.sort_unstable();
        let position = siblings.iter().position(|&(_, sibling)| sibling == class)?;
        let continuations = crate::reified_anonymous::copy_continuations(ir, parent).len();
        let ordinal = continuations + position + 1;
        return Some(format!(
            "{}${ordinal}",
            anonymous_class_name(ir, parent, facade, lambda_classes)?
        ));
    }
    let view = anonymous_view(specialization);
    let (owner, caller) = specialization_location(ir, &view, facade, lambda_classes)?;
    let ordinal = expansion_ordinal(
        ir,
        &(owner.clone(), caller.clone()),
        &inlined_method(&view),
        specialization.order,
        facade,
        lambda_classes,
        None,
    )?;
    let mut name = owner;
    if !caller.is_empty() {
        name.push('$');
        name.push_str(&caller);
    }
    name.push_str("$$inlined$");
    name.push_str(&inlined_method(&view));
    name.push('$');
    name.push_str(&ordinal.to_string());
    Some(name)
}

fn specialized_class_name(
    ir: &IrFile,
    implementation: u32,
    owner: &str,
    caller: &str,
    facade: &str,
    lambda_classes: LambdaClassLookup<'_>,
) -> Option<String> {
    let specialization = ir.specialized_functions.get(&implementation)?;
    let ordinal = specialized_class_ordinal(ir, implementation, facade, lambda_classes)?;
    match specialization.parent {
        Some(parent) => Some(format!(
            "{}${ordinal}",
            specialized_class_name(ir, parent, owner, caller, facade, lambda_classes)?
        )),
        None => {
            let mut name = owner.to_owned();
            if !caller.is_empty() {
                name.push('$');
                name.push_str(caller);
            }
            name.push_str("$$inlined$");
            name.push_str(&inlined_method(specialization));
            name.push('$');
            name.push_str(&ordinal.to_string());
            Some(name)
        }
    }
}

/// The class name and identity of the lambda implemented by `impl_fn`, whose implementation
/// method `impl_name` lives on `impl_owner`.
pub(super) fn class_name(
    ir: &IrFile,
    impl_fn: u32,
    impl_name: &str,
    impl_owner: &str,
    facade: &str,
    lambda_classes: LambdaClassLookup<'_>,
) -> (String, LambdaClassIdentity) {
    // Common lowering records the source lambda's stable lexical origin. Consume that edge
    // directly: a source lambda lowered into multiple constructors keeps one name and identity,
    // and no generated method spelling or value table is searched here.
    let origin = ir.lambda_origins.get(&impl_fn);
    // A generated copy is the call-site lambda kotlinc names
    // `{owner}${caller}$$inlined${callee}$N`, not the declaration class with a private suffix.
    let selected = if let Some(specialization) = ir.specialized_functions.get(&impl_fn) {
        let (owner, caller) = specialization_location(ir, specialization, facade, lambda_classes)
            .expect("a specialized lambda retains one physical caller location");
        let name = specialized_class_name(ir, impl_fn, &owner, &caller, facade, lambda_classes)
            .expect("a specialized lambda retains complete expansion provenance");
        let identity = origin.map_or(LambdaClassIdentity::Synthetic(impl_fn), |origin| {
            LambdaClassIdentity::Source {
                identity: origin.identity,
                expansion: Some(impl_fn),
            }
        });
        (name, identity)
    // The source's naming walk names a source lambda's class where it nests, as kotlinc does
    // (`Kt$box$1$1` inside `Kt$box$1`), whether or not its enclosing lambda became a class of its
    // own.
    } else if let Some(name) = crate::local_class_names::lambda_class_name(ir, impl_fn) {
        let identity = origin.map_or(LambdaClassIdentity::Synthetic(impl_fn), |origin| {
            LambdaClassIdentity::Source {
                identity: origin.identity,
                expansion: None,
            }
        });
        (name.render(), identity)
    } else if let Some(origin) = origin {
        let ordinal = origin.ordinal + 1;
        // A class-initialization origin (a property initializer or an init block) has the EMPTY
        // enclosing name — kotlinc emits no function segment there (`C$prop$1`, `C$local$1`,
        // `C$1`), so an empty segment is dropped, never printed as `C$$1`.
        let mut internal = impl_owner.to_owned();
        for segment in [
            Some(origin.enclosing_name.as_str()),
            origin.binding_name.as_deref(),
        ]
        .into_iter()
        .flatten()
        .filter(|segment| !segment.is_empty())
        {
            internal.push('$');
            internal.push_str(segment);
        }
        internal.push('$');
        internal.push_str(&ordinal.to_string());
        (
            internal,
            LambdaClassIdentity::Source {
                identity: origin.identity,
                expansion: None,
            },
        )
    // Backend-synthesized lambdas have no source expression. Their implementation id is already
    // the exact stable identity; its generated name is serialization input only for this JVM
    // artifact boundary.
    } else {
        let (enclosing, index) = impl_name
            .split_once("$lambda$")
            .map(|(head, tail)| (head.to_string(), tail.parse::<u32>().unwrap_or(0)))
            .unwrap_or_else(|| (impl_name.to_owned(), 0));
        (
            format!("{impl_owner}${enclosing}${}", index + 1),
            LambdaClassIdentity::Synthetic(impl_fn),
        )
    };
    selected
}

/// [`class_name`] at a site that is about to emit a new class artifact. A materialized lambda may
/// ask for its own name while nesting a specialized child, so collision advancement belongs only
/// on this creation boundary, not on every name query.
pub(super) fn emitted_class_name(
    ir: &IrFile,
    impl_fn: u32,
    impl_name: &str,
    impl_owner: &str,
    facade: &str,
    lambda_classes: LambdaClassLookup<'_>,
) -> (String, LambdaClassIdentity) {
    let selected = class_name(ir, impl_fn, impl_name, impl_owner, facade, lambda_classes);
    (next_unclaimed_name(ir, selected.0), selected.1)
}

/// A source callable-reference/local-class artifact and a generated class-mode lambda share one
/// JVM ordinal sequence. Common IR retains their independent source identities; this JVM boundary
/// advances the lambda to the first physical name not already claimed by a realized class.
fn next_unclaimed_name(ir: &IrFile, mut candidate: String) -> String {
    while ir.classes.iter().any(|class| class.fq_name() == candidate) {
        candidate = match candidate.rsplit_once('$') {
            Some((prefix, ordinal)) => match ordinal.parse::<u32>() {
                Ok(ordinal) => format!("{prefix}${}", ordinal.saturating_add(1)),
                Err(_) => format!("{candidate}$1"),
            },
            None => format!("{candidate}$1"),
        };
    }
    candidate
}

/// JVM class name of a specialized lambda before a representation pass consumes its source
/// `Lambda` node (notably suspend-lambda lowering). Common IR supplies only semantic expansion
/// provenance; this boundary applies the active lambda strategy and physical owner.
pub(crate) fn specialized_name(
    ir: &IrFile,
    implementation: u32,
    facade: &str,
    lambda_classes: LambdaClassLookup<'_>,
) -> Option<String> {
    ir.specialized_functions.get(&implementation)?;
    let function = ir.functions.get(implementation as usize)?;
    let owner = function_owner(ir, implementation, facade)?;
    Some(
        class_name(
            ir,
            implementation,
            &function.name,
            &owner,
            facade,
            lambda_classes,
        )
        .0,
    )
}
