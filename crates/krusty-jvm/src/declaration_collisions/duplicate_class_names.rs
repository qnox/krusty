//! Source classifiers that take one JVM class name, as local classes of one name in sibling blocks
//! of a function do. kotlinc reports the clash at each of their declarations.

use krusty::diag::{names, DiagSink, Span};
use krusty::fx_hash::HashMap;
use krusty::ir::{ClassId, IrFile};
use krusty::types::TypeName;

/// The named declarations of one JVM class name, in source order.
type Declarations<'a> = Vec<(Span, &'a str)>;

/// Report every local classifier declaration whose JVM name another one takes too. Runs on the
/// realized names, before any pass indexes the file's classes by them.
pub(crate) fn report(ir: &IrFile, diags: &mut DiagSink) -> Result<(), ()> {
    let mut declarations = ir
        .local_class_name_provenance
        .iter()
        // A generated name carries an ordinal; only a written one can be declared twice.
        .filter(|(_, provenance)| provenance.ordinal.is_none())
        .filter_map(|(&class, provenance)| {
            let span = ir.class_diagnostic_span(class)?;
            Some((span, class, provenance.segments.last()?.as_str()))
        })
        .collect::<Vec<(Span, ClassId, &str)>>();
    declarations.sort_unstable_by_key(|(span, class, _)| (span.lo, *class));
    let mut by_name: HashMap<TypeName, Declarations<'_>> = HashMap::default();
    for &(span, class, source_name) in &declarations {
        by_name
            .entry(ir.classes[class as usize].fq_name_id())
            .or_default()
            .push((span, source_name));
    }
    let mut clashed = false;
    for &(span, class, _) in &declarations {
        let name = ir.classes[class as usize].fq_name_id();
        let group = &by_name[&name];
        if group.len() < 2 {
            continue;
        }
        clashed = true;
        // However many declarations share the name, kotlinc's message names two of them.
        let sources = group
            .iter()
            .take(2)
            .map(|(_, source)| *source)
            .collect::<Vec<_>>();
        diags.error_named(
            span,
            names::DUPLICATE_CLASS_NAMES,
            format!(
                "Duplicate JVM class name '{}' generated from: {}",
                name.render(),
                sources.join(", ")
            ),
        );
    }
    if clashed {
        Err(())
    } else {
        Ok(())
    }
}
