//! Native reimplementation of kotlinc's Power-Assert plugin (`org.jetbrains.kotlin.powerassert`).
//!
//! A call of a configured function whose first parameter is its condition passes, as its message, a
//! diagram of the values the condition evaluated. kotlinc's plugin runs on IR before the inliner,
//! and so does this: at the frontend/backend handoff, where the source text and the position of
//! every node are still at hand.

mod diagram;
mod transform;

use crate::ir::{
    Callee, ExprId, IrEnclosure, IrExpr, IrFile, IrGeneratedDeclarationDebug,
    IrGeneratedFunctionPublication, IrLiftingSequence, IrParameterIdentity, IrValueCapture,
};
use crate::plugins::cli::PluginOption;
use crate::plugins::runtime_declarations::{PluginRuntime, RuntimeOverloads};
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
        for site in self.sites(ir, source, rejections) {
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
    fn sites(
        &self,
        ir: &IrFile,
        source: &PluginSourceView<'_>,
        rejections: &mut Vec<PluginRejection>,
    ) -> Vec<Site> {
        let mut sites = Vec::new();
        let mut owner = crate::fx_hash::HashMap::default();
        for (function, declaration) in ir.functions.iter().enumerate() {
            let mut pending = declaration.body.into_iter().collect::<Vec<_>>();
            while let Some(expression) = pending.pop() {
                let free = declaration.dispatch_receiver.is_none() && declaration.is_static;
                owner.insert(expression, (function as u32, free));
                crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
            }
        }
        for call in 0..ir.exprs.len() as ExprId {
            let IrExpr::Call { callee, .. } = &ir.exprs[call as usize] else {
                continue;
            };
            let Callee::External { target, .. } = **callee else {
                continue;
            };
            let Some(declaration) = source.checked.dependency_callable(target) else {
                continue;
            };
            let Some(configured) = self.functions.iter().find(|function| {
                function.package == declaration.owner && function.name == declaration.name
            }) else {
                continue;
            };
            let Some(span) = source.call_span(ir, call) else {
                continue;
            };
            match owner.get(&call) {
                Some(&(enclosing, true)) => sites.push(Site {
                    call,
                    enclosing,
                    package: configured.package,
                    name: configured.name.clone(),
                }),
                _ => rejections.push(PluginRejection {
                    span,
                    message: "krusty does not support Power-Assert of a call outside a top-level \
                              function yet"
                        .to_string(),
                    refusal: true,
                }),
            }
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

/// Whether the message argument at `message` is one kotlinc's plugin keeps.
fn is_kept_message(ir: &IrFile, source: &PluginSourceView<'_>, message: ExprId) -> bool {
    match ir.exprs[message as usize] {
        IrExpr::GetValue(_) => true,
        // A function reference lowers to a lambda too; only a written function literal is kept.
        IrExpr::Lambda { .. } => written_text(ir, source, message)
            .is_some_and(|text| text.starts_with('{') || text.starts_with("fun")),
        _ => false,
    }
}

/// Whether `ty` is a `() -> String` or `() -> Any` message parameter.
fn is_lazy_message(ty: Ty) -> bool {
    matches!(ty.kind(), TyKind::Fun(FnSig { params, ret, .. })
        if params.is_empty() && (*ret == Ty::String || *ret == Ty::obj("kotlin/Any")))
}

fn transform_call(
    ir: &mut IrFile,
    source: &PluginSourceView<'_>,
    runtime: &mut dyn PluginRuntime,
    site: &Site,
    span: crate::diag::Span,
) -> Result<(), String> {
    let IrExpr::Call {
        mut callee,
        dispatch_receiver: None,
        args,
    } = ir.exprs[site.call as usize].clone()
    else {
        return Err("a call with a receiver".to_string());
    };
    let Callee::External {
        ref mut target,
        ref mut params,
        ref defaults,
        ..
    } = *callee
    else {
        return Err("this kind of call".to_string());
    };
    if !defaults.is_empty() || params.first() != Some(&Ty::Boolean) || args.len() != params.len() {
        return Err("this signature".to_string());
    }
    let written = match params[..] {
        [_] => None,
        [_, message] if is_lazy_message(message) => Some(args[1]),
        _ => return Err("this signature".to_string()),
    };
    // Only a lambda, a local and a parameter reach the message: kotlinc's plugin drops any other
    // message argument without evaluating it, which is not reproduced.
    if written.is_some_and(|message| !is_kept_message(ir, source, message)) {
        return Err("a message that is not a lambda or a variable".to_string());
    }
    // kotlinc's plugin leaves a call whose condition is a literal as it is written.
    if let IrExpr::Const(_) = ir.exprs[args[0] as usize] {
        if matches!(written_text(ir, source, args[0]), Some("true" | "false")) {
            return Ok(());
        }
    }
    if written.is_none() {
        let selected = runtime
            .overloads(site.package, &site.name)
            .into_iter()
            .find(|overload| {
                matches!(overload.params[..], [condition, message]
                    if condition == params[0] && is_lazy_message(message))
            })
            .ok_or("a function without an overload that takes a message")?;
        runtime.record_overload_call(&selected);
        *target = selected.target;
        *params = selected.params;
    }

    let condition = args[0];
    let next = ir.next_value_slot();
    let mut extraction = transform::Extraction {
        ir,
        source,
        next,
        statements: Vec::new(),
        marks: Vec::new(),
        values: Vec::new(),
    };
    extraction.extract(condition)?;
    // The extraction numbers a mark by its value; the message reads the parameter of the same
    // number.
    let values = std::mem::take(&mut extraction.values);
    let mut captured = values.iter().map(|&(_, ty)| ty).collect::<Vec<_>>();
    let mut captures = values
        .iter()
        .map(|&(local, _)| extraction.ir.add_expr(IrExpr::GetValue(local)))
        .collect::<Vec<_>>();
    let prefix = written.map(|message| {
        let parameter = captured.len() as u32;
        captured.push(params[1]);
        captures.push(message);
        let func = extraction.ir.add_expr(IrExpr::GetValue(parameter));
        extraction.ir.add_expr(IrExpr::InvokeFunction {
            func,
            args: Vec::new(),
            params: Vec::new(),
            ret: Ty::obj("kotlin/Any"),
            owner: None,
        })
    });
    let body = extraction.message(span, prefix);
    let name = format!(
        "{}$power_assert",
        extraction.ir.functions[site.enclosing as usize].name
    );
    let implementation = extraction.function(name, captured.clone(), Ty::String, body);
    let statements = std::mem::take(&mut extraction.statements);
    let lambda = publish_lambda(ir, source, site, implementation, captured.len(), captures);
    let call = ir.add_expr(IrExpr::Call {
        callee,
        dispatch_receiver: None,
        args: vec![condition, lambda],
    });
    ir.copy_types(site.call, call);
    ir.copy_position(site.call, call);
    ir.exprs[site.call as usize] = IrExpr::Block {
        stmts: statements,
        value: Some(call),
    };
    Ok(())
}

/// The function value over `implementation`, placed as a lambda of the enclosing function.
fn publish_lambda(
    ir: &mut IrFile,
    source: &PluginSourceView<'_>,
    site: &Site,
    implementation: u32,
    parameters: usize,
    captures: Vec<ExprId>,
) -> ExprId {
    ir.set_method_visibility(implementation, crate::types::Visibility::Private);
    let capture = IrValueCapture {
        declaration: crate::ir::IrCapturedDeclaration::Parameter,
        capturer: crate::ir::IrCapturingCallable::Lambda,
        crossinline_parameter: None,
    };
    let parameter_identities = (0..parameters as u32)
        .map(|ordinal| {
            IrParameterIdentity::captured_value(Some(format!("p{ordinal}")), ordinal, capture)
        })
        .collect();
    ir.publish_generated_facade_function(IrGeneratedFunctionPublication {
        function: implementation,
        parameter_identities,
        metadata: None,
        debug: IrGeneratedDeclarationDebug::LocalsOnly,
    });
    let lambda = ir.add_expr(IrExpr::Lambda {
        impl_fn: implementation,
        arity: 0,
        captures,
        sam: None,
        inline_body: None,
    });
    ir.set_logical_type(lambda, Ty::fun(Vec::new(), Ty::String));
    ir.note_synthesized_lambda(lambda);
    let enclosing = ir.functions[site.enclosing as usize].name.clone();
    ir.place_generated_lambda(
        IrLiftingSequence {
            source: source.source,
            owner: "file".into(),
            container: enclosing.into(),
        },
        0,
        IrEnclosure::Function(site.enclosing),
        implementation,
    );
    lambda
}
