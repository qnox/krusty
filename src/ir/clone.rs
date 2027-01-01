//! Structural cloning for one common-IR expression DAG.
//!
//! Inline expansion needs a private copy of a retained body. Keeping the arena plumbing here gives
//! every consumer one exhaustive child remapper instead of growing another ad-hoc expression walker.

use super::ClassId;
use crate::enclosing_declarations::EnclosingDeclaration;
use crate::fx_hash::HashMap;

use super::expression_copy::copy_expression_facts;
use super::{ExprId, FunId, IrCheckedArgument, IrCheckedOperation, IrExpr, IrFile, IrFunction};
use crate::types::{ty_subst_keep_unbound, Ty};

/// Clone `root` and every reachable expression, preserving sparse semantic/source facts. Returns
/// the new root and the complete old-to-new identity map.
pub fn clone_expression_dag(ir: &mut IrFile, root: ExprId) -> (ExprId, HashMap<ExprId, ExprId>) {
    let (roots, cloned) = clone_expression_dags(ir, &[root]);
    (roots[0], cloned)
}

/// [`clone_expression_dag`] for several roots that may share expressions: a node reachable from
/// more than one root is copied once, so the copies share it as the originals do.
pub fn clone_expression_dags(
    ir: &mut IrFile,
    roots: &[ExprId],
) -> (Vec<ExprId>, HashMap<ExprId, ExprId>) {
    clone_expression_dags_reusing(ir, roots, &[])
}

/// Clone the wrapping nodes around any original property roots whose copies already exist.
/// The identity map records only newly cloned nodes, so specialization need not repeat on a root
/// it already rewrote.
pub(crate) fn clone_expression_dag_reusing(
    ir: &mut IrFile,
    root: ExprId,
    reused: &[(ExprId, ExprId)],
) -> (ExprId, HashMap<ExprId, ExprId>) {
    let (roots, cloned) = clone_expression_dags_reusing(ir, &[root], reused);
    (roots[0], cloned)
}

fn clone_expression_dags_reusing(
    ir: &mut IrFile,
    roots: &[ExprId],
    reused: &[(ExprId, ExprId)],
) -> (Vec<ExprId>, HashMap<ExprId, ExprId>) {
    fn clone_one(
        ir: &mut IrFile,
        source: ExprId,
        cloned: &mut HashMap<ExprId, ExprId>,
        reused: &HashMap<ExprId, ExprId>,
    ) -> ExprId {
        if let Some(&existing) = reused.get(&source) {
            return existing;
        }
        if let Some(&existing) = cloned.get(&source) {
            return existing;
        }
        let mut children = Vec::new();
        super::for_each_child(&ir.exprs, source, &mut |child| children.push(child));
        for child in children {
            clone_one(ir, child, cloned, reused);
        }
        let mut expression = ir.exprs[source as usize].clone();
        remap_direct_children(&mut expression, |child| {
            reused
                .get(&child)
                .copied()
                .unwrap_or_else(|| cloned[&child])
        });
        let target = ir.add_expr(expression);
        copy_expression_facts(ir, source, target);
        cloned.insert(source, target);
        target
    }

    let reused = reused.iter().copied().collect();
    let mut cloned = HashMap::default();
    let roots = roots
        .iter()
        .map(|&root| clone_one(ir, root, &mut cloned, &reused))
        .collect();
    (roots, cloned)
}

/// Clone `root` as kotlinc's IR `deepCopy` copies a declaration body before lambdas are lowered:
/// every lambda in the copy, indy or spliced at an inline call, is a lambda of its own. Each takes
/// the next identity and the next implementation, class-mode and generated-class ordinals in its
/// own context, and an implementation that is emitted gets a method of its own beside the
/// original's.
pub(crate) fn clone_expression_with_own_lambdas(ir: &mut IrFile, root: ExprId) -> ExprId {
    let (copy, cloned) = clone_expression_dag(ir, root);
    give_copied_lambdas_their_own_identity(ir, &cloned, &mut CopiedLambdas::default());
    copy
}

/// Clone the body of the declaration `original` as the body of a new declaration `declaration`,
/// as kotlinc's `deepCopyWithSymbols` copies it into a function a plugin adds: every lambda in the
/// copy is a lambda of its own, named in the new declaration (`f$copy$1`, not `f$2`). Returns the
/// new root and the complete old-to-new identity map.
pub(crate) fn clone_body_into_declaration(
    ir: &mut IrFile,
    root: ExprId,
    original: &str,
    declaration: &str,
) -> (ExprId, HashMap<ExprId, ExprId>) {
    let (copy, cloned) = clone_expression_dag(ir, root);
    let mut copies = CopiedLambdas {
        declaration: Some((original.to_owned(), declaration.to_owned())),
        ..CopiedLambdas::default()
    };
    give_copied_lambdas_their_own_identity(ir, &cloned, &mut copies);
    (copy, cloned)
}

/// The member of the class that a copied property initializer is written in.
#[derive(Clone, Copy)]
pub(crate) enum InitializerDestination<'a> {
    /// A constructor a plugin adds: the copy's callables are the class initializer's
    /// (`_init_$lambda$0`, `C$1`). `ordinal` is its place among the class's constructors, as
    /// [`super::IrEnclosure::Constructor`] counts them.
    Constructor { class: ClassId, ordinal: u32 },
    /// A function a plugin adds (`write_Self$lambda$0`, `C$write$Self$1`).
    Function {
        function: FunId,
        /// The name the member is declared with, before the target spells its ABI name.
        name: &'a str,
    },
}

/// Clone the initializer of member property `property` into another member of its class. The copy
/// is written there, so its lambdas and references are that member's, not the property's.
pub(crate) fn clone_initializer_into(
    ir: &mut IrFile,
    root: ExprId,
    property: Option<&str>,
    destination: InitializerDestination<'_>,
) -> ExprId {
    let (copy, cloned) = clone_expression_dag(ir, root);
    let mut copies = CopiedLambdas {
        moved: Some(MovedInitializer {
            property: property.map(str::to_owned),
            member: match destination {
                InitializerDestination::Constructor { .. } => None,
                InitializerDestination::Function { name, .. } => Some(name.to_owned()),
            },
            enclosure: match destination {
                InitializerDestination::Constructor { class, ordinal } => {
                    super::IrEnclosure::Constructor { class, ordinal }
                }
                InitializerDestination::Function { function, .. } => {
                    super::IrEnclosure::Function(function)
                }
            },
        }),
        ..CopiedLambdas::default()
    };
    give_copied_lambdas_their_own_identity(ir, &cloned, &mut copies);
    copy
}

/// The property an initializer was copied from, and the function it is now written in (`None` for
/// a constructor).
struct MovedInitializer {
    /// `None` for an `init` block, which no property names.
    property: Option<String>,
    member: Option<String>,
    /// What encloses a class written directly in that member.
    enclosure: super::IrEnclosure,
}

