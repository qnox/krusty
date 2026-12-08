//! Where a class's `Companion` field and static fields stand among its instance fields.
//!
//! Before 2.5 kotlinc's field table leads with the `Companion` field and puts the class's statics
//! after the instance fields. From 2.5 it writes every field in program order
//! ([`Quirk::CompanionFieldLeadsFieldTable`]).
//!
//! [`Quirk::CompanionFieldLeadsFieldTable`]: krusty::kotlin_version::Quirk::CompanionFieldLeadsFieldTable

use super::static_fields::{self, CompanionStatics};
use super::*;

/// The field-table layout of one class's `Companion` field and statics: `None` when there is
/// nothing to interleave, because the class has no companion object or its `Companion` field
/// already leads the table and its statics follow the instance fields.
pub(super) struct FieldTable<'ir>(Option<ProgramOrderStatics<'ir>>);

impl<'ir> FieldTable<'ir> {
    /// Choose `c`'s layout. A `Companion` field that leads the table is declared now: its pool
    /// entries still intern late (the `<clinit>` body's `putstatic` introduces them; the field visit
    /// dedups).
    pub(super) fn begin(ir: &'ir IrFile, c: &IrClass, fq_name: &str, cw: &mut ClassWriter) -> Self {
        let Some(companion) = c.companion_class else {
            return Self(None);
        };
        if ir
            .reference
            .has(krusty::kotlin_version::Quirk::CompanionFieldLeadsFieldTable)
        {
            let desc = format!("L{};", companion.render());
            let field = (
                companion_field_access(ir, c, companion),
                crate::companion_storage::field_name(c.fq_name, companion),
                desc.as_str(),
            );
            cw.add_field_late_leading(field, None, Some("Lorg/jetbrains/annotations/NotNull;"));
            return Self(None);
        }
        let companion_id = ir.class_id_by_name(companion).unwrap_or_else(|| {
            panic!(
                "the companion `{}` of `{fq_name}` has no class declaration",
                companion.render()
            )
        });
        // A synthesized companion is appended to the owner's declarations. Its inventory position
        // is anchored on the owner for declaration lookup, not a written property boundary.
        let order = if ir.class_diagnostic_span(companion_id).is_some() {
            ir.class_source_order(companion_id)
                .expect("a written companion retains its source order")
        } else {
            u32::MAX
        };
        Self(Some(ProgramOrderStatics::new(
            ir, c, fq_name, companion, order,
        )))
    }

    /// Declare what stands before instance field `field`.
    pub(super) fn before_instance_field(
        &mut self,
        ir: &IrFile,
        c: &IrClass,
        field: &krusty::ir::IrField,
        signature_formatter: &JvmSignatureFormatter<'_>,
        cw: &mut ClassWriter,
    ) {
        if let (Some(statics), Some(order)) = (self.0.as_mut(), field.source_order) {
            statics.declare_before(ir, c, Some(order), signature_formatter, cw);
        }
    }

    /// Declare what follows the last instance field, then the class's other statics.
    pub(super) fn declare_statics(
        mut self,
        ir: &IrFile,
        run: &EmitRun,
        c: &IrClass,
        fq_name: &str,
        signature_formatter: &JvmSignatureFormatter<'_>,
        cw: &mut ClassWriter,
    ) {
        let companion_statics = match self.0.as_mut() {
            None => CompanionStatics::AfterInstanceFields,
            Some(statics) => {
                statics.declare_before(ir, c, None, signature_formatter, cw);
                CompanionStatics::InProgramOrder
            }
        };
        static_fields::declare(
            ir,
            run,
            c,
            fq_name,
            companion_statics,
            signature_formatter,
            cw,
        );
    }

    /// Declare the enum's remaining companion and class statics before its generated constants.
    pub(super) fn declare_enum_statics(
        mut self,
        ir: &IrFile,
        c: &IrClass,
        fq_name: &str,
        signature_formatter: &JvmSignatureFormatter<'_>,
        cw: &mut ClassWriter,
    ) {
        match self.0.as_mut() {
            Some(statics) => statics.declare_before(ir, c, None, signature_formatter, cw),
            None => static_fields::emit_enum_static_fields(ir, c, fq_name, signature_formatter, cw),
        }
    }
}

/// The `Companion` field and the static fields of a class with a companion object, declared in
/// program order among its instance fields, as kotlinc 2.5 writes them: the `Companion` field where
/// the `companion object` is declared, and each static where its property is.
struct ProgramOrderStatics<'ir> {
    companion: Option<(TypeName, u32)>,
    statics: std::collections::VecDeque<(u32, &'ir krusty::ir::IrStatic)>,
}

impl<'ir> ProgramOrderStatics<'ir> {
    fn new(
        ir: &'ir IrFile,
        c: &IrClass,
        fq_name: &str,
        companion: TypeName,
        companion_order: u32,
    ) -> Self {
        let mut statics = static_fields::owner_statics(ir, c, fq_name);
        statics.sort_by_key(|(index, property)| (property.source_order, *index));
        Self {
            companion: Some((companion, companion_order)),
            statics: statics.into(),
        }
    }

    /// Declare the fields written before `order`, every remaining one when `order` is `None`.
    fn declare_before(
        &mut self,
        ir: &IrFile,
        c: &IrClass,
        order: Option<u32>,
        signature_formatter: &JvmSignatureFormatter<'_>,
        cw: &mut ClassWriter,
    ) {
        let before = |position: u32| order.is_none_or(|order| position < order);
        loop {
            let next_static = self
                .statics
                .front()
                .map(|(_, property)| property.source_order)
                .filter(|&position| before(position));
            let companion = self.companion.filter(|&(_, position)| before(position));
            match (companion, next_static) {
                (Some((companion, position)), next) if next.is_none_or(|next| position <= next) => {
                    self.companion = None;
                    companion_field::declare_companion_field(ir, c, companion, cw);
                }
                (_, Some(_)) => {
                    let (static_index, property) =
                        self.statics.pop_front().expect("a static stands next");
                    static_fields::declare_static(
                        ir,
                        c,
                        signature_formatter,
                        cw,
                        static_index,
                        property,
                    );
                }
                _ => break,
            }
        }
    }
}
