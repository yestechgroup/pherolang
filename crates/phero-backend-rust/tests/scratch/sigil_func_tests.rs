// Behavioral assertions for sigil-lowered package functions: a function
// with a checked `rune` body (RUNE-BODIES stage 2) compiles to a real
// straight-line body and executes — guards assert, steps compute; a
// function without one still compiles with the multiplicity conventions in
// its signature and panics as `todo!()` when called. The verbatim
// `rosetta` body text never reaches generated code (wire contract rule 15).
#[cfg(test)]
mod sigil_func_assertions {
    #[test]
    fn signatures_follow_the_multiplicity_conventions() {
        // Compile-time proof of the emitted signatures: a `0..*` parameter
        // arrives as `Vec<..>`, a required `(1..1)` one as a plain value,
        // and a `(0..*)` output lifts the return to `Vec<..>`.
        let any_active: fn(Vec<String>) -> bool = crate::any_active;
        let calc_rate: fn(f64, Vec<String>) -> f64 = crate::calc_rate;
        let trade_ids: fn(String) -> Vec<String> = crate::trade_ids;
        // A `(0..1)` input arrives as `Option<..>`, the phero-expr lift its
        // body is typed with (RN12).
        let leg_count: fn(Vec<String>, Option<i32>) -> i32 = crate::leg_count;
        let _ = (any_active, calc_rate, trade_ids, leg_count);
    }

    #[test]
    fn a_rune_body_computes_and_returns_the_output() {
        // `calcRate` lowers its checked body: the guard passes, the step
        // assigns `rate: notional`, the function returns the output local.
        assert_eq!(crate::calc_rate(1000.0, vec![]), 1000.0);
        assert_eq!(crate::calc_rate(2.5, vec!["leg-1".to_string()]), 2.5);
    }

    #[test]
    #[should_panic(expected = "guard 'PositiveNotional' failed")]
    fn a_false_guard_panics_naming_the_guard() {
        crate::calc_rate(-1.0, vec![]);
    }

    #[test]
    #[should_panic(expected = "not yet implemented")]
    fn calling_a_stub_panics_as_todo() {
        // `anyActive` is a library function: no `rune` body exists, the
        // stub remains.
        crate::any_active(vec!["TR1".to_string(), "TR2".to_string()]);
    }

    #[test]
    fn a_body_less_function_stays_bind_only() {
        // `tradeIds` carries no statements (no `rune` body): its stub is
        // never called here — Wave 1's bind-only proof stands.
        let trade_ids: fn(String) -> Vec<String> = crate::trade_ids;
        let _ = trade_ids;
    }

    #[test]
    fn the_expr_body_op_reaches_the_function_through_a_bare_call() {
        // Compile-time proof of the lowered `expr`-body method: its body is
        // the free function call, with the class-typed parameter as a typed
        // id.
        let double_rate: fn(&crate::Desk, &crate::Resource, crate::UnderlierId) -> f64 =
            crate::Desk::double_rate;
        let _ = double_rate;
    }

    #[test]
    fn calling_the_expr_body_op_computes_through_the_function() {
        // The op's `expr` body calls `calcRate(2.0, ["leg-1"])`, whose real
        // body returns the notional — the call chain computes end to end.
        let mut res = crate::Resource::default();
        let underlier = res.new_underlier();
        let desk = res.new_desk();
        let rate = res.desk(desk).unwrap().double_rate(&res, underlier);
        assert_eq!(rate, 2.0);
    }

    // --- RN12: constructs the direct tree lowering newly types ------------

    #[test]
    fn exists_on_a_list_and_default_on_an_option_compute() {
        // `legCount`: `legIds exists` lowers to `legIds.size() > 0` (a
        // list's presence is its size), and `fallback default (legIds
        // count)` to `fallback ?: legIds.size()` (an optional's default).
        let legs = vec!["leg-1".to_string(), "leg-2".to_string()];
        assert_eq!(crate::leg_count(legs.clone(), None), 2);
        assert_eq!(crate::leg_count(legs, Some(7)), 7);
    }

    #[test]
    #[should_panic(expected = "guard 'HasLegs' failed")]
    fn exists_on_an_empty_list_fails_its_guard() {
        crate::leg_count(vec![], Some(1));
    }

    #[test]
    fn is_absent_on_an_option_and_an_implicit_item_filter_compute() {
        // `namedIds`: `prefix is absent` lowers to `prefix == null`, and
        // `legIds filter [item <> ""]` to `legIds.filter(item => item !=
        // "")` (the implicit closure parameter is Rune's `item`).
        let ids = vec!["a".to_string(), String::new(), "b".to_string()];
        assert_eq!(
            crate::named_ids(ids, None),
            vec!["a".to_string(), "b".to_string()]
        );
    }

    #[test]
    #[should_panic(expected = "guard 'NoPrefix' failed")]
    fn is_absent_on_a_present_option_fails_its_guard() {
        crate::named_ids(vec![], Some("p".to_string()));
    }

    #[test]
    fn an_enum_member_reference_compares() {
        // `isFixed`: `rateType = RateType -> FIXED` lowers to the L3 enum
        // namespace form `rateType == RateType.FIXED`.
        assert!(crate::is_fixed(crate::RateType::FIXED));
        assert!(!crate::is_fixed(crate::RateType::FLOATING));
    }
}
