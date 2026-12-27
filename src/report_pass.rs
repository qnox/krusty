//! Report-only pass: counts facts over the checked IR and appends them as TSV rows. It changes no output.
//! Active only with `KRUSTY_REPORT_PASS=<file>`; it reads the IR and changes no output.
use crate::backend::CheckedBackendCallables;
use crate::fx_hash::{HashMap, HashSet};
use crate::ir::{Callee, ExprId, IrBinOp, IrExpr, IrFile, IrTypeOp};
use std::io::Write;

struct Walk<'a> {
    ir: &'a IrFile,
    callables: &'a CheckedBackendCallables,
    parent: HashMap<ExprId, ExprId>,
    reads: HashMap<u32, Vec<ExprId>>,
    cells: HashSet<u32>,
}

fn key_of(w: &Walk, callee: &Callee) -> String {
    if let Some(function) = callee.source_function() {
        return format!("S{function}");
    }
    match callee {
        Callee::External { target, .. } => match w.callables.callable(*target) {
            Some(fact) => format!("{}.{}", fact.physical_owner.render(), fact.name),
            None => "ext?".to_string(),
        },
        Callee::Virtual {
            owner,
            name,
            params: Some((params, _)),
            ..
        } => format!("V:{}.{}/{}", owner.render(), name, params.len()),
        Callee::Static { owner, name, .. }
        | Callee::Virtual { owner, name, .. }
        | Callee::Special { owner, name, .. }
        | Callee::Super { owner, name, .. } => format!("{}.{}", owner.render(), name),
        Callee::CrossFile { facade, name, .. } => format!("{}.{}", facade.render(), name),
        Callee::Module { name, params, .. } | Callee::ModuleWithDefaults { name, params, .. } => {
            format!("M:{name}/{}", params.len())
        }
        Callee::Intrinsic { operation, .. } => {
            let text = format!("{operation:?}");
            format!(
                "intrinsic.{}",
                text.split(|c: char| !c.is_alphanumeric())
                    .next()
                    .unwrap_or("")
            )
        }
        _ => "other".to_string(),
    }
}

impl<'a> Walk<'a> {
    fn new(ir: &'a IrFile, callables: &'a CheckedBackendCallables, root: ExprId) -> Self {
        let mut walk = Walk {
            ir,
            callables,
            parent: HashMap::default(),
            reads: HashMap::default(),
            cells: HashSet::default(),
        };
        let mut stack = vec![root];
        let mut seen = HashSet::default();
        while let Some(node) = stack.pop() {
            if !seen.insert(node) {
                continue;
            }
            if let IrExpr::GetValue(index) = &ir.exprs[node as usize] {
                walk.reads.entry(*index).or_default().push(node);
            }
            if let IrExpr::Variable {
                index,
                init: Some(init),
                ..
            } = &ir.exprs[node as usize]
            {
                if matches!(ir.exprs[*init as usize], IrExpr::RefNew { .. }) {
                    walk.cells.insert(*index);
                }
            }
            crate::ir::for_each_child(&ir.exprs, node, &mut |child| {
                walk.parent.insert(child, node);
                stack.push(child);
            });
        }
        walk
    }

