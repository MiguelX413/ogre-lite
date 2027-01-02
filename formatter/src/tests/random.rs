use crate::{FormatError, format_to_width};
use parser::parse_file;

const WIDTHS: [usize; 5] = [1, 20, 40, 70, 100];

/// Writes random programs that are valid apart from their meaning. Gaps between tokens are
/// written by `gap`, so that the same program can have different whitespace.
struct Generator {
    state: u64,
    output: String,
    /// A separate source of randomness for whitespace and comments.
    gaps: u64,
    comments: bool,
}

fn next(state: &mut u64) -> u64 {
    *state ^= *state << 13_u32;
    *state ^= *state >> 7_u32;
    *state ^= *state << 17_u32;
    *state
}

impl Generator {
    fn new(seed: u64, gaps: u64, comments: bool) -> Self {
        Self {
            state: seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1,
            output: String::new(),
            gaps: gaps.wrapping_mul(0xbf58_476d_1ce4_e5b9) | 1,
            comments,
        }
    }
    fn below(&mut self, limit: u64) -> u64 {
        (next(&mut self.state) >> 16_u32) % limit
    }
    fn pick<'text>(&mut self, options: &[&'text str]) -> &'text str {
        let index = self.below(options.len() as u64);
        options[usize::try_from(index).unwrap()]
    }
    /// Whitespace or comments that separate two tokens.
    fn gap(&mut self) {
        let choice = (next(&mut self.gaps) >> 16_u32) % if self.comments { 16 } else { 10 };
        self.output.push_str(match choice {
            7 => "\n",
            8 => "\n\n\n\n",
            9 => "\t  ",
            10 => " # line  \n",
            11 => " /* block */ ",
            12 => "\n// own line\n",
            13 => " /* two */ /* blocks */\n",
            14 => "\n\n  /* spans\n lines */ ",
            15 => " /* mixed */ # comments\n\n",
            _ => " ",
        });
    }
    fn word(&mut self, text: &str) {
        self.output.push_str(text);
        self.gap();
    }
    /// Takes back the last gap if it is plain whitespace, so that the next token touches.
    fn touch(&mut self) -> bool {
        let trimmed = self.output.trim_end().len();
        let last = self.output[..trimmed].lines().last().unwrap_or_default();
        if last.ends_with("*/") || last.contains(['#']) || last.contains("//") {
            return false;
        }
        self.output.truncate(trimmed);
        true
    }
    fn name(&mut self) {
        let name = self.pick(&["a", "b", "count", "longer_name", "T", "Option", "$K"]);
        self.word(name);
    }
    fn list(&mut self, depth: u64) {
        self.word("(");
        for index in 0..self.below(3) + 2 {
            if index > 0 {
                self.word(",");
            }
            if self.below(4) == 0 {
                self.word("a");
                self.word(":=");
            }
            self.expression(depth);
        }
        if self.below(3) == 0 {
            self.word(",");
        }
        self.word(")");
    }
    fn argument(&mut self, depth: u64) {
        match self.below(3) {
            0 => {
                self.word("(");
                self.word(")");
            }
            1 => self.list(depth),
            _ => {
                self.word("(");
                self.expression(depth);
                self.word(")");
            }
        }
    }
    fn atom(&mut self, depth: u64) {
        match self.below(if depth == 0 { 4 } else { 14 }) {
            0 | 1 => self.name(),
            2 => {
                let literal = self.pick(&["0", "1.5", "0xff", "\"text\"", "\"two\nlines\"", "'c'"]);
                self.word(literal);
            }
            3 => {
                let operator = self.pick(&["+", ">>=", "==", "*"]);
                self.word("(");
                self.word(operator);
                self.word(")");
            }
            4 | 5 => self.argument(depth - 1),
            6..=8 => {
                self.name();
                for _ in 0..=self.below(2) {
                    if self.touch() {
                        self.argument(depth - 1);
                    }
                }
            }
            9 => {
                self.name();
                let member = self.pick(&[". x", "::y", ".0", "::1", ".0.1"]);
                self.word(member);
            }
            10 => {
                self.name();
                if self.touch() {
                    self.word("[");
                    self.expression(depth - 1);
                    self.word("]");
                }
            }
            11 => {
                let sign = self.pick(&["-", "+", "!", "~", "¬"]);
                self.word(sign);
                self.atom(depth - 1);
            }
            12 => self.block(depth - 1),
            _ => self.matching(depth - 1),
        }
    }
    fn matching(&mut self, depth: u64) {
        self.word("match");
        self.word("{");
        for _ in 0..self.below(3) {
            let pattern = self.pick(&["_", "0", "-1", "a", "(a, _)", "Option::some(b)"]);
            self.word(pattern);
            self.word("=>");
            self.expression(depth);
            self.word(",");
        }
        self.word("}");
    }
    fn block(&mut self, depth: u64) {
        if self.below(4) == 0 {
            self.word("unsafe");
        }
        let action = self.below(2) == 0;
        if action {
            self.word("@");
        }
        self.word("{");
        for _ in 0..self.below(3) {
            match self.below(if action { 6 } else { 4 }) {
                0 => {
                    self.word("let");
                    self.word("a");
                    self.word(":=");
                }
                1 => {
                    self.word("type");
                    self.word("Local");
                    self.word(":=");
                }
                2 => {
                    let keyword = self.pick(&["claim", "trust"]);
                    self.word(keyword);
                }
                4 => {
                    self.word("let");
                    self.word("(b, _)");
                    self.word("<-");
                }
                5 => self.word("ret"),
                _ => {}
            }
            self.expression(depth);
            self.word(";");
        }
        if self.below(2) == 0 {
            self.expression(depth);
        }
        self.word("}");
    }
    fn expression(&mut self, depth: u64) {
        if depth == 0 {
            return self.atom(0);
        }
        match self.below(12) {
            0..=2 => self.atom(depth),
            3 | 4 => {
                self.atom(depth - 1);
                for _ in 0..=self.below(3) {
                    let operator = self.pick(&[
                        "+", "-", "*", "**", "<<", "<", "==", "&&", "∨", ">>=", "×", "<+>", "->",
                        "where", "is",
                    ]);
                    self.word(operator);
                    self.atom(depth - 1);
                }
            }
            5 | 6 => {
                let parameter = self.pick(&["a", "(a: T)", "(a, b)", "()", "_"]);
                self.word(parameter);
                self.word("=>");
                self.expression(depth - 1);
            }
            7 | 8 => {
                self.word("if");
                self.expression(depth - 1);
                self.word("then");
                self.expression(depth - 1);
                if self.below(3) > 0 {
                    self.word("else");
                    self.expression(depth - 1);
                }
            }
            9 => {
                self.atom(depth - 1);
                self.word("if");
                self.atom(depth - 1);
                self.word("else");
                self.expression(depth - 1);
            }
            10 => {
                let binder = self.pick(&["∀T.", "forall (n: Nat).", "∀ T where T is Num ."]);
                self.word(binder);
                self.expression(depth - 1);
            }
            _ => {
                if self.below(3) == 0 {
                    self.word("unsafe");
                }
                self.word("(");
                self.word("a");
                self.word(":");
                self.expression(depth - 1);
                self.word(")");
                self.word("->");
                self.expression(depth - 1);
            }
        }
    }
    /// A function that returns parts, some of which have defaults.
    fn class_contents(&mut self) {
        self.word("T");
        self.word("=>");
        for index in 0..=self.below(3) {
            if index > 0 {
                self.word("×");
            }
            self.word("(");
            self.word("a");
            self.word(":");
            self.expression(1);
            if self.below(2) == 0 {
                self.word(":=");
                self.expression(2);
            }
            self.word(")");
        }
    }
    fn file(mut self) -> String {
        self.gap();
        for _ in 0..=self.below(3) {
            let start = self.pick(&["const a", "type Name", "class Name", "instance Num(T)"]);
            self.word(start);
            if start.starts_with("instance") && self.below(4) == 0 {
                self.word(";");
                continue;
            }
            if !start.starts_with("instance") && self.below(2) == 0 {
                self.word(":");
                self.expression(1);
            }
            self.word(":=");
            if start.starts_with("instance") && self.below(2) == 0 {
                self.word("(");
                self.word("a");
                self.word(":=");
                self.expression(2);
                self.word(")");
            } else if start.starts_with("class") && self.below(2) == 0 {
                self.class_contents();
            } else {
                self.expression(3);
            }
            self.word(";");
        }
        self.output
    }
}

