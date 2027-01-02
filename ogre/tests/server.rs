//! Talks to `ogre lsp` like an editor.

#[cfg(test)]
mod tests {
    use lsp_server::{Message, Notification, Request, Response};
    use serde_json::{Value, json};
    use std::io::BufReader;
    use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

    const FILE: &str = "file:///folder/a%20file.ogre";

    struct Editor {
        server: Child,
        input: ChildStdin,
        output: BufReader<ChildStdout>,
        requests: i32,
    }

    impl Editor {
        /// Starts a server without setting it up.
        fn new(arguments: &[&str]) -> Self {
            let mut server = Command::new(env!("CARGO_BIN_EXE_ogre"))
                .arg("lsp")
                .args(arguments)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            Self {
                input: server.stdin.take().unwrap(),
                output: BufReader::new(server.stdout.take().unwrap()),
                server,
                requests: 0,
            }
        }
        fn start(capabilities: &Value) -> Self {
            Self::start_with(&[], capabilities)
        }
        fn start_with(arguments: &[&str], capabilities: &Value) -> Self {
            let mut editor = Self::new(arguments);
            editor.request("initialize", json!({ "capabilities": capabilities }));
            editor.notify("initialized", json!({}));
            editor
        }
        fn open(source: &str) -> Self {
            let mut editor = Self::start(&json!({}));
            editor.did_open(source);
            editor
        }
        fn did_open(&mut self, source: &str) {
            let document =
                json!({ "uri": FILE, "languageId": "ogre", "version": 1_i32, "text": source });
            self.notify("textDocument/didOpen", json!({ "textDocument": document }));
        }
        fn change(&mut self, version: i32, source: &str) {
            let params = json!({
                "textDocument": { "uri": FILE, "version": version },
                "contentChanges": [{ "text": source }],
            });
            self.notify("textDocument/didChange", params);
        }
        fn notify(&mut self, method: &str, params: Value) {
            let notification = Notification::new(method.to_owned(), params);
            Message::from(notification).write(&mut self.input).unwrap();
        }
        fn read(&mut self) -> Message {
            Message::read(&mut self.output).unwrap().unwrap()
        }
        fn respond(&mut self, method: &str, params: Value) -> Response {
            self.requests += 1_i32;
            let request = Request::new(self.requests.into(), method.to_owned(), params);
            Message::from(request).write(&mut self.input).unwrap();
            loop {
                if let Message::Response(response) = self.read() {
                    assert_eq!(response.id, self.requests.into());
                    return response;
                }
            }
        }
        fn request(&mut self, method: &str, params: Value) -> Value {
            self.respond(method, params).response_result.unwrap()
        }
        /// The next problems that the server sends.
        fn problems(&mut self) -> Value {
            let Message::Notification(notification) = self.read() else {
                panic!("expected problems");
            };
            assert_eq!(notification.method, "textDocument/publishDiagnostics");
            assert_eq!(notification.params["uri"], FILE);
            notification.params
        }
        fn format(&mut self) -> Value {
            let params = json!({
                "textDocument": { "uri": FILE },
                "options": { "tabSize": 2_i32, "insertSpaces": false },
            });
            self.request("textDocument/formatting", params)
        }
        /// Asks about the `^` in a line under the code, which is opened without that line.
        fn at(&mut self, method: &str, source: &str, extra: &Value) -> Response {
            let (source, position) = marked(source);
            self.did_open(&source);
            let mut params = json!({ "textDocument": { "uri": FILE }, "position": position });
            for (key, value) in extra.as_object().unwrap() {
                params[key] = value.clone();
            }
            self.respond(&format!("textDocument/{method}"), params)
        }
        fn stop(mut self) {
            self.request("shutdown", Value::Null);
            self.notify("exit", Value::Null);
            assert!(self.server.wait().unwrap().success());
        }
    }

    fn range(line: usize, start: usize, end: usize) -> Value {
        json!({
            "start": { "line": line, "character": start },
            "end": { "line": line, "character": end },
        })
    }

