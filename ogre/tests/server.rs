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
        fn new() -> Self {
            let mut server = Command::new(env!("CARGO_BIN_EXE_ogre"))
                .arg("lsp")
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
            let mut editor = Self::new();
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
}
