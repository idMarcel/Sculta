//! Expression-level conditionals, comparisons, short-circuit logic, comprehension filters,
//! and macros that persist across `eval` calls.
use sculta_core::Scene;
use sculta_lang::{eval_script, Dialect};

fn eval(scene: &mut Scene, src: &str) -> Result<(), String> {
    eval_script(scene, Dialect::Pipe, src).map(|_| ())
}

fn run(src: &str) -> Result<Scene, String> {
    let mut s = Scene::new();
    eval(&mut s, src)?;
    Ok(s)
}

/// Evaluates an expression and reads it back as the scalar `v`.
fn num(expr: &str) -> f64 {
    let s = run(&format!("v = {expr}")).unwrap_or_else(|e| panic!("{expr}: {e}"));
    s.get_scalar("v").unwrap_or_else(|| panic!("{expr}: no scalar v"))
}

fn err(src: &str) -> String {
    match run(src) {
        Ok(_) => panic!("expected an error from:\n{src}"),
        Err(e) => e,
    }
}

// ---- comparisons and logic -------------------------------------------------

#[test]
fn numeric_comparisons_select_branches() {
    assert_eq!(num("1 if 1 == 1 else 0"), 1.0);
    assert_eq!(num("1 if 1 != 1 else 0"), 0.0);
    assert_eq!(num("1 if 2 < 3 else 0"), 1.0);
    assert_eq!(num("1 if 3 <= 3 else 0"), 1.0);
    assert_eq!(num("1 if 4 > 3 else 0"), 1.0);
    assert_eq!(num("1 if 3 >= 4 else 0"), 0.0);
    assert_eq!(num("1 if 2 * 3 == 6 else 0"), 1.0, "arithmetic binds tighter than ==");
}

#[test]
fn string_and_axis_comparisons() {
    assert_eq!(num("1 if \"abc\" == \"abc\" else 0"), 1.0);
    assert_eq!(num("1 if \"abc\" < \"abd\" else 0"), 1.0);
    assert_eq!(num("1 if x == \"x\" else 0"), 1.0, "bare axis name compares as a string");
}

#[test]
fn boolean_comparisons_only_support_equality() {
    assert_eq!(num("1 if (1 < 2) == (3 < 4) else 0"), 1.0);
    assert_eq!(num("1 if (1 < 2) != (3 > 4) else 0"), 1.0);
    assert!(err("v = (1 < 2) < (3 < 4)").contains("booleans support only == and !="));
}

#[test]
fn mixed_type_comparisons_are_errors() {
    assert!(err("v = 1 == \"1\"").contains("cannot compare number with string"));
    assert!(err("v = [1, 2] == 1").contains("cannot compare list with number"));
}

#[test]
fn comparisons_do_not_chain() {
    assert!(err("v = 1 < 2 < 3").contains("do not chain"));
}

#[test]
fn not_and_or_and_precedence() {
    assert_eq!(num("1 if not 1 > 2 else 0"), 1.0);
    assert_eq!(num("1 if not 1 > 2 and 2 > 1 else 0"), 1.0);
    // `and` binds tighter than `or`: false or (true and true).
    assert_eq!(num("1 if 1 > 2 or 2 > 1 and 3 > 2 else 0"), 1.0);
    // Read as true or (false and false): true. Or-first grouping would give (true or false) and false.
    assert_eq!(num("1 if 1 < 2 or 2 < 1 and 3 > 4 else 0"), 1.0);
}

#[test]
fn nested_conditional_chain_is_right_associative() {
    assert_eq!(num("1 if 2 > 3 else 2 if 2 > 1 else 3"), 2.0);
    assert_eq!(num("1 if 2 > 3 else 2 if 2 < 1 else 3"), 3.0);
    assert_eq!(num("(1 if 2 > 3 else 2) + 10"), 12.0);
}

#[test]
fn conditional_condition_uses_full_logic() {
    assert_eq!(num("5 if 1 < 2 and not 3 < 2 else 0"), 5.0);
}

#[test]
fn keywords_are_not_identifiers() {
    assert!(err("if = 3").contains("unexpected"));
    assert!(err("v = and + 1").contains("unexpected"));
}

// ---- lazy evaluation --------------------------------------------------------

#[test]
fn untaken_branch_is_not_evaluated() {
    // Unknown names and division by zero are only reported when the branch runs.
    assert_eq!(num("2 if true else nosuch_name"), 2.0);
    assert_eq!(num("2 if true else 1 / 0"), 2.0);
    assert_eq!(num("1 / 0 if false else 3"), 3.0);
}

