//! `krusty-ir` to JavaScript source emission.

use crate::ir::{Callee, EqualityMode, IrBinOp, IrConst, IrExpr, IrFile, IrTypeOp};
use crate::kt_string::KtString;
use crate::types::Ty;

/// Emit a whole file's IR as a JavaScript module (one `class` per IR class, one `function` per
/// top-level function).
pub fn emit_file(ir: &IrFile) -> String {
    let mut out = String::new();
    let inherited_default_functions = ir
        .exprs
        .iter()
        .filter_map(|expression| {
            let IrExpr::Call { callee, .. } = expression else {
                return None;
            };
            let (target, provider) = callee.inherited_module_default_provider()?;
            let target = ir.checked_callable_functions.get(&target).copied()?;
            let provider = ir.checked_callable_functions.get(&provider).copied()?;
            Some((target, provider))
        })
        .collect::<crate::fx_hash::HashMap<_, _>>();
    let class_methods: crate::fx_hash::HashSet<u32> = ir
        .classes
        .iter()
        .flat_map(|class| class.methods.iter().copied())
        .collect();
    for c in &ir.classes {
        // Constructor params are the leading `ctor_param_count` fields, named `v1..=vN` to match the
        // IR value numbering (value 0 = `this`); fields after them are body properties set by
        // `init_body`.
        let n_params = c.ctor_param_count as usize;
        let params: Vec<String> = (1..=n_params).map(|i| format!("v{i}")).collect();
        out.push_str(&format!("class {} {{\n", class_simple(&c.fq_name())));
        out.push_str(&format!("  constructor({}) {{\n", params.join(", ")));
        if let Some(defaults) = ir.class_ctor_defaults_name(c.fq_name_id()) {
            for (parameter, default) in defaults.iter().enumerate() {
                let Some(default) = default else { continue };
                let value = parameter + 1;
                out.push_str(&format!(
                    "    if (v{value} === undefined) v{value} = {};\n",
                    emit_expr(ir, *default, true)
                ));
            }
        }
        for (i, f) in c.fields.iter().take(n_params).enumerate() {
            let n = &f.name;
            out.push_str(&format!("    this.{n} = v{};\n", i + 1));
        }
        if let Some(init_body) = c.init_body {
            emit_stmt(ir, init_body, 2, true, &mut out);
        }
        out.push_str("  }\n");
        for &fid in &c.methods {
            let f = &ir.functions[fid as usize];
            let Some(body) = f.body else { continue };
            // An instance method reserves value 0 for `this`; a class-owned static method starts its
            // ordinary parameters at value 0 and remains owned by the class in JS too.
            let params: Vec<String> = if f.is_static {
                (0..f.params.len()).map(|i| format!("v{i}")).collect()
            } else {
                (0..f.params.len()).map(|i| format!("v{}", i + 1)).collect()
            };
            let static_prefix = if f.is_static { "static " } else { "" };
            out.push_str(&format!(
                "  {static_prefix}{}({}) {{\n",
                emitted_function_name(ir, fid, &f.name),
                params.join(", ")
            ));
            emit_default_initializers(
                ir,
                inherited_default_functions
                    .get(&fid)
                    .copied()
                    .unwrap_or(fid),
                2,
                !f.is_static,
                &mut out,
            );
            emit_stmt(ir, body, 2, !f.is_static, &mut out);
            out.push_str("  }\n");
        }
        out.push_str("}\n");
    }
    // Top-level properties: module-level `let`s initialized in declaration order (after classes,
    // which a `new`-using initializer may reference; before functions, which JS hoists).
    for s in &ir.statics {
        match s.init {
            Some(init) => out.push_str(&format!(
                "let {} = {};\n",
                s.name,
                emit_expr(ir, init, false)
            )),
            None => out.push_str(&format!("let {};\n", s.name)),
        }
    }
    for (i, f) in ir.functions.iter().enumerate() {
        if f.dispatch_receiver.is_some() || class_methods.contains(&(i as u32)) {
            continue; // emitted as a class method above
        }
        let Some(body) = f.body else { continue };
        let _ = i;
        let params: Vec<String> = (0..f.params.len()).map(|i| format!("v{i}")).collect();
        out.push_str(&format!(
            "function {}({}) {{\n",
            emitted_function_name(ir, i as u32, &f.name),
            params.join(", ")
        ));
        let function = i as u32;
        emit_default_initializers(
            ir,
            inherited_default_functions
                .get(&function)
                .copied()
                .unwrap_or(function),
            1,
            false,
            &mut out,
        );
        emit_stmt(ir, body, 1, false, &mut out);
        out.push_str("}\n");
    }
    out
}

fn specialization_ordinal(ir: &IrFile, implementation: u32) -> Option<u32> {
    let specialization = ir.specialized_functions.get(&implementation)?;
    let mut ordinal = 0u32;
    for function in 0..=implementation {
        let Some(candidate) = ir.specialized_functions.get(&function) else {
            continue;
        };
        let same_group = match specialization.parent {
            Some(parent) => candidate.parent == Some(parent),
            None => {
                candidate.parent.is_none()
                    && candidate.caller == specialization.caller
                    && (candidate.caller.is_some()
                        || candidate.caller_declaration == specialization.caller_declaration)
                    && candidate.caller_is_default == specialization.caller_is_default
                    && candidate.inline_callee == specialization.inline_callee
            }
        };
        if same_group {
            ordinal = ordinal.saturating_add(1);
        }
    }
    (ordinal != 0).then_some(ordinal)
}

fn specialization_caller_name(specialization: &crate::ir::IrSpecializedFunction) -> String {
    specialization.caller_source_name.clone()
}

/// A specialized copy keeps semantic expansion and containment provenance in common IR. JavaScript
/// derives its own unique declaration name from that provenance; no target spelling is recorded by
/// common lowering.
fn emitted_function_name(ir: &IrFile, function: u32, name: &str) -> String {
    match ir.specialized_functions.get(&function) {
        Some(specialization) => match specialization.parent {
            Some(parent) => format!(
                "{}${}",
                emitted_function_name(ir, parent, &ir.functions[parent as usize].name),
                specialization_ordinal(ir, function)
                    .expect("a specialized function retains its sibling position")
            ),
            None => {
                let caller = specialization_caller_name(specialization);
                let ordinal = specialization_ordinal(ir, function)
                    .expect("a specialized function retains its expansion position");
                format!("{name}${caller}${ordinal}")
            }
        },
        None => name.to_string(),
    }
}

/// Declaration and every identity-bearing reference use the same physical name.
fn emitted_callable_name(ir: &IrFile, function: u32) -> String {
    emitted_function_name(ir, function, &ir.functions[function as usize].name)
}

fn emit_default_initializers(
    ir: &IrFile,
    function: u32,
    depth: usize,
    instance: bool,
    out: &mut String,
) {
    let Some(defaults) = ir.param_defaults(function) else {
        return;
    };
    for (parameter, default) in defaults.iter().enumerate() {
        let Some(default) = default else { continue };
        let value = parameter + usize::from(instance);
        indent(depth, out);
        out.push_str(&format!(
            "if (v{value} === undefined) v{value} = {};\n",
            emit_expr(ir, *default, instance)
        ));
    }
}

