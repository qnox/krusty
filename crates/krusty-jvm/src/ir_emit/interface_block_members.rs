//! What an interface publishes for its `companion { … }` block properties: the `<clinit>` that
//! stores them around its companion object, and the compiler-default accessors that stand among
//! its declared members.

use super::member_schedule::{source_ordered_members, SourceOrderedMember};
use super::static_fields::{self, ClassInitializerStep, StaticAccessor};
use super::*;

/// Emit an interface `<clinit>`'s stores and companion steps in the order a class uses: the block
/// properties written before the companion object are stored before `$$INSTANCE` is read, which is
/// what runs the companion's own initializer. An interface companion keeps that body on the
/// companion object.
pub(super) fn emit_clinit_steps(
    emitter: &mut Emitter<'_>,
    c: &IrClass,
    fq_name: &str,
    statics: &[(u32, &krusty::ir::IrStatic, krusty::ir::ExprId)],
    clinit: &mut CodeBuilder,
    clinit_lines: &mut Vec<(u16, u32)>,
) {
    let ir = emitter.ir;
    let companion_initializer = ir.companion_clinit_body(c.fq_name);
    for step in static_fields::class_initializer_steps(ir, statics) {
        match step {
            ClassInitializerStep::ConstructCompanion => {
                emit_companion_init(emitter.cw, clinit, fq_name, c);
            }
            ClassInitializerStep::CompanionBody => {
                if let Some(body) = companion_initializer {
                    emitter.emit_companion_clinit_body(c, fq_name, body, clinit, clinit_lines);
                }
            }
            ClassInitializerStep::Store(static_index, s) => {
                let Some(init) = static_fields::clinit_initializer(ir, s) else {
                    continue;
                };
                emitter.emit_interface_clinit_store(c, static_index, init, clinit, clinit_lines);
            }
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
        let accessors = source_ordered_members(ir, c, None)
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

    /// Emit the accessors written before the declared function at source position `before`.
    pub(super) fn emit_before(
        &mut self,
        before: u32,
        ir: &IrFile,
        fq_name: &str,
        cw: &mut ClassWriter,
        env: &EmitEnv<'_>,
        param_assertions: bool,
    ) {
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
        self.emit_before(u32::MAX, ir, fq_name, cw, env, param_assertions);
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
