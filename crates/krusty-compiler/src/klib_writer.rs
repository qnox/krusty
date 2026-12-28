//! The KLIB serializer: the backend that lowers checked IR into a library's serialized IR and
//! metadata. Reading a KLIB, and the container both directions share, stay in [`crate::klib`].

mod annotation_ir;
pub mod backend;
mod body_encoding;
mod body_tree;
mod class_ir;
pub(crate) mod dependency_inline_bodies;
mod enum_special_members;
mod inline_ir;
mod ir_tables;
mod physical_signatures;
mod prepared_inline;
mod property_ir;
