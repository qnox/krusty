//! The return instructions a [`CodeBuilder`] writes. Every one ends the path, so what follows is
//! unreachable (see `dead`).

use super::CodeBuilder;

impl CodeBuilder {
    /// The return just written is a lambda's non-local one, copied out of its inlined body.
    /// kotlinc's code generator follows a `return` with a `nop`, but its inliner deletes that one
    /// with the body's other unreachable code, so nothing falls from this return into what follows.
    pub fn mark_inlined_return(&mut self) {
        self.inlined_return_ends.push(self.bytes.len());
    }

    pub fn ireturn(&mut self) {
        self.written_return(0xac, -1);
    }
    pub fn lreturn(&mut self) {
        self.written_return(0xad, -2);
    }
    pub fn freturn(&mut self) {
        self.written_return(0xae, -1);
    }
    pub fn dreturn(&mut self) {
        self.written_return(0xaf, -2);
    }
    pub fn areturn(&mut self) {
        self.written_return(0xb0, -1);
    }
    pub fn ret_void(&mut self) {
        self.written_return(0xb1, 0);
    }

    /// A `return` the source wrote. Inside an inlined lambda's range it leaves the function the
    /// lambda is written in, which is a return [`Self::mark_inlined_return`] describes.
    fn written_return(&mut self, opcode: u8, pops: i32) {
        let in_lambda = !self.dead && self.inside_inlined_lambda();
        self.op(opcode, pops);
        if in_lambda {
            self.mark_inlined_return();
        }
        self.dead = true;
    }
}
