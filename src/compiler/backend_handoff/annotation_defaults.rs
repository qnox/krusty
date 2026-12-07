//! Keep source offsets for module annotation values the compiler copies into another file.

use crate::fir::{
    DeclarationId, DefaultArgumentStore, OriginStore, ResolvedModuleIndex, SourceFileId,
};
use crate::fx_hash::HashMap;
use crate::ir::IrFile;

struct DefaultOffset {
    parameter: usize,
    source: SourceFileId,
    offset: u32,
}

pub(in crate::compiler) struct SourceAnnotationDefaults {
    values: HashMap<DeclarationId, Box<[DefaultOffset]>>,
}

impl SourceAnnotationDefaults {
    pub(in crate::compiler) fn collect(
        index: &ResolvedModuleIndex,
        defaults: &DefaultArgumentStore,
        origins: &OriginStore,
    ) -> Self {
        let values = index
            .annotation_constructor_callables()
            .into_iter()
            .filter_map(|callable| {
                let declaration = index.callable(callable)?.declaration;
                let offsets = defaults
                    .bodies(callable)
                    .flat_map(|body| {
                        body.default_values().iter().filter_map(|default| {
                            let node = body.expr(default.value)?;
                            let (source, span) = origins.source_span(node.origin)?;
                            Some(DefaultOffset {
                                parameter: default.parameter as usize,
                                source,
                                offset: span.lo,
                            })
                        })
                    })
                    .collect::<Box<[_]>>();
                (!offsets.is_empty()).then_some((declaration, offsets))
            })
            .collect();
        Self { values }
    }

    pub(super) fn place_copied_defaults(&self, ir: &mut IrFile, source: SourceFileId, text: &str) {
        let mut positions = Vec::new();
        for (expression, annotation) in &ir.annotation_constructions {
            let Some(offsets) = ir
                .module_constructions
                .selected
                .get(expression)
                .and_then(|declaration| self.values.get(declaration))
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
                    positions.push((value, default.offset));
                }
            }
        }
        // A JVM annotation implementation belongs to its construction file. kotlinc keeps the
        // copied default's offset and interprets it against that file's line table.
        for (value, offset) in positions {
            let (line, _) = crate::diag::line_col(text, offset);
            let line = u32::try_from(line).expect("source line count fits in u32");
            ir.set_source_line(value, line);
        }
    }
}
