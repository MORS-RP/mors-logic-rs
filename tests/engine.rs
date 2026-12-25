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
        r"\p{Script=GREEK}",
        r"\p{script=Greek}",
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
fn container_depth_is_checked_after_each_iteration() {
    let mut scope = Scope::new(0);
    scope.set_root("global", json!({"n":vec![0;10000]}));
    let p = template(
        "{{#set turn.v='x'}}{{#each i in global.n}}{{#set turn.v = [turn.v]}}{{/each}}{{turn.v}}{{has(turn.v)}}",
    );
    let e = scope.run(&p);
    assert_eq!(e.limit, Some("depth"));
    assert_eq!(scope.loops, 65);
    assert!(e.writes.is_empty());
    assert_eq!(scope.roots["turn"].output(), "{}");
    scope.set_root("global", json!({"n":vec![0;64]}));
    assert_eq!(scope.run(&p).output, "xtrue");
}

#[test]
fn depth_and_size_are_checked_on_whole_variables_after_key_writes() {
    let mut scope = Scope::new(1);
    let path = format!("chat.m{}", ".key".repeat(64));
    let p = template(&format!("{{{{#set {path} = 1}}}}"));
    assert_eq!(scope.run(&p).limit, None);
    let p = template(&format!("{{{{#set {path} = []}}}}"));
    assert_eq!(scope.run(&p).limit, Some("depth"));
    let p = template("{{#set chat.m.a=global.s}}{{#set chat.m.b=global.s}}");
    scope.set_root("global", json!({"s":"a".repeat(524288)}));
    let e = scope.run(&p);
    assert_eq!(e.limit, Some("size"));
    assert_eq!(scope.roots["chat"].output().matches("key").count(), 64);
    assert!(e.writes.is_empty());
}

#[test]
fn transform_tags_are_independent_and_preserve_verbatim_gaps() {
    let c = Check {
        kind: Kind::Transform,
        ..Default::default()
    };
    let p = Program::template("a \n{{~// note ~}}\n {{~ 'b' ~}} ", &c).unwrap();
    assert_eq!(Scope::new(0).run(&p).output, "a \n\n b ");
    let diags = Program::template("{{#raw}}{{#if bad}}{{/if}}{{/raw}}{{}}{{", &c)
        .err()
        .unwrap();
    assert_eq!(diags.len(), 6);
    assert!(diags.iter().all(|d| d.code == "logic.parse"));
}

#[test]
fn arithmetic_retains_warnings_only_across_direct_operands_and_grouping() {
    for (source, count) in [
        ("-(1 + (1/0))", 1),
        ("abs('a')*3+1", 1),
        ("abs(1/0)", 2),
        ("(true ? 1/0 : 1) + 1", 2),
        ("default(null,1/0) + 1", 2),
        ("(1/0).x + 1", 2),
        ("global.x.y + 1", 1),
    ] {
        let p = Program::expression(source, &Check::default()).unwrap();
        let e = Scope::new(0).run(&p);
        assert_eq!(e.diagnostics.len(), count, "{source}");
    }
}

#[test]
fn header_recovery_and_target_boundaries() {
    let s = format!("{{{{#set turn.{} = 1}}}}", "a".repeat(64));
    assert!(Program::template(&s, &Check::default()).is_ok());
    let s = "{{#each x: [1]}}{{x}}{{/each}}{{#each 1 in unknown}}{{/each}}";
    let errors = Program::template(s, &Check::default()).err().unwrap();
    assert_eq!(errors.len(), 2);
    assert_eq!(errors[0].pos.col, 8);
    assert_eq!(errors[1].pos.offset, s.rfind("#each").unwrap() + 5);
    let s = "{{#set turn.x' = '}}'}}{{bad}}";
    let errors = Program::template(s, &Check::default()).err().unwrap();
    assert_eq!(errors.len(), 2);
    assert_eq!(errors[0].pos.offset, s.find("turn").unwrap());
    assert_eq!(errors[1].pos.offset, s.find("bad").unwrap());
}

#[test]
fn terminal_dot_after_a_number_requires_direct_contact() {
    for (source, offset) in [
        ("1. ", 2),
        ("1 . ", 2),
        ("1.5. ", 4),
        ("1.5 . ", 4),
        ("1. + 2", 1),
    ] {
        let errors = Program::expression(source, &Check::default())
            .err()
            .unwrap();
        assert_eq!(errors[0].pos.offset, offset, "{source}");
    }
}

#[test]
fn function_names_are_checked_before_broken_arguments() {
    let c = Check {
        kind: Kind::Condition,
        ..Default::default()
    };
    for source in ["unknown(1 = later)", "random(1 = later)"] {
        let errors = Program::expression(source, &c).err().unwrap();
        assert_eq!(errors.len(), 2);
        assert_eq!(errors[0].pos.offset, 0);
        assert_eq!(errors[1].pos.offset, source.find('=').unwrap());
    }
}

#[test]
fn invalid_items_preserve_independent_lints_without_running() {
    let mut scope = Scope::new(0);
    scope.chat_types.insert("counter".into(), "number".into());
    let e = scope.evaluate(
        "item",
        "{{#set chat.counter.x = random(1)}}{{unknown}}",
        &Check::default(),
        false,
    );
    assert_eq!(
        e.diagnostics.iter().map(|d| d.code).collect::<Vec<_>>(),
        ["logic.type", "logic.parse"]
    );
    assert_eq!(scope.draws, 0);
    assert!(e.writes.is_empty());
}