impl MovedInitializer {
    /// The name of the member the initializer is now written in.
    fn member_name(&self) -> Option<&str> {
        self.member.as_deref()
    }

    /// The declarations a copied class is nested in: the added member, then whatever lambdas of
    /// the initializer it is written in. A copy in a constructor is the constructor's own, not a
    /// member initializer's.
    fn retarget_parents(&self, parents: &mut Box<[EnclosingDeclaration]>) {
        let Some(name) = self.member_name() else {
            if let Some(first @ EnclosingDeclaration::MemberInitializer) = parents.first_mut() {
                *first = EnclosingDeclaration::InstanceInitializer;
            }
            return;
        };
        let lambdas = parents
            .iter()
            .skip_while(|parent| **parent != EnclosingDeclaration::Lambda)
            .cloned();
        *parents = std::iter::once(EnclosingDeclaration::Function(name.to_owned()))
            .chain(lambdas)
            .collect();
    }

    /// The declaration path below the class, rewritten from the property's to the member's.
    fn retarget(&self, segments: &[String]) -> Box<[String]> {
        let below = match segments.first() {
            Some(first) if Some(first) == self.property.as_ref() => &segments[1..],
            _ => segments,
        };
        self.member_name()
            .map(str::to_owned)
            .into_iter()
            .chain(below.iter().cloned())
            .collect()
    }
}

/// What one copy has made so far: each original lambda's own copy (a lambda is reached both from
/// its value's inline body and from its implementation's body), the lifting position each copy
/// takes in place of its original's, by sequence, and the class name each copied lambda's class
/// nests its classes under in place of its original's.
#[derive(Default)]
struct CopiedLambdas {
    own: HashMap<FunId, FunId>,
    positions: HashMap<(super::IrLiftingSequence, u32), u32>,
    class_prefixes: Vec<(super::IrLocalClassNameProvenance, Box<[String]>)>,
    /// The name of the declaration the copied body came from and of the one it now belongs to.
    declaration: Option<(String, String)>,
    /// The property initializer this copy moves to another member.
    moved: Option<MovedInitializer>,
}

fn give_copied_lambdas_their_own_identity(
    ir: &mut IrFile,
    cloned: &HashMap<ExprId, ExprId>,
    copies: &mut CopiedLambdas,
) {
    use super::debug_locals::IrDebugLocalProvenance;
    let implementation = |ir: &IrFile, expression: ExprId| match ir.expr(expression) {
        IrExpr::Lambda { impl_fn, .. } => Some(*impl_fn),
        _ => match ir.debug_local_provenance(expression) {
            Some(
                IrDebugLocalProvenance::InlineLambdaReceiver { implementation }
                | IrDebugLocalProvenance::InlineLambdaContextParameter { implementation, .. }
                | IrDebugLocalProvenance::LambdaFrameMarker { implementation, .. },
            ) => Some(implementation),
            _ => None,
        },
    };
    let mut sources = cloned
        .values()
        .filter_map(|&expression| implementation(ir, expression))
        .filter(|function| ir.lambda_origins.contains_key(function))
        .collect::<Vec<_>>();
    // A lambda nested in another is copied with it, after it, wherever the copy reaches it first.
    sources.sort_unstable_by_key(|function| {
        let depth = ir
            .lifted_functions
            .get(function)
            .map_or(0, |(_, site)| site.path.len());
        (depth, ir.lambda_origins[function].identity)
    });
    sources.dedup();
    for source in sources {
        if !copies.own.contains_key(&source) {
            own_lambda(ir, source, copies);
        }
    }
    name_copied_class_sites(ir, cloned, copies);
    let own = &copies.own;
    for &expression in cloned.values() {
        if let IrExpr::Lambda { impl_fn, .. } = &mut ir.exprs[expression as usize] {
            if let Some(&target) = own.get(impl_fn) {
                *impl_fn = target;
            }
            continue;
        }
        let provenance = match ir.debug_local_provenance(expression) {
            Some(IrDebugLocalProvenance::InlineLambdaReceiver { implementation }) => {
                own.get(&implementation).map(|&implementation| {
                    IrDebugLocalProvenance::InlineLambdaReceiver { implementation }
                })
            }
            Some(IrDebugLocalProvenance::InlineLambdaContextParameter {
                implementation,
                parameter,
                depth,
            }) => own.get(&implementation).map(|&implementation| {
                IrDebugLocalProvenance::InlineLambdaContextParameter {
                    implementation,
                    parameter,
                    depth,
                }
            }),
            Some(IrDebugLocalProvenance::LambdaFrameMarker {
                callee,
                implementation,
                depth,
                default_entry,
            }) => own.get(&implementation).map(|&implementation| {
                IrDebugLocalProvenance::LambdaFrameMarker {
                    callee,
                    implementation,
                    depth,
                    default_entry,
                }
            }),
            _ => None,
        };
        if let Some(provenance) = provenance {
            ir.set_debug_local_provenance(expression, provenance);
        }
    }
}

/// A copied suspend lambda or callable reference writes a class of its own, so it takes a
/// position of its own in the class names of the context it is now written in.
fn name_copied_class_sites(
    ir: &mut IrFile,
    cloned: &HashMap<ExprId, ExprId>,
    copies: &CopiedLambdas,
) {
    let mut sites = cloned
        .iter()
        .filter(|(_, target)| ir.callable_reference_provenance.contains_key(target))
        .map(|(&source, &target)| (source, target))
        .collect::<Vec<_>>();
    // Numbered in the order the originals were.
    sites.sort_unstable_by_key(|&(source, target)| {
        (ir.callable_reference_provenance[&target].ordinal, source)
    });
    for (source, target) in sites {
        // A lambda's site and its implementation's origin are one class.
        let lambda = match ir.expr(source) {
            IrExpr::Lambda { impl_fn, .. } => copies
                .own
                .get(impl_fn)
                .and_then(|own| ir.lambda_origins[own].class_provenance.clone()),
            _ => None,
        };
        let provenance = lambda.unwrap_or_else(|| {
            let mut provenance = ir.callable_reference_provenance[&target].clone();
            if let Some(moved) = &copies.moved {
                provenance.segments = moved.retarget(&provenance.segments);
                moved.retarget_parents(&mut provenance.parents);
            }
            if provenance.ordinal.is_some() {
                provenance.ordinal = Some(ir.next_local_class_name_ordinal(
                    provenance.source,
                    provenance.lexical_owner,
                    &provenance.segments,
                ));
            }
            provenance
        });
        ir.callable_reference_provenance.insert(target, provenance);
        // The copy's class is enclosed by the copied lambda it is written in, else by the member
        // the initializer moved to.
        let enclosure = ir.callable_reference_enclosures.get(&target).copied();
        let enclosure = match enclosure {
            Some(super::IrEnclosure::Function(function)) if copies.own.contains_key(&function) => {
                Some(super::IrEnclosure::Function(copies.own[&function]))
            }
            Some(super::IrEnclosure::Lambda(function)) if copies.own.contains_key(&function) => {
                Some(super::IrEnclosure::Lambda(copies.own[&function]))
            }
            _ => copies.moved.as_ref().map(|moved| moved.enclosure),
        };
        if let Some(enclosure) = enclosure {
            ir.callable_reference_enclosures.insert(target, enclosure);
        }
    }
}

