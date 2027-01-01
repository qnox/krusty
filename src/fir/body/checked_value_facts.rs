//! What the checker proved about the value an expression produces, beyond its type.

use super::*;

impl FirBody {
    pub fn mark_enhanced_result(&mut self, expression: FirExprId) {
        self.enhanced_results.insert(expression);
    }

    pub fn is_enhanced_result(&self, expression: FirExprId) -> bool {
        self.enhanced_results.contains(&expression)
    }

    pub fn mark_smart_cast_read(&mut self, expression: FirExprId) {
        self.smart_cast_reads.insert(expression);
    }

    pub fn is_smart_cast_read(&self, expression: FirExprId) -> bool {
        self.smart_cast_reads.contains(&expression)
    }
}
