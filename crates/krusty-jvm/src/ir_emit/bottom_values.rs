//! JVM realization of the common IR's bottom-value completion contract.

use krusty::ir::{ExprId, IrExpr, IrTypeOp};
use krusty::jvm::classfile::{ClassWriter, CodeBuilder};
use krusty::types::Ty;

pub(super) fn is_non_null_nothing(ty: Ty) -> bool {
    !ty.is_nullable() && ty.non_null() == Ty::Nothing
}

impl super::Emitter<'_> {
    /// `KotlinNothingValueExceptionLowering` follows a call of type `Nothing` with a throw at
    /// the call's offsets. Where the call was inlined and its body cannot complete, that throw is
    /// dead code, and its line can survive (see `line_numbers::DeadLine`). A call whose own
    /// result is `Nothing` marks it where it is inlined; this marks a generic result substituted
    /// by `Nothing`, which only the coercion around the call records.
    pub(super) fn mark_dead_bottom_completion(
        &mut self,
        producer: ExprId,
        started_live: bool,
        code: &mut CodeBuilder,
    ) {
        let substituted = matches!(
            self.ir.expr(producer),
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } if self.value_ty(*arg) != Ty::Nothing
        );
        if !substituted || !started_live || code.can_fall_through() {
            return;
        }
        if let Some(line) = self.ir.source_line(producer).filter(|&line| line != 0) {
            let restores_line = self.restores_line_after_inline();
            code.line_after_inlined_exit(restores_line, line);
        }
    }

    pub(super) fn bottom_value_completes_at(&self, expression: ExprId) -> bool {
        if self.in_default_argument && !self.ir.is_inline_copy(expression) {
            return false;
        }
        match self.ir.expr(expression) {
            IrExpr::BottomValue { producer, .. } => {
                !self.bottom_producer_is_direct_field_read(*producer)
            }
            _ => true,
        }
    }

    fn bottom_producer_is_direct_field_read(&self, mut expr: ExprId) -> bool {
        loop {
            match self.ir.expr(expr) {
                IrExpr::Block {
                    value: Some(value), ..
                } => expr = *value,
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    type_operand,
                    ..
                } if is_non_null_nothing(*type_operand) => expr = *arg,
                IrExpr::GetStatic(index) => {
                    return !self.static_read_invokes_accessor(*index, expr)
                }
                IrExpr::GetField {
                    receiver,
                    class,
                    index,
                } => return !self.field_read_invokes_accessor(*receiver, *class, *index),
                IrExpr::PropertyRead {
                    owner,
                    name,
                    receiver,
                    ty,
                    interface,
                    operation,
                    declaration,
                } => {
                    let operation_id = operation.unwrap_or(expr);
                    let property = super::PropertyOperation {
                        expression: operation_id,
                        receiver: *receiver,
                        owner: *owner,
                        name,
                        ty,
                        interface: *interface,
                        declaration: *declaration,
                    };
                    let access = super::access_bridges::protected_property_access(
                        self.run,
                        operation_id,
                        self.select_property_read_access(&property),
                    );
                    return matches!(
                        access,
                        krusty::jvm::inline::PropertyAccess::Field { is_static, .. }
                            if is_static || !self.has_exporting_instance_field_method(operation_id, false)
                    );
                }
                _ => return false,
            }
        }
    }

    /// Whether `GetStatic` or `GetField` realizes a non-null `Nothing` property read through an
    /// `invokestatic` accessor, which kotlinc lowers via `IrCall` +
    /// `KotlinNothingValueExceptionLowering`.
    pub(super) fn diverges_via_nothing_field_accessor(
        &self,
        expression: ExprId,
        node: &IrExpr,
    ) -> bool {
        match *node {
            IrExpr::GetStatic(index) => {
                !self.ir.lateinit_initialization_probes.contains(&expression)
                    && self
                        .ir
                        .statics
                        .get(index as usize)
                        .is_some_and(|static_field| is_non_null_nothing(static_field.ty))
                    && self.static_read_invokes_accessor(index, expression)
                    && self.completes_bottom_value(expression)
            }
            IrExpr::GetField {
                receiver,
                class,
                index,
            } => {
                self.ir
                    .classes
                    .get(class as usize)
                    .and_then(|class_decl| class_decl.fields.get(index as usize))
                    .is_some_and(|field| is_non_null_nothing(field.ty))
                    && self.field_read_invokes_accessor(receiver, class, index)
                    && self.completes_bottom_value(expression)
            }
            _ => false,
        }
    }
}

