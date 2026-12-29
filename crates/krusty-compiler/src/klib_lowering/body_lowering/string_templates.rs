//! String templates.
//!
//! A KLIB serializes a source template as one concatenation of its parts: its literal text as
//! `String` constants and its interpolated values. Checked FIR lowering lowers the same template
//! as a concatenation of the same parts, each run of literal text one `String` constant it
//! creates itself, and each value lowered as written. A template of literal text alone is its
//! constant value, as checked FIR lowering folds it.

use super::{constant_value, mismatch, unsupported, BodyLowering, Lowered};
use crate::fir::FirConstant;
use crate::ir::{ExprId, IrConst, IrExpr};
use crate::kt_string::KtStringBuf;
use crate::metadata::klib_ir::tree::{KlibIrExprId, KlibIrExprKind};
use crate::metadata::klib_ir::KlibIrConstant;
use crate::types::Ty;

impl BodyLowering<'_> {
    pub(super) fn string_template(&mut self, parts: &[KlibIrExprId], ty: Ty) -> Lowered<ExprId> {
        if ty != Ty::String {
            return Err(mismatch("a string template is not typed `String`"));
        }
        let mut lowered = Vec::with_capacity(parts.len());
        let mut text: Option<String> = None;
        let mut values = 0;
        self.template_parts(parts, &mut text, &mut lowered, &mut values)?;
        if values == 0 {
            // A template of literal text alone, which kotlinc keeps for `"a" + "b"` as one folded
            // literal, is its constant value, as checked FIR lowering folds it.
            let text = text.unwrap_or_default();
            return Ok(self
                .ir
                .add_expr(IrExpr::Const(IrConst::String(text.into()))));
        }
        self.flush_text(&mut text, &mut lowered);
        Ok(self.ir.add_expr(IrExpr::StringConcat(
            lowered,
            crate::ir::IrConcatForm::Template,
        )))
    }

    /// Lower `parts` into `lowered`, joining runs of literal text in `text` and counting the
    /// values. A nested template, which a KLIB keeps for a template concatenated with another
    /// string (`"a$b. " + "c"`), is flattened into the outer one, as checked FIR lowering
    /// flattens it.
    fn template_parts(
        &mut self,
        parts: &[KlibIrExprId],
        text: &mut Option<String>,
        lowered: &mut Vec<ExprId>,
        values: &mut usize,
    ) -> Lowered<()> {
        for part in parts {
            match &self.arena.expr(*part).kind {
                KlibIrExprKind::Const(KlibIrConstant::String(literal)) => {
                    text.get_or_insert_with(String::new).push_str(literal);
                }
                KlibIrExprKind::Const(constant) => {
                    // Checked FIR lowering folds a constant into the literal text around it.
                    let ty = self.ty(self.arena.expr(*part), "a template constant")?;
                    let folded = self.constant_text(constant, ty)?;
                    text.get_or_insert_with(String::new).push_str(&folded);
                }
                KlibIrExprKind::StringConcat(nested) => {
                    self.template_parts(nested, text, lowered, values)?;
                }
                _ => {
                    self.flush_text(text, lowered);
                    lowered.push(self.expression(*part)?);
                    *values += 1;
                }
            }
        }
        Ok(())
    }

    /// The `toString()` text of a template's non-`String` constant of type `ty`, which checked FIR
    /// lowering folds into the literal text around it by the same rule. An unsigned constant is
    /// read through the constant normalization that gives it its unsigned bits. A floating
    /// constant is text at run time on a target that renders it so, and a lone surrogate is no
    /// text a `String` carries.
    fn constant_text(&self, constant: &KlibIrConstant, ty: Ty) -> Lowered<String> {
        let (value, ty) = constant_value(constant, ty)?;
        let value = match value {
            IrConst::Null => FirConstant::Null,
            IrConst::Boolean(value) => FirConstant::Boolean(value),
            IrConst::Char(value) => FirConstant::Char(value),
            IrConst::Byte(value) => FirConstant::Int(i64::from(value)),
            IrConst::Short(value) => FirConstant::Int(i64::from(value)),
            IrConst::Int(value) => FirConstant::Int(i64::from(value)),
            IrConst::Long(value) => FirConstant::Long(value),
            IrConst::UByte(value) => FirConstant::UInt(i64::from(value)),
            IrConst::UShort(value) => FirConstant::UInt(i64::from(value)),
            IrConst::UInt(value) => FirConstant::UInt(i64::from(value)),
            IrConst::ULong(value) => FirConstant::ULong(value as i64),
            IrConst::Float(_) | IrConst::Double(_) if self.ir.floating_point_text_at_run_time => {
                return unsupported("a string template with a floating constant");
            }
            IrConst::Float(value) => FirConstant::Float(value),
            IrConst::Double(value) => FirConstant::Double(value),
            _ => return unsupported("a string template with a constant of another type"),
        };
        let mut buffer = KtStringBuf::new();
        crate::fir::push_constant_text(&value, ty, &mut buffer)
            .ok_or_else(|| mismatch("a template constant has no text"))?;
        buffer
            .finish()
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| mismatch("a template constant is a lone surrogate"))
    }

    /// The literal text read since the last value, as one constant part; empty text is no part.
    fn flush_text(&mut self, text: &mut Option<String>, lowered: &mut Vec<ExprId>) {
        if let Some(text) = text.take().filter(|text| !text.is_empty()) {
            lowered.push(
                self.ir
                    .add_expr(IrExpr::Const(IrConst::String(text.into()))),
            );
        }
    }
}
