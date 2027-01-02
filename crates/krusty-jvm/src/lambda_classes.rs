//! The class kotlinc writes for a lambda `LambdaMetafactory` cannot build.
//!
//! kotlinc compiles a plain lambda to an `invokedynamic` of `LambdaMetafactory` unless the
//! factory cannot adapt the lambda's signature to `FunctionN.invoke` (`LambdaMetafactoryArguments`,
//! a `TypeAdaptationConstraint.CONFLICT`). The lambda then becomes a class of its own: `final`,
//! extending `Object`, implementing its function type. The lifted lambda function becomes the
//! class's `invoke`, specialized to the lambda's own signature, and an erased bridge implements
//! `FunctionN.invoke` over it. Captured values are the class's final fields, stored by the
//! constructor before `Object()`. The class records what each one captures and where the lambda was
//! lifted from; the emitter spells the fields after every realization pass, since a value-class
//! member's lambda captures its static's carrier (`$arg0`) rather than the instance (`this$0`). A lambda that captures nothing
//! is a singleton read from its `INSTANCE` field.
//!
//! High-arity lambdas also take this path because `FunctionN.invoke(Object[])` needs the packed
//! bridge the realized class writes. The adaptation conflicts are kotlinc's, computed once per slot
//! for both kinds of lambda: a `Nothing`/`Nothing?` slot (or, before language level 2.4, inferred
//! result), which maps to `Void` and has no adaptee at all; a value class whose declared underlying
//! type is neither nullable nor primitive (the factory cannot box it); a value class the interface
//! slot itself declares (the factory knows nothing of the mangled method it implies); and slots
//! whose constraints from the overridden declarations disagree.
//!
//! A SAM-converted lambda follows the same rule against its interface method: the class then
//! implements that interface, declares the interface's own type parameters, holds the body under
//! the method's instantiated (value-class mangled) name, and bridges the declared slot to it.
//! A lambda written inside an `inline` function is a class whatever its signature (see
//! `inline_scope`); a caller that inlines the function constructs that declaring class.
//! A default argument of an `inline` function is a class even when the factory could adapt it:
//! the non-inline `$default` stub materializes that lambda, and kotlinc writes `FileKt$f$1`
//! rather than an `invokedynamic`. The class is realized
//! before the lambda gets a lifted name, since kotlinc numbers only the lambdas it lifts, and
//! before the value-class pass, which erases `invoke` and completes its bridge. A specialization
//! that consumed an inline-lambda capture is still constructed afresh when capture transfer leaves
//! it fieldless: the expansion created that closure value rather than reading a declaration
//! singleton.

#[cfg(test)]
mod constructor_prefix_tests;
#[cfg(test)]
mod inline_argument_tests;

mod factory_adaptation;
mod inline_scope;
mod plugin_copies;
pub(crate) use plugin_copies::{LambdaRealization, LambdaTarget};

/// The declaration implementation at the root of a chain of call-site specializations.
pub(super) fn specialization_source(ir: &IrFile, mut function: FunId) -> FunId {
    let mut seen = krusty::fx_hash::HashSet::default();
    while let Some(copy) = ir.specialized_functions.get(&function) {
        assert!(
            seen.insert(function),
            "a specialized callable has acyclic source provenance"
        );
        function = copy.source;
    }
    function
}

/// The retained inline declaration template whose expansion created `function`.
pub(super) fn specialization_template(ir: &IrFile, function: FunId) -> Option<FunId> {
    let specialization = ir.specialized_functions.get(&function)?;
    // A dependency template is not a declaration of this compilation, so it retains none.
    let krusty::ir::IrInlineCallee::Module(callee) = specialization.inline_callee else {
        return None;
    };
    ir.checked_callable_functions.get(&callee).copied()
}

use krusty::ir::{
    ClassId, ExprId, FunId, IrCtorArg, IrExpr, IrField, IrFile, IrParameterRole, IrTypeOp,
};
use krusty::types::{Ty, TyKind, TypeName};

/// One realized lambda-literal value site (`ExternalStaticInstance` or `New`) that replaced an
/// `IrExpr::Lambda { sam: None }` node, plus the `invoke` method of the class it instantiates
/// when the lambda compiled to its own class.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RealizedLambdaLiteralSite {
    pub(crate) node: ExprId,
    pub(crate) class_invoke: Option<FunId>,
}

/// Exact implementation identities retained across closure-class realization. Reification may
/// normalize these bodies, but not unrelated member methods capturing the same generic parameter.
#[derive(Default)]
pub(crate) struct LambdaMethods {
    functions: krusty::fx_hash::HashSet<FunId>,
    realized_literal_sites: Vec<RealizedLambdaLiteralSite>,
}

/// Compiler adapters omit their source method signature, except a realized SAM callable
/// reference whose checked method captures the enclosing declaration's generic result.
pub(super) fn erases_adapter_signature(ir: &IrFile, function: FunId) -> bool {
    ir.lambda_class_provenance(function)
        == Some(krusty::ir::type_reflection::LambdaClassProvenance::SynthesizedAdapter)
        && !ir.class_method_owners.get(&function).is_some_and(|owners| {
            owners.iter().any(|&owner| {
                ir.classes[owner as usize]
                    .lambda
                    .as_ref()
                    .is_some_and(|lambda| lambda.invoke == function && lambda.sam_reference)
            })
        })
}

/// The semantic roles a realized class has besides the lambda's implementation.
#[derive(Clone, Default)]
struct ClassRole {
    /// The lambda is, or is nested in, an inline function's default argument.
    default: Option<InlineDefaultClassContext>,
    /// The inline function whose body declares the lambda.
    scope: Option<inline_scope::InlineScope>,
    /// The source form of a `-Xlambdas=class` Kotlin lambda.
    lambda_origin: Option<krusty::ir::IrLambdaOrigin>,
    /// The functional interface a SAM-converted lambda implements in place of `FunctionN`.
    sam: Option<Box<krusty::ir::IrSamTarget>>,
    /// A checked callable-reference adapter implements the SAM directly in explicit class mode.
    sam_reference: bool,
    /// `-Xlambdas=class` is the strategy: a function type wider than `Function22` then still
    /// extends `kotlin.jvm.internal.Lambda`, which `indy` leaves to a plain `Object` subclass.
    class_lambdas: bool,
}

/// Whether a source lambda class extends `kotlin.jvm.internal.Lambda`. kotlinc's lambda for a
/// function type wider than `Function22` (a `FunctionN`) extends `Object` instead, except under
/// an explicit `-Xlambdas=class`; a SAM-converted lambda always extends `Object`.
fn extends_kotlin_lambda(
    has_source_origin: bool,
    is_sam: bool,
    arity: usize,
    class_lambdas: bool,
) -> bool {
    !is_sam && (class_lambdas || (has_source_origin && !krusty::jvm::names::uses_function_n(arity)))
}

#[derive(Clone, Copy)]
struct InlineDefaultClassContext {
    /// The inline declaration whose default lambda is the root of this class tree.
    root_owner: FunId,
    /// The direct default lambda records the `$default` owner; descendants instead enclose their
    /// immediately surrounding realized lambda's `invoke` method.
    direct_owner: Option<FunId>,
    parent_lambda: Option<FunId>,
}

/// Every lambda class that belongs to an inline default's materialized class tree.
///
/// The relation comes from exact lifting identities. Source spellings and generated JVM names are
/// deliberately absent: a candidate belongs to the tree when the direct default lambda's lifting
/// path is a prefix of its path, and its nearest lambda prefix is its enclosing class.
fn inline_default_class_contexts(
    ir: &IrFile,
    lambdas: &[FunId],
) -> krusty::fx_hash::HashMap<FunId, InlineDefaultClassContext> {
    let direct = lambdas
        .iter()
        .filter_map(|&lambda| inline_default_owner(ir, lambda).map(|owner| (lambda, owner)))
        .collect::<krusty::fx_hash::HashMap<_, _>>();
    let paths = lambdas
        .iter()
        .filter_map(|&lambda| {
            let (sequence, site) = ir.lifted_functions.get(&lambda)?;
            Some((
                lambda,
                sequence.clone(),
                site.path
                    .iter()
                    .map(|step| step.position)
                    .collect::<Vec<_>>(),
            ))
        })
        .collect::<Vec<_>>();
    let mut contexts = direct
        .iter()
        .map(|(&lambda, &owner)| {
            (
                lambda,
                InlineDefaultClassContext {
                    root_owner: owner,
                    direct_owner: Some(owner),
                    parent_lambda: None,
                },
            )
        })
        .collect::<krusty::fx_hash::HashMap<_, _>>();
    for (lambda, sequence, path) in &paths {
        let root =
            paths
                .iter()
                .filter_map(|(candidate, candidate_sequence, candidate_path)| {
                    let owner = direct.get(candidate)?;
                    (candidate_sequence == sequence && path.starts_with(candidate_path))
                        .then_some((*candidate, *owner, candidate_path.len()))
                })
                .max_by_key(|(_, _, depth)| *depth);
        let Some((root_lambda, root_owner, root_depth)) = root else {
            continue;
        };
        if *lambda == root_lambda {
            continue;
        }
        let parent_lambda = paths
            .iter()
            .filter(|(candidate, candidate_sequence, candidate_path)| {
                candidate_sequence == sequence
                    && *candidate != *lambda
                    && candidate_path.len() >= root_depth
                    && candidate_path.len() < path.len()
                    && path.starts_with(candidate_path)
            })
            .max_by_key(|(_, _, candidate_path)| candidate_path.len())
            .map(|(candidate, _, _)| *candidate);
        contexts.insert(
            *lambda,
            InlineDefaultClassContext {
                root_owner,
                direct_owner: None,
                parent_lambda,
            },
        );
    }
    contexts
}

/// Whether a lambda class written in the inline function `owner` names one of its reified
/// parameters in its function type, so the class's own type must be specialized for each call.
fn type_requires_reification(ir: &IrFile, owner: FunId, function_type: Ty) -> bool {
    let reified = ir
        .signatures
        .get(&owner)
        .into_iter()
        .flat_map(|signature| &signature.type_params)
        .filter(|parameter| parameter.reified)
        .map(|parameter| parameter.semantic_name.clone())
        .collect::<Vec<_>>();
    krusty::types::ty_mentions_param(function_type, &reified)
}