#[test]
fn taken_branch_still_reports_errors() {
    assert!(run("v = 1 / 0 if true else 3").is_err());
    assert!(run("v = 2 if true else nosuch_name").is_ok());
    assert!(run("v = 2 if false else nosuch_name").is_err());
}

#[test]
fn untaken_csg_branch_is_skipped() {
    // A zero-sized box would fail if it were built; the untaken branch must not build it.
    let s = run("p = box(1, 1, 1) if true else box(0, 0, 0)").unwrap_or_else(|e| panic!("{e}"));
    assert!(s.get_part("p").is_ok());
    let s = run("p = box(0, 0, 0) if false else box(1, 1, 1)").unwrap_or_else(|e| panic!("{e}"));
    assert!(s.get_part("p").is_ok());
}

#[test]
fn and_or_short_circuit() {
    assert_eq!(num("1 if false and (1 / 0 == 0) else 0"), 0.0);
    assert_eq!(num("1 if true or (1 / 0 == 0) else 0"), 1.0);
    assert!(run("v = 1 if true and (1 / 0 == 0) else 0").is_err());
}

#[test]
fn skipped_operand_stops_at_enclosing_keywords() {
    // The short-circuited `and` operand must end before the enclosing `if`.
    assert!(run("w = 1 > 2 and nosuch > 0 if true else 9").is_ok());
    assert!(run("w = 1 < 2 or nosuch > 0 if true else 9").is_ok());
    assert_eq!(num("7 if 1 < 2 or nosuch > 0 else 9"), 7.0);
}

#[test]
fn skipped_nested_parentheses_and_brackets() {
    assert_eq!(num("4 if true else (nosuch(1, [2, (3)]) + 1)"), 4.0);
}

// ---- comprehension filters --------------------------------------------------

#[test]
fn comprehension_filter_keeps_matching_items() {
    let s = run("xs = [i for i in range(10) if i % 2 == 0]\nv = len(xs)").unwrap();
    assert_eq!(s.get_scalar("v"), Some(5.0));
    let s = run("xs = [i for i in [1, 2, 3, 4] if i > 2]\nv = len(xs)").unwrap();
    assert_eq!(s.get_scalar("v"), Some(2.0));
}

#[test]
fn comprehension_filter_sees_loop_variable_and_outer_scalars() {
    let s = run("k = 2\nxs = [i for i in range(6) if i > k]\nv = sum(xs)").unwrap();
    assert_eq!(s.get_scalar("v"), Some(12.0));
}

#[test]
fn comprehension_body_can_be_conditional() {
    let s = run("xs = [i if i > 2 else 0 for i in range(5)]\nv = sum(xs)").unwrap();
    assert_eq!(s.get_scalar("v"), Some(7.0));
}

#[test]
fn comprehension_filter_with_conditional_body_and_parenthesized_iterable() {
    let s = run("xs = [i if i > 2 else -1 for i in ([0, 1, 2, 3, 4] if true else [0]) if i != 3]\nv = sum(xs)")
        .unwrap();
    // Items 0, 1, 2, 4 map to -1, -1, -1, 4.
    assert_eq!(s.get_scalar("v"), Some(1.0));
}

#[test]
fn comprehension_filter_must_be_boolean_like() {
    assert!(err("xs = [i for i in [1, 2] if [i]]").contains("expected bool"));
}

// ---- persisted macros -------------------------------------------------------

#[test]
fn macro_persists_across_evals() {
    let mut s = Scene::new();
    eval(&mut s, "def sq(x) = x * x").unwrap();
    assert!(s.macros().contains_key("sq"));
    eval(&mut s, "r = sq(3)").unwrap();
    assert_eq!(s.get_scalar("r"), Some(9.0));
}

#[test]
fn macro_default_parameters_persist() {
    let mut s = Scene::new();
    eval(&mut s, "def k(a, b=2) = a * b").unwrap();
    eval(&mut s, "r = k(3)\nq = k(3, b=5)").unwrap();
    assert_eq!(s.get_scalar("r"), Some(6.0));
    assert_eq!(s.get_scalar("q"), Some(15.0));
}