/// Record in `copies` a lambda of its own copied from `source`: its body cloned the same way, its
/// implementation facts and class placement copied, and its origin renumbered after every lambda
/// of its context.
fn own_lambda(ir: &mut IrFile, source: FunId, copies: &mut CopiedLambdas) {
    let mut shape = ir.functions[source as usize].clone();
    let body = shape.body.map(|body| clone_expression_dag(ir, body));
    shape.body = body.as_ref().map(|(body, _)| *body);
    let target = clone_class_method(ir, source, shape, &HashMap::default());
    copies.own.insert(source, target);
    for class in ir
        .class_method_owners
        .get(&source)
        .cloned()
        .unwrap_or_default()
    {
        ir.classes[class as usize].methods.push(target);
        ir.note_class_method(class, target);
    }
    let mut origin = ir.lambda_origins[&source].clone();
    origin.deep_copy = true;
    if let Some((original, declaration)) = &copies.declaration {
        for name in [&mut origin.enclosing_name, &mut origin.implementation_name] {
            if name == original {
                name.clone_from(declaration);
            }
        }
    }
    if let Some(moved) = &copies.moved {
        for name in [&mut origin.enclosing_name, &mut origin.implementation_name] {
            let property = name.strip_suffix("$delegate").unwrap_or(name);
            if moved.property.as_deref() == Some(property) || name == "<init>" {
                *name = moved.member_name().unwrap_or("<init>").to_owned();
            }
        }
    }
    let next = |select: &dyn Fn(&super::IrLambdaOrigin) -> Option<u32>| {
        ir.lambda_origins
            .values()
            .filter_map(select)
            .max()
            .map_or(0, |ordinal| ordinal.saturating_add(1))
    };
    let identity = next(&|other| Some(other.identity));
    let implementation_ordinal = next(&|other| {
        (other.lexical_owner == origin.lexical_owner
            && other.implementation_name == origin.implementation_name)
            .then_some(other.implementation_ordinal)
    });
    let ordinal = next(&|other| {
        (other.lexical_owner == origin.lexical_owner
            && other.enclosing_name == origin.enclosing_name
            && other.binding_name == origin.binding_name)
            .then_some(other.ordinal)
    });
    origin.identity = identity;
    origin.implementation_ordinal = implementation_ordinal;
    origin.ordinal = ordinal;
    if let Some(provenance) = origin.class_provenance.as_mut() {
        if let Some(moved) = &copies.moved {
            moved.retarget_parents(&mut provenance.parents);
        }
        // A class nested in a copied lambda's class is nested in the copy's.
        if let Some((old, new)) = copies.class_prefixes.iter().find(|(old, _)| {
            old.source == provenance.source
                && old.lexical_owner == provenance.lexical_owner
                && provenance.segments.starts_with(&old.segments)
        }) {
            provenance.segments = new
                .iter()
                .chain(&provenance.segments[old.segments.len()..])
                .cloned()
                .collect();
        } else if let Some(moved) = &copies.moved {
            provenance.segments = moved.retarget(&provenance.segments);
        } else if let Some((original, declaration)) = &copies.declaration {
            // A lambda of the copied body itself is named in the declaration the body now
            // belongs to.
            if let Some(first) = provenance.segments.first_mut() {
                if first == original {
                    first.clone_from(declaration);
                }
            }
        }
        if let Some(previous) = provenance.ordinal {
            let class_ordinal = ir.next_local_class_name_ordinal(
                provenance.source,
                provenance.lexical_owner,
                &provenance.segments,
            );
            provenance.ordinal = Some(class_ordinal);
            let original = &ir.lambda_origins[&source]
                .class_provenance
                .as_ref()
                .expect("the copy's class provenance is its original's");
            let nested = |segments: &[String], ordinal: u32| {
                segments
                    .iter()
                    .cloned()
                    .chain(std::iter::once(ordinal.to_string()))
                    .collect::<Box<[_]>>()
            };
            copies.class_prefixes.push((
                super::IrLocalClassNameProvenance {
                    segments: nested(&original.segments, previous),
                    ..(*original).clone()
                },
                nested(&provenance.segments, class_ordinal),
            ));
        }
    }
    ir.lambda_origins.insert(target, origin);
    if let Some((sequence, mut site)) = ir.lifted_functions.get(&source).cloned() {
        let mut destination = sequence.clone();
        if let Some(moved) = &copies.moved {
            destination.container = moved.member_name().unwrap_or("<init>").into();
            site.container = destination.container.clone();
            if let Some(&order) = ir.lifting_sequence_source_order.get(&sequence) {
                ir.lifting_sequence_source_order
                    .entry(destination.clone())
                    .or_insert(order);
            }
        }
        for step in site.path.iter_mut() {
            step.position = copied_lifting_position(
                ir,
                (&sequence, &destination),
                step.position,
                copies.moved.as_ref(),
                &mut copies.positions,
            );
        }
        ir.lifted_functions.insert(target, (destination, site));
    }
    if let Some((_, cloned)) = body {
        give_copied_lambdas_their_own_identity(ir, &cloned, copies);
    }
}

/// The position a copy of the callable at `position` in `sequence` takes: a new entry after every
/// other, numbered as the original's, nested in the copy of the lambda the original is nested in.
fn copied_lifting_position(
    ir: &mut IrFile,
    (sequence, destination): (&super::IrLiftingSequence, &super::IrLiftingSequence),
    position: u32,
    moved: Option<&MovedInitializer>,
    positions: &mut HashMap<(super::IrLiftingSequence, u32), u32>,
) -> u32 {
    if let Some(&copied) = positions.get(&(sequence.clone(), position)) {
        return copied;
    }
    let Some(mut entry) = ir
        .lifting_sequences
        .get(sequence)
        .and_then(|entries| entries.get(&position))
        .cloned()
    else {
        return position;
    };
    entry.scope = entry
        .scope
        .map(|scope| copied_lifting_position(ir, (sequence, destination), scope, moved, positions));
    let entries = ir.lifting_sequences.entry(destination.clone()).or_default();
    let copied = entries
        .keys()
        .next_back()
        .map_or(0, |last| last.saturating_add(1));
    entry.order = entries
        .values()
        .map(|other| other.order)
        .max()
        .map_or(0, |order| order.saturating_add(1));
    if let Some(moved) = moved {
        entry.container = Some(moved.enclosure);
        entry.added_member = Some(match moved.member {
            Some(_) => super::AddedMember::Function,
            None => super::AddedMember::Constructor,
        });
    }
    entries.insert(copied, entry);
    positions.insert((sequence.clone(), position), copied);
    copied
}

