//! LOCAL STUDY, report only: where each allocation of a function body goes.
use super::*;
use krusty::fx_hash::{HashMap, HashSet};
use krusty::ir::{ExprId, IrCheckedOperation};
use std::io::Write;

const LOCAL: u32 = 1;
const PROPERTY: u32 = 1 << 1;
const COMPARED: u32 = 1 << 2;
const INLINE_CAPTURE: u32 = 1 << 3;
const RETURNED: u32 = 1 << 4;
const RECEIVER: u32 = 1 << 5;
const ARGUMENT: u32 = 1 << 6;
const INTO_NEW: u32 = 1 << 7;
const INTO_ARRAY: u32 = 1 << 8;
const STORED: u32 = 1 << 9;
const CAPTURED: u32 = 1 << 10;
const THROWN: u32 = 1 << 11;
const OTHER: u32 = 1 << 12;
const WRITTEN: u32 = 1 << 13;

#[derive(Default)]
pub(super) struct Flow {
    symbol: String,
    parent: HashMap<ExprId, ExprId>,
    reads: HashMap<u32, Vec<ExprId>>,
    seen_locals: HashSet<u32>,
    others: Vec<&'static str>,
    uses: Vec<(ExprId, u32)>,
}

impl Flow {
    fn fate(&mut self, exprs: &[IrExpr], value: ExprId, depth: u32) -> u32 {
        if depth > 64 {
            return OTHER;
        }
        let Some(&parent) = self.parent.get(&value) else {
            return LOCAL;
        };
        let is = |candidate: &Option<ExprId>| *candidate == Some(value);
        if matches!(
            &exprs[parent as usize],
            IrExpr::New { .. }
                | IrExpr::Call { .. }
                | IrExpr::MethodCall { .. }
                | IrExpr::InvokeFunction { .. }
                | IrExpr::Checked(_)
        ) {
            let mut position = 0;
            let mut found = None;
            krusty::ir::for_each_child(exprs, parent, &mut |child| {
                if child == value && found.is_none() {
                    found = Some(position);
                }
                position += 1;
            });
            self.uses.push((parent, found.unwrap_or(99)));
        }
        match &exprs[parent as usize] {
            IrExpr::Variable { index, .. } | IrExpr::SetValue { var: index, .. } => {
                let index = *index;
                if !self.seen_locals.insert(index) {
                    return LOCAL;
                }
                let mut fate = LOCAL;
                for read in self.reads.get(&index).cloned().unwrap_or_default() {
                    fate |= self.fate(exprs, read, depth + 1);
                }
                fate
            }
            IrExpr::Block { value: result, .. } => {
                if is(result) {
                    self.fate(exprs, parent, depth + 1)
                } else {
                    LOCAL
                }
            }
            IrExpr::When { branches, .. } => {
                if branches.iter().any(|(_, result)| *result == value) {
                    self.fate(exprs, parent, depth + 1)
                } else {
                    LOCAL
                }
            }
            IrExpr::TypeOp { op, .. } => match op {
                krusty::ir::IrTypeOp::InstanceOf | krusty::ir::IrTypeOp::NotInstanceOf => LOCAL,
                _ => self.fate(exprs, parent, depth + 1),
            },
            IrExpr::NotNullAssert { .. } | IrExpr::BottomValue { .. } | IrExpr::Try { .. } => {
                self.fate(exprs, parent, depth + 1)
            }
            IrExpr::GetField { .. } | IrExpr::LateinitInitialized { .. } => LOCAL,
            IrExpr::SetField { receiver, .. } => {
                if *receiver == value {
                    LOCAL | WRITTEN
                } else {
                    STORED
                }
            }
            IrExpr::SetStatic { .. } | IrExpr::RefSet { .. } | IrExpr::RefNew { .. } => STORED,
            IrExpr::Return(_) | IrExpr::SetFrameResult { .. } => RETURNED,
            IrExpr::New { .. } => INTO_NEW,
            IrExpr::Vararg { .. } | IrExpr::NewArray { .. } => INTO_ARRAY,
            IrExpr::Call {
                dispatch_receiver, ..
            } => {
                if is(dispatch_receiver) {
                    RECEIVER
                } else {
                    ARGUMENT
                }
            }
            IrExpr::MethodCall { receiver, .. } => {
                if *receiver == value {
                    RECEIVER
                } else {
                    ARGUMENT
                }
            }
            IrExpr::InvokeFunction { .. } => ARGUMENT,
            IrExpr::PropertyRead { .. } => PROPERTY,
            IrExpr::PropertyWrite { receiver, .. } => {
                if is(receiver) {
                    PROPERTY | WRITTEN
                } else {
                    STORED
                }
            }
            IrExpr::Lambda { inline_body, .. } => {
                if inline_body.is_some() {
                    INLINE_CAPTURE
                } else {
                    CAPTURED
                }
            }
            IrExpr::Equality { .. } => COMPARED,
            IrExpr::StringConcat(..) => COMPARED,
            IrExpr::Throw { .. } => THROWN,
            IrExpr::While { .. } | IrExpr::EnumSwitchOrdinal { .. } => LOCAL,
            IrExpr::Checked(operation) => match &**operation {
                IrCheckedOperation::Call {
                    dispatch_receiver,
                    extension_receiver,
                    ..
                } => {
                    if is(dispatch_receiver) || is(extension_receiver) {
                        RECEIVER
                    } else {
                        ARGUMENT
                    }
                }
                IrCheckedOperation::PropertyRead { .. }
                | IrCheckedOperation::ExternalPropertyRead { .. }
                | IrCheckedOperation::LateinitFieldRead { .. }
                | IrCheckedOperation::BackingFieldRead { .. } => PROPERTY,
                IrCheckedOperation::PropertyWrite {
                    value: stored, ..
                }
                | IrCheckedOperation::BackingFieldWrite {
                    value: stored, ..
                } => {
                    if *stored == value {
                        STORED
                    } else {
                        PROPERTY | WRITTEN
                    }
                }
                IrCheckedOperation::ConstructorDelegation { .. } => INTO_NEW,
                _ => {
                    self.others.push("checked");
                    OTHER
                }
            },
            other => {
                let text: &'static str = match other {
                    IrExpr::PrimitiveBinOp { .. } => "PrimitiveBinOp",
                    IrExpr::PluginPlaceholder { .. } => "PluginPlaceholder",
                    IrExpr::EnclosingInstance { .. } => "EnclosingInstance",
                    IrExpr::ReifiedTypeOp { .. } => "ReifiedTypeOp",
                    IrExpr::LateinitCheck { .. } => "LateinitCheck",
                    IrExpr::RefGet { .. } => "RefGet",
                    IrExpr::KClassLiteral { .. } => "KClassLiteral",
                    IrExpr::CallableReference(_) => "CallableReference",
                    IrExpr::LocalDelegateAccess(_) => "LocalDelegateAccess",
                    IrExpr::ForwardedSuperArgument { .. } => "ForwardedSuperArgument",
                    IrExpr::Const(_) => "Const",
                    IrExpr::GetValue(_) => "GetValue",
                    IrExpr::Return(_) => "Return",
                    IrExpr::Break { .. } => "Break",
                    IrExpr::Continue { .. } => "Continue",
                    IrExpr::PrimitiveNeg { .. } => "PrimitiveNeg",
                    IrExpr::GetStatic(_) => "GetStatic",
                    IrExpr::EnumEntry { .. } => "EnumEntry",
                    IrExpr::StaticInstance { .. } => "StaticInstance",
                    IrExpr::EnumSwitchKey { .. } => "EnumSwitchKey",
                    IrExpr::AbsentArgument { .. } => "AbsentArgument",
                    IrExpr::SingletonValue { .. } => "SingletonValue",
                    IrExpr::RunClassActivation(_) => "RunClassActivation",
                    IrExpr::EnumConstant { .. } => "EnumConstant",
                    IrExpr::EnumAllocation { .. } => "EnumAllocation",
                    IrExpr::EnumValueOf { .. } => "EnumValueOf",
                    IrExpr::LocalPropertyReference(_) => "LocalPropertyReference",
                    _ => "unnamed",
                };
                self.others.push(text);
                OTHER
            }
        }
    }
}

