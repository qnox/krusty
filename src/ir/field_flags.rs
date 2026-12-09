//! The boolean facts of an [`IrField`](super::IrField), packed into one byte.

/// Bit-packed boolean flags for an [`IrField`], collapsing `has_default`/`is_final`/`is_private`/
/// `is_lateinit` into one byte. Read through the `IrField` accessors of the same names; built with the
/// `with_*` chain. Every flag bit is in use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IrfFlags(u8);

impl IrfFlags {
    pub(super) const HAS_DEFAULT: u8 = 1 << 0;
    pub(super) const IS_FINAL: u8 = 1 << 1;
    pub(super) const IS_PRIVATE: u8 = 1 << 2;
    pub(super) const IS_LATEINIT: u8 = 1 << 3;
    /// Storage the compiler introduces with no source declaration behind it, such as an interface
    /// delegation's `$$delegate_N`.
    pub(super) const COMPILER_GENERATED: u8 = 1 << 4;
    /// A delegated property's `x$delegate` storage: it holds the delegate, not a property value.
    pub(super) const PROPERTY_DELEGATE: u8 = 1 << 5;
    /// An integer field every access reads and writes atomically. Set for a Native atomicfu value.
    pub(super) const IS_ATOMIC: u8 = 1 << 6;
    /// An interface delegation's `$$delegate_N`: kotlinc keeps it a per-instance field set by the
    /// constructor, even on a named object whose property fields are static.
    pub(super) const INTERFACE_DELEGATE: u8 = 1 << 7;

    #[inline]
    const fn with(mut self, mask: u8, on: bool) -> Self {
        if on {
            self.0 |= mask;
        } else {
            self.0 &= !mask;
        }
        self
    }
    #[inline]
    pub(super) const fn has(self, mask: u8) -> bool {
        self.0 & mask != 0
    }

    #[inline]
    pub const fn with_has_default(self, on: bool) -> Self {
        self.with(Self::HAS_DEFAULT, on)
    }
    #[inline]
    pub const fn with_is_final(self, on: bool) -> Self {
        self.with(Self::IS_FINAL, on)
    }
    #[inline]
    pub const fn with_is_private(self, on: bool) -> Self {
        self.with(Self::IS_PRIVATE, on)
    }
    #[inline]
    pub const fn with_is_lateinit(self, on: bool) -> Self {
        self.with(Self::IS_LATEINIT, on)
    }
    #[inline]
    pub const fn with_compiler_generated(self, on: bool) -> Self {
        self.with(Self::COMPILER_GENERATED, on)
    }
    #[inline]
    pub const fn with_property_delegate(self, on: bool) -> Self {
        self.with(Self::PROPERTY_DELEGATE, on)
    }
    #[inline]
    pub const fn with_is_atomic(self, on: bool) -> Self {
        self.with(Self::IS_ATOMIC, on)
    }
    #[inline]
    pub const fn with_interface_delegate(self, on: bool) -> Self {
        self.with(Self::INTERFACE_DELEGATE, on)
    }
}

impl super::IrField {
    /// See [`IrfFlags::COMPILER_GENERATED`].
    #[inline]
    pub fn is_compiler_generated(&self) -> bool {
        self.flags.has(IrfFlags::COMPILER_GENERATED)
    }
    #[inline]
    pub fn with_compiler_generated(mut self, on: bool) -> Self {
        self.flags = self.flags.with_compiler_generated(on);
        self
    }
    /// See [`IrfFlags::PROPERTY_DELEGATE`].
    #[inline]
    pub fn is_property_delegate(&self) -> bool {
        self.flags.has(IrfFlags::PROPERTY_DELEGATE)
    }
    #[inline]
    pub fn with_property_delegate(mut self, on: bool) -> Self {
        self.flags = self.flags.with_property_delegate(on);
        self
    }
    /// See [`IrfFlags::IS_ATOMIC`].
    #[inline]
    pub fn is_atomic(&self) -> bool {
        self.flags.has(IrfFlags::IS_ATOMIC)
    }
    #[inline]
    pub fn with_is_atomic(mut self, on: bool) -> Self {
        self.flags = self.flags.with_is_atomic(on);
        self
    }
    /// See [`IrfFlags::INTERFACE_DELEGATE`].
    #[inline]
    pub fn is_interface_delegate(&self) -> bool {
        self.flags.has(IrfFlags::INTERFACE_DELEGATE)
    }
    #[inline]
    pub fn with_interface_delegate(mut self, on: bool) -> Self {
        self.flags = self.flags.with_interface_delegate(on);
        self
    }
}
