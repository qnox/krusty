//! Applies a [`ModuleIrPlugin`] over a checked module and lowers its rewritten IR back onto
//! common IR files before target emission.

mod external_calls;
mod lambdas;
mod loops;

use krusty_plugin_api::ir::{
    BlockIr, BodyIr, CallIr, CallOrigin, CallableKind, Callee, ClassIr, ClassName, Constant,
    ExpressionIr, ExpressionKind, FunctionIr, ModuleIr, StatementIr, TryIr, TypeOperator,
    TypeOperatorIr, ValueId, VariableIr, WhenIr, WhenOrigin,
};
use krusty_plugin_api::ModuleIrPlugin;

use crate::assignable::{applied_supertype, can_be_null, is_assignable, TyCtx};
use crate::backend::{Artifact, Backend, CheckedBackendCallables, DependencyMetadata};
use crate::compiler::{
    emit_analyzed_with_observer, inline_body_was_expanded, ArtifactOrigin, CheckedBodyObserver,
    CheckedModuleTransform, EmissionSession, EmittedDependencyModule, ModuleFile,
    ModuleTransformContext, ObservedBody, ObservedDeclarationUnit, ObservedModule,
};
use crate::diag::{DiagSink, DiagnosticKind, Span};
use crate::fir::{
    CallableId, DeclarationFlags, DeclarationId, ResolvedModuleIndex, SourceFileId,
    StreamedModuleSymbols,
};
use crate::fir_lower::{
    lower_plugin_module_call, publish_module_classifier, publish_module_construction,
    publish_property, DependencyInlineTemplates, DependencyTemplateCache, DispatchOperand,
    ModuleCallRequest,
};
use crate::frontend::StreamingSourceSetAnalysis;
use crate::ir::{
    ExprId, FunId, IrCallOperator, IrCatch, IrCheckedArgument, IrCheckedOperation, IrConcatForm,
    IrConst, IrExpr, IrTypeOp, IrWhenOrigin, SafeCastShape,
};
use crate::kt_string::KtString;
use crate::libraries::{SemanticPlatform, TypeKind};
use crate::plugin_ir::{EncodedModule, ModuleIrEncoder};
use crate::plugin_types::{classifier_type_name, ty_from_identity};
use crate::symbol_resolver::SourceOracle;
use crate::symbol_source::{CompositeSource, SymbolSource};
use crate::types::{Ty, TypeName};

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

/// Emits one module into an [`EmissionSession`] with `plugin` inspecting and rewriting the
/// module's checked IR before dependency metadata recording or target lowering runs.
pub fn emit_module_with_module_ir_plugin<B: Backend, M: DependencyMetadata>(
    session: &mut EmissionSession<'_, B>,
    analysis: impl Into<StreamingSourceSetAnalysis>,
    stems: &[String],
    paths: &[String],
    metadata: &M,
    plugin: &mut dyn ModuleIrPlugin,
    diags: &mut DiagSink,
) -> Option<EmittedDependencyModule> {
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
        return None;
    }
    session.emit_module_with_observer(
        analysis,
        stems,
        metadata,
        PluginIrObserver(ModuleIrEncoder::new(paths)),
        |observer| PluginIrTransform {
            encoder: Some(observer.0),
            plugin,
        },
        diags,
    )
}

struct PluginIrObserver<'p>(ModuleIrEncoder<'p>);

