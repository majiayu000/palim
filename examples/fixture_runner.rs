//! Development harness: JSON inputs on stdin/file, machine-readable checks and timings.
//! Apply fixtures require an explicit delta (null means unchanged). An absent
//! upstream inverse does not invalidate the forward check, but cannot count as
//! a successful inverse check.
use palim::{
    Delta, DiffOptions, DiffPatcher, TextPatchOptions, apply_json_patch, patch, patch_fuzzy,
    reverse,
};
use serde_json::{Value, json};
use std::{error::Error, fs, hint::black_box, io, sync::Arc, time::Instant};
type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn run(dp: &DiffPatcher, input: &Value, mode: &str) -> Result<Value> {
    let a = input
        .get("left")
        .ok_or("missing left document in fixture")?;
    let b = input
        .get("right")
        .ok_or("missing right document in fixture")?;
    let delta = if mode == "apply" {
        let supplied = input.get("delta").ok_or("missing delta in apply fixture")?;
        if supplied.is_null() {
            None
        } else {
            Some(Delta::from_value(supplied.clone())?)
        }
    } else {
        dp.diff(a, b)?
    };
    let actual = if let Some(d) = &delta {
        patch(a, d)?
    } else {
        a.clone()
    };
    if actual != *b {
        return Err("forward mismatch".into());
    }
    let inverse = delta.as_ref().map(reverse).transpose()?;
    let original = if let Some(d) = &inverse {
        patch(b, d)?
    } else {
        b.clone()
    };
    if original != *a {
        return Err("inverse mismatch".into());
    }
    let bytes = serde_json::to_vec(&delta)?.len();
    let mut output =
        json!({"name":input["name"],"ok":true,"patch_bytes":bytes,"delta":delta,"inverse":inverse});
    if mode == "apply" {
        let decoded = match input.get("inverse") {
            Some(Value::Null) => Ok(None),
            Some(value) => Delta::from_value(value.clone()).map(Some),
            None => Err(palim::Error {
                path: String::new(),
                message: "missing upstream inverse in apply fixture".to_owned(),
            }),
        };
        output["upstream_inverse_valid"] = json!(decoded.is_ok());
        let upstream = decoded
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|d| d.as_ref().map_or_else(|| Ok(b.clone()), |d| patch(b, d)));
        output["upstream_inverse_ok"] = json!(upstream.as_ref().is_ok_and(|v| v == a));
        if let Err(e) = upstream {
            output["upstream_inverse_error"] = json!(e.to_string());
        }
        for (name, max_error_ratio) in [("zero_error_fuzzy", 0.0), ("fuzzy", 0.5)] {
            let fuzzy = decoded.as_ref().map_err(Clone::clone).and_then(|d| {
                d.as_ref().map_or_else(
                    || Ok(b.clone()),
                    |d| {
                        patch_fuzzy(
                            b,
                            d,
                            &TextPatchOptions {
                                max_error_ratio,
                                ..Default::default()
                            },
                        )
                    },
                )
            });
            output[format!("upstream_inverse_{name}_ok")] =
                json!(fuzzy.as_ref().is_ok_and(|v| v == a));
            if let Err(e) = fuzzy {
                output[format!("upstream_inverse_{name}_error")] = json!(e.to_string());
            }
        }
    }
    if mode == "generate" || mode == "apply" {
        if let Some(d) = &delta {
            let p = d.to_json_patch(a)?;
            if apply_json_patch(a, &p)? != *b {
                return Err("RFC export mismatch".into());
            }
            output["json_patch"] = serde_json::to_value(p)?;
        } else {
            output["json_patch"] = json!([]);
        }
    }
    if mode == "benchmark" {
        let raw_a = serde_json::to_vec(a)?;
        let raw_b = serde_json::to_vec(b)?;
        for _ in 0..20 {
            black_box(dp.diff(a, b)?);
        }
        let start = Instant::now();
        black_box(dp.diff(a, b)?);
        let iterations = (0.025 / start.elapsed().as_secs_f64().max(0.000001))
            .floor()
            .clamp(1., 200.) as usize;
        let mut diff_samples = Vec::new();
        let mut pipeline_samples = Vec::new();
        let mut patch_samples = Vec::new();
        let mut reverse_samples = Vec::new();
        for _ in 0..5 {
            let start = Instant::now();
            for _ in 0..iterations {
                black_box(dp.diff(a, b)?);
            }
            diff_samples.push(start.elapsed().as_secs_f64() * 1000. / iterations as f64);
            let start = Instant::now();
            for _ in 0..iterations {
                let a: Value = serde_json::from_slice(&raw_a)?;
                let b: Value = serde_json::from_slice(&raw_b)?;
                black_box(serde_json::to_vec(&dp.diff(&a, &b)?)?);
            }
            pipeline_samples.push(start.elapsed().as_secs_f64() * 1000. / iterations as f64);
            let start = Instant::now();
            for _ in 0..iterations {
                if let Some(d) = &delta {
                    black_box(patch(a, d)?);
                } else {
                    black_box(a.clone());
                }
            }
            patch_samples.push(start.elapsed().as_secs_f64() * 1000. / iterations as f64);
            let start = Instant::now();
            for _ in 0..iterations {
                black_box(delta.as_ref().map(reverse).transpose()?);
            }
            reverse_samples.push(start.elapsed().as_secs_f64() * 1000. / iterations as f64);
        }
        diff_samples.sort_by(f64::total_cmp);
        pipeline_samples.sort_by(f64::total_cmp);
        patch_samples.sort_by(f64::total_cmp);
        reverse_samples.sort_by(f64::total_cmp);
        output = json!({"name":input["name"],"engine":"palim","ok":true,"patch_bytes":bytes,
            "diff_ms":diff_samples[2],"pipeline_ms":pipeline_samples[2],"patch_ms":patch_samples[2],"reverse_ms":reverse_samples[2],
            "diff_samples_ms":diff_samples,"pipeline_samples_ms":pipeline_samples,
            "patch_samples_ms":patch_samples,"reverse_samples_ms":reverse_samples,"iterations":iterations});
    }
    Ok(output)
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().collect();
    // Only the mode is text. Keep the fixture path in the native OS encoding.
    let mode = args.get(1).and_then(|arg| arg.to_str()).unwrap_or("");
    if args.len() != 3 || !matches!(mode, "generate" | "apply" | "benchmark") {
        return Err("usage: fixture_runner generate|apply|benchmark FILE|-".into());
    }
    let data: Value = if args[2] == "-" {
        serde_json::from_reader(io::stdin().lock())?
    } else {
        serde_json::from_slice(&fs::read(&args[2])?)?
    };
    let inputs = data
        .as_array()
        .map_or_else(|| vec![&data], |a| a.iter().collect());
    let dp = DiffPatcher::new(DiffOptions {
        object_hash: Some(Arc::new(|v, _| v.get("id").map(Value::to_string))),
        ..Default::default()
    });
    let mut failed = false;
    let mut outputs = Vec::new();
    for input in inputs {
        match run(&dp, input, mode) {
            Ok(v) => outputs.push(v),
            Err(e) => {
                failed = true;
                outputs.push(json!({"name":input["name"],"ok":false,"error":e.to_string()}));
            }
        }
    }
    println!("{}", serde_json::to_string(&outputs)?);
    if failed {
        std::process::exit(1);
    }
    Ok(())
}

