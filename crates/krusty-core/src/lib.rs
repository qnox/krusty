//! Interned classifier identities. `TypeName` is a handle into one process-wide name tree; every
//! phase and every compiler plugin shares it, so it lives below both.

// A shared Cargo target must invalidate the typed core when the workspace checkout changes.
const _: Option<&str> = option_env!("KRUSTY_BUILD_CHECKOUT");

// The derive names `::krusty_core`, in this crate as in any other.
extern crate self as krusty_core;

pub mod assertions;
pub mod canonical;
pub mod compilation_target;
pub mod context_parameters;
pub mod enhanced_nullability;
pub mod features;
pub mod file_digests;
pub mod fx_hash;
pub mod inline_parameter_modifier;
pub mod kotlin_version;
pub mod kt_string;
pub mod language_version;
pub mod maven_version;
pub mod name_tree;
mod qualified_name;
pub mod span;
pub mod spelled;
mod spelling;
mod type_name;
pub mod types;

pub use spelling::{
    existing_type_name, existing_type_name_child, type_name, type_name_from,
    type_name_from_multifile_facade,
};
pub use type_name::{
    classifier_type_name_of, existing_type_name_in, existing_type_name_nested_child,
    insert_type_name_in, package_type_name, same, type_name_child, type_name_nested_child,
    InternalName, TypeName, KOTLIN_ARRAY, KOTLIN_BOOLEAN, KOTLIN_BYTE, KOTLIN_CHAR, KOTLIN_DOUBLE,
    KOTLIN_FLOAT, KOTLIN_INT, KOTLIN_LONG, KOTLIN_NOTHING, KOTLIN_SHORT, KOTLIN_STRING,
    KOTLIN_UBYTE, KOTLIN_UINT, KOTLIN_ULONG, KOTLIN_UNIT, KOTLIN_USHORT,
};
