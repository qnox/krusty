//! Lowering a KLIB function into the body of a function a module already declares.
//!
//! kotlinc applies a compiler plugin's IR transform in place: the transformed function replaces
//! the source function's body, and the functions it calls are the module's own. A support unit
//! that lowers into the module's checked IR file does the same: the replaced function keeps its
//! declaration and every fact recorded about it, and a call of a function the module already
//! lowered links that function instead of lowering the serialized copy a second time.

use super::{
    block_statements, body_header, host_imports, DependencyBodyUnit, KlibBodyCallable,
    KlibBodyDecline, KlibBodyDeclineReason, KlibCalleeFacts, KlibDeclarationBodies,
    KlibDependencyCallable, KlibIntrinsicFacts, Linker, PendingBody, Sources, UnitCheckpoint,
};
use crate::ir::{FunId, IrFile};
use crate::metadata::klib_ir::tree::{KlibIrArena, KlibIrFunction};

impl DependencyBodyUnit {
    /// A unit that lowers into `ir`, the checked IR of a module, instead of into a file of its own.
    pub fn over(ir: IrFile) -> Self {
        Self {
            first_own_expression: ir.exprs.len(),
            ir,
            ..Self::default()
        }
    }

    /// Record that `function`, a function of this unit's file, is the declaration `identity`
    /// names, so a body of this unit that calls it links the call to `function`.
    pub fn adopt_function(&mut self, identity: KlibDependencyCallable, function: FunId) {
        self.functions.insert(identity, function);
    }

    /// Replace the body of `function`, a function of this unit's file, with the lowering of the
    /// serialized body of `root`, and lower every body that reaches which this unit does not
    /// already hold. `function` must declare the parameters and result `root` does.
    pub fn replace_body<'a>(
        &mut self,
        root: KlibBodyCallable<'a>,
        function: FunId,
        bodies: &'a KlibDeclarationBodies,
        callees: &'a KlibCalleeFacts<'a>,
        intrinsics: &'a KlibIntrinsicFacts,
    ) -> Result<(), KlibBodyDecline> {
        static EXTERNALS: std::sync::OnceLock<
            crate::fx_hash::HashMap<KlibDependencyCallable, super::EmittedDependencyCallable>,
        > = std::sync::OnceLock::new();
        let checkpoint = UnitCheckpoint::of(self);
        // The replaced function is older than the checkpoint, so rolling back the appended IR
        // leaves its new body, its new identity and the defaults its body publishes in place: keep
        // the originals to put back.
        let replaced = self.ir.functions[function as usize].clone();
        let parameters = self.ir.fn_params.get(&function).cloned();
        let previous = self.functions.get(root.identity()).copied();
        let lowered = self.lower_seeded(
            Some(root),
            root.identity(),
            Sources {
                bodies,
                callees,
                intrinsics,
                externals: EXTERNALS.get_or_init(crate::fx_hash::HashMap::default),
                declarations: super::unregistered_declarations(),
            },
            |linker, ir| {
                let (arena, serialized) = linker
                    .sources
                    .bodies
                    .function(root.identity())
                    .ok_or(KlibBodyDeclineReason::Unjoined)?;
                linker.declare_in_place(ir, root, arena, serialized, function)
            },
        );
        lowered.map(drop).inspect_err(|_| {
            checkpoint.restore(self);
            self.ir.functions[function as usize] = replaced;
            match parameters {
                Some(parameters) => self.ir.fn_params.insert(function, parameters),
                None => self.ir.fn_params.remove(&function),
            };
            match previous {
                Some(previous) => self.functions.insert(root.identity().clone(), previous),
                None => self.functions.remove(root.identity()),
            };
        })
    }
}

impl<'s> Linker<'_, 's> {
    /// Queue the body of `serialized` as the body of `existing`, which already declares it.
    fn declare_in_place(
        &mut self,
        ir: &mut IrFile,
        selected: KlibBodyCallable<'s>,
        arena: &'s KlibIrArena,
        serialized: &'s KlibIrFunction,
        existing: FunId,
    ) -> Result<FunId, KlibBodyDeclineReason> {
        host_imports::require_body(arena, serialized)?;
        let header = body_header(Some(selected), arena, serialized, self.sources.bodies)?;
        if header.value_receiver().is_some() {
            return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
                "a replaced member body",
            ));
        }
        let declared = &ir.functions[existing as usize];
        if declared.params != header.params() || declared.ret != header.ret() {
            return Err(KlibBodyDeclineReason::SignatureMismatch(format!(
                "the replaced function `{}` declares {:?} -> {:?}, the serialized one {:?} -> {:?}",
                declared.name,
                declared.params,
                declared.ret,
                header.params(),
                header.ret()
            )));
        }
        let statements = block_statements(serialized)?;
        self.functions.insert(selected.identity().clone(), existing);
        self.pending.push_back(PendingBody {
            identity: selected.identity().clone(),
            arena,
            symbol: &serialized.base.symbol,
            statements,
            header,
            function: existing,
            initialization: None,
            value_member: None,
            local_body: None,
            static_initialization: None,
            constructor_instance: None,
        });
        Ok(existing)
    }
}
