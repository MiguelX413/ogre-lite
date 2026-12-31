use ast::ExprId;
use std::collections::HashMap;

/// A point to return to when a scope ends.
#[derive(Copy, Clone)]
pub(crate) struct Mark(usize);

/// The local names in scope, innermost last.
#[derive(Default)]
pub(crate) struct Scopes<'src> {
    entries: Vec<(&'src str, ExprId)>,
    /// The entries with each name, so that a lookup doesn't search every scope.
    by_name: HashMap<&'src str, Vec<usize>>,
}

impl<'src> Scopes<'src> {
    pub(crate) fn mark(&self) -> Mark {
        Mark(self.entries.len())
    }
    pub(crate) fn add(&mut self, text: &'src str, name: ExprId) {
        self.by_name
            .entry(text)
            .or_default()
            .push(self.entries.len());
        self.entries.push((text, name));
    }
    pub(crate) fn find(&self, text: &str) -> Option<ExprId> {
        self.find_index(text).map(|index| self.entries[index].1)
    }
    /// Finds a name added after the mark.
    pub(crate) fn find_since(&self, mark: Mark, text: &str) -> Option<ExprId> {
        self.find_index(text)
            .filter(|index| *index >= mark.0)
            .map(|index| self.entries[index].1)
    }
    fn find_index(&self, text: &str) -> Option<usize> {
        self.by_name.get(text)?.last().copied()
    }
    pub(crate) fn leave(&mut self, mark: Mark) {
        for (text, _) in self.entries.drain(mark.0..) {
            if let Some(indices) = self.by_name.get_mut(text) {
                indices.pop();
            }
        }
    }
}
