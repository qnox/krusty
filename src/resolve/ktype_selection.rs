//! The standard library declarations a target builds a `KType` and its `arguments` from, each
//! selected once by exact signature.

mod construction;
mod projection_list;

pub(crate) use construction::selected as selected_construction;
pub use construction::KTypeConstruction;
pub(crate) use projection_list::selected as selected_projection_list;
