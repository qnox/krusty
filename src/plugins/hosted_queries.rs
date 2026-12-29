//! The questions the frontend asks the FIR extensions of plugins the driver hosts outside the
//! compiler, each asked once per compilation.

use std::sync::{Arc, Mutex};

use krusty_plugin_api::fir::{FirQueryPlugin, ModuleHeaders};
use krusty_plugin_api::ir::ClassName;
use krusty_plugin_api::ModuleIrRefusal;

use super::function_type_kinds::{FunctionTypeKind, FunctionTypeKinds};
use crate::fx_hash::HashMap;
use crate::types::classifier_type_name_of;

/// The hosted plugins' answers, shared by every phase of one compilation. A question the plugins
/// refuse is answered as if they had no say, and the refusal is reported after analysis.
#[derive(Clone, Debug)]
pub struct HostedQueries(Arc<Shared>);

#[derive(Debug)]
struct Shared {
    plugin: Arc<dyn FirQueryPlugin>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    sam_receivers: HashMap<ClassName, bool>,
    altered_assignments: HashMap<(ClassName, bool), bool>,
    function_type_kinds: Option<FunctionTypeKinds>,
    refusal: Option<String>,
}

impl HostedQueries {
    pub fn new(plugin: Arc<dyn FirQueryPlugin>) -> Self {
        Self(Arc::new(Shared {
            plugin,
            state: Mutex::default(),
        }))
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0
            .state
            .lock()
            .expect("no thread panics while it holds the hosted answers")
    }

    /// Records the module's declarations, which the plugins' answers may depend on.
    pub(crate) fn sources(&self, module: &ModuleHeaders) {
        if let Err(refusal) = self.0.plugin.sources(module) {
            self.refuse(refusal.message);
        }
    }

    /// Keeps the first refusal. Later questions are not asked, since the compilation has failed.
    pub(crate) fn refuse(&self, message: String) {
        self.state().refusal.get_or_insert(message);
    }

    pub(crate) fn function_type_kinds(&self) -> FunctionTypeKinds {
        let mut state = self.state();
        if state.refusal.is_some() {
            return FunctionTypeKinds::default();
        }
        if let Some(kinds) = &state.function_type_kinds {
            return kinds.clone();
        }
        match self.0.plugin.function_type_kinds().and_then(interned) {
            Ok(kinds) => {
                state.function_type_kinds = Some(kinds.clone());
                kinds
            }
            Err(refusal) => {
                state.refusal = Some(refusal.message);
                FunctionTypeKinds::default()
            }
        }
    }

    pub(crate) fn sam_takes_receiver(&self, converted: &ClassName) -> bool {
        let mut state = self.state();
        if state.refusal.is_some() {
            return false;
        }
        if let Some(&answer) = state.sam_receivers.get(converted) {
            return answer;
        }
        match self.0.plugin.sam_takes_receiver(converted) {
            Ok(answer) => {
                state.sam_receivers.insert(converted.clone(), answer);
                answer
            }
            Err(refusal) => {
                state.refusal = Some(refusal.message);
                false
            }
        }
    }

    pub(crate) fn alters_assignment(&self, target: &ClassName, writable: bool) -> bool {
        let mut state = self.state();
        if state.refusal.is_some() {
            return false;
        }
        let question = (target.clone(), writable);
        if let Some(&answer) = state.altered_assignments.get(&question) {
            return answer;
        }
        match self.0.plugin.alters_assignment(target, writable) {
            Ok(answer) => {
                state.altered_assignments.insert(question, answer);
                answer
            }
            Err(refusal) => {
                state.refusal = Some(refusal.message);
                false
            }
        }
    }

    /// The first refusal, once.
    pub(crate) fn take_refusal(&self) -> Option<String> {
        self.state().refusal.take()
    }
}

fn interned(
    kinds: Vec<krusty_plugin_api::fir::FunctionTypeKind>,
) -> Result<FunctionTypeKinds, ModuleIrRefusal> {
    let interned = |class: &ClassName| {
        classifier_type_name_of(&class.package, &class.classes)
            .map_err(|message| ModuleIrRefusal { message })
    };
    kinds
        .iter()
        .map(|kind| {
            Ok(FunctionTypeKind {
                annotation: interned(&kind.annotation)?,
                classifier_prefix: interned(&kind.classifier_prefix)?,
            })
        })
        .collect::<Result<_, _>>()
        .map(FunctionTypeKinds::new)
}

/// Two compilations' answers are the same only when they are one.
impl PartialEq for HostedQueries {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for HostedQueries {}
