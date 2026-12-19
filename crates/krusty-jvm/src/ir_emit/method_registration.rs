//! Guarded classfile method registration so emission failures decline before stack-frame
//! computation.

use super::{ClassWriter, CodeBuilder, EmitRun};

impl EmitRun {
    /// Register a finished method body unless this compilation pass has already failed.
    ///
    /// Returns `false` when emission has failed, skipping `ClassWriter`'s eager frame
    /// computation over an intentionally incomplete operand stack.
    pub(super) fn add_method(
        &self,
        cw: &mut ClassWriter,
        access: u16,
        name: &str,
        desc: &str,
        code: &CodeBuilder,
    ) -> bool {
        if self.emission_failed() {
            return false;
        }
        cw.add_method(access, name, desc, code);
        true
    }

    /// Register a finished method body and generic signature unless this pass has already failed.
    pub(super) fn add_method_sig(
        &self,
        cw: &mut ClassWriter,
        access: u16,
        name: &str,
        desc: &str,
        code: &CodeBuilder,
        signature: Option<&str>,
    ) -> bool {
        if self.emission_failed() {
            return false;
        }
        cw.add_method_sig(access, name, desc, code, signature);
        true
    }

    /// Finalize locals/labels and register a method body unless this pass has already failed.
    pub(super) fn finish_code<const ACCESS: u16>(
        &self,
        cw: &mut ClassWriter,
        name: &str,
        desc: &str,
        code: &mut CodeBuilder,
        locals: u16,
    ) -> bool {
        self.finish_code_sig::<ACCESS>(cw, name, desc, code, locals, None)
    }

    /// Finalize locals/labels and register a method body with an optional generic signature.
    pub(super) fn finish_code_sig<const ACCESS: u16>(
        &self,
        cw: &mut ClassWriter,
        name: &str,
        desc: &str,
        code: &mut CodeBuilder,
        locals: u16,
        signature: Option<&str>,
    ) -> bool {
        code.ensure_locals(locals);
        code.link();
        self.add_method_sig(cw, ACCESS, name, desc, code, signature)
    }
}

#[cfg(test)]
mod tests {
    use super::super::invariant_tests::emit_for_test;
    use super::EmitRun;
    use krusty::ir::{IrExpr, IrFile};
    use krusty::types::Ty;

    #[test]
    fn failed_primary_constructor_emission_declines_without_computing_frames() {
        let mut ir = IrFile::default();
        let mut broken = krusty::ir::test_support::blank_class("demo/Broken");
        broken.declaration_name = Some(krusty::types::ClassifierDeclarationName::TopLevel {
            package: krusty::types::type_name("demo"),
            name: "Broken".into(),
        });
        broken.fields.push(krusty::ir::IrField::new(
            "x".into(),
            Ty::obj("kotlin/reflect/KClass"),
        ));
        broken.has_primary_ctor = true;
        let class = ir.add_class(broken);
        let receiver = ir.add_expr(IrExpr::GetValue(0));
        let bad_value = ir.add_expr(IrExpr::KClassLiteral {
            classifier: None,
            value: None,
            type_argument: false,
        });
        let write = ir.add_expr(IrExpr::SetField {
            receiver,
            class,
            index: 0,
            value: bad_value,
        });
        let init_body = ir.add_expr(IrExpr::Block {
            stmts: vec![write],
            value: None,
        });
        ir.classes[class as usize].init_body = Some(init_body);
        krusty::metadata::class_declarations::record_all(&mut ir);

        let run = EmitRun::default();
        assert!(
            emit_for_test(&ir, "demo/BrokenKt", &run).is_none(),
            "failed primary constructor emission must decline cleanly without Unsteppable frame panic",
        );
        assert_eq!(
            run.emit_error().as_deref(),
            Some("checked class literal has an invalid operand shape"),
        );
    }

    #[test]
    fn failed_facade_clinit_emission_declines_without_computing_frames() {
        let mut ir = IrFile::default();
        let bad_value = ir.add_expr(IrExpr::KClassLiteral {
            classifier: None,
            value: None,
            type_argument: false,
        });
        ir.statics.push(krusty::ir::IrStatic {
            name: "topLevel".to_string(),
            ty: Ty::obj("kotlin/reflect/KClass"),
            init: Some(bad_value),
            is_var: false,
            is_const: false,
            is_lateinit: false,
            owner: None,
            visibility: krusty::types::Visibility::Public,
            erased_declared_ty: None,
            accessors: krusty::ir::IrStaticAccessors::ABSENT,
            line: 0,
            accessor_lines: krusty::ir::IrAccessorLines::default(),
            source_order: 0,
            property_delegate: false,
            deferred: false,
            phase: krusty::ir::IrStaticPhases::default(),
        });

        let run = EmitRun::default();
        assert!(
            emit_for_test(&ir, "demo/FacadeKt", &run).is_none(),
            "failed facade <clinit> emission must decline cleanly without Unsteppable frame panic",
        );
        assert_eq!(
            run.emit_error().as_deref(),
            Some("checked class literal has an invalid operand shape"),
        );
    }
}
