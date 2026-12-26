//! A lambda a compiler plugin writes around a source lambda.
//!
//! kotlinc's IR plugins run before its lowering numbers and names lambdas, so a lambda a plugin
//! wraps around a written one takes the written one's place in every numbering and the written one
//! becomes the first lambda nested in it (`F$lambda$0` holds `F$lambda$0$0`), while the lambdas
//! written after it move up by one.

use super::{FunId, IrFile, IrFunction, IrLambdaOrigin, IrLiftingEntry};
use crate::fx_hash::HashMap;
use crate::types::Ty;

impl IrFile {
    /// Declare the lambda that wraps `inner`, a source lambda capturing `captured` values, and
    /// return it. Its parameters are the captured values, it returns `value`, and it has no body
    /// yet. Every numbering that places `inner` places the wrapper there instead, with `inner`
    /// nested in it.
    pub(crate) fn wrap_source_lambda(&mut self, inner: FunId, captured: usize, value: Ty) -> FunId {
        let source = &self.functions[inner as usize];
        let shape = IrFunction {
            name: source.name.clone(),
            params: source.params[..captured].to_vec(),
            ret: value,
            body: None,
            is_static: source.is_static,
            dispatch_receiver: source.dispatch_receiver,
            param_checks: vec![None; captured],
        };
        let wrapper = super::clone::clone_class_method(self, inner, shape, &HashMap::default());
        for class in self
            .class_method_owners
            .get(&inner)
            .cloned()
            .unwrap_or_default()
        {
            self.classes[class as usize].methods.push(wrapper);
            self.note_class_method(class, wrapper);
        }
        // The wrapper declares the captured values only.
        let identities = self.facts(inner).params.as_ref().map(|parameters| {
            parameters.identities[..captured.min(parameters.identities.len())].to_vec()
        });
        self.facts_mut(wrapper).params = identities.map(super::FnParamInfo::identities);
        self.lambda_own_params_from.insert(wrapper, captured as u32);
        self.renumber_origins_for_wrapper(inner, wrapper);
        self.nest_in_lifting_sequence(inner, wrapper);
        wrapper
    }

    /// The wrapper takes `inner`'s numbers in its lexical context, so the lambdas written after it
    /// keep theirs, and `inner` is numbered after every other lambda of that context as a lambda
    /// nested in the wrapper's class, together with the class names nested in its own.
    fn renumber_origins_for_wrapper(&mut self, inner: FunId, wrapper: FunId) {
        let origin = self.lambda_origins[&inner].clone();
        let next = |ir: &IrFile, select: &dyn Fn(&IrLambdaOrigin) -> Option<u32>| {
            ir.lambda_origins
                .values()
                .filter_map(select)
                .max()
                .map_or(0, |ordinal| ordinal + 1)
        };
        let identity = next(self, &|other| Some(other.identity));
        let implementation_ordinal = next(self, &|other| {
            (other.lexical_owner == origin.lexical_owner
                && other.implementation_name == origin.implementation_name)
                .then_some(other.implementation_ordinal)
        });
        let ordinal = next(self, &|other| {
            (other.lexical_owner == origin.lexical_owner
                && other.enclosing_name == origin.enclosing_name
                && other.binding_name == origin.binding_name)
                .then_some(other.ordinal)
        });
        let class = origin.class_provenance.clone();
        if let Some(group) = &class {
            let key = group.segments.len();
            if let Some(previous) = group.ordinal {
                // `inner` and the classes it declares are now nested in the wrapper's class.
                for (&function, other) in self.lambda_origins.iter_mut() {
                    if function == wrapper {
                        continue;
                    }
                    let Some(provenance) = other.class_provenance.as_mut() else {
                        continue;
                    };
                    if provenance.source != group.source
                        || provenance.lexical_owner != group.lexical_owner
                        || !provenance.segments.starts_with(&group.segments)
                    {
                        continue;
                    }
                    let mut segments = group.segments.to_vec();
                    segments.push(previous.to_string());
                    if provenance.segments.len() == key && provenance.ordinal == Some(previous) {
                        provenance.ordinal = Some(1);
                    } else if provenance.segments.len() > key
                        && provenance.segments[key] == previous.to_string()
                    {
                        segments.push("1".to_string());
                        segments.extend(provenance.segments[key + 1..].iter().cloned());
                    } else {
                        continue;
                    }
                    provenance.segments = segments.into_boxed_slice();
                }
            }
        }
        let mut wrapper_origin = origin;
        wrapper_origin.class_provenance = class;
        self.lambda_origins.insert(wrapper, wrapper_origin);
        let written = self
            .lambda_origins
            .get_mut(&inner)
            .expect("the wrapped lambda has an origin");
        written.identity = identity;
        written.implementation_ordinal = implementation_ordinal;
        written.ordinal = ordinal;
    }

    /// The wrapper takes `inner`'s place in its lifting sequence, at its position and in its
    /// source order, and `inner` moves into a position nested in it: the callables at or after
    /// `inner` in source order move up, and every callable written in `inner` has the wrapper
    /// before `inner` in its path.
    fn nest_in_lifting_sequence(&mut self, inner: FunId, wrapper: FunId) {
        let Some((sequence, site)) = self.lifted_functions.get(&inner).cloned() else {
            return;
        };
        let Some(depth) = site.path.len().checked_sub(1) else {
            return;
        };
        let position = site.path[depth].position;
        let Some(entries) = self.lifting_sequences.get_mut(&sequence) else {
            return;
        };
        let Some(written) = entries.get(&position).cloned() else {
            return;
        };
        for entry in entries.values_mut() {
            if entry.order > written.order {
                entry.order += 1;
            }
        }
        let moved = entries.keys().next_back().map_or(0, |last| last + 1);
        for entry in entries.values_mut() {
            if entry.scope == Some(position) {
                entry.scope = Some(moved);
            }
        }
        entries.insert(
            moved,
            IrLiftingEntry {
                scope: Some(position),
                order: written.order + 1,
                ..written
            },
        );
        for (other, site) in self.lifted_functions.values_mut() {
            if *other != sequence
                || site.path.get(depth).map(|step| step.position) != Some(position)
            {
                continue;
            }
            let mut path = site.path.to_vec();
            let mut step = path[depth].clone();
            step.position = moved;
            path.insert(depth + 1, step);
            site.path = path.into_boxed_slice();
        }
        self.lifted_functions.insert(wrapper, (sequence, site));
    }
}