impl CheckedBodyObserver for PluginIrObserver<'_> {
    fn begin_module(&mut self, module: ObservedModule<'_>) {
        self.0.begin_module(module);
    }

    fn observe_declaration_unit(&mut self, unit: ObservedDeclarationUnit<'_>) {
        self.0.observe_declaration_unit(unit);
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

#[derive(Clone)]
pub(super) struct ScopedLocal {
    pub(super) ir_slot: u32,
    pub(super) ty: Ty,
    pub(super) mutable: bool,
    pub(super) is_parameter: bool,
    pub(super) name: String,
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
        if output_file.properties != input_file.properties {
            return Err((
                source,
                format!(
                    "compiler plugin changed a property in `{}`, which krusty cannot apply yet",
                    input_file.path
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
        if output_file.classes.len() != input_file.classes.len() {
            return Err((
                source,
                format!(
                    "compiler plugin returned {} classes in `{}` for {} encoded classes",
                    output_file.classes.len(),
                    input_file.path,
                    input_file.classes.len()
                ),
            ));
        }
        for (input_class, output_class) in input_file.classes.iter().zip(&output_file.classes) {
            verify_class_header(source, input_class, output_class)?;
        }
    }

    for file_idx in 0..encoded.files.len() {
        let source = encoded.files[file_idx].source;
        let func_count = encoded.ir.files[file_idx].functions.len();
        let mut rewritten = false;
        for func_idx in 0..func_count {
            let input_func = &encoded.ir.files[file_idx].functions[func_idx];
            let output_func = &transformed.files[file_idx].functions[func_idx];
            let callable = encoded.files[file_idx].functions[func_idx];
            if apply_function_rewrite(
                files,
                file_idx,
                source,
                callable,
                None,
                context,
                (input_func, output_func),
            )? {
                rewritten = true;
            }
        }
        let class_count = encoded.ir.files[file_idx].classes.len();
        for class_idx in 0..class_count {
            let encoded_class = &encoded.files[file_idx].classes[class_idx];
            let input_class = &encoded.ir.files[file_idx].classes[class_idx];
            let output_class = &transformed.files[file_idx].classes[class_idx];
            let owner_ty = Ty::obj_name(encoded_class.classifier);
            for (func_idx, callable) in encoded_class.functions.iter().copied().enumerate() {
                let input_func = &input_class.functions[func_idx];
                let output_func = &output_class.functions[func_idx];
                if apply_function_rewrite(
                    files,
                    file_idx,
                    source,
                    callable,
                    Some(owner_ty),
                    context,
                    (input_func, output_func),
                )? {
                    rewritten = true;
                }
            }
        }
        if rewritten {
            let ir = &mut *files[file_idx].ir;
            ir.record_lambda_exits();
            ir.record_klib_checks();
            ir.validate_determined_types().map_err(|err| {
                (
                    source,
                    format!("plugin IR left an undetermined type: {err:?}"),
                )
            })?;
            ir.validate_semantic_contracts().map_err(|err| {
                (
                    source,
                    format!("plugin IR violated common IR contract: {err:?}"),
                )
            })?;
            ir.validate_complete_facts(source)
                .map_err(|err| (source, format!("plugin IR left incomplete facts: {err:?}")))?;
        }
    }
    Ok(())
}

/// Whether `expression` is kotlinc's call of `noWhenBranchMatchedException()`.
fn is_no_branch_matched(expression: &ExpressionIr) -> bool {
    matches!(
        &expression.kind,
        ExpressionKind::Call(call)
            if call.arguments.is_empty()
                && matches!(
                    &call.callee,
                    Callee::External(identity)
                        if identity.package == "kotlin.internal.ir"
                            && identity.classes.is_empty()
                            && matches!(
                                &identity.kind,
                                CallableKind::Function { name }
                                    if name == "noWhenBranchMatchedException"
                            )
                )
    )
}

struct ApplyContext<'a> {
    platform: &'a dyn SemanticPlatform,
    index: &'a ResolvedModuleIndex,
    dependency_templates: Option<std::rc::Rc<dyn DependencyInlineTemplates>>,
    encoded: &'a EncodedModule,
}

fn apply_function_rewrite(
    files: &mut [ModuleFile<'_>],
    file_idx: usize,
    source: SourceFileId,
    callable: CallableId,
    dispatch_receiver: Option<Ty>,
    context: &ApplyContext<'_>,
    (input_func, output_func): (&FunctionIr, &FunctionIr),
) -> Result<bool, (SourceFileId, String)> {
    if output_func == input_func {
        return Ok(false);
    }
    verify_signature(source, input_func, output_func)?;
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
    decode_function_body(
        files,
        file_idx,
        fun_id,
        declaration,
        dispatch_receiver,
        context,
        output_func,
    )
    .map_err(|message| (source, message))?;
    Ok(true)
}

fn verify_class_header(
    source: SourceFileId,
    input: &ClassIr,
    output: &ClassIr,
) -> Result<(), (SourceFileId, String)> {
    if output.name != input.name
        || output.outer != input.outer
        || output.companion != input.companion
        || output.kind != input.kind
        || output.visibility != input.visibility
        || output.modality != input.modality
        || output.super_types != input.super_types
        || output.annotations != input.annotations
        || output.constructor != input.constructor
        || output.secondary_constructors != input.secondary_constructors
        || output.initializers != input.initializers
        || output.properties != input.properties
    {
        return Err((
            source,
            format!(
                "compiler plugin changed declaration of class `{}`",
                input.name
            ),
        ));
    }
    if output.functions.len() != input.functions.len() {
        return Err((
            source,
            format!(
                "compiler plugin returned {} methods in `{}` for {} encoded methods",
                output.functions.len(),
                input.name,
                input.functions.len()
            ),
        ));
    }
    Ok(())
}

fn verify_signature(
    source: SourceFileId,
    input: &FunctionIr,
    output: &FunctionIr,
) -> Result<(), (SourceFileId, String)> {
    if output.name != input.name
        || output.modality != input.modality
        || output.is_operator != input.is_operator
        || output.is_infix != input.is_infix
        || output.body.is_some() != input.body.is_some()
        || output.visibility != input.visibility
        || output.parameters != input.parameters
        || output.return_type != input.return_type
        || output.annotations != input.annotations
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
    dispatch_receiver: Option<Ty>,
    context: &ApplyContext<'_>,
    function: &FunctionIr,
) -> Result<(), String> {
    let mut values =
        Vec::with_capacity(usize::from(dispatch_receiver.is_some()) + function.parameters.len());
    if let Some(receiver_ty) = dispatch_receiver {
        values.push(Some(ScopedLocal {
            ir_slot: 0,
            ty: receiver_ty,
            mutable: false,
            is_parameter: true,
            name: "<this>".into(),
        }));
    }
    let receiver_offset = values.len();
    for (idx, parameter) in function.parameters.iter().enumerate() {
        values.push(Some(ScopedLocal {
            ir_slot: u32::try_from(receiver_offset + idx)
                .map_err(|_| "too many parameters in plugin function".to_string())?,
            ty: ty_from_identity(&parameter.ty, context.platform)?,
            mutable: false,
            is_parameter: true,
            name: parameter.name.clone(),
        }));
    }
    let next_ir_slot = u32::try_from(values.len())
        .map_err(|_| "too many parameters in plugin function".to_string())?;
    let return_type = ty_from_identity(&function.return_type, context.platform)?;
    let mut templates = DependencyTemplateCache::default();
    if let Some(source) = &context.dependency_templates {
        templates.provide(source.clone());
    }

    let source = files[file_idx].source;
    let package = context
        .index
        .source_package(source)
        .ok_or_else(|| format!("missing package for source of `{}`", function.name))?;
    let module_source = crate::ir::IrModuleSource { source, package };

    let mut decoder = BodyDecoder {
        ir: files[file_idx].ir,
        callables: files[file_idx].callables,
        file_idx,
        source: module_source,
        owner,
        enclosing_name: function.name.clone(),
        parent_lambdas: 0,
        return_type,
        platform: context.platform,
        index: context.index,
        templates,
        encoded: context.encoded,
        line_starts: utf16_line_starts(&context.encoded.ir.files[file_idx].text),
        values,
        next_ir_slot,
        loops: Default::default(),
    };
    let body = function
        .body
        .as_ref()
        .ok_or_else(|| format!("`{}` has no body to apply", function.name))?;
    let block = decoder.body(body)?;
    files[file_idx].ir.functions[fun_id as usize].body = Some(block);
    Ok(())
}

fn utf16_line_starts(text: &str) -> Vec<u32> {
    let mut starts = vec![0u32];
    let mut offset = 0u32;
    for ch in text.chars() {
        offset += ch.len_utf16() as u32;
        if ch == '\n' {
            starts.push(offset);
        }
    }
    starts
}

pub(super) struct BodyDecoder<'a, 'b> {
    pub(super) ir: &'a mut crate::ir::IrFile,
    pub(super) callables: &'b mut CheckedBackendCallables,
    pub(super) file_idx: usize,
    pub(super) source: crate::ir::IrModuleSource,
    pub(super) owner: DeclarationId,
    pub(super) enclosing_name: String,
    pub(super) parent_lambdas: usize,
    pub(super) return_type: Ty,
    pub(super) platform: &'a dyn SemanticPlatform,
    pub(super) index: &'a ResolvedModuleIndex,
    pub(super) templates: DependencyTemplateCache,
    pub(super) encoded: &'a EncodedModule,
    pub(super) line_starts: Vec<u32>,
    pub(super) values: Vec<Option<ScopedLocal>>,
    pub(super) next_ir_slot: u32,
    loops: loops::DecodedLoops,
}

impl BodyDecoder<'_, '_> {
    pub(super) fn line_of(&self, offset: i32) -> Option<u32> {
        if offset < 0 || self.line_starts.is_empty() {
            return None;
        }
        let line = self
            .line_starts
            .partition_point(|&start| start <= offset as u32) as u32;
        (line > 0).then_some(line)
    }

    fn end_line_of(&self, span: krusty_plugin_api::ir::Span) -> Option<u32> {
        let offset = if span.end > span.start {
            span.end - 1
        } else {
            span.end
        };
        self.line_of(offset)
    }
    pub(super) fn alloc_ir_slot(&mut self) -> Result<u32, String> {
        let slot = self.next_ir_slot;
        self.next_ir_slot = slot
            .checked_add(1)
            .ok_or_else(|| "too many local values in plugin function body".to_string())?;
        Ok(slot)
    }

    pub(super) fn is_assignable(&self, sub: Ty, sup: Ty) -> bool {
        let module_symbols = StreamedModuleSymbols::for_file(self.index, self.file_idx as u32);
        let composite = CompositeSource::new(vec![&module_symbols, self.platform]);
        let oracle = SourceOracle(&composite);
        is_assignable(&TyCtx::new(), &oracle, sub, sup)
    }

    pub(super) fn require_assignable(&self, sub: Ty, sup: Ty, context: &str) -> Result<(), String> {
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

    pub(super) fn applied_supertype_of(&self, sub: Ty, target: TypeName) -> Option<Ty> {
        let module_symbols = StreamedModuleSymbols::for_file(self.index, self.file_idx as u32);
        let composite = CompositeSource::new(vec![&module_symbols, self.platform]);
        let oracle = SourceOracle(&composite);
        if can_be_null(&oracle, sub) {
            return None;
        }
        applied_supertype(&oracle, sub, Ty::obj_name(target))
    }

    pub(super) fn body(&mut self, body: &BodyIr) -> Result<ExprId, String> {
        let stmts = self.statements(body)?;
        let block = self.ir.add_expr(IrExpr::Block { stmts, value: None });
        self.ir.set_logical_type(block, Ty::Unit);
        Ok(block)
    }

    pub(super) fn statements(&mut self, body: &BodyIr) -> Result<Vec<ExprId>, String> {
        let saved = self.values.len();
        let res = body
            .statements
            .iter()
            .map(|statement| self.statement(statement))
            .collect::<Result<Vec<_>, _>>();
        self.values.truncate(saved);
        res
    }

    pub(super) fn statement(&mut self, statement: &StatementIr) -> Result<ExprId, String> {
        match statement {
            StatementIr::Variable(variable) => {
                let decl = self.variable(variable)?;
                if let Some(line) = self.line_of(variable.span.start) {
                    self.ir.set_source_line_if_absent(decl, line);
                    self.ir.set_statement_line(decl, line);
                }
                Ok(decl)
            }
            StatementIr::Expression(expression) => {
                let (id, _) = self.expression(expression)?;
                if let Some(line) = self.line_of(expression.span.start) {
                    self.ir.set_statement_line(id, line);
                }
                Ok(id)
            }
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
        let ir_slot = self.alloc_ir_slot()?;
        self.values.push(Some(ScopedLocal {
            ir_slot,
            ty,
            mutable: variable.mutable,
            is_parameter: false,
            name: variable.name.clone(),
        }));
        let declaration = self.ir.add_expr(IrExpr::Variable {
            index: ir_slot,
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

    pub(super) fn expression(&mut self, expression: &ExpressionIr) -> Result<(ExprId, Ty), String> {
        let (expr, ty) = match &expression.kind {
            ExpressionKind::Constant(constant) => self.constant(constant),
            ExpressionKind::DelegatingConstructorCall(_)
            | ExpressionKind::InstanceInitializerCall => {
                return Err("plugin IR put a constructor's delegation in a body".into())
            }
            ExpressionKind::GetInitializerParameter(_) => {
                return Err(
                    "plugin IR read a constructor parameter as a property's initializer in a body"
                        .into(),
                )
            }
            ExpressionKind::GetValue(ValueId(slot))
            | ExpressionKind::GetImplicitArgument(ValueId(slot))
            | ExpressionKind::GetUpdatedValue(ValueId(slot), _) => {
                let Some(local) = self
                    .values
                    .get(*slot as usize)
                    .and_then(|entry| entry.as_ref())
                else {
                    return Err(format!("plugin IR referenced unknown local slot {slot}"));
                };
                let ty = local.ty;
                let expr = self.ir.add_expr(IrExpr::GetValue(local.ir_slot));
                self.ir.set_logical_type(expr, ty);
                Ok((expr, ty))
            }
            ExpressionKind::SetValue {
                value: ValueId(slot),
                to,
                origin: _,
            } => {
                let (ir_slot, local_ty) = {
                    let Some(local) = self
                        .values
                        .get(*slot as usize)
                        .and_then(|entry| entry.as_ref())
                    else {
                        return Err(format!("plugin IR assigned unknown local slot {slot}"));
                    };
                    if !local.mutable {
                        return Err(format!("plugin IR assigned immutable local slot {slot}"));
                    }
                    (local.ir_slot, local.ty)
                };
                let (value, value_ty) = self.expression(to)?;
                self.require_assignable(
                    value_ty,
                    local_ty,
                    &format!("assigned local slot {slot}"),
                )?;
                let expr = self.ir.add_expr(IrExpr::SetValue {
                    var: ir_slot,
                    value,
                });
                self.ir.set_logical_type(expr, Ty::Unit);
                Ok((expr, Ty::Unit))
            }
            ExpressionKind::Return(inner) => {
                let (value, value_ty) = self.expression(inner)?;
                self.require_assignable(value_ty, self.return_type, "returned incompatible value")?;
                let expr = if self.parent_lambdas > 0 && self.return_type == Ty::Unit {
                    let ret = self.ir.add_expr(IrExpr::Return(None));
                    self.ir.set_logical_type(ret, Ty::Nothing);
                    self.ir.checked_return_depths.insert(ret, 0);
                    if matches!(self.ir.expr(value), IrExpr::UnitInstance) {
                        ret
                    } else {
                        let block = self.ir.add_expr(IrExpr::Block {
                            stmts: vec![value, ret],
                            value: None,
                        });
                        self.ir.set_logical_type(block, Ty::Nothing);
                        block
                    }
                } else {
                    let ret = self.ir.add_expr(IrExpr::Return(Some(value)));
                    self.ir.set_logical_type(ret, Ty::Nothing);
                    if self.parent_lambdas > 0 {
                        self.ir.checked_return_depths.insert(ret, 0);
                    }
                    ret
                };
                Ok((expr, Ty::Nothing))
            }
            ExpressionKind::Call(call) => {
                let (produced, ty) = self.call(call, expression.span.start)?;
                if matches!(call.origin, CallOrigin::In | CallOrigin::NotIn) {
                    self.mark_containment(produced);
                }
                // A `Nothing` call that returns all the same fails, as in source code.
                let completed = crate::ir::complete_bottom_value(self.ir, produced, ty);
                self.ir.set_logical_type(completed, ty);
                Ok((completed, ty))
            }
            ExpressionKind::Block(block) => self.block_expr(block),
            ExpressionKind::StringConcatenation(parts) => self.string_concatenation(parts),
            ExpressionKind::FunctionExpression(lambda) => self.function_expression(lambda),
            ExpressionKind::When(when) => self.when_expr(when),
            ExpressionKind::Loop(loop_ir) => self.loop_expr(loop_ir),
            ExpressionKind::Break(depth) => self.jump(*depth, false),
            ExpressionKind::Continue(depth) => self.jump(*depth, true),
            ExpressionKind::Throw(inner) => {
                let (value, value_ty) = self.expression(inner)?;
                self.require_assignable(
                    value_ty,
                    Ty::obj("kotlin/Throwable"),
                    "threw non-Throwable value",
                )?;
                let expr = self.ir.add_expr(IrExpr::Throw { operand: value });
                self.ir.set_logical_type(expr, Ty::Nothing);
                Ok((expr, Ty::Nothing))
            }
            ExpressionKind::Try(try_ir) => self.try_expr(try_ir),
            ExpressionKind::GetObject(class_name) => self.get_object(class_name),
            ExpressionKind::GetEnumValue { class, entry } => self.enum_value(class, entry),
            ExpressionKind::SetField(_) => {
                Err("compiler plugin wrote a backing field, which krusty cannot apply yet".into())
            }
            ExpressionKind::TypeOperator(operation) => self.type_operator(operation),
        }?;
        if let Some(line) = self.line_of(expression.span.start) {
            self.ir.set_source_line_if_absent(expr, line);
        }
        if let Some(end_line) = self.end_line_of(expression.span) {
            self.ir.set_end_line_if_absent(expr, end_line);
        }
        Ok((expr, ty))
    }

    fn enum_value(&mut self, class_name: &ClassName, entry: &str) -> Result<(ExprId, Ty), String> {
        let classifier = classifier_type_name(class_name)?;
        let module_symbols = StreamedModuleSymbols::for_file(self.index, self.file_idx as u32);
        let composite = CompositeSource::new(vec![&module_symbols, self.platform]);
        let is_entry = composite.classifier(classifier).is_some_and(|record| {
            record.kind == TypeKind::Enum && record.enum_entries.iter().any(|name| name == entry)
        });
        if !is_entry {
            return Err(format!(
                "plugin IR read `{}.{entry}`, which is not an enum entry",
                class_name.classes.join(".")
            ));
        }
        let ty = Ty::obj_name(classifier);
        let expr = self.ir.add_expr(IrExpr::EnumEntry {
            classifier,
            name: entry.into(),
            self_receiver: None,
        });
        Ok((expr, ty))
    }

    fn get_object(&mut self, class_name: &ClassName) -> Result<(ExprId, Ty), String> {
        let classifier = classifier_type_name(class_name)?;
        let module_symbols = StreamedModuleSymbols::for_file(self.index, self.file_idx as u32);
        let composite = CompositeSource::new(vec![&module_symbols, self.platform]);
        let Some(record) = composite.classifier(classifier) else {
            return Err(format!(
                "plugin IR referenced unknown object `{}`",
                class_name.classes.join(".")
            ));
        };
        if record.kind != TypeKind::Object {
            return Err(format!(
                "plugin IR read `{}` as an object, but it is {:?}",
                class_name.classes.join("."),
                record.kind
            ));
        }
        if self.index.classifier_declaration(classifier).is_some() {
            publish_module_classifier(self.index, self.ir, classifier).map_err(|failure| {
                format!(
                    "plugin IR cannot publish module object `{}`: {failure:?}",
                    class_name.classes.join(".")
                )
            })?;
        }
        let ty = Ty::obj_name(classifier);
        let expr = self.ir.add_expr(IrExpr::SingletonValue { classifier });
        self.ir.set_logical_type(expr, ty);
        Ok((expr, ty))
    }

    fn block_expr(&mut self, block: &BlockIr) -> Result<(ExprId, Ty), String> {
        let block_ty = ty_from_identity(&block.ty, self.platform)?;
        let saved = self.values.len();
        let res = (|| {
            if block_ty != Ty::Unit {
                let Some((last, head)) = block.statements.split_last() else {
                    return Err("plugin IR produced an empty non-Unit block".into());
                };
                let StatementIr::Expression(last_expr) = last else {
                    return Err("plugin IR ended a value-producing block with a declaration".into());
                };
                let mut stmts = Vec::with_capacity(head.len());
                for stmt in head {
                    stmts.push(self.statement(stmt)?);
                }
                let (value, value_ty) = self.expression(last_expr)?;
                self.require_assignable(value_ty, block_ty, "block result")?;
                let expr = self.ir.add_expr(IrExpr::Block {
                    stmts,
                    value: Some(value),
                });
                self.ir.set_logical_type(expr, block_ty);
                Ok((expr, block_ty))
            } else {
                let mut stmts = Vec::with_capacity(block.statements.len());
                for stmt in &block.statements {
                    stmts.push(self.statement(stmt)?);
                }
                let expr = self.ir.add_expr(IrExpr::Block { stmts, value: None });
                self.ir.set_logical_type(expr, Ty::Unit);
                Ok((expr, Ty::Unit))
            }
        })();
        self.values.truncate(saved);
        res
    }

    fn string_concatenation(&mut self, parts: &[ExpressionIr]) -> Result<(ExprId, Ty), String> {
        let mut lowered = Vec::with_capacity(parts.len());
        let mut pending_text = String::new();
        let mut pending_span: Option<krusty_plugin_api::ir::Span> = None;
        let mut has_dynamic_part = false;
        self.collect_concat_parts(
            parts,
            &mut pending_text,
            &mut pending_span,
            &mut has_dynamic_part,
            &mut lowered,
        )?;
        self.flush_concat_string(&mut pending_text, &mut pending_span, &mut lowered);
        if !has_dynamic_part && lowered.len() == 1 {
            return Ok((lowered[0], Ty::String));
        }
        let expr = self
            .ir
            .add_expr(IrExpr::StringConcat(lowered, IrConcatForm::Template));
        self.ir.set_logical_type(expr, Ty::String);
        Ok((expr, Ty::String))
    }

    fn collect_concat_parts(
        &mut self,
        parts: &[ExpressionIr],
        pending_text: &mut String,
        pending_span: &mut Option<krusty_plugin_api::ir::Span>,
        has_dynamic_part: &mut bool,
        lowered: &mut Vec<ExprId>,
    ) -> Result<(), String> {
        for part in parts {
            match &part.kind {
                ExpressionKind::StringConcatenation(nested) => self.collect_concat_parts(
                    nested,
                    pending_text,
                    pending_span,
                    has_dynamic_part,
                    lowered,
                )?,
                ExpressionKind::Constant(Constant::String(text)) => {
                    pending_text.push_str(text);
                    pending_span.get_or_insert(part.span);
                }
                _ => {
                    self.flush_concat_string(pending_text, pending_span, lowered);
                    *has_dynamic_part = true;
                    let (id, _) = self.expression(part)?;
                    lowered.push(id);
                }
            }
        }
        Ok(())
    }

    fn flush_concat_string(
        &mut self,
        pending_text: &mut String,
        pending_span: &mut Option<krusty_plugin_api::ir::Span>,
        lowered: &mut Vec<ExprId>,
    ) {
        let Some(span) = pending_span.take() else {
            return;
        };
        let constant = self
            .ir
            .add_expr(IrExpr::Const(IrConst::String(KtString::from(
                pending_text.as_str(),
            ))));
        pending_text.clear();
        self.ir.set_logical_type(constant, Ty::String);
        if let Some(line) = self.line_of(span.start) {
            self.ir.set_source_line(constant, line);
        }
        if let Some(end_line) = self.end_line_of(span) {
            self.ir.set_end_line(constant, end_line);
        }
        lowered.push(constant);
    }

    /// Marks a library `contains` that `in` wrote, as source lowering does: a target folds only
    /// that call into its range check, never an explicit one.
    fn mark_containment(&mut self, call: ExprId) {
        if let IrExpr::Call { callee, .. } = &mut self.ir.exprs[call as usize] {
            if let crate::ir::Callee::External { operator, .. } = &mut **callee {
                *operator = Some(IrCallOperator::In);
            }
        }
    }

    fn type_operator(&mut self, operation: &TypeOperatorIr) -> Result<(ExprId, Ty), String> {
        let ty = ty_from_identity(&operation.ty, self.platform)?;
        let type_operand = ty_from_identity(&operation.type_operand, self.platform)?;
        let (mut argument, argument_ty) = self.expression(&operation.argument)?;
        if operation.operator == TypeOperator::ImplicitCoercionToUnit {
            if argument_ty != Ty::Unit {
                let (unit, block) = self.ir.unit_after_effect(argument);
                self.ir.set_logical_type(unit, Ty::Unit);
                self.ir.set_logical_type(block, Ty::Unit);
                argument = block;
            }
            return Ok((argument, Ty::Unit));
        }
        // As in source code, a safe cast handles a `Unit` operand itself.
        if argument_ty == Ty::Unit && operation.operator != TypeOperator::SafeCast {
            let (unit, block) = self.ir.unit_after_effect(argument);
            self.ir.set_logical_type(unit, Ty::Unit);
            self.ir.set_logical_type(block, Ty::Unit);
            argument = block;
        }
        let expr = match operation.operator {
            TypeOperator::InstanceOf => self.ir.add_expr(IrExpr::type_op(
                IrTypeOp::InstanceOf,
                argument,
                type_operand,
            )),
            TypeOperator::NotInstanceOf => self.ir.add_expr(IrExpr::type_op(
                IrTypeOp::NotInstanceOf,
                argument,
                type_operand,
            )),
            TypeOperator::Cast => {
                let cast = self.ir.add_expr(IrExpr::type_op(
                    IrTypeOp::cast_to(type_operand),
                    argument,
                    type_operand,
                ));
                self.ir.written_casts.insert(cast);
                cast
            }
            TypeOperator::SafeCast => {
                let temporary = self.alloc_ir_slot()?;
                let shape = SafeCastShape {
                    erased: None,
                    same_erased_upper_bound: false,
                    reified_target: false,
                };
                self.ir
                    .safe_cast(argument, argument_ty, type_operand, shape, || temporary)
            }
            TypeOperator::ImplicitCast => self.ir.add_expr(IrExpr::type_op(
                IrTypeOp::smart_cast(type_operand),
                argument,
                type_operand,
            )),
            // The check names the value it guards, which only the checked body records.
            TypeOperator::ImplicitCoercionToUnit => unreachable!("handled above"),
            TypeOperator::ImplicitNotNull => {
                return Err("compiler plugin rewrote an implicit not-null assertion, which krusty cannot apply yet".into());
            }
        };
        self.ir.set_logical_type(expr, ty);
        Ok((expr, ty))
    }

    fn when_expr(&mut self, when: &WhenIr) -> Result<(ExprId, Ty), String> {
        let when_ty = ty_from_identity(&when.ty, self.platform)?;
        let mut branches = Vec::with_capacity(when.branches.len());
        let len = when.branches.len();
        let mut without_else = false;
        for (idx, branch) in when.branches.iter().enumerate() {
            let is_else = idx + 1 == len
                && matches!(
                    &branch.condition.kind,
                    ExpressionKind::Constant(Constant::Boolean(true))
                );
            // kotlinc's `else` of an exhaustive `when` without one: the backend writes that
            // failure for a `when` marked exhaustive, as it does for the source.
            if is_else && is_no_branch_matched(&branch.result) {
                without_else = true;
                continue;
            }
            let condition = if is_else {
                None
            } else {
                let (cond_id, cond_ty) = self.expression(&branch.condition)?;
                self.require_assignable(cond_ty, Ty::Boolean, "when condition")?;
                Some(cond_id)
            };
            let (res_id, res_ty) = self.expression(&branch.result)?;
            if when_ty != Ty::Unit {
                self.require_assignable(res_ty, when_ty, "when branch result")?;
            }
            branches.push((condition, res_id));
        }
        let origin = match when.origin {
            WhenOrigin::If => IrWhenOrigin::If,
            WhenOrigin::When => IrWhenOrigin::When,
            WhenOrigin::None | WhenOrigin::AndAnd | WhenOrigin::OrOr => IrWhenOrigin::Synthesized,
        };
        let expr = self.ir.add_expr(IrExpr::When { branches, origin });
        if without_else {
            self.ir.whens.exhaustive.insert(expr, when_ty);
        }
        self.ir.set_logical_type(expr, when_ty);
        Ok((expr, when_ty))
    }

    fn try_expr(&mut self, try_ir: &TryIr) -> Result<(ExprId, Ty), String> {
        let try_ty = ty_from_identity(&try_ir.ty, self.platform)?;
        let (body, body_ty) = self.expression(&try_ir.try_result)?;
        if try_ty != Ty::Unit {
            self.require_assignable(body_ty, try_ty, "try body result")?;
        }
        let mut catches = Vec::with_capacity(try_ir.catches.len());
        for catch in &try_ir.catches {
            if catch.parameter.mutable || catch.parameter.initializer.is_some() {
                return Err("plugin IR catch parameter cannot be mutable or initialized".into());
            }
            let catch_ty = ty_from_identity(&catch.parameter.ty, self.platform)?;
            self.require_assignable(
                catch_ty,
                Ty::obj("kotlin/Throwable"),
                "catch parameter type",
            )?;
            let ir_slot = self.alloc_ir_slot()?;
            let saved = self.values.len();
            self.values.push(Some(ScopedLocal {
                ir_slot,
                ty: catch_ty,
                mutable: false,
                is_parameter: false,
                name: catch.parameter.name.clone(),
            }));
            let res = self.expression(&catch.result);
            self.values.truncate(saved);
            let (catch_body, catch_body_ty) = res?;
            if try_ty != Ty::Unit {
                self.require_assignable(catch_body_ty, try_ty, "catch block result")?;
            }
            let binding = if catch.parameter.name == "_" {
                Some(crate::ir::IrCatchBinding::unused())
            } else {
                Some(crate::ir::IrCatchBinding::source(
                    catch.parameter.name.clone(),
                ))
            };
            catches.push(IrCatch {
                var: ir_slot,
                binding,
                ty: catch_ty,
                body: catch_body,
                line: self
                    .line_of(catch.parameter.span.start)
                    .or_else(|| self.line_of(catch.result.span.start)),
            });
        }
        let finally = try_ir
            .finally
            .as_ref()
            .map(|expr| self.expression(expr).map(|(id, _)| id))
            .transpose()?;
        let expr = self.ir.add_expr(IrExpr::Try {
            body,
            catches,
            finally,
            result: try_ty,
        });
        self.ir.set_logical_type(expr, try_ty);
        Ok((expr, try_ty))
    }

    fn constant(&mut self, constant: &Constant) -> Result<(ExprId, Ty), String> {
        let (ir_const, ty) = match constant {
            Constant::Boolean(value) => (IrConst::Boolean(*value), Ty::Boolean),
            Constant::Byte(value) => (IrConst::Byte(*value), Ty::Byte),
            Constant::Short(value) => (IrConst::Short(*value), Ty::Short),
            Constant::Int(value) => (IrConst::Int(*value), Ty::Int),
            Constant::Long(value) => (IrConst::Long(*value), Ty::Long),
            Constant::FloatBits(bits) => (IrConst::Float(f32::from_bits(*bits)), Ty::Float),
            Constant::DoubleBits(bits) => (IrConst::Double(f64::from_bits(*bits)), Ty::Double),
            Constant::Char(value) => (IrConst::Char(*value), Ty::Char),
            Constant::UByte(value) => (IrConst::UByte(*value), Ty::UByte),
            Constant::UShort(value) => (IrConst::UShort(*value), Ty::UShort),
            Constant::UInt(value) => (IrConst::UInt(*value), Ty::UInt),
            Constant::ULong(value) => (IrConst::ULong(*value), Ty::ULong),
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

    fn call(&mut self, call: &CallIr, call_start: i32) -> Result<(ExprId, Ty), String> {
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
                self.module_call(call, call_ty, target_callable, None, call_start)
            }
            Callee::ModuleMember {
                file,
                class,
                function,
                inherited_by,
            } => {
                if !call.type_arguments.is_empty() {
                    return Err("plugin IR passed type arguments to a module method".into());
                }
                let encoded_class = self
                    .encoded
                    .files
                    .get(*file as usize)
                    .and_then(|f| f.classes.get(*class as usize))
                    .ok_or_else(|| {
                        format!("plugin IR called method on unknown module class ({file}, {class})")
                    })?;
                let target_callable =
                    *encoded_class
                        .functions
                        .get(*function as usize)
                        .ok_or_else(|| {
                            format!(
                            "plugin IR called unknown module method ({file}, {class}, {function})"
                        )
                        })?;
                let declaring = encoded_class.classifier;
                let receiver = match inherited_by {
                    None => declaring,
                    Some((file, class)) => {
                        self.encoded
                            .files
                            .get(*file as usize)
                            .and_then(|f| f.classes.get(*class as usize))
                            .ok_or_else(|| {
                                format!(
                                    "plugin IR called a member of unknown module class ({file}, {class})"
                                )
                            })?
                            .classifier
                    }
                };
                self.module_call(
                    call,
                    call_ty,
                    target_callable,
                    Some((declaring, receiver)),
                    call_start,
                )
            }
            Callee::ModuleAccessor {
                file,
                class,
                property,
                setter,
                inherited_by: _,
            } => self.module_property(call, call_ty, (*file, *class, *property), *setter),
            Callee::ModuleConstructor {
                file,
                class,
                secondary,
            } => self.module_construction(call, call_ty, (*file, *class), *secondary),
            Callee::External(identity) => self.external_call(call, call_ty, identity, call_start),
        }
    }

    /// The call of a constructor of the module's own class.
    fn module_construction(
        &mut self,
        call: &CallIr,
        call_ty: Ty,
        (file, class): (u32, u32),
        secondary: Option<u32>,
    ) -> Result<(ExprId, Ty), String> {
        let unknown = || format!("plugin IR constructed an unknown module class ({file}, {class})");
        let encoded = self
            .encoded
            .files
            .get(file as usize)
            .and_then(|file| file.classes.get(class as usize))
            .ok_or_else(unknown)?;
        let constructor = match secondary {
            Some(secondary) => encoded
                .secondary_constructors
                .get(secondary as usize)
                .copied(),
            None => encoded.constructor,
        }
        .ok_or_else(unknown)?;
        let classifier = encoded.classifier;
        let parameters = self
            .index
            .signature(constructor)
            .ok_or_else(unknown)?
            .parameters
            .iter()
            .map(|parameter| parameter.get())
            .collect::<Vec<_>>();
        if !call.type_arguments.is_empty() {
            return Err("plugin IR passed type arguments to a module constructor".into());
        }
        if call.arguments.len() != parameters.len() {
            return Err(format!(
                "plugin IR passed {} arguments to a constructor expecting {}",
                call.arguments.len(),
                parameters.len()
            ));
        }
        let mut arguments = Vec::with_capacity(parameters.len());
        for (argument, parameter) in call.arguments.iter().zip(parameters) {
            let argument = argument
                .as_ref()
                .ok_or("plugin IR omitted a module constructor argument")?;
            let (argument, argument_ty) = self.expression(argument)?;
            self.require_assignable(argument_ty, parameter, "passed to a module constructor")?;
            arguments.push(argument);
        }
        let result = Ty::obj_name(classifier);
        self.require_assignable(result, call_ty, "typed constructor call")?;
        let expr = publish_module_construction(self.index, self.ir, constructor, arguments)
            .ok_or("plugin IR cannot publish a module construction")?;
        self.ir.set_logical_type(expr, result);
        Ok((expr, result))
    }

    /// The call of the getter or setter of the module's own property, as the checked property
    /// read or write every backend realizes.
    fn module_property(
        &mut self,
        call: &CallIr,
        call_ty: Ty,
        (file, class, property): (u32, Option<u32>, u32),
        setter: bool,
    ) -> Result<(ExprId, Ty), String> {
        let unknown = || format!("plugin IR accessed unknown module property ({file}, {property})");
        let encoded = self.encoded.files.get(file as usize).ok_or_else(unknown)?;
        let (target, owner) = match class {
            None => (encoded.properties.get(property as usize), None),
            Some(class) => {
                let class = encoded.classes.get(class as usize).ok_or_else(unknown)?;
                (
                    class.properties.get(property as usize),
                    Some(class.classifier),
                )
            }
        };
        let target = *target.ok_or_else(unknown)?;
        let header = self.index.property(target).ok_or_else(unknown)?;
        let ty = self
            .index
            .signature(header.declaration)
            .ok_or_else(unknown)?
            .result
            .get();
        let name = self
            .index
            .declaration_name(header.declaration)
            .ok_or_else(unknown)?;
        if !call.type_arguments.is_empty() {
            return Err(format!(
                "plugin IR passed type arguments to property `{name}`"
            ));
        }
        if setter && !header.mutable {
            return Err(format!("plugin IR wrote the `val` `{name}`"));
        }
        let expected = usize::from(owner.is_some()) + usize::from(setter);
        if call.arguments.len() != expected || call.arguments.iter().any(Option::is_none) {
            return Err(format!(
                "plugin IR passed {} arguments to an accessor of `{name}` expecting {expected}",
                call.arguments.len()
            ));
        }
        let mut arguments = call.arguments.iter().flatten();
        let dispatch_receiver = match owner {
            None => None,
            Some(owner) => {
                let receiver = arguments.next().ok_or_else(unknown)?;
                let (receiver, receiver_ty) = self.expression(receiver)?;
                self.require_assignable(
                    receiver_ty,
                    Ty::obj_name(owner),
                    &format!("passed receiver to an accessor of `{name}`"),
                )?;
                publish_module_classifier(self.index, self.ir, owner).map_err(|failure| {
                    format!("plugin IR cannot publish the class of `{name}`: {failure:?}")
                })?;
                Some(receiver)
            }
        };
        let value = match arguments.next() {
            None => None,
            Some(value) => {
                let (value, value_ty) = self.expression(value)?;
                self.require_assignable(value_ty, ty, &format!("assigned to `{name}`"))?;
                Some(value)
            }
        };
        let result = if setter { Ty::Unit } else { ty };
        self.require_assignable(result, call_ty, &format!("typed access of `{name}`"))?;
        publish_property(self.index, self.ir, target).map_err(|failure| {
            format!("plugin IR cannot publish property `{name}`: {failure:?}")
        })?;
        let operation = match value {
            None => IrCheckedOperation::PropertyRead {
                target,
                dispatch_receiver,
                extension_receiver: None,
                context_arguments: Vec::new(),
                substitutions: Vec::new(),
            },
            Some(value) => IrCheckedOperation::PropertyWrite {
                target,
                dispatch_receiver,
                extension_receiver: None,
                context_arguments: Vec::new(),
                value,
                substitutions: Vec::new(),
            },
        };
        let expr = self.ir.add_expr(IrExpr::Checked(Box::new(operation)));
        if let Some(owner) = owner {
            self.ir.dispatch_classes.insert(expr, owner);
        }
        self.ir.set_logical_type(expr, result);
        Ok((expr, result))
    }

    fn module_call(
        &mut self,
        call: &CallIr,
        call_ty: Ty,
        target_callable: CallableId,
        // The class that declares a member, and the one its receiver has.
        expected_owner: Option<(TypeName, TypeName)>,
        call_start: i32,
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
        if self.index.callable_receiver(callable).is_some() {
            return Err(format!(
                "plugin IR called extension module function `{}`",
                record.name
            ));
        }
        let expected_params = record.parameters.len();
        let expected_args = expected_params + usize::from(expected_owner.is_some());
        if call.arguments.len() != expected_args {
            return Err(format!(
                "plugin IR passed {} arguments to module function `{}` expecting {expected_args}",
                call.arguments.len(),
                record.name
            ));
        }
        let mut arg_iter = call.arguments.iter();
        let dispatch = if let Some((declaring, owner_tn)) = expected_owner {
            if record.owner != Some(declaring) {
                return Err(format!(
                    "plugin IR called module method `{}` whose owner does not match its class",
                    record.name
                ));
            }
            let Some(Some(receiver)) = arg_iter.next() else {
                return Err(format!(
                    "plugin IR omitted dispatch receiver on module method `{}`",
                    record.name
                ));
            };
            let (recv_id, recv_ty) = self.expression(receiver)?;
            self.require_assignable(
                recv_ty,
                Ty::obj_name(owner_tn),
                &format!("passed receiver to module method `{}`", record.name),
            )?;
            self.require_assignable(
                Ty::obj_name(owner_tn),
                Ty::obj_name(declaring),
                &format!("called inherited module method `{}`", record.name),
            )?;
            if self.index.classifier_declaration(owner_tn).is_some() {
                publish_module_classifier(self.index, self.ir, owner_tn).map_err(|failure| {
                    format!(
                        "plugin IR cannot publish module class for method `{}`: {failure:?}",
                        record.name
                    )
                })?;
            }
            DispatchOperand {
                receiver: Some(recv_id),
                class: Some(owner_tn),
            }
        } else {
            if record.owner.is_some() {
                return Err(format!(
                    "plugin IR called member module function `{}` as top-level",
                    record.name
                ));
            }
            DispatchOperand {
                receiver: None,
                class: None,
            }
        };
        let mut checked_args = Vec::with_capacity(expected_params);
        for (idx, argument) in arg_iter.enumerate() {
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
        let source_line = self.line_of(call_start);
        let expr = lower_plugin_module_call(
            self.index,
            &mut self.templates,
            self.ir,
            self.owner,
            ModuleCallRequest {
                target: target_callable,
                dispatch,
                extension_receiver: None,
                arguments: &checked_args,
                specialized_parameters: &record.parameters,
                substitutions: &[],
                source_line,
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
}

pub(super) fn format_ty(ty: Ty) -> String {
    use crate::types::TyKind;
    match ty.kind() {
        TyKind::Unit => "Unit".to_string(),
        TyKind::Nothing => "Nothing".to_string(),
        TyKind::Null => "Nothing?".to_string(),
        TyKind::Nullable(inner) => format!("{}?", format_ty(inner)),
        TyKind::Obj(name, args) => {
            let base = if name.namespace() == crate::types::type_name("kotlin") {
                name.segment_ref().to_string()
            } else {
                name.render()
            };
            if args.is_empty() {
                base
            } else {
                let rendered = args.iter().copied().map(format_ty).collect::<Vec<_>>();
                format!("{base}<{}>", rendered.join(", "))
            }
        }
        _ => format!("{ty:?}"),
    }
}

#[cfg(test)]
mod tests;