#[test]
fn capability_policy_and_positioned_reads() {
    use mors_logic::{Policy, Writable};
    let policy = Policy {
        read: vec!["world".into()],
        write: [(
            "world".into(),
            Writable {
                strict: true,
                staged: true,
                types: [("score".into(), "number".into())].into(),
            },
        )]
        .into(),
        random: false,
    };
    let check = Check {
        policy: Some(policy),
        ..Default::default()
    };
    for source in [
        "{{user}}",
        "{{random(1)}}",
        "{{#set chat.x=1}}",
        "{{#set world.other=1}}",
    ] {
        assert!(Program::template(source, &check).is_err());
    }
    let source =
        "{{#set world.score=2}}{{#each n in [1,2]}}{{world.score}}{{/each}}{{world.score}}";
    let p = Program::template(source, &check).unwrap();
    let mut s = Scope::new(0);
    let result = s.run(&p);
    assert_eq!(result.output, "222");
    assert!(result.writes[0].staged);
    let reads = result.read_records();
    assert_eq!(reads[0]["count"], 2);
    assert!(reads[1].get("count").is_none());
    assert_eq!(reads[1]["pos"]["offset"], source.rfind("world").unwrap());
}

#[test]
fn read_identity_uses_json_values_and_first_completion_order() {
    let source = "{{#each i in [0,'0',-0,1,'0']}}{{#set turn.v=i}}{{turn.v}}{{/each}}";
    let reads = Scope::new(0).run(&template(source)).read_records();
    let offset = source.rfind("turn").unwrap();
    let pos = json!({"line":1, "col":offset+1, "offset":offset});
    assert_eq!(
        reads,
        json!([
            {"path":"turn.v","pos":pos,"value":0.0,"count":2},
            {"path":"turn.v","pos":pos,"value":"0","count":2},
            {"path":"turn.v","pos":pos,"value":1.0}
        ])
    );
}

#[test]
fn grouped_chain_finishes_before_a_suffix_and_keys_use_canonical_json() {
    let mut scope = Scope::new(0);
    scope.set_root(
        "global",
        json!({"m":{"k":true}, "key":{"z":null,"a":[1,"a b"]}}),
    );
    scope.set_root("opt", json!({"k":"k"}));
    let source = "😀\r\n{{((global.m))[opt.k]}}{{global.absent[global.key][[null,false,-0]]}}";
    let result = scope.run(&template(source));
    assert_eq!(result.output, "😀\r\ntrue");
    assert!(result.diagnostics.is_empty());
    let reads = result.read_records();
    assert_eq!(
        reads[0],
        json!({"path":"global.m","value":{"k":true},"pos":{"line":2,"col":5,"offset":8}})
    );
    assert_eq!(reads[1]["path"], "opt.k");
    assert_eq!(reads[2]["path"], "global.key");
    assert_eq!(
        reads[3]["path"],
        r#"global.absent[{"a":[1,"a b"],"z":null}][[null,false,0]]"#
    );
    assert_eq!(reads.as_array().unwrap().len(), 4);
}

#[test]
fn held_pick_is_distinct_from_a_custom_root_named_picks() {
    let check = Check {
        policy: Some(mors_logic::Policy {
            read: vec!["picks".into()],
            random: true,
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut scope = Scope::new(0);
    scope.set_root("picks", json!({"a": 1}));
    scope
        .picks
        .as_mut()
        .unwrap()
        .insert("a".into(), Value::Num(1.));
    let source = "{{picks['a']}}{{pick([1], 'a')}}";
    let result = scope.evaluate("", source, &check, false);
    assert_eq!(
        result.read_records(),
        json!([
            {"path":"picks[\"a\"]","value":1.0,"pos":{"line":1,"col":3,"offset":2}},
            {"pick":"a","value":1.0,"pos":{"line":1,"col":17,"offset":16}}
        ])
    );
}

#[test]
fn both_lazy_default_results_are_bounded_at_the_call() {
    let mut scope = Scope::new(0);
    let mut deep = json!(0);
    for _ in 0..65 {
        deep = serde_json::Value::Array(vec![deep]);
    }
    scope.set_root("global", json!({"d":deep,"s":"x".repeat(1_048_577)}));
    for (args, limit) in [
        ("global.d, random(1)", "depth"),
        ("null, global.d", "depth"),
        ("global.s, random(1)", "size"),
        ("'', global.s", "size"),
    ] {
        let p = template(&format!("{{{{len(default({args}))}}}}"));
        let e = scope.run(&p);
        assert_eq!(e.limit, Some(limit), "{args}");
        assert_eq!(e.diagnostics[0].pos.offset, 6);
        assert_eq!(scope.draws, 0);
    }
    let p = template("{{default('ok',global.d)}}");
    let e = scope.run(&p);
    assert_eq!(e.output, "ok");
    assert!(e.reads.is_empty());
}

#[test]
fn invalid_policy_write_does_not_hide_an_independent_lint() {
    let mut scope = Scope::new(0);
    let check = Check {
        policy: Some(mors_logic::Policy {
            write: [(
                "world".into(),
                mors_logic::Writable {
                    types: [("n".into(), "number".into())].into(),
                    ..Default::default()
                },
            )]
            .into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let result = scope.evaluate(
        "",
        "{{#set missing.x=1}}{{#set world.n.k=2}}",
        &check,
        false,
    );
    assert_eq!(
        result
            .diagnostics
            .iter()
            .map(|d| d.code)
            .collect::<Vec<_>>(),
        ["logic.parse", "logic.type"]
    );
    assert!(result.writes.is_empty());
}