const THREADS: u64 = 4;

/// Runs a check on each seed, and requires enough of them to be valid programs.
fn for_each_program(seeds: u64, check: impl Fn(u64) -> bool + Sync) {
    let check = &check;
    let valid: usize = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..THREADS)
            .map(|thread| {
                scope.spawn(move || {
                    (1..=seeds)
                        .filter(|seed| seed % THREADS == thread && check(*seed))
                        .count()
                })
            })
            .collect();
        threads
            .into_iter()
            .map(|thread| thread.join().expect("every program passes"))
            .sum()
    });
    assert!(
        valid as u64 * 3 > seeds,
        "only {valid} of {seeds} are valid"
    );
}

#[test]
fn formatting_is_stable_and_keeps_the_program() {
    let seeds = std::env::var("OGRE_FORMAT_SEEDS")
        .ok()
        .and_then(|seeds| seeds.parse().ok())
        .unwrap_or(1_500);
    for_each_program(seeds, |seed| {
        let source = Generator::new(seed, seed, seed % 5 != 0).file();
        for width in WIDTHS {
            let once = match format_to_width(&source, width) {
                Ok(once) => once,
                Err(FormatError::Syntax(_)) => return false,
                Err(error) => panic!("{error}, seed {seed}, width {width}:\n{source}"),
            };
            let twice = format_to_width(&once, width).unwrap();
            let changed = once.lines().zip(twice.lines()).position(|(a, b)| a != b);
            assert!(
                once == twice,
                "seed {seed}, width {width}, line {changed:?}:\n{once}\n--- again ---\n{twice}"
            );
        }
        true
    });
}

#[test]
fn whitespace_does_not_affect_lines_without_blanks() {
    for_each_program(1_000, |seed| {
        let first = Generator::new(seed, 1, false).file();
        let second = Generator::new(seed, seed + 7, false).file();
        if parse_file(&first).has_errors() || parse_file(&second).has_errors() {
            return false;
        }
        for width in WIDTHS {
            // Blank lines are the author's choice.
            let lines = |source: &str| {
                let formatted = format_to_width(source, width).unwrap();
                let kept = formatted.lines().filter(|line| !line.is_empty());
                kept.map(str::to_owned).collect::<Vec<_>>()
            };
            assert_eq!(lines(&first), lines(&second), "seed {seed}, width {width}");
        }
        true
    });
}
