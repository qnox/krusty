//! What a native plugin's handoff hook may ask about one checked file: where its checked nodes
//! came from, the declarations its calls selected, and the runtime declarations the plugin's
//! generated code calls, selected among the declarations resolution froze for them.

use super::module_functions;
use crate::backend::{BackendClassifierSource, CheckedBackendCallables};
use crate::diag::Span;
use crate::fir::{
    ExternalCallableId, ExternalPropertyId, OriginId, OriginStore, ResolvedModuleIndex,
    SourceFileId,
};
use crate::fir_lower::{
    captured_value_parameter_identity, declare_synthesized_lambda, expand_synthesized_invocation,
    finish_synthesized_lambda, release_expanded_lambda_name, SynthesizedLambdaBody,
    SynthesizedLambdaDeclaration,
};
use crate::fx_hash::HashMap;
use crate::ir::{
    Callee, ExprId, IrCapturedDeclaration, IrCapturingCallable, IrExpr, IrFile, IrLocalClassOwner,
    IrModuleSource,
};
use crate::plugins::module_functions::ModuleCallee;
use crate::plugins::runtime_declarations::{
    BoundRuntimeFunction, OverloadDeclaration, PluginClassifier, PluginLambda, PluginRuntime,
    RuntimeFunction, RuntimeOverload,
};
use crate::plugins::{CheckedSourceFacts, DependencyCallableShape, DependencyDeclaration};
use crate::resolve::PluginRuntimeInventory;
use crate::types::{Ty, TypeName};

/// One file's checked origins and frozen dependency declarations.
pub(super) struct HandoffSourceFacts<'a> {
    pub(super) source: SourceFileId,
    pub(super) origins: &'a OriginStore,
    pub(super) callables: &'a CheckedBackendCallables,
    pub(super) index: &'a ResolvedModuleIndex,
    pub(super) parameters: &'a [(Span, Ty)],
}

impl CheckedSourceFacts for HandoffSourceFacts<'_> {
    fn value_parameters(&self) -> &[(Span, Ty)] {
        self.parameters
    }

    fn expression_span(&self, ir: &IrFile, expression: ExprId) -> Option<Span> {
        let origin = ir.fir_origins.get(&expression)?.fir_origin();
        let (file, span) = self.origins.source_span(origin)?;
        (file == self.source).then_some(span)
    }

    fn dependency_annotations(&self, callable: ExternalCallableId) -> &[TypeName] {
        self.callables
            .callable(callable)
            .map_or(&[], |fact| &fact.annotations)
    }

    fn dependency_callable(
        &self,
        callable: ExternalCallableId,
    ) -> Option<DependencyDeclaration<'_>> {
        let fact = self.callables.callable(callable)?;
        Some(DependencyDeclaration {
            owner: fact.declaration_owner?.name(),
            name: &fact.name,
        })
    }

    fn dependency_property(
        &self,
        property: ExternalPropertyId,
    ) -> Option<DependencyDeclaration<'_>> {
        let fact = self.callables.property(property)?;
        Some(DependencyDeclaration {
            owner: fact.owner,
            name: &fact.name,
        })
    }

    fn dependency_property_getter(
        &self,
        operation: &crate::ir::IrCheckedOperation,
    ) -> Option<crate::plugins::DependencyGetter> {
        let access = self.callables.dependency_accessor(operation)?;
        if access.writes() {
            return None;
        }
        Some(crate::plugins::DependencyGetter {
            getter: access.target,
            callee: access.callee(),
            receiver: access.receiver,
        })
    }

    fn module_callee(&self, ir: &IrFile, expression: ExprId) -> Option<ModuleCallee<'_>> {
        module_functions::callee(self.index, ir, expression)
    }

    fn dependency_shape(&self, callable: ExternalCallableId) -> Option<DependencyCallableShape> {
        let fact = self.callables.callable(callable)?;
        Some(DependencyCallableShape {
            inline: fact.inline != crate::libraries::InlineKind::None,
            extension: fact.source_receiver.is_some(),
            context_parameters: fact.context_count > 0,
            defaults: fact.declares_parameter_defaults,
            default_parameters: fact.default_parameters,
            synthetic_parameters: fact.synthetic_parameters.clone(),
            composable_parameters: fact.composable_parameters,
            target_scheme: fact.target_scheme.clone(),
            inline_modifiers: fact.inline_modifiers.clone(),
            declared_parameters: fact.declared_params.clone(),
        })
    }
}

