//! One guard for every initializer that publishes state before it has finished building it.
//!
//! A singleton's slot, a file's flag, a class's statics and an enum's entries are all set before
//! the code that fills them has run, so that a recursive read from the same thread finds the
//! initialization under way. Another thread that reads one of them in that window would see an
//! object or a property that is not built yet, so a thread inside such an initializer does not
//! hand the mutator lock over (`kt_initializer_enter`) until it is done (`kt_initializer_leave`),
//! on the way out by an exception as well as by a return.

use super::*;

impl<'a, 'b, 'c> BodyLowering<'a, 'b, 'c> {
    /// Run `initialize` as an initializer no other thread can interleave with.
    pub(super) fn initializing_under_the_lock(
        &mut self,
        initialize: &mut dyn FnMut(&mut Self) -> Result<(), Unsupported>,
    ) -> Result<(), Unsupported> {
        self.runtime_call_unchecked("kt_initializer_enter", &[], Ty::Unit, &[])?;
        self.undone_on_failure(initialize, &mut |body| {
            body.runtime_call_unchecked("kt_initializer_leave", &[], Ty::Unit, &[])
                .map(drop)
        })?;
        self.runtime_call_unchecked("kt_initializer_leave", &[], Ty::Unit, &[])
            .map(drop)
    }
}

impl<'a, 'b, 'c> BodyLowering<'a, 'b, 'c> {
    /// The body of function `function`, which may be an initializer: an enum's, a library file's,
    /// or a plain function's, which runs as it is.
    pub(super) fn function_body_under_the_lock(
        &mut self,
        function: usize,
        initialized_enum: Option<ClassId>,
        body: krusty::ir::ExprId,
    ) -> Result<(), Unsupported> {
        let is_file_initializer = self
            .file
            .ir
            .dependency_file_initializers
            .contains(&(function as krusty::ir::FunId));
        match initialized_enum {
            Some(class) => self.enum_initialization_under_the_lock(class, &mut |lowering| {
                lowering.statement(body)
            }),
            None if is_file_initializer => self.dependency_file_initialization_under_the_lock(body),
            None => self.statement(body),
        }
    }
}

impl<'a, 'b, 'c> BodyLowering<'a, 'b, 'c> {
    /// An enum's initializer: nothing when the enum is built, else `build` as an initializer no
    /// other thread can interleave with. The enum's own flag is read first, so the guard costs a
    /// use of a built enum one load and a branch.
    pub(super) fn enum_initialization_under_the_lock(
        &mut self,
        class: ClassId,
        build: &mut dyn FnMut(&mut Self) -> Result<(), Unsupported>,
    ) -> Result<(), Unsupported> {
        let flag_name = format!(
            "{}$initialized",
            self.file.ir.classes[class as usize].fq_name()
        );
        let flag = self
            .file
            .ir
            .statics
            .iter()
            .position(|candidate| candidate.name == flag_name)
            .ok_or_else(|| declined!("an enum initializer without its flag"))?;
        let slot = self.file.statics[flag];
        let address = self.data_address(slot);
        let built = self.builder.ins().load(types::I8, trusted(), address, 0);
        let run = self.builder.create_block();
        let done = self.builder.create_block();
        self.builder.ins().brif(built, done, &[], run, &[]);
        self.continue_in(run);
        self.initializing_under_the_lock(build)?;
        if !self.terminated {
            self.builder.ins().jump(done, &[]);
        }
        self.continue_in(done);
        Ok(())
    }
}

impl<'a, 'b, 'c> BodyLowering<'a, 'b, 'c> {
    /// A library file's initializer, which common lowering writes as `if (done) return; done =
    /// true; <initializers>`: the flag is read first, so a use of an initialized file costs one
    /// load and a branch, and the flag is set and the initializers run as one initializer no
    /// other thread can interleave with.
    pub(super) fn dependency_file_initialization_under_the_lock(
        &mut self,
        body: krusty::ir::ExprId,
    ) -> Result<(), Unsupported> {
        let IrExpr::Block { stmts, .. } = self.file.ir.expr(body).clone() else {
            return Err(declined!("a library file initializer that is not a block"));
        };
        let [_check, mark, steps @ ..] = stmts.as_slice() else {
            return Err(declined!("a library file initializer without its flag"));
        };
        let IrExpr::SetStatic { index, .. } = self.file.ir.expr(*mark) else {
            return Err(declined!("a library file initializer without its flag"));
        };
        let slot = self.file.statics[*index as usize];
        let address = self.data_address(slot);
        let built = self.builder.ins().load(types::I8, trusted(), address, 0);
        let run = self.builder.create_block();
        let done = self.builder.create_block();
        self.builder.ins().brif(built, done, &[], run, &[]);
        self.continue_in(run);
        let (mark, steps) = (*mark, steps.to_vec());
        self.initializing_under_the_lock(&mut |body| {
            body.statement(mark)?;
            for step in &steps {
                if body.terminated {
                    break;
                }
                body.statement(*step)?;
            }
            Ok(())
        })?;
        if !self.terminated {
            self.builder.ins().jump(done, &[]);
        }
        self.continue_in(done);
        Ok(())
    }
}
