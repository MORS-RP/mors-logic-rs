use mors_logic::{Check, Kind, Position, Program, Scope, Value, parse_seed, splitmix64};
use serde_json::json;

fn template(text: &str) -> Program {
    Program::template(text, &Check::default()).unwrap()
}

#[test]
fn utf16_positions_survive_standalone_lines_and_crlf() {
    let source = "😀\r\n {{// x}}\r😀{{ bad }} {{ nope }}";
    let errors = Program::parse("item", source, &Check::default(), false)
        .err()
        .unwrap();
    assert_eq!(errors.len(), 2);
    assert_eq!(
        errors[0].pos,
        Position {
            line: 3,
            col: 6,
            offset: source[..source.find("bad").unwrap()].encode_utf16().count()
        }
    );
    assert_eq!(errors[1].pos.col, 16);
    assert_eq!(errors[1].item, "item");
    let p = Program::parse("abc", "🍒{{ 4 / 0 }}", &Check::default(), false).unwrap();
    let result = Scope::new(0).run(&p);
    assert_eq!(
        result.diagnostics[0].pos,
        Position {
            line: 1,
            col: 8,
            offset: 7
        }
    );
    assert_eq!(result.diagnostics[0].item, "abc");
}

#[test]
fn reads_follow_evaluation_order_and_capture_snapshots() {
    let mut scope = Scope::new(42);
    scope.set_root("chat", json!({"n":1,"m":{"x":2}}));
    scope.set_root("opt", json!({"selected":"x"}));
    let p =
        template("{{chat.n + abs(chat.m[opt.selected])}}{{chat.m}}{{#set chat.m.x = 9}}{{chat.m}}");
    let e = scope.run(&p);
    assert_eq!(e.output, r#"3{"x":2}{"x":9}"#);
    assert_eq!(
        e.reads.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
        [
            "chat.n",
            "opt.selected",
            r#"chat.m["x"]"#,
            "chat.m",
            "chat.m"
        ]
    );
    assert_eq!(e.reads[3].1.output(), r#"{"x":2}"#);
}

#[test]
fn scope_shares_counters_and_rolls_back_only_failing_item() {
    let mut s = Scope::new(42);
    s.draws = 9998;
    let first = template("{{#set chat.v = 'ok'}}{{pick([1], 'a')}}");
    let second = template(
        "{{#set chat.v = 'lost'}}{{#each x in [1]}}{{pick([2], 'b')}}{{1/0}}{{roll('d6')}}{{/each}}",
    );
    assert_eq!(s.run(&first).output, "1");
    let e = s.run(&second);
    assert_eq!(e.limit, Some("draws"));
    assert_eq!((s.draws, s.loops, e.draws.len()), (10000, 1, 1));
    assert_eq!(e.diagnostics[0].code, "logic.type");
    assert_eq!(e.diagnostics[1].limit, Some("draws"));
    assert!(e.writes.is_empty() && e.picks.is_empty() && e.output.is_empty());
    assert_eq!(
        s.run(&template("{{chat.v}}{{pick([1], 'a')}}")).output,
        "ok1"
    );
    assert_eq!(s.picks.unwrap().len(), 1);
}

#[test]
fn pick_store_is_optional_and_null_is_a_held_value() {
    let p = template("{{pick([null], 'a')}}{{pick([null], 'a')}}");
    let mut s = Scope::new(7);
    let first = s.run(&p);
    assert_eq!(
        (first.draws.len(), first.picks.len(), first.reads.len()),
        (1, 1, 1)
    );
    assert_eq!(s.run(&p).draws.len(), 0);
    s.picks = None;
    let e = s.run(&p);
    assert_eq!((e.draws.len(), e.picks.len()), (2, 0));
}

#[test]
fn work_budget_counts_utf16_and_only_evaluated_arguments() {
    let mut s = Scope::new(0);
    s.work = (64 << 20) - 4;
    let p = template("{{default('😀',random('unused'))}}{{ 'é' ~ 'x' }}");
    assert_eq!(s.run(&p).output, "😀éx");
    assert_eq!((s.draws, s.work), (0, 64 << 20));
    let c = Check {
        kind: Kind::Condition,
        ..Default::default()
    };
    let q = Program::expression("len('x')", &c).unwrap();
    let e = s.run(&q);
    assert_eq!(e.limit, Some("work"));
    assert_eq!(e.value, Some(Value::Bool(false)));
}

#[test]
fn deeply_nested_and_flat_sources_do_not_use_the_native_stack() {
    let mut s = Scope::new(0);
    let deep = format!("{}1{}", "(".repeat(10000), ")".repeat(10000));
    let lazy = Program::expression(&format!("true ? 7 : {deep}"), &Check::default()).unwrap();
    assert_eq!(s.run(&lazy).value, Some(Value::Num(7.)));
    assert_eq!(
        s.run(&Program::expression(&deep, &Check::default()).unwrap())
            .limit,
        Some("depth")
    );
    let flat = Program::expression(&format!("{}1", "1+".repeat(20000)), &Check::default()).unwrap();
    assert_eq!(s.run(&flat).value, Some(Value::Num(20001.)));
}

#[test]
fn invalid_syntax_in_dead_branches_still_fails_load() {
    for s in [
        "true ? 1 : unknown",
        "x(1)",
        "1 + not 2",
        "a.b",
        "true ? 1 : 2 < 3 < 4",
        "-not 0",
        "[1,]",
        "opt[]",
        "''[1]",
        "false and matches('a','(')",
    ] {
        assert!(Program::expression(s, &Check::default()).is_err(), "{s}");
    }
    for s in [
        "{{#if true}}{{/set}}",
        "{{#each loop in []}}{{/each}}",
        "{{#set chat.0 = 0}}",
        "{{#set turn.a.x-1 = 0}}",
    ] {
        assert!(Program::template(s, &Check::default()).is_err(), "{s}");
    }
}

#[test]
fn precedence_ties_and_numeric_rendering() {
    let p = template(
        "{{true ? false ? 0 : 1 : 2}} {{not 2 < 1 and 2 != 3}} {{round(-1.25,1)}} {{round(9.5)}} {{round(999,-3)}}",
    );
    assert_eq!(Scope::new(0).run(&p).output, "1 true -1.3 10 1000");
    for (n, s) in [
        (1e-6, "0.000001"),
        (1e-7, "1e-7"),
        (1e20, "100000000000000000000"),
        (1e21, "1e+21"),
        (f64::from_bits(1), "5e-324"),
        (f64::MAX, "1.7976931348623157e+308"),
    ] {
        assert_eq!(Value::Num(n).output(), s);
    }
}

#[test]
fn seed_formats_and_wrapping_index() {
    assert_eq!(parse_seed("0xFf"), Some(255));
    assert_eq!(parse_seed("18446744073709551615"), Some(u64::MAX));
    for s in [
        "0x",
        "",
        "1e3",
        "0x00000000000000000",
        "18446744073709551616",
        "-1",
        "+1",
    ] {
        assert_eq!(parse_seed(s), None);
    }
    assert_eq!(splitmix64(0, u64::MAX), (0, 0.0));
}

#[test]
fn regex_translation_and_portability() {
    let p = template("{{ matches(global.s,global.p) }}");
    for (pattern, text, want) in [
        (r"^\w$", "é", false),
        (r"^\d$", "٣", false),
        (r"^\s$", "\u{85}", false),
        (r"^\s$", "\u{feff}", true),
        ("^.$", "\u{2028}", false),
        (r"\bZ\b", "éZé", true),
        (r"^\uD83D\uDE00$", "😀", true),
        (r"^(?<\u0061>ab)$", "ab", true),
        (r"^[\p{L}\P{L}]+$", "!A", true),
        (r"[\uD800-\uDFFF]", "x", false),
        (r"\p{Surrogate}", "x", false),
        (r"\P{Cs}", "x", true),
        ("[]", "x", false),
        ("[^]", "\r", true),
        (r"^[a-zA-Z0-9_\-]+$", "abc-Z0", true),
        (r"^\cA\x42$", "\u{1}B", true),
        (r"^(.*)\b(.*)$", "abc", true),
        (r"^\p{Script=Greek}+$", "αβ", true),
    ] {
        let mut s = Scope::new(0);
        s.set_root("global", json!({"s":text,"p":pattern}));
        let e = s.run(&p);
        assert!(e.diagnostics.is_empty(), "{pattern}");
        assert_eq!(e.output, want.to_string(), "{pattern}");
    }
    for invalid in [
        r"(?:a*){0,2}",
        r"\d*\s+",
        r"[\P{L}\p{L}]+.*",
        r"(?<a>x)(?<a>y)",
        r"\q",
        r"\p{Greek}",
        r"\p{Invalid}",
        r"\p{letter}",
        r"[a-\d]",
        r"(?s:.)",
        r"\1",
        r"(.*)(?:)(.*)",
        r"a{0,1001}",
    ] {
        let mut s = Scope::new(0);
        s.set_root("global", json!({"s":"a","p":invalid}));
        let e = s.run(&p);
        assert_eq!(e.output, "false", "{invalid}");
        assert_eq!(e.diagnostics.len(), 1, "{invalid}");
    }
}

#[test]
fn regex_length_is_in_utf16_units() {
    for (count, ok) in [(500, true), (501, false)] {
        let s = format!("matches('x','{}')", "😀".repeat(count));
        assert_eq!(Program::expression(&s, &Check::default()).is_ok(), ok);
    }
}

#[test]
fn nested_write_lints_are_static() {
    let mut scope = Scope::new(0);
    scope.chat_types.insert("counter".into(), "number".into());
    let p = template("{{#if false}}{{#set chat.counter.x = 1}}{{/if}}");
    assert_eq!(scope.lints(&p)[0].code, "logic.type");
    let e = scope.run(&p);
    assert_eq!(e.diagnostics.len(), 1);
    assert!(e.writes.is_empty());
}

#[test]
fn values_can_grow_deeper_than_the_source() {
    let mut scope = Scope::new(0);
    scope.set_root("global", json!({"n":vec![0;10000]}));
    let p = template(
        "{{#set turn.v='x'}}{{#each i in global.n}}{{#set turn.v = [turn.v]}}{{/each}}{{turn.v}}{{has(turn.v)}}",
    );
    assert_eq!(scope.run(&p).output, "xtrue");
    assert_eq!(scope.loops, 10000);
    drop(scope);
}
