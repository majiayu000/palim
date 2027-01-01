use palim::{Delta, patch, patch_owned, unpatch};
use serde_json::{Value, json};

#[test]
fn exact_fit_insertions_preserve_the_buffer_and_edit_survivors() {
    for remove in [false, true] {
        let mut rows = Vec::with_capacity(4096);
        rows.resize(4093, Value::Null);
        rows[0] = json!("first");
        rows[1] = json!({"id": 1});
        rows[4092] = json!("last");
        let mut wire = json!({
            "_t":"a", "0":["head"], "1":[null], "3":{"id":[1,2]}, "4095":["tail"]
        });
        if remove {
            rows.insert(0, json!(true));
            rows.insert(2, json!(false));
            rows.push(json!(42));
            wire["_0"] = json!([true, 0, 0]);
            wire["_2"] = json!([false, 0, 0]);
            wire["_4095"] = json!([42, 0, 0]);
        }
        let buffer = rows.as_ptr();
        let source = Value::Array(rows);
        let saved = source.clone();
        let delta = Delta::from_value(wire).unwrap();
        let result = patch_owned(source, &delta).unwrap();
        assert_eq!(result, patch(&saved, &delta).unwrap());
        assert_eq!(result[3]["id"], 2);
        assert_eq!(result[4094], "last");
        assert_eq!(unpatch(&result, &delta).unwrap(), saved);
        assert_eq!(result.as_array().unwrap().as_ptr(), buffer);
    }
}

#[test]
fn insertion_paths_use_validated_targets_after_compaction() {
    let source = json!({"~/":[true, "before"]});
    for (wire, path, message) in [
        (
            json!({"_t":"a", "_0":[true,0,0], "0":[null], "1":["bad","after"]}),
            "/~0~1/1",
            "replacement old value does not match",
        ),
        (
            json!({"_t":"a", "_0":[false,0,0], "2":[null]}),
            "/~0~1/0",
            "array operation old value does not match",
        ),
        (
            json!({"_t":"a", "_0":[true,0,0], "2":[null]}),
            "/~0~1/2",
            "target array index out of bounds",
        ),
    ] {
        let delta = Delta::from_value(json!({"~/":wire})).unwrap();
        let err = patch_owned(source.clone(), &delta).unwrap_err();
        assert_eq!((err.path.as_str(), err.message.as_str()), (path, message));
    }
}