fn class_simple(fq: &str) -> &str {
    fq.rsplit('/').next().unwrap_or(fq)
}

/// `x instanceof T` in JS — `String` is a primitive (`typeof`), a class is a real `instanceof`.
fn js_instanceof(arg: &str, t: &Ty) -> String {
    let nn = t.non_null();
    // A bare `Ty::String` has no `obj_internal()` (the Array→Obj migration landmine), so key it
    // explicitly → JS `typeof === "string"`. Other bare primitives (`is Int`) have no JS class/`typeof`
    // mapping here, so they keep the safe `false` default rather than a nonexistent `instanceof Int`.
    if nn == Ty::String
        || nn
            .obj_internal()
            .is_some_and(|n| n.matches("kotlin/String"))
    {
        return format!("(typeof {arg} === \"string\")");
    }
    // `Unit` is this target's `undefined` (see `IrExpr::UnitInstance`), not a class, so asking for
    // one is an identity test against that value. Without this it fell to the `false` below and
    // `Unit is Unit` was false — and there is no `Unit` class for `instanceof` to name either, so
    // reaching the `obj_internal` arm would be a ReferenceError rather than an answer. Normalized
    // rather than listing both spellings: `canonical_semantic` already decides which `Ty` a
    // `kotlin/Unit` object name is.
    if nn.canonical_semantic() == Ty::Unit {
        return format!("({arg} === undefined)");
    }
    if let Some(fq_name) = nn.obj_internal() {
        return format!("({arg} instanceof {})", class_simple(&fq_name.render()));
    }
    "false".to_string()
}

fn indent(n: usize, out: &mut String) {
    for _ in 0..n {
        out.push_str("  ");
    }
}

/// `inst` = inside an instance method (value 0 renders as `this`).
fn emit_stmt(ir: &IrFile, e: u32, depth: usize, inst: bool, out: &mut String) {
    match ir.expr(e) {
        IrExpr::Block { stmts, value } => {
            for &s in stmts {
                emit_stmt(ir, s, depth, inst, out);
            }
            if let Some(v) = value {
                // A block's tail remains in statement position when the block itself is emitted as
                // a statement. This preserves structured `when`/loop/control-flow nodes instead of
                // forcing them through JavaScript's expression renderer.
                emit_stmt(ir, *v, depth, inst, out);
            }
        }
        IrExpr::Return(Some(v)) if jumps(ir, *v) => emit_return(ir, *v, depth, inst, out),
        IrExpr::Return(v) => {
            indent(depth, out);
            match v {
                Some(v) => out.push_str(&format!("return {};\n", emit_expr(ir, *v, inst))),
                None => out.push_str("return;\n"),
            }
        }
        // A frame boundary is not a value. A backend that emits debug locals materializes it;
        // JavaScript has no such table.
        IrExpr::InlineFrameMarker => {}
        IrExpr::Variable { index, init, .. } => {
            indent(depth, out);
            match init {
                Some(i) => out.push_str(&format!("let v{index} = {};\n", emit_expr(ir, *i, inst))),
                None => out.push_str(&format!("let v{index};\n")),
            }
        }
        IrExpr::SetValue { var, value } => {
            indent(depth, out);
            out.push_str(&format!(
                "{} = {};\n",
                val_name(*var, inst),
                emit_expr(ir, *value, inst)
            ));
        }
        IrExpr::SetField {
            receiver,
            class,
            index,
            value,
        } => {
            indent(depth, out);
            let name = &ir.classes[*class as usize].fields[*index as usize].name;
            out.push_str(&format!(
                "{}.{} = {};\n",
                emit_expr(ir, *receiver, inst),
                name,
                emit_expr(ir, *value, inst)
            ));
        }
        IrExpr::SetStatic { index, value } => {
            indent(depth, out);
            out.push_str(&format!(
                "{} = {};\n",
                ir.statics[*index as usize].name,
                emit_expr(ir, *value, inst)
            ));
        }
        IrExpr::While {
            cond,
            body,
            update,
            post_test,
            label,
            inline_return_frame: _,
        } => {
            if let Some(l) = label {
                indent(depth, out);
                out.push_str(&format!("{l}:\n"));
            }
            indent(depth, out);
            if *post_test {
                // `do { body } while (cond)` — post-test loop.
                out.push_str("do {\n");
                emit_stmt(ir, *body, depth + 1, inst, out);
                indent(depth, out);
                out.push_str(&format!("}} while ({});\n", emit_expr(ir, *cond, inst)));
            } else {
                // `update` (a `for`-loop increment) goes in the loop header so `continue` runs it,
                // matching a JS `for (; cond; update)`; a plain `while` has no update.
                match update {
                    Some(u) => out.push_str(&format!(
                        "for (; {}; {}) {{\n",
                        emit_expr(ir, *cond, inst),
                        emit_expr(ir, *u, inst)
                    )),
                    None => out.push_str(&format!("while ({}) {{\n", emit_expr(ir, *cond, inst))),
                }
                emit_stmt(ir, *body, depth + 1, inst, out);
                indent(depth, out);
                out.push_str("}\n");
            }
        }
        IrExpr::Break { label, .. } => {
            indent(depth, out);
            out.push_str(
                &label
                    .as_ref()
                    .map(|l| format!("break {l};\n"))
                    .unwrap_or_else(|| "break;\n".to_string()),
            );
        }
        IrExpr::Continue { label } => {
            indent(depth, out);
            out.push_str(
                &label
                    .as_ref()
                    .map(|l| format!("continue {l};\n"))
                    .unwrap_or_else(|| "continue;\n".to_string()),
            );
        }
        // A `when`/`if` in STATEMENT position → an `if / else if / else` chain with STATEMENT bodies.
        // Rendering it as the expression ternary (the `other` arm below) would evaluate a `break`,
        // `continue` or `return` branch as a value and drop it — e.g. `if (c) break` would no-op.
        IrExpr::When { branches, .. } => {
            let mut first = true;
            for (cond, body) in branches {
                indent(depth, out);
                match cond {
                    Some(c) => {
                        let kw = if first { "if" } else { "else if" };
                        out.push_str(&format!("{kw} ({}) {{\n", emit_expr(ir, *c, inst)));
                    }
                    None => out.push_str("else {\n"),
                }
                emit_stmt(ir, *body, depth + 1, inst, out);
                indent(depth, out);
                out.push_str("}\n");
                first = false;
            }
        }
        // `Unit` is `undefined` here: as a statement it computes nothing, as the arm of a statement
        // `when` whose value is converted to the join type but never read.
        IrExpr::UnitInstance => {}
        other => {
            indent(depth, out);
            out.push_str(&emit_expr_node(ir, other, inst));
            out.push_str(";\n");
        }
    }
}

/// Whether `e` holds a `break` or `continue` outside any lambda: a value JavaScript cannot compute
/// as an expression, since a jump cannot leave an expression's function.
fn jumps(ir: &IrFile, e: u32) -> bool {
    match ir.expr(e) {
        IrExpr::Break { .. } | IrExpr::Continue { .. } => true,
        IrExpr::Lambda { .. } => false,
        _ => {
            let mut found = false;
            crate::ir::for_each_child(&ir.exprs, e, &mut |child| {
                found = found || jumps(ir, child);
            });
            found
        }
    }
}