/// Discard the value a producer physically left above `baseline`, then optionally make the path
/// visibly divergent to the verifier. The producer's own JVM emission owns its stack effect; common
/// IR deliberately carries no word count or descriptor.
pub(super) fn finish(cw: &mut ClassWriter, code: &mut CodeBuilder, baseline: i32, diverge: bool) {
    if !code.can_fall_through() {
        return;
    }
    match code.stack_height() - baseline {
        0 => {}
        1 => code.pop(),
        2 => code.pop2(),
        words => {
            panic!("bottom producer left an unsupported physical stack delta of {words} words")
        }
    }
    if !diverge {
        return;
    }
    let class = cw.class_ref("kotlin/KotlinNothingValueException");
    code.new_obj(class);
    code.dup();
    let constructor = cw.methodref("kotlin/KotlinNothingValueException", "<init>", "()V");
    code.invokespecial(constructor, 0, 0);
    code.athrow();
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::jvm::classfile::InlineSplice;

    #[test]
    fn a_zero_word_unreachable_producer_needs_no_second_termination() {
        let mut writer = ClassWriter::new("BottomCompletion", "java/lang/Object");
        let mut code = CodeBuilder::new(0);
        let baseline = code.stack_height();
        code.splice_inline(InlineSplice {
            bytes: &[0x01, 0xbf],
            external_branches: &[],
            body_stack: 1,
            top_local: 0,
            arg_words: 0,
            ret_words: 0,
            falls_through: false,
        });
        let terminated = code.bytes.clone();

        finish(&mut writer, &mut code, baseline, true);

        assert_eq!(code.bytes, terminated);
        assert!(!code.can_fall_through());
    }

    #[test]
    fn a_reachable_zero_word_producer_uses_the_selected_completion() {
        let mut writer = ClassWriter::new("BottomCompletion", "java/lang/Object");
        let mut fallthrough = CodeBuilder::new(0);
        finish(&mut writer, &mut fallthrough, 0, false);
        assert!(fallthrough.bytes.is_empty());
        assert!(fallthrough.can_fall_through());

        let mut divergent = CodeBuilder::new(0);
        finish(&mut writer, &mut divergent, 0, true);
        assert!(!divergent.bytes.is_empty());
        assert!(!divergent.can_fall_through());
    }

    #[test]
    fn a_branchy_terminal_splice_keeps_the_dead_stack_at_its_baseline() {
        let mut code = CodeBuilder::new(0);
        // `ifnull left; throw null; left: throw null`: representative branch-bearing bulk bytes
        // whose transformed CFG has no caller continuation. Its selected result width is therefore
        // zero even if its descriptor declared a reference result before transformation.
        code.splice_inline(InlineSplice {
            bytes: &[0x01, 0xc6, 0x00, 0x05, 0x01, 0xbf, 0x01, 0xbf],
            external_branches: &[],
            body_stack: 1,
            top_local: 0,
            arg_words: 0,
            ret_words: 0,
            falls_through: false,
        });

        assert_eq!(code.stack_height(), 0);
        assert!(!code.can_fall_through());
    }

    #[test]
    fn invoked_nothing_and_nullable_nothing_static_getters_match_kotlinc_completion() {
        use crate::ir_emit::invariant_tests::emit_for_test;
        use crate::ir_emit::EmitRun;
        use krusty::ir::{IrClass, IrFile, IrFunction, IrStatic, IrStaticAccessors};
        use krusty::jvm::classreader::read_method_code;
        use krusty::types::{type_name, ClassifierDeclarationName, Visibility};

        let mut ir = IrFile::default();
        let add_static = |ir: &mut IrFile, name: &str, ty: Ty| {
            let index = ir.statics.len() as u32;
            ir.statics.push(IrStatic {
                name: name.into(),
                ty,
                init: None,
                is_var: false,
                is_const: false,
                is_lateinit: false,
                owner: None,
                visibility: Visibility::Public,
                erased_declared_ty: None,
                accessors: IrStaticAccessors::DEFAULT,
                line: 1 + index,
                accessor_lines: Default::default(),
                source_order: index,
                property_delegate: false,
                deferred: false,
                phase: Default::default(),
            });
        };
        add_static(&mut ir, "never", Ty::Nothing);
        add_static(&mut ir, "nullableNever", Ty::nullable(Ty::Nothing));
        let facade_read = ir.add_expr(IrExpr::GetStatic(0));
        let facade_ret = ir.add_expr(IrExpr::Return(Some(facade_read)));
        ir.add_fun(IrFunction {
            name: "sameFacadeNever".into(),
            params: Vec::new(),
            ret: Ty::Nothing,
            body: Some(facade_ret),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });

        let reader_name = type_name("Reader");
        let mut reader = IrClass::synthetic(reader_name);
        reader.declaration_name = Some(ClassifierDeclarationName::TopLevel {
            package: type_name(""),
            name: "Reader".into(),
        });
        let read_never = ir.add_expr(IrExpr::GetStatic(0));
        let ret_never = ir.add_expr(IrExpr::Return(Some(read_never)));
        let get_never = ir.add_fun(IrFunction {
            name: "readNever".into(),
            params: Vec::new(),
            ret: Ty::Nothing,
            body: Some(ret_never),
            is_static: false,
            dispatch_receiver: Some(reader_name),
            param_checks: Vec::new(),
        });
        let read_nullable = ir.add_expr(IrExpr::GetStatic(1));
        let ret_nullable = ir.add_expr(IrExpr::Return(Some(read_nullable)));
        let get_nullable = ir.add_fun(IrFunction {
            name: "readNullableNever".into(),
            params: Vec::new(),
            ret: Ty::nullable(Ty::Nothing),
            body: Some(ret_nullable),
            is_static: false,
            dispatch_receiver: Some(reader_name),
            param_checks: Vec::new(),
        });
        reader.methods = vec![get_never, get_nullable];
        ir.add_class(reader);
        krusty::metadata::class_declarations::record_all(&mut ir);

        let run = EmitRun::default();
        let classes = emit_for_test(&ir, "NothingFacadeKt", &run)
            .unwrap_or_else(|| panic!("emitted classes: {:?}", run.emit_error()));

        let (_, facade_bytes) = classes
            .iter()
            .find(|(name, _)| name == "NothingFacadeKt")
            .expect("NothingFacadeKt class");
        let same_class_code =
            read_method_code(facade_bytes, "sameFacadeNever", "()Ljava/lang/Void;")
                .expect("sameFacadeNever");
        assert_eq!(
            same_class_code.code.last().copied(),
            Some(0xb0),
            "direct same-class getstatic Nothing read must return normally with areturn"
        );

        let (_, reader_bytes) = classes
            .iter()
            .find(|(name, _)| name == "Reader")
            .expect("Reader class");
        let never_code =
            read_method_code(reader_bytes, "readNever", "()Ljava/lang/Void;").expect("readNever");
        assert_eq!(
            &never_code.code[..4],
            &[0xb8, never_code.code[1], never_code.code[2], 0x57],
            "invoked Nothing accessor must immediately pop its erased Void result"
        );
        assert_eq!(
            never_code.code.last().copied(),
            Some(0xbf),
            "invoked Nothing accessor must terminate with athrow (KotlinNothingValueException)"
        );

        let nullable_code =
            read_method_code(reader_bytes, "readNullableNever", "()Ljava/lang/Void;")
                .expect("readNullableNever");
        assert_eq!(
            nullable_code.code.last().copied(),
            Some(0xb0),
            "nullable Nothing? accessor must return normally with areturn"
        );
    }
}