/// Relocate one operation to a structurally identical expression with remapped direct operands.
/// Source/value facts are copied to the replacement while operation-owned selection facts follow
/// the new operation identity and are retired from the old expression slot.
pub fn relocate_with_operands(
    ir: &mut IrFile,
    source: ExprId,
    map: impl FnMut(ExprId) -> ExprId,
) -> ExprId {
    let mut expression = ir.exprs[source as usize].clone();
    remap_direct_children(&mut expression, map);
    let target = ir.add_expr(expression);
    super::expression_copy::relocate_expression_facts(ir, source, target);
    target
}

/// Give every child edge below `root` its own expression nodes while retaining `root` itself.
///
/// Common IR is a DAG: one operand may deliberately be referenced by several parents. A transform
/// that rewrites descendants in place must first make each USE private, or a rewrite reached through
/// one parent also changes the other parent without putting its prerequisites in scope. Keeping the
/// root identity lets callers preserve function-body and side-table ownership while all mutable
/// descendants become a tree.
#[cfg(test)]
pub(crate) fn make_expression_children_unique(ir: &mut IrFile, root: ExprId) {
    let _ = make_expression_children_unique_tracked(ir, root);
}

/// As [`make_expression_children_unique`], returning every `(source, clone)` identity so backend
/// side tables can copy their exact per-expression contracts instead of inferring them again.
pub fn make_expression_children_unique_tracked(
    ir: &mut IrFile,
    root: ExprId,
) -> Vec<(ExprId, ExprId)> {
    fn clone_use(ir: &mut IrFile, source: ExprId, clones: &mut Vec<(ExprId, ExprId)>) -> ExprId {
        let mut expression = ir.exprs[source as usize].clone();
        remap_direct_children(&mut expression, |child| clone_use(ir, child, clones));
        let target = ir.add_expr(expression);
        copy_expression_facts(ir, source, target);
        clones.push((source, target));
        target
    }

    crate::wide_stack::on_wide_stack(|| {
        let mut clones = Vec::new();
        let mut expression = ir.exprs[root as usize].clone();
        remap_direct_children(&mut expression, |child| clone_use(ir, child, &mut clones));
        ir.exprs[root as usize] = expression;
        clones
    })
}

fn map_option(value: &mut Option<ExprId>, map: &mut impl FnMut(ExprId) -> ExprId) {
    if let Some(value) = value {
        *value = map(*value);
    }
}

fn remap_argument(argument: &mut IrCheckedArgument, map: &mut impl FnMut(ExprId) -> ExprId) {
    match argument {
        IrCheckedArgument::Expression { value, .. } => *value = map(*value),
        IrCheckedArgument::Default { .. } => {}
        IrCheckedArgument::Vararg { elements, .. } => {
            for (value, _) in elements {
                *value = map(*value);
            }
        }
    }
}