/// `return <e>` where `e` jumps on some path: the `return` moves into each branch and after each
/// block's statements, so every jump stays a statement of the enclosing loop. A path that ends in
/// a jump returns nothing.
fn emit_return(ir: &IrFile, e: u32, depth: usize, inst: bool, out: &mut String) {
    match ir.expr(e) {
        IrExpr::When { branches, .. } => {
            for (index, (cond, body)) in branches.iter().enumerate() {
                indent(depth, out);
                match cond {
                    Some(c) => {
                        let kw = if index == 0 { "if" } else { "else if" };
                        out.push_str(&format!("{kw} ({}) {{\n", emit_expr(ir, *c, inst)));
                    }
                    None => out.push_str("else {\n"),
                }
                emit_return(ir, *body, depth + 1, inst, out);
                indent(depth, out);
                out.push_str("}\n");
            }
        }
        IrExpr::Block {
            stmts,
            value: Some(value),
        } => {
            for &statement in stmts {
                emit_stmt(ir, statement, depth, inst, out);
            }
            emit_return(ir, *value, depth, inst, out);
        }
        IrExpr::Block { value: None, .. } | IrExpr::Break { .. } | IrExpr::Continue { .. } => {
            emit_stmt(ir, e, depth, inst, out)
        }
        // A cast is the value itself here (see the `TypeOp` expression), so the `return` moves
        // through it like through a block's value: an elvis arm's coercion can hold the jump.
        IrExpr::TypeOp {
            op,
            arg,
            type_operand,
            ..
        } if !matches!(op, IrTypeOp::InstanceOf | IrTypeOp::NotInstanceOf)
            && !(*op == IrTypeOp::ImplicitCoercion
                && (js_uses_ulong_carrier(type_operand)
                    || ir
                        .checked_type(*arg)
                        .is_some_and(|ty| js_uses_ulong_carrier(&ty)))) =>
        {
            emit_return(ir, *arg, depth, inst, out)
        }
        _ => {
            indent(depth, out);
            out.push_str(&format!("return {};\n", emit_expr(ir, e, inst)));
        }
    }
}

fn val_name(i: u32, inst: bool) -> String {
    if inst && i == 0 {
        "this".to_string()
    } else {
        format!("v{i}")
    }
}

fn emit_expr(ir: &IrFile, e: u32, inst: bool) -> String {
    emit_expr_node(ir, ir.expr(e), inst)
}

fn emit_args(ir: &IrFile, args: &[u32], inst: bool) -> String {
    args.iter()
        .map(|&x| emit_expr(ir, x, inst))
        .collect::<Vec<_>>()
        .join(", ")
}

