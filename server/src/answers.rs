//! Answers what an editor asks about an open file.

use crate::analysis::{Analysis, Name, Origin};
use crate::outline::Symbol;
use crate::positions::{everything, offset, range};
use crate::{failure, rename};
use formatter::{FormatError, format};
use lsp_server::{ErrorCode, ResponseError};
use lsp_types::{
    DocumentSymbol, Hover, HoverContents, InlayHint, InlayHintKind, Location, MarkupContent,
    MarkupKind, Position, PrepareRenameResponse, Range, SemanticToken, SemanticTokenModifier,
    SemanticTokenType, SemanticTokens, SemanticTokensLegend, TextEdit, Uri,
};
use std::cell::OnceCell;
use syntax::LintLevels;

/// An open file, as the editor has it.
pub(crate) struct Document {
    pub(crate) uri: Uri,
    pub(crate) version: i32,
    pub(crate) source: String,
    /// Whether the editor has the problems of this version.
    pub(crate) is_checked: bool,
    lints: LintLevels,
    analysis: OnceCell<Analysis>,
}

const ROLES: [SemanticTokenType; 9] = [
    SemanticTokenType::TYPE,
    SemanticTokenType::INTERFACE,
    SemanticTokenType::TYPE_PARAMETER,
    SemanticTokenType::PARAMETER,
    SemanticTokenType::VARIABLE,
    SemanticTokenType::FUNCTION,
    SemanticTokenType::METHOD,
    SemanticTokenType::PROPERTY,
    SemanticTokenType::ENUM_MEMBER,
];
const MODIFIERS: [SemanticTokenModifier; 3] = [
    SemanticTokenModifier::DECLARATION,
    SemanticTokenModifier::READONLY,
    SemanticTokenModifier::DEFAULT_LIBRARY,
];

/// The names of the roles and modifiers, which tokens refer to by index.
pub(crate) fn legend() -> SemanticTokensLegend {
    SemanticTokensLegend {
        token_types: ROLES.to_vec(),
        token_modifiers: MODIFIERS.to_vec(),
    }
}

impl Document {
    pub(crate) fn new(uri: Uri, version: i32, source: String, lints: LintLevels) -> Self {
        Self {
            uri,
            version,
            source,
            is_checked: false,
            lints,
            analysis: OnceCell::new(),
        }
    }
    pub(crate) fn analysis(&self) -> &Analysis {
        self.analysis
            .get_or_init(|| Analysis::new(&self.source, self.lints))
    }
    fn name_at(&self, position: Position) -> Option<&Name> {
        self.analysis().name_at(offset(&self.source, position))
    }