/// Rewrite every direct child identity. Exhaustive by design: adding an `IrExpr` shape must update
/// both this function and `for_each_child` before the compiler builds.
pub(crate) fn remap_direct_children(
    expression: &mut IrExpr,
    mut map: impl FnMut(ExprId) -> ExprId,
) {
    match expression {
        IrExpr::Checked(operation) => match &mut **operation {
            IrCheckedOperation::Call {
                dispatch_receiver,
                extension_receiver,
                arguments,
                ..
            } => {
                map_option(dispatch_receiver, &mut map);
                map_option(extension_receiver, &mut map);
                arguments
                    .iter_mut()
                    .for_each(|argument| remap_argument(argument, &mut map));
            }
            IrCheckedOperation::ConstructorDelegation {
                outer_receiver,
                capture_arguments,
                arguments,
                ..
            } => {
                for (value, _) in capture_arguments.iter_mut().flatten() {
                    *value = map(*value);
                }
                map_option(outer_receiver, &mut map);
                arguments
                    .iter_mut()
                    .for_each(|argument| remap_argument(argument, &mut map));
            }
            IrCheckedOperation::BackingFieldRead {
                dispatch_receiver, ..
            }
            | IrCheckedOperation::LateinitFieldRead {
                dispatch_receiver, ..
            } => map_option(dispatch_receiver, &mut map),
            IrCheckedOperation::BackingFieldWrite {
                dispatch_receiver,
                value,
                ..
            } => {
                map_option(dispatch_receiver, &mut map);
                *value = map(*value);
            }
            IrCheckedOperation::PropertyRead {
                dispatch_receiver,
                extension_receiver,
                context_arguments,
                ..
            } => {
                map_option(dispatch_receiver, &mut map);
                map_option(extension_receiver, &mut map);
                context_arguments
                    .iter_mut()
                    .for_each(|value| *value = map(*value));
            }
            IrCheckedOperation::PropertyWrite {
                dispatch_receiver,
                extension_receiver,
                context_arguments,
                value,
                ..
            } => {
                map_option(dispatch_receiver, &mut map);
                map_option(extension_receiver, &mut map);
                context_arguments
                    .iter_mut()
                    .for_each(|value| *value = map(*value));
                *value = map(*value);
            }
            IrCheckedOperation::StaticCStructEntry {
                function,
                reads,
                returned,
                ..
            } => {
                *function = map(*function);
                for receive in reads.iter_mut().flatten() {
                    receive.read = map(receive.read);
                }
                if let Some(returned) = returned {
                    returned.write = map(returned.write);
                }
            }
            IrCheckedOperation::ForeignStructCall {
                pointer,
                arguments,
                argument_writes,
                result_read,
                ..
            } => {
                pointer.iter_mut().for_each(|value| *value = map(*value));
                arguments.iter_mut().for_each(|value| *value = map(*value));
                argument_writes
                    .iter_mut()
                    .flatten()
                    .for_each(|value| *value = map(*value));
                result_read
                    .iter_mut()
                    .for_each(|value| *value = map(*value));
            }
            IrCheckedOperation::IndirectCCall {
                pointer, arguments, ..
            } => {
                *pointer = map(*pointer);
                arguments.iter_mut().for_each(|value| *value = map(*value));
            }
            IrCheckedOperation::ExternalPropertyRead {
                receiver,
                arguments,
                ..
            }
            | IrCheckedOperation::ExternalPropertyWrite {
                receiver,
                arguments,
                ..
            } => {
                map_option(receiver, &mut map);
                arguments.iter_mut().for_each(|value| *value = map(*value));
            }
            IrCheckedOperation::RangeConstruction { start, end, .. } => {
                *start = map(*start);
                *end = map(*end);
            }
            IrCheckedOperation::AtomicField {
                storage, operands, ..
            } => {
                if let crate::ir::IrAtomicFieldStorage::Instance { receiver, .. } = storage {
                    *receiver = map(*receiver);
                }
                operands.iter_mut().for_each(|value| *value = map(*value));
            }
            IrCheckedOperation::FieldDesignation { receiver, .. } => *receiver = map(*receiver),
            IrCheckedOperation::AtomicFieldThrough {
                reference,
                operands,
                ..
            } => {
                *reference = map(*reference);
                operands.iter_mut().for_each(|value| *value = map(*value));
            }
            IrCheckedOperation::AtomicArrayElement {
                array,
                index,
                operands,
                ..
            } => {
                *array = map(*array);
                *index = map(*index);
                operands.iter_mut().for_each(|value| *value = map(*value));
            }
            IrCheckedOperation::RangeLoop {
                source,
                body,
                with_index,
                ..
            } => {
                source.map_operands(&mut map);
                if let Some(index) = with_index {
                    index.declaration = map(index.declaration);
                    index.bindings = map(index.bindings);
                    index.element_copies = map(index.element_copies);
                }
                *body = map(*body);
            }
            IrCheckedOperation::PropertyReference {
                dispatch_receiver,
                extension_receiver,
                context_arguments,
                ..
            } => {
                map_option(dispatch_receiver, &mut map);
                map_option(extension_receiver, &mut map);
                context_arguments
                    .iter_mut()
                    .for_each(|argument| *argument = map(*argument));
            }
        },
        IrExpr::CallableReference(reference) => {
            reference
                .captures
                .iter_mut()
                .for_each(|capture| *capture = map(*capture));
            map_option(&mut reference.bound_receiver, &mut map);
        }
        IrExpr::Block { stmts, value } => {
            stmts.iter_mut().for_each(|value| *value = map(*value));
            map_option(value, &mut map);
        }
        IrExpr::When { branches, .. } => branches.iter_mut().for_each(|(condition, body)| {
            map_option(condition, &mut map);
            *body = map(*body);
        }),
        IrExpr::Return(value) => map_option(value, &mut map),
        IrExpr::BottomValue { producer: arg, .. }
        | IrExpr::TypeOp { arg, .. }
        | IrExpr::NotNullAssert { operand: arg, .. }
        | IrExpr::LateinitCheck { operand: arg, .. }
        | IrExpr::Throw { operand: arg }
        | IrExpr::EnumValueOf { arg, .. }
        | IrExpr::EnumConstant {
            construction: arg, ..
        }
        | IrExpr::EnumEntriesList { values: arg, .. }
        | IrExpr::NoSuchEnumConstant { name: arg, .. }
        | IrExpr::EnumSwitchOrdinal { subject: arg, .. }
        | IrExpr::ReifiedTypeOp { arg, .. }
        | IrExpr::RefGet { holder: arg, .. }
        | IrExpr::NewArray { size: arg, .. }
        | IrExpr::PrimitiveNeg { operand: arg, .. } => *arg = map(*arg),
        IrExpr::StringConcat(values, ..)
        | IrExpr::New { args: values, .. }
        | IrExpr::Vararg {
            elements: values, ..
        } => values.iter_mut().for_each(|value| *value = map(*value)),
        IrExpr::PrimitiveBinOp { lhs, rhs, .. } | IrExpr::Equality { lhs, rhs, .. } => {
            *lhs = map(*lhs);
            *rhs = map(*rhs);
        }
        IrExpr::SetValue { value, .. }
        | IrExpr::SetStatic { value, .. }
        | IrExpr::SetFrameResult { value, .. } => *value = map(*value),
        IrExpr::SetField {
            receiver, value, ..
        }
        | IrExpr::RefSet {
            holder: receiver,
            value,
            ..
        } => {
            *receiver = map(*receiver);
            *value = map(*value);
        }
        IrExpr::PropertyWrite {
            receiver, value, ..
        } => {
            map_option(receiver, &mut map);
            *value = map(*value);
        }
        IrExpr::Variable { init, .. } | IrExpr::RefNew { init, .. } => map_option(init, &mut map),
        IrExpr::EnclosingInstance { receiver, .. }
        | IrExpr::GetField { receiver, .. }
        | IrExpr::LateinitInitialized { receiver, .. } => *receiver = map(*receiver),
        IrExpr::PropertyRead { receiver, .. } => map_option(receiver, &mut map),
        IrExpr::Call {
            args,
            dispatch_receiver,
            ..
        } => {
            map_option(dispatch_receiver, &mut map);
            args.iter_mut().for_each(|value| *value = map(*value));
        }
        IrExpr::MethodCall { receiver, args, .. } => {
            *receiver = map(*receiver);
            args.iter_mut()
                .flatten()
                .for_each(|value| *value = map(*value));
        }
        IrExpr::InvokeFunction { func, args, .. } => {
            *func = map(*func);
            args.iter_mut().for_each(|value| *value = map(*value));
        }
        IrExpr::Lambda {
            captures,
            inline_body,
            ..
        } => {
            captures.iter_mut().for_each(|value| *value = map(*value));
            map_option(inline_body, &mut map);
        }
        IrExpr::While {
            cond, body, update, ..
        } => {
            *cond = map(*cond);
            *body = map(*body);
            map_option(update, &mut map);
        }
        IrExpr::Try {
            body,
            catches,
            finally,
            ..
        } => {
            *body = map(*body);
            catches
                .iter_mut()
                .for_each(|catch| catch.body = map(catch.body));
            map_option(finally, &mut map);
        }
        IrExpr::PluginPlaceholder { exprs, .. } => {
            exprs.iter_mut().for_each(|value| *value = map(*value));
        }
        IrExpr::ReifiedPluginMarkers { call, markers } => {
            *call = map(*call);
            markers
                .iter_mut()
                .for_each(|marker| marker.operand = map(marker.operand));
        }
        IrExpr::KClassLiteral { value, .. } => map_option(value, &mut map),
        IrExpr::EnumEntry { self_receiver, .. } => map_option(self_receiver, &mut map),
        IrExpr::LocalDelegateAccess(access) => {
            access.delegate = map(access.delegate);
            map_option(&mut access.dispatch_receiver, &mut map);
            map_option(&mut access.value, &mut map);
        }
        IrExpr::Const(_)
        | IrExpr::ClassConst { .. }
        | IrExpr::LocalPropertyReference(_)
        | IrExpr::SingletonValue { .. }
        | IrExpr::GetValue(_)
        | IrExpr::ForwardedSuperArgument { .. }
        | IrExpr::GetStatic(_)
        | IrExpr::Break { .. }
        | IrExpr::Continue { .. }
        | IrExpr::ExternalStaticField { .. }
        | IrExpr::ExternalStaticInstance { .. }
        | IrExpr::StaticInstance { .. }
        | IrExpr::EnumValues { .. }
        | IrExpr::EnumSwitchKey { .. }
        | IrExpr::EnumEntries { .. }
        | IrExpr::EnumAllocation { .. }
        | IrExpr::RunClassActivation(_)
        | IrExpr::ReifiedClassMarker { .. }
        | IrExpr::UnitInstance
        | IrExpr::NoResult
        | IrExpr::CurrentContinuation
        | IrExpr::AbsentArgument { .. }
        | IrExpr::InlineFrameMarker => {}
    }
}

