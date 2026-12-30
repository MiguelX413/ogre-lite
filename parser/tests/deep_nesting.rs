#[cfg(test)]
mod tests {
    use parser::{ParseOptions, parse_expression_with_options, parse_file_with_options};
    use std::fmt::{self, Write};
    use std::num::NonZeroUsize;
    use std::panic::catch_unwind;
    use std::process::Command;

    const PROBE: &str = "OGRE_DEEP_STACK_PROBE";

    fn options() -> ParseOptions {
        ParseOptions {
            max_depth: NonZeroUsize::new(10_000).unwrap(),
            max_nodes: NonZeroUsize::new(100_000).unwrap(),
            max_diagnostics: NonZeroUsize::new(100).unwrap(),
        }
    }

    struct CountOutput(usize);
    impl Write for CountOutput {
        fn write_str(&mut self, text: &str) -> fmt::Result {
            self.0 += text.len();
            Ok(())
        }
    }

    fn expressions() {
        for (open, close) in [
            ("(", ")"),
            ("{", "}"),
            ("f(", ")"),
            ("x[", "]"),
            ("x => ", ""),
            ("- ", ""),
            ("1 ** ", ""),
        ] {
            let source = format!("{}1{}", open.repeat(2_000), close.repeat(2_000));
            let parsed = parse_expression_with_options(&source, options());
            assert!(!parsed.has_errors(), "{open}: {:?}", parsed.diagnostics());
            assert!(parsed.ast().get(parsed.root()).is_some());
            let file_source = format!("const deep: U1 := {source};");
            let file = parse_file_with_options(&file_source, options());
            assert!(!file.has_errors(), "{open}: {:?}", file.diagnostics());
            assert_eq!(file.declarations().len(), 1);
        }
    }

    fn types() {
        for (open, close) in [("(", ")"), ("(U1) -> ", ""), ("(", ") -> U1")] {
            let source = format!(
                "type Deep := {}U1{};",
                open.repeat(8_000),
                close.repeat(8_000)
            );
            let parsed = parse_file_with_options(&source, options());
            assert!(!parsed.has_errors(), "{open}: {:?}", parsed.diagnostics());
            assert_eq!(parsed.declarations().len(), 1);
            let ast::Declaration::Type(alias) = &parsed.declarations()[0] else {
                panic!("type alias")
            };
            let (kind, span) = alias.target.clone().into_parts();
            let extracted = ast::TypeExpr { kind, span };
            assert_eq!(extracted, alias.target);
            drop(extracted);
            let copy = parsed.clone();
            assert_eq!(copy, parsed);
            let mut output = CountOutput(0);
            write!(output, "{:?}", alias.target).unwrap();
            assert!(output.0 > source.len());
            drop(copy);
            drop(parsed);
        }
    }

    struct FormattingInterrupted;
    struct InterruptAtName {
        panic: bool,
    }
    impl Write for InterruptAtName {
        fn write_str(&mut self, text: &str) -> fmt::Result {
            match (text, self.panic) {
                ("Name", true) => std::panic::panic_any(FormattingInterrupted),
                ("Name", false) => Err(fmt::Error),
                _ => Ok(()),
            }
        }
    }

    fn formatting_failure() {
        let source = format!("type Deep := {}U1{};", "(".repeat(8_000), ")".repeat(8_000));
        let parsed = parse_file_with_options(&source, options());
        assert!(!parsed.has_errors());
        let ast::Declaration::Type(alias) = &parsed.declarations()[0] else {
            panic!("type alias")
        };
        // The Name is at the bottom of the tree, beyond several stack segments.
        let mut writer = InterruptAtName { panic: false };
        assert!(write!(writer, "{:?}", alias.target).is_err());
        let panic = catch_unwind(|| {
            let owned = alias.target.clone();
            let mut writer = InterruptAtName { panic: true };
            let _ = write!(writer, "{owned:?}");
        })
        .expect_err("the writer must interrupt formatting");
        assert!(panic.is::<FormattingInterrupted>());
        assert_eq!(parsed.clone(), parsed);
    }

    fn limits() {
        let mut opts = options();
        opts.max_depth = NonZeroUsize::new(1_000).unwrap();
        let source = format!("{}1{}", "(".repeat(2_000), ")".repeat(2_000));
        let parsed = parse_expression_with_options(&source, opts);
        assert!(
            parsed
                .diagnostics()
                .iter()
                .any(|d| d.kind == parser::DiagnosticKind::Limit(parser::LimitKind::Depth))
        );
        assert!(parsed.ast().get(parsed.root()).is_some());
        opts.max_depth = options().max_depth;
        opts.max_nodes = NonZeroUsize::new(1_000).unwrap();
        let source = format!("type Deep := {}U1{};", "(".repeat(2_000), ")".repeat(2_000));
        let parsed = parse_file_with_options(&source, opts);
        assert!(
            parsed
                .diagnostics()
                .iter()
                .any(|d| d.kind == parser::DiagnosticKind::Limit(parser::LimitKind::Nodes))
        );
    }

    #[test]
    fn high_custom_depth_survives_parsing_and_ast_operations() {
        if let Ok(probe) = std::env::var(PROBE) {
            std::thread::Builder::new()
                .stack_size(128 * 1024)
                .spawn(move || match probe.as_str() {
                    "expressions" => expressions(),
                    "types" => types(),
                    "limits" => limits(),
                    "formatting_failure" => formatting_failure(),
                    _ => panic!("unknown stack probe"),
                })
                .unwrap()
                .join()
                .unwrap();
            return;
        }
        // Stack overflow aborts the process, so isolate each probe.
        for probe in ["expressions", "types", "limits", "formatting_failure"] {
            let output = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "tests::high_custom_depth_survives_parsing_and_ast_operations",
                ])
                .env(PROBE, probe)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{probe}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        }
    }
}