impl BodyLowering<'_, '_, '_> {
    pub(super) fn report_allocation_sites(
        &self,
        symbol: &str,
        body: ExprId,
        parameters: u32,
        source: &str,
    ) {
        let Ok(path) = std::env::var("KRUSTY_ALLOC_REPORT") else {
            return;
        };
        let ir = self.file.ir;
        let mut parent: HashMap<ExprId, ExprId> = HashMap::default();
        let mut reads: HashMap<u32, Vec<ExprId>> = HashMap::default();
        let mut sites = Vec::new();
        let mut results = Vec::new();
        let mut lines = String::new();
        let mut pending = vec![body];
        let mut seen = HashSet::default();
        while let Some(at) = pending.pop() {
            if !seen.insert(at) {
                continue;
            }
            match ir.expr(at) {
                IrExpr::New { .. }
                | IrExpr::Lambda { .. }
                | IrExpr::NewArray { .. }
                | IrExpr::Vararg { .. }
                | IrExpr::RefNew { .. } => {
                    sites.push(at);
                    results.push(at);
                }
                IrExpr::Call { .. }
                | IrExpr::InvokeFunction { .. }
                | IrExpr::Checked(_)
                | IrExpr::TypeOp { .. }
                | IrExpr::StringConcat(..) => results.push(at),
                IrExpr::GetValue(slot) => reads.entry(*slot).or_default().push(at),
                IrExpr::MethodCall { class, index, .. } => {
                    let declaration = &ir.classes[*class as usize];
                    if let Some(&function) = declaration.methods.get(*index as usize) {
                        let open = declaration.is_open
                            || declaration.is_abstract
                            || declaration.is_sealed
                            || declaration.is_interface;
                        lines.push_str(&format!(
                            "VCALL\t{symbol}\t{}\t{}\t{at}\n",
                            self.file.symbols.functions[function as usize],
                            u8::from(!open)
                        ));
                    }
                    results.push(at);
                }
                IrExpr::SetField { class, index, .. } => {
                    let name = ir.classes[*class as usize].fq_name.render();
                    lines.push_str(&format!("WRITE\t{name}\t{index}\t{symbol}\n"));
                }
                IrExpr::PropertyWrite { owner, name, .. } => {
                    lines.push_str(&format!("WRITE\t{}\t{name}\t{symbol}\n", owner.render()));
                }
                _ => {}
            }
            krusty::ir::for_each_child(&ir.exprs, at, &mut |child| {
                parent.entry(child).or_insert(at);
                pending.push(child);
            });
        }
        let mut flow = Flow {
            symbol: symbol.to_string(),
            parent,
            reads,
            seen_locals: HashSet::default(),
            others: Vec::new(),
            uses: Vec::new(),
        };
        let join = |uses: &[(ExprId, u32)]| {
            uses.iter()
                .map(|(call, position)| format!("{call}:{position}"))
                .collect::<Vec<_>>()
                .join(",")
        };
        for slot in 0..parameters {
            flow.seen_locals.clear();
            flow.uses.clear();
            flow.others.clear();
            flow.seen_locals.insert(slot);
            let mut fate = 0;
            for read in flow.reads.get(&slot).cloned().unwrap_or_default() {
                fate |= flow.fate(&ir.exprs, read, 0);
            }
            lines.push_str(&format!(
                "PARAM\t{symbol}\t{slot}\t{fate}\t{}\t{}\n",
                join(&flow.uses),
                flow.others.join(",")
            ));
        }
        for &call in &results {
            flow.seen_locals.clear();
            flow.uses.clear();
            flow.others.clear();
            let fate = flow.fate(&ir.exprs, call, 0);
            lines.push_str(&format!(
                "EXPR\t{symbol}\t{call}\t{fate}\t{}\t{}\n",
                join(&flow.uses),
                flow.others.join(",")
            ));
        }
        for site in sites {
            flow.seen_locals.clear();
            flow.others.clear();
            flow.uses.clear();
            let fate = flow.fate(&ir.exprs, site, 0);
            let (kind, name) = match ir.expr(site) {
                IrExpr::New { internal, .. } => ("new", internal.render()),
                IrExpr::Lambda {
                    inline_body,
                    impl_fn,
                    ..
                } => (
                    if inline_body.is_some() {
                        "inline-lambda"
                    } else {
                        "lambda"
                    },
                    ir.functions[*impl_fn as usize].name.clone(),
                ),
                IrExpr::NewArray { .. } => ("array", String::new()),
                IrExpr::Vararg { .. } => ("vararg", String::new()),
                _ => ("ref", String::new()),
            };
            let framed = self.frame_objects.contains_key(&site);
            lines.push_str(&format!(
                "SITE\t{symbol}\t{kind}\t{name}\t{}\t{fate}\t{}\t{site}\n",
                u8::from(framed),
                flow.others.join(",")
            ));
        }
        lines.push_str(&format!("BODY\t{symbol}\t{parameters}\t{source}\n"));
        FLOW.with(|current| *current.borrow_mut() = Some(flow));
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = file.write_all(lines.as_bytes());
        }
    }
}