/// The runtime declarations one file's plugins selected, by the declarations the compilation sees.
pub(super) struct HandoffRuntime<'a> {
    runtime: &'a PluginRuntimeInventory,
    /// The classifiers of the module and its dependencies, as the backend receives them.
    classifiers: &'a dyn BackendClassifierSource,
    index: &'a ResolvedModuleIndex,
    /// Each selected declaration, with the parameters the selecting plugin's transform appends.
    bound: Vec<(ExternalCallableId, Box<[Ty]>)>,
    source: SourceFileId,
    lambdas: usize,
    /// How many lambdas each call has been given.
    written_at: HashMap<ExprId, u32>,
    /// The first lambda written for the nth request of a source call in a function: its
    /// expression and its implementation.
    placed: HashMap<(u32, OriginId, u32), (ExprId, u32)>,
}

impl<'a> HandoffRuntime<'a> {
    pub(super) fn new(
        runtime: &'a PluginRuntimeInventory,
        classifiers: &'a dyn BackendClassifierSource,
        index: &'a ResolvedModuleIndex,
        source: SourceFileId,
    ) -> Self {
        Self {
            source,
            lambdas: 0,
            written_at: HashMap::default(),
            placed: HashMap::default(),
            runtime,
            classifiers,
            index,
            bound: Vec::new(),
        }
    }

    /// The identities selected, for the file's frozen dependency declarations.
    pub(super) fn into_bound(self) -> Vec<(ExternalCallableId, Box<[Ty]>)> {
        self.bound
    }
}

