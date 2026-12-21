//! Keep source offsets for module annotation values the compiler copies into another file.

use crate::diag::kotlinc_offsets::Utf16Offsets;
use crate::fir::{
    DeclarationId, DefaultArgumentStore, InlineBodyStore, OriginStore, ResolvedModuleIndex,
    SourceFileId,
};
use crate::fx_hash::HashMap;
use crate::ir::IrFile;
use crate::types::TypeName;

#[derive(Clone)]
struct DefaultOffset {
    parameter: usize,
    source: SourceFileId,
    unit: u32,
}

pub(in crate::compiler) struct SourceAnnotationDefaults {
    values: HashMap<DeclarationId, Box<[DefaultOffset]>>,
    by_classifier: HashMap<TypeName, Box<[DefaultOffset]>>,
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
        let mut by_classifier = HashMap::default();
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
                if let Some(classifier) = index
                    .declaration_anchor(declaration)
                    .and_then(|anchor| anchor.owner)
                    .and_then(|owner| index.classifier_header(owner))
                    .map(|header| header.classifier)
                {
                    by_classifier.insert(classifier, offsets.clone());
                }
                values.insert(declaration, offsets);
            }
        }
        Self {
            values,
            by_classifier,
        }
    }

    pub(super) fn place_copied_defaults(&self, ir: &mut IrFile, source: SourceFileId, text: &str) {
        let mut positions = Vec::new();
        for (expression, annotation) in &ir.annotation_constructions {
            let Some(offsets) = ir
                .module_constructions
                .selected
                .get(expression)
                .and_then(|declaration| self.values.get(declaration))
                .or_else(|| self.by_classifier.get(&annotation.interface))
            else {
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
        if !positions.is_empty() {
            let offsets = Utf16Offsets::new(text);
            for (value, unit) in positions {
                ir.set_source_line(value, copied_line(&offsets, unit));
            }
        }
    }
}

/// Kotlin reinterprets the copied UTF-16 position in the file emitting the default.
fn copied_line(destination: &Utf16Offsets, unit: u32) -> u32 {
    destination.line_for_unit(unit) + 1
}
