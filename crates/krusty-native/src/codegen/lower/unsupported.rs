//! The decline a Native lowering reports: a construct and the checked node it left through.

/// A construct the lowering declined, and the checked node it was declined at.
///
/// The phrase is presentation; the node is identity. The innermost expression or statement a
/// decline leaves through records its common-IR origin, and an outer one never replaces it, so the
/// diagnostic lands on the node that could not be lowered rather than on whatever encloses it.
#[derive(Debug)]
pub struct Unsupported {
    construct: String,
    origin: Option<krusty::fir::OriginId>,
    function: Option<String>,
}

impl Unsupported {
    /// The construct, phrased for a diagnostic.
    pub fn construct(&self) -> &str {
        &self.construct
    }

    /// The checked origin of the node the construct was declined at, when one recorded it.
    pub fn origin(&self) -> Option<krusty::fir::OriginId> {
        self.origin
    }

    /// The function being lowered when a decline no checked node claimed left through it, so a
    /// report that can name no source position still names where to look.
    pub fn function(&self) -> Option<&str> {
        self.function.as_deref()
    }

    /// Name the function this decline left through, unless a node or a nearer function claimed it.
    pub(super) fn in_function(mut self, name: impl FnOnce() -> Option<String>) -> Self {
        if self.origin.is_none() && self.function.is_none() {
            self.function = name();
        }
        self
    }

    /// Attribute this decline to `origin` unless a more deeply nested node already claimed it.
    pub(super) fn at(mut self, origin: Option<krusty::fir::OriginId>) -> Self {
        if self.origin.is_none() {
            self.origin = origin;
        }
        self
    }
}

impl From<String> for Unsupported {
    fn from(construct: String) -> Self {
        Self {
            construct,
            origin: None,
            function: None,
        }
    }
}

impl From<&str> for Unsupported {
    fn from(construct: &str) -> Self {
        construct.to_string().into()
    }
}

impl std::fmt::Display for Unsupported {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.construct)
    }
}
