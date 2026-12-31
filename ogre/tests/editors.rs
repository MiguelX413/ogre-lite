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
    fn documentation_uses_the_editor_style() {
        let grammar: serde_json::Value = serde_json::from_str(include_str!(
            "../../editors/vscode/syntaxes/ogre.tmLanguage.json"
        ))
        .unwrap();
        let repository = &grammar["repository"];
        for rule in ["documentation", "block-documentation"] {
            let scopes = repository[rule]["name"].as_str().unwrap();
            assert!(
                scopes
                    .split_whitespace()
                    .any(|scope| scope == "comment.documentation.ogre"),
                "{rule}"
            );
        }
        let comments = repository["comments"]["patterns"].as_array().unwrap();
        let empty = comments
            .iter()
            .find(|rule| rule["match"] == r"/\*\*/")
            .unwrap();
        assert!(
            empty["name"]
                .as_str()
                .unwrap()
                .split_whitespace()
                .any(|scope| scope == "comment.documentation.ogre")
        );
        for ordinary in [
            "comment.line.double-slash.ogre",
            "comment.line.number-sign.ogre",
        ] {
            assert!(comments.iter().any(|rule| rule["name"] == ordinary));
        }
        assert_eq!(repository["block-comment"]["name"], "comment.block.ogre");
    }

    #[test]
    fn brackets_have_separate_opening_and_closing_scopes() {
        let grammar: serde_json::Value = serde_json::from_str(include_str!(
            "../../editors/vscode/syntaxes/ogre.tmLanguage.json"
        ))
        .unwrap();
        let punctuation = grammar["repository"]["punctuation"]["patterns"]
            .as_array()
            .unwrap();
        for (kind, open, close) in [
            ("parens", '(', ')'),
            ("brackets", '[', ']'),
            ("braces", '{', '}'),
        ] {
            for (side, bracket) in [("begin", open), ("end", close)] {
                let scope = format!("punctuation.section.{kind}.{side}.ogre");
                let pattern = format!("\\{bracket}");
                assert!(
                    punctuation
                        .iter()
                        .any(|rule| rule["name"] == scope && rule["match"] == pattern),
                    "{scope}"
                );
            }
        }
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
