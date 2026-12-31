#[cfg(test)]
mod tests {
    use parser::{ParseOptions, parse_expression_with_options, parse_file_with_options};
    use std::num::NonZeroUsize;
    use std::process::Command;

    const PROBE: &str = "OGRE_DEEP_STACK_PROBE";

    fn options() -> ParseOptions {
        ParseOptions {
            max_depth: NonZeroUsize::new(10_000).unwrap(),
            max_nodes: NonZeroUsize::new(100_000).unwrap(),
            max_diagnostics: NonZeroUsize::new(100).unwrap(),
            ..ParseOptions::default()
        }
    }

    fn expressions() {
        for (open, close) in [
            ("(", ")"),
            ("{", "}"),
            ("f(", ")"),
            ("x[", "]"),
            ("x => ", ""),
            ("U1 -> ", ""),
            ("∀T. ", ""),
            ("$ -> (", ")"),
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
                    "limits" => limits(),
                    _ => panic!("unknown stack probe"),
                })
                .unwrap()
                .join()
                .unwrap();
            return;
        }
        // Stack overflow aborts the process, so isolate each probe.
        for probe in ["expressions", "limits"] {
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
