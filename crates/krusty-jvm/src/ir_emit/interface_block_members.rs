//! What an interface publishes for its `companion { … }` block properties: the `<clinit>` that
//! stores them around its companion object, and the compiler-default accessors that stand among
//! its declared members.

use super::member_schedule::{source_ordered_members, SourceOrderedMember};
use super::static_fields::{self, ClassInitializerStep, StaticAccessor};
use super::*;

/// The statics an interface's `<clinit>` stores itself: the ones it owns that do not live in its
/// storage classes, with an initializer to run.
pub(super) fn clinit_statics<'ir>(
    ir: &'ir IrFile,
    fq_name: &str,
) -> Vec<(u32, &'ir krusty::ir::IrStatic, krusty::ir::ExprId)> {
    ir.statics
        .iter()
        .enumerate()
        .filter(|(index, s)| {
            s.owner_matches(fq_name)
                && !companion_blocks::in_interface_storage_class(ir, *index as u32)
        })
        .filter_map(|(index, s)| Some((index as u32, s, static_fields::clinit_initializer(ir, s)?)))
        .collect()
}

/// Expression roots emitted inside an interface's `<clinit>`: its direct static initializers
/// plus any companion `init` body emitted alongside them.
pub(super) fn clinit_roots<'a>(
    ir: &'a IrFile,
    class: &IrClass,
    statics: &'a [(u32, &'a krusty::ir::IrStatic, krusty::ir::ExprId)],
) -> impl Iterator<Item = ExprId> + 'a {
    statics
        .iter()
        .map(|&(_, _, init)| init)
        .chain(ir.companion_clinit_body(class.fq_name))
}

/// Whether the interface itself has initialization to run.
pub(super) fn needs_clinit(
    ir: &IrFile,
    class: &IrClass,
    has_statics: bool,
    has_delegated_property_array: bool,
) -> bool {
    class.companion_class.is_some()
        || has_statics
        || has_delegated_property_array
        || companion_blocks::has_interface_storage(ir, class)
}

/// Emit an interface `<clinit>`'s stores and companion steps in the order a class uses: the block
/// properties written before the companion object run before `$$INSTANCE` is read. Those written
/// after it run after the companion body, wherever that body owns its storage.
pub(super) fn emit_clinit_steps(
    emitter: &mut Emitter<'_>,
    c: &IrClass,
    fq_name: &str,
    statics: &[(u32, &krusty::ir::IrStatic, krusty::ir::ExprId)],
    clinit: &mut CodeBuilder,
    clinit_lines: &mut Vec<(u16, u32)>,
) {
    let ir = emitter.ir;
    // Generated statics initialize after the declared ones, as a class `<clinit>` does.
    let mut statics = statics.to_vec();
    statics.sort_by_key(|&(_, s, _)| s.source_order == u32::MAX);
    let companion_initializer = ir.companion_clinit_body(c.fq_name);
    for step in static_fields::class_initializer_steps(ir, &statics) {
        let terminal = step.diverges(emitter, companion_initializer);
        match step {
            ClassInitializerStep::ConstructCompanion => {
                // The storage classes of the stored block properties initialize around the
                // companion object, by where those properties are written.
                companion_blocks::emit_interface_storage_initialization(
                    ir,
                    c,
                    companion_blocks::StorageGroup::BeforeCompanion,
                    emitter.cw,
                    clinit,
                );
                emit_companion_init(emitter.cw, clinit, fq_name, c);
            }
            ClassInitializerStep::CompanionBody => {
                if let Some(body) = companion_initializer {
                    emitter.emit_companion_clinit_body(c, fq_name, body, clinit, clinit_lines);
                }
                if terminal {
                    break;
                }
                companion_blocks::emit_interface_storage_initialization(
                    ir,
                    c,
                    companion_blocks::StorageGroup::AfterCompanion,
                    emitter.cw,
                    clinit,
                );
            }
            ClassInitializerStep::Store(static_index, s) => {
                let Some(init) = static_fields::clinit_initializer(ir, s) else {
                    continue;
                };
                emitter.emit_interface_clinit_store(c, static_index, init, clinit, clinit_lines);
            }
        }
        if terminal {
            break;
        }
    }
}

/// A block property's compiler-default accessor is not a declared function. The class member
/// schedule emits it; an interface publishes the same accessor, in that order, or the call sites
/// that name `getX` link to a method the interface never declared.
pub(super) struct DefaultAccessors {
    accessors: Vec<(u32, u32, StaticAccessor)>,
    next: usize,
}

impl DefaultAccessors {
    pub(super) fn new(ir: &IrFile, c: &IrClass) -> Self {
        let accessors = source_ordered_members(ir, c, None, None)
            .into_iter()
            .filter_map(|member| match member {
                SourceOrderedMember::StaticDefaultAccessor(index, accessor) => {
                    Some((ir.statics[index as usize].source_order, index, accessor))
                }
                _ => None,
            })
            .collect();
        Self { accessors, next: 0 }
    }

    /// Emit the accessors written before the declared function `function`.
    pub(super) fn emit_before(
        &mut self,
        function: u32,
        ir: &IrFile,
        fq_name: &str,
        cw: &mut ClassWriter,
        env: &EmitEnv<'_>,
        param_assertions: bool,
    ) {
        let before = ir
            .facts(function)
            .source_order
            .as_ref()
            .copied()
            .unwrap_or(u32::MAX);
        while let Some(&(source_order, index, accessor)) = self.accessors.get(self.next) {
            if source_order >= before {
                break;
            }
            static_fields::emit_default_static_accessor(
                ir,
                fq_name,
                cw,
                env,
                param_assertions,
                index,
                accessor,
            );
            self.next += 1;
        }
    }

    /// Emit the accessors no declared function follows.
    pub(super) fn emit_rest(
        &mut self,
        ir: &IrFile,
        fq_name: &str,
        cw: &mut ClassWriter,
        env: &EmitEnv<'_>,
        param_assertions: bool,
    ) {
        while let Some(&(_, index, accessor)) = self.accessors.get(self.next) {
            static_fields::emit_default_static_accessor(
                ir,
                fq_name,
                cw,
                env,
                param_assertions,
                index,
                accessor,
            );
            self.next += 1;
        }
    }
}
