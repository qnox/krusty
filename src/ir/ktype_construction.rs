//! The stdlib declarations a target builds a `KType` with, as resolution selected them: the data a
//! backend's `typeOf` realization reads, with no reach back into the symbol tables.

use super::IrRuntimeConstruction;
use crate::fir::ExternalCallableId;
use crate::types::Ty;

/// A generic `kotlin.collections` function with the parameter types its declaration states.
#[derive(Clone, Debug)]
pub struct ListFunction {
    pub function: ExternalCallableId,
    pub parameters: Vec<Ty>,
}

impl ListFunction {
    /// The parameter types with the function's one type parameter bound to `element`.
    pub fn instantiated(&self, element: Ty) -> Vec<Ty> {
        let mut names = crate::fx_hash::HashSet::default();
        for parameter in &self.parameters {
            crate::types::collect_type_parameters(*parameter, &mut names);
        }
        let bindings = names
            .into_iter()
            .map(|name| (crate::types::TyParamName::from(name), element))
            .collect::<crate::fx_hash::HashMap<_, _>>();
        self.parameters
            .iter()
            .map(|parameter| crate::types::ty_subst(*parameter, &bindings))
            .collect()
    }
}

/// The declarations a lowered `typeOf` calls.
#[derive(Clone, Debug)]
pub struct KTypeConstruction {
    /// `KTypeImpl(KClassifier?, List<KTypeProjection>, Boolean)`.
    pub ktype: IrRuntimeConstruction,
    /// `KTypeProjection(KVariance?, KType?)`.
    pub projection: IrRuntimeConstruction,
    /// The library's own `KTypeParameter` implementation, `(name, upperBounds, variance,
    /// isReified, containerFqName)`, when the library has one: Kotlin/Wasm's
    /// `KTypeParameterImpl`.
    pub type_parameter: Option<IrRuntimeConstruction>,
    /// `kotlin.collections.emptyList<T>()`.
    pub empty_list: ListFunction,
    /// `kotlin.collections.listOf<T>(element: T)`.
    pub single_list: ListFunction,
    /// `kotlin.collections.listOf<T>(vararg elements: T)`.
    pub list: ListFunction,
}