thread_local! {
    static FLOW: std::cell::RefCell<Option<Flow>> = const { std::cell::RefCell::new(None) };
    pub(super) static CURRENT: std::cell::Cell<u32> = const { std::cell::Cell::new(u32::MAX) };
}

impl BodyLowering<'_, '_, '_> {
    pub(super) fn report_virtual(&mut self, slot: u32) {
        let Ok(path) = std::env::var("KRUSTY_ALLOC_REPORT") else {
            return;
        };
        let expr = CURRENT.with(std::cell::Cell::get);
        let line = FLOW.with(|current| {
            let current = current.borrow();
            let flow = current.as_ref()?;
            Some(format!("VSLOT\t{}\t{slot}\t{expr}\n", flow.symbol))
        });
        if let (Some(line), Ok(mut file)) = (
            line,
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path),
        ) {
            let _ = file.write_all(line.as_bytes());
        }
    }

    /// The call being emitted, with what becomes of the value of the expression that makes it.
    pub(super) fn report_call(&mut self, func_ref: FuncRef) {
        let Ok(path) = std::env::var("KRUSTY_ALLOC_REPORT") else {
            return;
        };
        let expr = CURRENT.with(std::cell::Cell::get);
        if expr == u32::MAX {
            return;
        }
        let cranelift_codegen::ir::ExternalName::User(user) =
            self.builder.func.dfg.ext_funcs[func_ref].name
        else {
            return;
        };
        let index = self.builder.func.params.user_named_funcs()[user].index;
        let id = FuncId::from_u32(index);
        let callee = self
            .file
            .module
            .declarations()
            .get_function_decl(id)
            .linkage_name(id)
            .into_owned();
        let exprs = &self.file.ir.exprs;
        let line = FLOW.with(|current| {
            let mut current = current.borrow_mut();
            let flow = current.as_mut()?;
            flow.seen_locals.clear();
            Some(format!("CALL\t{}\t{callee}\t0\t{expr}\n", flow.symbol))
        });
        if let (Some(line), Ok(mut file)) = (
            line,
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path),
        ) {
            let _ = file.write_all(line.as_bytes());
        }
    }
}
