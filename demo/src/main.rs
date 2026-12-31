use parser::{parse_expression, parse_file};
use resolver::resolve;
use tokenizer::split_tokens;

pub fn main() {
    [
        "catfood-45",
        "catfood",
        "67z23",
        "catfood&-45",
        "&",
        " -45 - 45 + +45",
        "if +2 + -2 else x := x - 5 ",
        "if {{10 / {45 + 3}} + {2 * 4}} - +5",
        "日本語a+123",
        "cat- 324_32432432432-ref",
        "{2133 ** 21} % 2",
        r#"let my_string := "lol\"test";
let xd: U24 := 2;
let multi_line_str := "xd\
sus";"#,
        "let _ := 5;",
        "34_2 432.2_34 234.count_ones() 3424.",
        "240",
        "1e6 -1.5E-3 1e++2",
        "let x := 0Xff; # line comment\n/* outer /* inner */ comment */ x",
    ]
    .into_iter()
    .for_each(|string| println!("{string:?}: {:?}", split_tokens(string).collect::<Vec<_>>()));

    for source in [
        "-2 ** 2 + f(x).field[i]",
        "a < b <= c == d",
        "f(a /* note */, b,)",
        "f(a[b)",
        "0b2 + badName",
    ] {
        let parsed = parse_expression(source);
        println!("Expression {source:?}, root {:?}:", parsed.root());
        for (id, node) in parsed.ast().iter() {
            println!("  {id:?}: {node:?}");
        }
        println!("  Comments: {:?}", parsed.ast().comments());
        println!("  Diagnostics: {:?}", parsed.diagnostics());
    }

    let source = r#"const Bool := U1;
const true: Bool := 1;
const add: U24 -> U24 -> U24 := x => y => x + y;
const add_two: U24 -> U24 := add(2);
const example: Unit -> IO(U24) := () => @{
    let local := (value: U24) => add_two(value);
    let start <- read_number;
    ret local(start);
};"#;
    let parsed = parse_file(source);
    println!("File syntax: {source}");
    for declaration in parsed.declarations() {
        println!("  Declaration: {declaration:?}");
    }
    for (id, node) in parsed.ast().iter() {
        println!("  {id:?}: {node:?}");
    }
    for (id, statement) in parsed.ast().statements() {
        println!("  {id:?}: {statement:?}");
    }
    println!("  Diagnostics: {:?}", parsed.diagnostics());
    let resolution = resolve(&parsed);
    for (id, _) in parsed.ast().iter() {
        if let Some(definition) = resolution.definition(id) {
            println!("  {id:?} refers to {definition:?}");
        }
    }
    println!("  Name diagnostics: {:?}", resolution.diagnostics());
}
