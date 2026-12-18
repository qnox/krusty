//! Applies a [`ModuleIrPlugin`] over a checked module and lowers its rewritten IR back onto
//! common IR files before target emission.

use krusty_plugin_api::ir::{
    BodyIr, CallIr, CallableIdentity, CallableKind, Callee, ClassName, Constant, ExpressionIr,
    ExpressionKind, FunctionIr, ModuleIr, StatementIr, ValueId, VariableIr,
};
use krusty_plugin_api::ModuleIrPlugin;

use crate::assignable::{applied_supertype, can_be_null, is_assignable, TyCtx};
use crate::backend::{Artifact, Backend, CheckedBackendCallables};
use crate::compiler::{
    emit_analyzed_with_observer, inline_body_was_expanded, ArtifactOrigin, CheckedBodyObserver,
    CheckedModuleTransform, ModuleFile, ModuleTransformContext, ObservedBody, ObservedModule,
};
use crate::diag::{DiagSink, DiagnosticKind, Span};
use crate::fir::{
    CallableId, DeclarationFlags, DeclarationId, ExternalCallableId, ExternalPropertyId,
    FirPropertyDispatch, FirTypeParameterRef, FirTypeSubstitution, ResolvedModuleIndex, ResolvedTy,
    SourceFileId, StreamedModuleSymbols,
};
use crate::fir_lower::{
    lower_plugin_external_call, lower_plugin_external_property_access, lower_plugin_module_call,
    DependencyInlineTemplates, DependencyTemplateCache, DispatchOperand, ExternalCallRequest,
    ExternalPropertyRequest, ModuleCallRequest,
};
use crate::frontend::StreamingSourceSetAnalysis;
use crate::fx_hash::HashMap;
use crate::ir::{ExprId, FunId, IrCheckedArgument, IrConst, IrExpr, SameModuleInlining};
use crate::kt_string::KtString;
use crate::libraries::{classifier_bindings, ExternalCallableRealization, SemanticPlatform};
use crate::plugin_ir::{
    classifier_type_name, external_callable_identity, package_type_name, ty_from_identity,
    EncodedModule, Layout, ModuleIrEncoder,
};
use crate::resolve::{record_builtin_default_provider, record_builtin_member};
use crate::symbol_resolver::{members_in_hierarchy, SourceOracle};
use crate::symbol_source::{CompositeSource, SymbolNamespace};
use crate::types::{SemanticCallableOwner, Ty, TyParamName, TypeName};

/// Compiles `analysis` with `plugin` inspecting and rewriting the module's checked IR before any
/// target lowering or artifact emission runs.
pub fn emit_analyzed_with_module_ir_plugin<B: Backend>(
    analysis: impl Into<StreamingSourceSetAnalysis>,
    stems: &[String],
    paths: &[String],
    backend: &B,
    plugin: &mut dyn ModuleIrPlugin,
    diags: &mut DiagSink,
    sink: &mut dyn FnMut(ArtifactOrigin, Artifact),
) {
    if paths.len() != stems.len() {
        diags.error_kind(
            Span::new(0, 0),
            DiagnosticKind::PluginRefusal,
            format!(
                "compiler plugins need the path of every source: {} paths were given for {} sources",
                paths.len(),
                stems.len()
            ),
        );
        return;
    }
    emit_analyzed_with_observer(
        analysis,
        stems,
        backend,
        PluginIrObserver(ModuleIrEncoder::new(paths)),
        |observer| PluginIrTransform {
            encoder: Some(observer.0),
            plugin,
        },
        diags,
        sink,
    );
}

struct PluginIrObserver<'p>(ModuleIrEncoder<'p>);

impl CheckedBodyObserver for PluginIrObserver<'_> {
    fn begin_module(&mut self, module: ObservedModule<'_>) {
        self.0.begin_module(module);
    }

    fn observe(&mut self, observed: ObservedBody<'_>) {
        self.0.observe(observed);
    }
}

struct PluginIrTransform<'p> {
    encoder: Option<ModuleIrEncoder<'p>>,
    plugin: &'p mut dyn ModuleIrPlugin,
}

impl CheckedModuleTransform for PluginIrTransform<'_> {
    fn transform(
        &mut self,
        files: &mut [ModuleFile<'_>],
        context: &ModuleTransformContext<'_>,
        diags: &mut DiagSink,
    ) {
        let Some(encoder) = self.encoder.take() else {
            return;
        };
        let encoded = match encoder.finish_encoded() {
            Ok(encoded) => encoded,
            Err(refusal) => {
                diags.set_file(refusal.source.raw());
                diags.error_kind(
                    refusal.span,
                    DiagnosticKind::PluginRefusal,
                    format!(
                        "compiler plugins cannot run on this code yet: krusty's plugin IR does not cover {}",
                        refusal.what
                    ),
                );
                return;
            }
        };
        let transformed = match self.plugin.transform(&encoded.ir) {
            Ok(module) => module,
            Err(refusal) => {
                diags.error_kind(
                    Span::new(0, 0),
                    DiagnosticKind::PluginRefusal,
                    refusal.message,
                );
                return;
            }
        };
        let context = ApplyContext {
            platform: context.symbols.semantic_platform(),
            index: context.index,
            dependency_templates: context.dependency_templates.clone(),
            encoded: &encoded,
        };
        if let Err((source, message)) = apply_checked(files, &context, &transformed) {
            diags.set_file(source.raw());
            diags.error_kind(Span::new(0, 0), DiagnosticKind::PluginRefusal, message);
        }
    }
}