    /// A file with syntax errors stays as it is. The errors are already shown.
    pub(crate) fn format(&self) -> Result<Option<Vec<TextEdit>>, ResponseError> {
        match format(&self.source) {
            Ok(formatted) if formatted == self.source => Ok(Some(Vec::new())),
            Ok(formatted) => Ok(Some(vec![TextEdit::new(
                everything(&self.source),
                formatted,
            )])),
            Err(FormatError::Syntax(_)) => Ok(None),
            Err(error @ FormatError::Changed) => {
                Err(failure(ErrorCode::RequestFailed, error.to_string()))
            }
        }
    }
    pub(crate) fn hover(&self, position: Position) -> Option<Hover> {
        let name = self.name_at(position)?;
        let description = name.description.as_ref()?;
        let mut value = format!("```ogre\n{description}\n```");
        if let Some(documentation) = self.analysis().documentation(name) {
            value.push_str("\n\n");
            value.push_str(documentation);
        }
        Some(Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value,
            }),
            range: Some(range(&self.source, name.span)),
        })
    }
    pub(crate) fn definition(&self, position: Position) -> Option<Location> {
        let span = self.name_at(position)?.definition?;
        Some(Location::new(self.uri.clone(), range(&self.source, span)))
    }
    pub(crate) fn uses(&self, position: Position, with_definition: bool) -> Option<Vec<Location>> {
        let name = self.name_at(position)?;
        let uses = self
            .analysis()
            .uses(name)
            .filter(|name| with_definition || !name.introduces)
            .map(|name| Location::new(self.uri.clone(), range(&self.source, name.span)));
        Some(uses.collect())
    }
    /// The name that a rename would change.
    pub(crate) fn renamed(
        &self,
        position: Position,
    ) -> Result<Option<PrepareRenameResponse>, ResponseError> {
        let Some(name) = self.name_at(position) else {
            return Ok(None);
        };
        match rename::obstacle(name) {
            Some(obstacle) => Err(failure(ErrorCode::RequestFailed, obstacle.to_owned())),
            None => Ok(Some(PrepareRenameResponse::Range(range(
                &self.source,
                name.span,
            )))),
        }
    }
    pub(crate) fn rename(
        &self,
        position: Position,
        new: &str,
    ) -> Result<Option<Vec<TextEdit>>, ResponseError> {
        let Some(name) = self.name_at(position) else {
            return Ok(None);
        };
        let spans = rename::rename(&self.source, self.analysis(), name, new)
            .map_err(|message| failure(ErrorCode::RequestFailed, message))?;
        let edits = spans
            .into_iter()
            .map(|span| TextEdit::new(range(&self.source, span), new.to_owned()));
        Ok(Some(edits.collect()))
    }
    pub(crate) fn outline(&self) -> Vec<DocumentSymbol> {
        let symbols = self.analysis().outline.iter();
        symbols.map(|symbol| self.symbol(symbol)).collect()
    }
    #[expect(
        deprecated,
        reason = "the type still has a field that nothing should use"
    )]
    fn symbol(&self, symbol: &Symbol) -> DocumentSymbol {
        let children = symbol.children.iter();
        DocumentSymbol {
            name: symbol.name.clone(),
            detail: symbol.detail.clone(),
            kind: symbol.kind,
            tags: None,
            deprecated: None,
            range: range(&self.source, symbol.span),
            selection_range: range(&self.source, symbol.name_span),
            children: Some(children.map(|child| self.symbol(child)).collect()),
        }
    }
    pub(crate) fn colours(&self) -> SemanticTokens {
        let mut data = Vec::new();
        let mut last = Position::default();
        for name in &self.analysis().names {
            let text = &self.source[name.span.byte_start..name.span.byte_end];
            // The grammar shows these like the literals they stand for.
            if name.origin == Origin::Language && matches!(text, "true" | "false") {
                continue;
            }
            let Range { start, end } = range(&self.source, name.span);
            let delta_line = start.line - last.line;
            let delta_start = if delta_line == 0 {
                start.character - last.character
            } else {
                start.character
            };
            data.push(SemanticToken {
                delta_line,
                delta_start,
                length: end.character - start.character,
                token_type: index(&ROLES, &name.role),
                token_modifiers_bitset: modifiers(name),
            });
            last = start;
        }
        SemanticTokens {
            result_id: None,
            data,
        }
    }
    pub(crate) fn hints(&self, within: Range) -> Vec<InlayHint> {
        let hints = self.analysis().hints.iter();
        hints
            .map(|(span, ty)| (range(&self.source, *span).end, ty))
            .filter(|(position, _)| within.start <= *position && *position <= within.end)
            .map(|(position, ty)| InlayHint {
                position,
                label: format!(": {ty}").into(),
                kind: Some(InlayHintKind::TYPE),
                text_edits: None,
                tooltip: None,
                padding_left: None,
                padding_right: None,
                data: None,
            })
            .collect()
    }
}

fn modifiers(name: &Name) -> u32 {
    let given = [
        (name.introduces, SemanticTokenModifier::DECLARATION),
        (name.is_constant, SemanticTokenModifier::READONLY),
        (
            name.origin == Origin::Language,
            SemanticTokenModifier::DEFAULT_LIBRARY,
        ),
    ];
    given
        .iter()
        .filter(|(applies, _)| *applies)
        .map(|(_, modifier)| 1 << index(&MODIFIERS, modifier))
        .sum()
}

fn index<T: PartialEq>(legend: &[T], item: &T) -> u32 {
    let index = legend.iter().position(|other| other == item);
    index
        .and_then(|index| u32::try_from(index).ok())
        .expect("everything used is in the legend")
}
