use super::*;

/// Invoke `f` on each direct child expression of `e`. The single structural definition of an
/// `IrExpr`'s sub-expressions — tree walks (index shifting, scans) delegate here so a new variant is
/// covered in one place. Written EXHAUSTIVELY (no `_` arm) on purpose: adding an `IrExpr` variant must
/// fail to compile here rather than silently drop its children from every walk.
pub fn for_each_child(exprs: &[IrExpr], e: ExprId, f: &mut impl FnMut(ExprId)) {
    match &exprs[e as usize] {
        IrExpr::Checked(operation) => match &**operation {
            IrCheckedOperation::Call {
                dispatch_receiver,
                extension_receiver,
                arguments,
                ..
            } => {
                dispatch_receiver.iter().for_each(|&receiver| f(receiver));
                extension_receiver.iter().for_each(|&receiver| f(receiver));
                arguments.iter().for_each(|argument| match argument {
                    IrCheckedArgument::Expression { value, .. } => f(*value),
                    IrCheckedArgument::Default { .. } => {}
                    IrCheckedArgument::Vararg { elements, .. } => {
                        elements.iter().for_each(|(value, _)| f(*value));
                    }
                });
            }
            IrCheckedOperation::ConstructorDelegation {
                outer_receiver,
                capture_arguments,
                arguments,
                ..
            } => {
                capture_arguments
                    .iter()
                    .flatten()
                    .for_each(|&(value, _)| f(value));
                outer_receiver.iter().for_each(|&receiver| f(receiver));
                arguments.iter().for_each(|argument| match argument {
                    IrCheckedArgument::Expression { value, .. } => f(*value),
                    IrCheckedArgument::Default { .. } => {}
                    IrCheckedArgument::Vararg { elements, .. } => {
                        elements.iter().for_each(|(value, _)| f(*value));
                    }
                });
            }
            IrCheckedOperation::BackingFieldRead {
                dispatch_receiver, ..
            }
            | IrCheckedOperation::LateinitFieldRead {
                dispatch_receiver, ..
            } => dispatch_receiver.iter().for_each(|&receiver| f(receiver)),
            IrCheckedOperation::BackingFieldWrite {
                dispatch_receiver,
                value,
                ..
            } => {
                dispatch_receiver.iter().for_each(|&receiver| f(receiver));
                f(*value);
            }
            IrCheckedOperation::PropertyRead {
                dispatch_receiver,
                extension_receiver,
                context_arguments,
                ..
            } => {
                dispatch_receiver.iter().for_each(|&receiver| f(receiver));
                extension_receiver.iter().for_each(|&receiver| f(receiver));
                context_arguments.iter().for_each(|&receiver| f(receiver));
            }
            IrCheckedOperation::PropertyWrite {
                dispatch_receiver,
                extension_receiver,
                context_arguments,
                value,
                ..
            } => {
                dispatch_receiver.iter().for_each(|&receiver| f(receiver));
                extension_receiver.iter().for_each(|&receiver| f(receiver));
                context_arguments.iter().for_each(|&receiver| f(receiver));
                f(*value);
            }
            IrCheckedOperation::StaticCStructEntry {
                function,
                reads,
                returned,
                ..
            } => {
                f(*function);
                reads.iter().flatten().for_each(|receive| f(receive.read));
                returned.iter().for_each(|returned| f(returned.write));
            }
            IrCheckedOperation::ForeignStructCall {
                pointer,
                arguments,
                argument_writes,
                result_read,
                ..
            } => {
                pointer.iter().for_each(|&pointer| f(pointer));
                arguments.iter().for_each(|&argument| f(argument));
                argument_writes.iter().flatten().for_each(|&write| f(write));
                result_read.iter().for_each(|&read| f(read));
            }
            IrCheckedOperation::IndirectCCall {
                pointer, arguments, ..
            } => {
                f(*pointer);
                arguments.iter().for_each(|&argument| f(argument));
            }
            IrCheckedOperation::ExternalPropertyRead {
                receiver,
                arguments,
                ..
            }
            | IrCheckedOperation::ExternalPropertyWrite {
                receiver,
                arguments,
                ..
            } => {
                receiver.iter().for_each(|&receiver| f(receiver));
                arguments.iter().for_each(|&argument| f(argument));
            }
            IrCheckedOperation::RangeConstruction { start, end, .. } => {
                f(*start);
                f(*end);
            }
            IrCheckedOperation::AtomicField {
                storage, operands, ..
            } => {
                if let crate::ir::IrAtomicFieldStorage::Instance { receiver, .. } = storage {
                    f(*receiver);
                }
                operands.iter().for_each(|&operand| f(operand));
            }
            IrCheckedOperation::FieldDesignation { receiver, .. } => f(*receiver),
            IrCheckedOperation::AtomicFieldThrough {
                reference,
                operands,
                ..
            } => {
                f(*reference);
                operands.iter().for_each(|&operand| f(operand));
            }
            IrCheckedOperation::AtomicArrayElement {
                array,
                index,
                operands,
                ..
            } => {
                f(*array);
                f(*index);
                operands.iter().for_each(|&operand| f(operand));
            }
            IrCheckedOperation::RangeLoop {
                source,
                body,
                with_index,
                ..
            } => {
                source.operands().into_iter().for_each(&mut *f);
                if let Some(index) = with_index {
                    f(index.declaration);
                    f(index.bindings);
                    f(index.element_copies);
                }
                f(*body);
            }
            IrCheckedOperation::PropertyReference {
                dispatch_receiver,
                extension_receiver,
                context_arguments,
                ..
            } => {
                dispatch_receiver.iter().for_each(|&receiver| f(receiver));
                extension_receiver.iter().for_each(|&receiver| f(receiver));
                context_arguments.iter().for_each(|&argument| f(argument));
            }
        },
        IrExpr::CallableReference(reference) => {
            reference.captures.iter().for_each(|&capture| f(capture));
            reference
                .bound_receiver
                .iter()
                .for_each(|&receiver| f(receiver));
        }
        IrExpr::Block { stmts, value } => {
            stmts.iter().for_each(|&s| f(s));
            value.iter().for_each(|&v| f(v));
        }
        IrExpr::When { branches, .. } => branches.iter().for_each(|(c, b)| {
            c.iter().for_each(|&c| f(c));
            f(*b);
        }),
        IrExpr::Return(v) => v.iter().for_each(|&v| f(v)),
        IrExpr::BottomValue { producer: arg, .. }
        | IrExpr::TypeOp { arg, .. }
        | IrExpr::NotNullAssert { operand: arg, .. }
        | IrExpr::LateinitCheck { operand: arg, .. }
        | IrExpr::Throw { operand: arg }
        | IrExpr::EnumValueOf { arg, .. }
        | IrExpr::EnumConstant {
            construction: arg, ..
        }
        | IrExpr::EnumEntriesList { values: arg, .. }
        | IrExpr::NoSuchEnumConstant { name: arg, .. }
        | IrExpr::EnumSwitchOrdinal { subject: arg, .. }
        | IrExpr::ReifiedTypeOp { arg, .. }
        | IrExpr::RefGet { holder: arg, .. }
        | IrExpr::NewArray { size: arg, .. }
        | IrExpr::PrimitiveNeg { operand: arg, .. } => f(*arg),
        IrExpr::StringConcat(parts, ..) => parts.iter().for_each(|&p| f(p)),
        IrExpr::PrimitiveBinOp { lhs, rhs, .. } | IrExpr::Equality { lhs, rhs, .. } => {
            f(*lhs);
            f(*rhs);
        }
        IrExpr::SetValue { value, .. }
        | IrExpr::SetStatic { value, .. }
        | IrExpr::SetFrameResult { value, .. } => f(*value),
        IrExpr::SetField {
            receiver, value, ..
        }
        | IrExpr::RefSet {
            holder: receiver,
            value,
            ..
        } => {
            f(*receiver);
            f(*value);
        }
        IrExpr::PropertyWrite {
            receiver, value, ..
        } => {
            receiver.iter().for_each(|&receiver| f(receiver));
            f(*value);
        }
        IrExpr::Variable { init, .. } | IrExpr::RefNew { init, .. } => {
            init.iter().for_each(|&i| f(i))
        }
        IrExpr::EnclosingInstance { receiver, .. }
        | IrExpr::GetField { receiver, .. }
        | IrExpr::LateinitInitialized { receiver, .. } => f(*receiver),
        IrExpr::PropertyRead { receiver, .. } => receiver.iter().for_each(|&receiver| f(receiver)),
        IrExpr::Call {
            args,
            dispatch_receiver,
            ..
        } => {
            dispatch_receiver.iter().for_each(|&r| f(r));
            args.iter().for_each(|&a| f(a));
        }
        IrExpr::MethodCall { receiver, args, .. } => {
            f(*receiver);
            args.iter().flatten().for_each(|&a| f(a));
        }
        IrExpr::InvokeFunction { func, args, .. } => {
            f(*func);
            args.iter().for_each(|&a| f(a));
        }
        IrExpr::New { args, .. } | IrExpr::Vararg { elements: args, .. } => {
            args.iter().for_each(|&a| f(a))
        }
        IrExpr::Lambda {
            captures,
            inline_body,
            ..
        } => {
            captures.iter().for_each(|&c| f(c));
            inline_body.iter().for_each(|&b| f(b));
        }
        IrExpr::While {
            cond, body, update, ..
        } => {
            f(*cond);
            f(*body);
            update.iter().for_each(|&u| f(u));
        }
        IrExpr::Try {
            body,
            catches,
            finally,
            ..
        } => {
            f(*body);
            catches.iter().for_each(|c| f(c.body));
            finally.iter().for_each(|&fin| f(fin));
        }
        IrExpr::PluginPlaceholder { exprs: kids, .. } => kids.iter().for_each(|&k| f(k)),
        IrExpr::KClassLiteral { value, .. } => value.iter().for_each(|&value| f(value)),
        IrExpr::EnumEntry { self_receiver, .. } => self_receiver.iter().for_each(|&value| f(value)),
        IrExpr::LocalDelegateAccess(access) => {
            f(access.delegate);
            access.dispatch_receiver.iter().for_each(|&value| f(value));
            access.value.iter().for_each(|&value| f(value));
        }
        IrExpr::Const(_)
        | IrExpr::ClassConst { .. }
        | IrExpr::LocalPropertyReference(_)
        | IrExpr::SingletonValue { .. }
        | IrExpr::GetValue(_)
        | IrExpr::ForwardedSuperArgument { .. }
        | IrExpr::GetStatic(_)
        | IrExpr::Break { .. }
        | IrExpr::Continue { .. }
        | IrExpr::ExternalStaticField { .. }
        | IrExpr::ExternalStaticInstance { .. }
        | IrExpr::StaticInstance { .. }
        | IrExpr::EnumValues { .. }
        | IrExpr::EnumSwitchKey { .. }
        | IrExpr::EnumEntries { .. }
        | IrExpr::EnumAllocation { .. }
        | IrExpr::RunClassActivation(_)
        | IrExpr::ReifiedClassMarker { .. }
        | IrExpr::LocalClassDeclaration(_)
        | IrExpr::UnitInstance
        | IrExpr::NoResult
        | IrExpr::CurrentContinuation
        | IrExpr::AbsentArgument { .. }
        | IrExpr::InlineFrameMarker => {}
    }
}

