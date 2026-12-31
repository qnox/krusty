//! Rewrites that put an unboxed value class where its box or its text is wanted.
//!
//! Each replaces an expression in place with the same value boxed: a `box-impl` call, the
//! null-preserving form of it for a nullable carrier, or the class's `toString-impl` rendering.

use super::*;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum BoxOp {
    Box(TypeName),
    BoxNull(TypeName),
    Unbox(TypeName),
    UnboxNull(TypeName),
    Narrow(TypeName),
    /// Render a non-null unboxed value as text through its class's static `toString-impl`. The
    /// call is built at the offsets of the concatenation the value is a part of, as kotlinc's
    /// inline-class lowering builds it.
    StringOf(TypeName, ExprId),
    /// Render a nullable unboxed value as text: `"null"` when null, else `toString-impl`.
    StringOfNull(TypeName),
    /// A conditional between a boundary and the values it boxes: it now merges boxes, of this
    /// class or of several.
    Rejoin(Option<TypeName>),
}

impl BoxOp {
    /// The operation's name in a trace.
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Box(_) => "Box",
            Self::BoxNull(_) => "BoxNull",
            Self::Unbox(_) => "Unbox",
            Self::UnboxNull(_) => "UnboxNull",
            Self::Narrow(_) => "Narrow",
            Self::StringOf(..) => "StringOf",
            Self::StringOfNull(_) => "StringOfNull",
            Self::Rejoin(_) => "Rejoin",
        }
    }

    /// Unbox a `value_class` box, null-safely where the value may be null.
    pub(super) fn unbox(value_class: TypeName, nullable: bool) -> Self {
        if nullable {
            Self::UnboxNull(value_class)
        } else {
            Self::Unbox(value_class)
        }
    }
}

/// Replace the unboxed value at `id` with `X.toString-impl(value)`, a call at the offsets of the
/// concatenation `concat` it renders a part of.
pub(super) fn to_string_wrap(
    ir: &mut IrFile,
    id: ExprId,
    concat: ExprId,
    x: TypeName,
    under: &Under,
) {
    let new_id = clone_below_representation_wrapper(ir, id);
    let u = under.get(&x).map(|t| erase(t, under)).unwrap_or(Ty::Error);
    ir.exprs[id as usize] = IrExpr::Call {
        callee: Box::new(Callee::Static {
            owner: x,
            name: "toString-impl".to_string(),
            descriptor: format!("({})Ljava/lang/String;", desc(&u)),
            inline: InlineKind::None,
        }),
        dispatch_receiver: None,
        args: vec![new_id],
    };
    ir.copy_position(concat, id);
    ir.set_physical_type(id, Ty::String);
    // The part is still a value-class operand: its text is appended as that type, not as a String.
    ir.set_logical_type(id, Ty::obj_name(x));
}

/// Null-safe `toString-impl`: replace the expr at `id` with
/// `{ tmp = <orig>; if (tmp === null) "null" else X.toString-impl(tmp) }`.
/// Leaving the `When` out of `ir.null_guards` lets the temporary/null-check fold rewrite it to
/// kotlinc's `dup; ifnonnull L; pop; ldc "null"; goto E; L: invokestatic X.toString-impl`.
pub(super) fn to_string_wrap_nullable(
    ir: &mut IrFile,
    id: ExprId,
    x: TypeName,
    under: &Under,
    slot: u32,
) {
    let nullable_carrier = ir.physical_type(id).is_some_and(|ty| ty.is_nullable());
    let orig_id = clone_below_representation_wrapper(ir, id);
    let u = under.get(&x).map(|t| erase(t, under)).unwrap_or(Ty::Error);
    let var = ir.add_expr(IrExpr::Variable {
        index: slot,
        ty: if nullable_carrier { Ty::nullable(u) } else { u },
        init: Some(orig_id),
        named: false,
    });
    let get_for_test = ir.add_expr(IrExpr::GetValue(slot));
    let null = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::Null));
    let is_null = ir.add_expr(IrExpr::primitive_bin_op(
        krusty::ir::IrBinOp::RefEq,
        get_for_test,
        null,
    ));
    let null_text = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::String("null".into())));
    let get_for_call = ir.add_expr(IrExpr::GetValue(slot));
    let rendered = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::Static {
            owner: x,
            name: "toString-impl".to_string(),
            descriptor: format!("({})Ljava/lang/String;", desc(&u)),
            inline: InlineKind::None,
        }),
        dispatch_receiver: None,
        args: vec![get_for_call],
    });
    let when = ir.add_expr(IrExpr::When {
        branches: vec![(Some(is_null), null_text), (None, rendered)],
        origin: krusty::ir::IrWhenOrigin::Synthesized,
    });
    ir.set_physical_type(when, Ty::String);
    ir.exprs[id as usize] = IrExpr::Block {
        stmts: vec![var],
        value: Some(when),
    };
    ir.set_physical_type(id, Ty::String);
    // Keep the non-null value class as logical type (matching `to_string_wrap` and
    // `synth_members.rs:1228`) so single `"$x"` skips `String.valueOf` and `StringBuilder`
    // selects `append(Object)` while JVM 9+ `indy` sees physical `String`.
    ir.set_logical_type(id, Ty::obj_name(x));
}

