//! The lambdas of initializers a compiler plugin has yet to copy.
//!
//! kotlinc's IR plugins run before its lowerings, so a plugin copies an initializer while its
//! lambdas are still lambdas, and each copy becomes a class of its own. A plugin here writes the
//! bodies of its constructors after the file's lambda classes are decided, so under
//! `-Xlambdas=class` those lambdas wait for their copies.

use krusty::fx_hash::HashSet;
use krusty::ir::{ExprId, FunId, IrExpr, IrFile, IrModuleSource};

use super::{realize, LambdaMethods};
use crate::function_references::FunInterfaceDelegates;
use crate::local_delegate_closures::Requirements;

/// What realizing one file's lambdas reads beyond the IR.
pub(super) struct LambdaInputs<'a> {
    pub(super) delegates: &'a Requirements,
    pub(super) current_source: IrModuleSource,
    pub(super) fun_interface_delegates: FunInterfaceDelegates,
    /// Lambdas left for a later realization.
    pub(super) waiting: &'a HashSet<FunId>,
}

/// One file's lambda classes, realized before the plugins write their copies and, for the lambdas
/// those copies are made from, after.
pub(crate) struct LambdaRealization {
    delegates: Requirements,
    current_source: IrModuleSource,
    waiting: HashSet<FunId>,
}

impl LambdaRealization {
    pub(crate) fn before_copies(
        ir: &mut IrFile,
        target: LambdaTarget<'_>,
        current_source: IrModuleSource,
        fun_interface_delegates: FunInterfaceDelegates,
    ) -> Result<(Self, LambdaMethods), ()> {
        let delegates = Requirements::collect(ir);
        let mut waiting = match target.modes.lambdas {
            crate::ir_emit::LambdaMode::Class => copied_lambdas(ir),
            crate::ir_emit::LambdaMode::Indy => HashSet::default(),
        };
        // A fused fun interface conversion carries the delegate its class reflects, attached now.
        waiting.retain(|implementation| !fun_interface_delegates.contains_key(implementation));
        let methods = realize(
            ir,
            target,
            LambdaInputs {
                delegates: &delegates,
                current_source,
                fun_interface_delegates,
                waiting: &waiting,
            },
        )?;
        let realization = Self {
            delegates,
            current_source,
            waiting,
        };
        Ok((realization, methods))
    }

    pub(crate) fn after_copies(
        self,
        ir: &mut IrFile,
        target: LambdaTarget<'_>,
        methods: &mut LambdaMethods,
    ) -> Result<(), ()> {
        if self.waiting.is_empty() {
            return Ok(());
        }
        let waited = realize(
            ir,
            target,
            LambdaInputs {
                delegates: &self.delegates,
                current_source: self.current_source,
                fun_interface_delegates: FunInterfaceDelegates::default(),
                waiting: &HashSet::default(),
            },
        )?;
        methods.extend(waited);
        Ok(())
    }
}

/// The file facade and selected realizations lambda classes are built for.
#[derive(Clone, Copy)]
pub(crate) struct LambdaTarget<'a> {
    pub(crate) classifiers: &'a dyn krusty::types::ClassifierFactSource,
    pub(crate) facade: &'a str,
    pub(crate) modes: crate::ir_emit::LambdaModes,
}

/// The lambdas in the initializers of every class that still has a constructor to be written.
fn copied_lambdas(ir: &IrFile) -> HashSet<FunId> {
    let mut roots = Vec::<ExprId>::new();
    for (class, declaration) in ir.classes.iter().enumerate() {
        if declaration
            .secondary_ctors
            .iter()
            .all(|constructor| constructor.body.is_some())
        {
            continue;
        }
        let class = class as u32;
        if let Some(defaults) = ir.class_ctor_defaults_name(declaration.fq_name_id()) {
            roots.extend(defaults.iter().copied().flatten());
        }
        roots.extend(
            ir.checked_properties
                .values()
                .filter(|property| property.class == Some(class))
                .filter_map(|property| property.initializer),
        );
        // A delegate is written by its declaration's store.
        roots.extend(ir.property_initializer_stores.iter().filter_map(
            |&store| match ir.expr(store) {
                IrExpr::SetField {
                    class: stored,
                    value,
                    ..
                } if *stored == class => Some(*value),
                _ => None,
            },
        ));
        roots.extend(
            ir.checked_class_initializers
                .iter()
                .filter(|initializer| initializer.class == class)
                .map(|initializer| initializer.body),
        );
    }
    let mut seen = HashSet::default();
    let mut lambdas = HashSet::default();
    while let Some(expression) = roots.pop() {
        if !seen.insert(expression) {
            continue;
        }
        if let IrExpr::Lambda { impl_fn, .. } = ir.expr(expression) {
            lambdas.insert(*impl_fn);
            roots.extend(ir.functions[*impl_fn as usize].body);
        }
        krusty::ir::for_each_child(&ir.exprs, expression, &mut |child| roots.push(child));
    }
    lambdas
}
