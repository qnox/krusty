//! Native reimplementation of kotlinc's Power-Assert plugin (`org.jetbrains.kotlin.powerassert`).
//!
//! A call of a configured function whose first parameter is its condition passes, as its message, a
//! diagram of the values the condition evaluated. kotlinc's plugin runs on IR before the inliner,
//! and so does this: at the frontend/backend handoff, where the source text and the position of
//! every node are still at hand.

mod diagram;
mod transform;

use crate::ir::{
    Callee, ClassId, ExprId, IrConcatForm, IrConcatStep, IrConst, IrExpr, IrFile, IrTypeOp,
};
use crate::plugins::cli::PluginOption;
use crate::plugins::runtime_declarations::{PluginLambda, PluginRuntime, RuntimeOverloads};
use crate::plugins::{IrPlugin, PluginRejection, PluginSourceView};
use crate::types::{FnSig, Ty, TyKind, TypeName};

pub struct PowerAssertPlugin {
    functions: Vec<RuntimeOverloads>,
}

impl PowerAssertPlugin {
    pub fn from_options(options: &[PluginOption]) -> Self {
        // The compiler configures no function of its own; the Gradle plugin passes `kotlin.assert`.
        Self {
            functions: options
                .iter()
                .filter(|option| option.key == "function")
                .filter_map(|option| function(&option.value))
                .collect(),
        }
    }
}

/// A configured function, named as `package.name`.
fn function(qualified: &str) -> Option<RuntimeOverloads> {
    let (package, name) = qualified.rsplit_once('.')?;
    Some(RuntimeOverloads {
        package: crate::types::type_name(&package.replace('.', "/")),
        name: name.to_string(),
    })
}

/// One call of a configured function.
struct Site {
    call: ExprId,
    /// The top-level function whose body it is written in.
    enclosing: u32,
    package: TypeName,
    name: String,
    declared: Declared,
}

/// Where the function a call selected is declared.
#[derive(Clone, Copy)]
enum Declared {
    Dependency,
    /// In the compiled module.
    Module {
        receiver: bool,
        inline: bool,
    },
}

impl IrPlugin for PowerAssertPlugin {
    fn name(&self) -> &str {
        "power-assert"
    }

    fn runtime_overload_requirements(&self) -> Vec<RuntimeOverloads> {
        self.functions.clone()
    }

    fn replaces_dependency_function(
        &self,
        owner: crate::types::SemanticCallableOwner,
        name: &str,
    ) -> bool {
        self.functions
            .iter()
            .any(|function| function.package == owner.name() && function.name == name)
    }

    fn record_source_facts(
        &self,
        ir: &mut IrFile,
        source: &PluginSourceView<'_>,
        runtime: &mut dyn PluginRuntime,
        rejections: &mut Vec<PluginRejection>,
    ) {
        for site in self.sites(ir, source) {
            let Some(span) = source.call_span(ir, site.call) else {
                continue;
            };
            if let Err(what) = transform_call(ir, source, runtime, &site, span) {
                rejections.push(PluginRejection {
                    span,
                    message: format!("krusty does not support Power-Assert of {what} yet"),
                    refusal: true,
                });
            }
        }
    }
}

