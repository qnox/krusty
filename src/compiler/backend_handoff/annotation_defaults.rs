//! Keep source offsets for module annotation values the compiler copies into another file.

use crate::diag::kotlinc_offsets::Utf16Offsets;
use crate::fir::{
    DeclarationId, DefaultArgumentStore, InlineBodyStore, OriginStore, ResolvedModuleIndex,
    SourceFileId,
};
use crate::fx_hash::HashMap;
use crate::ir::IrFile;
use crate::types::TypeName;

struct DefaultOffset {
    parameter: usize,
    source: SourceFileId,
    unit: u32,
}

pub(in crate::compiler) struct SourceAnnotationDefaults {
    values: HashMap<DeclarationId, Box<[DefaultOffset]>>,
    classes: Vec<(TypeName, DeclarationId)>,
}

impl SourceAnnotationDefaults {
    pub(in crate::compiler) fn collect<'a>(
        index: &ResolvedModuleIndex,
        defaults: &mut DefaultArgumentStore,
        inline_bodies: &mut InlineBodyStore,
        origins: &OriginStore,
        source_text: impl Fn(SourceFileId) -> Option<&'a str>,
    ) -> Self {
        let mut source_offsets = HashMap::default();
        let mut line_at = |origin, destination, byte| {
            let text =
                |source| source_text(source).expect("a copied default's file has source text");
            let unit = source_offsets
                .entry(origin)
                .or_insert_with(|| Utf16Offsets::new(text(origin)))
                .unit(byte);
            let destination_offsets = source_offsets
                .entry(destination)
                .or_insert_with(|| Utf16Offsets::new(text(destination)));
            copied_line(destination_offsets, unit)
        };
        for body in defaults
            .default_bodies_mut()
            .chain(inline_bodies.default_bodies_mut())
        {
            body.place_copied_debug_lines(&mut line_at);
        }
        let mut values = HashMap::default();
        let mut classes = Vec::new();
        for callable in index.annotation_constructor_callables() {
            let Some(declaration) = index.callable(callable).map(|header| header.declaration)
            else {
                continue;
            };
            let mut offsets = Vec::new();
            for body in defaults.bodies(callable) {
                for default in body.default_values() {
                    let Some((source, span)) = body
                        .expr(default.value)
                        .and_then(|node| origins.source_span(node.origin))
                    else {
                        continue;
                    };
                    let Some(text) = source_text(source) else {
                        continue;
                    };
                    let source_offsets = source_offsets
                        .entry(source)
                        .or_insert_with(|| Utf16Offsets::new(text));
                    offsets.push(DefaultOffset {
                        parameter: default.parameter as usize,
                        source,
                        unit: source_offsets.unit(span.lo),
                    });
                }
            }
            let offsets = offsets.into_boxed_slice();
            if !offsets.is_empty() {
                values.insert(declaration, offsets);
                let owner = index
                    .declaration_anchor(declaration)
                    .and_then(|anchor| anchor.owner)
                    .and_then(|owner| index.classifier_header(owner));
                if let Some(owner) = owner {
                    classes.push((owner.classifier, declaration));
                }
            }
        }
        Self { values, classes }
    }

    pub(super) fn place_copied_defaults(
        &self,
        ir: &mut IrFile,
        source: SourceFileId,
        text: &str,
    ) -> Result<(), TypeName> {
        let mut positions = Vec::new();
        for (expression, annotation) in &ir.annotation_constructions {
            if annotation.external {
                continue;
            }
            let Some(declaration) = ir.module_constructions.selected.get(expression) else {
                return Err(annotation.interface);
            };
            let Some(offsets) = self.values.get(declaration) else {
                continue;
            };
            if ir.class_ctor_defaults_name(annotation.interface).is_some() {
                continue;
            }
            for default in offsets.iter().filter(|default| default.source != source) {
                if let Some(value) = annotation
                    .defaults
                    .get(default.parameter)
                    .copied()
                    .flatten()
                {
                    positions.push((value, default.unit));
                }
            }
        }
        // A JVM annotation implementation belongs to its construction file. kotlinc keeps the
        // copied default's offset and interprets it against that file's line table.
        if positions.is_empty() && self.classes.is_empty() {
            return Ok(());
        }
        let offsets = Utf16Offsets::new(text);
        for (value, unit) in positions {
            ir.set_source_line(value, copied_line(&offsets, unit));
        }
        for (class, declaration) in &self.classes {
            let mut lines = Vec::new();
            for default in self.values[declaration]
                .iter()
                .filter(|default| default.source != source)
            {
                if lines.len() <= default.parameter {
                    lines.resize(default.parameter + 1, None);
                }
                lines[default.parameter] = Some(copied_line(&offsets, default.unit));
            }
            if !lines.is_empty() {
                ir.module_constructions
                    .copied_annotation_default_lines
                    .insert(*class, lines);
            }
        }
        Ok(())
    }
}

