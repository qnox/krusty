//! Inline functions the unit's bodies call.
//!
//! kotlinc expands each call of an inline function of a library it links, which a library compiled
//! before Kotlin 2.4.20 still serializes as a call. The unit lowers such a function from its
//! serialized body like any other, keeps it out of the emitted program, and expands every call of
//! it from that lowered body, as common lowering expands a call of an inline function it compiles.
//! A lambda the call passes for a parameter the function inlines is not created: each invocation
//! of the parameter in the copied body is expanded from the lambda's own body instead.

use crate::fir::ExternalCallableId;
use crate::fx_hash::{HashMap, HashSet};

use crate::inline_expansion::{InlineBodySplice, InlineOperand, SplicedResult};
use crate::ir::{Callee, ExprId, FunId, IrExpr, IrFile, IrTypeOp};
use crate::libraries::{KlibBodyCallable, KlibDependencyCallable};
use crate::metadata::id_signature::KlibDeclarationSignature;
use crate::metadata::klib_ir::tree::{KlibIrArena, KlibIrFunction};
use crate::types::{stored_value_ty, InlineExpansionMode, Ty, TyKind, TypeName};

use super::super::decline::KlibBodyDeclineReason;
use super::super::function_lowering::{function_header, prepared_inline_header, FunctionHeader};
use super::super::inline_templates::compiled_expansion_modes;

/// Whether the serialized `function` is inline: every call of it is expanded, never made.
pub(super) fn declares_inline(function: &KlibIrFunction) -> bool {
    function.base.flags & crate::metadata::function_flags::IS_INLINE != 0
}

impl<'s> super::Linker<'_, 's> {
    /// The function a call of the top-level `declaration` links to, declared when this unit has not
    /// yet. A call of an inline function expands from the copy its library prepared, whose header
    /// is the selected declaration's, and otherwise from its serialized body: a suspend one's
    /// `suspendCoroutineUninterceptedOrReturn` is then the suspension point of each body it is
    /// expanded into.
    pub(super) fn top_level_callee(
        &mut self,
        ir: &mut IrFile,
        identity: &KlibDependencyCallable,
        selected: Option<KlibBodyCallable<'s>>,
        arena: &'s KlibIrArena,
        declaration: &'s KlibIrFunction,
    ) -> Result<FunId, KlibBodyDeclineReason> {
        let copy = self.sources.callees.expansion_copy(identity, declaration);
        match (self.functions.get(identity).copied(), copy) {
            (Some(function), _) => {
                // The function was declared under another lowering's selection, or from its
                // header alone; this lowering's selection must describe it too.
                if let Some(selected) = selected {
                    match copy {
                        Some((arena, copy)) => {
                            prepared_inline_header(
                                selected,
                                selected.type_parameters(),
                                self.sources.declarations,
                                self.sources.bodies,
                                arena,
                                copy,
                            )?;
                        }
                        None => {
                            function_header(Some(selected), arena, declaration)?;
                        }
                    }
                }
                Ok(function)
            }
            (None, Some((arena, copy))) => {
                let selected = selected.ok_or(KlibBodyDeclineReason::UnsupportedOperation(
                    "a call of a suspend inline function without a selected declaration",
                ))?;
                let header = prepared_inline_header(
                    selected,
                    selected.type_parameters(),
                    self.sources.declarations,
                    self.sources.bodies,
                    arena,
                    copy,
                )?;
                self.declare_with_header(ir, identity, Some(selected), arena, copy, header)
            }
            (None, None) => self.declare(ir, identity, selected, arena, declaration),
        }
    }

    /// Whether a call this unit links to a function realized outside it (another unit's export)
    /// calls a `suspend` declaration, as the provider's record of it says.
    pub(super) fn external_is_suspend(&self, target: ExternalCallableId) -> bool {
        self.sources
            .declarations
            .external_callable(target)
            .is_some_and(|realization| realization.callable.suspend)
    }
}

impl super::super::body_lowering::termination::InlineCompletion for super::Linker<'_, '_> {
    /// Whether `callee` is an inline function the unit expands whose serialized body never
    /// reaches its end, so that no expansion of it does.
    fn inline_never_completes(&self, callee: &crate::metadata::klib_ir::KlibIrSymbol) -> bool {
        let identity = match &callee.signature {
            crate::metadata::klib_ir::KlibIrSignature::Public(signature) => {
                let Ok(identity) = self.callee_identity(signature) else {
                    return false;
                };
                identity
            }
            // A top-level function private to its file is the declaration of its own tree, as
            // atomicfu's generated `loop` helper of a top-level `inline` function is.
            &crate::metadata::klib_ir::KlibIrSignature::FileLocal { file, slot } => {
                match self.file_local_origin(file, slot) {
                    super::KlibCalleeOrigin::Exact(
                        identity @ super::KlibDependencyCallable {
                            declaration: KlibDeclarationSignature::FileLocal { .. },
                            ..
                        },
                    ) => identity,
                    _ => return false,
                }
            }
            _ => return false,
        };
        let Some((arena, function)) = self.sources.bodies.function(&identity) else {
            return false;
        };
        !function.constructor
            && declares_inline(function)
            && super::super::body_lowering::termination::never_completes(arena, function, self)
    }
}

/// A function the unit lowered from its serialized body, with the selected declaration it was
/// lowered for, that is declared as an inline callee when it is inline.
pub(super) struct Candidate<'a, 's> {
    declared: FunId,
    function: &'a KlibIrFunction,
    header: &'a FunctionHeader,
    selected: Option<KlibBodyCallable<'s>>,
}

impl<'a, 's> Candidate<'a, 's> {
    pub(super) fn new(
        declared: FunId,
        function: &'a KlibIrFunction,
        header: &'a FunctionHeader,
        selected: Option<KlibBodyCallable<'s>>,
    ) -> Self {
        Self {
            declared,
            function,
            header,
            selected,
        }
    }

    /// Declare it, which is `identity`, as one the unit expands at each call, unless it is the
    /// selected `root`: the root is lowered as the declaration it is, and a call of an inline
    /// callee is expanded.
    pub(super) fn declare(
        &self,
        ir: &mut IrFile,
        root: Option<KlibBodyCallable<'_>>,
        identity: &KlibDependencyCallable,
        is_interface: &mut dyn FnMut(TypeName) -> Result<bool, KlibBodyDeclineReason>,
    ) -> Result<(), KlibBodyDeclineReason> {
        let root = root.is_some_and(|root| root.identity() == identity);
        // A reified type parameter has no value outside an expansion: the header admits it only
        // for a body every call expands.
        if root
            && self
                .function
                .type_parameters
                .iter()
                .any(|parameter| parameter.is_reified())
        {
            return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
                "reified type parameters",
            ));
        }
        if root || !declares_inline(self.function) {
            return Ok(());
        }
        let Self {
            declared,
            function,
            header,
            selected,
        } = *self;
        declare(ir, declared, function, header, selected, is_interface)
    }
}

