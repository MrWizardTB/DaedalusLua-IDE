//! Lua, and the files of a Lua project that are Lua too (rockspecs, `.luacheckrc`,
//! `.busted`). JSON, YAML, Markdown and the web's languages come from the Web plugin.
//! Luau is another language (Roblox's), which LuaLS does not read: it is left out.

use std::sync::Arc;

use daedalus_ui::platform::ext::{FileIcon, FileType, Language, Registry};

macro_rules! icon {
    ($name:literal) => {
        FileIcon {
            key: $name,
            light: include_bytes!(concat!("../assets/icons/", $name, ".svg")),
            dark: include_bytes!(concat!("../assets/icons/", $name, "_dark.svg")),
        }
    };
}

/// Files that are Lua by their whole name.
pub const LUA_FILE_NAMES: &[&str] = &[".luacheckrc", ".busted", "config.ld", ".luacov"];

const LUA_EXTENSIONS: &[&str] = &["lua", "rockspec", "wlua", "p8lua"];

const LUA_FOLDS: &[&str] = &[
    "function_declaration",
    "function_definition",
    "if_statement",
    "elseif_statement",
    "else_statement",
    "for_statement",
    "while_statement",
    "repeat_statement",
    "do_statement",
    "table_constructor",
    "arguments",
    "comment",
    "string",
];

const LUA_WORDS: &[&str] = &[
    "and",
    "break",
    "do",
    "else",
    "elseif",
    "end",
    "false",
    "for",
    "function",
    "goto",
    "if",
    "in",
    "local",
    "nil",
    "not",
    "or",
    "repeat",
    "return",
    "then",
    "true",
    "until",
    "while",
    "self",
    "require",
    "print",
    "pairs",
    "ipairs",
    "next",
    "select",
    "type",
    "tostring",
    "tonumber",
    "setmetatable",
    "getmetatable",
    "rawget",
    "rawset",
    "rawequal",
    "rawlen",
    "pcall",
    "xpcall",
    "error",
    "assert",
    "collectgarbage",
    "dofile",
    "loadfile",
    "load",
    "string",
    "table",
    "math",
    "io",
    "os",
    "coroutine",
    "debug",
    "utf8",
    "package",
];