#[cfg(test)]
mod fixture_fields_tests {
    use super::*;

    #[test]
    fn apply_rejects_missing_delta() {
        let dp = DiffPatcher::default();
        let omitted_delta = json!({"left": null, "right": null, "inverse": null});
        let result = run(&dp, &omitted_delta, "apply");
        assert!(result.is_err(), "absent delta counted as successful no-op");
        assert!(result.unwrap_err().to_string().contains("delta"));
    }

    #[test]
    fn apply_distinguishes_absent_inverse_from_explicit_noop() {
        let dp = DiffPatcher::default();
        let omitted_inverse = json!({"left": 1, "right": 1, "delta": null});
        let report = run(&dp, &omitted_inverse, "apply").unwrap();
        assert_eq!(report["ok"], true);
        assert_eq!(report["upstream_inverse_valid"], false);
        assert_eq!(report["upstream_inverse_ok"], false);
        assert_eq!(report["upstream_inverse_zero_error_fuzzy_ok"], false);
        assert_eq!(report["upstream_inverse_fuzzy_ok"], false);
        assert!(
            report["upstream_inverse_error"]
                .as_str()
                .unwrap()
                .contains("inverse")
        );

        let noop = json!({"left": 1, "right": 1, "delta": null, "inverse": null});
        let report = run(&dp, &noop, "apply").unwrap();
        assert_eq!(report["ok"], true);
        assert_eq!(report["upstream_inverse_valid"], true);
        assert_eq!(report["upstream_inverse_ok"], true);

        let change = json!({"left": 1, "right": 2, "delta": [1,2], "inverse": [2,1]});
        let report = run(&dp, &change, "apply").unwrap();
        assert_eq!(report["ok"], true);
        assert_eq!(report["upstream_inverse_ok"], true);
    }

    #[test]
    fn missing_documents_are_not_treated_as_json_null() {
        let dp = DiffPatcher::new(DiffOptions::default());
        for mode in ["generate", "apply"] {
            for (input, absent) in [
                (json!({"right": null, "delta": null}), "left"),
                (json!({"left": null, "delta": null}), "right"),
            ] {
                let result = run(&dp, &input, mode);
                assert!(result.is_err(), "missing {absent} counted as unchanged");
                assert!(result.unwrap_err().to_string().contains(absent));
            }
            let record = json!({"left": null, "right": null, "delta": null});
            assert_eq!(run(&dp, &record, mode).unwrap()["ok"], true);
        }
    }
}
