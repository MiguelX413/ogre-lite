//! Keeps the editor files in step with the language.

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use syntax::Keyword;

    /// Every keyword, and the other words that editors show like one.
    fn expected() -> BTreeSet<String> {
        let keywords = Keyword::ALL.iter().map(ToString::to_string);
        let others = ["forall", "true", "false"].map(str::to_owned);
        keywords.chain(others).collect()
    }

    #[test]
    fn the_grammar_has_every_keyword() {
        let grammar = include_str!("../../editors/vscode/syntaxes/ogre.tmLanguage.json");
        // They are in patterns such as `\b(if|then)\b`, with each backslash written twice.
        let found: BTreeSet<_> = grammar
            .split(r"\\b(")
            .filter_map(|rest| rest.split_once(r")\\b"))
            .map(|(words, _)| words)
            .filter(|words| {
                words
                    .chars()
                    .all(|char| char.is_ascii_lowercase() || char == '|')
            })
            .flat_map(|words| words.split('|'))
            .map(str::to_owned)
            .collect();
        assert_eq!(found, expected());
    }

    #[test]
    fn the_vim_file_has_every_keyword() {
        let found: BTreeSet<_> = include_str!("../../editors/vim/syntax/ogre.vim")
            .lines()
            .filter_map(|line| line.strip_prefix("syntax keyword "))
            .flat_map(|line| line.split_whitespace().skip(1))
            .map(str::to_owned)
            .collect();
        assert_eq!(found, expected());
    }
}
