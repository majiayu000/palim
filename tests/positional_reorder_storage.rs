use palim::{JsonPatchOptions, Patch, apply_json_patch, diff_json_patch, invert_json_patch};
use serde_json::{Value, json};

#[test]
fn sparse_positional_reorder_reserves_only_emitted_operations() {
    let key = "nested/~🦀 escaped parent path";
    let source: Vec<Value> = (0..8192).map(|i| json!(i)).collect();
    let before = json!({key: source});
    let mut target = source.clone();
    target[4096..4224].reverse();
    let after = json!({key: target});
    let options = JsonPatchOptions {
        factorize: false,
        rationalize: false,
        tests: false,
    };
    let patch = diff_json_patch(&before, &after, &options).unwrap();
    let expected: Patch = serde_json::from_value(Value::Array(
        (4096..4224)
            .map(|i| {
                json!({"op":"replace","path":format!("/{}/{i}",key.replace('~',"~0").replace('/',"~1")),"value":target[i]})
            })
            .collect(),
    )).unwrap();
    assert_eq!(patch, expected);
    assert_eq!(apply_json_patch(&before, &patch).unwrap(), after);
    let inverse = invert_json_patch(&before, &patch).unwrap();
    assert_eq!(apply_json_patch(&after, &inverse).unwrap(), before);
    eprintln!(
        "positional operations={} capacity={} bytes={}",
        patch.0.len(),
        patch.0.capacity(),
        patch.0.capacity() * std::mem::size_of::<palim::PatchOperation>()
    );
    assert_eq!(patch.0.capacity(), 128);
}
