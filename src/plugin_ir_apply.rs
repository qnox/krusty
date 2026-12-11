//! Applies a [`ModuleIrPlugin`] over a checked module and lowers its rewritten IR back onto
//! common IR files before target emission.

use krusty_plugin_api::ir::{
    BodyIr, CallIr, CallableIdentity, CallableKind, Callee, ClassName, Constant, ExpressionIr,
    ExpressionKind, FunctionIr, ModuleIr, StatementIr, ValueId, VariableIr,
};
use krusty_plugin_api::ModuleIrPlugin;

use crate::backend::{Artifact, Backend, CheckedBackendCallables};
use crate::compiler::{
    emit_analyzed_observing_and_transforming, inline_body_was_expanded, ArtifactOrigin,
    CheckedBodyObserver, ModuleFile, ObservedBody, ObservedModule, ObservedModuleTransform,
};
use crate::diag::{DiagSink, DiagnosticKind, Span};
use crate::fir::{
    CallableId, ExternalCallableId, FirTypeParameterRef, ResolvedModuleIndex, SourceFileId,
};
use crate::frontend::StreamingSourceSetAnalysis;
use crate::fx_hash::{HashMap, HashSet};
use crate::ir::{Callee as IrCallee, FunId, IrCheckedSubstitution, IrConst, IrExpr, IrFile};
use crate::kt_string::KtString;
use crate::libraries::{ExternalCallableKind, ExternalCallableRealization, SemanticPlatform};
use crate::plugin_ir::{
    classifier_type_name, external_callable_identity, package_type_name, ty_from_identity,
    EncodedModule, Layout, ModuleIrEncoder,
};
use crate::resolve::{PassTwoSymbols, RepresentedOverrides};
use crate::symbol_resolver::{builtin_implementation_facts, members_in_hierarchy};
use crate::symbol_source::SymbolNamespace;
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
    let pass = PluginIrPass {
        encoder: ModuleIrEncoder::new(paths),
        plugin,
    };
    emit_analyzed_observing_and_transforming(analysis, stems, backend, pass, diags, sink);
}

struct PluginIrPass<'p> {
    encoder: ModuleIrEncoder<'p>,
    plugin: &'p mut dyn ModuleIrPlugin,
}

impl CheckedBodyObserver for PluginIrPass<'_> {
    fn begin_module(&mut self, module: ObservedModule<'_>) {
        self.encoder.begin_module(module);
    }

    fn observe(&mut self, observed: ObservedBody<'_>) {
        self.encoder.observe(observed);
    }
}

