//! Native process-entry emission.
//!
//! The runtime calls one exported `kt_program_entry`. It initializes the collector and the entry
//! file, invokes `main` or `box`, reports uncaught exceptions, prints the requested result, and
//! exits through the runtime ABI.

use super::*;
use crate::runtime_quirks::library_quirks;

impl<'a> FileLowering<'a> {
    /// `kt_program_entry`: what the runtime's `_start` calls. Records the stack bottom for the
    /// collector, runs the entry function (passing the program's arguments to a `main` that takes
    /// them), prints its result when it has one, which is how a `box()` case reports its verdict,
    /// and exits through the kernel; it never returns to `_start`.
    ///
    /// A `box()` answer is printed after [`BOX_RESULT_FRAME`], with nothing after it. A harness
    /// requires exactly one frame and reads every byte after it. Its last LINE would not do,
    /// because the program's own output comes first and an answer may span lines: `"FAIL\nOK"` is
    /// a wrong answer whose last line is `OK`.
    pub(super) fn define_program_entry(
        &mut self,
        main_index: usize,
        entry: Entry,
        file_init: FuncId,
        statics_may_throw: bool,
        takes_arguments: bool,
    ) -> Result<(), Unsupported> {
        let void = self.module.make_signature();
        let entry_id = self
            .module
            .declare_function(PROGRAM_ENTRY, Linkage::Export, &void)
            .map_err(|error| format!("declaring `{PROGRAM_ENTRY}` ({error})"))?;
        let init = self.import("kt_runtime_init", &[Ty::obj("kotlin/Any")], Ty::Unit)?;
        let quirks = self.import("kt_runtime_library_quirks", &[Ty::Int], Ty::Unit)?;
        let parallel = if self.parallel {
            Some(self.import("kt_runtime_parallel", &[], Ty::Unit)?)
        } else {
            None
        };
        let library_quirks = library_quirks(self.ir.reference);
        let exit = self.import("kt_exit", &[Ty::Int], Ty::Unit)?;
        let uncaught = self.import("kt_check_uncaught", &[], Ty::Unit)?;
        let arguments = if takes_arguments {
            Some(self.import("kt_program_arguments", &[], any())?)
        } else {
            None
        };
        let prints_result = self.carrier(self.ir.functions[main_index].ret) == Carrier::Ref;
        let println = if prints_result && entry == Entry::Main {
            Some(self.import("kt_println_any", &[any()], Ty::Unit)?)
        } else {
            None
        };
        let framed = if prints_result && entry == Entry::Box {
            Some((
                self.string_data(BOX_RESULT_FRAME.as_bytes())?,
                self.import("kt_string_utf8", &[Ty::obj("kotlin/Any"), Ty::Int], any())?,
                self.import("kt_print_any", &[any()], Ty::Unit)?,
            ))
        } else {
            None
        };
        // The files whose `@EagerInitialization` property starts with the program, other than
        // this one, which initializes below: each is initialized through the once-only function
        // its own object defines.
        let mut eager_files = Vec::new();
        for eager in self.module_facts.eager_initialization_files() {
            if *eager != self.source {
                let symbol =
                    super::super::super::symbols::file_init_symbol(self.module_name, *eager);
                eager_files.push(self.import(&symbol, &[], Ty::Unit)?);
            }
        }
        let window_calls = if parallel.is_some() {
            Some((
                self.import("kt_job_window_open", &[], Ty::Long)?,
                self.import("kt_job_window_close", &[Ty::Long], Ty::Unit)?,
            ))
        } else {
            None
        };
        let main = self.functions[main_index].expect("the entry function has a body");
        let frontend_config = self.module.target_config();

        let mut context = self.module.make_context();
        context.func.signature = void;
        let mut builder_context = FunctionBuilderContext::new();
        {
            let mut builder = FunctionBuilder::new(&mut context.func, &mut builder_context);
            let block = builder.create_block();
            builder.switch_to_block(block);
            builder.seal_block(block);
            // The address of this frame's own slot is as good a stack bottom as any: everything
            // the program does happens in frames below it.
            let slot = builder.create_sized_stack_slot(StackSlotData::new(
                StackSlotKind::ExplicitSlot,
                8,
                3,
            ));
            let bottom = builder.ins().stack_addr(types::I64, slot, 0);
            let init_ref = self.module.declare_func_in_func(init, builder.func);
            builder.ins().call(init_ref, &[bottom]);
            // The library behaviours the program reproduces are settled before any of its code
            // runs.
            let quirks_ref = self.module.declare_func_in_func(quirks, builder.func);
            let bits = builder.ins().iconst(types::I32, library_quirks);
            builder.ins().call(quirks_ref, &[bits]);
            if let Some(parallel) = parallel {
                let parallel_ref = self.module.declare_func_in_func(parallel, builder.func);
                builder.ins().call(parallel_ref, &[]);
            }
            // This file's top-level properties initialize before the entry, through the same
            // once-only function a cross-file call uses. A second call, from another file, is a
            // return.
            let uncaught_ref = self.module.declare_func_in_func(uncaught, builder.func);
            // An initializer that threw has left its exception pending: the program ends here,
            // reporting it, before any later initializer or the entry runs.
            for eager in &eager_files {
                let eager_ref = self.module.declare_func_in_func(*eager, builder.func);
                builder.ins().call(eager_ref, &[]);
                builder.ins().call(uncaught_ref, &[]);
            }
            let file_init_ref = self.module.declare_func_in_func(file_init, builder.func);
            builder.ins().call(file_init_ref, &[]);
            if statics_may_throw {
                // An initializer that threw has left its exception pending. Kotlin never reaches
                // the entry then — the JVM fails the facade's `<clinit>` first — so the program
                // ends here, reporting it, before the entry's first statement can run.
                builder.ins().call(uncaught_ref, &[]);
            }
            // `main(args)`'s array, built after the collector knows the stack and the file's
            // properties are initialized, as the JVM launcher builds it before `main` runs.
            let passed = match arguments {
                Some(arguments) => {
                    let arguments_ref = self.module.declare_func_in_func(arguments, builder.func);
                    let made = builder.ins().call(arguments_ref, &[]);
                    vec![builder.inst_results(made)[0]]
                }
                None => Vec::new(),
            };
            let main_ref = self.module.declare_func_in_func(main, builder.func);
            // Under `-Xnative-parallel` the program's first thread runs `main` in a window too,
            // like every thread the runtime starts.
            let window = match &window_calls {
                Some((open, _)) => {
                    let open_ref = self.module.declare_func_in_func(*open, builder.func);
                    let opened = builder.ins().call(open_ref, &[]);
                    Some(builder.inst_results(opened)[0])
                }
                None => None,
            };
            let call = builder.ins().call(main_ref, &passed);
            if let (Some((_, close)), Some(window)) = (&window_calls, window) {
                let close_ref = self.module.declare_func_in_func(*close, builder.func);
                builder.ins().call(close_ref, &[window]);
            }
            // A `throw` nothing caught has left the exception pending and returned a zero value
            // all the way to here. Kotlin ends the program reporting it, which is what this does —
            // and it must happen BEFORE the answer is printed, because that zero is not an answer.
            builder.ins().call(uncaught_ref, &[]);
            if let Some(println) = println {
                let result = builder.inst_results(call)[0];
                let println_ref = self.module.declare_func_in_func(println, builder.func);
                builder.ins().call(println_ref, &[result]);
            }
            if let Some((frame, utf8, print)) = framed {
                let result = builder.inst_results(call)[0];
                let global = self.module.declare_data_in_func(frame, builder.func);
                let bytes = builder.ins().symbol_value(types::I64, global);
                let length = builder
                    .ins()
                    .iconst(types::I32, BOX_RESULT_FRAME.len() as i64);
                let utf8_ref = self.module.declare_func_in_func(utf8, builder.func);
                let made = builder.ins().call(utf8_ref, &[bytes, length]);
                let marker = builder.inst_results(made)[0];
                let print_ref = self.module.declare_func_in_func(print, builder.func);
                builder.ins().call(print_ref, &[marker]);
                builder.ins().call(print_ref, &[result]);
            }
            let zero = builder.ins().iconst(types::I32, 0);
            let exit_ref = self.module.declare_func_in_func(exit, builder.func);
            builder.ins().call(exit_ref, &[zero]);
            builder.ins().return_(&[]);
            builder.finalize(frontend_config);
        }
        super::image_symbols::mark_in_image(&mut context.func);
        self.module
            .define_function(entry_id, &mut context)
            .map_err(|error| format!("compiling `{PROGRAM_ENTRY}` ({error})"))?;
        self.module.clear_context(&mut context);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_reproduces_kotlinc_natives_library_unless_it_fixes_its_defects() {
        use krusty::kotlin_version::{KotlinVersion, QuirkFixes, QuirkKind, ReferenceProfile};
        let reproduced = ReferenceProfile::of_release(KotlinVersion::V2_4_21);
        assert_eq!(library_quirks(reproduced), 23);
        let jvm = reproduced.with_fixes(QuirkFixes::all(QuirkKind::PlatformBehavior));
        assert_eq!(library_quirks(jvm), 0);
        let fixes = QuirkFixes::from_argument(
            "-Xjvm-platform-behavior=StringCompareToAnswersOnlyTheSign,\
             FunctionReferenceEqualityAsksItsReceiver",
        )
        .expect("a fix argument")
        .expect("platform behaviors");
        assert_eq!(library_quirks(reproduced.with_fixes(fixes)), 18);
    }

    #[test]
    fn kotlin_2_5_range_members_follow_the_release_with_or_without_platform_fixes() {
        use krusty::kotlin_version::{KotlinVersion, QuirkFixes, QuirkKind, ReferenceProfile};
        let reproduced = ReferenceProfile::of_release(KotlinVersion::V2_5_0);
        assert_eq!(library_quirks(reproduced), 31);
        let fixes = QuirkFixes::all(QuirkKind::PlatformBehavior);
        assert_eq!(library_quirks(reproduced.with_fixes(fixes)), 8);
    }

    /// A detail of kotlinc-native's runtime reaches the runtime only where the program asks.
    #[test]
    fn a_native_runtime_detail_is_passed_to_the_runtime_only_when_asked_for() {
        use krusty::kotlin_version::{KotlinVersion, QuirkFixes, QuirkKind, ReferenceProfile};
        let reproduced = ReferenceProfile::of_release(KotlinVersion::V2_5_0);
        assert_eq!(library_quirks(reproduced) & (32 | 64), 0);
        let asked = reproduced.with_fixes(QuirkFixes::all(QuirkKind::NativeRuntime));
        assert_eq!(library_quirks(asked), 31 | 32 | 64);
    }
}
