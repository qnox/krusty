//! The parameter shapes of a receiver callable family, before any overload is selected.

use super::*;

impl<'a> SymbolResolver<'a> {
    /// Parameter shapes of a receiver callable family after receiver and already-typed argument
    /// inference, without selecting an overload. A postponed lambda may be needed to distinguish
    /// otherwise applicable overloads; the caller may use only facts common to every returned
    /// shape to type that lambda, then invoke ordinary overload selection again with its final type.
    /// A candidate that an already-typed argument contradicts contributes no shape.
    pub(crate) fn receiver_function_parameter_shapes(
        &self,
        receiver: Ty,
        args: &[CallArgKind],
        type_args: &[Ty],
        callables: &Callables,
    ) -> Vec<Vec<Ty>> {
        callables
            .functions()
            .iter()
            .filter_map(|candidate| {
                let binding_receiver = candidate
                    .semantic_receiver()
                    .and_then(|declared| {
                        self.receiver_mro(receiver)
                            .binding_receiver(&self.src, declared)
                    })
                    .unwrap_or(receiver);
                let parameters =
                    logical_call_params(&self.src, candidate, binding_receiver, args, type_args);
                // A candidate the explicit type arguments or the typed arguments already
                // contradict is no shape for the lambda: the call is decided among the others.
                // `parameters` are instantiated against the arguments as overload selection
                // instantiates them, and the same generic admissibility applies.
                (parameters.len() == args.len()
                    && parameters.iter().zip(args).all(|(parameter, argument)| {
                        argument.fits_parameter(self.lib, &self.src, *parameter)
                    })
                    && super::overload_selection::generic_function_call_admits(
                        &self.src,
                        candidate,
                        binding_receiver,
                        args,
                        type_args,
                        self.type_variables,
                    ))
                .then_some(parameters)
            })
            .collect()
    }
}
