use serde_json::{Value, json};

use super::js_falsy;

#[test]
fn js_falsy_matches_js_bang() {
    assert!(js_falsy(&json!("")));
    assert!(js_falsy(&json!(0)));
    let neg_zero: Value = serde_json::from_str("-0").expect("-0");
    assert!(js_falsy(&neg_zero));
    let zero_dot_zero: Value = serde_json::from_str("0.0").expect("0.0");
    assert!(js_falsy(&zero_dot_zero));
    assert!(js_falsy(&json!(false)));
    assert!(js_falsy(&json!(null)));
    assert!(!js_falsy(&json!(0.4)));
    assert!(!js_falsy(&json!([])));
    assert!(!js_falsy(&json!({})));
    assert!(!js_falsy(&json!(true)));
    assert!(!js_falsy(&json!("0")));
    assert!(!js_falsy(&json!(" ")));
}
