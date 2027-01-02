//! Runs the `ogre` command.

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};

    const MESSY: &str = "const a:=1 ;";
    const TIDY: &str = "const a := 1;\n";

    /// Makes an empty folder for one test.
    fn folder(name: &str) -> PathBuf {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        if path.exists() {
            fs::remove_dir_all(&path).unwrap();
        }
        fs::create_dir_all(&path).unwrap();
        path
    }
    fn ogre(folder: &Path, arguments: &[&str], input: &str) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_ogre"))
            .args(arguments)
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // The command may stop without reading its input.
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        child.wait_with_output().unwrap()
    }
    #[track_caller]
    fn assert_output(output: &Output, code: i32, stdout: &str, stderr: &str) {
        assert_eq!(String::from_utf8_lossy(&output.stdout), stdout);
        assert_eq!(String::from_utf8_lossy(&output.stderr), stderr);
        assert_eq!(output.status.code(), Some(code));
    }

    #[test]
    fn folders_are_formatted_in_place() {
        let folder = folder("in_place");
        for inner in ["inner", "target", ".hidden"] {
            fs::create_dir(folder.join(inner)).unwrap();
            fs::write(folder.join(inner).join("b.ogre"), MESSY).unwrap();
        }
        fs::write(folder.join("a.ogre"), MESSY).unwrap();
        fs::write(folder.join("a.txt"), MESSY).unwrap();

        let check = ogre(&folder, &["fmt", "--check"], "");
        assert_output(&check, 1, "a.ogre\ninner/b.ogre\n", "");
        let read = |path: &str| fs::read_to_string(folder.join(path)).unwrap();
        assert_eq!(read("a.ogre"), MESSY);

        assert_output(&ogre(&folder, &["fmt"], ""), 0, "", "");
        assert_eq!(read("a.ogre"), TIDY);
        assert_eq!(read("inner/b.ogre"), TIDY);
        for skipped in ["a.txt", "target/b.ogre", ".hidden/b.ogre"] {
            assert_eq!(read(skipped), MESSY, "{skipped}");
        }
        assert_output(&ogre(&folder, &["fmt", "--check", "."], ""), 0, "", "");
        // A path given by name is formatted whatever its extension is.
        assert_output(&ogre(&folder, &["fmt", "a.txt"], ""), 0, "", "");
        assert_eq!(read("a.txt"), TIDY);
    }

    #[test]
    fn standard_input_is_formatted_to_standard_output() {
        let folder = folder("standard_input");
        assert_output(&ogre(&folder, &["fmt", "-"], MESSY), 0, TIDY, "");
        let check = ogre(&folder, &["fmt", "--check", "-"], MESSY);
        assert_output(&check, 1, "<stdin>\n", "");
        assert_output(&ogre(&folder, &["fmt", "--check", "-"], TIDY), 0, "", "");
    }

    #[test]
    fn files_with_errors_are_left_alone() {
        let folder = folder("errors");
        let broken = "const a := (1;\nconst b:=2 ;";
        fs::write(folder.join("a.ogre"), broken).unwrap();
        fs::write(folder.join("b.ogre"), MESSY).unwrap();
        assert_output(
            &ogre(&folder, &["fmt"], ""),
            1,
            "",
            "a.ogre:1:14: error: expected `)` to match 1:12\n",
        );
        assert_eq!(fs::read_to_string(folder.join("a.ogre")).unwrap(), broken);
        assert_eq!(fs::read_to_string(folder.join("b.ogre")).unwrap(), TIDY);
    }

    #[test]
    fn missing_files_are_errors() {
        let folder = folder("missing");
        let output = ogre(&folder, &["fmt", "nothing.ogre"], "");
        assert_eq!(output.status.code(), Some(1_i32));
        assert!(output.stderr.starts_with(b"nothing.ogre: error: "));
        let empty = ogre(&folder, &["fmt"], "");
        assert_output(&empty, 1, "", ".: error: no .ogre files here\n");
    }

    #[test]
    fn problems_are_reported_in_order() {
        let folder = folder("check");
        let source = "const a: U8 := 300;
const f := (x: U8) => missing;
const a: U8 := 1;
const b := (n: U8) => 1 / n;
const c: U8 := (1;
";
        fs::write(folder.join("a.ogre"), source).unwrap();
        fs::write(folder.join("b.ogre"), "const b: U8 := 1 + ();").unwrap();
        fs::write(folder.join("c.ogre"), "const c: U8 := 1;").unwrap();
        let expected = "\
a.ogre:1:16: error: this number doesn't fit in `U8`
a.ogre:2:13: warning: this name is never used
a.ogre:2:23: error: nothing has this name
a.ogre:3:7: error: this name is already declared (the other one is at 1:7)
a.ogre:4:23: error: this could divide by zero
a.ogre:5:18: error: expected `)` to match 5:16
b.ogre:1:20: error: expected `a number`, found `Unit`
";
        assert_output(&ogre(&folder, &["check"], ""), 1, "", expected);
        assert_eq!(fs::read_to_string(folder.join("a.ogre")).unwrap(), source);
        assert_output(&ogre(&folder, &["check", "c.ogre"], ""), 0, "", "");
    }

    #[test]
    fn documentation_examples_are_checked() {
        let folder = folder("documentation");
        let source = "/// ```\n/// missing\n/// ```\nconst a: Nat := 1;";
        assert_output(
            &ogre(&folder, &["check", "-"], source),
            1,
            "",
            "<stdin>:2:5: error: in documentation example: nothing has this name\n",
        );
        let expected_error = source.replacen("```\n", "```error\n", 1);
        assert_output(&ogre(&folder, &["check", "-"], &expected_error), 0, "", "");
    }

    #[test]
    fn warnings_are_not_failures() {
        let folder = folder("warnings");
        assert_output(
            &ogre(&folder, &["check", "-"], "const f: U8 -> U8 := x => 1;"),
            0,
            "",
            "<stdin>:1:22: warning: this name is never used\n",
        );
    }

    #[test]
    fn warnings_have_levels() {
        let folder = folder("levels");
        let source = "const f: U8 -> U8 := x => { trust 1 / 3 == 0; 1 };
const g: IO(Unit) := @{ ret (); ret (); };
/// ```
/// (y: U8) => 1
/// ```
const h: Unit := ();
";
        let unused = "<stdin>:1:22: warning: this name is never used\n";
        let statement = "<stdin>:2:33: warning: nothing after `ret` runs\n";
        let example = "<stdin>:4:6: warning: in documentation example: this name is never used\n";
        let trusted = "<stdin>:1:35: warning: nothing proves this\n";
        let as_error = |text: &str| text.replace("warning", "error");
        for (arguments, code, expected) in [
            (&[][..], 0_i32, format!("{unused}{statement}{example}")),
            (&["--lint", "unused-name=off"], 0_i32, statement.to_owned()),
            (
                &[
                    "--lint=unused-name=error",
                    "--lint=trusted-condition=warning",
                ],
                1_i32,
                format!(
                    "{}{trusted}{statement}{}",
                    as_error(unused),
                    as_error(example)
                ),
            ),
            // The last one counts.
            (
                &[
                    "--lint=unused-name=error",
                    "--lint=unused-name=off",
                    "--lint=statement-after-return=error",
                ],
                1_i32,
                as_error(statement),
            ),
        ] {
            let arguments = [&["check"], arguments, &["-"]].concat();
            assert_output(&ogre(&folder, &arguments, source), code, "", &expected);
        }
        for (setting, message) in [
            (
                "unused=off",
                "there is no `unused`, only statement-after-return, ",
            ),
            ("unused-name", "expected something like `unused-name=error`"),
            (
                "unused-name=allow",
                "the level must be off, warning or error",
            ),
        ] {
            let output = ogre(&folder, &["check", "--lint", setting], "");
            let error = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(2_i32), "{error}");
            assert!(error.contains(message), "{error}");
        }
        for command in ["check", "lsp"] {
            let help = ogre(&folder, &[command, "--help"], "");
            let help = String::from_utf8_lossy(&help.stdout);
            assert!(help.contains("trusted-condition (off): "), "{help}");
        }
    }

    #[test]
    fn unknown_arguments_are_usage_errors() {
        let folder = folder("usage");
        for arguments in [
            &[][..],
            &["build"],
            &["fmt", "--width"],
            &["check", "--check"],
        ] {
            let output = ogre(&folder, arguments, "");
            assert_eq!(output.status.code(), Some(2_i32), "{arguments:?}");
            assert_eq!(output.stdout, []);
        }
    }

    #[test]
    fn the_current_folder_is_the_default() {
        let folder = folder("default");
        fs::write(folder.join("a.ogre"), MESSY).unwrap();
        assert_output(&ogre(&folder, &["fmt"], ""), 0, "", "");
        assert_eq!(fs::read_to_string(folder.join("a.ogre")).unwrap(), TIDY);
    }

    #[test]
    fn the_examples_have_no_errors() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let check = ogre(&root, &["check", "examples"], "");
        let problems = String::from_utf8_lossy(&check.stderr);
        assert!(check.status.success(), "{problems}");
        // They only use what works, apart from what isn't checked yet.
        for problem in problems.lines() {
            assert!(problem.ends_with("aren't checked yet"), "{problem}");
        }
    }
}