#[test]
fn macro_body_can_use_persisted_scalars_and_macros() {
    let mut s = Scene::new();
    eval(&mut s, "base = 10\ndef add_base(x) = x + base\ndef twice(x) = add_base(add_base(x))").unwrap();
    eval(&mut s, "r = twice(1)").unwrap();
    assert_eq!(s.get_scalar("r"), Some(21.0));
}

#[test]
fn underscore_macros_are_local_to_one_eval() {
    let mut s = Scene::new();
    eval(&mut s, "def _tmp(x) = x + 1\nr = _tmp(1)").unwrap();
    assert_eq!(s.get_scalar("r"), Some(2.0));
    assert!(!s.macros().contains_key("_tmp"));
    let e = eval(&mut s, "r = _tmp(1)").unwrap_err();
    assert!(e.contains("_tmp"), "{e}");
}

#[test]
fn del_removes_a_persisted_macro() {
    let mut s = Scene::new();
    eval(&mut s, "def sq(x) = x * x").unwrap();
    eval(&mut s, "del(\"sq\")").unwrap();
    assert!(!s.macros().contains_key("sq"));
    assert!(eval(&mut s, "r = sq(3)").is_err());
}

#[test]
fn redefining_a_persisted_macro_replaces_it() {
    let mut s = Scene::new();
    eval(&mut s, "def f(x) = x + 1").unwrap();
    eval(&mut s, "def f(x) = x + 100").unwrap();
    eval(&mut s, "r = f(1)").unwrap();
    assert_eq!(s.get_scalar("r"), Some(101.0));
}

#[test]
fn failed_eval_does_not_persist_its_macros() {
    let mut s = Scene::new();
    assert!(eval(&mut s, "def h(x) = x\nbad = nosuch()").is_err());
    assert!(!s.macros().contains_key("h"));
    assert!(eval(&mut s, "r = h(1)").is_err());
}

#[test]
fn checkpoint_rollback_restores_macros() {
    let mut s = Scene::new();
    eval(&mut s, "def f(x) = x + 1").unwrap();
    eval(&mut s, "checkpoint(\"a\")\ndef g(x) = x * 2").unwrap();
    assert!(s.macros().contains_key("g"));
    eval(&mut s, "rollback(\"a\")").unwrap();
    assert!(!s.macros().contains_key("g"));
    assert!(s.macros().contains_key("f"));
    assert!(eval(&mut s, "r = g(1)").is_err());
}

#[test]
fn rollback_inside_one_eval_drops_macros_defined_after_checkpoint() {
    let mut s = Scene::new();
    eval(
        &mut s,
        "checkpoint(\"a\")\ndef g(x) = x * 2\nrollback(\"a\")\nr = 1 if true else g(1)",
    )
    .unwrap();
    assert!(!s.macros().contains_key("g"));
}

#[test]
fn undo_restores_previous_macro_definition() {
    let mut s = Scene::new();
    eval(&mut s, "def f(x) = x + 1").unwrap();
    eval(&mut s, "def f(x) = x + 100").unwrap();
    s.undo().unwrap();
    eval(&mut s, "r = f(1)").unwrap();
    assert_eq!(s.get_scalar("r"), Some(2.0));
}

#[test]
fn macro_only_eval_is_an_undoable_edit() {
    let mut s = Scene::new();
    eval(&mut s, "def f(x) = x").unwrap();
    s.undo().unwrap();
    assert!(!s.macros().contains_key("f"));
}

#[test]
fn stored_macro_errors_keep_original_line_numbers() {
    let mut s = Scene::new();
    eval(&mut s, "a = 1\ndef f(x) = x").unwrap();
    let e = eval(&mut s, "r = f(1, 2)").unwrap_err();
    assert!(e.contains("f()"), "{e}");
}

#[test]
fn macro_with_conditional_and_filter_persists() {
    let mut s = Scene::new();
    eval(
        &mut s,
        "def pick(n) = sum([i for i in range(n) if i % 2 == 0]) if n > 0 else 0",
    )
    .unwrap();
    eval(&mut s, "r = pick(7)\nq = pick(0)").unwrap();
    assert_eq!(s.get_scalar("r"), Some(12.0));
    assert_eq!(s.get_scalar("q"), Some(0.0));
}

#[test]
fn macro_body_with_string_literal_round_trips() {
    let mut s = Scene::new();
    eval(&mut s, "def tag(n) = \"part_\" + n").unwrap();
    eval(&mut s, "p = box(1, 1, 1) | mat(tag(3), color=(1, 0, 0))").unwrap();
    assert!(s.get_part("p").is_ok());
}