/// Declare `function`, lowered from the serialized inline `declaration` with `header`, as one the
/// unit expands at each call. The `selected` declaration records the `crossinline`/`noinline`
/// modifiers of its value parameters, which decide the parameters whose lambdas are expanded, and
/// the type parameters a call binds. A form whose expansion is not modelled declines the call.
pub(super) fn declare(
    ir: &mut IrFile,
    function: FunId,
    declaration: &KlibIrFunction,
    header: &FunctionHeader,
    selected: Option<KlibBodyCallable<'_>>,
    is_interface: &mut dyn FnMut(TypeName) -> Result<bool, KlibBodyDeclineReason>,
) -> Result<(), KlibBodyDeclineReason> {
    let modifiers = match selected {
        Some(selected) => selected.inline_modifiers().to_vec(),
        // A declaration no provider records, a private one, writes its modifiers in its own
        // serialized parameters.
        None => declaration
            .context_parameters
            .iter()
            .chain(&declaration.regular_parameters)
            .map(|parameter| parameter.inline_modifier())
            .collect(),
    };
    let (modifiers, modes) = compiled_expansion_modes(header, &modifiers, selected)?;
    let info = ir
        .facts_mut(function)
        .params
        .as_mut()
        .expect("a declared function publishes its parameters");
    info.inline_modifiers = modifiers;
    info.expansion_modes = modes;
    if !declaration.type_parameters.is_empty() {
        sign_type_parameters(
            ir,
            function,
            declaration,
            header.type_parameters(),
            selected,
            is_interface,
        )?;
    }
    ir.inline_fns.insert(function);
    ir.inline_only_fns.insert(function);
    Ok(())
}

/// Record the type parameters of the generic inline `function`, as checked FIR records a source
/// declaration's: the identities a call binds and the reified ones a target patches.
pub(super) fn sign_type_parameters(
    ir: &mut IrFile,
    function: FunId,
    declaration: &KlibIrFunction,
    types: &super::super::klib_types::KlibTypeParameters,
    selected: Option<KlibBodyCallable<'_>>,
    is_interface: &mut dyn FnMut(TypeName) -> Result<bool, KlibBodyDeclineReason>,
) -> Result<(), KlibBodyDeclineReason> {
    // A declaration no provider records, a private one, binds the formals its own header mints
    // and writes which of them are reified in its own serialized type parameters.
    let (formals, reified) = match selected {
        Some(selected) => (
            selected.type_parameters().to_vec(),
            selected.reified_type_parameter_ordinals().to_vec(),
        ),
        None => {
            let mut formals = Vec::with_capacity(declaration.type_parameters.len());
            for serialized in &declaration.type_parameters {
                formals.push(types.bound(&serialized.base.symbol).ok_or_else(|| {
                    KlibBodyDeclineReason::SignatureMismatch(
                        "the inline function's header binds no formal for a type parameter"
                            .to_owned(),
                    )
                })?);
            }
            let reified = (0..)
                .zip(&declaration.type_parameters)
                .filter(|(_, serialized)| serialized.is_reified())
                .map(|(ordinal, _)| ordinal)
                .collect();
            (formals, reified)
        }
    };
    if formals.len() != declaration.type_parameters.len()
        || reified
            .iter()
            .any(|&ordinal| ordinal as usize >= formals.len())
    {
        return Err(KlibBodyDeclineReason::SignatureMismatch(
            "the inline function's type parameters are not parallel to its selected formals"
                .to_owned(),
        ));
    }
    let mut type_params = Vec::with_capacity(formals.len());
    for (index, (formal, serialized)) in
        formals.iter().zip(&declaration.type_parameters).enumerate()
    {
        let TyKind::TyParam(semantic, _) = formal.kind() else {
            return Err(KlibBodyDeclineReason::SignatureMismatch(format!(
                "the type parameter `{}` is selected as {formal:?}",
                serialized.name
            )));
        };
        let mut bounds = Vec::new();
        for &bound in types.declared_bounds(semantic.as_str()).unwrap_or_default() {
            // The implicit `Any?` bound is no declared constraint.
            if bound == Ty::nullable(Ty::obj("kotlin/Any")) {
                continue;
            }
            // A bound naming another type parameter names no classifier.
            let interface = match bound.non_null().kotlin_class_internal() {
                Some(classifier) => is_interface(classifier)?,
                None => false,
            };
            bounds.push((bound, interface));
        }
        let erased_upper_bound = crate::ir::erased_upper_bound(&bounds);
        type_params.push(crate::ir::IrTypeParameter {
            name: serialized.name.clone(),
            semantic_name: semantic.as_str().to_owned(),
            bounds,
            // Kotlin declares no variance on a function's type parameter.
            variance: crate::types::TypeVariance::Invariant,
            reified: reified.contains(&(index as u32)),
            captured_from_enclosing: false,
            erased_upper_bound,
        });
    }
    let declared = &ir.functions[function as usize];
    let signature = crate::ir::IrGenericSig {
        type_params,
        params: declared.params.clone(),
        ret: Some(declared.ret),
        supers: Vec::new(),
    };
    ir.signatures.insert(function, signature);
    Ok(())
}

/// Expand every call of an inline function of the unit among the expressions from `first` on,
/// including the calls a copied body itself makes, without rewriting expressions from earlier
/// lowerings.
pub(in super::super) fn expand_calls_from(
    ir: &mut IrFile,
    first: usize,
) -> Result<(), KlibBodyDeclineReason> {
    let mut sites = Vec::new();
    for site in first as ExprId..ir.exprs.len() as ExprId {
        if inline_callee(ir, site)?.is_some() {
            sites.push(site);
        }
    }
    if sites.is_empty() {
        return Ok(());
    }
    let mut expansion = Expansion {
        next_temporary: crate::inline_expansion::fresh_value_base(ir),
        stack: HashSet::default(),
        definition_stacks: HashMap::default(),
        lambdas: HashMap::default(),
        blocks: HashSet::default(),
        prepared: HashSet::default(),
        passed_on: HashSet::default(),
    };
    // An inline function's own calls are expanded in its body before any call of it is.
    let mut functions = sites
        .iter()
        .filter_map(|site| inline_callee(ir, *site).ok().flatten())
        .collect::<Vec<_>>();
    functions.sort_unstable();
    functions.dedup();
    for function in functions {
        expansion.prepare(ir, function)?;
    }
    for site in sites {
        expansion.call(ir, site)?;
    }
    // Every lambda passed for an inlined parameter now runs only as the copies of its body. Its
    // expression stays in the arena, orphaned, with the implementation consumed, as checked FIR
    // lowering leaves a lambda it spliced into an inline caller: no target creates it.
    //
    // A lambda created by the body of an inline function is a template of that body: a later
    // expansion of the function, for another call or another root of the unit, splices it again.
    // Its body stays, and the function stays out of every target as an inline-only one.
    let templates = lambdas_of_inline_bodies(ir);
    for function in expansion
        .lambdas
        .into_values()
        .map(|lambda| lambda.function)
        .chain(expansion.blocks)
    {
        if templates.contains(&function) {
            ir.inline_only_fns.insert(function);
        } else {
            ir.functions[function as usize].body = None;
        }
    }
    Ok(())
}