/// Whether the lambda value `node` is a class written with kotlinc's reification marker. Once the
/// lambda is realized, its node's type is its class, which keeps the answer.
fn node_requires_reification(ir: &IrFile, owner: FunId, node: ExprId) -> bool {
    let Some(function_type) = ir.logical_type(node) else {
        return false;
    };
    type_requires_reification(ir, owner, function_type)
        || function_type
            .nominal_classifier()
            .and_then(|class| ir.class_id_by_name(class))
            .and_then(|class| ir.classes[class as usize].lambda.as_ref())
            .is_some_and(|lambda| lambda.requires_reification)
}

/// Whether the body of `fid` builds a lambda class that requires reification, at any depth. kotlinc
/// marks the class that constructs such a lambda in the same way: it is the class a call site
/// regenerates, and its declaration must not be constructed unspecialized.
fn builds_reifying_lambda(
    ir: &IrFile,
    owner: FunId,
    fid: FunId,
    seen: &mut krusty::fx_hash::HashSet<FunId>,
) -> bool {
    let Some(body) = ir.functions[fid as usize].body else {
        return false;
    };
    if !seen.insert(fid) {
        return false;
    }
    let mut pending = vec![body];
    let mut visited = krusty::fx_hash::HashSet::default();
    while let Some(expression) = pending.pop() {
        if !visited.insert(expression) {
            continue;
        }
        if let IrExpr::Lambda {
            impl_fn,
            captures,
            inline_body,
            ..
        } = &ir.exprs[expression as usize]
        {
            // A lambda an inline call splices is no class, so its type marks nothing; the lambdas
            // its body builds still do.
            if (node_requires_reification(ir, owner, expression)
                && !inline_call_argument(ir, expression))
                || builds_reifying_lambda(ir, owner, *impl_fn, seen)
            {
                return true;
            }
            // An inline call's spliced lambda keeps a copy of its body, which is where the
            // lambdas it builds are found once the call has consumed the implementation.
            pending.extend(captures.iter().copied().chain(*inline_body));
        } else {
            if constructs_reifying_class(ir, expression) {
                return true;
            }
            krusty::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
        }
    }
    false
}

/// Whether `expression` constructs, or loads the instance of, a lambda class, a suspend lambda
/// class included, that is already realized and requires reification.
fn constructs_reifying_class(ir: &IrFile, expression: ExprId) -> bool {
    let class = match &ir.exprs[expression as usize] {
        IrExpr::New { internal, .. } => ir.class_id_by_name(*internal),
        IrExpr::StaticInstance { ty, .. } => Some(*ty),
        IrExpr::SingletonValue { classifier } => ir.class_id_by_name(*classifier),
        IrExpr::ExternalStaticInstance { ty, .. } => ir.class_id_by_name(*ty),
        _ => None,
    };
    // A suspend lambda class has no lambda payload: its mark is its membership in the reified
    // declarations.
    class.is_some_and(|class| {
        ir.classes[class as usize]
            .lambda
            .as_ref()
            .is_some_and(|lambda| lambda.requires_reification)
            || ir.reified_anonymous_declarations.contains(&class)
    })
}

/// Whether the class of the suspend lambda `fid`, written in an inline function, is constructed
/// behind kotlinc's reification marker: its own function type, or a lambda its body builds, names
/// one of the inline function's reified parameters.
pub(super) fn suspend_site_requires_reification(ir: &IrFile, fid: FunId, site: &Site) -> bool {
    // Only a file that declares a reified parameter has a class to mark.
    if !ir.signatures.values().any(|signature| {
        signature
            .type_params
            .iter()
            .any(|parameter| parameter.reified)
    }) {
        return false;
    }
    let scopes = inline_scope::InlineScopes::new(ir);
    let Some(scope) = scopes.inline_scope(ir, fid).filter(|scope| !scope.foreign) else {
        krusty::trace_compiler!("suspend", "suspend lambda fid={fid}: no inline scope");
        return false;
    };
    let own = type_requires_reification(ir, scope.owner, site.function_type);
    let nested = builds_reifying_lambda(ir, scope.owner, fid, &mut Default::default());
    krusty::trace_compiler!(
        "suspend",
        "suspend lambda fid={fid} owner={} own={own} nested={nested}",
        scope.owner
    );
    own || nested
}

impl LambdaMethods {
    fn extend(&mut self, other: LambdaMethods) {
        self.functions.extend(other.functions);
        self.realized_literal_sites
            .extend(other.realized_literal_sites);
    }

    fn collect(ir: &IrFile) -> Self {
        let mut functions = ir
            .lambda_origins
            .keys()
            .copied()
            .collect::<krusty::fx_hash::HashSet<_>>();
        functions.extend(ir.runtime_reified_lambda_implementations.iter().copied());
        let enclosing_lambdas = functions
            .iter()
            .filter_map(|function| {
                let (sequence, site) = ir.lifted_functions.get(function)?;
                Some((sequence.clone(), site.path.last()?.position))
            })
            .collect::<krusty::fx_hash::HashSet<_>>();
        functions.extend(
            ir.lifted_functions
                .iter()
                .filter_map(|(&function, (sequence, site))| {
                    site.path
                        .iter()
                        .any(|step| enclosing_lambdas.contains(&(sequence.clone(), step.position)))
                        .then_some(function)
                }),
        );
        Self {
            functions,
            realized_literal_sites: Vec::new(),
        }
    }

    /// Helpers appended by the delegate realization belong to the exact owned closure class.
    pub(super) fn include_owned_methods(&mut self, ir: &IrFile) {
        for class in &ir.classes {
            if class.lambda.is_some() {
                self.functions.extend(class.methods.iter().copied());
            }
        }
    }