impl PowerAssertPlugin {
    fn sites(&self, ir: &IrFile, source: &PluginSourceView<'_>) -> Vec<Site> {
        let mut sites = Vec::new();
        let mut owner = crate::fx_hash::HashMap::default();
        for (function, declaration) in ir.functions.iter().enumerate() {
            let mut pending = declaration
                .body
                .map(|body| (body, function as u32))
                .into_iter()
                .collect::<Vec<_>>();
            while let Some((expression, function)) = pending.pop() {
                owner.insert(expression, function);
                // The copy of a lambda's body that is spliced at an inline call belongs to the
                // lambda too.
                if let IrExpr::Lambda {
                    impl_fn,
                    inline_body: Some(inline_body),
                    ..
                } = ir.exprs[expression as usize]
                {
                    pending.push((inline_body, impl_fn));
                }
                crate::ir::for_each_child(&ir.exprs, expression, &mut |child| {
                    pending.push((child, function))
                });
            }
        }
        for call in 0..ir.exprs.len() as ExprId {
            let dependency = match &ir.exprs[call as usize] {
                IrExpr::Call { callee, .. } => match **callee {
                    Callee::External { target, .. } => source.checked.dependency_callable(target),
                    _ => None,
                },
                _ => None,
            };
            let (owner_name, name, declared) = match dependency {
                Some(declaration) => (declaration.owner, declaration.name, Declared::Dependency),
                None => {
                    let Some(callee) = source.checked.module_callee(ir, call) else {
                        continue;
                    };
                    let declared = Declared::Module {
                        receiver: callee.receiver,
                        inline: callee.inline,
                    };
                    (callee.owner, callee.name, declared)
                }
            };
            let Some(configured) = self
                .functions
                .iter()
                .find(|function| function.package == owner_name && function.name == name)
            else {
                continue;
            };
            // A node no body reaches is never run.
            let Some(&enclosing) = owner.get(&call) else {
                continue;
            };
            sites.push(Site {
                call,
                enclosing,
                package: configured.package,
                name: configured.name.clone(),
                declared,
            });
        }
        sites
    }
}

/// The source `expression` was lowered from.
fn written_text<'a>(
    ir: &IrFile,
    source: &PluginSourceView<'a>,
    expression: ExprId,
) -> Option<&'a str> {
    let span = source.expression_span(ir, expression)?;
    source.text.get(span.lo as usize..span.hi as usize)
}

/// Whether `ty` is a `() -> String` or `() -> Any` message parameter.
fn is_lazy_message(ty: Ty) -> bool {
    matches!(ty.kind(), TyKind::Fun(FnSig { params, ret, .. })
        if params.is_empty() && (*ret == Ty::String || *ret == Ty::obj("kotlin/Any")))
}

/// Whether a parameter of type `ty`, which is not `String`, may accept a string: it names `Any`,
/// a supertype of `String`, or a type parameter.
fn may_take_a_string(runtime: &dyn PluginRuntime, ty: Ty) -> bool {
    let ty = ty.non_null();
    if matches!(ty.kind(), TyKind::TyParam(..)) || ty == Ty::obj("kotlin/Any") {
        return true;
    }
    let Some(wanted) = ty.obj_internal() else {
        return false;
    };
    let mut pending = vec![crate::types::type_name("kotlin/String")];
    while let Some(classifier) = pending.pop() {
        if classifier == wanted {
            return true;
        }
        match runtime.classifier(classifier) {
            Some(declaration) => pending.extend(declaration.supertypes),
            // Without `String`'s declaration its supertypes are unknown.
            None if classifier == crate::types::type_name("kotlin/String") => return true,
            None => {}
        }
    }
    false
}

/// How the parameter after the condition takes the diagram.
#[derive(Clone, Copy, PartialEq, Eq)]
enum MessageParameter {
    /// A function that answers it.
    Lazy,
    /// The `String` itself.
    Text,
}

impl MessageParameter {
    fn of(ty: Ty) -> Option<Self> {
        if is_lazy_message(ty) {
            Some(Self::Lazy)
        } else if ty.non_null() == Ty::String {
            Some(Self::Text)
        } else {
            None
        }
    }

    /// Whether the message argument at `message` is one kotlinc's plugin keeps.
    fn keeps(self, ir: &IrFile, source: &PluginSourceView<'_>, message: ExprId) -> bool {
        match (&ir.exprs[message as usize], self) {
            (IrExpr::GetValue(_), _) => true,
            // A function reference lowers to a lambda too; only a written function literal is
            // kept.
            (IrExpr::Lambda { .. }, Self::Lazy) => written_text(ir, source, message)
                .is_some_and(|text| text.starts_with('{') || text.starts_with("fun")),
            (IrExpr::Const(_), Self::Text) => true,
            (IrExpr::StringConcat(_, form), Self::Text) => match form {
                IrConcatForm::Template => true,
                IrConcatForm::Source(steps) => {
                    matches!(steps.last(), Some(IrConcatStep::Template(_)))
                }
                IrConcatForm::Flattened => false,
            },
            _ => false,
        }
    }
}