/// The implementations of the lambdas the bodies of the unit's inline functions create.
fn lambdas_of_inline_bodies(ir: &IrFile) -> HashSet<FunId> {
    let mut created = HashSet::default();
    let mut seen = HashSet::default();
    // A default of an inline function's parameter is copied into each call that omits it, and the
    // lambda it writes is the one implementation they all expand.
    let mut pending: Vec<ExprId> = ir
        .inline_only_fns
        .iter()
        .flat_map(|function| {
            let body = ir
                .functions
                .get(*function as usize)
                .and_then(|function| function.body);
            let defaults = ir
                .param_defaults(*function)
                .into_iter()
                .flatten()
                .flatten()
                .copied();
            body.into_iter().chain(defaults)
        })
        .collect();
    while let Some(expression) = pending.pop() {
        if !seen.insert(expression) {
            continue;
        }
        if let IrExpr::Lambda { impl_fn, .. } = ir.expr(expression) {
            created.insert(*impl_fn);
        }
        crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    created
}

/// The inline function of the unit `site` calls, when it is such a call. A call that leaves
/// arguments to the function's defaults is one too: the expansion runs each default in place.
fn inline_callee(ir: &IrFile, site: ExprId) -> Result<Option<FunId>, KlibBodyDeclineReason> {
    let IrExpr::Call { callee, .. } = ir.expr(site) else {
        return Ok(None);
    };
    match **callee {
        Callee::Local { function, .. } | Callee::LocalWithDefaults { function, .. } => {
            Ok(ir.inline_only_fns.contains(&function).then_some(function))
        }
        _ => Ok(None),
    }
}

/// The expansion modes of the inline function `callee`: a callee that records none cannot be
/// walked, which is a decline, not an absence of inlined arguments.
fn recorded_expansion_modes(
    ir: &IrFile,
    callee: FunId,
) -> Result<&[InlineExpansionMode], KlibBodyDeclineReason> {
    ir.inline_expansion_modes(callee).ok_or_else(|| {
        KlibBodyDeclineReason::SignatureMismatch(
            "an inline function records no expansion mode for its parameters".to_owned(),
        )
    })
}

/// A lambda passed for an inlined parameter: its implementation and the caller's locals holding
/// the values it captured.
#[derive(Clone)]
struct InlinedLambda {
    function: FunId,
    captures: Vec<u32>,
    /// The type arguments the lambda's body reads. A default lambda belongs to the inline function
    /// it is a default of, so its body names that function's type parameters, which the call
    /// expanding the default binds; a lambda a caller passes names the caller's own.
    bindings: TypeBindings,
}

/// The type arguments an expanded body reads, by the type parameter they bind.
#[derive(Clone, Default)]
struct TypeBindings {
    arguments: HashMap<String, Ty>,
    reified: HashMap<String, Ty>,
}

/// The state of the expansions of one unit.
struct Expansion {
    next_temporary: u32,
    /// The inline functions and lambdas whose expansion is in progress.
    stack: HashSet<FunId>,
    /// The expansions in progress where each inlined lambda was written. A lambda's body runs in
    /// its callee's expansion, but it belongs to the caller: a call in it is recursive only through
    /// what was being expanded where the lambda is written.
    definition_stacks: HashMap<FunId, HashSet<FunId>>,
    /// The local each inlined parameter's lambda stands in, by the slot the copied bodies read.
    lambdas: HashMap<u32, InlinedLambda>,
    /// The unintercepted suspension blocks expanded into the bodies that suspend through them.
    blocks: HashSet<FunId>,
    /// The inline functions whose own calls are expanded in their bodies.
    prepared: HashSet<FunId>,
    /// While an inline function's body is prepared, its parameters that a call passes a lambda
    /// for. One passed on to another inline call keeps standing in for that lambda, and each
    /// invocation of it is expanded once the function is.
    passed_on: HashSet<u32>,
}

impl Expansion {
    /// Expand the call `site` of an inline function, and then the calls and lambda invocations its
    /// copied body makes.
    fn call(&mut self, ir: &mut IrFile, site: ExprId) -> Result<(), KlibBodyDeclineReason> {
        let Some(function) = inline_callee(ir, site)? else {
            return Ok(());
        };
        let IrExpr::Call {
            callee,
            dispatch_receiver,
            args,
            ..
        } = ir.expr(site).clone()
        else {
            unreachable!("the site was proved to be a call")
        };
        let omitted = match &*callee {
            Callee::LocalWithDefaults { defaults, .. } => defaults.to_vec(),
            _ => Vec::new(),
        };
        let modes = ir
            .inline_expansion_modes(function)
            .map(<[_]>::to_vec)
            .ok_or_else(|| {
                KlibBodyDeclineReason::SignatureMismatch(
                    "an inline function publishes no expansion mode for each parameter".to_owned(),
                )
            })?;
        if modes.len() != args.len() + omitted.len() {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "an inline call's arguments disagree with its function's parameters".to_owned(),
            ));
        }
        let mut statements = Vec::new();
        let mut lambdas = Vec::new();
        let mut operands = Vec::new();
        let ordinal_base = usize::from(dispatch_receiver.is_some());
        // Only closures left after preparing the callee are created at runtime.
        self.prepare(ir, function)?;
        let body = Self::body(ir, function)?;
        let modifiers = ir
            .facts(function)
            .params
            .as_ref()
            .map(|info| info.inline_modifiers.clone())
            .unwrap_or_default();
        // A default reads the parameters before it, so a call that omits one binds every value it
        // supplies to a local the default is rehomed onto. These are the locals, in parameter
        // order, with the dispatch receiver first.
        let mut frame = Vec::new();
        let omits = !omitted.is_empty();
        if let Some(receiver) = dispatch_receiver {
            if omits {
                let ty = ir.functions[function as usize]
                    .dispatch_receiver
                    .map(Ty::obj_name)
                    .ok_or_else(|| {
                        KlibBodyDeclineReason::SignatureMismatch(
                            "an inline call has a receiver its function lacks".to_owned(),
                        )
                    })?;
                let slot = self.declare(ir, &mut statements, ty, receiver)?;
                frame.push(slot);
                operands.push(InlineOperand::Slot(slot));
            } else {
                operands.push(InlineOperand::Value(receiver));
            }
        }
        let bindings = Self::bindings(ir, site);
        let defaults = if omits {
            if ir.param_defaults_stub_only(function) {
                return Err(KlibBodyDeclineReason::UnsupportedOperation(
                    "a call leaving arguments to the defaults of an inline function that declares none",
                ));
            }
            ir.param_defaults(function).cloned().unwrap_or_default()
        } else {
            Vec::new()
        };
        let mut supplied = args.into_iter();
        for (ordinal, mode) in modes.into_iter().enumerate() {
            let parameter = ir.functions[function as usize].params.get(ordinal).copied();
            let ordinal_id = u32::try_from(ordinal).expect("a parameter list fits u32");
            // A `crossinline` parameter the body hands on as a value, as an object literal
            // captures it, is created: only a parameter the body invokes is expanded in place.
            let crossinline =
                modifiers.get(ordinal) == Some(&crate::types::InlineParameterModifier::Crossinline);
            let slot_in_body = (ordinal_base + ordinal) as u32;
            // A parameter the body hands to another inline function's crossinline parameter, which
            // that function keeps as a value, is created here as well.
            let spliced = mode == InlineExpansionMode::Splice
                && !((crossinline && used_as_value(ir, body, slot_in_body))
                    || lambda_captures(ir, body, slot_in_body)?)
                && !passed_to_retained_crossinline(ir, body, slot_in_body, &mut Vec::new())?;
            let slot = if omitted.contains(&ordinal_id) {
                let default = defaults.get(ordinal).copied().flatten().ok_or_else(|| {
                    KlibBodyDeclineReason::SignatureMismatch(
                        "an inline call omits an argument its function gives no default".to_owned(),
                    )
                })?;
                let copy = self.default_copy(ir, default, &frame, &bindings)?;
                if spliced && matches!(ir.expr(copy), IrExpr::Lambda { sam: None, .. }) {
                    let slot = self.lambda(ir, copy, &mut statements)?;
                    if let Some(lambda) = slot.and_then(|slot| self.lambdas.get_mut(&slot)) {
                        lambda.bindings = bindings.clone();
                    }
                    slot
                } else {
                    let ty = parameter.ok_or_else(|| {
                        KlibBodyDeclineReason::SignatureMismatch(
                            "an inline call omits a parameter its function lacks".to_owned(),
                        )
                    })?;
                    let ty = crate::types::ty_subst_keep_unbound(ty, &bindings.arguments);
                    Some(self.declare(ir, &mut statements, ty, copy)?)
                }
            } else {
                let argument = supplied.next().ok_or_else(|| {
                    KlibBodyDeclineReason::SignatureMismatch(
                        "an inline call's arguments disagree with its function's parameters"
                            .to_owned(),
                    )
                })?;
                let lambda = if spliced {
                    self.lambda(ir, argument, &mut statements)?
                } else {
                    None
                };
                match (lambda, omits, parameter) {
                    (Some(slot), ..) => Some(slot),
                    (None, true, Some(ty)) => {
                        let ty = crate::types::ty_subst_keep_unbound(ty, &bindings.arguments);
                        Some(self.declare(ir, &mut statements, ty, argument)?)
                    }
                    (None, ..) => {
                        operands.push(InlineOperand::Value(argument));
                        continue;
                    }
                }
            };
            let slot = slot.ok_or(KlibBodyDeclineReason::UnsupportedOperation(
                "an omitted inline parameter whose default is not a value",
            ))?;
            if self.lambdas.contains_key(&slot) {
                lambdas.push(slot);
            }
            frame.push(slot);
            operands.push(InlineOperand::Slot(slot));
        }
        let expanded = self.splice(ir, site, function, operands, statements)?;
        // Only an invocation of an inlined parameter is expanded; any other use would need the
        // lambda as an object, which the call never creates.
        if lambdas
            .iter()
            .filter(|slot| !self.passed_on.contains(slot))
            .any(|slot| reads(ir, expanded, *slot))
        {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "an inline function's lambda parameter used other than by invoking it",
            ));
        }
        Ok(())
    }

    /// The local an inlined parameter's `argument` stands in, with the declarations of the values
    /// it captures appended to `statements`, when the argument is a lambda.
    fn lambda(
        &mut self,
        ir: &mut IrFile,
        argument: ExprId,
        statements: &mut Vec<ExprId>,
    ) -> Result<Option<u32>, KlibBodyDeclineReason> {
        let argument = without_function_coercions(ir, argument);
        let lambda = match ir.expr(argument).clone() {
            // A parameter of an enclosing expansion passed on keeps standing in its lambda.
            IrExpr::GetValue(slot)
                if self.lambdas.contains_key(&slot) || self.passed_on.contains(&slot) =>
            {
                return Ok(Some(slot));
            }
            IrExpr::Lambda {
                impl_fn,
                captures,
                sam: None,
                ..
            } => {
                let types = ir.functions[impl_fn as usize].params.clone();
                let mut slots = Vec::with_capacity(captures.len());
                for (ordinal, (capture, ty)) in captures.into_iter().zip(types).enumerate() {
                    // A captured `var` reaches the lambda as its shared cell. The expansion reads
                    // that cell in place, as an inlined checked lambda does: copying the holder
                    // into a temporary of the element's type would read it as a value.
                    if let Some(slot) = shared_capture_slot(ir, impl_fn, ordinal, capture)? {
                        slots.push(slot);
                        continue;
                    }
                    // A captured parameter that stands in for a lambda keeps standing in for it,
                    // so that the lambda's invocations of it are expanded too.
                    if let IrExpr::GetValue(captured) = *ir.expr(capture) {
                        if self.lambdas.contains_key(&captured)
                            || self.passed_on.contains(&captured)
                        {
                            slots.push(captured);
                            continue;
                        }
                    }
                    let slot = self.temporary()?;
                    statements.push(ir.add_expr(IrExpr::Variable {
                        index: slot,
                        ty: stored_value_ty(ty),
                        init: Some(capture),
                        named: false,
                    }));
                    slots.push(slot);
                }
                // The lambda is expanded at each invocation, never created.
                ir.inline_only_fns.insert(impl_fn);
                self.definition_stacks
                    .entry(impl_fn)
                    .or_insert_with(|| self.stack.clone());
                InlinedLambda {
                    function: impl_fn,
                    captures: slots,
                    bindings: TypeBindings::default(),
                }
            }
            _ => return Ok(None),
        };
        let slot = self.temporary()?;
        self.lambdas.insert(slot, lambda);
        Ok(Some(slot))
    }

    /// The type arguments the call `site` binds.
    fn bindings(ir: &IrFile, site: ExprId) -> TypeBindings {
        TypeBindings {
            arguments: ir
                .inline_call_type_arguments
                .get(&site)
                .map(|arguments| arguments.iter().cloned().collect())
                .unwrap_or_default(),
            reified: ir
                .reified_call_subst
                .get(&site)
                .map(|arguments| arguments.iter().cloned().collect())
                .unwrap_or_default(),
        }
    }

    /// Declare a fresh local of type `ty` initialized by `init`, and return its slot.
    fn declare(
        &mut self,
        ir: &mut IrFile,
        statements: &mut Vec<ExprId>,
        ty: Ty,
        init: ExprId,
    ) -> Result<u32, KlibBodyDeclineReason> {
        let slot = self.temporary()?;
        statements.push(ir.add_expr(IrExpr::Variable {
            index: slot,
            ty: stored_value_ty(ty),
            init: Some(init),
            named: false,
        }));
        Ok(slot)
    }

    /// A copy of the checked `default` of an omitted parameter, moved into the caller's numbering:
    /// the parameters before it are the locals `frame`, and its own locals sit above the caller's.
    fn default_copy(
        &mut self,
        ir: &mut IrFile,
        default: ExprId,
        frame: &[u32],
        bindings: &TypeBindings,
    ) -> Result<ExprId, KlibBodyDeclineReason> {
        let declined = || {
            KlibBodyDeclineReason::SignatureMismatch(
                "a default of an inline function cannot be expanded at its call".to_owned(),
            )
        };
        let (copy, cloned) = crate::ir::clone_expression_dag(ir, default);
        let mut copies = cloned.values().copied().collect::<Vec<_>>();
        copies.sort_unstable();
        for copied in copies {
            crate::inline_expansion::specialize_inline_copy(
                ir,
                copied,
                &bindings.arguments,
                &bindings.reified,
            )
            .ok_or_else(declined)?;
        }
        let locals = crate::inline_expansion::rehome_inline_body_values(
            ir,
            copy,
            frame,
            self.next_temporary,
        )
        .ok_or_else(declined)?;
        self.next_temporary = self
            .next_temporary
            .checked_add(locals)
            .ok_or_else(declined)?;
        Ok(copy)
    }

    /// Expand the invocation `site` of the lambda `lambda` from the lambda's body.
    fn invocation(
        &mut self,
        ir: &mut IrFile,
        site: ExprId,
        lambda: InlinedLambda,
        args: Vec<ExprId>,
    ) -> Result<(), KlibBodyDeclineReason> {
        let operands = lambda
            .captures
            .iter()
            .map(|slot| InlineOperand::Slot(*slot))
            .chain(args.into_iter().map(InlineOperand::Value))
            .collect();
        let written = self.definition_stacks.get(&lambda.function).cloned();
        let running = written.map(|written| std::mem::replace(&mut self.stack, written));
        let expanded = self.prepare_lambda(ir, &lambda).and_then(|()| {
            self.splice_bound(
                ir,
                site,
                lambda.function,
                operands,
                Vec::new(),
                &lambda.bindings,
            )
        });
        if let Some(running) = running {
            self.stack = running;
        }
        expanded?;
        Ok(())
    }

    /// Replace `site` with the expansion of `function`'s body for `operands` after `statements`,
    /// then expand the calls and invocations the copy makes. Returns the expansion.
    fn splice(
        &mut self,
        ir: &mut IrFile,
        site: ExprId,
        function: FunId,
        operands: Vec<InlineOperand>,
        statements: Vec<ExprId>,
    ) -> Result<ExprId, KlibBodyDeclineReason> {
        let bindings = Self::bindings(ir, site);
        self.splice_bound(ir, site, function, operands, statements, &bindings)
    }

    /// [`Self::splice`] with the type arguments `bindings` the copied body reads.
    fn splice_bound(
        &mut self,
        ir: &mut IrFile,
        site: ExprId,
        function: FunId,
        operands: Vec<InlineOperand>,
        mut statements: Vec<ExprId>,
        bindings: &TypeBindings,
    ) -> Result<ExprId, KlibBodyDeclineReason> {
        if !self.stack.insert(function) {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a recursive inline function",
            ));
        }
        if ir.inline_expansion_modes(function).is_some() {
            self.prepare(ir, function)?;
        }
        let body = Self::body(ir, function)?;
        let spliced = crate::inline_expansion::splice_inline_body(
            ir,
            InlineBodySplice {
                function,
                body,
                operands,
                bindings: &bindings.arguments,
                reified_bindings: &bindings.reified,
                statement: false,
                label_prefix: "$klib_inline$",
            },
            &mut self.next_temporary,
        )
        .map_err(|failure| {
            KlibBodyDeclineReason::SignatureMismatch(format!(
                "an inline function body cannot be expanded at its call: {failure:?} {}",
                ir.functions[function as usize].name
            ))
        })?;
        statements.extend(spliced.statements);
        let value = match spliced.produced {
            SplicedResult::Value(value) => value,
            SplicedResult::Statement(statement) => {
                statements.push(statement);
                ir.add_expr(IrExpr::UnitInstance)
            }
        };
        ir.exprs[site as usize] = IrExpr::Block {
            stmts: statements,
            value: Some(value),
        };
        ir.inline_regions.insert(site);
        // The site is no longer a call: the suspensions of the expanded body are its own points.
        ir.suspend_calls.remove(&site);
        let mut copies = spliced.copies.into_values().collect::<Vec<_>>();
        copies.sort_unstable();
        // A lambda the body keeps as a value is the declaration's own implementation, which still
        // names the declaration's reified parameters: each expansion gets its own, as an inline
        // function's expansion does in source.
        crate::inline_expansion::specialize_dependency_lambdas(
            ir,
            &copies,
            function,
            &bindings.arguments,
            &bindings.reified,
        );
        for copy in copies {
            if inline_callee(ir, copy)?.is_some() {
                self.call(ir, copy)?;
            } else if let Some((lambda, args)) = self.invoked(ir, copy) {
                self.invocation(ir, copy, lambda, args)?;
            } else if ir.is_unintercepted_suspension(copy) {
                self.suspension_block(ir, copy, bindings)?;
            }
        }
        self.stack.remove(&function);
        Ok(site)
    }

    /// Expand the calls the inlined `lambda` makes in its own body, once, before its body is
    /// expanded at an invocation, as [`Self::prepare`] does for an inline function. A lambda
    /// passed to one of them is then expanded inside this lambda, and a `return` from this lambda
    /// in it is this lambda's own return, which leaves each expansion of the lambda's body. Were
    /// the calls expanded after the body, the frame the body's expansion builds would already be
    /// closed and such a return would leave the function around it.
    fn prepare_lambda(
        &mut self,
        ir: &mut IrFile,
        lambda: &InlinedLambda,
    ) -> Result<(), KlibBodyDeclineReason> {
        if !self.prepared.insert(lambda.function) {
            return Ok(());
        }
        // The captured values that stand in for lambdas are this body's parameters of the same
        // ordinals. One passed on keeps standing in for its lambda.
        let parameters = lambda
            .captures
            .iter()
            .enumerate()
            .filter(|(_, slot)| self.lambdas.contains_key(slot) || self.passed_on.contains(slot))
            .map(|(ordinal, _)| u32::try_from(ordinal).expect("a lambda has few captures"))
            .collect::<HashSet<_>>();
        let mut sites = Vec::new();
        let mut pending = vec![Self::body(ir, lambda.function)?];
        let mut seen = HashSet::default();
        while let Some(expression) = pending.pop() {
            if !seen.insert(expression) {
                continue;
            }
            if inline_callee(ir, expression)?.is_some() {
                sites.push(expression);
            }
            crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
        }
        if sites.is_empty() {
            return Ok(());
        }
        sites.sort_unstable();
        let enclosing = std::mem::replace(&mut self.passed_on, parameters);
        let entered = self.stack.insert(lambda.function);
        let prepared = sites.into_iter().try_for_each(|site| self.call(ir, site));
        if entered {
            self.stack.remove(&lambda.function);
        }
        self.passed_on = enclosing;
        prepared
    }

    /// Expand the calls the inline `function` makes in its own body, once, so that a call of it
    /// copies a body whose inline calls are already expanded. A lambda the body passes to one of
    /// them is then expanded inside the function, and a `return` from the function in that lambda
    /// is the function's own return, which leaves each expansion of the function. kotlinc inlines
    /// an inline function's body before it inlines the function into its callers likewise.
    fn prepare(&mut self, ir: &mut IrFile, function: FunId) -> Result<(), KlibBodyDeclineReason> {
        if !self.prepared.insert(function) {
            return Ok(());
        }
        let modes = ir
            .inline_expansion_modes(function)
            .map(<[_]>::to_vec)
            .unwrap_or_default();
        let receiver = u32::from(ir.functions[function as usize].dispatch_receiver.is_some());
        let parameters = (receiver..)
            .zip(modes)
            .filter(|(_, mode)| *mode == InlineExpansionMode::Splice)
            .map(|(slot, _)| slot)
            .collect::<HashSet<_>>();
        let mut sites = Vec::new();
        let mut pending = vec![Self::body(ir, function)?];
        let mut seen = HashSet::default();
        while let Some(expression) = pending.pop() {
            if !seen.insert(expression) {
                continue;
            }
            if inline_callee(ir, expression)?.is_some() {
                sites.push(expression);
            }
            crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
        }
        if sites.is_empty() {
            return Ok(());
        }
        sites.sort_unstable();
        let enclosing = std::mem::replace(&mut self.passed_on, parameters);
        // A call of the function in its own body is recursive whether or not one of its
        // expansions is in progress.
        let entered = self.stack.insert(function);
        let prepared = sites.into_iter().try_for_each(|site| self.call(ir, site));
        if entered {
            self.stack.remove(&function);
        }
        self.passed_on = enclosing;
        prepared
    }

    /// Expand the copied `suspendCoroutineUninterceptedOrReturn` block invocation `site` from the
    /// block's body, as kotlinc inlines the primitive and its block into each body that expands a
    /// call of it: the block then runs in the expanded body, and invokes the inlined lambdas it
    /// captures as that body does. `site` stays the suspension point, now holding the block's
    /// expansion. The block is the expanded function's own, so it reads that expansion's type
    /// arguments, `bindings`.
    fn suspension_block(
        &mut self,
        ir: &mut IrFile,
        site: ExprId,
        bindings: &TypeBindings,
    ) -> Result<(), KlibBodyDeclineReason> {
        let Some((impl_fn, captures, args)) = suspension_lambda(ir, site) else {
            return Ok(());
        };
        let mut operands = Vec::with_capacity(captures.len() + args.len());
        for (ordinal, capture) in captures.iter().copied().enumerate() {
            let operand = match shared_capture_slot(ir, impl_fn, ordinal, capture)? {
                Some(slot) => InlineOperand::Slot(slot),
                None => match ir.expr(capture) {
                    IrExpr::GetValue(slot) if self.lambdas.contains_key(slot) => {
                        InlineOperand::Slot(*slot)
                    }
                    _ => InlineOperand::Value(capture),
                },
            };
            operands.push(operand);
        }
        operands.extend(args.iter().copied().map(InlineOperand::Value));
        self.splice_bound(ir, site, impl_fn, operands, Vec::new(), bindings)?;
        // The block runs only as its expansions, never created.
        ir.inline_only_fns.insert(impl_fn);
        self.blocks.insert(impl_fn);
        Ok(())
    }

    /// The inlined lambda `site` invokes, with the invocation's arguments.
    fn invoked(&self, ir: &IrFile, site: ExprId) -> Option<(InlinedLambda, Vec<ExprId>)> {
        let IrExpr::InvokeFunction { func, args, .. } = ir.expr(site) else {
            return None;
        };
        let IrExpr::GetValue(slot) = ir.expr(*func) else {
            return None;
        };
        Some((self.lambdas.get(slot)?.clone(), args.clone()))
    }

    fn body(ir: &IrFile, function: FunId) -> Result<ExprId, KlibBodyDeclineReason> {
        ir.functions
            .get(function as usize)
            .and_then(|function| function.body)
            .ok_or(KlibBodyDeclineReason::NoBody)
    }

    fn temporary(&mut self) -> Result<u32, KlibBodyDeclineReason> {
        let slot = self.next_temporary;
        self.next_temporary = slot.checked_add(1).ok_or_else(|| {
            KlibBodyDeclineReason::SignatureMismatch(
                "an inline expansion overflows the caller's locals".to_owned(),
            )
        })?;
        Ok(slot)
    }
}

