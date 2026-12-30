//! Parameter defaults in the plugin module IR. A default is checked with its declaration's
//! signature, apart from the body, so it is encoded on its own and put on its parameter at the end.

use super::super::call_spans::CallSpans;
use super::super::function::{BodyEncoder, BodyScope};
use super::{ConstructorPosition, ModuleFunctionPosition, ModuleIrEncoder, ObservedBody, Refusal};
use crate::diag::Span;
use crate::fir::{DeclarationId, ResolvedModuleIndex};
use crate::fx_hash::HashMap;
use krusty_plugin_api::ir::ExpressionIr;

#[derive(Default)]
pub(super) struct ParameterDefaults {
    /// The parameter positions of each declaration that declares a default.
    required: HashMap<DeclarationId, Vec<u32>>,
    /// The encoded defaults, with each one's parameter position.
    checked: HashMap<DeclarationId, Vec<(u32, ExpressionIr)>>,
}

impl ModuleIrEncoder<'_> {
    /// Records which parameters declare a default of their own, so that none can be left out.
    pub(super) fn require_defaults(&mut self, index: &ResolvedModuleIndex) {
        let declarations = self.positions.keys().chain(self.constructors.keys());
        for &declaration in declarations {
            let Some(callable) = index.callable_for_declaration(declaration) else {
                continue;
            };
            // An override takes its defaults from the declaration it overrides.
            if index.callable_default_provider(callable.id).is_some() {
                continue;
            }
            let Some(declared) = index.callable_default_bitmap(callable.id) else {
                continue;
            };
            let positions: Vec<u32> = (0..)
                .zip(declared)
                .filter_map(|(position, has_default)| has_default.then_some(position))
                .collect();
            if !positions.is_empty() {
                self.defaults.required.insert(declaration, positions);
            }
        }
    }

    /// Encodes the parameter defaults of `declaration`, whose checked fragment `observed` holds.
    pub(super) fn observe_defaults(
        &mut self,
        observed: ObservedBody<'_>,
        declaration: DeclarationId,
        file: u32,
        owner_is_class: bool,
    ) {
        let state = &self.files[file as usize];
        let calls = CallSpans::new(observed.file);
        let scope = BodyScope {
            observed: &observed,
            raw_text: &state.raw_text,
            offsets: &state.offsets,
            calls: &calls,
            positions: &self.positions,
            property_positions: &self.property_positions,
            constructors: &self.constructors,
            classes: &self.class_slots,
            owner_is_class,
        };
        let mut encoder = BodyEncoder::for_initializer(scope);
        let encoded = observed
            .body
            .default_values()
            .iter()
            .map(|default| Ok((default.parameter, encoder.expression(default.value)?)))
            .collect::<Result<Vec<_>, Refusal>>();
        match encoded {
            Ok(defaults) => self
                .defaults
                .checked
                .entry(declaration)
                .or_default()
                .extend(defaults),
            Err(refusal) => self.refuse(refusal),
        }
    }

    /// Puts each encoded default on its parameter, once every declaration has been encoded.
    pub(super) fn attach_defaults(&mut self) -> Result<(), Refusal> {
        let ParameterDefaults {
            required,
            mut checked,
        } = std::mem::take(&mut self.defaults);
        for (declaration, positions) in &required {
            let checked = checked.get(declaration);
            let missing = positions.iter().any(|position| {
                checked.is_none_or(|checked| checked.iter().all(|(found, _)| found != position))
            });
            if missing {
                // Every required declaration was registered by one of these two.
                let file = match self.positions.get(declaration) {
                    Some(&ModuleFunctionPosition::TopLevel { file, .. })
                    | Some(&ModuleFunctionPosition::Member { file, .. }) => file,
                    None => self.constructors[declaration].file,
                };
                return Err(Refusal {
                    source: self.files[file as usize].source,
                    span: Span::new(0, 0),
                    what: "a default value that was not checked with its declaration".into(),
                });
            }
        }
        for (declaration, defaults) in checked.drain() {
            let (source, parameters) = if let Some(&position) = self.positions.get(&declaration) {
                let (file, class, function) = match position {
                    ModuleFunctionPosition::TopLevel { file, function } => (file, None, function),
                    ModuleFunctionPosition::Member {
                        file,
                        class,
                        function,
                    } => (file, Some(class), function),
                };
                let state = &mut self.files[file as usize];
                let functions = match class {
                    Some(class) => &mut state.classes[class as usize].functions,
                    None => &mut state.functions,
                };
                let function = functions[function as usize].1.as_mut();
                (state.source, function.map(|f| &mut f.parameters))
            } else {
                let ConstructorPosition {
                    file,
                    class,
                    secondary,
                } = self.constructors[&declaration];
                let state = &mut self.files[file as usize];
                let class = &mut state.classes[class as usize];
                let constructor = match secondary {
                    Some(secondary) => class.secondary_constructors[secondary as usize]
                        .1
                        .as_mut()
                        .map(|secondary| &mut secondary.constructor),
                    None => class.constructor.as_mut(),
                };
                (state.source, constructor.map(|c| &mut c.parameters))
            };
            let refuse = |what: &str| Refusal {
                source,
                span: Span::new(0, 0),
                what: what.into(),
            };
            let parameters = parameters
                .ok_or_else(|| refuse("a default value of a declaration that was not encoded"))?;
            for (position, default) in defaults {
                let parameter = parameters
                    .get_mut(position as usize)
                    .ok_or_else(|| refuse("a default value beyond its declaration's parameters"))?;
                parameter.default = Some(default);
            }
        }
        Ok(())
    }
}
