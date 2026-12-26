//! Native reimplementation of kotlinc's Power-Assert plugin (`org.jetbrains.kotlin.powerassert`).
//!
//! A call of a configured function whose first parameter is its condition passes, as its message, a
//! diagram of the values the condition evaluated. kotlinc's plugin runs on IR before the inliner,
//! and so does this: at the frontend/backend handoff, where the source text and the position of
//! every node are still at hand.

mod diagram;
mod transform;

use crate::ir::{Callee, ExprId, IrExpr, IrFile};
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
            // A node no body reaches is never run.
            let Some(&enclosing) = owner.get(&call) else {
                continue;
            };
            sites.push(Site {
                call,
                enclosing,
                package: configured.package,
                name: configured.name.clone(),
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
        call: site.call,
        temporaries: 0,
        branched: false,
        statements: Vec::new(),
        marks: Vec::new(),
        values: Vec::new(),
    };
    // The written message is one function value, kept in a local so that every path can pass it.
    let written = written.map(|message| {
        let local = extraction.next;
        extraction.next += 1;
        let declaration = extraction.ir.add_expr(IrExpr::Variable {
            index: local,
            ty: params[1],
            init: Some(message),
            named: false,
        });
        extraction.statements.push(declaration);
        (local, params[1])
    });
    let hoisted = std::mem::take(&mut extraction.statements);
    let call = site.call;
    let enclosing = site.enclosing;
    let paths = {
        let mut finish = move |extraction: &mut transform::Extraction<'_, '_>, value: ExprId| {
            let values = extraction.values.clone();
            let mut captures = values
                .iter()
                .enumerate()
                .map(|(ordinal, &(local, ty))| (local, ty, format!("tmp{ordinal}_Explain")))
                .collect::<Vec<_>>();
            let prefix = written.map(|(local, ty)| {
                let parameter = captures.len() as u32;
                captures.push((local, ty, "message".to_string()));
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
            let (lambda, implementation) = runtime.lambda(
                extraction.ir,
                PluginLambda {
                    at: call,
                    enclosing: extraction.ir.functions[enclosing as usize].name.clone(),
                    captures,
                    body,
                    result: Ty::String,
                },
            )?;
            place_in_owner(extraction.ir, enclosing, implementation);
            let passed = extraction.again(value)?;
            let rewritten = extraction.ir.add_expr(IrExpr::Call {
                callee: callee.clone(),
                dispatch_receiver: None,
                args: vec![passed, lambda],
            });
            extraction.ir.copy_types(call, rewritten);
            extraction.ir.copy_position(call, rewritten);
            Ok(rewritten)
        };
        extraction.paths(condition, &mut finish)?
    };
    ir.exprs[site.call as usize] = IrExpr::Block {
        stmts: hoisted,
        value: Some(paths),
    };
    Ok(())
}

/// A lambda of a member function is a member of that class: the file facade's private functions
/// are not accessible from it.
fn place_in_owner(ir: &mut IrFile, enclosing: u32, implementation: u32) {
    if let Some(class) = ir
        .classes
        .iter_mut()
        .find(|class| class.methods.contains(&enclosing))
    {
        class.methods.push(implementation);
    }
}