fn transform_call(
    ir: &mut IrFile,
    source: &PluginSourceView<'_>,
    runtime: &mut dyn PluginRuntime,
    site: &Site,
    span: crate::diag::Span,
) -> Result<(), String> {
    match site.declared {
        Declared::Module { receiver: true, .. } => {
            return Err("a call with a receiver".to_string());
        }
        Declared::Module { inline: true, .. } => return Err(INLINE_MODULE_FUNCTION.to_string()),
        _ => {}
    }
    let IrExpr::Call {
        mut callee,
        dispatch_receiver: None,
        args,
    } = ir.exprs[site.call as usize].clone()
    else {
        return Err("a call with a receiver".to_string());
    };
    let params = match &*callee {
        Callee::External {
            params, defaults, ..
        } if defaults.is_empty() => params.clone(),
        Callee::Local {
            function,
            type_arguments,
        } if type_arguments.is_empty() => ir.functions[*function as usize].params.clone(),
        Callee::Module { params, .. } => params.clone(),
        _ => return Err("this signature".to_string()),
    };
    if ir.suspend_calls.contains_key(&site.call) {
        return Err("a suspending call".to_string());
    }
    if params.first() != Some(&Ty::Boolean) || args.len() != params.len() {
        return Err("this signature".to_string());
    }
    let written = match params[..] {
        [_] => None,
        [_, message] if MessageParameter::of(message).is_some() => Some(args[1]),
        _ => return Err("this signature".to_string()),
    };
    // kotlinc's plugin leaves a call whose condition is a literal as it is written.
    if let IrExpr::Const(_) = ir.exprs[args[0] as usize] {
        if matches!(written_text(ir, source, args[0]), Some("true" | "false")) {
            return Ok(());
        }
    }
    let message_type = match written {
        Some(_) => params[1],
        None => call_message_overload(ir, runtime, site, &mut callee)?,
    };
    let parameter = MessageParameter::of(message_type).ok_or("this signature")?;
    // kotlinc's plugin drops a message argument it cannot reuse, without evaluating it.
    // A `String` widened to a `String?` parameter is still the message kotlinc's plugin sees.
    let written = written.map(|message| match ir.exprs[message as usize] {
        IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } if type_operand == Ty::nullable(Ty::String) => arg,
        _ => message,
    });
    let written = match written {
        Some(message) if parameter.keeps(ir, source, message) => Some(message),
        Some(message) if declares_a_function(ir, message) => {
            return Err("a dropped message that declares a function".to_string());
        }
        _ => None,
    };

    let condition = args[0];
    let next = ir.next_value_slot();
    let mut extraction = transform::Extraction {
        ir,
        source,
        next,
        call: site.call,
        temporaries: 0,
        branched: false,
        statements: Vec::new(),
        marks: Vec::new(),
        values: Vec::new(),
    };
    // A string is appended where the diagram is built, on every path.
    let (written, appended) = match parameter {
        MessageParameter::Text => (None, written),
        MessageParameter::Lazy => (written, None),
    };
    let mut appended = appended.map(|value| AppendedMessage { value, used: false });
    let mut written = written.map(|message| match is_literal(extraction.ir, message) {
        // kotlinc's plugin invokes a written literal inside its own lambda, where it is expanded.
        true => Message::Literal {
            lambda: message,
            reads: captured_reads(extraction.ir, message),
            used: false,
        },
        // Any other written message is one function value, kept in a local for every path.
        false => {
            let local = extraction.next;
            extraction.next += 1;
            let declaration = extraction.ir.add_expr(IrExpr::Variable {
                index: local,
                ty: message_type,
                init: Some(message),
                named: false,
            });
            extraction.statements.push(declaration);
            Message::Local(local, message_type)
        }
    });
    let hoisted = std::mem::take(&mut extraction.statements);
    let call = site.call;
    let enclosing = site.enclosing;
    // The call written here states the overload's declared parameters on its own node.
    let declared_parameters = [Ty::Boolean, message_type];
    // What invoking a written message answers, which decides how it is appended.
    let message_result = match message_type.kind() {
        TyKind::Fun(FnSig { ret, .. }) => *ret,
        _ => Ty::String,
    };
    let paths = {
        let mut finish = move |extraction: &mut transform::Extraction<'_, '_>, value: ExprId| {
            if parameter == MessageParameter::Text {
                let prefix = appended
                    .as_mut()
                    .map_or_else(Vec::new, |message| message.parts(extraction.ir));
                let text = extraction.message(span, prefix, transform::ValuesIn::Caller);
                let passed = extraction.again(value)?;
                return Ok(call_with_message(
                    extraction.ir,
                    call,
                    callee.clone(),
                    declared_parameters,
                    passed,
                    text,
                ));
            }
            let values = extraction.values.clone();
            let mut captures = values.clone();
            let mut shared = Vec::new();
            let prefix = written
                .as_mut()
                .map(|written| {
                    written.invocation(extraction.ir, &mut captures, &mut shared, message_result)
                })
                .transpose()?;
            let expand = match written {
                Some(Message::Literal { .. }) => prefix,
                _ => None,
            };
            let body = extraction.message(
                span,
                prefix.into_iter().collect(),
                transform::ValuesIn::Lambda,
            );
            let (lambda, implementation) = runtime.lambda(
                extraction.ir,
                PluginLambda {
                    at: call,
                    enclosing,
                    owner: owning_class(extraction.ir, enclosing),
                    captures,
                    body,
                    result: Ty::String,
                    expand,
                    shared,
                },
            )?;
            place_in_owner(extraction.ir, enclosing, implementation);
            let passed = extraction.again(value)?;
            Ok(call_with_message(
                extraction.ir,
                call,
                callee.clone(),
                declared_parameters,
                passed,
                lambda,
            ))
        };
        extraction.paths(condition, &mut finish)?
    };
    ir.exprs[site.call as usize] = IrExpr::Block {
        stmts: hoisted,
        value: Some(paths),
    };
    Ok(())
}