/// Every value the tree under `root` reads.
pub fn read_values(ir: &IrFile, root: ExprId) -> crate::fx_hash::HashSet<u32> {
    let mut pending = vec![root];
    let mut seen = crate::fx_hash::HashSet::default();
    let mut read = crate::fx_hash::HashSet::default();
    while let Some(expression) = pending.pop() {
        if !seen.insert(expression) {
            continue;
        }
        if let IrExpr::GetValue(value) = ir.expr(expression) {
            read.insert(*value);
        }
        for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    read
}

impl IrFile {
    /// Turn every local class declaration into the empty statement it executes as. A backend calls
    /// this once it no longer needs to know which code declares each class.
    pub fn erase_local_class_declarations(&mut self) {
        for expression in &mut self.exprs {
            if matches!(expression, IrExpr::LocalClassDeclaration(_)) {
                *expression = IrExpr::Block {
                    stmts: Vec::new(),
                    value: None,
                };
            }
        }
    }
}

/// How many times the trees under `roots` read `value`.
pub fn count_value_reads(
    ir: &IrFile,
    roots: impl IntoIterator<Item = ExprId>,
    value: u32,
) -> usize {
    let mut pending: Vec<ExprId> = roots.into_iter().collect();
    let mut reads = 0;
    while let Some(expression) = pending.pop() {
        if matches!(ir.expr(expression), IrExpr::GetValue(read) if *read == value) {
            reads += 1;
        }
        for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    reads
}

/// Whether evaluating `expr` can run NO code at all — a literal or a local read. Strictly conservative:
/// anything that touches a type (a static read, an enum entry, a singleton) can trigger that type's
/// initializer, which is arbitrary user code, so it is NOT in this set. Used where a value the source
/// program computes is discarded by the target form and the consumer must decide whether it still has to
/// be evaluated.
pub fn expr_runs_no_code(ir: &IrFile, expr: ExprId) -> bool {
    matches!(
        ir.expr(expr),
        IrExpr::Const(_)
            | IrExpr::ClassConst { .. }
            | IrExpr::GetValue(_)
            | IrExpr::ForwardedSuperArgument { .. }
            | IrExpr::UnitInstance
            | IrExpr::NoResult
    )
}

/// Collect the expressions that supply the value of `expression` after transparent control-flow
/// containers are removed. Representation-sensitive consumers must classify these tails rather than
/// independently teaching themselves how `Block` and `When` carry values.
pub fn value_tails(exprs: &[IrExpr], expression: ExprId, out: &mut Vec<ExprId>) {
    match &exprs[expression as usize] {
        IrExpr::When { branches, .. } => {
            for &(_, result) in branches {
                value_tails(exprs, result, out);
            }
        }
        IrExpr::Block {
            value: Some(value), ..
        } => value_tails(exprs, *value, out),
        IrExpr::Block { value: None, stmts } => {
            if let Some(&last) = stmts.last() {
                value_tails(exprs, last, out);
            }
        }
        _ => out.push(expression),
    }
}

/// Whether a top-level `foo$default` synthetic can be safely emitted for `fid`. Every registered
/// default expression must be self-contained in the synthetic frame: no reference to a value index
/// beyond the parameters or locals declared by the default itself. A call is re-emittable whatever its
/// callee is named, and physical value-class adaptation is a backend responsibility.
pub fn toplevel_default_stub_safe(ir: &IrFile, fid: u32) -> bool {
    let f = &ir.functions[fid as usize];
    // A user function literally named `<name>$default` (a back-ticked identifier) would collide with the
    // synthetic — don't emit the stub (kotlinc also treats that as a conflicting declaration).
    let stub_name = format!("{}$default", f.name);
    if ir
        .functions
        .iter()
        .any(|g| g.dispatch_receiver.is_none() && g.name == stub_name)
    {
        return false;
    }
    // Overloaded top-level functions may all have `<name>$default` siblings; the descriptor selects the
    // concrete overload, just as it does for the real method. The lowerer reaches this path only after the
    // checker has selected a source declaration / function id.
    let n = f.params.len() as u32;
    let Some(defaults) = ir.param_defaults(fid) else {
        return false;
    };
    defaults.iter().enumerate().all(|(parameter, default)| {
        let Some(default) = default else {
            return true;
        };
        let expression_safe = default_expr_stub_safe(ir, *default, n);
        crate::trace_compiler!(
            "lower",
            "default stub safety function={} parameter={} expression={} expression_safe={} slot={:?} logical={:?}",
            f.name,
            parameter,
            default,
            expression_safe,
            f.params.get(parameter),
            ir.logical_type(*default),
        );
        expression_safe
    })
}

fn default_expr_stub_safe(ir: &IrFile, e: ExprId, n: u32) -> bool {
    let mut locals = crate::fx_hash::HashSet::default();
    collect_default_locals(ir, e, &mut locals);
    default_expr_stub_safe_with_locals(ir, e, n, &locals)
}

/// Collect value slots declared by the default expression itself. These slots are valid in the
/// synthetic stub frame: the emitter visits their `Variable`/`catch` declarations before their
/// uses. A lambda's inline body has its own value namespace and is not emitted by the stub, so only
/// the lambda's capture expressions belong to this walk.
fn collect_default_locals(ir: &IrFile, e: ExprId, locals: &mut crate::fx_hash::HashSet<u32>) {
    match &ir.exprs[e as usize] {
        IrExpr::Variable { index, .. } => {
            locals.insert(*index);
        }
        IrExpr::Try { catches, .. } => {
            locals.extend(catches.iter().map(|catch| catch.var));
        }
        _ => {}
    }
    if let IrExpr::Lambda { captures, .. } = &ir.exprs[e as usize] {
        for &capture in captures {
            collect_default_locals(ir, capture, locals);
        }
    } else {
        for_each_child(&ir.exprs, e, &mut |child| {
            collect_default_locals(ir, child, locals);
        });
    }
}

fn default_expr_stub_safe_with_locals(
    ir: &IrFile,
    e: ExprId,
    n: u32,
    locals: &crate::fx_hash::HashSet<u32>,
) -> bool {
    match &ir.exprs[e as usize] {
        IrExpr::GetValue(i) if *i >= n && !locals.contains(i) => {
            return false;
        }
        IrExpr::SetValue { var, .. } if *var >= n && !locals.contains(var) => {
            return false;
        }
        // A plain `new`/object construction (`f: F = F()`) is fine — the stub re-emits it. A
        // VALUE/inline-class construction is also re-emittable: the target representation pass
        // rewrites and adapts it to the physical default-stub slot.
        // A default LAMBDA (`f: (Int) -> Int = { it + 1 }`) is re-emittable: the closure construction
        // only reads its captures, and those are checked as children (a capture of a spilled temp /
        // enclosing local — any value `>= n` — rejects above). Its `inline_body` is in the lambda's OWN
        // value numbering and is a separate method, so this walk does not enter it. Invoking that
        // function value (`x = { effect(); 1.0 }()`) is the same frame: the stub emits the callee and
        // the arguments, then `FunctionN.invoke`. A `RefNew` reaches a mutable cell owned by the
        // enclosing method, which this static frame does not carry.
        IrExpr::Lambda { .. } => {}
        IrExpr::RefNew { .. } => {
            return false;
        }
        _ => {}
    }
    if let IrExpr::Lambda { captures, .. } = &ir.exprs[e as usize] {
        captures
            .iter()
            .all(|&capture| default_expr_stub_safe_with_locals(ir, capture, n, locals))
    } else {
        let mut ok = true;
        for_each_child(&ir.exprs, e, &mut |child| {
            if !default_expr_stub_safe_with_locals(ir, child, n, locals) {
                ok = false;
            }
        });
        ok
    }
}

/// Expressions in one function body's value namespace, each once. A nested lambda's captures read
/// this namespace, while its `inline_body` uses the lambda function's own slots and return
/// boundary, so a rewrite of this body's values never reaches through that boundary.
pub fn value_namespace_expressions(ir: &IrFile, body: ExprId) -> Vec<ExprId> {
    thread_local! {
        /// Which expressions the walk in progress has visited, one bit each. It is kept between
        /// walks and cleared again by the expressions the walk found, so a walk costs what it
        /// visits and no hash set grows and rehashes on the way.
        static VISITED: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    VISITED.with(|visited| {
        let mut visited = visited.borrow_mut();
        let words = ir.exprs.len().div_ceil(64);
        if visited.len() < words {
            visited.resize(words, 0);
        }
        let mut pending = vec![body];
        let mut expressions = Vec::new();
        while let Some(current) = pending.pop() {
            let (word, bit) = (current as usize / 64, 1u64 << (current % 64));
            if visited[word] & bit != 0 {
                continue;
            }
            visited[word] |= bit;
            match &ir.exprs[current as usize] {
                IrExpr::Lambda { captures, .. } => pending.extend(captures.iter().copied()),
                _ => for_each_child(&ir.exprs, current, &mut |child| pending.push(child)),
            }
            expressions.push(current);
        }
        for &expression in &expressions {
            visited[expression as usize / 64] = 0;
        }
        expressions
    })
}

/// The classifier whose instances the expression `e` reads: an object's value, a read of an
/// enum's constants (one constant, `values()`, `valueOf` or `entries`), or a value of an unsigned
/// array type, which is an instance of its library class. A library classifier read this way is
/// initialized by its own module's code, so a unit materializes it.
pub fn instances_read(ir: &IrFile, e: ExprId) -> Option<TypeName> {
    match ir.expr(e) {
        IrExpr::SingletonValue { classifier } | IrExpr::EnumEntry { classifier, .. } => {
            Some(*classifier)
        }
        node => crate::ir::StaticMember::of(node)
            .map(|(classifier, _)| classifier)
            .or_else(|| ir.checked_type(e).and_then(unsigned_array_class)),
    }
}

/// The library class an unsigned array value of type `ty` is an instance of (`kotlin.UIntArray`).
pub fn unsigned_array_class(ty: crate::types::Ty) -> Option<TypeName> {
    let array = ty.non_null();
    let element = array
        .array_elem()
        .filter(|element| array.is_array() && element.is_unsigned())?;
    crate::types::prim_array_name(element).map(crate::types::type_name)
}

/// Shift every value index (`GetValue`/`SetValue`/`Variable`) `>= threshold` by `by`, throughout the
/// expression tree rooted at `e`. Used when a pass **appends parameters** to a function: the body's
/// locals (numbered from the old parameter count) must move up by the number of new parameters so
/// they don't collide with the inserted parameter slots.
pub fn shift_value_indices(ir: &mut IrFile, e: ExprId, threshold: u32, by: u32) {
    remap_value_indices(ir, e, threshold, &|index| index + by);
}

/// Move every value index `>= threshold` down by `by`, the inverse of [`shift_value_indices`]: a
/// pass that turns leading parameters into something else (fields of a generated class) closes the
/// gap they leave.
pub fn lower_value_indices(ir: &mut IrFile, e: ExprId, threshold: u32, by: u32) {
    debug_assert!(threshold >= by, "lowered value indices stay non-negative");
    remap_value_indices(ir, e, threshold, &|index| index - by);
}

fn remap_value_indices(ir: &mut IrFile, e: ExprId, threshold: u32, map: &dyn Fn(u32) -> u32) {
    remap_forest_value_indices(ir, &[e], threshold, map);
}

/// Map every value index (`GetValue`/`SetValue`/`Variable`) `>= threshold` through `map`,
/// throughout the expression trees rooted at `roots`, with the same lambda boundary as
/// [`shift_value_indices`]. An expression the roots share is rewritten once.
pub fn remap_forest_value_indices(
    ir: &mut IrFile,
    roots: &[ExprId],
    threshold: u32,
    map: &dyn Fn(u32) -> u32,
) {
    fn shift(
        ir: &mut IrFile,
        e: ExprId,
        threshold: u32,
        by: &dyn Fn(u32) -> u32,
        visited: &mut crate::fx_hash::HashSet<ExprId>,
    ) {
        // Operands may be shared deliberately (for example, the receiver of the read and write halves
        // of an access increment). The arena is therefore a DAG, not necessarily a tree: rewrite each
        // expression once even when multiple parents reference it.
        if !visited.insert(e) {
            return;
        }
        match &mut ir.exprs[e as usize] {
            IrExpr::GetValue(i) if *i >= threshold => *i = by(*i),
            IrExpr::SetValue { var, .. } if *var >= threshold => *var = by(*var),
            IrExpr::Variable { index, .. } if *index >= threshold => *index = by(*index),
            // A `catch (e) { … }` variable is DECLARED by the `IrCatch.var` field (not a `Variable`
            // node); its uses inside the catch body are shifted by the recursion below, so the field
            // must shift too or the binding and its reads desync.
            IrExpr::Try { catches, .. } => {
                for c in catches.iter_mut() {
                    if c.var >= threshold {
                        c.var = by(c.var);
                    }
                }
            }
            IrExpr::Checked(checked_op) => match &mut **checked_op {
                IrCheckedOperation::RangeLoop { variable, .. } => {
                    if *variable >= threshold {
                        *variable = by(*variable);
                    }
                }
                // The scratch locals a C struct call declares are read by the calls it carries, so
                // they move with them.
                IrCheckedOperation::ForeignStructCall {
                    slot, result_slot, ..
                } => {
                    if *slot >= threshold {
                        *slot = by(*slot);
                    }
                    if let Some(result_slot) = result_slot.as_mut() {
                        if *result_slot >= threshold {
                            *result_slot = by(*result_slot);
                        }
                    }
                }
                _ => {}
            },
            IrExpr::When {
                origin: super::IrWhenOrigin::SafeCallGuard { guarded_local, .. },
                ..
            } if *guarded_local >= threshold => *guarded_local = by(*guarded_local),
            _ => {}
        }
        // A nested `Lambda`'s CAPTURES reference the ENCLOSING scope's value slots (shift them), but
        // its `inline_body` is a copy of the lambda's own body in the lambda's OWN value numbering
        // (captures + params) — recursing into it would corrupt those internal slots with this
        // enclosing threshold/delta. So for a `Lambda`, shift only the captures (the impl method's
        // body is a separate function, already untouched here).
        if let IrExpr::Lambda { captures, .. } = &ir.exprs[e as usize] {
            let caps = captures.clone();
            for c in caps {
                shift(ir, c, threshold, by, visited);
            }
            return;
        }
        let mut kids = Vec::new();
        for_each_child(&ir.exprs, e, &mut |c| kids.push(c));
        for c in kids {
            shift(ir, c, threshold, by, visited);
        }
    }

    let mut visited = crate::fx_hash::HashSet::default();
    for &root in roots {
        shift(ir, root, threshold, map, &mut visited);
    }
}

/// The values a `when` or a `try` selects its own value from: each branch's result, or the `try`
/// body's and then each handler's. Any other expression selects none.
pub fn selected_values(expr: &IrExpr) -> impl Iterator<Item = ExprId> + '_ {
    let (branches, body, catches): (&[_], _, &[_]) = match expr {
        IrExpr::When { branches, .. } => (branches, None, &[]),
        IrExpr::Try { body, catches, .. } => (&[], Some(*body), catches),
        _ => (&[], None, &[]),
    };
    let branches = branches.iter().map(|(_, value)| *value);
    let handlers = catches.iter().map(|catch| catch.body);
    branches.chain(body).chain(handlers)
}

/// Whether evaluating `e` runs kotlinc's implicit not-null assertion over an extension receiver
/// (`asList(..).first()` asserts the Java list it hands to `first`). kotlinc keeps that checked
/// value in a temporary while the operand is evaluated, which moves every slot the operand
/// allocates above it.
pub fn contains_extension_receiver_assertion(exprs: &[IrExpr], e: ExprId) -> bool {
    if matches!(
        &exprs[e as usize],
        IrExpr::NotNullAssert { check, .. } if check.guards_extension_receiver()
    ) {
        return true;
    }
    let mut found = false;
    for_each_child(exprs, e, &mut |child| {
        found = found || contains_extension_receiver_assertion(exprs, child);
    });
    found
}