struct LocalValue {
    ty: Ty,
    mutable: bool,
}

fn apply_checked(
    files: &mut [ModuleFile<'_>],
    context: &ApplyContext<'_>,
    transformed: &ModuleIr,
) -> Result<(), (SourceFileId, String)> {
    let encoded = context.encoded;
    let default_source = files
        .first()
        .map_or_else(|| SourceFileId::from_raw(0), |file| file.source);
    if files.len() != encoded.files.len() {
        return Err((
            default_source,
            format!(
                "checked module has {} files for {} encoded files",
                files.len(),
                encoded.files.len()
            ),
        ));
    }
    if transformed.files.len() != encoded.files.len() {
        return Err((
            default_source,
            format!(
                "compiler plugin returned {} files for a module of {} files",
                transformed.files.len(),
                encoded.files.len()
            ),
        ));
    }
    for ((file, encoded_file), (input_file, output_file)) in files
        .iter()
        .zip(&encoded.files)
        .zip(encoded.ir.files.iter().zip(&transformed.files))
    {
        let source = encoded_file.source;
        if file.source != source {
            return Err((
                source,
                "compiler plugin module files do not match checked module order".into(),
            ));
        }
        if output_file.path != input_file.path || output_file.package != input_file.package {
            return Err((
                source,
                format!(
                    "compiler plugin changed file header `{}` (package `{}`)",
                    input_file.path, input_file.package
                ),
            ));
        }
        if output_file.functions.len() != input_file.functions.len() {
            return Err((
                source,
                format!(
                    "compiler plugin returned {} functions in `{}` for {} encoded functions",
                    output_file.functions.len(),
                    input_file.path,
                    input_file.functions.len()
                ),
            ));
        }
    }

    for file_idx in 0..encoded.files.len() {
        let source = encoded.files[file_idx].source;
        let func_count = encoded.ir.files[file_idx].functions.len();
        for func_idx in 0..func_count {
            let input_func = &encoded.ir.files[file_idx].functions[func_idx];
            let output_func = &transformed.files[file_idx].functions[func_idx];
            if output_func == input_func {
                continue;
            }
            verify_signature(source, input_func, output_func)?;
            let callable = encoded.files[file_idx].functions[func_idx];
            let fun_id = files[file_idx]
                .ir
                .checked_callable_functions
                .get(&callable)
                .copied()
                .ok_or_else(|| {
                    (
                        source,
                        format!(
                            "missing checked IR function realization for `{}`",
                            input_func.name
                        ),
                    )
                })?;
            if inline_body_was_expanded(files, file_idx, fun_id) {
                return Err((
                    source,
                    format!(
                        "compiler plugin rewrote inline function `{}`, whose body a caller already expanded",
                        input_func.name
                    ),
                ));
            }
            let declaration = context
                .index
                .callable(callable)
                .map(|header| header.declaration)
                .ok_or_else(|| {
                    (
                        source,
                        format!(
                            "missing checked declaration header for `{}`",
                            input_func.name
                        ),
                    )
                })?;
            decode_function_body(files, file_idx, fun_id, declaration, context, output_func)
                .map_err(|message| (source, message))?;
        }
    }
    Ok(())
}

struct ApplyContext<'a> {
    platform: &'a dyn SemanticPlatform,
    index: &'a ResolvedModuleIndex,
    dependency_templates: Option<std::rc::Rc<dyn DependencyInlineTemplates>>,
    encoded: &'a EncodedModule,
}

fn verify_signature(
    source: SourceFileId,
    input: &FunctionIr,
    output: &FunctionIr,
) -> Result<(), (SourceFileId, String)> {
    if output.name != input.name
        || output.visibility != input.visibility
        || output.parameters != input.parameters
        || output.return_type != input.return_type
    {
        return Err((
            source,
            format!(
                "compiler plugin changed signature of function `{}`",
                input.name
            ),
        ));
    }
    Ok(())
}