impl PluginRuntime for HandoffRuntime<'_> {
    fn function(&mut self, function: &RuntimeFunction) -> Result<BoundRuntimeFunction, String> {
        let bound = self.runtime.select(function)?;
        self.bound
            .push((bound.target, function.appended.clone().into_boxed_slice()));
        Ok(bound)
    }

    fn appended_parameters(&mut self, target: ExternalCallableId, appended: Vec<Ty>) {
        self.bound.push((target, appended.into_boxed_slice()));
    }

    fn overloads(&self, package: TypeName, name: &str) -> Vec<RuntimeOverload> {
        let mut overloads = self.runtime.overloads(package, name);
        overloads.retain(|overload| {
            !matches!(overload.declaration, OverloadDeclaration::Module {
                private_to: Some(owner),
                ..
            } if owner != self.source)
        });
        overloads
    }

    fn call_overload(
        &mut self,
        ir: &mut IrFile,
        overload: &RuntimeOverload,
    ) -> Result<Callee, &'static str> {
        match overload.declaration {
            OverloadDeclaration::Dependency(identity) => {
                self.bound.push((identity, Box::default()));
                Ok(Callee::External {
                    target: identity,
                    default_provider: None,
                    params: overload.params.clone(),
                    ret: overload.ret,
                    substitutions: Vec::new(),
                    defaults: Vec::new(),
                    extension_receiver_parameter: None,
                    operator: None,
                    delegated_forwarder: None,
                })
            }
            // A dependency's inline function is left for the backend to inline; the module's own
            // needs its template, which a call written here does not name yet.
            OverloadDeclaration::Module { .. } if overload.inline => {
                Err("an inline function of this module")
            }
            OverloadDeclaration::Module { declaration, .. } => {
                module_functions::call(self.index, ir, declaration)
                    .ok_or("a function of this module that cannot be called here")
            }
        }
    }

    fn lambda(
        &mut self,
        ir: &mut IrFile,
        mut lambda: PluginLambda,
    ) -> Result<(ExprId, u32), &'static str> {
        order_captures_by_first_use(ir, &mut lambda);
        let origin = ir
            .fir_origins
            .get(&lambda.at)
            .ok_or("a call without a source position")?
            .fir_origin();
        // A lambda's body is kept both for its method and for splicing, so it holds a source call
        // twice, and both copies write one lambda: the nth written for a call is the nth of the
        // other copy.
        let nth = self.written_at.entry(lambda.at).or_default();
        let key = (lambda.enclosing, origin, *nth);
        *nth += 1;
        if let Some(&(first, function)) = self.placed.get(&key) {
            return Ok((written_again(ir, first, &lambda), function));
        }
        let enclosing = ir.functions[lambda.enclosing as usize].name.clone();
        let name = format!("{enclosing}$plugin_lambda_{}", self.lambdas);
        self.lambdas += 1;
        let identities = lambda
            .captures
            .iter()
            .enumerate()
            .map(|(ordinal, (_, _, name))| {
                captured_value_parameter_identity(
                    Some(name.clone()),
                    ordinal as u32,
                    IrCapturedDeclaration::Variable,
                    IrCapturingCallable::Lambda,
                    None,
                )
            })
            .collect();
        let released = lambda
            .expand
            .and_then(|invocation| release_expanded_lambda_name(ir, invocation));
        let function = declare_synthesized_lambda(
            ir,
            SynthesizedLambdaDeclaration {
                name,
                params: lambda.captures.iter().map(|&(_, ty, _)| ty).collect(),
                identities,
                ret: lambda.result,
                lexical_owner: lambda.owner.map(IrLocalClassOwner::Class),
                enclosing_name: enclosing,
                parent_lambdas: 0,
                enclosing_lambda: ir
                    .lambda_origins
                    .get(&lambda.enclosing)
                    .and_then(|origin| origin.class_provenance.clone()),
                source: IrModuleSource {
                    source: self.source,
                    package: crate::types::type_name(
                        &ir.package.as_deref().unwrap_or("").replace('.', "/"),
                    ),
                },
            },
        );
        if let (Some(ordinal), Some(origin)) = (released, ir.lambda_origins.get_mut(&function)) {
            origin.implementation_ordinal = ordinal;
        }
        let (all, following) = lambdas_of(ir, lambda.enclosing, lambda.at);
        ir.place_generated_call_lambda(lambda.enclosing, &following, &all, function);
        for &(capture, element) in &lambda.shared {
            ir.shared_capture_parameters
                .insert((function, capture), element);
        }
        let captures = captured_values(ir, &lambda);
        if let Some(invocation) = lambda.expand {
            ir.copy_position(lambda.at, invocation);
            let values = u32::try_from(lambda.captures.len()).map_err(|_| "this lambda")?;
            expand_synthesized_invocation(ir, invocation, values, origin)
                .map_err(|_| "this message lambda")?;
        }
        ir.set_logical_type(lambda.body, lambda.result);
        ir.copy_position(lambda.at, lambda.body);
        // The lambda is written nowhere, so it ends on the line it starts on.
        let line = ir.source_line(lambda.at);
        if let Some(line) = line {
            ir.set_end_line(lambda.body, line);
        }
        let expression = finish_synthesized_lambda(
            ir,
            SynthesizedLambdaBody {
                function,
                roots: vec![lambda.body],
                result: lambda.result,
                implicit_return: true,
                unit_as_value: false,
                origin,
                arity: 0,
                captures,
            },
        )
        .map_err(|_| "this lambda")?;
        // The lambda's method is declared where the call is, which is what gives its parameters
        // their local-variable rows.
        ir.function_position_mut(function).decl_line = line;
        ir.set_logical_type(expression, Ty::fun(Vec::new(), lambda.result));
        ir.copy_position(lambda.at, expression);
        if let Some(line) = line {
            ir.set_end_line(expression, line);
        }
        self.placed.insert(key, (expression, function));
        Ok((expression, function))
    }

    fn classifier(&self, classifier: TypeName) -> Option<PluginClassifier> {
        let fact = self.classifiers.classifier(classifier)?;
        Some(PluginClassifier {
            kind: fact.kind.into(),
            is_kotlin: fact.is_kotlin || fact.mapped_builtin,
            is_final: !fact.is_extensible,
            value_class: fact.value_declaration.clone(),
            in_module: fact.source,
            is_inner: fact.outer_instance.is_some(),
            type_parameters: fact.own_type_parameter_count,
            supertypes: fact.supertypes.to_vec(),
            annotations: fact.annotations.to_vec(),
            creator_field_type: fact.creator_field_type,
        })
    }
}