    pub(super) fn functions(&self) -> impl Iterator<Item = FunId> + '_ {
        self.functions.iter().copied()
    }

    pub(crate) fn realized_literal_sites(&self) -> &[RealizedLambdaLiteralSite] {
        &self.realized_literal_sites
    }

    #[cfg(test)]
    pub(super) fn for_test(functions: impl IntoIterator<Item = FunId>) -> Self {
        Self {
            functions: functions.into_iter().collect(),
            realized_literal_sites: Vec::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn for_test_literal_sites(
        sites: impl IntoIterator<Item = RealizedLambdaLiteralSite>,
    ) -> Self {
        Self {
            functions: krusty::fx_hash::HashSet::default(),
            realized_literal_sites: sites.into_iter().collect(),
        }
    }
}

/// The expression that builds a lambda value, and the class it is named as when the lambda
/// compiles to a class of its own.
pub(super) struct Site {
    pub(super) node: ExprId,
    /// The copies of the value in the inline-lambda templates that enclose it. A template is
    /// emitted where its lambda is inlined, so each copy builds the same class from its own
    /// captures, which read the template's values.
    pub(super) template_copies: Vec<ExprId>,
    pub(super) class: TypeName,
    pub(super) function_type: Ty,
    pub(super) captures: Vec<ExprId>,
}

/// The one expression that builds `fid`'s lambda value, when the lambda can compile to a class of
/// its own: a plain Kotlin function value the source's naming walk named, not one an inline call's
/// splice consumes, nor a SAM conversion. A lambda written in this file's inline function is also
/// built by each same-file caller that inlines the function; the declaration's node is the site and
/// every copy builds the same class.
pub(super) fn site(ir: &IrFile, fid: FunId) -> Option<Site> {
    let inline_declaration = (reachable_lambdas(ir, fid, true).len() > 1)
        .then(|| inline_scope::InlineScopes::new(ir).inline_scope(ir, fid))
        .flatten()
        .map(|scope| scope.node);
    site_in_roots(ir, fid, true, inline_declaration, None).filter(|site| {
        matches!(
            ir.exprs[site.node as usize],
            IrExpr::Lambda { sam: None, .. }
        )
    })
}

/// `inline_declaration` is the node an inline function's body declares `fid` with, when the
/// lambda is written inside one (see [`inline_scope::InlineScopes`]).
fn site_in_roots(
    ir: &IrFile,
    fid: FunId,
    every_emitted_root: bool,
    inline_declaration: Option<ExprId>,
    class_name: Option<TypeName>,
) -> Option<Site> {
    let nodes = reachable_lambdas(ir, fid, every_emitted_root);
    // A same-file caller that inlines the declaring function copies a default lambda, or a lambda
    // its body builds, into its own body, so the declaration and that caller each build the value.
    // Both are the one class.
    let shared = inline_declaration.is_some() || inline_default_owner(ir, fid).is_some();
    let node = if nodes.len() == 1 {
        nodes[0]
    } else if let Some(node) = inline_declaration.filter(|node| nodes.contains(node)) {
        node
    } else if shared {
        nodes
            .iter()
            .copied()
            .find(|&node| crate::local_class_names::callable_reference_name(ir, node).is_some())
            .or_else(|| nodes.first().copied())?
    } else {
        krusty::trace_compiler!(
            "suspend",
            "lambda fid={fid}: reachable lambda nodes {nodes:?}"
        );
        return None;
    };
    let IrExpr::Lambda { captures, .. } = &ir.exprs[node as usize] else {
        return None;
    };
    // A specialized copy shares the source lambda's naming provenance. Using that name here would
    // declare the call-site class as the declaration class. The copy takes a private identity until
    // lifted caller names exist; `rename_specialized_lambda_classes` applies the `$$inlined$` name.
    let class = match class_name {
        Some(class) => class,
        None => crate::local_class_names::callable_reference_name(ir, node)?,
    };
    let function_type = ir.logical_type(node)?;
    let mut template_copies = inline_template_copies(ir, fid, every_emitted_root);
    if shared {
        template_copies.extend(nodes.into_iter().filter(|&other| other != node));
        template_copies.sort_unstable();
        template_copies.dedup();
    }
    (!inline_call_argument(ir, node)).then(|| Site {
        node,
        template_copies,
        class,
        function_type,
        captures: captures.clone(),
    })
}

/// Whether every reachable value is consumed by an inline call.
pub(super) fn values_are_spliced(ir: &IrFile, nodes: &[ExprId]) -> bool {
    !nodes.is_empty() && nodes.iter().all(|&node| inline_call_argument(ir, node))
}

/// The `Lambda` nodes building `fid`'s value that some emitted root still reaches. Earlier passes
/// rebuild roots into fresh nodes and leave the old ones behind in the arena, so an unreachable
/// node builds no value. Property/static initializers matter here too: a suspend lambda stored by
/// one is a class just like a lambda stored from a function body.
fn reachable_lambdas(ir: &IrFile, fid: FunId, every_emitted_root: bool) -> Vec<ExprId> {
    let mut nodes = emitted_roots(ir, every_emitted_root)
        .into_iter()
        .flat_map(|body| krusty::ir::value_namespace_expressions(ir, body))
        .filter(|&node| {
            matches!(ir.exprs[node as usize], IrExpr::Lambda { impl_fn, .. } if impl_fn == fid)
        })
        .collect::<Vec<_>>();
    nodes.sort_unstable();
    nodes.dedup();
    nodes
}

/// [`reachable_lambdas`] for every function at once. [`realize`] asks for each lambda of the file
/// in turn; one walk of the emitted roots answers every query until a realization changes the IR,
/// where a walk per lambda would make the step quadratic in the file's size.
#[derive(Default)]
struct ReachableLambdaIndex {
    every_emitted_root: Option<krusty::fx_hash::HashMap<FunId, Vec<ExprId>>>,
    function_roots: Option<krusty::fx_hash::HashMap<FunId, Vec<ExprId>>>,
}

impl ReachableLambdaIndex {
    fn reachable(&mut self, ir: &IrFile, fid: FunId, every_emitted_root: bool) -> Vec<ExprId> {
        let index = if every_emitted_root {
            &mut self.every_emitted_root
        } else {
            &mut self.function_roots
        };
        index
            .get_or_insert_with(|| reachable_lambda_index(ir, every_emitted_root))
            .get(&fid)
            .cloned()
            .unwrap_or_default()
    }

    /// Forget every answer once the IR may have changed.
    fn invalidate(&mut self) {
        *self = Self::default();
    }
}

fn reachable_lambda_index(
    ir: &IrFile,
    every_emitted_root: bool,
) -> krusty::fx_hash::HashMap<FunId, Vec<ExprId>> {
    let mut index = krusty::fx_hash::HashMap::<FunId, Vec<ExprId>>::default();
    visit_emitted_values(ir, every_emitted_root, |node| {
        if let IrExpr::Lambda { impl_fn, .. } = ir.exprs[node as usize] {
            index.entry(impl_fn).or_default().push(node);
        }
    });
    for nodes in index.values_mut() {
        nodes.sort_unstable();
        nodes.dedup();
    }
    index
}

/// Visit values reachable without entering a lambda's inline template namespace.
pub(super) fn visit_emitted_values(
    ir: &IrFile,
    every_emitted_root: bool,
    mut visit: impl FnMut(ExprId),
) {
    for root in emitted_roots(ir, every_emitted_root) {
        krusty::ir::value_namespace_expressions(ir, root)
            .into_iter()
            .for_each(&mut visit);
    }
}

/// The `Lambda` nodes building `fid`'s value inside the `inline_body` template of a lambda that
/// some emitted root reaches, at any depth. A template numbers its own values, so the namespace
/// walk of [`reachable_lambdas`] does not enter it.
fn inline_template_copies(ir: &IrFile, fid: FunId, every_emitted_root: bool) -> Vec<ExprId> {
    let mut pending = Vec::new();
    let enclosed_templates = |namespace: &[ExprId], pending: &mut Vec<ExprId>| {
        for &node in namespace {
            if let IrExpr::Lambda {
                inline_body: Some(template),
                ..
            } = ir.exprs[node as usize]
            {
                pending.push(template);
            }
        }
    };
    for root in emitted_roots(ir, every_emitted_root) {
        enclosed_templates(
            &krusty::ir::value_namespace_expressions(ir, root),
            &mut pending,
        );
    }
    let mut seen = krusty::fx_hash::HashSet::default();
    let mut copies = Vec::new();
    while let Some(template) = pending.pop() {
        if !seen.insert(template) {
            continue;
        }
        let namespace = krusty::ir::value_namespace_expressions(ir, template);
        copies.extend(namespace.iter().copied().filter(|&node| {
            matches!(ir.exprs[node as usize], IrExpr::Lambda { impl_fn, .. } if impl_fn == fid)
        }));
        enclosed_templates(&namespace, &mut pending);
    }
    copies.sort_unstable();
    copies.dedup();
    copies
}

/// The bodies and initializers emission writes, each the root of one value namespace.
pub(super) fn emitted_roots(ir: &IrFile, every_emitted_root: bool) -> Vec<ExprId> {
    let mut roots = Vec::new();
    for (function, declaration) in ir.functions.iter().enumerate() {
        roots.extend(declaration.body);
        roots.extend(
            ir.facts(function as FunId)
                .version_wrappers
                .iter()
                .map(|wrapper| wrapper.body),
        );
        if let Some(defaults) = ir
            .facts(function as FunId)
            .params
            .as_ref()
            .and_then(|parameters| parameters.defaults.as_ref())
        {
            roots.extend(defaults.iter().flatten().copied());
        }
    }
    if every_emitted_root {
        roots.extend(ir.class_ctor_default_roots());
        for class in &ir.classes {
            roots.extend(class.init_body);
            roots.extend(class.super_arg_prelude.iter().copied());
            roots.extend(class.super_args.iter().copied());
            roots.extend(
                class
                    .properties
                    .iter()
                    .filter_map(|property| property.initializer),
            );
            for constructor in &class.secondary_ctors {
                roots.extend(constructor.body.iter().copied());
                roots.extend(constructor.defaults.iter().flatten().copied());
                roots.extend(constructor.delegate_prelude.iter().copied());
                roots.extend(constructor.delegate_args.iter().copied());
            }
            for entry in &class.enum_entries {
                roots.extend(entry.argument_prelude.iter().copied());
                roots.extend(entry.args.iter().copied());
            }
        }
        roots.extend(ir.statics.iter().filter_map(|property| property.init));
    }
    roots
}

/// The `inline` function whose default argument `fid` implements, when it is one.
///
/// The `$default` stub is not an inline call, so it has to materialize the lambda. kotlinc writes
/// that value as a class (`FileKt$f$1`), a singleton when the lambda captures nothing, and names
/// the stub as the class's `EnclosingMethod`.
pub(crate) fn inline_default_owner(ir: &IrFile, fid: FunId) -> Option<FunId> {
    default_argument_owner(ir, fid).filter(|function| ir.inline_fns.contains(function))
}

/// The function whose default argument `fid` implements, inline or not.
fn default_argument_owner(ir: &IrFile, fid: FunId) -> Option<FunId> {
    ir.function_facts.iter().find_map(|(function, facts)| {
        let info = facts.params.as_ref()?;
        info.defaults
            .as_ref()
            .is_some_and(|defaults| {
                defaults
                    .iter()
                    .flatten()
                    .any(|&expression| default_expression_lambda(ir, expression) == Some(fid))
            })
            .then_some(function)
    })
}

/// The lambda a default expression materializes, if it is one.
fn default_expression_lambda(ir: &IrFile, expression: ExprId) -> Option<FunId> {
    match ir.exprs.get(expression as usize) {
        Some(IrExpr::Lambda { impl_fn, .. }) => Some(*impl_fn),
        _ => None,
    }
}

/// Whether `node` is an argument of a call to an inline declaration, whose splice consumes the
/// lambda's body in place of its value.
pub(crate) fn inline_call_argument(ir: &IrFile, node: ExprId) -> bool {
    ir.compiled_inline_calls().any(|(call, _)| {
        let takes_body = |parameter| {
            crate::inline_parameters::is_inline_parameter(ir, call, parameter) == Some(true)
        };
        ir.compiled_inline_operands(call).is_some_and(|operands| {
            operands
                .parameters
                .into_iter()
                .zip(operands.arguments)
                .any(|(parameter, argument)| argument == node && takes_body(parameter))
        })
    }) || ir
        .inline_call_sites
        .iter()
        .chain(&ir.module_inline_calls)
        .copied()
        .filter(|&call| ir.compiled_inline_call(call).is_none())
        .any(|call| {
            let Some(IrExpr::Call {
                dispatch_receiver,
                args,
                ..
            }) = ir.exprs.get(call as usize)
            else {
                return false;
            };
            args.iter().enumerate().any(|(parameter, &argument)| {
                argument == node
                    && crate::inline_parameters::is_inline_parameter(ir, call, parameter)
                        != Some(false)
            }) || (*dispatch_receiver == Some(node)
                && crate::inline_parameters::is_inline_extension_receiver(ir, call))
        })
}

/// A captured value's field.
struct Capture {
    capture: krusty::ir::IrLambdaCapture,
    ty: Ty,
    /// The exact runtime holder identity when this field stores a shared mutable cell.
    shared_holder: Option<TypeName>,
}

/// Give each class a fused fun interface conversion realized the reference it reflects as its
/// `FunctionAdapter` delegate, found by the implementation that class's method is.
pub(super) fn attach_function_delegates(
    ir: &mut IrFile,
    delegates: super::function_references::FunInterfaceDelegates,
) {
    for (implementation, identity) in delegates {
        let class = ir
            .classes
            .iter_mut()
            .find_map(|class| {
                class
                    .lambda
                    .as_mut()
                    .filter(|lambda| lambda.invoke == implementation)
            })
            .expect("a fused fun interface conversion is realized as a lambda class");
        class.function_delegate = Some(Box::new(krusty::ir::lambda_classes::IrFunctionDelegate {
            reference: identity,
            bound_field_boxes: Vec::new(),
        }));
    }
}

/// Realize every lambda whose function type needs a class, including `FunctionN`'s packed bridge
/// and shapes `LambdaMetafactory` cannot adapt.
/// A lambda of a shape this step does not realize is recorded instead, so emitting it as an
/// `invokedynamic`, which cannot link, is an error rather than a silent fallback. A lambda an inline
/// call's splice consumes is recorded too: the splice emits no value for it.
fn realize(
    ir: &mut IrFile,
    target: LambdaTarget<'_>,
    inputs: plugin_copies::LambdaInputs<'_>,
) -> Result<LambdaMethods, ()> {
    let LambdaTarget {
        classifiers,
        facade,
        modes,
    } = target;
    let plugin_copies::LambdaInputs {
        delegates,
        current_source,
        fun_interface_delegates,
        waiting,
    } = inputs;
    // Under `indy` a lambda is a class only where the runtime factory cannot build it; under
    // `class` every Kotlin function lambda is one, extending `kotlin.jvm.internal.Lambda`.
    let class_lambdas = modes.lambdas == crate::ir_emit::LambdaMode::Class;
    let adapt_factory = !class_lambdas;
    let mut methods = LambdaMethods::collect(ir);
    let mut realized_lambda_sites = Vec::new();
    let mut lambdas = ir
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::Lambda { impl_fn, sam, .. }
                if sam.as_deref().is_none_or(factory_adaptation::sam_candidate)
                    || fun_interface_delegates.contains_key(impl_fn) =>
            {
                Some(*impl_fn)
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    lambdas.retain(|implementation| !waiting.contains(implementation));
    lambdas.sort_unstable();
    lambdas.dedup();
    let inline_default_classes = inline_default_class_contexts(ir, &lambdas);
    let inline_scopes = inline_scope::InlineScopes::new(ir);
    let in_crossinline_literals = crate::inline_parameters::lambdas_in_crossinline_literals(ir);
    let compiled_callees = ir
        .compiled_inline_calls()
        .map(|(_, function)| function)
        .collect::<krusty::fx_hash::HashSet<_>>();
    let mut reachable = ReachableLambdaIndex::default();
    let mut reified_bodies = None;
    for fid in lambdas {
        let is_literal = ir.is_lambda_literal(fid);
        let runtime_reified = ir.runtime_reified_lambda_implementations.contains(&fid);
        let inline_anonymous = ir.inline_anonymous_lambdas.contains(&fid);
        let inline_default = inline_default_classes.get(&fid).copied();
        // A lambda an inline call splices, or one an inline expansion took the body of, is no value
        // and has no class.
        let inline_scope = if ir.specialized_functions.contains_key(&fid) {
            inline_scopes.specialization_scope(ir, fid)
        } else {
            inline_scopes.inline_scope(ir, fid)
        }
        .filter(|scope| {
            ir.functions[fid as usize].body.is_some() && !inline_call_argument(ir, scope.node)
        });
        let inline_scoped = inline_scope.is_some();
        let delegate_source = delegates.source(ir, fid);
        // A genuine source lambda has naming/origin provenance and obeys the same class-realization
        // rule in every emitted root. Generated callable-reference adapters deliberately have no
        // lambda origin: widening their root inventory would reclassify their already-selected ABI.
        // Runtime-reified copies keep the wide inventory too even if a preceding transform moved
        // their origin record.
        // A fused fun interface conversion is new class realization of its own, which every
        // initializer's reference reaches.
        let every_emitted_root = ir.lambda_origins.contains_key(&fid)
            || runtime_reified
            || inline_anonymous
            || fun_interface_delegates.contains_key(&fid);
        let values = reachable.reachable(ir, fid, every_emitted_root);
        let sam = values
            .first()
            .and_then(|&node| match &ir.exprs[node as usize] {
                IrExpr::Lambda { sam, .. } => sam.clone(),
                _ => None,
            });
        if let Some(target) = sam {
            // A SAM lambda an inline function declares is a class when its body executes a
            // reified operation, as kotlinc writes `Owner$function$1`: the call site regenerates
            // that class with its own type arguments.
            let reified_class = inline_scoped
                && delegate_source.is_none()
                && inline_default.is_none()
                && ir.lambda_origins.contains_key(&fid)
                && ir.functions[fid as usize].body.is_some_and(|body| {
                    reified_bodies
                        .get_or_insert_with(|| crate::reified_operations::ReifiedBodies::new(ir))
                        .executes_in(ir, body)
                });
            let sam_reference = (modes.sam_conversions == crate::ir_emit::LambdaMode::Class
                || fun_interface_delegates.contains_key(&fid))
                && (!target.function_adapter || fun_interface_delegates.contains_key(&fid))
                && !target.wraps_function_value
                && ir.lambda_class_provenance(fid)
                    == Some(krusty::ir::type_reflection::LambdaClassProvenance::SynthesizedAdapter);
            // A SAM conversion is a class exactly where `LambdaMetafactory` cannot adapt the
            // lambda to the interface method. Lambdas an inline function or a delegate owns keep
            // their own realization.
            // A fused conversion in an inline function is that function's class, which its
            // inlined copies share.
            let fused_in_inline = inline_scoped && fun_interface_delegates.contains_key(&fid);
            if !reified_class
                && (delegate_source.is_some()
                    || inline_default.is_some()
                    || runtime_reified
                    || inline_anonymous
                    // kotlinc writes the lambda of an inline function's body as a class of its
                    // own, since the function's callers regenerate it. A copy another expansion
                    // makes (a lambda inside a `crossinline` literal, which the callee's object
                    // regeneration realizes, or a specialization of the function) reuses the
                    // class its original gets, so realizing it here would declare it twice.
                    || (inline_scoped
                        && !fused_in_inline
                        && (ir
                            .specialized_functions
                            .get(&fid)
                            .is_some_and(|specialization| !specialization.consumed_inline_capture)
                            // A callee a call site inlines from its compiled body keeps its own
                            // class for such a lambda, which the call site regenerates; only an
                            // expanded function's copy reuses the class its original gets.
                            || (in_crossinline_literals.contains(&fid)
                                && !inline_scope
                                    .is_some_and(|scope| compiled_callees.contains(&scope.owner)))))
                    || (!ir.lambda_origins.contains_key(&fid) && !sam_reference)
                    || (modes.sam_conversions == crate::ir_emit::LambdaMode::Indy
                        && !inline_scoped
                        // kotlinc converts a SAM lambda written in a `crossinline` literal to a
                        // class, since the object that captures the literal is regenerated at
                        // each call site and an `invokedynamic` cannot reach the caller's method.
                        && !in_crossinline_literals.contains(&fid)
                        && !target.suspend
                        && !fun_interface_delegates.contains_key(&fid)
                        && !factory_adaptation::sam_conflict(ir, classifiers, &target)))
            {
                continue;
            }
            reachable.invalidate();
            let signature = krusty::types::FnSig {
                params: target.parameters.clone(),
                ret: target.result,
                context_count: target.context_count as usize,
                has_receiver: target.has_receiver,
                suspend: target.suspend,
                annotations: Vec::new(),
            };
            let lambda_origin = if modes.sam_conversions == crate::ir_emit::LambdaMode::Class {
                ir.lambda_origins.get(&fid).cloned()
            } else {
                None
            };
            // A call-site copy is a class of its own, named by its expansion.
            let copy_name = ir
                .specialized_functions
                .contains_key(&fid)
                .then(|| specialized_lambda_placeholder(facade, fid));
            match class_shape(
                ir,
                fid,
                every_emitted_root,
                inline_scope.map(|scope| scope.node),
                copy_name,
            ) {
                Ok((site, body, captures)) => {
                    realized_lambda_sites.push((site.class, site.node));
                    realize_class(
                        ir,
                        RealizedClassTarget {
                            fid,
                            body,
                            site: &site,
                            signature: &signature,
                            captures: &captures,
                        },
                        ClassRole {
                            // Explicit class mode carries source reflection metadata. An indy
                            // factory-conflict class keeps kotlinc's metadata-free realization.
                            lambda_origin,
                            sam_reference,
                            sam: Some(target),
                            scope: inline_scope,
                            ..ClassRole::default()
                        },
                        is_literal,
                        &mut methods.realized_literal_sites,
                    );
                }
                Err(shape) => {
                    krusty::trace_compiler!(
                        "value_classes",
                        "SAM lambda fid={fid} needs a class but is left unrealized: {shape}"
                    );
                    ir.jvm_unrealized_lambda_classes.insert(fid);
                }
            }
            continue;
        }
        let Some(function_type) = values.first().and_then(|node| ir.logical_type(*node)) else {
            continue;
        };
        let TyKind::Fun(signature) = function_type.non_null().kind() else {
            continue;
        };
        let high_arity = krusty::jvm::names::uses_function_n(signature.params.len());
        // A lambda written in a `crossinline` literal's body is a class: the literal is moved into
        // an object the callee regenerates, which reaches the class and not a caller's method.
        let in_crossinline_literal = in_crossinline_literals.contains(&fid)
            && ir.functions[fid as usize].body.is_some()
            && values.iter().all(|&node| !inline_call_argument(ir, node));
        if signature.suspend
            || (delegate_source.is_none()
                && inline_default.is_none()
                && !inline_scoped
                && !in_crossinline_literal
                && !class_lambdas
                && !high_arity
                && (!adapt_factory
                    || (!runtime_reified
                        && !inline_anonymous
                        && !factory_adaptation::function_conflict(
                            ir,
                            classifiers,
                            fid,
                            signature,
                        ))))
        {
            continue;
        }
        // Every step past here may realize a class or replace a value.
        reachable.invalidate();
        if let Some(scope) = inline_scope.filter(|scope| {
            scope.foreign
                && !ir.specialized_functions.contains_key(&fid)
                && !compiled_callees.contains(&scope.owner)
        }) {
            // The declaring file writes the class; here only its constructor is known, from the
            // captured values' types. A callee this file inlines from its compiled body realizes
            // the class in full instead, as kotlinc's `IrSourceCompilerForInline` generates the
            // callee's classes with it: the inliner reads them, and that file still writes them.
            let site = site_in_roots(ir, fid, every_emitted_root, Some(scope.node), None);
            let constructor = site.as_ref().and_then(|site| {
                let body = ir.functions[fid as usize].body?;
                captures(ir, fid, body, site)
            });
            match site.zip(constructor) {
                Some((site, captures)) => {
                    let parameters = captures.iter().map(|capture| capture.ty).collect();
                    construct(
                        ir,
                        &site,
                        Some(parameters),
                        false,
                        is_literal.then_some(None),
                        &mut methods.realized_literal_sites,
                    );
                    ir.inline_only_fns.insert(fid);
                    unlift(ir, fid);
                }
                None => {
                    ir.jvm_unrealized_lambda_classes.insert(fid);
                }
            }
            continue;
        }
        let class_name = ir
            .specialized_functions
            .contains_key(&fid)
            .then(|| specialized_lambda_placeholder(facade, fid));
        if let Some(source) = delegate_source {
            let sites = delegate_sites(ir, fid, class_name)?;
            if sites.is_empty() {
                continue;
            }
            if source != current_source
                && !ir.specialized_functions.contains_key(&fid)
                && !inline_scope.is_some_and(|scope| compiled_callees.contains(&scope.owner))
            {
                // The retained source closure is emitted by its declaration file. Consumers use
                // that exact class, not another declaration of its body or private helpers. A
                // callee inlined from its compiled body realizes it in full, as any of its lambdas.
                for site in &sites {
                    replace_value(
                        ir,
                        site,
                        false,
                        is_literal.then_some(None),
                        &mut methods.realized_literal_sites,
                    );
                }
                ir.inline_only_fns.insert(fid);
                continue;
            }
            let body = ir.functions[fid as usize].body.ok_or(())?;
            let captures = captures(ir, fid, body, &sites[0]).ok_or(())?;
            realized_lambda_sites.push((sites[0].class, sites[0].node));
            realize_class(
                ir,
                RealizedClassTarget {
                    fid,
                    body,
                    site: &sites[0],
                    signature,
                    captures: &captures,
                },
                // The inline function a closure is written in owns it as it owns any lambda.
                ClassRole {
                    scope: inline_scope,
                    ..ClassRole::default()
                },
                is_literal,
                &mut methods.realized_literal_sites,
            );
            if let Some(result) = super::local_delegate_closures::invoke_result(ir, fid) {
                let signed_result = ir.functions[fid as usize].ret;
                ir.functions[fid as usize].ret = result;
                // A closure does not declare the inline callable's type parameters. Its invoke
                // signs the logical source/copy result separately from the declaration slot.
                ir.signatures.insert(
                    fid,
                    krusty::ir::IrGenericSig {
                        type_params: Vec::new(),
                        params: signature.params.clone(),
                        ret: Some(signed_result),
                        supers: Vec::new(),
                    },
                );
            }
            let public_inline = delegates.public_inline(ir, fid);
            let class = ir.class_id_by_name(sites[0].class).ok_or(())?;
            ir.classes[class as usize]
                .lambda
                .as_mut()
                .ok_or(())?
                .public_inline = public_inline;
            let fresh_instance = ir
                .specialized_functions
                .get(&fid)
                .is_some_and(|specialization| specialization.consumed_inline_capture);
            for site in sites.iter().skip(1) {
                replace_value(
                    ir,
                    site,
                    fresh_instance,
                    is_literal.then_some(None),
                    &mut methods.realized_literal_sites,
                );
            }
            continue;
        }
        let source_class_lambda = class_lambdas || high_arity;
        let kotlin_lambda = if source_class_lambda {
            ir.lambda_origins.get(&fid).cloned()
        } else {
            None
        };
        match class_shape(
            ir,
            fid,
            every_emitted_root,
            inline_scope.map(|scope| scope.node),
            class_name,
        ) {
            Ok((site, body, captures)) => {
                realized_lambda_sites.push((site.class, site.node));
                realize_class(
                    ir,
                    RealizedClassTarget {
                        fid,
                        body,
                        site: &site,
                        signature,
                        captures: &captures,
                    },
                    ClassRole {
                        default: inline_default,
                        scope: inline_scope,
                        lambda_origin: kotlin_lambda,
                        sam: None,
                        sam_reference: false,
                        class_lambdas,
                    },
                    is_literal,
                    &mut methods.realized_literal_sites,
                );
            }
            Err(shape) => {
                krusty::trace_compiler!(
                    "value_classes",
                    "lambda fid={fid} needs a class but is left unrealized: {shape}"
                );
                ir.jvm_unrealized_lambda_classes.insert(fid);
            }
        }
    }
    enclose_in_lambda_classes(ir, &realized_lambda_sites);
    attach_function_delegates(ir, fun_interface_delegates);
    Ok(methods)
}

/// Realize lambdas synthesized by compiler plugins after frontend lowering (for example,
/// serialization's lazy serializer factories) when the selected lambda strategy realizes
/// lambdas as classes.
pub(crate) fn realize_synthesized_lambdas(
    ir: &mut IrFile,
    from_expr: usize,
    modes: crate::ir_emit::LambdaModes,
    methods: &mut LambdaMethods,
) {
    if modes.lambdas != crate::ir_emit::LambdaMode::Class {
        return;
    }
    let mut lambdas = ir.exprs[from_expr..]
        .iter()
        .enumerate()
        .filter_map(|(offset, expression)| match expression {
            IrExpr::Lambda {
                impl_fn, sam: None, ..
            } if u32::try_from(from_expr + offset)
                .ok()
                .is_some_and(|node| ir.callable_reference_names.contains_key(&node)) =>
            {
                Some(*impl_fn)
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    if lambdas.is_empty() {
        return;
    }
    lambdas.sort_unstable();
    lambdas.dedup();
    let mut reachable = ReachableLambdaIndex::default();
    for fid in lambdas {
        let is_literal = ir.is_lambda_literal(fid);
        let values = reachable.reachable(ir, fid, true);
        let Some(function_type) = values.first().and_then(|&node| ir.logical_type(node)) else {
            continue;
        };
        let TyKind::Fun(signature) = function_type.non_null().kind() else {
            continue;
        };
        reachable.invalidate();
        match class_shape(ir, fid, true, None, None) {
            Ok((site, body, captures)) => realize_class(
                ir,
                RealizedClassTarget {
                    fid,
                    body,
                    site: &site,
                    signature,
                    captures: &captures,
                },
                ClassRole {
                    class_lambdas: true,
                    ..ClassRole::default()
                },
                is_literal,
                &mut methods.realized_literal_sites,
            ),
            Err(shape) => {
                krusty::trace_compiler!(
                    "value_classes",
                    "synthesized lambda fid={fid} needs a class but is left unrealized: {shape}"
                );
                ir.jvm_unrealized_lambda_classes.insert(fid);
            }
        }
    }
}

/// A realized lambda class is a declaration scope: a lambda class built in another lambda's body
/// is enclosed by that lambda's class `invoke`, where an implementation method would leave it to
/// the scope the outer lambda is written in.
fn enclose_in_lambda_classes(ir: &mut IrFile, sites: &[(TypeName, ExprId)]) {
    let invokes = ir
        .classes
        .iter()
        .filter_map(|class| class.lambda.as_ref())
        .map(|lambda| lambda.invoke)
        .collect::<Vec<_>>();
    let mut owners = krusty::fx_hash::HashMap::default();
    for invoke in invokes {
        let Some(body) = ir.functions[invoke as usize].body else {
            continue;
        };
        for expression in krusty::ir::value_namespace_expressions(ir, body) {
            owners.insert(expression, invoke);
        }
    }
    for &(class, node) in sites {
        let (Some(&invoke), Some(class)) = (owners.get(&node), ir.class_id_by_name(class)) else {
            continue;
        };
        ir.classes[class as usize].enclosure = Some(krusty::ir::IrEnclosure::Function(invoke));
    }
}

/// Several inline copies may construct the same retained declaration closure. They have one
/// implementation identity and one class, but each value supplies its own checked captures.
fn delegate_sites(ir: &IrFile, fid: FunId, class_name: Option<TypeName>) -> Result<Vec<Site>, ()> {
    let class = match class_name {
        Some(class) => class,
        None => super::local_class_names::lambda_class_name(ir, fid).ok_or(())?,
    };
    reachable_lambdas(ir, fid, true)
        .into_iter()
        .filter(|&node| !inline_call_argument(ir, node))
        .map(|node| {
            let IrExpr::Lambda {
                captures,
                sam: None,
                ..
            } = &ir.exprs[node as usize]
            else {
                return Err(());
            };
            Ok(Site {
                node,
                template_copies: Vec::new(),
                class,
                function_type: ir.logical_type(node).ok_or(())?,
                captures: captures.clone(),
            })
        })
        .collect()
}

/// The site, body and captures of a lambda this step realizes as a class, or the shape that keeps
/// it from doing so.
fn class_shape(
    ir: &IrFile,
    fid: FunId,
    every_emitted_root: bool,
    inline_declaration: Option<ExprId>,
    class_name: Option<TypeName>,
) -> Result<(Site, ExprId, Vec<Capture>), &'static str> {
    let site = site_in_roots(ir, fid, every_emitted_root, inline_declaration, class_name)
        .ok_or("no single named value outside an inline call")?;
    let body = ir.functions[fid as usize].body.ok_or("no body")?;
    let captures = captures(ir, fid, body, &site).ok_or("a capture has no field identity")?;
    Ok((site, body, captures))
}

/// The result type used by the lambda implementation method. Before language level 2.4 checked
/// FIR records the body's inferred result; current language levels deliberately omit that fact and
/// use the selected function signature's result instead.
fn implementation_result(ir: &IrFile, fid: FunId, signature: &krusty::types::FnSig) -> Ty {
    ir.lambda_inferred_results
        .get(&fid)
        .copied()
        .unwrap_or(signature.ret)
}

/// The result an inline template's lambda declares in terms of the template's type parameter, for a
/// call-site copy of that lambda. kotlinc regenerates the copy from the template class, so the
/// method keeps the template's erased result while the generic `Signature` names the substituted
/// one.
pub(crate) fn template_result(ir: &IrFile, fid: FunId) -> Option<Ty> {
    let source = specialization_source(ir, fid);
    if source == fid {
        return None;
    }
    let declared = ir.functions[source as usize].ret;
    declared.mentions_ty_param().then_some(declared)
}

/// Whether the class's `FunctionN` supertype is written raw, without the generic `Signature`.
/// kotlinc's `IrTypeMapper.writeGenericType` skips the generics when
/// `hasNothingInNonContravariantPosition(supertype)` holds (`KotlinTypeMapper.kt`): an argument
/// `isNullableNothing()`, or `isNothing()` where the type parameter's variance is not `IN`.
/// `FunctionN`'s value parameters are `in` — a non-null `Nothing` there keeps the generic
/// supertype, its argument written as a star (`Function1<*Lkotlin/Unit;>;`) — while its result is
/// `out`, so a `Nothing`/`Nothing?` implementation result leaves the supertype raw. That result is
/// the pre-2.4 inferred body result when recorded, otherwise the selected function result; the raw
/// generic-signature rule is independent of why this lambda was forced to a class.
fn raw_supertype(ir: &IrFile, fid: FunId, signature: &krusty::types::FnSig) -> bool {
    fn is_nothing(ty: Ty) -> bool {
        matches!(ty.non_null(), Ty::Nothing | Ty::Null)
    }
    signature
        .params
        .iter()
        .copied()
        .any(|ty| is_nothing(ty) && ty.admits_null())
        || is_nothing(implementation_result(ir, fid, signature))
}

/// Kotlin's primitive types: a non-null built-in scalar, never an unsigned.
fn is_primitive(ty: Ty) -> bool {
    matches!(
        ty,
        Ty::Int | Ty::Byte | Ty::Short | Ty::Long | Ty::Float | Ty::Double | Ty::Boolean | Ty::Char
    )
}

/// The class's captured values, when every one of them has the identity its field needs and the
/// body never assigns one.
fn captures(ir: &IrFile, fid: FunId, body: ExprId, site: &Site) -> Option<Vec<Capture>> {
    let function = &ir.functions[fid as usize];
    let parameter_info = ir.facts(fid).params.as_ref()?;
    let identities = &parameter_info.identities;
    let own_from = site.captures.len();
    if ir.lambda_own_params_from.get(&fid).copied() != Some(own_from as u32)
        || identities.len() != function.params.len()
    {
        return None;
    }
    let assigned = krusty::ir::value_namespace_expressions(ir, body)
        .iter()
        .any(|&e| matches!(ir.exprs[e as usize], IrExpr::SetValue { var, .. } if (var as usize) < own_from));
    if assigned {
        return None;
    }
    identities[..own_from]
        .iter()
        .enumerate()
        .map(|(parameter, identity)| {
            let capture = if let Some((owner, parameter)) = identity.constructor_receiver() {
                super::capture_names::constructor_receiver(ir, owner, parameter)?;
                krusty::ir::IrLambdaCapture::ConstructorReceiver { owner, parameter }
            } else {
                match identity.role {
                    IrParameterRole::CapturedValue { capture, .. } => {
                        krusty::ir::IrLambdaCapture::Value {
                            source_name: identity.source_name.as_deref()?.into(),
                            inlined: identity.provenance
                                == krusty::ir::IrParameterProvenance::InlinedCapture,
                            crossinline: capture.crossinline_parameter.is_some(),
                        }
                    }
                    IrParameterRole::CapturedReceiver { ordinal } => {
                        parameter_info.captured_receivers.get(ordinal as usize)?;
                        krusty::ir::IrLambdaCapture::Receiver(ordinal)
                    }
                    IrParameterRole::Generated(
                        krusty::ir::IrGeneratedParameterRole::SamAdapterCapture { ordinal },
                    ) => krusty::ir::IrLambdaCapture::Value {
                        source_name: format!("tmp{ordinal}").into(),
                        inlined: false,
                        crossinline: false,
                    },
                    _ => return None,
                }
            };
            let (ty, shared_holder) =
                match ir.shared_capture_parameters.get(&(fid, parameter as u32)) {
                    Some(element) => {
                        let holder = super::shared_captures::holder_ty(element);
                        let identity = holder
                            .obj_internal()
                            .expect("a shared-capture holder has an object identity");
                        (holder, Some(identity))
                    }
                    None => (function.params[parameter], None),
                };
            Some(Capture {
                capture,
                ty,
                shared_holder,
            })
        })
        .collect()
}

/// Checked inputs for realizing one lambda implementation as a dedicated closure class.
#[derive(Clone, Copy)]
struct RealizedClassTarget<'a> {
    fid: FunId,
    body: ExprId,
    site: &'a Site,
    signature: &'a krusty::types::FnSig,
    captures: &'a [Capture],
}

/// Declare the lambda's class, move the lambda function into it as `invoke`, and build the lambda
/// value as the class's instance.
fn realize_class(
    ir: &mut IrFile,
    target: RealizedClassTarget<'_>,
    role: ClassRole,
    is_literal: bool,
    realized_literal_sites: &mut Vec<RealizedLambdaLiteralSite>,
) {
    let RealizedClassTarget {
        fid,
        body,
        site,
        signature,
        captures,
    } = target;
    let fresh_instance = ir
        .specialized_functions
        .get(&fid)
        .is_some_and(|specialization| specialization.consumed_inline_capture);
    let sam = role.sam.clone();
    let class = declare_class(ir, fid, site, signature, captures, role);
    adopt_lifted_declarations(ir, fid, class);
    // `invoke` takes `this` and the lambda's own parameters; each captured value is read from its
    // field.
    let expressions = krusty::ir::value_namespace_expressions(ir, body);
    let captured_reads = expressions
        .iter()
        .filter_map(|&expression| match ir.exprs[expression as usize] {
            IrExpr::GetValue(value) if (value as usize) < captures.len() => {
                Some((expression, value))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    match captures.len() {
        0 => krusty::ir::shift_value_indices(ir, body, 0, 1),
        1 => {}
        count => krusty::ir::lower_value_indices(ir, body, count as u32, count as u32 - 1),
    }
    for (expression, field) in captured_reads {
        let this = ir.add_expr(IrExpr::GetValue(0));
        ir.exprs[expression as usize] = IrExpr::GetField {
            receiver: this,
            class,
            index: field,
        };
    }
    // The specialized `invoke` returns the lambda's own result: nothing for `Unit`, and a primitive
    // boxed where it overrides a reference result (`FunctionN`'s generic `R`, or an interface
    // method's). A value class stays its carrier, which the bridge boxes. kotlinc types it by the
    // body's INFERRED result, which a `Nothing`/`Nothing?` body pins to `Void` even when the
    // selected function type's return is wider.
    let template_result = template_result(ir, fid);
    let result = match (template_result, implementation_result(ir, fid, signature)) {
        (Some(template), _) => template,
        (None, inferred) if matches!(inferred.non_null(), Ty::Nothing | Ty::Null) => {
            if inferred.admits_null() {
                Ty::nullable(Ty::Nothing)
            } else {
                Ty::Nothing
            }
        }
        (None, _) => match signature.ret {
            ret if sam.as_deref().is_some_and(|target| {
                std::iter::once(target.declared_result)
                    .chain(target.overridden_results.iter().copied())
                    .any(|overridden| {
                        crate::override_results::scalar_over_reference(ret, overridden)
                    })
            }) =>
            {
                Ty::nullable(ret)
            }
            _ if sam.is_some() => signature.ret,
            // A numbered FunctionN class has a typed override whose generic result is boxed. Past
            // the numbered interfaces, the specialized method is not that interface slot: it
            // keeps the body's scalar result and the separately emitted packed-array bridge owns
            // boxing it into Object.
            ret if is_primitive(ret)
                && !krusty::jvm::names::uses_function_n(signature.params.len()) =>
            {
                Ty::nullable(ret)
            }
            ret => ret,
        },
    };
    for &expression in &expressions {
        let IrExpr::Return(Some(value)) = ir.exprs[expression as usize] else {
            continue;
        };
        if result == Ty::Unit && matches!(ir.exprs[value as usize], IrExpr::UnitInstance) {
            ir.exprs[expression as usize] = IrExpr::Return(None);
        } else if result != signature.ret {
            // An expression body arrives as a statement-less block. Box its value itself, so an
            // erased generic result (`go { id(1) }`) is cast to the wrapper rather than unboxed
            // and boxed again.
            let mut value = value;
            while let IrExpr::Block {
                stmts,
                value: Some(inner),
            } = &ir.exprs[value as usize]
            {
                if !stmts.is_empty() {
                    break;
                }
                value = *inner;
            }
            let boxed = ir.add_expr(IrExpr::type_op(
                krusty::ir::IrTypeOp::ImplicitCoercion,
                value,
                result,
            ));
            ir.copy_position(expression, boxed);
            ir.exprs[expression as usize] = IrExpr::Return(Some(boxed));
        }
    }
    let method = sam
        .as_deref()
        .map_or_else(|| "invoke".to_string(), |target| target.method.clone());
    become_invoke(ir, fid, class, captures.len(), result, method);
    if site.function_type.mentions_ty_param() || template_result.is_some() {
        // The class captures the enclosing declaration's type parameters; its specialized
        // `invoke` does not redeclare them, but its method Signature still names those exact
        // identities.
        ir.signatures.insert(
            fid,
            krusty::ir::IrGenericSig {
                type_params: Vec::new(),
                params: signature.params.clone(),
                ret: Some(signature.ret),
                supers: Vec::new(),
            },
        );
    }
    // The body belongs to the new class: what it reaches of the enclosing class's private members
    // it reaches from outside.
    let mut pending = vec![body];
    while let Some(expression) = pending.pop() {
        ir.expression_owners.insert(expression, site.class);
        krusty::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    if let Some(line) = ir.source_line(site.node) {
        // The bridge maps its whole body to the lambda's line.
        ir.function_position_mut(fid).decl_line = Some(line);
    }
    replace_value(
        ir,
        site,
        fresh_instance,
        is_literal.then_some(Some(fid)),
        realized_literal_sites,
    );
}

/// Move every lifted declaration whose nearest enclosing lambda is `fid` into `fid`'s class.
///
/// The relation is selected from the stable lifting sequence and path, never from a generated
/// method or class spelling. Calls already carry the selected `FunId`; only a class-static call's
/// physical owner changes after its target moves.
fn adopt_lifted_declarations(ir: &mut IrFile, fid: FunId, class: ClassId) {
    let lifted_in_scope = |candidate: &krusty::fir::FirLiftingSite, scope| {
        candidate.lifted
            && candidate.path[..candidate.path.len().saturating_sub(1)]
                .iter()
                .rev()
                .find(|step| step.kind == krusty::lifting_provenance::LiftingCallableKind::Lambda)
                .is_some_and(|step| step.position == scope)
    };
    let Some((sequence, site)) = ir.lifted_functions.get(&fid) else {
        return;
    };
    let Some(scope) = site.path.last().map(|step| step.position) else {
        return;
    };
    let declared = ir
        .lifted_functions
        .iter()
        .filter(|(&function, (other, candidate))| {
            function != fid && other == sequence && lifted_in_scope(candidate, scope)
        })
        .map(|(&function, _)| function)
        .collect::<Vec<_>>();
    super::lifted_declaration_ownership::move_lifted_declarations_to_class(ir, class, &declared);
}

fn replace_value(
    ir: &mut IrFile,
    site: &Site,
    fresh_instance: bool,
    literal_invoke: Option<Option<FunId>>,
    realized_literal_sites: &mut Vec<RealizedLambdaLiteralSite>,
) {
    construct(
        ir,
        site,
        None,
        fresh_instance,
        literal_invoke,
        realized_literal_sites,
    );
}

/// Build the class's instance at `site` and each of its copies. `constructor` gives the
/// constructor's parameter types when the class is not declared in this file.
fn construct(
    ir: &mut IrFile,
    site: &Site,
    constructor: Option<Vec<Ty>>,
    fresh_instance: bool,
    literal_invoke: Option<Option<FunId>>,
    realized_literal_sites: &mut Vec<RealizedLambdaLiteralSite>,
) {
    let internal = site.class;
    for node in std::iter::once(site.node).chain(site.template_copies.iter().copied()) {
        let IrExpr::Lambda { captures, sam, .. } = &ir.exprs[node as usize] else {
            unreachable!("a lambda class site builds a lambda value");
        };
        let captures = captures.clone();
        let singleton = captures.is_empty() && !fresh_instance;
        let sam_type = sam
            .as_deref()
            .filter(|target| !target.nullable)
            .map(|target| Ty::obj_name(target.classifier));
        if sam.is_none() {
            if let Some(class_invoke) = literal_invoke {
                realized_literal_sites.push(RealizedLambdaLiteralSite {
                    node,
                    class_invoke: (node == site.node).then_some(class_invoke).flatten(),
                });
            }
        }
        let instance = if singleton {
            IrExpr::ExternalStaticInstance {
                owner: internal,
                ty: internal,
                field: "INSTANCE".to_string(),
            }
        } else {
            IrExpr::New {
                internal,
                args: captures,
                ctor_params: constructor.clone(),
                declared_params: None,
                ctor_desc: None,
                external_target: None,
                defaults: Box::new([]),
                default_prefix_count: 0,
            }
        };
        match sam_type {
            // A SAM conversion's singleton is read as the interface: kotlinc casts the class's
            // `INSTANCE` to it wherever the conversion stands, a call's receiver included.
            Some(interface) => {
                let value = ir.add_expr(instance);
                ir.copy_position(node, value);
                ir.copy_inline_copy_mark(node, value);
                ir.set_logical_type(value, Ty::obj_name(internal));
                ir.exprs[node as usize] = IrExpr::type_op(IrTypeOp::Cast, value, interface);
                ir.set_logical_type(node, interface);
            }
            None => {
                ir.exprs[node as usize] = instance;
                // The value's type is the class's: a consumer that needs its `FunctionN` casts it.
                ir.set_logical_type(node, Ty::obj_name(internal));
            }
        }
    }
}

/// Declare the class: a field and a constructor parameter per captured value, the function type
/// it implements, and the record its emitter and the representation passes read.
fn declare_class(
    ir: &mut IrFile,
    fid: FunId,
    site: &Site,
    signature: &krusty::types::FnSig,
    captures: &[Capture],
    role: ClassRole,
) -> ClassId {
    let ClassRole {
        default: inline_default,
        scope: inline_scope,
        lambda_origin,
        sam,
        sam_reference,
        class_lambdas,
    } = role;
    let mut class = krusty::ir::IrClass::synthetic(site.class);
    class.superclass = krusty::types::type_name(
        if extends_kotlin_lambda(
            lambda_origin.is_some(),
            sam.is_some(),
            signature.params.len(),
            class_lambdas,
        ) {
            "kotlin/jvm/internal/Lambda"
        } else {
            "java/lang/Object"
        },
    );
    // A lambda nested in another lambda of an inline function is enclosed by that lambda's
    // `invoke`. Every other lambda keeps its recorded scope (including a default lambda's
    // `DefaultFunction` / `DefaultConstructor` enclosure); a copy an expansion wrote directly into
    // an inline function is enclosed by that function.
    class.enclosure = inline_default
        .and_then(|context| context.parent_lambda)
        .or(inline_scope.and_then(|scope| scope.parent_lambda))
        .map(krusty::ir::IrEnclosure::Function)
        .or_else(|| ir.callable_reference_enclosures.get(&site.node).copied())
        .or_else(|| {
            inline_scope
                .filter(|scope| scope.direct)
                .map(|scope| krusty::ir::IrEnclosure::Function(scope.owner))
        });
    match &sam {
        Some(target) => class.interfaces.push_name(target.classifier),
        None => class
            .interfaces
            .push(&krusty::jvm::names::function_interface_internal_name(
                signature.params.len(),
            )),
    }
    for capture in captures {
        // The field keeps the capture's source spelling; the emitter spells its JVM name from
        // `IrLambdaClass::captures`.
        let source = match &capture.capture {
            krusty::ir::IrLambdaCapture::Value { source_name, .. } => source_name.to_string(),
            krusty::ir::IrLambdaCapture::Receiver(_)
            | krusty::ir::IrLambdaCapture::ConstructorReceiver { .. } => "this".to_string(),
        };
        class
            .fields
            .push(IrField::new(source, capture.ty).with_is_final(true));
        class.ctor_args.push(IrCtorArg {
            name: None,
            context_kind: krusty::types::ContextParameterKind::None,
            ty: capture.ty,
            declared_ty: None,
            is_field: false,
            field_index: None,
            has_default: false,
            is_vararg: false,
            type_param: None,
            check: None,
            anonymous_super_forward: None,
            capture: None,
            // These are the lambda's captured values, added by the JVM realization after source
            // constructor lowering. Their exact field order and receiver position live on
            // `IrLambdaClass`; they are not declared value parameters.
            provenance: krusty::ir::IrCtorParameterProvenance::Capture,
            // A `ClassCaptureIdentity` coordinates source local/anonymous-class forwarding. This
            // backend-generated lambda class consumes its already-bound capture list directly.
            capture_identity: None,
        });
    }
    let inline_default_owner = inline_default.and_then(|context| context.direct_owner);
    // Whatever inline function the class is written in, a caller in another package may construct
    // it, so it is public on the JVM; only a non-private owner publishes it in the Kotlin ABI.
    let inline_owner = inline_default
        .map(|context| context.root_owner)
        .or(inline_scope.map(|scope| scope.owner));
    let public_inline = inline_owner.is_some();
    let public_inline_abi =
        inline_owner.is_some_and(|owner| !ir.method_visibility(owner).is_private());
    let requires_reification = inline_owner.is_some_and(|owner| {
        type_requires_reification(ir, owner, site.function_type)
            || builds_reifying_lambda(ir, owner, fid, &mut Default::default())
    });
    let extension_receiver_label = ir
        .lambda_origins
        .get(&fid)
        .and_then(|origin| origin.label.clone());
    class.lambda = Some(krusty::ir::IrLambdaClass {
        // The class is constructed from other packages: a public `inline` caller inlines the
        // default, and a private one still crosses packages inside the module.
        public_inline,
        public_inline_abi,
        // Only a lambda the inline function itself declares; one nested in it is the outer
        // class's code, already mapped.
        inline_origin: inline_default_owner.is_some()
            || inline_scope.is_some_and(|scope| scope.direct),
        requires_reification,
        extension_receiver_label,
        invoke: fid,
        function_type: site.function_type,
        raw_supertype: raw_supertype(ir, fid, signature),
        captures: captures
            .iter()
            .map(|capture| capture.capture.clone())
            .collect(),
        shared_capture_holders: captures
            .iter()
            .enumerate()
            .filter_map(|(ordinal, capture)| {
                capture.shared_holder.map(|holder| {
                    (
                        u32::try_from(ordinal).expect("a lambda capture ordinal fits u32"),
                        holder,
                    )
                })
            })
            .collect(),
        captured_receivers: ir
            .facts(fid)
            .params
            .as_ref()
            .expect("a realized lambda's captures were read from its parameter record")
            .captured_receivers
            .clone(),
        lifting_root: super::lifted_names::lifting_root(ir, fid),
        lifting_scope: super::lifted_names::lifting_scope(ir, fid),
        bridge: krusty::ir::IrInvokeBridge::logical(signature.params.clone(), signature.ret),
        lambda_origin,
        sam,
        sam_reference,
        function_delegate: None,
    });
    ir.add_generated_class(class)
}

/// A temporary identity for a specialized lambda class. `;` cannot occur in a JVM internal name,
/// so the placeholder cannot collide with a source class or be emitted.
fn specialized_lambda_placeholder(facade: &str, function: FunId) -> TypeName {
    krusty::types::type_name(&format!("{facade};specialized-lambda#{function}"))
}

/// Name each specialized lambda class from the caller's final placement, including any
/// continuation class generated for its suspend SAM method.
///
/// Realization runs before lifted names exist, so the class is born under
/// [`specialized_lambda_placeholder`]. Suspend copies are named by their own pass.
pub(super) fn rename_specialized_lambda_classes(
    ir: &mut IrFile,
    facade: &str,
    modes: crate::ir_emit::LambdaModes,
    continuations: crate::reified_anonymous::Continuations<'_>,
) -> krusty::fx_hash::HashMap<TypeName, TypeName> {
    let pending = ir
        .classes
        .iter()
        .enumerate()
        .filter_map(|(class_id, class)| {
            let invoke = class.lambda.as_ref()?.invoke;
            let from = class.fq_name_id();
            (from == specialized_lambda_placeholder(facade, invoke)).then_some((
                class_id as krusty::ir::ClassId,
                invoke,
                from,
            ))
        })
        .collect::<Vec<_>>();
    let mut all_names = krusty::fx_hash::HashMap::default();
    let mut renamed_continuations = Vec::new();
    for (class_id, function, from) in pending {
        let name = crate::ir_emit::lambda_class_names::specialized_name(
            ir,
            function,
            facade,
            crate::ir_emit::LambdaClassLookup::Lowering(modes),
        )
        .expect("a specialized reified lambda retains complete caller provenance");
        let from_str = from.render();
        let to = krusty::types::type_name(&name);
        for (continuation, method_fn) in crate::reified_anonymous::copy_continuations(ir, class_id)
        {
            let placeholder = ir.classes[continuation as usize].fq_name;
            let placeholder_str = placeholder.render();
            let suffix = placeholder_str
                .strip_prefix(&from_str)
                .expect("a specialized lambda's continuation is nested under its placeholder");
            let cont_to = krusty::types::type_name(&format!("{name}{suffix}"));
            all_names.insert(placeholder, cont_to);
            renamed_continuations.push((method_fn, placeholder, cont_to, from, to));
        }
        all_names.insert(from, to);
    }
    ir.remap_classifier_identities(&all_names);
    for (method_fn, from_cont, to_cont, from_host, to_host) in renamed_continuations {
        continuations
            .machines
            .rename_continuation(method_fn, to_cont);
        if let Some(mut metadata) = continuations.metadata.remove(&from_cont) {
            let host = to_host.render();
            metadata.c = host.replace('/', ".");
            metadata.enclosing_class = host;
            continuations.metadata.insert(to_cont, metadata);
        }
        if let Some(path) = ir.declaration_paths.get_mut(&to_cont) {
            let old_prefix = format!("{}.", crate::local_class_names::qualified_name(from_host));
            let new_prefix = format!("{}.", crate::local_class_names::qualified_name(to_host));
            if let Some(rest) = path.strip_prefix(&old_prefix) {
                *path = format!("{new_prefix}{rest}");
            }
        }
    }
    all_names
}

/// Take a lambda that is a class out of its lifting sequence: it is no lifted method, so it takes
/// no number from the lambdas and local functions lifted beside it.
fn unlift(ir: &mut IrFile, fid: FunId) {
    if let Some((sequence, site)) = ir.lifted_functions.remove(&fid) {
        let entry = site.path.last().and_then(|step| {
            ir.lifting_sequences
                .get_mut(&sequence)
                .and_then(|entries| entries.get_mut(&step.position))
        });
        if let Some(entry) = entry {
            entry.lifted = false;
        }
    }
    ir.lifted_names.remove(&fid);
}

/// Make the lifted lambda function the class's `invoke` over the lambda's own parameters, taking
/// no lifted name and checking each non-null reference parameter.
fn become_invoke(
    ir: &mut IrFile,
    fid: FunId,
    class: ClassId,
    captured: usize,
    result: Ty,
    method: String,
) {
    let internal = ir.classes[class as usize].fq_name;
    if let Some(parameters) = ir.facts_mut(fid).params.as_mut() {
        parameters.identities.drain(..captured);
    }
    ir.detach_class_method(fid);
    unlift(ir, fid);
    ir.functions[fid as usize].params.drain(..captured);
    let checks = ir.functions[fid as usize]
        .params
        .iter()
        .map(|ty| {
            super::parameter_assertions::requires_reference_guard(ir, *ty)
                .then_some(krusty::ir::IrParameterCheck::NonNull)
        })
        .collect();
    let function = &mut ir.functions[fid as usize];
    function.param_checks = checks;
    function.name = method;
    function.ret = result;
    function.is_static = false;
    function.dispatch_receiver = Some(internal);
    ir.set_method_visibility(fid, krusty::types::Visibility::Public);
    ir.synthetic_methods.remove(&fid);
    ir.serialization_cache_methods.remove(&fid);
    ir.class_static_local_functions.remove(&fid);
    ir.lambda_own_params_from.remove(&fid);
    ir.lambda_origins.remove(&fid);
    ir.shared_capture_parameters
        .retain(|&(function, _), _| function != fid);
    ir.facts_mut(fid).debug_locals = true;
    // kotlinc writes no nullability annotations on a lambda class's members.
    ir.jvm_nullability_unannotated_methods.insert(fid);
    ir.classes[class as usize].methods.push(fid);
    ir.note_class_method(class, fid);
}

#[cfg(test)]
mod method_domain_tests {
    use super::*;
    use krusty::fir::{FirLiftingSite, FirLiftingStep, SourceFileId};
    use krusty::ir::IrLiftingSequence;
    use krusty::lifting_provenance::LiftingCallableKind;

    #[test]
    fn keeps_exact_nested_coordinates_after_source_provenance_is_consumed() {
        let mut ir = IrFile::default();
        let sequence = IrLiftingSequence {
            source: SourceFileId::from_raw(0),
            owner: "Owner".into(),
            container: "declaration".into(),
        };
        let lambda = FirLiftingStep {
            kind: LiftingCallableKind::Lambda,
            name: None,
            position: 3,
        };
        let local = FirLiftingStep {
            kind: LiftingCallableKind::LocalFunction,
            name: Some("local".into()),
            position: 4,
        };
        for (function, path) in [
            (7, vec![lambda.clone()]),
            (8, vec![lambda, local.clone()]),
            (9, vec![local]),
        ] {
            ir.lifted_functions.insert(
                function,
                (
                    sequence.clone(),
                    FirLiftingSite {
                        owner: sequence.owner.clone(),
                        owner_is_local: false,
                        container: sequence.container.clone(),
                        path: path.into_boxed_slice(),
                        lifted: true,
                        in_parameter_default: false,
                    },
                ),
            );
        }
        ir.runtime_reified_lambda_implementations.insert(7);
        let methods = LambdaMethods::collect(&ir);
        ir.lifted_functions.clear();
        ir.runtime_reified_lambda_implementations.clear();
        assert_eq!(
            methods.functions().collect::<krusty::fx_hash::HashSet<_>>(),
            [7, 8].into_iter().collect()
        );
    }

    #[test]
    fn appends_owned_helpers_without_ordinary_object_members() {
        let mut ir = IrFile::default();
        let mut closure = krusty::ir::IrClass::synthetic(krusty::types::type_name("Closure"));
        closure.lambda = Some(krusty::ir::IrLambdaClass {
            public_inline: false,
            public_inline_abi: false,
            requires_reification: false,
            extension_receiver_label: None,
            inline_origin: false,
            invoke: 3,
            function_type: Ty::fun(vec![], Ty::Unit),
            raw_supertype: false,
            captures: vec![],
            shared_capture_holders: vec![],
            captured_receivers: vec![],
            lifting_root: None,
            lifting_scope: None,
            bridge: krusty::ir::IrInvokeBridge::logical(vec![], Ty::Unit),
            lambda_origin: None,
            sam: None,
            sam_reference: false,
            function_delegate: None,
        });
        closure.methods = vec![3, 4];
        ir.classes.push(closure);
        let mut ordinary =
            krusty::ir::IrClass::synthetic(krusty::types::type_name("OrdinaryObject"));
        ordinary.methods = vec![5];
        ir.classes.push(ordinary);
        let mut methods = LambdaMethods::default();
        methods.include_owned_methods(&ir);
        assert_eq!(
            methods.functions().collect::<krusty::fx_hash::HashSet<_>>(),
            [3, 4].into_iter().collect()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn function(ir: &mut IrFile, body: Option<ExprId>) -> FunId {
        ir.add_fun(krusty::ir::IrFunction {
            name: "f".to_string(),
            params: Vec::new(),
            ret: Ty::Unit,
            body,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        })
    }

    fn lambda(ir: &mut IrFile, impl_fn: FunId) -> ExprId {
        ir.add_expr(IrExpr::Lambda {
            impl_fn,
            arity: 0,
            captures: Vec::new(),
            sam: None,
            inline_body: None,
        })
    }

    #[test]
    fn the_shared_index_answers_as_each_lambdas_own_walk() {
        let mut ir = IrFile::default();
        let first = function(&mut ir, None);
        let second = function(&mut ir, None);
        let unreached = function(&mut ir, None);
        let values = vec![
            lambda(&mut ir, second),
            lambda(&mut ir, first),
            lambda(&mut ir, second),
        ];
        let body = ir.add_expr(IrExpr::Block {
            stmts: values,
            value: None,
        });
        let other_value = lambda(&mut ir, first);
        let other_body = ir.add_expr(IrExpr::Block {
            stmts: vec![other_value],
            value: None,
        });
        // Left behind in the arena by an earlier rewrite: no emitted root reaches it.
        lambda(&mut ir, unreached);
        function(&mut ir, Some(body));
        function(&mut ir, Some(other_body));

        let mut index = ReachableLambdaIndex::default();
        for every_emitted_root in [false, true] {
            for fid in [first, second, unreached] {
                assert_eq!(
                    index.reachable(&ir, fid, every_emitted_root),
                    reachable_lambdas(&ir, fid, every_emitted_root),
                );
            }
        }
        assert_eq!(index.reachable(&ir, first, true).len(), 2);
        assert_eq!(index.reachable(&ir, second, true).len(), 2);
        assert!(index.reachable(&ir, unreached, true).is_empty());
    }

    #[test]
    fn default_lambda_classes_keep_recorded_default_enclosure() {
        let mut ir = IrFile::default();
        let owner = function(&mut ir, None);
        let non_inline_lambda = function(&mut ir, None);
        let inline_lambda = function(&mut ir, None);
        let nested_lambda = function(&mut ir, None);
        for fid in [non_inline_lambda, inline_lambda, nested_lambda] {
            ir.facts_mut(fid).params = Some(krusty::ir::FnParamInfo::source_names(Vec::new()));
        }
        let non_inline_node = lambda(&mut ir, non_inline_lambda);
        let inline_node = lambda(&mut ir, inline_lambda);
        let nested_node = lambda(&mut ir, nested_lambda);

        let default_enclosure = krusty::ir::IrEnclosure::DefaultFunction(owner);
        for node in [non_inline_node, inline_node, nested_node] {
            ir.callable_reference_enclosures
                .insert(node, default_enclosure);
        }

        let signature = krusty::types::FnSig {
            params: Vec::new(),
            ret: Ty::Unit,
            context_count: 0,
            has_receiver: false,
            suspend: false,
            annotations: Vec::new(),
        };
        let function_type = Ty::fun(Vec::new(), Ty::Unit);
        let site = |node, name| Site {
            node,
            template_copies: Vec::new(),
            class: krusty::types::type_name(name),
            function_type,
            captures: Vec::new(),
        };

        let non_inline_class = declare_class(
            &mut ir,
            non_inline_lambda,
            &site(non_inline_node, "SampleKt$nonInline$1"),
            &signature,
            &[],
            ClassRole::default(),
        );
        let inline_class = declare_class(
            &mut ir,
            inline_lambda,
            &site(inline_node, "SampleKt$inline$1"),
            &signature,
            &[],
            ClassRole {
                default: Some(InlineDefaultClassContext {
                    root_owner: owner,
                    direct_owner: Some(owner),
                    parent_lambda: None,
                }),
                ..ClassRole::default()
            },
        );
        let nested_class = declare_class(
            &mut ir,
            nested_lambda,
            &site(nested_node, "SampleKt$inline$1$1"),
            &signature,
            &[],
            ClassRole {
                default: Some(InlineDefaultClassContext {
                    root_owner: owner,
                    direct_owner: None,
                    parent_lambda: Some(inline_lambda),
                }),
                ..ClassRole::default()
            },
        );

        assert_eq!(
            ir.classes[non_inline_class as usize].enclosure,
            Some(default_enclosure)
        );
        assert_eq!(
            ir.classes[inline_class as usize].enclosure,
            Some(default_enclosure)
        );
        assert_eq!(
            ir.classes[nested_class as usize].enclosure,
            Some(krusty::ir::IrEnclosure::Function(inline_lambda))
        );
    }
}
