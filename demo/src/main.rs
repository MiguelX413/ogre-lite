use parser::parse_expression;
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
let xd: Int := 2;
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
}