fn emit_args_with_defaults(
    ir: &IrFile,
    args: &[u32],
    defaults: &[u32],
    parameter_count: usize,
    inst: bool,
) -> String {
    let mut supplied = args.iter().copied();
    (0..parameter_count)
        .map(|parameter| {
            if defaults.contains(&(parameter as u32)) {
                "undefined".to_owned()
            } else {
                supplied
                    .next()
                    .map(|argument| emit_expr(ir, argument, inst))
                    .unwrap_or_else(|| "undefined".to_owned())
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn emit_constructor_args_with_defaults(
    ir: &IrFile,
    args: &[u32],
    defaults: &[u32],
    parameter_count: usize,
    prefix_count: u32,
    inst: bool,
) -> String {
    let prefix_count = prefix_count as usize;
    let mut supplied = args.iter().copied();
    (0..parameter_count)
        .map(|parameter| {
            let omitted = parameter >= prefix_count
                && defaults.contains(&u32::try_from(parameter - prefix_count).unwrap());
            if omitted {
                "undefined".to_owned()
            } else {
                supplied
                    .next()
                    .map(|argument| emit_expr(ir, argument, inst))
                    .unwrap_or_else(|| "undefined".to_owned())
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}
fn emit_expr_node(ir: &IrFile, node: &IrExpr, inst: bool) -> String {
    match node {
        IrExpr::BottomValue { producer, .. } => format!(
            "(()=>{{{};throw new Error(\"KotlinNothingValueException\");}})()",
            emit_expr(ir, *producer, inst)
        ),
        IrExpr::Const(c) => match c {
            IrConst::Boolean(b) => b.to_string(),
            IrConst::Int(v) => v.to_string(),
            IrConst::Long(v) => v.to_string(),
            IrConst::Short(v) => v.to_string(),
            IrConst::Byte(v) => v.to_string(),
            // The VALUE, which is what a JS number holds; this backend has no narrow carrier.
            IrConst::UByte(v) => v.to_string(),
            IrConst::UShort(v) => v.to_string(),
            IrConst::UInt(v) => v.to_string(),
            IrConst::ULong(v) => format!("{v}n"),
            IrConst::Float(v) => v.to_string(),
            IrConst::Double(v) => v.to_string(),
            // A `Char` is a UTF-16 code unit; `\uXXXX` reproduces it exactly (JS strings admit lone
            // surrogates, so no code-point round-trip is needed).
            IrConst::Char(c) => format!("'\\u{c:04X}'"),
            IrConst::String(s) => js_string(s),
            IrConst::Null => "null".to_string(),
        },
        IrExpr::ForwardedSuperArgument { .. } => {
            "(()=>{throw new Error(\"unbound anonymous super forward\");})()".to_string()
        }
        // JavaScript represents Kotlin's `Unit` value as `undefined`.
        IrExpr::UnitInstance => "undefined".to_string(),
        IrExpr::GetValue(i) => val_name(*i, inst),
        IrExpr::GetStatic(i) => ir.statics[*i as usize].name.clone(),
        IrExpr::EnclosingInstance { receiver, .. } => {
            format!("{}.this$0", emit_expr(ir, *receiver, inst))
        }
        IrExpr::GetField {
            receiver,
            class,
            index,
        } => {
            let name = &ir.classes[*class as usize].fields[*index as usize].name;
            format!("{}.{}", emit_expr(ir, *receiver, inst), name)
        }
        IrExpr::PropertyRead {
            receiver,
            owner,
            name,
            ..
        } => {
            let receiver = receiver.map_or_else(
                || class_simple(&owner.render()).to_string(),
                |receiver| emit_expr(ir, receiver, inst),
            );
            // Plain JavaScript has no Kotlin accessor ABI, but a source-written Kotlin accessor is still
            // executable user code: common lowering retains that body as an IrFunction. Calling it here
            // is the JS realization of the same semantic property operation; using `receiver.name`
            // unconditionally would bypass computed/custom getters and silently read the backing field.
            match declared_property_accessor(ir, *owner, name, false) {
                Some(accessor) => format!("{receiver}.{}()", accessor.name),
                None => format!("{receiver}.{name}"),
            }
        }
        IrExpr::New {
            internal,
            args,
            ctor_params,
            defaults,
            default_prefix_count,
            ..
        } => {
            let fq = internal.render();
            let name = class_simple(&fq);
            let parameter_count = ctor_params.as_ref().map_or_else(
                || {
                    ir.class_id_by_name(*internal)
                        .map(|class| ir.classes[class as usize].ctor_args.len())
                        .unwrap_or(args.len())
                },
                Vec::len,
            );
            format!(
                "new {}({})",
                name,
                emit_constructor_args_with_defaults(
                    ir,
                    args,
                    defaults,
                    parameter_count,
                    *default_prefix_count,
                    inst,
                )
            )
        }
        IrExpr::NewArray { array_type, size } => {
            let size = emit_expr(ir, *size, inst);
            match array_type.array_elem() {
                Some(Ty::Int) => format!("new Int32Array({size})"),
                Some(Ty::Double) => format!("new Float64Array({size})"),
                Some(Ty::Float) => format!("new Float32Array({size})"),
                Some(Ty::Byte) => format!("new Int8Array({size})"),
                Some(Ty::Short) => format!("new Int16Array({size})"),
                Some(Ty::Char) => format!("new Uint16Array({size})"),
                Some(Ty::Boolean) => format!("new Array({size}).fill(false)"),
                Some(Ty::ULong) => format!("new Array({size}).fill(0n)"),
                Some(_) if array_type.is_reference_array() => {
                    format!("new Array({size}).fill(null)")
                }
                Some(_) => format!("new Array({size}).fill(0)"),
                None => unsupported_expression("NewArray"),
            }
        }
        IrExpr::MethodCall {
            class,
            index,
            receiver,
            args,
            ..
        } => {
            let fid = ir.classes[*class as usize].methods[*index as usize];
            let name = emitted_callable_name(ir, fid);
            // An omitted argument (`None`) takes its default — `undefined` lets JS apply the native default.
            let a: Vec<String> = args
                .iter()
                .map(|x| {
                    x.map(|e| emit_expr(ir, e, inst))
                        .unwrap_or_else(|| "undefined".to_string())
                })
                .collect();
            format!(
                "{}.{}({})",
                emit_expr(ir, *receiver, inst),
                name,
                a.join(", ")
            )
        }
        IrExpr::PrimitiveBinOp { op, lhs, rhs, .. } => {
            let left = emit_expr(ir, *lhs, inst);
            let right = emit_expr(ir, *rhs, inst);
            let left_ty = ir.checked_type(*lhs);
            let right_ty = ir.checked_type(*rhs);
            if matches!(
                op,
                IrBinOp::Eq | IrBinOp::Ne | IrBinOp::RefEq | IrBinOp::RefNe
            ) && [left_ty, right_ty]
                .into_iter()
                .flatten()
                .any(|ty| js_uses_ulong_carrier(&ty))
            {
                let left = js_ulong_equality_operand_if_needed(&left, left_ty);
                let right = js_ulong_equality_operand_if_needed(&right, right_ty);
                format!("({left} {} {right})", js_op(*op))
            } else if [left_ty, right_ty]
                .into_iter()
                .flatten()
                .any(|ty| js_uses_ulong_carrier(&ty))
            {
                emit_ulong_binary(*op, &left, &right)
            } else {
                format!("({left} {} {right})", js_op(*op))
            }
        }
        IrExpr::Equality { op, mode, lhs, rhs } => {
            let mut left = emit_expr(ir, *lhs, inst);
            let mut right = emit_expr(ir, *rhs, inst);
            if let Some(ty) = ir.checked_type(*lhs).filter(js_uses_ulong_carrier) {
                left = js_ulong_equality_operand(&left, ty);
            }
            if let Some(ty) = ir.checked_type(*rhs).filter(js_uses_ulong_carrier) {
                right = js_ulong_equality_operand(&right, ty);
            }
            let equal = match mode {
                // JavaScript `Object.is` has Kotlin's boxed floating-point behavior: NaN equals
                // itself and negative zero differs from positive zero.
                EqualityMode::Structural => format!("Object.is({left}, {right})"),
                // Strict equality on JS numbers is IEEE equality, including `-0 === 0` and
                // `NaN !== NaN`; it is also the native realization for other primitive scalars.
                EqualityMode::Ieee754 | EqualityMode::Primitive => {
                    format!("({left} === {right})")
                }
            };
            match op {
                IrBinOp::Eq => equal,
                IrBinOp::Ne => format!("(!{equal})"),
                _ => unreachable!("checked equality has equality operator {op:?}"),
            }
        }
        IrExpr::StringConcat(parts, ..) => {
            let parts = parts
                .iter()
                .map(|&part| format!(" + String({})", emit_expr(ir, part, inst)))
                .collect::<String>();
            format!("(\"\"{parts})")
        }
        IrExpr::PrimitiveNeg { operand, ty } => {
            let operand = emit_expr(ir, *operand, inst);
            if js_uses_ulong_carrier(ty) {
                js_ulong_value(&format!("(-{})", js_ulong_value(&operand)))
            } else {
                format!("(-{operand})")
            }
        }
        IrExpr::Call {
            callee,
            dispatch_receiver,
            args,
        } => match &**callee {
            Callee::Local { function: fid, .. } => {
                let name = emitted_callable_name(ir, *fid);
                format!("{}({})", name, emit_args(ir, args, inst))
            }
            Callee::ClassStatic { owner, function } => {
                let name = emitted_callable_name(ir, *function);
                let owner = owner.render();
                format!(
                    "{}.{}({})",
                    class_simple(&owner),
                    name,
                    emit_args(ir, args, inst)
                )
            }
            Callee::ClassStaticWithDefaults {
                owner,
                function,
                defaults,
            } => {
                let name = emitted_callable_name(ir, *function);
                let owner = owner.render();
                let parameter_count = ir.functions[*function as usize].params.len();
                format!(
                    "{}.{}({})",
                    class_simple(&owner),
                    name,
                    emit_args_with_defaults(ir, args, defaults, parameter_count, inst)
                )
            }
            Callee::ClassStaticDefault { owner, function } => {
                let name = format!("{}$default", emitted_callable_name(ir, *function));
                let owner = owner.render();
                format!(
                    "{}.{}({})",
                    class_simple(&owner),
                    name,
                    emit_args(ir, args, inst)
                )
            }
            Callee::LocalDefault(fid) => {
                let name = format!("{}$default", emitted_callable_name(ir, *fid));
                format!("{}({})", name, emit_args(ir, args, inst))
            }
            Callee::LocalWithDefaults {
                function, defaults, ..
            } => {
                let declaration = &ir.functions[*function as usize];
                format!(
                    "{}({})",
                    emitted_callable_name(ir, *function),
                    emit_args_with_defaults(ir, args, defaults, declaration.params.len(), inst,)
                )
            }
            // A resolved JVM static call has no JS equivalent — emit the receiver-first form by name.
            Callee::Static { name, .. } => {
                format!("{}({})", name, emit_args(ir, args, inst))
            }
            // A cross-file top-level function — by name (JS has a flat function namespace).
            Callee::GeneratedStatic { owner, name, .. } => {
                let owner = owner.render();
                format!(
                    "{}.{}({})",
                    class_simple(&owner),
                    name,
                    emit_args(ir, args, inst)
                )
            }
            Callee::CrossFile { name, .. } => {
                format!("{}({})", name, emit_args(ir, args, inst))
            }
            Callee::Module { name, .. } => {
                format!("{}({})", name, emit_args(ir, args, inst))
            }
            Callee::ModuleWithDefaults {
                name,
                params,
                defaults,
                ..
            } => {
                let args = emit_args_with_defaults(ir, args, defaults, params.len(), inst);
                match dispatch_receiver {
                    Some(receiver) => {
                        format!("{}.{}({})", emit_expr(ir, *receiver, inst), name, args)
                    }
                    None => format!("{}({})", name, args),
                }
            }
            // Only a target that runs the shared default-argument lowering builds this callee.
            Callee::ModuleDefaultEntry { .. } => unsupported_expression("ModuleDefaultEntry"),
            Callee::ModuleConstructorDefaultEntry { .. } => {
                unsupported_expression("ModuleConstructorDefaultEntry")
            }
            Callee::DependencySupportEntry { .. } => {
                unsupported_expression("DependencySupportEntry")
            }
            Callee::External { target, .. } => format!(
                "__krusty_external_{}({})",
                target.raw(),
                emit_args(ir, args, inst)
            ),
            // A resolved JVM instance call → `receiver.name(args)`.
            Callee::Virtual { name, .. } => {
                let recv = dispatch_receiver
                    .map(|r| emit_expr(ir, r, inst))
                    .unwrap_or_default();
                format!("{}.{}({})", recv, name, emit_args(ir, args, inst))
            }
            // Realized into `Callee::Special` by the JVM pass; JS has no super-dispatch
            // realization yet, so it renders the same direct call shape.
            Callee::Super { owner, name, .. } | Callee::Special { owner, name, .. } => {
                let receiver = dispatch_receiver
                    .map(|receiver| emit_expr(ir, receiver, inst))
                    .unwrap_or_else(|| "this".to_string());
                if inst && receiver == "this" {
                    format!("super.{}({})", name, emit_args(ir, args, inst))
                } else {
                    let owner = owner.render();
                    let args = emit_args(ir, args, inst);
                    let comma = if !args.is_empty() { ", " } else { "" };
                    format!(
                        "{}.prototype.{}.call({receiver}{comma}{args})",
                        class_simple(&owner),
                        name
                    )
                }
            }
            Callee::ValueClassAdapter { .. } => {
                unreachable!("a value-class adapter is built and realized by the JVM backend")
            }
            Callee::Intrinsic { operation, .. } => match operation {
                crate::ir::IrIntrinsic::Assert { mode } => {
                    if *mode == crate::types::AssertionMode::AlwaysDisabled {
                        "undefined".to_string()
                    } else {
                        let condition = emit_expr(ir, args[0], inst);
                        let message = args.get(1).map_or_else(
                            || "\"Assertion failed\"".to_string(),
                            |message| format!("String(({})())", emit_expr(ir, *message, inst)),
                        );
                        format!(
                            "(()=>{{if(!({condition}))throw new Error({message});return undefined;}})()"
                        )
                    }
                }
                crate::ir::IrIntrinsic::StringLength | crate::ir::IrIntrinsic::ArraySize => {
                    format!("{}.length", emit_expr(ir, dispatch_receiver.unwrap(), inst))
                }
                crate::ir::IrIntrinsic::EnumOrdinal => {
                    format!(
                        "{}.ordinal",
                        emit_expr(ir, dispatch_receiver.unwrap(), inst)
                    )
                }
                crate::ir::IrIntrinsic::EnumName => {
                    format!("{}.name", emit_expr(ir, dispatch_receiver.unwrap(), inst))
                }
                crate::ir::IrIntrinsic::StringGet | crate::ir::IrIntrinsic::ArrayGet { .. } => {
                    format!(
                        "{}[{}]",
                        emit_expr(ir, dispatch_receiver.unwrap(), inst),
                        emit_expr(ir, args[0], inst)
                    )
                }
                crate::ir::IrIntrinsic::ArraySet => format!(
                    "({}[{}] = {})",
                    emit_expr(ir, dispatch_receiver.unwrap(), inst),
                    emit_expr(ir, args[0], inst),
                    emit_expr(ir, args[1], inst)
                ),
                crate::ir::IrIntrinsic::PrimitiveArrayNew { element } => {
                    let n = emit_expr(ir, args[0], inst);
                    match *element {
                        Ty::Int => format!("new Int32Array({n})"),
                        Ty::Double => format!("new Float64Array({n})"),
                        Ty::Float => format!("new Float32Array({n})"),
                        Ty::Byte => format!("new Int8Array({n})"),
                        Ty::Short => format!("new Int16Array({n})"),
                        Ty::Char => format!("new Uint16Array({n})"),
                        Ty::Boolean => format!("new Array({n}).fill(false)"),
                        Ty::ULong => format!("new Array({n}).fill(0n)"),
                        _ => format!("new Array({n}).fill(0)"),
                    }
                }
                crate::ir::IrIntrinsic::NullableAnyToString { .. } => format!(
                    "String({})",
                    emit_expr(ir, dispatch_receiver.unwrap(), inst)
                ),
                crate::ir::IrIntrinsic::EnumValues { classifier } => {
                    let classifier = classifier
                        .non_null()
                        .obj_internal()
                        .map(|name| class_simple(&name.render()).to_string())
                        .unwrap_or_else(|| "undefined".to_string());
                    format!("{classifier}.values()")
                }
                crate::ir::IrIntrinsic::EnumEntries { classifier } => {
                    let classifier = classifier
                        .non_null()
                        .obj_internal()
                        .map(|name| class_simple(&name.render()).to_string())
                        .unwrap_or_else(|| "undefined".to_string());
                    format!("{classifier}.getEntries()")
                }
                crate::ir::IrIntrinsic::EnumValueOf { classifier } => {
                    let classifier = classifier
                        .non_null()
                        .obj_internal()
                        .map(|name| class_simple(&name.render()).to_string())
                        .unwrap_or_else(|| "undefined".to_string());
                    format!("{classifier}.valueOf({})", emit_expr(ir, args[0], inst))
                }
                crate::ir::IrIntrinsic::PrimitiveCompare { .. } => {
                    let left = emit_expr(ir, dispatch_receiver.unwrap(), inst);
                    let right = emit_expr(ir, args[0], inst);
                    format!(
                        "((a,b)=>Number.isNaN(a)?(Number.isNaN(b)?0:1):Number.isNaN(b)?-1:\
                         Object.is(a,b)?0:Object.is(a,-0)?-1:Object.is(b,-0)?1:a<b?-1:1)\
                         ({left},{right})"
                    )
                }
                crate::ir::IrIntrinsic::UnsignedCompare { operand } => {
                    let [left, right] = args.as_slice() else {
                        unreachable!("checked unsigned comparison has exactly two arguments");
                    };
                    let left = emit_expr(ir, *left, inst);
                    let right = emit_expr(ir, *right, inst);
                    match *operand {
                        Ty::UInt => format!(
                            "((a,b)=>{{a>>>=0;b>>>=0;return a<b?-1:a>b?1:0}})({left},{right})"
                        ),
                        Ty::ULong => format!(
                            "((a,b)=>{{a=BigInt.asUintN(64,BigInt(a));b=BigInt.asUintN(64,BigInt(b));\
                             return a<b?-1:a>b?1:0}})({left},{right})"
                        ),
                        _ => unreachable!("checked unsigned comparison has an unsigned carrier"),
                    }
                }
                // Coroutine CPS realization is target-specific and is not yet part of the JS
                // backend. Keep the semantic operation explicit instead of invoking the stdlib's
                // private throwing accessor.
                crate::ir::IrIntrinsic::CoroutineContext => "undefined".to_string(),
                // Runtime type descriptions are not yet part of the JS backend either; the JVM
                // realizes this operation at its own external-call boundary.
                crate::ir::IrIntrinsic::TypeOf { .. } => "undefined".to_string(),
                crate::ir::IrIntrinsic::UnsignedToString { source } => {
                    let value = emit_expr(ir, dispatch_receiver.unwrap(), inst);
                    match *source {
                        Ty::UByte => format!("String(({value}) & 255)"),
                        Ty::UShort => format!("String(({value}) & 65535)"),
                        Ty::UInt => format!("String(({value}) >>> 0)"),
                        Ty::ULong => format!("String(BigInt.asUintN(64, BigInt({value})))"),
                        _ => format!("String({value})"),
                    }
                }
                crate::ir::IrIntrinsic::GeneratedPropertyEquals { .. } => format!(
                    "Object.is({}, {})",
                    emit_expr(ir, args[0], inst),
                    emit_expr(ir, args[1], inst)
                ),
                // JavaScript `===` is IEEE equality on numbers and identity on `null`.
                crate::ir::IrIntrinsic::Ieee754Equals { .. } => format!(
                    "({} === {})",
                    emit_expr(ir, args[0], inst),
                    emit_expr(ir, args[1], inst)
                ),
                crate::ir::IrIntrinsic::GeneratedPropertyHash { .. } => format!(
                    "(String({}).split('').reduce((h,c)=>((h*31+c.charCodeAt(0))|0),0))",
                    emit_expr(ir, args[0], inst)
                ),
                crate::ir::IrIntrinsic::GeneratedPropertyArrayToString { .. } => {
                    format!("String([{}])", emit_expr(ir, args[0], inst))
                }
            },
        },
        IrExpr::TypeOp {
            op,
            arg,
            type_operand,
            ..
        } => {
            let a = emit_expr(ir, *arg, inst);
            let source_type = ir.checked_type(*arg);
            match op {
                IrTypeOp::InstanceOf => js_instanceof(&a, type_operand),
                IrTypeOp::NotInstanceOf => format!("(!{})", js_instanceof(&a, type_operand)),
                IrTypeOp::ImplicitCoercion if js_uses_ulong_carrier(type_operand) => {
                    if type_operand.is_nullable() {
                        format!(
                            "((value)=>value===null?null:{})({a})",
                            js_ulong_value("value")
                        )
                    } else {
                        js_ulong_value(&a)
                    }
                }
                IrTypeOp::ImplicitCoercion => source_type
                    .filter(js_uses_ulong_carrier)
                    .and_then(|source| js_ulong_scalar_coercion(&a, source, *type_operand))
                    .unwrap_or(a),
                // JS is untyped — a cast is the value itself.
                _ => a,
            }
        }
        IrExpr::When { branches, .. } => {
            let mut s = String::new();
            let mut closes = 0;
            let mut tail = "undefined".to_string();
            for (cond, body) in branches {
                match cond {
                    Some(c) => {
                        s.push_str(&format!(
                            "({} ? {} : ",
                            emit_expr(ir, *c, inst),
                            emit_expr(ir, *body, inst)
                        ));
                        closes += 1;
                    }
                    None => tail = emit_expr(ir, *body, inst),
                }
            }
            s.push_str(&tail);
            for _ in 0..closes {
                s.push(')');
            }
            s
        }
        // Kotlin block expressions may introduce checked temporaries before yielding their final
        // value. JavaScript has no block-expression syntax, so realize the same evaluation order in
        // an immediately invoked closure. This is a representation choice over already-lowered IR;
        // no source construct or semantic lookup is recovered here.
        IrExpr::Block { stmts, value } => {
            let mut body = String::from("(() => {\n");
            for &statement in stmts {
                emit_stmt(ir, statement, 1, inst, &mut body);
            }
            indent(1, &mut body);
            match value {
                Some(value) => {
                    body.push_str("return ");
                    body.push_str(&emit_expr(ir, *value, inst));
                    body.push_str(";\n");
                }
                None => body.push_str("return undefined;\n"),
            }
            body.push_str("})()");
            body
        }
        // Assignments are valid JS *expressions* (`x = e`), not only statements. They appear in an
        // expression position most importantly as a `for`-loop update (`for (; cond; i = i + 1)`),
        // where rendering them as `undefined` would drop the increment and spin forever.
        IrExpr::SetValue { var, value } => {
            format!(
                "({} = {})",
                val_name(*var, inst),
                emit_expr(ir, *value, inst)
            )
        }
        IrExpr::SetField {
            receiver,
            class,
            index,
            value,
        } => {
            let name = &ir.classes[*class as usize].fields[*index as usize].name;
            format!(
                "({}.{} = {})",
                emit_expr(ir, *receiver, inst),
                name,
                emit_expr(ir, *value, inst)
            )
        }
        IrExpr::PropertyWrite {
            receiver,
            owner,
            name,
            value,
            ..
        } => {
            let receiver = receiver.map_or_else(
                || class_simple(&owner.render()).to_string(),
                |receiver| emit_expr(ir, receiver, inst),
            );
            let value = emit_expr(ir, *value, inst);
            // As for reads, a source-written setter body is a real method in the common IR and must run.
            // A plain/default property has no such method and maps naturally to a JS field assignment.
            match declared_property_accessor(ir, *owner, name, true) {
                Some(accessor) => format!("{receiver}.{}({value})", accessor.name),
                None => format!("({receiver}.{name} = {value})"),
            }
        }
        IrExpr::SetStatic { index, value } => {
            format!(
                "({} = {})",
                ir.statics[*index as usize].name,
                emit_expr(ir, *value, inst)
            )
        }
        // A `vararg` argument pack is a JS array literal; a spread entry contributes its elements
        // rather than itself, which is exactly JS's own `...` spread. (The JVM backend needs the
        // platform `SpreadBuilder` for the same node; JS has the operation natively.)
        IrExpr::Vararg {
            elements, spreads, ..
        } => {
            let items: Vec<String> = elements
                .iter()
                .enumerate()
                .map(|(index, &element)| {
                    let value = emit_expr(ir, element, inst);
                    if spreads.get(index).copied().unwrap_or(false) {
                        format!("...{value}")
                    } else {
                        value
                    }
                })
                .collect();
            format!("[{}]", items.join(", "))
        }
        // A non-capturing lambda is the function that holds its body. A specialized copy keeps
        // that function's source name in common IR; the physical name is the one every reference
        // and the declaration share. Captures are still a closure the JS subset does not build.
        IrExpr::Lambda {
            impl_fn, captures, ..
        } => {
            if captures.is_empty() {
                emitted_callable_name(ir, *impl_fn)
            } else {
                unsupported_expression("Lambda")
            }
        }
        // `f(args)` where `f` is a function value. The callee is already a lowered expression;
        // calling it is the JavaScript realization of `FunctionN.invoke`.
        IrExpr::InvokeFunction { func, args, .. } => {
            format!(
                "({})({})",
                emit_expr(ir, *func, inst),
                emit_args(ir, args, inst)
            )
        }
        // The JS backend covers a subset of the IR. A node it cannot represent must NOT masquerade as a
        // value: `undefined` silently compiles a wrong program (a property read read back as `undefined`
        // instead of the value, with no error anywhere). JS has no compile step of its own, so the honest
        // realization is a throw at the point of use.
        other => unsupported_expression(&expr_kind(other)),
    }
}

fn unsupported_expression(kind: &str) -> String {
    format!("(() => {{ throw new Error(\"krusty: JS backend cannot emit {kind}\"); }})()")
}

/// The source-written accessor body for a property declared in this IR file. Default accessors are
/// intentionally absent: they are target realization, so JS uses its native field operation for them.
fn declared_property_accessor<'a>(
    ir: &'a IrFile,
    owner: crate::types::TypeName,
    name: &str,
    setter: bool,
) -> Option<&'a crate::ir::IrFunction> {
    let class = ir.classes.iter().find(|class| class.fq_name == owner)?;
    let property = class
        .properties
        .iter()
        .find(|property| property.name == name)?;
    let function = if setter {
        property.setter
    } else {
        property.getter
    }?;
    ir.functions.get(function as usize)
}

/// Variant name of an IR node, for the unsupported-node message.
fn expr_kind(e: &IrExpr) -> String {
    format!("{e:?}")
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect()
}

fn js_op(op: IrBinOp) -> &'static str {
    match op {
        IrBinOp::Add => "+",
        IrBinOp::Sub => "-",
        IrBinOp::Mul => "*",
        IrBinOp::Div => "/",
        IrBinOp::Rem => "%",
        IrBinOp::Lt => "<",
        IrBinOp::Le => "<=",
        IrBinOp::Gt => ">",
        IrBinOp::Ge => ">=",
        IrBinOp::Eq => "===",
        IrBinOp::Ne => "!==",
        IrBinOp::RefEq => "===",
        IrBinOp::RefNe => "!==",
        IrBinOp::And => "&&",
        IrBinOp::Or => "||",
        IrBinOp::BitAnd => "&",
        IrBinOp::BitOr => "|",
        IrBinOp::BitXor => "^",
        IrBinOp::Shl => "<<",
        IrBinOp::Shr => ">>",
        IrBinOp::Ushr => ">>>",
    }
}

/// JavaScript's exact carrier for Kotlin `ULong`. All producers and consumers cross this one
/// boundary so a converted value cannot become a `Number` beside a literal `BigInt`.
fn js_uses_ulong_carrier(ty: &Ty) -> bool {
    ty.canonical_semantic().non_null() == Ty::ULong
}

fn js_ulong_value(value: &str) -> String {
    format!("BigInt.asUintN(64, BigInt({value}))")
}

fn js_ulong_equality_operand(value: &str, ty: Ty) -> String {
    if ty.canonical_semantic().admits_null() {
        format!(
            "((value) => value === null ? null : {})({value})",
            js_ulong_value("value")
        )
    } else {
        js_ulong_value(value)
    }
}

fn js_ulong_equality_operand_if_needed(value: &str, ty: Option<Ty>) -> String {
    match ty.filter(js_uses_ulong_carrier) {
        Some(ty) => js_ulong_equality_operand(value, ty),
        None => value.to_string(),
    }
}

fn js_ulong_scalar_coercion(value: &str, source: Ty, target: Ty) -> Option<String> {
    let converted = js_ulong_scalar_value(value, target)?;
    if source.canonical_semantic().admits_null() {
        let converted = js_ulong_scalar_value("value", target)?;
        Some(format!(
            "((value) => value === null ? null : {converted})({value})"
        ))
    } else {
        Some(converted)
    }
}

fn js_ulong_scalar_value(value: &str, target: Ty) -> Option<String> {
    Some(match target.canonical_semantic().non_null() {
        Ty::Byte => format!("Number(BigInt.asIntN(8, BigInt({value})))"),
        Ty::Short => format!("Number(BigInt.asIntN(16, BigInt({value})))"),
        Ty::Int => format!("Number(BigInt.asIntN(32, BigInt({value})))"),
        Ty::Long => format!("Number(BigInt.asIntN(64, BigInt({value})))"),
        Ty::UByte => format!("Number(BigInt.asUintN(8, BigInt({value})))"),
        Ty::UShort => format!("Number(BigInt.asUintN(16, BigInt({value})))"),
        Ty::Char => format!("String.fromCharCode(Number(BigInt.asUintN(16, BigInt({value}))))"),
        Ty::UInt => format!("Number(BigInt.asUintN(32, BigInt({value})))"),
        Ty::Float => format!("Math.fround(Number({}))", js_ulong_value(value)),
        Ty::Double => format!("Number({})", js_ulong_value(value)),
        _ => return None,
    })
}

fn emit_ulong_binary(op: IrBinOp, left: &str, right: &str) -> String {
    let left = js_ulong_value(left);
    let right = if matches!(op, IrBinOp::Shl | IrBinOp::Shr | IrBinOp::Ushr) {
        // Kotlin masks a 64-bit shift count to its low six bits, including negative counts.
        // BigInt shifts do not mask their count, so preserve the language operation explicitly.
        format!("(BigInt({right}) & 63n)")
    } else {
        js_ulong_value(right)
    };
    // A normalized `ULong` is non-negative, so BigInt's signed shift is the unsigned shift Kotlin
    // selected. JavaScript deliberately has no BigInt `>>>` operator.
    let operator = if op == IrBinOp::Ushr { ">>" } else { js_op(op) };
    let value = format!("({left} {operator} {right})");
    if op.yields_boolean() {
        value
    } else {
        js_ulong_value(&value)
    }
}

/// A JS string literal for a Kotlin string value. A JS string is also a UTF-16 code-unit sequence,
/// so an unpaired surrogate is written as `\uXXXX` and survives verbatim.
fn js_string(s: &KtString) -> String {
    let mut out = String::from("\"");
    for unit in s.units() {
        match char::from_u32(unit as u32) {
            Some('"') => out.push_str("\\\""),
            Some('\\') => out.push_str("\\\\"),
            Some('\n') => out.push_str("\\n"),
            Some(c) => out.push(c),
            None => out.push_str(&format!("\\u{unit:04X}")),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{IrClass, IrFunction, IrIntrinsic};

    fn blank_class(name: &str) -> IrClass {
        IrClass {
            declaration_context: None,
            fq_name: name.into(),
            declaration_name: None,
            is_source_declared: true,
            is_compiler_generated: false,
            ownership: crate::ir::ClassOwnership::ThisUnit,
            is_anonymous_object: false,
            site_name: None,
            enclosure: None,
            is_inner_class: false,
            is_local_class: false,
            is_value: false,
            is_full_value: false,
            is_data: false,
            is_script: false,
            decl_line: 0,
            decl_start_line: 0,
            decl_end_line: 0,
            primary_ctor_lines: crate::ir::IrPrimaryCtorLines::default(),
            type_param_bounds: Vec::new(),
            type_params: Vec::new(),
            captured_type_params: Vec::new(),
            supertypes: Vec::new(),
            interfaces_before_superclass: 0,
            properties: Vec::new(),
            fields: Vec::new(),
            field_annotations: Vec::new(),
            property_annotations: Vec::new(),
            ctor_param_count: 0,
            constructor_prefix_count: 0,
            ctor_args: Vec::new(),
            ctor_param_annotations: Vec::new(),
            init_body: None,
            pre_super_param_fields: Vec::new(),
            explicit_param_stores: false,
            methods: Vec::new(),
            installed_interface_overrides: Vec::new(),
            is_interface: false,
            is_fun_interface: false,
            is_annotation: false,
            annotation_impl_of: None,
            annotation_impl_is_member: false,
            is_sealed: false,
            sealed_subclasses: Default::default(),
            is_abstract: false,
            has_unimplemented_abstract_members: false,
            is_open: true,
            superclass: "Base".into(),
            super_arg_prelude: Vec::new(),
            super_args: Vec::new(),
            super_ctor_params: Vec::new(),
            super_ctor: crate::ir::IrConstructorTarget::UNRESTRICTED_PRIMARY,
            is_enum: false,
            enum_entries: Vec::new(),
            is_enum_entry: false,
            prop_ref: None,
            func_ref: None,
            lambda: None,
            sam_wrapper: None,
            bridges: Vec::new(),
            interfaces: Default::default(),
            is_object: false,
            is_companion: false,
            companion_class: None,
            activation: Default::default(),
            published_nested_classifiers: Vec::new(),
            secondary_ctors: Vec::new(),
            has_primary_ctor: true,
            applied_annotations: crate::ir::DeclarationAnnotations::default(),
            primary_ctor_annotations: crate::ir::DeclarationAnnotations::default(),
            annotation_retention: None,
        }
    }

    #[test]
    fn class_static_call_preserves_owner_and_is_not_emitted_globally() {
        let mut ir = IrFile::default();
        let receiver = ir.add_expr(IrExpr::GetValue(0));
        let special = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Special {
                owner: "Base".into(),
                name: "value".to_string(),
                descriptor: "()I".to_string(),
                interface: false,
                source_member: None,
                source: None,
            }),
            dispatch_receiver: Some(receiver),
            args: Vec::new(),
        });
        let ret = ir.add_expr(IrExpr::Return(Some(special)));
        let bridge_body = ir.add_expr(IrExpr::Block {
            stmts: vec![ret],
            value: None,
        });
        let bridge = ir.add_fun(IrFunction {
            name: "access$super".to_string(),
            params: vec![Ty::obj("Outer")],
            ret: Ty::Int,
            body: Some(bridge_body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        let mut outer = blank_class("Outer");
        outer.methods.push(bridge);
        ir.add_class(outer);

        let argument = ir.add_expr(IrExpr::Const(IrConst::Null));
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::ClassStatic {
                owner: "Outer".into(),
                function: bridge,
            }),
            dispatch_receiver: None,
            args: vec![argument],
        });
        let caller_ret = ir.add_expr(IrExpr::Return(Some(call)));
        let caller_body = ir.add_expr(IrExpr::Block {
            stmts: vec![caller_ret],
            value: None,
        });
        ir.add_fun(IrFunction {
            name: "box".to_string(),
            params: Vec::new(),
            ret: Ty::Int,
            body: Some(caller_body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });

        let js = emit_file(&ir);
        assert!(js.contains("static access$super(v0)"), "{js}");
        assert!(js.contains("Outer.access$super(null)"), "{js}");
        assert!(js.contains("Base.prototype.value.call(v0)"), "{js}");
        assert!(!js.contains("function access$super"), "{js}");
    }

    #[test]
    fn a_specialized_copy_is_not_declared_under_the_source_name() {
        use crate::ir::{Callee, IrExpr, IrSpecializedFunction};

        let mut ir = IrFile::default();
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![],
            value: None,
        });
        let source = ir.add_fun(IrFunction {
            name: "check".to_string(),
            params: vec![],
            ret: Ty::Unit,
            body: Some(body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![],
        });
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::local(0)),
            dispatch_receiver: None,
            args: vec![],
        });
        let copy_body = ir.add_expr(IrExpr::Block {
            stmts: vec![call],
            value: None,
        });
        let copy = ir.add_fun(IrFunction {
            name: "check".to_string(),
            params: vec![],
            ret: Ty::Unit,
            body: Some(copy_body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![],
        });
        if let IrExpr::Call { callee, .. } = &mut ir.exprs[call as usize] {
            **callee = Callee::local(copy);
        }
        ir.facts_mut(source).source_name = Some("box".to_string());
        ir.specialized_functions.insert(
            copy,
            IrSpecializedFunction {
                source,
                caller_declaration: crate::fir::DeclarationId::from_raw(3),
                caller: Some(crate::ir::IrEnclosure::Function(source)),
                caller_is_default: false,
                caller_source_name: "box".to_string(),
                inline_callee: crate::ir::IrInlineCallee::Module(crate::fir::CallableId::from_raw(
                    5,
                )),
                inline_callee_source_name: "defineFunc".to_string(),
                inline_callee_default_entry: false,
                parent: None,
                consumed_inline_capture: false,
            },
        );
        let js = emit_file(&ir);
        assert_eq!(
            js,
            "function check() {\n}\nfunction check$box$1() {\n  check$box$1();\n}\n"
        );
    }

    #[test]
    fn an_inline_frame_marker_is_not_a_javascript_value() {
        let mut ir = IrFile::default();
        let marker = ir.add_expr(IrExpr::InlineFrameMarker);
        ir.value_names.insert(marker, "twice".into());
        let mut out = String::new();
        emit_stmt(&ir, marker, 0, false, &mut out);
        assert_eq!(out, "");
    }

    #[test]
    fn unsigned_comparison_uses_value_order_for_both_carriers() {
        let mut ir = IrFile::default();
        let uint_left = ir.add_expr(IrExpr::Const(IrConst::UInt(0x8000_0000)));
        let uint_right = ir.add_expr(IrExpr::Const(IrConst::UInt(0x7fff_ffff)));
        let uint = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Intrinsic {
                operation: IrIntrinsic::UnsignedCompare { operand: Ty::UInt },
                ret: Ty::Int,
            }),
            dispatch_receiver: None,
            args: vec![uint_left, uint_right],
        });
        let ulong_left = ir.add_expr(IrExpr::Const(IrConst::ULong(0x8000_0000_0000_0000)));
        let ulong_right = ir.add_expr(IrExpr::Const(IrConst::ULong(0x7fff_ffff_ffff_ffff)));
        let ulong = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Intrinsic {
                operation: IrIntrinsic::UnsignedCompare { operand: Ty::ULong },
                ret: Ty::Int,
            }),
            dispatch_receiver: None,
            args: vec![ulong_left, ulong_right],
        });
        let uint = emit_expr(&ir, uint, false);
        let ulong = emit_expr(&ir, ulong, false);

        assert!(uint.contains("a>>>=0;b>>>=0"), "{uint}");
        assert!(ulong.contains("BigInt.asUintN(64"), "{ulong}");
    }
}