impl ObservedModuleTransform for PluginIrPass<'_> {
    fn finish_and_transform(
        self,
        files: &mut [ModuleFile<'_>],
        symbols: &PassTwoSymbols,
        index: &ResolvedModuleIndex,
        dispatched_classes: &[TypeName],
        diags: &mut DiagSink,
    ) {
        let encoded = match self.encoder.finish_encoded() {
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
        apply_module_ir(
            files,
            symbols.semantic_platform(),
            index,
            dispatched_classes,
            &encoded,
            &transformed,
            diags,
        );
    }
}

struct LocalValue {
    ty: Ty,
    mutable: bool,
}

fn apply_module_ir(
    files: &mut [ModuleFile<'_>],
    platform: &dyn SemanticPlatform,
    index: &ResolvedModuleIndex,
    dispatched_classes: &[TypeName],
    encoded: &EncodedModule,
    transformed: &ModuleIr,
    diags: &mut DiagSink,
) {
    if let Err((source, message)) = apply_checked(
        files,
        platform,
        index,
        dispatched_classes,
        encoded,
        transformed,
    ) {
        diags.set_file(source.raw());
        diags.error_kind(Span::new(0, 0), DiagnosticKind::PluginRefusal, message);
    }
}

fn apply_checked(
    files: &mut [ModuleFile<'_>],
    platform: &dyn SemanticPlatform,
    index: &ResolvedModuleIndex,
    dispatched_classes: &[TypeName],
    encoded: &EncodedModule,
    transformed: &ModuleIr,
) -> Result<(), (SourceFileId, String)> {
    let default_source = files
        .first()
        .map_or_else(|| SourceFileId::from_raw(0), |file| file.source);
    if files.len() != encoded.files.len() || transformed.files.len() != encoded.files.len() {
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
            let context = ApplyContext {
                platform,
                index,
                dispatched_classes,
                encoded,
            };
            decode_function_body(files, file_idx, fun_id, &context, output_func)
                .map_err(|message| (source, message))?;
        }
    }
    Ok(())
}

struct ApplyContext<'a> {
    platform: &'a dyn SemanticPlatform,
    index: &'a ResolvedModuleIndex,
    dispatched_classes: &'a [TypeName],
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
    context: &ApplyContext<'_>,
    function: &FunctionIr,
) -> Result<(), String> {
    let mut values = function
        .parameters
        .iter()
        .map(|parameter| {
            Ok(LocalValue {
                ty: ty_from_identity(&parameter.ty)?,
                mutable: false,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;

    let mut decoder = BodyDecoder {
        ir: files[file_idx].ir,
        callables: files[file_idx].callables,
        file_idx,
        platform: context.platform,
        index: context.index,
        dispatched_classes: context.dispatched_classes,
        encoded: context.encoded,
        values: &mut values,
    };
    let block = decoder.body(&function.body)?;
    files[file_idx].ir.functions[fun_id as usize].body = Some(block);
    Ok(())
}

struct BodyDecoder<'a> {
    ir: &'a mut IrFile,
    callables: &'a mut CheckedBackendCallables,
    file_idx: usize,
    platform: &'a dyn SemanticPlatform,
    index: &'a ResolvedModuleIndex,
    dispatched_classes: &'a [TypeName],
    encoded: &'a EncodedModule,
    values: &'a mut Vec<LocalValue>,
}

impl BodyDecoder<'_> {
    fn body(&mut self, body: &BodyIr) -> Result<crate::ir::ExprId, String> {
        let mut stmts = Vec::with_capacity(body.statements.len());
        for statement in &body.statements {
            stmts.push(self.statement(statement)?);
        }
        let block = self.ir.add_expr(IrExpr::Block { stmts, value: None });
        self.ir.set_logical_type(block, Ty::Unit);
        Ok(block)
    }

    fn statement(&mut self, statement: &StatementIr) -> Result<crate::ir::ExprId, String> {
        match statement {
            StatementIr::Variable(variable) => self.variable(variable),
            StatementIr::Expression(expression) => self.expression(expression).map(|(id, _)| id),
        }
    }

    fn variable(&mut self, variable: &VariableIr) -> Result<crate::ir::ExprId, String> {
        let ty = ty_from_identity(&variable.ty)?;
        let init = variable
            .initializer
            .as_ref()
            .map(|initializer| self.expression(initializer).map(|(id, _)| id))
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

    fn expression(&mut self, expression: &ExpressionIr) -> Result<(crate::ir::ExprId, Ty), String> {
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
                let Some(local) = self.values.get(*slot as usize) else {
                    return Err(format!("plugin IR assigned unknown local slot {slot}"));
                };
                if !local.mutable {
                    return Err(format!("plugin IR assigned immutable local slot {slot}"));
                }
                let (value, _) = self.expression(to)?;
                let expr = self.ir.add_expr(IrExpr::SetValue { var: *slot, value });
                self.ir.set_logical_type(expr, Ty::Unit);
                Ok((expr, Ty::Unit))
            }
            ExpressionKind::Return(inner) => {
                let (value, _) = self.expression(inner)?;
                let expr = self.ir.add_expr(IrExpr::Return(Some(value)));
                self.ir.set_logical_type(expr, Ty::Nothing);
                Ok((expr, Ty::Nothing))
            }
            ExpressionKind::Call(call) => self.call(call),
        }
    }

    fn constant(&mut self, constant: &Constant) -> Result<(crate::ir::ExprId, Ty), String> {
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
                (IrConst::Null, ty_from_identity(ty)?)
            }
        };
        let expr = self.ir.add_expr(IrExpr::Const(ir_const));
        self.ir.set_logical_type(expr, ty);
        Ok((expr, ty))
    }

    fn call(&mut self, call: &CallIr) -> Result<(crate::ir::ExprId, Ty), String> {
        let call_ty = ty_from_identity(&call.ty)?;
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
                self.module_call(call, call_ty, target_file, target_callable)
            }
            Callee::External(identity) => self.external_call(call, call_ty, identity),
        }
    }

    fn module_call(
        &mut self,
        call: &CallIr,
        call_ty: Ty,
        target_file: usize,
        target_callable: CallableId,
    ) -> Result<(crate::ir::ExprId, Ty), String> {
        let (record, _) = crate::fir_lower::module_callable_record(self.index, target_callable)
            .map_err(|error| {
                format!("plugin IR called module function with missing metadata ({error:?})")
            })?;
        let expected_params = record.parameters.len();
        if call.arguments.len() != expected_params {
            return Err(format!(
                "plugin IR passed {} arguments to module function `{}` expecting {expected_params}",
                call.arguments.len(),
                record.name
            ));
        }
        let mut args = Vec::with_capacity(expected_params);
        for argument in &call.arguments {
            let Some(argument) = argument else {
                return Err(format!(
                    "plugin IR omitted a default argument on module function `{}`",
                    record.name
                ));
            };
            args.push(self.expression(argument)?.0);
        }
        let callee = if target_file == self.file_idx {
            let local_fun_id = self
                .ir
                .checked_callable_functions
                .get(&target_callable)
                .copied()
                .ok_or_else(|| format!("missing local function id for `{}`", record.name))?;
            IrCallee::Local(local_fun_id)
        } else {
            let entry = self
                .ir
                .referenced_module_callables
                .entry(target_callable)
                .or_insert_with(|| record.clone());
            IrCallee::Module {
                target: target_callable,
                name: entry.name.to_string(),
                params: entry.parameters.to_vec(),
                ret: entry.result,
            }
        };
        let expr = self.ir.add_expr(IrExpr::Call {
            callee: Box::new(callee),
            dispatch_receiver: None,
            args,
        });
        self.ir.set_logical_type(expr, call_ty);
        self.ir.call_declared_ret.insert(expr, record.result);
        self.ir.call_declared_params.insert(expr, record.parameters);
        Ok((expr, call_ty))
    }

    fn external_call(
        &mut self,
        call: &CallIr,
        call_ty: Ty,
        identity: &CallableIdentity,
    ) -> Result<(crate::ir::ExprId, Ty), String> {
        let (ext_id, realization, layout, receiver_class) =
            resolve_external_callable(self.platform, identity)?;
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
            .map(ty_from_identity)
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
        let dispatch_receiver = if layout.dispatch || layout.extension {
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
        let mut args = Vec::with_capacity(layout.values);
        let mut defaults = Vec::new();
        for (ordinal, argument) in arg_iter.enumerate() {
            match argument {
                Some(argument) => args.push(self.expression(argument)?.0),
                None => defaults.push(ordinal as u32),
            }
        }
        if !defaults.is_empty() && realization.callable.default_realization.is_none() {
            return Err(format!(
                "plugin IR omitted default arguments on `{}` which has no default realization",
                realization.callable.name
            ));
        }

        let formals: &[TyParamName] = realization
            .callable
            .generic_sig
            .as_ref()
            .map_or(&[], |signature| &signature.formals);
        let mut bindings: HashMap<TyParamName, Ty> = HashMap::default();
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
        let (source_receiver, params) = if layout.extension {
            let (recv, rest) = substituted_declared.split_first().ok_or_else(|| {
                format!(
                    "extension `{}` is missing declared receiver parameter",
                    realization.callable.name
                )
            })?;
            (Some(*recv), rest.to_vec())
        } else {
            (dispatch_receiver.map(|(_, ty)| ty), substituted_declared)
        };

        let reified = &realization.callable.reified_type_parameter_ordinals;
        let substitutions = type_args
            .iter()
            .enumerate()
            .map(|(ordinal, &ty)| {
                let ordinal = ordinal as u32;
                IrCheckedSubstitution {
                    parameter: FirTypeParameterRef::External {
                        callable: ext_id,
                        ordinal,
                    },
                    reified: reified.contains(&ordinal),
                    value: ty,
                    reified_runtime: ty,
                    additional_bounds: Vec::new(),
                }
            })
            .collect();

        let builtin_implementations = if realization.kind == ExternalCallableKind::Member {
            if let Some(SemanticCallableOwner::Classifier(owner)) = realization.declaration_owner {
                let base = builtin_implementation_facts(
                    self.platform,
                    owner,
                    &realization.callable.name,
                    ext_id,
                );
                let completed = RepresentedOverrides::new(self.platform, self.dispatched_classes)
                    .complete(ext_id, &base)
                    .map_err(|id| format!("cannot complete builtin overrides for {id:?}"))?;
                Some(completed)
            } else {
                None
            }
        } else {
            None
        };

        self.callables
            .freeze_plugin_external_callable(ext_id, self.platform, builtin_implementations)
            .map_err(|error| format!("cannot freeze external callable {ext_id:?}: {error:?}"))?;

        let expr = self.ir.add_expr(IrExpr::Call {
            callee: Box::new(IrCallee::External {
                target: ext_id,
                default_provider: None,
                params,
                ret: call_ty,
                substitutions,
                defaults,
                extension_receiver_parameter: None,
                operator: None,
            }),
            dispatch_receiver: dispatch_receiver.map(|(id, _)| id),
            args,
        });
        self.ir.set_logical_type(expr, call_ty);
        if let Some(class) = receiver_class {
            self.ir.dispatch_classes.insert(expr, class);
        }
        if let Some(receiver_ty) = source_receiver {
            self.ir.ext_call_source_receiver.insert(expr, receiver_ty);
        }
        if let Some(ret) = realization
            .callable
            .declared_ret
            .or_else(|| realization.callable.generic_sig.as_ref().map(|s| s.ret))
        {
            self.ir.call_declared_ret.insert(expr, ret);
        }
        if let Some(role) = realization.callable.semantic_role {
            self.ir.semantic_call_roles.insert(expr, role);
        }
        if realization.callable.inline.can_inline() {
            self.ir.inline_call_sites.insert(expr);
        }
        Ok((expr, call_ty))
    }
}