/// Order `lambda`'s captures as its body first reads them, which is the order kotlinc passes what
/// a lambda captures. The body names a capture by its position, so the reads are renumbered.
fn order_captures_by_first_use(ir: &mut IrFile, lambda: &mut PluginLambda) {
    let count = lambda.captures.len() as u32;
    let mut reads = Vec::new();
    let mut order = Vec::new();
    let mut pending = vec![lambda.body];
    while let Some(expression) = pending.pop() {
        match &ir.exprs[expression as usize] {
            &IrExpr::GetValue(value) if value < count => {
                reads.push((expression, value));
                if !order.contains(&value) {
                    order.push(value);
                }
            }
            // A nested literal's own body numbers its own values.
            IrExpr::Lambda { captures, .. } => pending.extend(captures.iter().rev()),
            _ => {
                let start = pending.len();
                crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
                pending[start..].reverse();
            }
        }
    }
    order.extend(
        (0..count)
            .filter(|value| !order.contains(value))
            .collect::<Vec<_>>(),
    );
    let position = |value: u32| {
        order
            .iter()
            .position(|&ordered| ordered == value)
            .expect("every capture is ordered") as u32
    };
    for (expression, value) in reads {
        ir.exprs[expression as usize] = IrExpr::GetValue(position(value));
    }
    for (capture, _) in &mut lambda.shared {
        *capture = position(*capture);
    }
    lambda.captures = order
        .iter()
        .map(|&value| lambda.captures[value as usize].clone())
        .collect();
}

/// The lambdas written in the body of `function`, and those of them written after the call at
/// `call`.
fn lambdas_of(ir: &IrFile, function: u32, call: ExprId) -> (Vec<u32>, Vec<u32>) {
    let mut all = Vec::new();
    let mut following = Vec::new();
    let mut passed = false;
    let mut pending = ir.functions[function as usize]
        .body
        .into_iter()
        .collect::<Vec<_>>();
    while let Some(expression) = pending.pop() {
        if expression == call {
            passed = true;
            continue;
        }
        if let IrExpr::Lambda { impl_fn, .. } = ir.exprs[expression as usize] {
            all.push(impl_fn);
            if passed {
                following.push(impl_fn);
            }
        }
        let start = pending.len();
        crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
        pending[start..].reverse();
    }
    (all, following)
}

/// The lambda expression `first` again, capturing what `lambda` captures.
fn written_again(ir: &mut IrFile, first: ExprId, lambda: &PluginLambda) -> ExprId {
    let captures = captured_values(ir, lambda);
    let mut copy = ir.exprs[first as usize].clone();
    if let IrExpr::Lambda {
        captures: passed, ..
    } = &mut copy
    {
        *passed = captures;
    }
    let copy = ir.add_expr(copy);
    ir.copy_types(first, copy);
    ir.copy_position(lambda.at, copy);
    copy
}

/// The reads of the locals `lambda` captures.
fn captured_values(ir: &mut IrFile, lambda: &PluginLambda) -> Vec<ExprId> {
    lambda
        .captures
        .iter()
        .map(|&(local, ty, _)| {
            let value = ir.add_expr(IrExpr::GetValue(local));
            ir.set_logical_type(value, ty);
            value
        })
        .collect()
}