/// Reuse the caller's slot for a shared capture. An authenticated field read
/// needs its own holder local so it evaluates once in capture order.
fn shared_capture_slot(
    ir: &IrFile,
    implementation: FunId,
    ordinal: usize,
    capture: ExprId,
) -> Result<Option<u32>, KlibBodyDeclineReason> {
    let parameter = u32::try_from(ordinal).expect("a lambda capture fits u32");
    let Some(&element) = ir
        .shared_capture_parameters
        .get(&(implementation, parameter))
    else {
        return Ok(None);
    };
    match ir.expr(capture) {
        IrExpr::GetValue(slot) => Ok(Some(*slot)),
        IrExpr::GetField { .. } if ir.shared_cell_element(capture) == Some(element) => Ok(None),
        _ => Err(KlibBodyDeclineReason::UnsupportedOperation(
            "an inlined lambda's shared capture without a declared cell holder",
        )),
    }
}

/// Whether `body` passes the parameter `slot` on to a crossinline parameter of another inline
/// function that function's body reads as a value, as the comparator a sort builds from its
/// selector retains it: the lambda is then a value of the outer call too. `visiting` holds the
/// inline functions being examined, so a recursive one is not followed again.
fn passed_to_retained_crossinline(
    ir: &IrFile,
    body: ExprId,
    slot: u32,
    visiting: &mut Vec<FunId>,
) -> Result<bool, KlibBodyDeclineReason> {
    let mut pending = vec![body];
    let mut seen = HashSet::default();
    while let Some(expression) = pending.pop() {
        if !seen.insert(expression) {
            continue;
        }
        if let IrExpr::Call {
            dispatch_receiver,
            args,
            ..
        } = ir.expr(expression)
        {
            if let Some(callee) = inline_callee(ir, expression)? {
                if !visiting.contains(&callee) {
                    let modes = recorded_expansion_modes(ir, callee)?;
                    let modifiers = ir
                        .facts(callee)
                        .params
                        .as_ref()
                        .map(|info| info.inline_modifiers.clone())
                        .unwrap_or_default();
                    let base = usize::from(dispatch_receiver.is_some());
                    let callee_body = Expansion::body(ir, callee)?;
                    visiting.push(callee);
                    let mut retained = false;
                    for (position, argument) in args.iter().enumerate() {
                        // A published body passes the lambda under an implicit coercion to its
                        // function type.
                        let value = without_function_coercions(ir, *argument);
                        let passed = matches!(
                            ir.expr(value),
                            IrExpr::GetValue(read) if *read == slot
                        ) && modes.get(position) == Some(&InlineExpansionMode::Splice);
                        if !passed {
                            continue;
                        }
                        let parameter = (base + position) as u32;
                        let crossinline = modifiers.get(position)
                            == Some(&crate::types::InlineParameterModifier::Crossinline);
                        if (crossinline && used_as_value(ir, callee_body, parameter))
                            || lambda_captures(ir, callee_body, parameter)?
                            || passed_to_retained_crossinline(ir, callee_body, parameter, visiting)?
                        {
                            retained = true;
                            break;
                        }
                    }
                    visiting.pop();
                    if retained {
                        return Ok(true);
                    }
                }
            }
        }
        crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    Ok(false)
}

/// `expression` without the coercions to a function type around it. A lambda coerced to another
/// function type, as binding a generic callee's type arguments coerces it, is the same lambda:
/// function types share one representation, so a parameter handed on through such a coercion is
/// still handed on. A producer that does not inline before it serializes casts the lambda or the
/// parameter instead (`as (Any?) -> Unit`): that cast to a function type of the lambda's own
/// arity, or of a function-typed parameter, always succeeds and leaves the value as it is.
fn without_function_coercions(ir: &IrFile, mut expression: ExprId) -> ExprId {
    while let IrExpr::TypeOp {
        op,
        arg,
        type_operand,
        ..
    } = ir.expr(expression)
    {
        let TyKind::Fun(target) = type_operand.kind() else {
            break;
        };
        let same_value = match (op, ir.expr(*arg)) {
            (IrTypeOp::ImplicitCoercion, _) => true,
            (
                IrTypeOp::Cast,
                IrExpr::Lambda {
                    impl_fn,
                    captures,
                    sam: None,
                    ..
                },
            ) => {
                ir.functions[*impl_fn as usize]
                    .params
                    .len()
                    .checked_sub(captures.len())
                    == Some(target.params.len())
            }
            (IrTypeOp::Cast, IrExpr::GetValue(_)) => true,
            _ => false,
        };
        if !same_value {
            break;
        }
        expression = *arg;
    }
    expression
}

/// Whether `body` reads the parameter `slot` as a value: anywhere but the callee of an invocation
/// and the capture list of a lambda, which an expansion binds to the same lambda.
fn used_as_value(ir: &IrFile, body: ExprId, slot: u32) -> bool {
    let mut pending = vec![body];
    let mut seen = HashSet::default();
    while let Some(expression) = pending.pop() {
        if !seen.insert(expression) {
            continue;
        }
        let expected = |child: ExprId| matches!(ir.expr(without_function_coercions(ir, child)), IrExpr::GetValue(read) if *read == slot);
        match ir.expr(expression) {
            IrExpr::InvokeFunction { func, args, .. } if expected(*func) => {
                pending.extend(args.iter().copied());
                continue;
            }
            // A parameter passed on to another inline function's inlined parameter stays in
            // place: that call expands it, and declines when the callee needs it as a value.
            IrExpr::Call {
                dispatch_receiver,
                args,
                ..
            } if matches!(inline_callee(ir, expression), Ok(Some(_))) => {
                let Ok(Some(callee)) = inline_callee(ir, expression) else {
                    unreachable!("the callee was just proved inline")
                };
                let modes = ir.inline_expansion_modes(callee).unwrap_or_default();
                pending.extend(dispatch_receiver.iter().copied());
                for (position, argument) in args.iter().enumerate() {
                    let spliced = modes.get(position) == Some(&InlineExpansionMode::Splice);
                    if spliced && expected(*argument) {
                        continue;
                    }
                    // A lambda this call expands in place binds a captured parameter to the
                    // same lambda; any other lambda is created, and holds what it captures.
                    match spliced
                        .then(|| expanded_lambda_captures(ir, *argument))
                        .flatten()
                    {
                        Some(captures) => {
                            pending.extend(captures.iter().copied().filter(|c| !expected(*c)));
                        }
                        None => pending.push(*argument),
                    }
                }
                continue;
            }
            _ => {}
        }
        if expected(expression) {
            return true;
        }
        crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    false
}

/// The precise continuation-block invocation that will splice its lambda rather than create it.
fn suspension_lambda(ir: &IrFile, site: ExprId) -> Option<(FunId, &[ExprId], &[ExprId])> {
    if !ir.is_unintercepted_suspension(site) {
        return None;
    }
    let IrExpr::InvokeFunction { func, args, .. } = ir.expr(site) else {
        return None;
    };
    let IrExpr::Lambda {
        impl_fn, captures, ..
    } = ir.expr(*func)
    else {
        return None;
    };
    Some((*impl_fn, captures, args))
}

/// Whether a lambda the expansion keeps captures the frame's slot. A lambda body has its own
/// slots. A lambda handed to an inline function's inlined parameter is expanded in place, so what
/// it captures is read from the frame there and does not make the slot a value; one a published,
/// already expanded template creates for a value (a comparator's selector) does.
fn lambda_captures(ir: &IrFile, root: ExprId, slot: u32) -> Result<bool, KlibBodyDeclineReason> {
    let mut inlined = HashSet::default();
    let mut pending = vec![root];
    let mut seen = HashSet::default();
    while let Some(expression) = pending.pop() {
        if !seen.insert(expression) {
            continue;
        }
        if let IrExpr::Call { args, .. } = ir.expr(expression) {
            if let Some(callee) = inline_callee(ir, expression)? {
                let modes = recorded_expansion_modes(ir, callee)?;
                for (position, argument) in args.iter().enumerate() {
                    if modes.get(position) == Some(&InlineExpansionMode::Splice) {
                        let value = without_function_coercions(ir, *argument);
                        inlined.insert(value);
                    }
                }
            }
        }
        crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    let mut pending = vec![(root, false)];
    let mut seen = HashSet::default();
    while let Some((expression, in_capture)) = pending.pop() {
        if !seen.insert((expression, in_capture)) {
            continue;
        }
        if let Some((_, captures, args)) = suspension_lambda(ir, expression) {
            // The block's direct inputs are forwarded into its splice. A closure created while
            // evaluating one of those inputs can still capture this frame.
            pending.extend(
                captures
                    .iter()
                    .chain(args)
                    .map(|&input| (input, in_capture)),
            );
            continue;
        }
        match ir.expr(expression) {
            IrExpr::GetValue(read) if in_capture && *read == slot => return Ok(true),
            IrExpr::Lambda { .. } if inlined.contains(&expression) => {}
            IrExpr::Lambda { captures, .. } => {
                pending.extend(captures.iter().map(|&capture| (capture, true)));
            }
            _ => crate::ir::for_each_child(&ir.exprs, expression, &mut |child| {
                pending.push((child, in_capture));
            }),
        }
    }
    Ok(false)
}

/// The captures of the lambda `argument` an inline call expands in place, looking through the
/// coercions that bind a generic callee's type arguments.
fn expanded_lambda_captures(ir: &IrFile, argument: ExprId) -> Option<Vec<ExprId>> {
    let mut argument = argument;
    while let IrExpr::TypeOp {
        op: IrTypeOp::ImplicitCoercion,
        arg,
        type_operand,
        ..
    } = ir.expr(argument)
    {
        if !matches!(type_operand.kind(), TyKind::Fun(_)) {
            return None;
        }
        argument = *arg;
    }
    match ir.expr(argument) {
        IrExpr::Lambda {
            captures,
            sam: None,
            ..
        } => Some(captures.to_vec()),
        _ => None,
    }
}

/// Whether the tree under `root` reads the local `slot`.
fn reads(ir: &IrFile, root: ExprId, slot: u32) -> bool {
    let mut pending = vec![root];
    let mut seen = HashSet::default();
    while let Some(expression) = pending.pop() {
        if !seen.insert(expression) {
            continue;
        }
        if matches!(ir.expr(expression), IrExpr::GetValue(read) if *read == slot) {
            return true;
        }
        crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    false
}

/// Whether the selected classifier `name` is an interface: the supertype of an object literal an
/// inline callee creates.
pub(super) fn is_interface(
    linker: &super::Linker<'_, '_>,
    name: TypeName,
) -> Result<bool, KlibBodyDeclineReason> {
    let declared = super::super::same_library_class::classifier_is_interface(
        linker.sources.declarations,
        linker.sources.bodies,
        &linker.active_module,
        name,
    );
    declared.ok_or_else(|| {
        KlibBodyDeclineReason::SignatureMismatch(format!(
            "an object literal's supertype {name:?} is not a selected classifier"
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_retained_capture_needs_a_materialized_parameter() {
        let mut ir = IrFile::default();
        let slot = 4;
        let capture = ir.add_expr(IrExpr::GetValue(slot));
        let lambda = ir.add_expr(IrExpr::Lambda {
            impl_fn: 0,
            arity: 1,
            captures: vec![capture],
            sam: None,
            inline_body: None,
        });
        let continuation = ir.add_expr(IrExpr::CurrentContinuation);
        let suspension = ir.add_expr(IrExpr::InvokeFunction {
            func: lambda,
            args: vec![continuation],
            params: vec![Ty::obj("kotlin/coroutines/Continuation")],
            ret: Ty::Int,
            owner: None,
        });
        ir.mark_unintercepted_suspension(suspension, Ty::Int, None);

        assert_eq!(lambda_captures(&ir, suspension, slot), Ok(false));
        assert_eq!(lambda_captures(&ir, lambda, slot), Ok(true));
        assert_eq!(lambda_captures(&ir, lambda, slot + 1), Ok(false));
    }

    /// A parameter of function type that a body invokes, or hands on, through an implicit
    /// coercion to another function type is still invoked or handed on: only a read of it as a
    /// value needs the lambda as an object. atomicfu's `findSegmentAndMoveForward` passes its
    /// crossinline `refGetter` to `moveForward` as a function of the same class at other type
    /// arguments, which a KLIB states with such a coercion.
    #[test]
    fn a_parameter_invoked_through_a_function_type_coercion_is_not_used_as_a_value() {
        let function = Ty::fun(vec![], Ty::Int);
        let mut ir = IrFile::default();
        let parameter = ir.add_expr(IrExpr::GetValue(0));
        let coerced = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            parameter,
            function,
        ));
        let invoked = ir.add_expr(IrExpr::InvokeFunction {
            func: coerced,
            args: Vec::new(),
            params: Vec::new(),
            ret: Ty::Int,
            owner: None,
        });
        assert!(!used_as_value(&ir, invoked, 0));
        assert!(used_as_value(&ir, coerced, 0));
        assert!(used_as_value(&ir, parameter, 0));
    }

    #[test]
    fn a_coercion_to_another_type_keeps_the_value_it_reads() {
        let mut ir = IrFile::default();
        let parameter = ir.add_expr(IrExpr::GetValue(0));
        let widened = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            parameter,
            Ty::Long,
        ));
        assert_eq!(without_function_coercions(&ir, widened), widened);
        let function = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            parameter,
            Ty::fun(vec![], Ty::Int),
        ));
        assert_eq!(without_function_coercions(&ir, function), parameter);
    }
}