fn decode_function_body(
    files: &mut [ModuleFile<'_>],
    file_idx: usize,
    fun_id: FunId,
    owner: DeclarationId,
    context: &ApplyContext<'_>,
    function: &FunctionIr,
) -> Result<(), String> {
    let mut values = function
        .parameters
        .iter()
        .map(|parameter| {
            Ok(LocalValue {
                ty: ty_from_identity(&parameter.ty, context.platform)?,
                mutable: false,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let return_type = ty_from_identity(&function.return_type, context.platform)?;
    let mut templates = DependencyTemplateCache::default();
    if let Some(source) = &context.dependency_templates {
        templates.provide(source.clone());
    }

    let mut decoder = BodyDecoder {
        ir: files[file_idx].ir,
        callables: files[file_idx].callables,
        file_idx,
        owner,
        return_type,
        platform: context.platform,
        index: context.index,
        templates,
        encoded: context.encoded,
        values: &mut values,
    };
    let block = decoder.body(&function.body)?;
    files[file_idx].ir.functions[fun_id as usize].body = Some(block);
    Ok(())
}

struct BodyDecoder<'a> {
    ir: &'a mut crate::ir::IrFile,
    callables: &'a mut CheckedBackendCallables,
    file_idx: usize,
    owner: DeclarationId,
    return_type: Ty,
    platform: &'a dyn SemanticPlatform,
    index: &'a ResolvedModuleIndex,
    templates: DependencyTemplateCache,
    encoded: &'a EncodedModule,
    values: &'a mut Vec<LocalValue>,
}

impl BodyDecoder<'_> {
    fn is_assignable(&self, sub: Ty, sup: Ty) -> bool {
        let module_symbols = StreamedModuleSymbols::for_file(self.index, self.file_idx as u32);
        let composite = CompositeSource::new(vec![&module_symbols, self.platform]);
        let oracle = SourceOracle(&composite);
        is_assignable(&TyCtx::new(), &oracle, sub, sup)
    }

    fn require_assignable(&self, sub: Ty, sup: Ty, context: &str) -> Result<(), String> {
        if self.is_assignable(sub, sup) {
            Ok(())
        } else {
            Err(format!(
                "plugin IR {context}: `{}` is not assignable to `{}`",
                format_ty(sub),
                format_ty(sup),
            ))
        }
    }

    fn body(&mut self, body: &BodyIr) -> Result<ExprId, String> {
        let mut stmts = Vec::with_capacity(body.statements.len());
        for statement in &body.statements {
            stmts.push(self.statement(statement)?);
        }
        let block = self.ir.add_expr(IrExpr::Block { stmts, value: None });
        self.ir.set_logical_type(block, Ty::Unit);
        Ok(block)
    }

    fn statement(&mut self, statement: &StatementIr) -> Result<ExprId, String> {
        match statement {
            StatementIr::Variable(variable) => self.variable(variable),
            StatementIr::Expression(expression) => self.expression(expression).map(|(id, _)| id),
        }
    }

    fn variable(&mut self, variable: &VariableIr) -> Result<ExprId, String> {
        let ty = ty_from_identity(&variable.ty, self.platform)?;
        let init = variable
            .initializer
            .as_ref()
            .map(|initializer| {
                let (id, init_ty) = self.expression(initializer)?;
                self.require_assignable(
                    init_ty,
                    ty,
                    &format!("initialized variable `{}`", variable.name),
                )?;
                Ok::<_, String>(id)
            })
            .transpose()?;
        let index = u32::try_from(self.values.len())
            .map_err(|_| "too many local values in plugin function body".to_string())?;
        self.values.push(LocalValue {
            ty,
            mutable: variable.mutable,
        });
        let declaration = self.ir.add_expr(IrExpr::Variable {
            index,
            ty,
            init,
            named: true,
        });
        self.ir.set_logical_type(declaration, Ty::Unit);
        self.ir
            .value_names
            .insert(declaration, variable.name.clone());
        Ok(declaration)
    }

    fn expression(&mut self, expression: &ExpressionIr) -> Result<(ExprId, Ty), String> {
        match &expression.kind {
            ExpressionKind::Constant(constant) => self.constant(constant),
            ExpressionKind::GetValue(ValueId(slot)) => {
                let Some(local) = self.values.get(*slot as usize) else {
                    return Err(format!("plugin IR referenced unknown local slot {slot}"));
                };
                let ty = local.ty;
                let expr = self.ir.add_expr(IrExpr::GetValue(*slot));
                self.ir.set_logical_type(expr, ty);
                Ok((expr, ty))
            }
            ExpressionKind::SetValue {
                value: ValueId(slot),
                to,
            } => {
                let local_ty = {
                    let Some(local) = self.values.get(*slot as usize) else {
                        return Err(format!("plugin IR assigned unknown local slot {slot}"));
                    };
                    if !local.mutable {
                        return Err(format!("plugin IR assigned immutable local slot {slot}"));
                    }
                    local.ty
                };
                let (value, value_ty) = self.expression(to)?;
                self.require_assignable(
                    value_ty,
                    local_ty,
                    &format!("assigned local slot {slot}"),
                )?;
                let expr = self.ir.add_expr(IrExpr::SetValue { var: *slot, value });
                self.ir.set_logical_type(expr, Ty::Unit);
                Ok((expr, Ty::Unit))
            }
            ExpressionKind::Return(inner) => {
                let (value, value_ty) = self.expression(inner)?;
                self.require_assignable(value_ty, self.return_type, "returned incompatible value")?;
                let expr = self.ir.add_expr(IrExpr::Return(Some(value)));
                self.ir.set_logical_type(expr, Ty::Nothing);
                Ok((expr, Ty::Nothing))
            }
            ExpressionKind::Call(call) => self.call(call),
        }
    }

    fn constant(&mut self, constant: &Constant) -> Result<(ExprId, Ty), String> {
        let (ir_const, ty) = match constant {
            Constant::Boolean(value) => (IrConst::Boolean(*value), Ty::Boolean),
            Constant::Int(value) => (IrConst::Int(*value), Ty::Int),
            Constant::Long(value) => (IrConst::Long(*value), Ty::Long),
            Constant::String(value) => {
                (IrConst::String(KtString::from(value.as_str())), Ty::String)
            }
            Constant::Null(ty) => {
                if !ty.nullable {
                    return Err("plugin IR produced a non-nullable null constant".into());
                }
                (IrConst::Null, ty_from_identity(ty, self.platform)?)
            }
        };
        let expr = self.ir.add_expr(IrExpr::Const(ir_const));
        self.ir.set_logical_type(expr, ty);
        Ok((expr, ty))
    }

    fn call(&mut self, call: &CallIr) -> Result<(ExprId, Ty), String> {
        let call_ty = ty_from_identity(&call.ty, self.platform)?;
        match &call.callee {
            Callee::Module { file, function } => {
                if !call.type_arguments.is_empty() {
                    return Err("plugin IR passed type arguments to a module function".into());
                }
                let target_file = *file as usize;
                let target_func = *function as usize;
                let target_callable = self
                    .encoded
                    .files
                    .get(target_file)
                    .and_then(|f| f.functions.get(target_func))
                    .copied()
                    .ok_or_else(|| {
                        format!("plugin IR called unknown module function ({file}, {function})")
                    })?;
                self.module_call(call, call_ty, target_callable)
            }
            Callee::External(identity) => self.external_call(call, call_ty, identity),
        }
    }

    fn module_call(
        &mut self,
        call: &CallIr,
        call_ty: Ty,
        target_callable: CallableId,
    ) -> Result<(ExprId, Ty), String> {
        let callable = self.index.callable(target_callable).ok_or_else(|| {
            format!("plugin IR called unknown module callable {target_callable:?}")
        })?;
        let header = self
            .index
            .declaration_header(callable.declaration)
            .ok_or_else(|| {
                "plugin IR called module callable with missing declaration header".to_string()
            })?;
        let (record, _) = crate::fir_lower::module_callable_record(self.index, target_callable)
            .map_err(|error| {
                format!("plugin IR called module function with missing metadata ({error:?})")
            })?;
        if header.flags.has(DeclarationFlags::SUSPEND) {
            return Err(format!(
                "plugin IR called suspend module function `{}` from a non-suspend function",
                record.name
            ));
        }
        if header.flags.has(DeclarationFlags::INLINE) || callable.is_inline() {
            return Err(format!(
                "plugin IR called inline module function `{}`",
                record.name
            ));
        }
        if (0..record.parameters.len() as u32).any(|ordinal| {
            self.index
                .callable_parameter(target_callable, ordinal)
                .is_some_and(|parameter| parameter.flags().is_vararg())
        }) {
            return Err(format!(
                "plugin IR called vararg module function `{}`",
                record.name
            ));
        }
        if record.owner.is_some() || self.index.callable_receiver(callable).is_some() {
            return Err(format!(
                "plugin IR called member module function `{}`",
                record.name
            ));
        }
        let expected_params = record.parameters.len();
        if call.arguments.len() != expected_params {
            return Err(format!(
                "plugin IR passed {} arguments to module function `{}` expecting {expected_params}",
                call.arguments.len(),
                record.name
            ));
        }
        let mut checked_args = Vec::with_capacity(expected_params);
        for (idx, argument) in call.arguments.iter().enumerate() {
            let Some(argument) = argument else {
                return Err(format!(
                    "plugin IR omitted a default argument on module function `{}`",
                    record.name
                ));
            };
            let (arg_id, arg_ty) = self.expression(argument)?;
            self.require_assignable(
                arg_ty,
                record.parameters[idx],
                &format!("passed argument {idx} to module function `{}`", record.name),
            )?;
            checked_args.push(IrCheckedArgument::Expression {
                parameter: idx as u32,
                value: arg_id,
                context: Default::default(),
            });
        }
        self.require_assignable(
            record.result,
            call_ty,
            &format!("typed call to module function `{}`", record.name),
        )?;
        let expr = lower_plugin_module_call(
            self.index,
            &mut self.templates,
            self.ir,
            self.owner,
            ModuleCallRequest {
                target: target_callable,
                dispatch: DispatchOperand {
                    receiver: None,
                    class: None,
                },
                extension_receiver: None,
                arguments: &checked_args,
                specialized_parameters: &record.parameters,
                substitutions: &[],
                source_line: None,
            },
        )
        .ok_or_else(|| format!("plugin IR cannot lower module call `{}`", record.name))?
        .map_err(|failure| {
            format!(
                "plugin IR cannot lower module call `{}`: {failure:?}",
                record.name
            )
        })?;
        self.ir.set_logical_type(expr, record.result);
        Ok((expr, record.result))
    }

    fn external_call(
        &mut self,
        call: &CallIr,
        call_ty: Ty,
        identity: &CallableIdentity,
    ) -> Result<(ExprId, Ty), String> {
        let ResolvedExternalCallable {
            ext_id,
            realization,
            overridden_declarations,
            layout,
            receiver_class,
            property,
        } = resolve_external_callable(self.platform, identity)?;

        if realization.callable.suspend {
            return Err(format!(
                "plugin IR called suspend dependency `{}` from a non-suspend function",
                realization.callable.name
            ));
        }
        if realization.callable.vararg_index.is_some() {
            return Err(format!(
                "plugin IR called vararg dependency `{}`",
                realization.callable.name
            ));
        }
        if call.type_arguments.len() != layout.type_parameters {
            return Err(format!(
                "plugin IR passed {} type arguments to `{}` expecting {}",
                call.type_arguments.len(),
                realization.callable.name,
                layout.type_parameters
            ));
        }
        let type_args = call
            .type_arguments
            .iter()
            .map(|ty| ty_from_identity(ty, self.platform))
            .collect::<Result<Vec<_>, _>>()?;
        let expected_args =
            usize::from(layout.dispatch) + usize::from(layout.extension) + layout.values;
        if call.arguments.len() != expected_args {
            return Err(format!(
                "plugin IR passed {} arguments to `{}` expecting {expected_args}",
                call.arguments.len(),
                realization.callable.name
            ));
        }

        let mut arg_iter = call.arguments.iter();
        let receiver = if layout.dispatch || layout.extension {
            let Some(receiver) = arg_iter.next().expect("checked argument length").as_ref() else {
                return Err(format!(
                    "plugin IR omitted receiver on call to `{}`",
                    realization.callable.name
                ));
            };
            Some(self.expression(receiver)?)
        } else {
            None
        };

        let mut value_operands = Vec::with_capacity(layout.values);
        for argument in arg_iter {
            value_operands.push(
                argument
                    .as_ref()
                    .map(|expr| self.expression(expr))
                    .transpose()?,
            );
        }

        let mut bindings: HashMap<TyParamName, Ty> = HashMap::default();
        let declaring_receiver_ty = if let Some(class_tn) = receiver_class {
            let (_, actual_recv_ty) = receiver.expect("member call has receiver");
            let applied_receiver =
                self.check_member_receiver(actual_recv_ty, class_tn, &realization.callable.name)?;
            let receiver_classifier = self.platform.classifier(class_tn).ok_or_else(|| {
                format!(
                    "plugin IR named unknown dependency class `{}`",
                    identity.classes.join(".")
                )
            })?;
            let declaring_applied = if let Some(SemanticCallableOwner::Classifier(
                declaring_class,
            )) = realization.declaration_owner
            {
                if declaring_class == class_tn {
                    for (formal, binding) in
                        classifier_bindings(&receiver_classifier, applied_receiver)
                    {
                        bindings.insert(formal, binding);
                    }
                    Some(applied_receiver)
                } else {
                    let applied_declaring = self
                            .applied_supertype_of(actual_recv_ty, declaring_class)
                            .ok_or_else(|| {
                                format!(
                                    "receiver `{actual_recv_ty:?}` does not conform to declaring class `{}`",
                                    realization.callable.name
                                )
                            })?;
                    if let Some(declaring_classifier) = self.platform.classifier(declaring_class) {
                        for (formal, binding) in
                            classifier_bindings(&declaring_classifier, applied_declaring)
                        {
                            bindings.insert(formal, binding);
                        }
                    }
                    for (formal, binding) in
                        classifier_bindings(&receiver_classifier, applied_receiver)
                    {
                        bindings.insert(formal, binding);
                    }
                    Some(applied_declaring)
                }
            } else {
                for (formal, binding) in classifier_bindings(&receiver_classifier, applied_receiver)
                {
                    bindings.insert(formal, binding);
                }
                None
            };
            declaring_applied
        } else {
            None
        };

        let formals: &[TyParamName] = realization
            .callable
            .generic_sig
            .as_ref()
            .map_or(&[], |signature| &signature.formals);
        for (&formal, &arg) in formals.iter().zip(&type_args) {
            bindings.insert(formal, arg);
        }

        let declared = realization
            .callable
            .declared_params
            .as_deref()
            .ok_or_else(|| {
                format!(
                    "dependency callable `{}` has no declared parameters",
                    realization.callable.name
                )
            })?;
        let substituted_declared = declared
            .iter()
            .map(|ty| ty.substitute_erased(&bindings))
            .collect::<Vec<_>>();
        let (extension_receiver_ty, value_param_types) = if layout.extension {
            let (recv, rest) = substituted_declared.split_first().ok_or_else(|| {
                format!(
                    "extension `{}` is missing declared receiver parameter",
                    realization.callable.name
                )
            })?;
            let (_, actual_recv_ty) = receiver.expect("extension call has receiver");
            self.require_assignable(
                actual_recv_ty,
                *recv,
                &format!(
                    "passed extension receiver to `{}`",
                    realization.callable.name
                ),
            )?;
            (Some(*recv), rest)
        } else {
            (None, substituted_declared.as_slice())
        };

        if value_param_types.len() != layout.values {
            return Err(format!(
                "dependency callable `{}` parameter count {} disagrees with layout {}",
                realization.callable.name,
                value_param_types.len(),
                layout.values
            ));
        }

        let mut checked_args = Vec::with_capacity(layout.values);
        let mut has_defaults = false;
        for (ordinal, (operand, &param_ty)) in
            value_operands.iter().zip(value_param_types).enumerate()
        {
            match operand {
                Some((arg_id, arg_ty)) => {
                    self.require_assignable(
                        *arg_ty,
                        param_ty,
                        &format!(
                            "passed argument {ordinal} to `{}`",
                            realization.callable.name
                        ),
                    )?;
                    checked_args.push(IrCheckedArgument::Expression {
                        parameter: ordinal as u32,
                        value: *arg_id,
                        context: Default::default(),
                    });
                }
                None => {
                    has_defaults = true;
                    if !supports_default_at(&realization, ordinal) {
                        return Err(format!(
                            "plugin IR omitted required argument {ordinal} on `{}`",
                            realization.callable.name
                        ));
                    }
                    checked_args.push(IrCheckedArgument::Default {
                        parameter: ordinal as u32,
                    });
                }
            }
        }
        if has_defaults
            && realization.callable.default_realization.is_none()
            && realization.callable.external_default_provider.is_none()
            && !realization.declares_parameter_defaults
        {
            return Err(format!(
                "plugin IR omitted default arguments on `{}` which has no default realization",
                realization.callable.name
            ));
        }

        let substituted_ret = if matches!(&identity.kind, CallableKind::PropertySetter { .. }) {
            Ty::Unit
        } else {
            realization
                .callable
                .declared_ret
                .or_else(|| realization.callable.generic_sig.as_ref().map(|s| s.ret))
                .unwrap_or(realization.callable.ret)
                .substitute_erased(&bindings)
        };
        self.require_assignable(
            substituted_ret,
            call_ty,
            &format!("typed call to `{}`", realization.callable.name),
        )?;

        let param_resolved = value_param_types
            .iter()
            .copied()
            .map(ResolvedTy::new)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("unpublishable plugin parameter type: {error:?}"))?;
        let result_resolved = ResolvedTy::new(substituted_ret)
            .map_err(|error| format!("unpublishable plugin return type: {error:?}"))?;

        if let Some(property_id) = property {
            let write = matches!(&identity.kind, CallableKind::PropertySetter { .. });
            let (getter, setter) = self
                .callables
                .freeze_plugin_external_property(property_id, self.platform)
                .map_err(|error| {
                    format!("cannot freeze external property {property_id:?}: {error:?}")
                })?;
            self.record_external_builtin_member(getter)?;
            if let Some(setter) = setter {
                self.record_external_builtin_member(setter)?;
            }
            let receiver_ty = receiver
                .map(|(_, ty)| ResolvedTy::new(ty))
                .transpose()
                .map_err(|error| format!("unpublishable plugin receiver type: {error:?}"))?;
            let expr = lower_plugin_external_property_access(
                self.index,
                &mut self.templates,
                self.ir,
                self.owner,
                ExternalPropertyRequest {
                    declaring_receiver: None,
                    target: property_id,
                    dispatch: FirPropertyDispatch::Ordinary,
                    receiver_ty,
                    parameters: &param_resolved,
                    result: result_resolved,
                    extension_receiver_parameter: None,
                    dispatch_receiver: DispatchOperand {
                        receiver: receiver.map(|(id, _)| id),
                        class: receiver_class,
                    },
                    extension_receiver: None,
                    arguments: &checked_args,
                    substitutions: &[],
                    write,
                },
            )
            .ok_or_else(|| {
                format!(
                    "plugin IR cannot lower dependency property `{}`",
                    realization.callable.name
                )
            })?;
            return Ok((expr, substituted_ret));
        }

        self.callables
            .freeze_plugin_external_callable(ext_id, self.platform)
            .map_err(|error| format!("cannot freeze external callable {ext_id:?}: {error:?}"))?;
        self.record_external_builtin_member(ext_id)?;
        if let Some(default_provider) = realization.callable.external_default_provider {
            self.callables
                .freeze_plugin_external_callable(default_provider, self.platform)
                .map_err(|error| {
                    format!(
                        "cannot freeze external default provider {default_provider:?}: {error:?}"
                    )
                })?;
            self.record_external_default_provider(default_provider);
        }

        let reified = &realization.callable.reified_type_parameter_ordinals;
        let substitutions = type_args
            .iter()
            .enumerate()
            .map(|(ordinal, &ty)| {
                let ordinal = ordinal as u32;
                let resolved = ResolvedTy::new(ty)
                    .map_err(|error| format!("unpublishable plugin type argument: {error:?}"))?;
                Ok(FirTypeSubstitution {
                    parameter: FirTypeParameterRef::External {
                        callable: ext_id,
                        ordinal,
                    },
                    reified: reified.contains(&ordinal),
                    value: resolved,
                    reified_runtime: resolved,
                    additional_bounds: Box::new([]),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;

        let (dispatch_receiver, extension_receiver, receiver_ty) = if layout.extension {
            (
                None,
                receiver.map(|(id, _)| id),
                extension_receiver_ty
                    .map(ResolvedTy::new)
                    .transpose()
                    .map_err(|error| format!("unpublishable extension receiver type: {error:?}"))?,
            )
        } else {
            (
                receiver.map(|(id, _)| id),
                None,
                receiver
                    .map(|(_, ty)| ResolvedTy::new(ty))
                    .transpose()
                    .map_err(|error| format!("unpublishable dispatch receiver type: {error:?}"))?,
            )
        };
        let declared_receiver = realization
            .callable
            .source_receiver
            .map(ResolvedTy::new)
            .transpose()
            .map_err(|error| format!("unpublishable declared receiver type: {error:?}"))?;
        let declaring_receiver = declaring_receiver_ty
            .map(ResolvedTy::new)
            .transpose()
            .map_err(|error| format!("unpublishable declaring receiver type: {error:?}"))?;
        let declared_result = realization
            .callable
            .declared_ret
            .map(ResolvedTy::new)
            .transpose()
            .map_err(|error| format!("unpublishable declared result type: {error:?}"))?;
        let overridden_results = realization
            .callable
            .overridden_results
            .iter()
            .copied()
            .map(ResolvedTy::new)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("unpublishable overridden result type: {error:?}"))?;

        let expr = lower_plugin_external_call(
            self.index,
            &mut self.templates,
            self.ir,
            self.owner,
            ExternalCallRequest {
                target: ext_id,
                singleton_dispatch: realization
                    .callable
                    .singleton_dispatch
                    .as_deref()
                    .map(|singleton| singleton.classifier),
                default_provider: realization.callable.external_default_provider,
                receiver_ty,
                declared_receiver,
                declaring_receiver,
                parameters: &param_resolved,
                result: result_resolved,
                declared_result,
                overridden_results: &overridden_results,
                semantic_role: None,
                overridden_declarations: &overridden_declarations,
                suspend: false,
                inline: realization.callable.inline,
                inline_plan: None,
                substitutions: &substitutions,
                extension_receiver_parameter: None,
                dispatch_receiver,
                dispatch_class: receiver_class,
                extension_receiver,
                arguments: &checked_args,
                source_line: None,
            },
        )
        .ok_or_else(|| {
            format!(
                "plugin IR cannot lower dependency call `{}`",
                realization.callable.name
            )
        })?;
        if realization.callable.inline.can_inline()
            && self.ir.same_module_inlining() == SameModuleInlining::ExpandInIr
        {
            let expanded_callables = self
                .callables
                .freeze_plugin_ir_dependencies(self.ir, self.platform)
                .map_err(|error| {
                    format!("cannot freeze expanded inline dependencies: {error:?}")
                })?;
            for identity in expanded_callables {
                self.record_external_builtin_member(identity)?;
            }
        }
        Ok((expr, substituted_ret))
    }

    fn applied_supertype_of(&self, sub: Ty, target: TypeName) -> Option<Ty> {
        let module_symbols = StreamedModuleSymbols::for_file(self.index, self.file_idx as u32);
        let composite = CompositeSource::new(vec![&module_symbols, self.platform]);
        let oracle = SourceOracle(&composite);
        if can_be_null(&oracle, sub) {
            return None;
        }
        applied_supertype(&oracle, sub, Ty::obj_name(target))
    }

    fn check_member_receiver(
        &self,
        actual_recv_ty: Ty,
        class_tn: TypeName,
        callable_name: &str,
    ) -> Result<Ty, String> {
        self.applied_supertype_of(actual_recv_ty, class_tn)
            .ok_or_else(|| {
                format!(
                    "plugin IR passed receiver `{}` to member `{callable_name}`",
                    format_ty(actual_recv_ty),
                )
            })
    }

    fn record_external_builtin_member(
        &mut self,
        identity: ExternalCallableId,
    ) -> Result<(), String> {
        let module_symbols = StreamedModuleSymbols::for_file(self.index, self.file_idx as u32);
        let composite = CompositeSource::new(vec![&module_symbols, self.platform]);
        record_builtin_member(
            &mut self.ir.external_builtin_implementations,
            &composite,
            identity,
        )
        .map_err(|id| format!("missing builtin implementation facts for external member {id:?}"))
    }

    fn record_external_default_provider(&mut self, identity: ExternalCallableId) {
        let module_symbols = StreamedModuleSymbols::for_file(self.index, self.file_idx as u32);
        let composite = CompositeSource::new(vec![&module_symbols, self.platform]);
        record_builtin_default_provider(
            &mut self.ir.external_builtin_implementations,
            &composite,
            identity,
        );
    }
}

fn supports_default_at(realization: &ExternalCallableRealization, ordinal: usize) -> bool {
    if !realization.default_parameters.is_empty() {
        return realization
            .default_parameters
            .get(ordinal)
            .copied()
            .unwrap_or(false);
    }
    realization.callable.default_realization.is_some()
        || realization.callable.external_default_provider.is_some()
        || realization.declares_parameter_defaults
}

fn format_ty(ty: Ty) -> String {
    use crate::types::TyKind;
    match ty.kind() {
        TyKind::Unit => "Unit".to_string(),
        TyKind::Nothing => "Nothing".to_string(),
        TyKind::Null => "Nothing?".to_string(),
        TyKind::Nullable(inner) => format!("{}?", format_ty(inner)),
        TyKind::Obj(name, args) if args.is_empty() => name.segment_ref().to_string(),
        TyKind::Obj(name, args) => {
            let rendered = args.iter().copied().map(format_ty).collect::<Vec<_>>();
            format!("{}<{}>", name.segment_ref(), rendered.join(", "))
        }
        _ => format!("{ty:?}"),
    }
}

struct ResolvedExternalCallable {
    ext_id: ExternalCallableId,
    realization: ExternalCallableRealization,
    overridden_declarations: Box<[crate::types::OverriddenDeclaration]>,
    layout: Layout,
    receiver_class: Option<TypeName>,
    property: Option<ExternalPropertyId>,
}

struct CandidateExternal {
    id: ExternalCallableId,
    receiver_rank: u32,
    overridden_declarations: Box<[crate::types::OverriddenDeclaration]>,
}

fn resolve_external_callable(
    platform: &dyn SemanticPlatform,
    identity: &CallableIdentity,
) -> Result<ResolvedExternalCallable, String> {
    let Some(member_name) = callable_kind_name(&identity.kind) else {
        return Err(format!(
            "plugin IR named unsupported external callable kind `{:?}`",
            identity.kind
        ));
    };
    if !identity.context_parameters.is_empty() {
        return Err(format!(
            "plugin IR named callable `{member_name}` with context parameters",
        ));
    }

    let receiver_class = if identity.classes.is_empty() {
        None
    } else {
        Some(classifier_type_name(&ClassName {
            package: identity.package.clone(),
            classes: identity.classes.clone(),
        })?)
    };

    let candidates: Vec<CandidateExternal> = if let Some(class_tn) = receiver_class {
        let Some(classifier) = platform.classifier(class_tn) else {
            return Err(format!(
                "plugin IR named unknown dependency class `{}` in `{}`",
                identity.classes.join("."),
                identity.package
            ));
        };
        let receiver_self = classifier.declared_self_type(class_tn);
        let family = members_in_hierarchy(platform, receiver_self, member_name);
        candidate_ids_for_kind(&identity.kind, family.functions(), family.properties())
    } else {
        let package = package_type_name(&identity.package)?;
        let resolved = platform.symbols(SymbolNamespace::Package(package), member_name);
        candidate_ids_for_kind(
            &identity.kind,
            resolved.callables.functions(),
            resolved.callables.properties(),
        )
    };

    let mut matched: Vec<(u32, ResolvedExternalCallable)> = Vec::new();
    for candidate in candidates {
        let Some(realization) = platform.external_callable(candidate.id) else {
            continue;
        };
        let Ok((candidate_identity, layout)) =
            external_callable_identity(platform, &realization, receiver_class)
        else {
            continue;
        };
        if &candidate_identity == identity {
            let property = realization.callable.external_property_identity;
            let overridden_declarations = if candidate.overridden_declarations.is_empty() {
                realization.callable.overridden_declarations.clone()
            } else {
                candidate.overridden_declarations
            };
            matched.push((
                candidate.receiver_rank,
                ResolvedExternalCallable {
                    ext_id: candidate.id,
                    realization,
                    overridden_declarations,
                    layout,
                    receiver_class,
                    property,
                },
            ));
        }
    }

    let Some(min_rank) = matched.iter().map(|(rank, _)| *rank).min() else {
        return Err(format!(
            "plugin IR called unknown external callable `{}` in `{}`",
            member_name, identity.package
        ));
    };
    matched.retain(|(rank, _)| *rank == min_rank);
    if matched.len() > 1 {
        return Err(format!(
            "plugin IR call to `{}.{member_name}` matched multiple dependency callables",
            identity.package
        ));
    }
    Ok(matched.pop().expect("non-empty nearest matches").1)
}

fn callable_kind_name(kind: &CallableKind) -> Option<&str> {
    match kind {
        CallableKind::Function { name }
        | CallableKind::Property { name }
        | CallableKind::PropertySetter { name } => Some(name),
        CallableKind::Constructor => None,
    }
}

fn candidate_ids_for_kind(
    kind: &CallableKind,
    functions: &[crate::libraries::FunctionInfo],
    properties: &[crate::libraries::PropertyInfo],
) -> Vec<CandidateExternal> {
    match kind {
        CallableKind::Function { .. } => {
            collect_unique_candidates(functions.iter().filter_map(|func| {
                Some(CandidateExternal {
                    id: func.callable.external_identity?,
                    receiver_rank: func.receiver_rank,
                    overridden_declarations: func.callable.overridden_declarations.clone(),
                })
            }))
        }
        CallableKind::Property { .. } => {
            collect_unique_candidates(properties.iter().filter_map(|prop| {
                Some(CandidateExternal {
                    id: prop.getter.external_identity?,
                    receiver_rank: prop.receiver_rank,
                    overridden_declarations: prop.getter.overridden_declarations.clone(),
                })
            }))
        }
        CallableKind::PropertySetter { .. } => {
            collect_unique_candidates(properties.iter().filter_map(|prop| {
                let setter = prop.setter.as_deref()?;
                Some(CandidateExternal {
                    id: setter.external_identity?,
                    receiver_rank: prop.receiver_rank,
                    overridden_declarations: setter.overridden_declarations.clone(),
                })
            }))
        }
        CallableKind::Constructor => Vec::new(),
    }
}

fn collect_unique_candidates(
    candidates: impl Iterator<Item = CandidateExternal>,
) -> Vec<CandidateExternal> {
    let mut seen: HashMap<ExternalCallableId, usize> = HashMap::default();
    let mut unique: Vec<CandidateExternal> = Vec::new();
    for candidate in candidates {
        match seen.get(&candidate.id).copied() {
            Some(idx) if candidate.receiver_rank < unique[idx].receiver_rank => {
                unique[idx] = candidate;
            }
            Some(_) => {}
            None => {
                seen.insert(candidate.id, unique.len());
                unique.push(candidate);
            }
        }
    }
    unique
}

#[cfg(test)]
mod tests;