/// The colours. Later patterns win on the same node, so the special ones come last.
const LUA_HIGHLIGHTS: &str = r##"
(identifier) @variable
((identifier) @constant (#match? @constant "^[A-Z][A-Z0-9_]+$"))

[
  "and" "do" "else" "elseif" "end" "for" "function" "goto" "if" "in" "local"
  "not" "or" "repeat" "return" "then" "until" "while" "global"
] @keyword
(break_statement) @keyword

(field name: (identifier) @property)
(dot_index_expression field: (identifier) @property)

(parameters (identifier) @variable.parameter)
(vararg_expression) @variable.parameter

(function_declaration name: (identifier) @function)
(function_declaration name: (dot_index_expression field: (identifier) @function))
(function_declaration name: (method_index_expression method: (identifier) @function))
(assignment_statement
  (variable_list . name: [(identifier) @function (dot_index_expression field: (identifier) @function)])
  (expression_list . value: (function_definition)))
(field name: (identifier) @function value: (function_definition))
(function_call name: [
  (identifier) @function
  (dot_index_expression field: (identifier) @function)
  (method_index_expression method: (identifier) @function)])

((function_call name: (identifier) @function.builtin)
 (#match? @function.builtin "^(assert|collectgarbage|dofile|error|getmetatable|ipairs|load|loadfile|loadstring|next|pairs|pcall|print|rawequal|rawget|rawlen|rawset|require|select|setmetatable|tonumber|tostring|type|unpack|xpcall)$"))
((identifier) @type
 (#match? @type "^(string|table|math|io|os|coroutine|debug|utf8|package|bit32|jit|ffi|love|vim)$"))

((identifier) @variable.builtin (#eq? @variable.builtin "self"))
(variable_list (attribute "<" @punctuation (identifier) @attribute ">" @punctuation))

(label_statement) @constant
(goto_statement (identifier) @constant)

(string) @string
(escape_sequence) @escape
(number) @number
[(nil) (true) (false)] @constant.builtin

["=" "+" "-" "*" "/" "//" "%" "^" "#" "==" "~=" "<" ">" "<=" ">=" ".." "&" "|" "~" "<<" ">>"] @operator
["," ";" "." ":" "::"] @punctuation
["(" ")" "[" "]" "{" "}"] @punctuation

(comment) @comment
(hash_bang_line) @comment
"##;

/// What Structure, the breadcrumbs and Go to Symbol show: functions and methods, the
/// tables they are put in, and busted's `describe` and `it`.
const LUA_OUTLINE: &str = r##"
(function_declaration name: (identifier) @name) @function
(function_declaration name: (dot_index_expression) @name) @function
(function_declaration name: (method_index_expression) @name) @method
(assignment_statement
  (variable_list . name: [(identifier) (dot_index_expression)] @name)
  (expression_list . value: (function_definition))) @function
(field name: (identifier) @name value: (function_definition)) @method
(variable_declaration
  (assignment_statement
    (variable_list . name: (identifier) @name)
    (expression_list . value: (table_constructor)))) @class
(function_call
  name: (identifier) @_group
  arguments: (arguments . (string) @name (function_definition))
  (#match? @_group "^(describe|context|insulate|expose)$")) @class
(function_call
  name: (identifier) @_test
  arguments: (arguments . (string) @name (function_definition))
  (#match? @_test "^(it|test|spec|pending)$")) @function
"##;

/// The pieces of a line of Lua that count for blocks: its words outside strings and
/// comments, and how many round brackets it leaves open.
struct Words<'a> {
    words: Vec<&'a str>,
    open_parens: i32,
}

/// The line without strings and its `--` comment, as words.
fn words_of(line: &str) -> Words<'_> {
    let b = line.as_bytes();
    let mut words = Vec::new();
    let mut open_parens = 0;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        match c {
            b'-' if b.get(i + 1) == Some(&b'-') => break,
            b'"' | b'\'' => {
                i += 1;
                while i < b.len() && b[i] != c {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            // A long string `[[ … ]]` or `[==[ … ]==]` on one line; one left open is a
            // string to the end of the line.
            b'[' if matches!(b.get(i + 1), Some(b'[' | b'=')) => {
                let mut j = i + 1;
                while b.get(j) == Some(&b'=') {
                    j += 1;
                }
                if b.get(j) == Some(&b'[') {
                    let close = format!("]{}]", "=".repeat(j - i - 1));
                    match line[j..].find(&close) {
                        Some(at) => i = j + at + close.len() - 1,
                        None => break,
                    }
                }
            }
            b'(' => open_parens += 1,
            b')' => open_parens -= 1,
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let start = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
                // `t.end` and `t:do` are names, not words of the language.
                let after_dot = start > 0 && matches!(b[start - 1], b'.' | b':');
                if !after_dot {
                    words.push(&line[start..i]);
                }
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    Words { words, open_parens }
}

/// What closes the block a line leaves open: `end`, `until`, or `end)` for a function
/// passed in a call (`it("adds", function()`). `None` when the line closes all it opens.
pub fn closer(line: &str) -> Option<String> {
    let w = words_of(line);
    // Each block opened on the line, the last one last.
    let mut open: Vec<&str> = Vec::new();
    let mut last_was_loop_head = false;
    for word in &w.words {
        match *word {
            "function" | "if" | "repeat" => open.push(word),
            // `while … do` and `for … do` open one block, at their `do`.
            "while" | "for" => {
                open.push(word);
                last_was_loop_head = true;
                continue;
            }
            "do" if last_was_loop_head => {}
            "do" => open.push("do"),
            "end" | "until" => {
                open.pop();
            }
            _ => {}
        }
        if *word == "do" {
            last_was_loop_head = false;
        }
    }
    let last = *open.last()?;
    if last == "repeat" {
        return Some("until ".into());
    }
    if last == "function" && w.open_parens > 0 {
        return Some(format!("end{}", ")".repeat(w.open_parens as usize)));
    }
    Some("end".into())
}

/// Does this line open a block that `end` (or `until`) closes?
pub fn needs_end(line: &str) -> bool {
    closer(line).is_some()
}

/// After this line, the next one goes in a level.
pub fn opens(line: &str) -> bool {
    if needs_end(line) {
        return true;
    }
    let w = words_of(line);
    matches!(w.words.first(), Some(&"else" | &"elseif")) && !w.words.contains(&"end")
}

pub fn all() -> Vec<Language> {
    vec![Language {
        id: "lua",
        name: "Lua",
        extensions: LUA_EXTENSIONS,
        file_names: LUA_FILE_NAMES,
        grammar: Some(tree_sitter_lua::LANGUAGE.into()),
        highlights: LUA_HIGHLIGHTS.into(),
        outline: LUA_OUTLINE.into(),
        folds: LUA_FOLDS,
        line_comment: Some("--"),
        block_comment: Some(("--[[", "]]")),
        pairs: &[('(', ')'), ('[', ']'), ('{', '}'), ('"', '"'), ('\'', '\'')],
        indent: 4,
        keywords: LUA_WORDS,
        icon: Some(icon!("lua")),
        opens: Some(opens),
        ..Language::default()
    }]
}

pub fn register(r: &mut Registry) {
    r.languages.extend(all().into_iter().map(Arc::new));
    let named = |file_names: &'static [&'static str], icon: FileIcon| FileType {
        extensions: &[],
        file_names,
        patterns: &[],
        icon,
    };
    r.file_types.extend([
        FileType {
            extensions: &["rockspec"],
            file_names: &[],
            patterns: &[],
            icon: icon!("rock"),
        },
        named(&["luarocks.lock"], icon!("lock")),
        FileType {
            extensions: &[],
            file_names: &[".busted"],
            patterns: &["*_spec.lua", "*_test.lua", "test_*.lua"],
            icon: icon!("test"),
        },
        named(&["conf.lua", "main.lua"], icon!("love")),
        named(
            &[
                ".luarc.json",
                ".luarc.jsonc",
                ".emmyrc.json",
                "stylua.toml",
                ".stylua.toml",
                ".luacheckrc",
                "selene.toml",
                ".luacov",
                "config.ld",
                ".editorconfig",
            ],
            icon!("config"),
        ),
    ]);
}

#[cfg(test)]
mod tests {
    use daedalus_ui::platform::syntax::{ItemKind, Syntaxes, Token};
    use daedalus_ui::platform::text::Buffer;

    use super::*;

    fn syntaxes() -> Syntaxes {
        let mut r = Registry::default();
        register(&mut r);
        Syntaxes::new(&r)
    }

    fn token_of(s: &Syntaxes, text: &str, word: &str) -> Token {
        let b = Buffer::new(text);
        let y = s.parse("lua", &b).expect("has a grammar");
        let at = text.find(word).expect("is there");
        let t = y.tokens(b.rope(), 0..text.len());
        t.iter().find(|t| t.0.contains(&at)).map(|t| t.1).expect("has a colour")
    }

    #[test]
    fn lua_files_are_lua() {
        let mut r = Registry::default();
        register(&mut r);
        for f in ["main.lua", "shop-1.0-1.rockspec", ".luacheckrc", ".busted"] {
            assert_eq!(
                r.language_of(std::path::Path::new(f)).map(|l| l.id),
                Some("lua"),
                "{f}"
            );
        }
        assert_eq!(r.language_of(std::path::Path::new("game.luau")).map(|l| l.id), None);
    }

    #[test]
    fn every_query_fits_its_grammar() {
        assert_eq!(syntaxes().problems, Vec::<String>::new());
    }

    #[test]
    fn lua_gets_its_colours() {
        let s = syntaxes();
        let code = "-- Cart\nlocal MAX <const> = 10\nlocal Cart = {}\nfunction Cart:add(item, count)\n  self.items[#self.items + 1] = item\n  print(\"added \" .. item.name)\n  return nil\nend\nlocal t = string.format(\"%d\", 3)\n";
        assert_eq!(token_of(&s, code, "-- Cart"), Token::Comment);
        assert_eq!(token_of(&s, code, "local"), Token::Keyword);
        assert_eq!(token_of(&s, code, "MAX"), Token::Constant);
        assert_eq!(token_of(&s, code, "const"), Token::Attribute);
        assert_eq!(token_of(&s, code, "add"), Token::Function);
        assert_eq!(token_of(&s, code, "count"), Token::Parameter);
        assert_eq!(token_of(&s, code, "self"), Token::Keyword);
        assert_eq!(token_of(&s, code, "items"), Token::Property);
        assert_eq!(token_of(&s, code, "\"added"), Token::String);
        assert_eq!(token_of(&s, code, "10"), Token::Number);
        assert_eq!(token_of(&s, code, "nil"), Token::Keyword);
        assert_eq!(token_of(&s, code, "print"), Token::Function);
        assert_eq!(token_of(&s, code, "string"), Token::Type);
        assert_eq!(token_of(&s, code, "format"), Token::Function);
    }

    #[test]
    fn lua_has_an_outline() {
        let s = syntaxes();
        let code = "local Cart = {}\nfunction Cart.new() return setmetatable({}, Cart) end\nfunction Cart:total() return 0 end\nlocal function helper() end\nM.render = function() end\nlocal api = { get = function() end }\ndescribe('Cart', function()\n  it('is empty', function()\n  end)\nend)\n";
        let b = Buffer::new(code);
        let items = s.parse("lua", &b).expect("parses").outline(b.rope());
        let named = |n: &str| items.iter().find(|i| i.name == n).map(|i| i.kind);
        assert_eq!(named("Cart"), Some(ItemKind::Class));
        assert_eq!(named("Cart.new"), Some(ItemKind::Function));
        assert_eq!(named("Cart:total"), Some(ItemKind::Method));
        assert_eq!(named("helper"), Some(ItemKind::Function));
        assert_eq!(named("M.render"), Some(ItemKind::Function));
        assert_eq!(named("get"), Some(ItemKind::Method));
        assert_eq!(named("'Cart'"), Some(ItemKind::Class));
        assert_eq!(named("'is empty'"), Some(ItemKind::Function));
    }

    #[test]
    fn what_closes_a_line() {
        let cases = [
            ("function Cart:add(item)", Some("end")),
            ("local function helper()", Some("end")),
            ("local f = function(x)", Some("end")),
            ("if n > 0 then", Some("end")),
            ("for i = 1, 10 do", Some("end")),
            ("for k, v in pairs(t) do", Some("end")),
            ("while running do", Some("end")),
            ("do", Some("end")),
            ("repeat", Some("until ")),
            ("it(\"adds\", function()", Some("end)")),
            ("describe('Cart', function() -- the cart", Some("end)")),
            ("pcall(function()", Some("end)")),
            ("if a then return 1 end", None),
            ("local f = function() end", None),
            ("print('function do if')", None),
            ("x = 1 -- if y then", None),
            ("t.do_it()", None),
            ("local s = [[ function ]]", None),
            ("end", None),
            ("", None),
        ];
        for (line, want) in cases {
            assert_eq!(closer(line).as_deref(), want, "{line}");
        }
    }

    #[test]
    fn lines_that_open() {
        assert!(opens("function x()"));
        assert!(opens("  else"));
        assert!(opens("elseif n == 2 then"));
        assert!(!opens("x = 1"));
        assert!(!opens("else return end"));
    }
}