/// Kotlin reinterprets the copied UTF-16 position in the file emitting the default.
fn copied_line(destination: &Utf16Offsets, unit: u32) -> u32 {
    destination.line_for_unit(unit) + 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{IrAnnotationConstruction, IrConst, IrExpr};
    use crate::libraries::AnnotationArgumentProvenance;
    use crate::types::{type_name, Ty};

    fn construction_with_default(
        ir: &mut IrFile,
        interface: TypeName,
        external: bool,
    ) -> (crate::ir::ExprId, crate::ir::ExprId) {
        let default_expr = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
        let construction = ir.add_expr(IrExpr::New {
            internal: interface,
            args: Vec::new(),
            ctor_params: None,
            declared_params: None,
            ctor_desc: None,
            external_target: None,
            defaults: Box::new([0]),
            default_prefix_count: 0,
        });
        ir.annotation_constructions.insert(
            construction,
            IrAnnotationConstruction {
                interface,
                members: vec![("value".into(), Ty::Int)],
                arguments: AnnotationArgumentProvenance::from_selected(1, &[], &[0]).unwrap(),
                defaults: vec![Some(default_expr)],
                scopes: vec![None],
                external,
            },
        );
        (construction, default_expr)
    }

    #[test]
    fn missing_module_constructor_selection_is_an_error() {
        let interface = type_name("sample/Marker");
        let declaration = DeclarationId::from_raw(10);
        let mut values = HashMap::default();
        values.insert(
            declaration,
            vec![DefaultOffset {
                parameter: 0,
                source: SourceFileId::from_raw(0),
                unit: 0,
            }]
            .into_boxed_slice(),
        );
        let defaults = SourceAnnotationDefaults {
            values,
            classes: Vec::new(),
        };
        let mut ir = IrFile::default();
        construction_with_default(&mut ir, interface, false);

        assert_eq!(
            defaults.place_copied_defaults(&mut ir, SourceFileId::from_raw(1), "\nmarker"),
            Err(interface)
        );
    }

    #[test]
    fn external_construction_without_module_selection_is_allowed() {
        let defaults = SourceAnnotationDefaults {
            values: HashMap::default(),
            classes: Vec::new(),
        };
        let mut ir = IrFile::default();
        construction_with_default(&mut ir, type_name("dep/Marker"), true);

        assert_eq!(
            defaults.place_copied_defaults(&mut ir, SourceFileId::from_raw(1), "\nmarker"),
            Ok(())
        );
    }

    #[test]
    fn module_construction_uses_selected_declaration_for_copied_default_lines() {
        let interface = type_name("sample/Marker");
        let declaration = DeclarationId::from_raw(10);
        let mut values = HashMap::default();
        values.insert(
            declaration,
            vec![DefaultOffset {
                parameter: 0,
                source: SourceFileId::from_raw(0),
                unit: 4,
            }]
            .into_boxed_slice(),
        );
        let defaults = SourceAnnotationDefaults {
            values,
            classes: Vec::new(),
        };
        let mut ir = IrFile::default();
        let (construction, default_expr) = construction_with_default(&mut ir, interface, false);
        ir.module_constructions
            .selected
            .insert(construction, declaration);

        assert_eq!(
            defaults.place_copied_defaults(&mut ir, SourceFileId::from_raw(1), "a\nb\ncde"),
            Ok(())
        );
        assert_eq!(ir.source_line(default_expr), Some(3));
    }
}
