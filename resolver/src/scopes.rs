use ast::ExprId;
use std::collections::HashMap;

/// A point to return to when a scope ends.
#[derive(Copy, Clone)]
pub(crate) struct Mark(usize);

struct Entry<'src> {
    text: &'src str,
    name: ExprId,
    /// Whether to report the name if nothing uses it.
    unused: bool,
}

/// The local names in scope, innermost last.
#[derive(Default)]
pub(crate) struct Scopes<'src> {
    entries: Vec<Entry<'src>>,
    /// The entries with each name, so that a lookup doesn't search every scope.
    by_name: HashMap<&'src str, Vec<usize>>,
}

impl<'src> Scopes<'src> {
    pub(crate) fn mark(&self) -> Mark {
        Mark(self.entries.len())
    }
    pub(crate) fn add(&mut self, text: &'src str, name: ExprId, report_unused: bool) {
        self.by_name
            .entry(text)
            .or_default()
            .push(self.entries.len());
        self.entries.push(Entry {
            text,
            name,
            unused: report_unused,
        });
    }
    /// Finds a name and records that it is used.
    pub(crate) fn find(&mut self, text: &str) -> Option<ExprId> {
        let index = self.find_index(text)?;
        let entry = &mut self.entries[index];
        entry.unused = false;
        Some(entry.name)
    }
    /// Finds a name added after the mark.
    pub(crate) fn find_since(&self, mark: Mark, text: &str) -> Option<ExprId> {
        self.find_index(text)
            .filter(|index| *index >= mark.0)
            .map(|index| self.entries[index].name)
    }
    fn find_index(&self, text: &str) -> Option<usize> {
        self.by_name.get(text)?.last().copied()
    }
    /// Removes the names added after the mark, and returns the unused ones to report.
    pub(crate) fn leave(&mut self, mark: Mark) -> Vec<ExprId> {
        let mut unused = Vec::new();
        for entry in self.entries.drain(mark.0..) {
            if let Some(indices) = self.by_name.get_mut(entry.text) {
                indices.pop();
            }
            if entry.unused {
                unused.push(entry.name);
            }
        }
        unused
    }
}
