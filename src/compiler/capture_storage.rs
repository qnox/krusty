//! Retire unread physical capture storage after complete source lowering.
//! Which classes a source file alone owns, and when nothing more will read them.

use crate::fx_hash::HashSet;
use crate::ir::{ClassId, IrFile};

#[cfg(test)]
mod tests;

#[cfg(test)]
use crate::fir::ClassCaptureIdentity;
#[cfg(test)]
use crate::ir::{IrCtorParameterProvenance, IrExpr, IrLocalPropertyLayout};

/// Source-local ownership stays exact even when dependency/inline payloads share this IR file.
pub(super) fn source_owners(
    ir: &IrFile,
    index: &crate::fir::ResolvedModuleIndex,
    source: crate::fir::SourceFileId,
) -> HashSet<ClassId> {
    ir.checked_classifier_classes
        .iter()
        .filter_map(|(&declaration, &class)| {
            let header = index.declaration_header(declaration)?;
            if header.kind != crate::fir::DeclarationKind::Classifier
                || !(header.flags.has(crate::fir::DeclarationFlags::LOCAL_CLASS)
                    || header
                        .flags
                        .has(crate::fir::DeclarationFlags::ANONYMOUS_OBJECT))
            {
                return None;
            }
            let mut owner = Some(declaration);
            let mut seen = HashSet::default();
            while let Some(declaration) = owner {
                if !seen.insert(declaration) {
                    return None;
                }
                let anchor = index.declaration_anchor(declaration)?;
                let header = index.declaration_header(declaration)?;
                if anchor.source != source || header.flags.has(crate::fir::DeclarationFlags::INLINE)
                {
                    return None;
                }
                owner = anchor.owner;
            }
            Some(class)
        })
        .collect()
}

/// Only the completed-source handoff calls this after plugin source/runtime publication.
pub(super) fn retire(
    ir: &mut IrFile,
    plugins: &crate::plugins::registry::NativePlugins,
    source_owners: &HashSet<ClassId>,
) {
    // Enabled extensions still synthesize consumers in complete_enabled at target lowering, so
    // plugin completion retires their files' storage once it has run.
    let captures = ir.authentic_captures(source_owners);
    if plugins.is_empty() {
        ir.retire_unread_capture_storage(&captures);
    } else {
        ir.deferred_capture_storage = captures;
    }
}