/// Copy one lambda implementation and the facts that belong to that implementation.
///
/// This is not a general function clone. Declaration identity stays on `source`: the callable map,
/// the facade slot, and the inline-declaration sets. Target realization tables stay empty so a
/// later backend pass records the copy itself. `specialization` is the expansion that created the
/// copy. Classes that already list `source` are read from [`IrFile::class_method_owners`].
pub(crate) fn clone_function_implementation(
    ir: &mut IrFile,
    source: FunId,
    shape: IrFunction,
    bindings: &HashMap<String, Ty>,
    specialization: super::IrSpecializedFunction,
) -> FunId {
    let owners = ir
        .class_method_owners
        .get(&source)
        .cloned()
        .unwrap_or_default();
    let target = ir.add_fun(shape);
    ir.specialized_functions.insert(
        target,
        super::IrSpecializedFunction {
            source,
            ..specialization
        },
    );
    copy_function_implementation_facts(ir, source, target, bindings);
    for class in owners {
        ir.classes[class as usize].methods.push(target);
        ir.class_method_owners
            .entry(target)
            .or_default()
            .push(class);
    }
    target
}

/// Copy one class method without attaching it to the source class or recording it as a specialized
/// lambda. The caller publishes it on the class copy.
pub(crate) fn clone_class_method(
    ir: &mut IrFile,
    source: FunId,
    shape: IrFunction,
    bindings: &HashMap<String, Ty>,
) -> FunId {
    let target = ir.add_fun(shape);
    copy_function_implementation_facts(ir, source, target, bindings);
    target
}

/// The positions of `parameters` declared as a type variable that `bindings` replace.
fn replaced_type_variable_positions(
    parameters: &[Ty],
    bindings: &HashMap<String, Ty>,
) -> Vec<usize> {
    parameters
        .iter()
        .enumerate()
        .filter(|(_, parameter)| {
            parameter
                .ty_param_name()
                .is_some_and(|name| bindings.contains_key(name))
        })
        .map(|(position, _)| position)
        .collect()
}

fn copy_function_implementation_facts(
    ir: &mut IrFile,
    source: FunId,
    target: FunId,
    bindings: &HashMap<String, Ty>,
) {
    macro_rules! copy_map {
        ($field:ident) => {
            if let Some(value) = ir.$field.get(&source).cloned() {
                ir.$field.insert(target, value);
            }
        };
    }
    macro_rules! copy_set {
        ($field:ident) => {
            if ir.$field.contains(&source) {
                ir.$field.insert(target);
            }
        };
    }

    ir.set_method_visibility(target, ir.method_visibility(source));
    ir.inherit_function_facts(source, target);
    ir.copy_function_position(source, target);
    ir.copy_declared_parameters(source, target);
    copy_map!(lambda_own_params_from);
    if let Some(result) = ir.lambda_inferred_results.get(&source).copied() {
        ir.lambda_inferred_results
            .insert(target, ty_subst_keep_unbound(result, bindings));
    }
    copy_map!(lambda_sam_signature);
    if let Some((parameters, result)) = ir.lambda_sam_signature.get_mut(&target) {
        for parameter in parameters.iter_mut() {
            *parameter = ty_subst_keep_unbound(*parameter, bindings);
        }
        *result = ty_subst_keep_unbound(*result, bindings);
    }
    copy_map!(lifted_functions);
    copy_map!(lifted_names);
    copy_map!(function_annotations);
    copy_map!(function_source_annotations);
    copy_map!(member_semantic_sigs);
    if let Some((parameters, result)) = ir.member_semantic_sigs.get_mut(&target) {
        for parameter in parameters.iter_mut() {
            *parameter = ty_subst_keep_unbound(*parameter, bindings);
        }
        *result = ty_subst_keep_unbound(*result, bindings);
    }
    copy_map!(signatures);
    // A parameter declared as a type variable that these bindings replace is generic in the
    // template; record it before the substitution erases that. How a target signs such a position
    // is the backend's decision.
    let mut positions = ir
        .signatures
        .get(&target)
        .map(|signature| replaced_type_variable_positions(&signature.params, bindings))
        .unwrap_or_default();
    // A suspend member keeps its declared parameters in the semantic table, not a generic one.
    if let Some((parameters, _)) = ir.member_semantic_sigs.get(&source) {
        positions.extend(replaced_type_variable_positions(parameters, bindings));
    }
    // A copy of a specialized copy keeps the positions `inherit_function_facts` carried over.
    if let Some(inherited) = ir
        .function_facts
        .get(target)
        .type_variable_parameters
        .as_ref()
    {
        positions.extend(inherited);
    }
    positions.sort_unstable();
    positions.dedup();
    if !positions.is_empty() {
        ir.function_facts.get_mut(target).type_variable_parameters = Some(positions);
    }
    if let Some(signature) = ir.signatures.get_mut(&target) {
        for parameter in &mut signature.params {
            *parameter = ty_subst_keep_unbound(*parameter, bindings);
        }
        if let Some(result) = signature.ret.as_mut() {
            *result = ty_subst_keep_unbound(*result, bindings);
        }
        for supertype in &mut signature.supers {
            *supertype = ty_subst_keep_unbound(*supertype, bindings);
        }
        for parameter in &mut signature.type_params {
            for (bound, _) in &mut parameter.bounds {
                *bound = ty_subst_keep_unbound(*bound, bindings);
            }
        }
    }
    copy_map!(callable_bound_type_parameters);
    if let Some(parameters) = ir.callable_bound_type_parameters.get_mut(&target) {
        for parameter in parameters {
            for (bound, _) in &mut parameter.bounds {
                *bound = ty_subst_keep_unbound(*bound, bindings);
            }
        }
    }
    copy_map!(suspend_declared_sigs);
    if let Some((parameters, result)) = ir.suspend_declared_sigs.get_mut(&target) {
        for parameter in parameters.iter_mut() {
            *parameter = ty_subst_keep_unbound(*parameter, bindings);
        }
        *result = ty_subst_keep_unbound(*result, bindings);
    }
    copy_map!(value_class_suspend_returns);
    copy_set!(extension_receiver_fns);
    copy_set!(function_typed_parameter_fns);
    copy_set!(operator_fns);
    copy_set!(infix_fns);
    copy_set!(tailrec_fns);
    copy_set!(open_methods);
    copy_set!(must_inline_lambdas);
    copy_set!(synthetic_methods);
    copy_set!(bridge_methods);
    copy_set!(deprecated_methods);
    copy_set!(inline_only_fns);
    copy_set!(unlooped_tailrec);
    if let Some(owner) = ir.class_static_local_functions.get(&source).copied() {
        ir.class_static_local_functions.insert(target, owner);
    }
    copy_set!(serialization_cache_methods);
    if ir.suspend_funs.contains(&source) {
        ir.suspend_funs.push(target);
    }
    ir.copy_lambda_type_parameters(source, target, bindings);
    ir.copy_lambda_class_provenance(source, target);
    // A specialization is another implementation of the same source lambda. Identity, ordinals, and
    // class provenance stay on that source record; [`super::IrSpecializedFunction`] is the generated
    // copy's identity.
    if let Some(origin) = ir.lambda_origins.get(&source).cloned() {
        ir.lambda_origins.insert(target, origin);
    }
    let captures = ir
        .shared_capture_parameters
        .iter()
        .filter(|((function, _), _)| *function == source)
        .map(|((_, ordinal), ty)| (*ordinal, *ty))
        .collect::<Vec<_>>();
    for (ordinal, ty) in captures {
        // A mutable capture keeps the declaration's erased holder ABI across an inline
        // specialization. Its reads and writes specialize, but the one source cell cannot change
        // from `Ref$ObjectRef<T>` to a primitive holder in a call-site copy.
        ir.shared_capture_parameters.insert((target, ordinal), ty);
    }
    // Left on the source. These name the declaration, not one specialized implementation of it:
    // `checked_callable_functions`, `top_level_function_fids`, `public_inline_functions`,
    // `top_level_inline_functions`, `inline_fns`, `foreign_inline_templates`,
    // `function_reference_access_bridges`, `interface_delegation_forwarders`, and
    // `interface_delegation_origins`.
    // JVM realization tables (`jvm_*`, `lambda_sam_jvm_signature`, `lambda_class_names`,
    // `generated_static_facts`, `vc_declared_sigs`, `default_stub_boxed_params`) stay empty so the
    // target pass that owns them records the copy.
}