/// The call of the overload that takes `message` after the condition, standing for `call`.
fn call_with_message(
    ir: &mut IrFile,
    call: ExprId,
    callee: Box<Callee>,
    declared_parameters: [Ty; 2],
    condition: ExprId,
    message: ExprId,
) -> ExprId {
    let rewritten = ir.add_expr(IrExpr::Call {
        callee,
        dispatch_receiver: None,
        args: vec![condition, message],
    });
    ir.copy_types(call, rewritten);
    ir.copy_position(call, rewritten);
    // A call reordered by named arguments leaves its result type on the block around it, and the
    // diagram moves the call out from under that block.
    if ir.checked_type(rewritten).is_none() {
        if let Some(ret) = returned_type(ir, rewritten) {
            ir.set_logical_type(rewritten, ret);
        }
    }
    ir.call_declared_params
        .insert(rewritten, Box::new(declared_parameters));
    rewritten
}

/// The result type the function `call` calls declares.
fn returned_type(ir: &IrFile, call: ExprId) -> Option<Ty> {
    let IrExpr::Call { callee, .. } = &ir.exprs[call as usize] else {
        return None;
    };
    match &**callee {
        Callee::External { ret, .. } | Callee::Module { ret, .. } => Some(*ret),
        Callee::Local { function, .. } => Some(ir.functions[*function as usize].ret),
        _ => None,
    }
}

