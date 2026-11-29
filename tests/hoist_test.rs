//! Tests for loop-invariant hoisting error surfaces.

use r4::cfg::analysis::{LicmError, LivenessError};
use r4::cfg::{CfgError, CfgErrorKind, UnidentifiedBlock};
use r4::rules::canonicalize::HoistLoopInvariantsError;

#[test]
fn hoist_loop_invariants_errors_render() {
    for error in [
        HoistLoopInvariantsError::Provenance(UnidentifiedBlock { line: Some(1) }),
        HoistLoopInvariantsError::Cfg(CfgError {
            kind: CfgErrorKind::MissingBlockIdentity,
            line: None,
        }),
        HoistLoopInvariantsError::Liveness(LicmError::Liveness(
            LivenessError::UnresolvedIdentifier {
                name: "x".to_owned(),
                line: None,
            },
        )),
    ] {
        assert!(!error.to_string().is_empty());
    }

    let _: HoistLoopInvariantsError = UnidentifiedBlock { line: None }.into();
    let _: HoistLoopInvariantsError = CfgError {
        kind: CfgErrorKind::MissingBlockIdentity,
        line: None,
    }
    .into();
    let _: HoistLoopInvariantsError = LicmError::Liveness(LivenessError::UnresolvedIdentifier {
        name: "x".to_owned(),
        line: None,
    })
    .into();
}

#[test]
fn licm_error_renders_and_converts() {
    let error = LicmError::Liveness(LivenessError::UnresolvedIdentifier {
        name: "x".to_owned(),
        line: Some(1),
    });
    assert!(!error.to_string().is_empty());
    let converted: LicmError = LivenessError::UnresolvedIdentifier {
        name: "x".to_owned(),
        line: None,
    }
    .into();
    assert!(!converted.to_string().is_empty());
}
#[test]
fn hoists_loop_invariants_inside_nested_functions() {
    use r4::generator::{LuaGenerator, ReadableLuaGenerator};
    use r4::rules::canonicalize::hoist_loop_invariants;
    use r4::semantic::SemanticAnalyzer;
    use r4::Parser;

    let code = "local function f(base)\n    while condition do\n        local x = base\n        use(x)\n    end\nend\nreturn f";
    let (mut block, model) = Parser::default()
        .parse_analyzed(code)
        .unwrap_or_else(|error| panic!("`{code}`: {error}"));
    let hoisted = hoist_loop_invariants(&mut block, &model).expect("hoisting");
    assert_eq!(hoisted, 1);

    let mut generator = ReadableLuaGenerator::default();
    generator.write_block(&block);
    let output = generator.into_string();
    assert!(output.matches("= base").count() == 1, "{output}");

    let reparsed = Parser::default()
        .parse(&output)
        .unwrap_or_else(|error| panic!("hoisted output does not parse: {error}"));
    SemanticAnalyzer::new()
        .analyze(&reparsed)
        .expect("hoisted output must analyze");
}