    /// Whether the call `expr` is an inline call: its lambda arguments are spliced, never allocated.
    fn call_is_inline(&self, expr: ExprId) -> bool {
        if self.ir.inline_call_sites.contains(&expr) {
            return true;
        }
        match &self.ir.exprs[expr as usize] {
            IrExpr::Call { callee, .. } => {
                if let Some(function) = callee.source_function() {
                    return self.ir.inline_fns.contains(&function);
                }
                match &**callee {
                    Callee::External { target, .. } => self
                        .callables
                        .callable(*target)
                        .is_some_and(|fact| fact.inline != crate::libraries::InlineKind::None),
                    Callee::Static { inline, .. } => *inline != crate::libraries::InlineKind::None,
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// What happens to the value of `node`: tokens, deduplicated by the caller.
    fn uses(&self, node: ExprId, depth: u32, seen: &mut HashSet<u32>, out: &mut Vec<String>) {
        if depth > 48 {
            out.push("deep".into());
            return;
        }
        let Some(&parent) = self.parent.get(&node) else {
            out.push("root".into());
            return;
        };
        let exprs = &self.ir.exprs;
        let up = |out: &mut Vec<String>, seen: &mut HashSet<u32>| {
            self.uses(parent, depth + 1, seen, out)
        };
        match &exprs[parent as usize] {
            IrExpr::Variable { index, .. } | IrExpr::SetValue { var: index, .. } => {
                if seen.insert(*index) {
                    if let Some(reads) = self.reads.get(index) {
                        for read in reads.clone() {
                            self.uses(read, depth + 1, seen, out);
                        }
                    }
                }
            }
            IrExpr::Block { value, .. } => {
                if *value == Some(node) {
                    up(out, seen)
                }
            }
            IrExpr::When { branches, .. } => {
                if branches.iter().any(|(_, r)| *r == node) {
                    up(out, seen)
                }
            }
            IrExpr::TypeOp { op, .. } => match op {
                IrTypeOp::InstanceOf | IrTypeOp::NotInstanceOf => out.push("read".into()),
                _ => up(out, seen),
            },
            IrExpr::NotNullAssert { .. }
            | IrExpr::BottomValue { .. }
            | IrExpr::Try { .. }
            | IrExpr::LateinitCheck { .. } => up(out, seen),
            IrExpr::GetField { .. } | IrExpr::LateinitInitialized { .. } => out.push("read".into()),
            IrExpr::SetField { receiver, .. } => {
                out.push(if *receiver == node { "write" } else { "store" }.into())
            }
            IrExpr::SetStatic { .. } | IrExpr::RefSet { .. } | IrExpr::RefNew { .. } => {
                out.push("store".into())
            }
            IrExpr::Return(_) | IrExpr::SetFrameResult { .. } => out.push("ret".into()),
            IrExpr::New { internal, args, .. } => {
                let pos = args.iter().position(|a| *a == node).unwrap_or(99);
                out.push(format!("new:{}:{pos}", internal.render()));
            }
            IrExpr::Vararg { .. } | IrExpr::NewArray { .. } => out.push("store".into()),
            IrExpr::Call {
                callee,
                dispatch_receiver,
                args,
            } => {
                let key = key_of(self, callee);
                if *dispatch_receiver == Some(node) {
                    out.push(format!("recv:{key}"));
                } else {
                    let pos = args.iter().position(|a| *a == node).unwrap_or(99);
                    out.push(format!("arg:{key}:{pos}"));
                }
            }
            IrExpr::MethodCall {
                receiver,
                class,
                index,
                args,
                ..
            } => {
                let function = self.ir.classes[*class as usize]
                    .methods
                    .get(*index as usize);
                let key = function
                    .map(|f| format!("S{f}"))
                    .unwrap_or("method?".into());
                if *receiver == node {
                    out.push(format!("recv:{key}"));
                } else {
                    let pos = args.iter().position(|a| *a == Some(node)).unwrap_or(99);
                    out.push(format!("arg:{key}:{pos}"));
                }
            }
            IrExpr::InvokeFunction { func, .. } => out.push(
                if *func == node {
                    "recv:invoke"
                } else {
                    "arg:invoke"
                }
                .into(),
            ),
            IrExpr::PropertyRead { .. } => out.push("read".into()),
            IrExpr::PropertyWrite {
                receiver, value, ..
            } => out.push(
                if *value == node && *receiver != Some(node) {
                    "store"
                } else {
                    "write"
                }
                .into(),
            ),
            IrExpr::Lambda { inline_body, .. } => out.push(
                if inline_body.is_some() {
                    "inlinecap"
                } else {
                    "cap"
                }
                .into(),
            ),
            IrExpr::Equality { .. } | IrExpr::StringConcat(..) => out.push("read".into()),
            IrExpr::PrimitiveBinOp { op, .. } => out.push(
                if matches!(op, IrBinOp::RefEq | IrBinOp::RefNe) {
                    "identity"
                } else {
                    "read"
                }
                .into(),
            ),
            IrExpr::Throw { .. } => out.push("throw".into()),
            IrExpr::While { .. } | IrExpr::EnumSwitchOrdinal { .. } => out.push("read".into()),
            IrExpr::Checked(operation) => {
                use crate::ir::IrCheckedOperation as Op;
                match &**operation {
                    Op::Call {
                        dispatch_receiver,
                        extension_receiver,
                        target,
                        ..
                    } => {
                        let key = match self.ir.checked_callable_functions.get(target) {
                            Some(f) => format!("S{f}"),
                            None => "checked".to_string(),
                        };
                        if *dispatch_receiver == Some(node) || *extension_receiver == Some(node) {
                            out.push(format!("recv:{key}"))
                        } else {
                            out.push(format!("arg:{key}:0"))
                        }
                    }
                    Op::PropertyRead { .. }
                    | Op::ExternalPropertyRead { .. }
                    | Op::LateinitFieldRead { .. }
                    | Op::BackingFieldRead { .. } => out.push("read".into()),
                    Op::PropertyWrite {
                        value,
                        dispatch_receiver,
                        ..
                    } => out.push(
                        if *dispatch_receiver == Some(node) || *value != node {
                            "write"
                        } else {
                            "store"
                        }
                        .into(),
                    ),
                    Op::BackingFieldWrite { value, .. } => {
                        out.push(if *value == node { "store" } else { "write" }.into())
                    }
                    _ => out.push("other".into()),
                }
            }
            _ => out.push("other".into()),
        }
    }

    fn tokens(&self, node: ExprId) -> String {
        let mut out = Vec::new();
        self.uses(node, 0, &mut HashSet::default(), &mut out);
        out.sort();
        out.dedup();
        out.join(",")
    }
}

pub(crate) fn record(
    ir: &mut IrFile,
    callables: &CheckedBackendCallables,
    module: &str,
    file: &str,
) {
    let Some(path) = std::env::var_os("KRUSTY_REPORT_PASS") else {
        return;
    };
    // The shared escape facts, computed here only because the report asked for them.
    ir.compute_function_flows();
    let ir = &*ir;
    let mut lines = String::new();
    let mut put = |kind: &str, fields: &[&dyn std::fmt::Display]| {
        lines.push_str(module);
        lines.push('\t');
        lines.push_str(file);
        lines.push('\t');
        lines.push_str(kind);
        for field in fields {
            lines.push('\t');
            lines.push_str(&field.to_string().replace(['\t', '\n'], " "));
        }
        lines.push('\n');
    };
    // Classes: shape, mutability, data, lateinit.
    for class in &ir.classes {
        let name = class.fq_name.render();
        let nvar = class.properties.iter().filter(|p| p.is_var).count();
        put(
            "CLASS",
            &[
                &name,
                &class.is_data,
                &class.is_value,
                &class.is_interface,
                &class.is_anonymous_object,
                &class.is_local_class,
                &class.properties.len(),
                &nvar,
            ],
        );
        if class.is_data {
            for property in &class.properties {
                put(
                    "DATAPROP",
                    &[&name, &property.name, &property.is_var, &property.ty.name()],
                );
            }
        }
        for field in &class.fields {
            if field.is_lateinit() {
                put("LATEINIT", &[&name, &field.name, &field.ty.name()]);
            }
        }
    }
    for item in &ir.statics {
        put(
            "STATIC",
            &[
                &item.name,
                &item.is_var,
                &item.is_const,
                &item.is_lateinit,
                &item.ty.name(),
            ],
        );
    }
    // Bodies: functions of the file, class initializers and secondary constructors.
    let mut bodies: Vec<(String, ExprId, Option<usize>, bool)> = Vec::new();
    for (index, function) in ir.functions.iter().enumerate() {
        if let Some(body) = function.body {
            let this = function.dispatch_receiver.is_some();
            let owner = function
                .dispatch_receiver
                .map(|owner| owner.render())
                .unwrap_or_default();
            bodies.push((
                format!(
                    "F{index}:{owner}.{}/{}",
                    function.name,
                    function.params.len()
                ),
                body,
                Some(index),
                this,
            ));
        }
    }
    for class in &ir.classes {
        if let Some(body) = class.init_body {
            bodies.push((format!("C:{}", class.fq_name.render()), body, None, true));
        }
    }
    for (label, root, function_index, has_this) in &bodies {
        let w = Walk::new(ir, callables, *root);
        // Reference parameters.
        if let Some(index) = function_index {
            let function = &ir.functions[*index];
            let base = if *has_this { 1 } else { 0 };
            for (position, ty) in function.params.iter().enumerate() {
                if !ty.is_reference() {
                    continue;
                }
                let value = (base + position) as u32;
                let mut out = Vec::new();
                let mut seen = HashSet::default();
                seen.insert(value);
                for read in w.reads.get(&value).cloned().unwrap_or_default() {
                    w.uses(read, 0, &mut seen, &mut out);
                }
                out.sort();
                out.dedup();
                put("PARAM", &[label, &position, &ty.name(), &out.join(",")]);
                if let Some(flow) = ir.function_flow(*index as crate::ir::FunId) {
                    if let Some(param) = flow.params.get(base + position) {
                        put(
                            "FLOW",
                            &[
                                label,
                                &position,
                                &format!("{:?}", param.escape),
                                &param.written,
                                &param.read,
                            ],
                        );
                    }
                }
            }
        }
        // Nodes.
        let mut stack = vec![*root];
        let mut seen = HashSet::default();
        let mut calls: HashMap<String, u32> = HashMap::default();
        let mut refnew = 0u32;
        while let Some(node) = stack.pop() {
            if !seen.insert(node) {
                continue;
            }
            crate::ir::for_each_child(&ir.exprs, node, &mut |c| stack.push(c));
            match &ir.exprs[node as usize] {
                IrExpr::Lambda {
                    captures,
                    inline_body,
                    ..
                } => {
                    let ncap = captures.len();
                    let nvar = captures
                        .iter()
                        .filter(|c| matches!(&ir.exprs[**c as usize], IrExpr::GetValue(i) if w.cells.contains(i)))
                        .count();
                    let _ = inline_body;
                    let inlined = w
                        .parent
                        .get(&node)
                        .is_some_and(|parent| w.call_is_inline(*parent));
                    put("LAMBDA", &[label, &inlined, &ncap, &nvar, &w.tokens(node)]);
                }
                IrExpr::New { internal, args, .. } => {
                    let nvar = args
                        .iter()
                        .filter(|c| matches!(&ir.exprs[**c as usize], IrExpr::GetValue(i) if w.cells.contains(i)))
                        .count();
                    if nvar > 0 {
                        put(
                            "NEWCAPVAR",
                            &[label, &internal.render(), &nvar, &w.tokens(node)],
                        );
                    }
                }
                IrExpr::RefNew { elem, .. } => {
                    refnew += 1;
                    let _ = elem;
                }
                IrExpr::TypeOp {
                    op,
                    arg,
                    type_operand,
                    erased,
                    same_erased_upper_bound,
                    ..
                } if matches!(
                    op,
                    IrTypeOp::Cast | IrTypeOp::CastNonNull | IrTypeOp::SafeCast
                ) =>
                {
                    let source = ir.logical_type(*arg).map(|t| t.name()).unwrap_or_default();
                    put(
                        "CAST",
                        &[
                            label,
                            &format!("{op:?}"),
                            &source,
                            &type_operand.name(),
                            &format!("{type_operand:?}")
                                .chars()
                                .take(160)
                                .collect::<String>(),
                            &erased.is_some(),
                            same_erased_upper_bound,
                        ],
                    );
                }
                IrExpr::PrimitiveBinOp { op, lhs, .. }
                    if matches!(op, IrBinOp::RefEq | IrBinOp::RefNe) =>
                {
                    let ty = ir.logical_type(*lhs).map(|t| t.name()).unwrap_or_default();
                    put("IDENT", &[label, &ty]);
                }
                IrExpr::LateinitCheck { .. } => {
                    *calls.entry("<lateinit-check>".into()).or_default() += 1
                }
                IrExpr::Call { callee, .. } => {
                    let key = key_of(&w, callee);
                    *calls.entry(key).or_default() += 1;
                }
                _ => {}
            }
        }
        if refnew > 0 {
            put("REFNEW", &[label, &refnew]);
        }
        for (key, count) in calls {
            put("CALL", &[label, &key, &count]);
        }
        // `this` leaks from a class initializer.
        if label.starts_with("C:") && *has_this {
            if let Some(reads) = w.reads.get(&0) {
                for read in reads {
                    let tokens = w.tokens(*read);
                    if tokens != "read" && tokens != "write" {
                        put("CTORTHIS", &[label, &tokens]);
                    }
                }
            }
        }
    }
    if let Ok(mut out) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = out.write_all(lines.as_bytes());
    }
}
