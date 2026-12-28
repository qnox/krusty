//! LLVM bitcode, the form a cinterop library ships the C helpers of its `.def` file in
//! (`native/cstubs.bc`). This module reads the bitstream container only: it turns the bytes into
//! the tree of blocks and records they hold and says nothing about what a record means.
//!
//! A tool that reads this form must be at least the LLVM release that wrote it, so a published
//! library cannot be handled by whichever LLVM a host has installed. Reading the container here
//! keeps the compiler free of any LLVM.

mod bitstream;
mod blocking;
mod layout;
mod module;
mod translate;

pub use bitstream::{parse, BitcodeError, Block, Item, Record};
pub use module::{
    mentions_any, Body, ConstantValue, Function, Global, Instruction, Module, ModuleError, Type,
    TypeId, Value, ValueId, ValueKind,
};
pub use translate::{translate, Helper, TranslateError};