/// Whether evaluating `expression` would create a function this module emits.
fn declares_a_function(ir: &IrFile, expression: ExprId) -> bool {
    let mut pending = vec![expression];
    while let Some(expression) = pending.pop() {
        if matches!(
            ir.exprs[expression as usize],
            IrExpr::Lambda { .. }
                | IrExpr::CallableReference(_)
                | IrExpr::LocalPropertyReference(_)
        ) {
            return true;
        }
        crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    false
}

const INLINE_MODULE_FUNCTION: &str = "an inline function of this module";

/// Make `callee` name the overload of the called function that takes a message after the
/// condition, and answer the message's type.
fn call_message_overload(
    ir: &mut IrFile,
    runtime: &mut dyn PluginRuntime,
    site: &Site,
    callee: &mut Callee,
) -> Result<Ty, String> {
    let overloads = runtime.overloads(site.package, &site.name);
    let taking = |wanted: MessageParameter| {
        overloads.iter().filter(move |overload| {
            matches!(*overload.params, [condition, message]
                if condition == Ty::Boolean && MessageParameter::of(message) == Some(wanted))
        })
    };
    // kotlinc's plugin takes a lazy message over a string one.
    let selected = match taking(MessageParameter::Lazy).next() {
        Some(selected) => selected,
        None => {
            // Among several parameters a string fits, kotlinc takes the first declared, which
            // the overloads do not record.
            let other_fits = overloads.iter().any(|overload| {
                matches!(*overload.params, [condition, message]
                    if condition == Ty::Boolean
                        && MessageParameter::of(message).is_none()
                        && may_take_a_string(runtime, message))
            });
            let mut text = taking(MessageParameter::Text);
            match (text.next(), text.next()) {
                (Some(selected), None) if !other_fits => selected,
                (None, _) if !other_fits => {
                    return Err("a function without an overload that takes a message".to_string());
                }
                _ => return Err("a function with several message overloads".to_string()),
            }
        }
    };
    *callee = runtime.call_overload(ir, selected)?;
    Ok(selected.params[1])
}

fn is_literal(ir: &IrFile, message: ExprId) -> bool {
    matches!(
        ir.exprs[message as usize],
        IrExpr::Lambda {
            inline_body: Some(_),
            sam: None,
            ..
        }
    )
}

/// The message a call writes itself.
enum Message {
    Literal {
        lambda: ExprId,
        /// What the literal captures in the caller, or why it cannot be moved.
        reads: Result<Vec<CapturedRead>, &'static str>,
        used: bool,
    },
    Local(u32, Ty),
}

impl Message {
    /// The message's invocation inside a path's own lambda, which captures what it reads.
    fn invocation(
        &mut self,
        ir: &mut IrFile,
        captures: &mut Vec<(u32, Ty, String)>,
        shared: &mut Vec<(u32, Ty)>,
        ret: Ty,
    ) -> Result<ExprId, &'static str> {
        let func = match self {
            Message::Local(local, ty) => {
                let parameter = captures.len() as u32;
                captures.push((*local, *ty, "message".to_string()));
                ir.add_expr(IrExpr::GetValue(parameter))
            }
            Message::Literal {
                lambda,
                reads,
                used,
            } => {
                // Every path expands its own copy of the literal.
                let copy = if std::mem::replace(used, true) {
                    crate::ir::clone_expression_with_own_lambdas(ir, *lambda)
                } else {
                    *lambda
                };
                let reads = reads.as_ref().map_err(|why| *why)?;
                capture_through_parameters(ir, copy, reads, captures, shared);
                copy
            }
        };
        Ok(ir.add_expr(IrExpr::InvokeFunction {
            func,
            args: Vec::new(),
            params: Vec::new(),
            ret,
            owner: None,
            stray_argument_end: false,
        }))
    }
}

/// The constant, template or variable a `String` parameter takes as the message.
struct AppendedMessage {
    value: ExprId,
    used: bool,
}

impl AppendedMessage {
    /// What one path's diagram starts with: the message's own parts, which kotlinc's IR
    /// flattens into the diagram's concatenation.
    fn parts(&mut self, ir: &mut IrFile) -> Vec<ExprId> {
        // Every path evaluates its own copy.
        let value = if std::mem::replace(&mut self.used, true) {
            crate::ir::clone_expression_with_own_lambdas(ir, self.value)
        } else {
            self.value
        };
        match &ir.exprs[value as usize] {
            IrExpr::StringConcat(parts, _) => parts.clone(),
            // kotlinc writes the `null` of a `String?` message into the diagram's own text.
            IrExpr::Const(IrConst::Null) => {
                vec![ir.add_expr(IrExpr::Const(IrConst::String("null".into())))]
            }
            _ => vec![value],
        }
    }
}

/// One value a message literal captures: an expression that reads it from a caller local, such
/// as the local itself, or a stored capture or enclosing instance reached from `this`.
struct CapturedRead {
    value: ExprId,
    /// The captured declaration's source name, if it has one.
    name: Option<String>,
    local: u32,
    local_ty: Ty,
    /// The type the captured shared cell holds, when the capture is a cell of a reassigned local.
    shared: Option<Ty>,
}