#[cfg(test)]
mod tests {
    use super::super::test_support::blank_class;
    use super::super::{
        IrEnclosure, IrFile, IrFunction, IrGenericSig, IrSpecializedFunction, IrTypeParameter,
    };
    use super::{clone_expression_dag, clone_function_implementation};
    use crate::types::{Ty, Visibility};

    fn function(name: &str, parameter: Ty) -> IrFunction {
        IrFunction {
            name: name.to_string(),
            params: vec![parameter],
            ret: Ty::obj("kotlin/Any"),
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        }
    }

    fn signature(parameter: Ty) -> IrGenericSig {
        IrGenericSig {
            type_params: vec![IrTypeParameter {
                name: "T".to_string(),
                semantic_name: "T".to_string(),
                erased_upper_bound: crate::ir::erased_upper_bound(&[(
                    Ty::obj("kotlin/Any"),
                    false,
                )]),
                bounds: vec![(Ty::obj("kotlin/Any"), false)],
                variance: Default::default(),
                reified: true,
                captured_from_enclosing: false,
            }],
            params: vec![parameter],
            ret: Some(parameter),
            supers: Vec::new(),
        }
    }

    #[test]
    fn expression_clone_keeps_full_inline_arguments_distinct_from_reified_arguments() {
        let mut ir = IrFile::default();
        let source = ir.add_expr(super::super::IrExpr::UnitInstance);
        let full = vec![("T".to_string(), Ty::String), ("R".to_string(), Ty::Int)];
        let reified = vec![("R".to_string(), Ty::Int)];
        ir.inline_call_type_arguments.insert(source, full.clone());
        ir.reified_call_subst.insert(source, reified.clone());

        let (target, copies) = clone_expression_dag(&mut ir, source);

        assert_eq!(
            copies,
            crate::fx_hash::HashMap::from_iter([(source, target)])
        );
        assert_eq!(ir.inline_call_type_arguments.len(), 2);
        assert_eq!(ir.inline_call_type_arguments.get(&source), Some(&full));
        assert_eq!(ir.inline_call_type_arguments.get(&target), Some(&full));
        assert_eq!(ir.reified_call_subst.len(), 2);
        assert_eq!(ir.reified_call_subst.get(&source), Some(&reified));
        assert_eq!(ir.reified_call_subst.get(&target), Some(&reified));
    }

    #[test]
    fn expression_clone_gives_a_copied_call_its_own_plugin_marker_operands() {
        let mut ir = IrFile::default();
        let operand = ir.add_expr(crate::ir::IrExpr::Const(crate::ir::IrConst::Int(1)));
        let call = ir.add_expr(crate::ir::IrExpr::Const(crate::ir::IrConst::Int(2)));
        let source = ir.add_expr(crate::ir::IrExpr::ReifiedPluginMarkers {
            call,
            markers: vec![crate::ir::IrReifiedPluginMarker {
                type_parameter: 0,
                parameter: "T".to_owned(),
                stubs: &[],
                operand,
            }]
            .into_boxed_slice(),
        });

        let (target, _) = clone_expression_dag(&mut ir, source);

        let crate::ir::IrExpr::ReifiedPluginMarkers {
            call: copied_call,
            markers: copied,
        } = &ir.exprs[target as usize]
        else {
            panic!("the copy is a marker node");
        };
        assert_eq!(copied.len(), 1);
        assert_ne!(copied[0].operand, operand);
        assert_ne!(*copied_call, call);
        let crate::ir::IrExpr::ReifiedPluginMarkers { markers, .. } = &ir.exprs[source as usize]
        else {
            panic!("the original is untouched");
        };
        assert_eq!(markers[0].operand, operand);
    }

    #[test]
    fn expression_clone_keeps_constructor_declaration_types_separate_from_representation() {
        let mut ir = IrFile::default();
        let value = ir.add_expr(super::super::IrExpr::Const(super::super::IrConst::Int(7)));
        let declared = Ty::obj("sample/Money");
        let source = ir.add_expr(super::super::IrExpr::New {
            internal: crate::types::type_name("sample/Holder"),
            args: vec![value],
            ctor_params: Some(vec![Ty::Int]),
            declared_params: Some(vec![declared].into_boxed_slice()),
            ctor_desc: Some("(I)V".into()),
            external_target: None,
            defaults: Box::new([]),
            default_prefix_count: 0,
        });

        let (target, copies) = clone_expression_dag(&mut ir, source);

        let super::super::IrExpr::New {
            args,
            ctor_params,
            ctor_desc,
            ..
        } = ir.expr(target)
        else {
            panic!("a construction copy");
        };
        assert_ne!(source, target);
        assert_eq!(args, &[copies[&value]]);
        assert_eq!(ctor_params.as_deref(), Some([Ty::Int].as_slice()));
        assert_eq!(ctor_desc.as_deref(), Some("(I)V"));
        assert_eq!(
            ir.construction_declared_params(target),
            Some([declared].as_slice())
        );
        let super::super::IrExpr::New {
            declared_params, ..
        } = &mut ir.exprs[target as usize]
        else {
            panic!("a construction copy");
        };
        declared_params.as_mut().expect("the selected declaration")[0] = Ty::String;
        assert_eq!(
            ir.construction_declared_params(source),
            Some([declared].as_slice())
        );
        assert_eq!(
            ir.construction_declared_params(target),
            Some([Ty::String].as_slice())
        );
    }

