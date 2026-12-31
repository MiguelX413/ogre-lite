use parser::ParsedFile;
use std::mem::discriminant;
use syntax::{Comment, Delimiter, Punct, Token, TokenType};

/// The tokens to print, without the commas that end lists.
pub(crate) fn significant<'src>(tokens: &[Token<'src>]) -> Vec<Token<'src>> {
    let mut kept: Vec<_> = Vec::with_capacity(tokens.len());
    let mut before_closer = false;
    for token in tokens.iter().rev() {
        match token.token_type {
            TokenType::Punct(Punct::Comma) if before_closer => continue,
            TokenType::Comment(_) => {}
            kind => {
                before_closer = matches!(
                    kind,
                    TokenType::Delimiter(Delimiter::ParRight | Delimiter::CurlyRight)
                );
            }
        }
        kept.push(*token);
    }
    kept.reverse();
    kept
}

/// The text of a token as it is printed.
pub(crate) fn text<'src>(token: &Token<'src>) -> &'src str {
    if matches!(token.token_type, TokenType::Comment(Comment::Line { .. })) {
        token.lexeme.trim_ascii_end()
    } else {
        token.lexeme
    }
}

/// Whether two files have the same tokens, comments and syntax trees, apart from spans and
/// the commas that end lists.
pub(crate) fn same_program(before: &ParsedFile<'_>, after: &ParsedFile<'_>) -> bool {
    let texts = |file: &ParsedFile<'_>| {
        significant(file.tokens())
            .iter()
            .map(|token| (discriminant(&token.token_type), text(token).to_owned()))
            .collect::<Vec<_>>()
    };
    !after.has_errors()
        && texts(before) == texts(after)
        && before
            .ast()
            .iter()
            .map(|(_, node)| discriminant(&node.kind))
            .eq(after.ast().iter().map(|(_, node)| discriminant(&node.kind)))
        && before
            .ast()
            .statements()
            .map(|(_, statement)| discriminant(&statement.kind))
            .eq(after
                .ast()
                .statements()
                .map(|(_, statement)| discriminant(&statement.kind)))
}