/// Replace the unboxed value at `id` with `X.box-impl(value)`.
pub(super) fn box_wrap(ir: &mut IrFile, id: ExprId, x: TypeName) {
    let new_id = clone_below_representation_wrapper(ir, id);
    ir.exprs[id as usize] = IrExpr::Call {
        callee: Box::new(Callee::ValueClassAdapter {
            adapter: ValueClassAdapter::Box,
            owner: x,
        }),
        dispatch_receiver: None,
        args: vec![new_id],
    };
    ir.set_physical_type(id, Ty::obj_name(x));
}

/// Null-safe box: replace the expr at `id` with `{ tmp = <orig>; if (tmp == null) null else box-impl(tmp) }`
/// — boxing a nullable (reference-underlying) value class without hitting the ctor null-check on `null`.
/// A carrier recorded physically nullable (a decoded `Int?` for `X(Int)`) is held as that nullable
/// value, so the test sees its null before `box-impl` takes the primitive.
pub(super) fn box_wrap_nullable(
    ir: &mut IrFile,
    id: ExprId,
    x: TypeName,
    under: &Under,
    slot: u32,
) {
    let nullable_carrier = ir.physical_type(id).is_some_and(|ty| ty.is_nullable());
    let orig_id = clone_below_representation_wrapper(ir, id);
    let u = under.get(&x).map(|t| erase(t, under)).unwrap_or(Ty::Error);
    let var = ir.exprs.len() as ExprId;
    ir.exprs.push(IrExpr::Variable {
        index: slot,
        ty: if nullable_carrier { Ty::nullable(u) } else { u },
        init: Some(orig_id),
        named: false,
    });
    let get_for_test = ir.exprs.len() as ExprId;
    ir.exprs.push(IrExpr::GetValue(slot));
    let null1 = ir.exprs.len() as ExprId;
    ir.exprs.push(IrExpr::Const(krusty::ir::IrConst::Null));
    let is_null = ir.exprs.len() as ExprId;
    ir.exprs.push(IrExpr::primitive_bin_op(
        krusty::ir::IrBinOp::Eq,
        get_for_test,
        null1,
    ));
    let null2 = ir.exprs.len() as ExprId;
    ir.exprs.push(IrExpr::Const(krusty::ir::IrConst::Null));
    let get_for_box = ir.exprs.len() as ExprId;
    ir.exprs.push(IrExpr::GetValue(slot));
    let boxed = ir.exprs.len() as ExprId;
    ir.exprs.push(IrExpr::Call {
        callee: Box::new(Callee::ValueClassAdapter {
            adapter: ValueClassAdapter::Box,
            owner: x,
        }),
        dispatch_receiver: None,
        args: vec![get_for_box],
    });
    // The merge is the box class itself, a JVM reference type with no Kotlin spelling of its own:
    // `UIntArray?` names the erased `int[]` carrier, never its `kotlin/UIntArray` box.
    let when = ir.add_expr(IrExpr::When {
        branches: vec![(Some(is_null), null2), (None, boxed)],
        origin: krusty::ir::IrWhenOrigin::Synthesized,
    });
    ir.set_physical_type(when, Ty::obj_name(x));
    ir.null_guards.insert(when);
    ir.jvm_value_class_null_guards.insert(when);
    ir.exprs[id as usize] = IrExpr::Block {
        stmts: vec![var],
        value: Some(when),
    };
    ir.set_physical_type(id, Ty::obj_name(x));
}

/// Retype the conditional at `id` from the carriers it merged to the boxes its branches now yield.
pub(super) fn rejoin(ir: &mut IrFile, id: ExprId, value_class: Option<TypeName>) {
    let boxed = Ty::obj_name(value_class.unwrap_or_else(krusty::types::wk::java_object));
    if let IrExpr::Try { result, .. } = &mut ir.exprs[id as usize] {
        *result = boxed;
    }
    if let Some(join) = ir.whens.exhaustive.get_mut(&id) {
        *join = boxed;
    }
    ir.set_physical_type(id, boxed);
}