/// What the literal at `lambda` captures in the caller.
fn captured_reads(ir: &IrFile, lambda: ExprId) -> Result<Vec<CapturedRead>, &'static str> {
    let IrExpr::Lambda {
        impl_fn,
        ref captures,
        ..
    } = ir.exprs[lambda as usize]
    else {
        return Err("this message");
    };
    captures
        .iter()
        .zip(&ir.functions[impl_fn as usize].params)
        .enumerate()
        .map(|(parameter, (&value, &ty))| {
            let (local, local_ty) =
                read_root(ir, value, ty).ok_or("a message that captures this value")?;
            Ok(CapturedRead {
                value,
                name: ir
                    .function_parameter_identities(impl_fn)
                    .and_then(|identities| identities.get(parameter))
                    .and_then(|identity| identity.source_name.clone()),
                local,
                local_ty,
                shared: ir
                    .shared_capture_parameters
                    .get(&(impl_fn, parameter as u32))
                    .copied(),
            })
        })
        .collect()
}

/// The caller local the read at `value` starts from, and that local's type. `ty` is the type of
/// the value the read produces.
fn read_root(ir: &IrFile, value: ExprId, ty: Ty) -> Option<(u32, Ty)> {
    match ir.exprs[value as usize] {
        IrExpr::GetValue(local) => Some((local, ty)),
        IrExpr::GetField {
            receiver, class, ..
        } => {
            let owner = Ty::obj_name(ir.classes[class as usize].fq_name);
            read_root(ir, receiver, owner)
        }
        IrExpr::EnclosingInstance {
            receiver, inner, ..
        } => read_root(ir, receiver, Ty::obj_name(inner)),
        _ => None,
    }
}

/// The read at `value` again, starting from `parameter` instead of its caller local.
fn read_from(ir: &mut IrFile, value: ExprId, parameter: u32) -> ExprId {
    let mut read = ir.exprs[value as usize].clone();
    match &mut read {
        IrExpr::GetValue(local) => *local = parameter,
        IrExpr::GetField { receiver, .. } | IrExpr::EnclosingInstance { receiver, .. } => {
            *receiver = read_from(ir, *receiver, parameter);
        }
        _ => unreachable!("`read_root` accepts only reads of a local"),
    }
    let read = ir.add_expr(read);
    ir.copy_types(value, read);
    ir.copy_position(value, read);
    read
}

/// Make the literal at `lambda` read what it captures from parameters of the lambda it now
/// stands in.
fn capture_through_parameters(
    ir: &mut IrFile,
    lambda: ExprId,
    reads: &[CapturedRead],
    captures: &mut Vec<(u32, Ty, String)>,
    shared: &mut Vec<(u32, Ty)>,
) {
    let passed = reads
        .iter()
        .map(|captured| {
            let parameter = captures.len() as u32;
            shared.extend(captured.shared.map(|element| (parameter, element)));
            // The literal's own lambda names what it captured as the source does.
            let name = captured
                .name
                .clone()
                .unwrap_or_else(|| format!("message{parameter}"));
            captures.push((captured.local, captured.local_ty, name));
            read_from(ir, captured.value, parameter)
        })
        .collect();
    if let IrExpr::Lambda { captures, .. } = &mut ir.exprs[lambda as usize] {
        *captures = passed;
    }
}

/// The class `function` is a member of.
fn owning_class(ir: &IrFile, function: u32) -> Option<ClassId> {
    ir.classes
        .iter()
        .position(|class| class.methods.contains(&function))
        .and_then(|class| ClassId::try_from(class).ok())
}

/// A lambda of a member function is a member of that class: the file facade's private functions
/// are not accessible from it.
fn place_in_owner(ir: &mut IrFile, enclosing: u32, implementation: u32) {
    if let Some(class) = owning_class(ir, enclosing) {
        let methods = &mut ir.classes[class as usize].methods;
        if !methods.contains(&implementation) {
            methods.push(implementation);
        }
    }
}
