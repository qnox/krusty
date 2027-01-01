//! The part of a cast or an `is` a frame answers itself: `null`, and an object of exactly the
//! named class.
//!
//! One descriptor address stands for one classifier, so an object wearing the target's own
//! descriptor passes without walking its supertypes. Every other object is the runtime's to
//! decide, in a cold block. A classifier no object is exactly (an interface or an abstract class)
//! has nothing to compare, and its check stays a call.

use super::super::objects::TYPE_OFFSET;
use super::*;

/// Where one outcome of the test goes, with that block's arguments.
pub(super) type Edge<'e> = (Block, &'e [BlockArg]);

/// End the current block: `null` goes to `null`, an object wearing exactly `descriptor` to
/// `exact`, and every other object to `miss`. Answers the branch of the null test and the block it
/// carries on in, which only that branch reaches.
pub(super) fn branch_on_exact_class(
    builder: &mut FunctionBuilder<'_>,
    object: Value,
    descriptor: Value,
    null: Edge<'_>,
    exact: Edge<'_>,
    miss: Block,
) -> (Inst, Block) {
    let present = builder.create_block();
    let is_null = builder.ins().icmp_imm_s(IntCC::Equal, object, 0);
    let branch = builder.ins().brif(is_null, null.0, null.1, present, &[]);
    builder.switch_to_block(present);
    let class = builder
        .ins()
        .load(types::I64, trusted(), object, TYPE_OFFSET);
    let same = builder.ins().icmp(IntCC::Equal, class, descriptor);
    builder.ins().brif(same, exact.0, exact.1, miss, &[]);
    (branch, present)
}

impl<'a, 'b, 'c> BodyLowering<'a, 'b, 'c> {
    /// Whether an object can wear the descriptor of `target` itself.
    fn has_exact_instances(&self, target: Ty) -> bool {
        if target.non_null() == Ty::Nothing {
            return false;
        }
        let Some(name) = target.non_null().obj_internal() else {
            return true;
        };
        if let Some(class) = self.file.ir.class_id_by_name(name) {
            let class = &self.file.ir.classes[class as usize];
            return !class.is_interface && !class.is_abstract;
        }
        self.file.classifiers.classifier(name).is_none_or(|fact| {
            fact.kind != krusty::libraries::TypeKind::Interface && !fact.is_abstract
        })
    }

    /// Cast `object` to `target` with the runtime's `helper`, `kt_cast` or `kt_cast_non_null`,
    /// calling it only for an object the frame cannot pass itself. Answers the object.
    pub(super) fn cast_call(
        &mut self,
        helper: &str,
        object: Value,
        target: Ty,
        descriptor: DataId,
    ) -> Result<Option<Value>, Unsupported> {
        let descriptor = self.data_address(descriptor);
        if !self.has_exact_instances(target) {
            return self.runtime_call(helper, &[any(), any()], any(), &[object, descriptor]);
        }
        let passed = self.builder.create_block();
        let miss = self.builder.create_block();
        self.builder.set_cold_block(miss);
        // `null` passes a cast to a nullable type, and only the runtime raises for the other.
        let null = if helper == "kt_cast" { passed } else { miss };
        let (branch, present) = branch_on_exact_class(
            self.builder,
            object,
            descriptor,
            (null, &[]),
            (passed, &[]),
            miss,
        );
        self.checks
            .record(branch, dominated_checks::Fact::NotNull(object), present);
        self.continue_in(miss);
        self.runtime_call(helper, &[any(), any()], any(), &[object, descriptor])?;
        self.builder.ins().jump(passed, &[]);
        self.continue_in(passed);
        Ok(Some(object))
    }

    /// Whether `object` is a `target`, `null` answering `admits_null`, asking the runtime only
    /// about an object the frame cannot pass itself.
    pub(super) fn instance_test(
        &mut self,
        object: Value,
        target: Ty,
        descriptor: DataId,
        admits_null: bool,
    ) -> Result<Value, Unsupported> {
        let descriptor = self.data_address(descriptor);
        if !self.has_exact_instances(target) {
            let mut result = self.ask_is_instance(object, descriptor)?;
            if admits_null {
                // `kt_is_instance(null, …)` is false, so `or` the null test in.
                let is_null = self.is_null(object);
                result = self.builder.ins().bor(result, is_null);
            }
            return Ok(result);
        }
        let answered = self.builder.create_block();
        self.builder.append_block_param(answered, types::I8);
        let miss = self.builder.create_block();
        self.builder.set_cold_block(miss);
        let null = self.builder.ins().iconst(types::I8, i64::from(admits_null));
        let yes = self.builder.ins().iconst(types::I8, 1);
        let (branch, present) = branch_on_exact_class(
            self.builder,
            object,
            descriptor,
            (answered, &[BlockArg::Value(null)]),
            (answered, &[BlockArg::Value(yes)]),
            miss,
        );
        self.checks
            .record(branch, dominated_checks::Fact::NotNull(object), present);
        self.continue_in(miss);
        let result = self.ask_is_instance(object, descriptor)?;
        self.builder
            .ins()
            .jump(answered, &[BlockArg::Value(result)]);
        self.continue_in(answered);
        Ok(self.builder.block_params(answered)[0])
    }

    fn ask_is_instance(&mut self, object: Value, descriptor: Value) -> Result<Value, Unsupported> {
        Ok(self
            .runtime_call(
                "kt_is_instance",
                &[any(), any()],
                Ty::Boolean,
                &[object, descriptor],
            )?
            .expect("`kt_is_instance` returns a Boolean"))
    }
}

#[cfg(test)]
mod tests {
    use cranelift_codegen::ir::{types, Function, InstBuilder, Opcode};
    use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};

    use super::branch_on_exact_class;

    /// The path an object of exactly the named class takes is two compares and two branches, with
    /// no call; `null` leaves before the class is read.
    #[test]
    fn the_exact_class_path_reads_the_class_and_calls_nothing() {
        let mut function = Function::new();
        let mut context = FunctionBuilderContext::new();
        let mut builder = FunctionBuilder::new(&mut function, &mut context);
        let entry = builder.create_block();
        let null = builder.create_block();
        let exact = builder.create_block();
        let miss = builder.create_block();
        builder.switch_to_block(entry);
        let object = builder.ins().iconst(types::I64, 8);
        let descriptor = builder.ins().iconst(types::I64, 16);

        let (branch, present) = branch_on_exact_class(
            &mut builder,
            object,
            descriptor,
            (null, &[]),
            (exact, &[]),
            miss,
        );
        for block in [null, exact, miss] {
            builder.switch_to_block(block);
            builder.ins().return_(&[]);
        }

        assert_eq!(function.layout.last_inst(entry), Some(branch));
        let opcodes = |block| {
            function
                .layout
                .block_insts(block)
                .map(|inst| function.dfg.insts[inst].opcode())
                .collect::<Vec<_>>()
        };
        assert_eq!(opcodes(present), [Opcode::Load, Opcode::Icmp, Opcode::Brif]);
    }
}