    #[test]
    fn expression_clone_keeps_the_selected_dependency_edge() {
        // An inlined dependency call keeps both its declaration handle and the per-edge singleton
        // dispatch which distinguishes inherited selections sharing that declaration.
        let mut ir = IrFile::default();
        let receiver = ir.add_expr(super::super::IrExpr::UnitInstance);
        let callee = super::super::Callee::External {
            delegated_forwarder: None,
            target: crate::fir::ExternalCallableId::from_raw(7),
            default_provider: None,
            params: Vec::new(),
            ret: Ty::String,
            substitutions: Vec::new(),
            defaults: Vec::new(),
            extension_receiver_parameter: None,
            operator: None,
        };
        let source = ir.add_expr(super::super::IrExpr::Call {
            callee: Box::new(callee.clone()),
            dispatch_receiver: Some(receiver),
            args: Vec::new(),
        });
        let singleton = crate::types::type_name("demo/Singleton");
        ir.external_singleton_dispatches.insert(source, singleton);

        let (target, copies) = clone_expression_dag(&mut ir, source);

        assert_ne!(source, target);
        let super::super::IrExpr::Call {
            callee: copied,
            dispatch_receiver: Some(copied_receiver),
            args,
        } = ir.expr(target)
        else {
            panic!("the copy of a call is a call");
        };
        assert_eq!(&**copied, &callee);
        assert_eq!(Some(copied_receiver), copies.get(&receiver));
        assert!(args.is_empty());
        assert_eq!(
            ir.external_singleton_dispatches,
            crate::fx_hash::HashMap::from_iter([(source, singleton), (target, singleton)])
        );
    }

    #[test]
    fn clone_function_implementation_copies_facts_and_keeps_the_declaration() {
        let mut ir = IrFile::default();
        let parameter = Ty::ty_param("T", Ty::obj("kotlin/Any"));
        let source = ir.add_fun(function("check", parameter));
        ir.set_method_visibility(source, Visibility::Private);
        ir.function_position_mut(source).decl_line = Some(4);
        ir.inline_fns.insert(source);
        ir.signatures.insert(source, signature(parameter));
        ir.callable_bound_type_parameters.insert(
            source,
            vec![IrTypeParameter {
                name: "C".to_string(),
                semantic_name: "C".to_string(),
                erased_upper_bound: crate::ir::erased_upper_bound(&[(parameter, false)]),
                bounds: vec![(parameter, false)],
                variance: Default::default(),
                reified: false,
                captured_from_enclosing: false,
            }],
        );
        ir.record_lambda_type_parameters(source, vec![signature(parameter).type_params[0].clone()]);
        ir.record_lambda_class_provenance(
            source,
            crate::ir::type_reflection::LambdaClassProvenance::SourceFunction,
        );
        ir.shared_capture_parameters.insert((source, 0), parameter);
        let class = ir.add_class(blank_class("Holder"));
        ir.classes[class as usize].methods.push(source);
        ir.note_class_method(class, source);
        let caller = ir.add_fun(function("box", Ty::obj("kotlin/Int")));
        let specialized = Ty::obj("sample/Token");
        let bindings = crate::fx_hash::HashMap::from_iter([("T".to_string(), specialized)]);

        let first = clone_function_implementation(
            &mut ir,
            source,
            function("check", specialized),
            &bindings,
            IrSpecializedFunction {
                source: caller,
                caller_declaration: crate::fir::DeclarationId::from_raw(7),
                caller: Some(IrEnclosure::Function(caller)),
                caller_is_default: false,
                caller_source_name: "box".to_string(),
                inline_callee: crate::ir::IrInlineCallee::Module(crate::fir::CallableId::from_raw(
                    11,
                )),
                inline_callee_source_name: "defineFunc".to_string(),
                inline_callee_default_entry: false,
                parent: None,
                consumed_inline_capture: false,
            },
        );
        let second = clone_function_implementation(
            &mut ir,
            source,
            function("check", specialized),
            &bindings,
            IrSpecializedFunction {
                source,
                caller_declaration: crate::fir::DeclarationId::from_raw(7),
                caller: Some(IrEnclosure::Function(caller)),
                caller_is_default: false,
                caller_source_name: "box".to_string(),
                inline_callee: crate::ir::IrInlineCallee::Module(crate::fir::CallableId::from_raw(
                    11,
                )),
                inline_callee_source_name: "defineFunc".to_string(),
                inline_callee_default_entry: false,
                parent: None,
                consumed_inline_capture: false,
            },
        );

        assert_ne!(first, source);
        assert_ne!(second, first);
        assert_eq!(ir.functions[source as usize].params, vec![parameter]);
        assert_eq!(ir.functions[first as usize].params, vec![specialized]);
        assert_eq!(ir.shared_capture_parameters[&(first, 0)], parameter);
        assert_eq!(ir.method_visibility(first), Visibility::Private);
        assert_eq!(ir.function_position(first).decl_line, Some(4));
        assert!(ir.inline_fns.contains(&source));
        assert!(!ir.inline_fns.contains(&first));
        assert!(!ir.specialized_functions.contains_key(&source));
        assert_eq!(
            ir.classes[class as usize].methods,
            vec![source, first, second]
        );
        assert_eq!(ir.signatures[&source].params, vec![parameter]);
        assert_eq!(ir.signatures[&source].ret, Some(parameter));
        assert_eq!(ir.signatures[&first].params, vec![specialized]);
        assert_eq!(ir.signatures[&first].ret, Some(specialized));
        assert_eq!(
            ir.callable_bound_type_parameters[&source][0].bounds[0].0,
            parameter
        );
        assert_eq!(
            ir.callable_bound_type_parameters[&first][0].bounds[0].0,
            specialized
        );
        assert_eq!(
            ir.lambda_class_provenance(first),
            Some(crate::ir::type_reflection::LambdaClassProvenance::SourceFunction)
        );
        assert_eq!(ir.lambda_type_parameters(first).len(), 1);
        assert_eq!(
            ir.lambda_type_parameters(first)[0].bounds[0].0,
            Ty::obj("kotlin/Any")
        );
        let recorded = &ir.specialized_functions[&first];
        assert_eq!(recorded.source, source);
        assert_eq!(recorded.caller, Some(IrEnclosure::Function(caller)));
        assert_eq!(
            recorded.inline_callee,
            crate::ir::IrInlineCallee::Module(crate::fir::CallableId::from_raw(11))
        );
        assert_eq!(recorded.inline_callee_source_name, "defineFunc");
        assert_eq!(recorded.parent, None);
        assert_eq!(ir.specialized_functions[&second].parent, None);
        assert_eq!(ir.class_method_owners.get(&first), Some(&vec![class]));
    }
}