    /// Removes the line with only a `^`, and returns the position above it.
    fn marked(source: &str) -> (String, Value) {
        let mut lines: Vec<_> = source.lines().collect();
        let mark = lines.iter().position(|line| line.trim() == "^").unwrap();
        let character = lines.remove(mark).len() - 1;
        let position = json!({ "line": mark - 1, "character": character });
        (lines.join("\n"), position)
    }
    /// The text of a range on one line.
    fn text<'a>(source: &'a str, range: &Value) -> &'a str {
        let number = |place: &str, key: &str| {
            let value = range[place][key].as_u64().unwrap();
            usize::try_from(value).unwrap()
        };
        assert_eq!(number("start", "line"), number("end", "line"));
        let line = source.lines().nth(number("start", "line")).unwrap();
        &line[number("start", "character")..number("end", "character")]
    }

    #[test]
    fn warnings_have_the_levels_from_the_command() {
        let arguments = [
            "--lint",
            "unused-name=off",
            "--lint=trusted-condition=error",
        ];
        let mut editor = Editor::start_with(&arguments, &json!({}));
        editor.did_open("const f: U8 -> U8 := x => { trust 1 / 3 == 0; 1 };");
        let problems = editor.problems();
        let diagnostics = problems["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0]["severity"], 1_i32);
        assert_eq!(diagnostics[0]["range"], range(0, 34, 44));
    }

    #[test]
    fn problems_follow_the_changes() {
        let mut editor = Editor::open("/* 😀 */ const a: U24 := b;\nconst c := 1;");
        let problems = editor.problems();
        assert_eq!(problems["version"], 1_i32);
        let diagnostics = problems["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics[0]["range"], range(0, 25, 26));
        assert_eq!(diagnostics[0]["severity"], 1_i32);
        assert_eq!(diagnostics[0]["source"], "ogre");

        // Only the last of several quick changes is checked.
        for version in 2_i32..=20_i32 {
            editor.change(version, "const a: U24 := b;");
        }
        editor.change(21, "const a: U24 := 1;");
        let mut problems = editor.problems();
        while problems["version"] != 21_i32 {
            problems = editor.problems();
        }
        assert_eq!(problems["diagnostics"], json!([]));

        editor.change(22, "const a: U24 := b;");
        assert_ne!(editor.problems()["diagnostics"], json!([]));
        let closed = json!({ "textDocument": { "uri": FILE } });
        editor.notify("textDocument/didClose", closed);
        assert_eq!(editor.problems()["diagnostics"], json!([]));
        editor.stop();
    }

    #[test]
    fn documentation_example_errors_have_source_ranges() {
        let mut editor = Editor::open("/// ```\n/// missing\n/// ```\nconst a: Nat := 1;");
        let problems = editor.problems();
        let diagnostics = problems["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0]["range"], range(1, 4, 11));
        assert_eq!(
            diagnostics[0]["message"],
            "in documentation example: nothing has this name"
        );
        editor.stop();
    }

    #[test]
    fn repeated_names_show_the_other_one() {
        let source = "const a: U24 := 1;\nconst a: U24 := 2;";
        let mut editor = Editor::open(source);
        let problems = editor.problems();
        let diagnostic = &problems["diagnostics"][0];
        let message = diagnostic["message"].as_str().unwrap();
        assert!(message.ends_with("(the other one is at 1:7)"), "{message}");
        editor.stop();

        let mut editor = Editor::start(&json!({
            "textDocument": { "publishDiagnostics": { "relatedInformation": true } },
        }));
        editor.did_open(source);
        let problems = editor.problems();
        let diagnostic = &problems["diagnostics"][0];
        let location = &diagnostic["relatedInformation"][0]["location"];
        assert_eq!(*location, json!({ "uri": FILE, "range": range(0, 6, 7) }));
        editor.stop();
    }

    #[test]
    fn files_are_formatted() {
        let mut editor = Editor::open("const a:=1 ;\n\n");
        let edits = json!([{
            "range": {
                "start": { "line": 0_i32, "character": 0_i32 },
                "end": { "line": 2_i32, "character": 0_i32 },
            },
            "newText": "const a := 1;\n",
        }]);
        assert_eq!(editor.format(), edits);
        editor.change(2, "const a := 1;\n");
        assert_eq!(editor.format(), json!([]));
        editor.change(3, "const a := ;");
        assert_eq!(editor.format(), Value::Null);
        editor.stop();
    }

    #[test]
    fn bad_requests_leave_the_server_running() {
        let mut editor = Editor::start(&json!({}));
        let code = |response: Response| response.response_result.unwrap_err().code;
        assert_eq!(code(editor.respond("unknown", Value::Null)), -32_601_i32);
        let formatting = "textDocument/formatting";
        assert_eq!(code(editor.respond(formatting, json!({}))), -32_602_i32);
        let closed = json!({ "textDocument": { "uri": FILE }, "options":
            { "tabSize": 4_i32, "insertSpaces": true } });
        assert_eq!(code(editor.respond(formatting, closed)), -32_602_i32);
        editor.stop();
    }

    #[test]
    fn leaving_early_fails() {
        let mut editor = Editor::start(&json!({}));
        editor.notify("exit", Value::Null);
        assert_eq!(editor.server.wait().unwrap().code(), Some(1_i32));

        let Editor { mut server, .. } = Editor::start(&json!({}));
        assert_eq!(server.wait().unwrap().code(), Some(1_i32));
    }

    #[test]
    fn hovering_shows_types() {
        let mut editor = Editor::start(&json!({}));
        for (source, expected) in [
            (
                "const f: U8 -> U8 := x => x;\nconst a := f(1);\n           ^",
                "const f: U8 -> U8",
            ),
            (
                "const f: U8 -> U8 := x => x;\n                          ^",
                "x: U8",
            ),
            (
                "const same: ∀T. T -> T := x => x;\n      ^",
                "const same: ∀T. T -> T",
            ),
            (
                "const a: Option(U8) := Option::some(5);\n                               ^",
                "some: U8 -> Option(U8)",
            ),
            ("const a: U8 := 1;\n         ^", "U8: $"),
            // The end of a name counts too.
            ("const a: U8 := 1;\n       ^", "const a: U8"),
        ] {
            let response = editor.at("hover", source, &json!({}));
            let hover = response.response_result.unwrap();
            let expected = format!("```ogre\n{expected}\n```");
            assert_eq!(hover["contents"]["value"], expected, "{source}");
        }
        for source in ["const a: U8 := 1;\n ^", "const a := missing;\n           ^"] {
            let response = editor.at("hover", source, &json!({}));
            assert_eq!(response.response_result.unwrap(), Value::Null, "{source}");
        }
        editor.stop();
    }

    #[test]
    fn hovering_shows_documentation() {
        let mut editor = Editor::start(&json!({}));
        let source = "/// Adds one.
/// ```
/// next(1)
/// ```
const next: U8 -> U8 := x => x + 1;
const a := next(1);
             ^";
        let mut hover = |source: &str| {
            let response = editor.at("hover", source, &json!({}));
            let hover = response.response_result.unwrap();
            hover["contents"]["value"].as_str().unwrap().to_owned()
        };
        assert_eq!(
            hover(source),
            "```ogre\nconst next: U8 -> U8\n```\n\nAdds one.\n```ogre\nnext(1)\n```"
        );
        assert_eq!(
            hover("const a: Option(U8) := Option::none();\n         ^"),
            "```ogre\ntype Option: $ -> $\n```\n\nA value that may be missing."
        );
        editor.stop();
    }

    #[test]
    fn names_lead_to_their_definition() {
        let mut editor = Editor::start(&json!({}));
        let point = "type Point := (x: U8) × (y: U8);\nconst p := Point::new(x := 1, y := 2);";
        for (source, expected) in [
            ("const a := b;\n           ^\nconst b := 1;", range(1, 6, 7)),
            (
                "const f := (x: U8) => x;\n                      ^",
                range(0, 12, 13),
            ),
            (
                &format!("{point}\nconst a := p.y;\n             ^"),
                range(0, 25, 26),
            ),
            (
                &format!("{point}\nconst a := p.1;\n             ^"),
                range(0, 25, 26),
            ),
            (
                &format!("{point}\nconst q := Point::new;\n                  ^"),
                range(0, 5, 10),
            ),
        ] {
            let response = editor.at("definition", source, &json!({}));
            let location = response.response_result.unwrap();
            assert_eq!(
                location,
                json!({ "uri": FILE, "range": expected }),
                "{source}"
            );
        }
        // This one is in the standard file.
        let source = "const a: Option(U8) := Option::none();\n         ^";
        let response = editor.at("definition", source, &json!({}));
        assert_eq!(response.response_result.unwrap(), Value::Null);
        editor.stop();
    }

    #[test]
    fn uses_are_found() {
        let mut editor = Editor::start(&json!({}));
        let source = "type Point := (x: U8) × (y: U8);
               ^
const p := Point::new(x := 1, y := 2);
const x := p.x;
const f: Point -> U8 := Point::new(x := a, y := _) => a;";
        for (with_definition, expected) in [
            (true, vec![(0, 15), (1, 22), (2, 13), (3, 35)]),
            (false, vec![(1, 22), (2, 13), (3, 35)]),
        ] {
            let context = json!({ "context": { "includeDeclaration": with_definition } });
            let response = editor.at("references", source, &context);
            let expected: Vec<_> = expected
                .into_iter()
                .map(|(line, start)| json!({ "uri": FILE, "range": range(line, start, start + 1) }))
                .collect();
            assert_eq!(response.response_result.unwrap(), json!(expected));
        }
        editor.stop();
    }

    #[test]
    fn renaming_keeps_meanings() {
        let mut editor = Editor::start(&json!({}));
        let source = "const a: U8 := 1;
      ^
const f: U8 -> U8 := b => a + b;
const g := (a: U8) => a;";
        let prepared = editor.at("prepareRename", source, &json!({}));
        assert_eq!(prepared.response_result.unwrap(), range(0, 6, 7));
        let response = editor.at("rename", source, &json!({ "newName": "longer" }));
        let expected = json!({ "changes": { FILE: [
            { "range": range(0, 6, 7), "newText": "longer" },
            { "range": range(1, 26, 27), "newText": "longer" },
        ] } });
        assert_eq!(response.response_result.unwrap(), expected);
        // `f` is taken, and `b` would be the argument of `f`.
        for (new, expected) in [
            ("f", "`f` already has another meaning here"),
            ("b", "`b` already has another meaning here"),
            ("U9", "`U9` already has another meaning here"),
            ("if", "`if` isn't a name"),
            ("c d", "`c d` isn't a name"),
            ("", "`` isn't a name"),
        ] {
            let response = editor.at("rename", source, &json!({ "newName": new }));
            assert_eq!(response.response_result.unwrap_err().message, expected);
        }
        for (source, expected) in [
            (
                "type P := (x: U8) × (y: U8);\n           ^",
                "the names of parts can't be renamed yet",
            ),
            (
                "const a := (b: U8) × (c: U8) -> U8;\n            ^",
                "the names of parts can't be renamed yet",
            ),
            (
                "const a: U8 := 1;\n         ^",
                "this name comes with the language",
            ),
            (
                "const a: Bool := 1;\n         ^",
                "this name comes with the language",
            ),
        ] {
            let response = editor.at("prepareRename", source, &json!({}));
            assert_eq!(response.response_result.unwrap_err().message, expected);
        }
        editor.stop();
    }

    #[test]
    fn examples_have_hover_types_and_definitions() {
        let mut editor = Editor::start(&json!({}));
        let source = "/// Increments a number.
/// ```
/// inc(1)
/// ```
const inc: U8 -> U8 := x => x + 1;";
        editor.did_open(source);
        let params = json!({ "textDocument": { "uri": FILE }, "position": { "line": 2_i32, "character": 5_i32 } });
        let hover = editor.request("textDocument/hover", params.clone());
        assert_eq!(hover["range"], range(2, 4, 7));
        assert!(
            hover["contents"]["value"]
                .as_str()
                .unwrap()
                .starts_with("```ogre\nconst inc: U8 -> U8\n```\n\nIncrements a number.")
        );
        let definition = editor.request("textDocument/definition", params);
        let colours = editor.request(
            "textDocument/semanticTokens/full",
            json!({ "textDocument": { "uri": FILE } }),
        );
        assert_eq!(
            &colours["data"].as_array().unwrap()[..5],
            [2_u32, 4, 3, 5, 0].map(|number| json!(number))
        );
        assert_eq!(definition["range"], range(4, 6, 9));

        let hover = editor.at("hover", "/// ```\n/// { let local: U8 := 1; local }\n                            ^\n/// ```\nconst a: U8 := 1;", &json!({}));
        assert_eq!(
            hover.response_result.unwrap()["contents"]["value"],
            "```ogre\nlocal: U8\n```"
        );
        let source = "/// ```\n/// point.x\n          ^\n/// ```\nconst Point := (x: U8) × (y: U8);\nconst point: Point := (x := 1, y := 2);";
        let definition = editor.at("definition", source, &json!({}));
        assert_eq!(
            definition.response_result.unwrap()["range"],
            range(3, 16, 17)
        );
        editor.stop();
    }

    #[test]
    fn example_names_are_scoped_for_references_and_rename() {
        let mut editor = Editor::start(&json!({}));
        let source = "/// ```
/// one
     ^
/// ```
/// ```
/// const one: U8 := 2;
/// const two: U8 := one;
/// ```
const one: U8 := 1;
const after := one;";
        let uses = editor.at(
            "references",
            source,
            &json!({ "context": { "includeDeclaration": true } }),
        );
        let uses = uses.response_result.unwrap();
        let uses: Vec<_> = uses
            .as_array()
            .unwrap()
            .iter()
            .map(|location| location["range"].clone())
            .collect();
        assert_eq!(uses, [range(1, 4, 7), range(7, 6, 9), range(8, 15, 18)]);
        let renamed = editor.at("rename", source, &json!({ "newName": "first" }));
        let renamed = renamed.response_result.unwrap();
        let edits = renamed["changes"][FILE].as_array().unwrap();
        assert_eq!(edits.len(), 3);
        assert!(edits.iter().all(|edit| edit["newText"] == "first"));

        let local = source.replace("/// one\n     ^", "/// one").replace(
            "/// const two: U8 := one;",
            "/// const two: U8 := one;\n                      ^",
        );
        let uses = editor.at(
            "references",
            &local,
            &json!({ "context": { "includeDeclaration": true } }),
        );
        assert_eq!(uses.response_result.unwrap().as_array().unwrap().len(), 2);
        let renamed = editor.at("rename", &local, &json!({ "newName": "own" }));
        assert_eq!(
            renamed.response_result.unwrap()["changes"][FILE]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        let collision = "/// ```\n/// const other: U8 := 2;\n/// const used: U8 := one;\n/// ```\nconst one: U8 := 1;\n      ^";
        let renamed = editor.at("rename", collision, &json!({ "newName": "other" }));
        assert_eq!(
            renamed.response_result.unwrap_err().message,
            "`other` already has another meaning here"
        );
        editor.stop();
    }

    #[test]
    fn the_outline_lists_declarations() {
        fn lines(symbols: &Value, depth: usize, source: &str, found: &mut Vec<String>) {
            for symbol in symbols.as_array().unwrap() {
                let name = symbol["name"].as_str().unwrap();
                assert_eq!(text(source, &symbol["selectionRange"]), name);
                let (kind, detail) = (&symbol["kind"], symbol["detail"].as_str());
                let detail = detail.unwrap_or("?");
                found.push(format!("{}{kind} {name}: {detail}", "  ".repeat(depth)));
                lines(&symbol["children"], depth + 1, source, found);
            }
        }
        let source = "const a: U8 := 1;
const f: U8 -> U8 := x => x;
const Word := U8;
type Point := (x: U8) >< Word;
type Maybe: $ -> $ := T => (none: Unit) <+> (some: T);
type Meters := (length: U8);
class Default: $ -> $ := T => (default: T);
instance Default(U8) := (default := 1);
instance Eq(Meters);";
        let mut editor = Editor::open(source);
        let document = json!({ "textDocument": { "uri": FILE } });
        let symbols = editor.request("textDocument/documentSymbol", document);
        let mut found = Vec::new();
        lines(&symbols, 0, source, &mut found);
        assert_eq!(
            found,
            [
                "14 a: U8",
                "12 f: U8 -> U8",
                "5 Word: $",
                "23 Point: $",
                "  8 x: U8",
                "10 Maybe: $ -> $",
                "  22 none: Unit",
                "  22 some: T",
                "23 Meters: $",
                "  8 length: U8",
                "11 Default: $ -> $",
                "  6 default: T",
                "19 Default(U8): ?",
                "19 Eq(Meters): ?",
            ]
        );
        editor.stop();
    }

    #[test]
    fn names_are_coloured_by_what_they_are() {
        let source = "type Maybe: $ -> $ := T => (none: Unit) <+> (some: T);
const f: ∀A. A -> U8 := x => { let y := 1; one };
const one: U8 := 1; const yes := true;
const m := Maybe::some(one); const n := missing;";
        let mut editor = Editor::start(&json!({}));
        let provider = "semanticTokensProvider";
        let started = Editor::new(&[]).respond("initialize", json!({ "capabilities": {} }));
        let legend = started.response_result.unwrap()["capabilities"][provider]["legend"].clone();
        editor.did_open(source);
        let document = json!({ "textDocument": { "uri": FILE } });
        let tokens = editor.request("textDocument/semanticTokens/full", document);
        let numbers = tokens["data"].as_array().unwrap().iter();
        let numbers: Vec<_> = numbers
            .map(|number| usize::try_from(number.as_u64().unwrap()).unwrap())
            .collect();
        let (mut line, mut start) = (0, 0);
        let mut found = Vec::new();
        for token in numbers.chunks(5) {
            line += token[0];
            start = if token[0] == 0 {
                start + token[1]
            } else {
                token[1]
            };
            let text: Vec<_> = source.lines().nth(line).unwrap().encode_utf16().collect();
            let text = String::from_utf16(&text[start..start + token[2]]).unwrap();
            let mut words = vec![
                text,
                legend["tokenTypes"][token[3]].as_str().unwrap().to_owned(),
            ];
            for (index, modifier) in legend["tokenModifiers"]
                .as_array()
                .unwrap()
                .iter()
                .enumerate()
            {
                if token[4] >> index & 1 == 1 {
                    words.push(modifier.as_str().unwrap().to_owned());
                }
            }
            found.push(words.join(" "));
        }
        assert_eq!(
            found,
            [
                "Maybe type declaration",
                "T type declaration",
                "none enumMember declaration",
                "Unit type defaultLibrary",
                "some enumMember declaration",
                "T type",
                "f function declaration",
                "A typeParameter declaration",
                "A typeParameter",
                "U8 type defaultLibrary",
                "x parameter declaration",
                "y variable declaration",
                "one variable readonly",
                "one variable declaration readonly",
                "U8 type defaultLibrary",
                "yes variable declaration readonly",
                "m variable declaration readonly",
                "Maybe type",
                "some enumMember",
                "one variable readonly",
                "n variable declaration readonly",
            ]
        );
        editor.stop();
    }

    #[test]
    fn types_that_are_left_out_are_shown() {
        let source = "const a: U8 := 1;
const b := a;
const Word := U8;
const f: U8 -> U8 -> Option(U8) -> U8 := x => y => match {
    Option::some(z) => { let w := z; let v: U8 := w; v },
    Option::none() => { let g := (u: U8) => u; g(x) },
};
const n := missing;";
        let mut editor = Editor::open(source);
        let mut hints = |first: usize, last: usize| {
            let params = json!({
                "textDocument": { "uri": FILE },
                "range": {
                    "start": { "line": first, "character": 0_i32 },
                    "end": { "line": last, "character": 0_i32 },
                },
            });
            let hints = editor.request("textDocument/inlayHint", params);
            let hints = hints.as_array().unwrap().iter().map(|hint| {
                let position = &hint["position"];
                let label = hint["label"].as_str().unwrap();
                format!("{}:{}{label}", position["line"], position["character"])
            });
            hints.collect::<Vec<_>>()
        };
        let expected = ["1:7: U8", "4:18: U8", "4:30: U8", "5:29: U8 -> U8"];
        assert_eq!(hints(0, 9), expected);
        assert_eq!(hints(2, 5), expected[1..3]);
        editor.stop();
    }
}