fn resolve_external_callable(
    platform: &dyn SemanticPlatform,
    identity: &CallableIdentity,
) -> Result<
    (
        ExternalCallableId,
        ExternalCallableRealization,
        Layout,
        Option<TypeName>,
    ),
    String,
> {
    let CallableKind::Function { name } = &identity.kind else {
        return Err(format!(
            "plugin IR named unsupported external callable kind `{:?}`",
            identity.kind
        ));
    };
    if !identity.context_parameters.is_empty() {
        return Err(format!(
            "plugin IR named function `{name}` with context parameters"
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

    let candidate_ids: Vec<ExternalCallableId> = if let Some(class_tn) = receiver_class {
        let receiver_self = platform
            .classifier(class_tn)
            .map(|classifier| classifier.declared_self_type(class_tn))
            .unwrap_or_else(|| Ty::obj_name(class_tn));
        let family = members_in_hierarchy(platform, receiver_self, name);
        collect_unique_ids(
            family
                .functions()
                .iter()
                .filter_map(|func| func.callable.external_identity),
        )
    } else {
        let package = package_type_name(&identity.package)?;
        let resolved = platform.symbols(SymbolNamespace::Package(package), name);
        collect_unique_ids(
            resolved
                .callables
                .functions()
                .iter()
                .filter_map(|func| func.callable.external_identity),
        )
    };

    let mut matched = None;
    for ext_id in candidate_ids {
        let Some(realization) = platform.external_callable(ext_id) else {
            continue;
        };
        let Ok((candidate_identity, layout)) =
            external_callable_identity(&realization, receiver_class)
        else {
            continue;
        };
        if &candidate_identity == identity {
            if matched.is_some() {
                return Err(format!(
                    "plugin IR call to `{}.{name}` matched multiple dependency callables",
                    identity.package
                ));
            }
            matched = Some((ext_id, realization, layout, receiver_class));
        }
    }

    matched.ok_or_else(|| {
        format!(
            "plugin IR called unknown external callable `{}` in `{}`",
            name, identity.package
        )
    })
}

fn collect_unique_ids(ids: impl Iterator<Item = ExternalCallableId>) -> Vec<ExternalCallableId> {
    let mut seen = HashSet::default();
    let mut unique = Vec::new();
    for id in ids {
        if seen.insert(id) {
            unique.push(id);
        }
    }
    unique
}
