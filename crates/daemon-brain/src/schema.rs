//! Checks what the model wrote against what a tool accepts.

use serde_json::Value;

/// Covers the part of JSON Schema that the tools use. The error is written for
/// the model, which gets a chance to correct itself.
pub fn check(schema: &Value, args: &Value) -> Result<(), String> {
    let Some(fields) = args.as_object() else {
        return Err("the arguments must be an object".to_owned());
    };
    let properties = &schema["properties"];
    for required in schema["required"].as_array().into_iter().flatten() {
        if let Some(name) = required.as_str()
            && !fields.contains_key(name)
        {
            return Err(format!("\"{name}\" is missing"));
        }
    }
    for (name, value) in fields {
        let Some(property) = properties.get(name) else {
            return Err(format!("\"{name}\" does not exist"));
        };
        check_value(property, value).map_err(|problem| format!("\"{name}\" {problem}"))?;
    }
    Ok(())
}

fn check_value(property: &Value, value: &Value) -> Result<(), String> {
    let kind = property["type"].as_str().unwrap_or_default();
    let fits = match kind {
        "string" => value.is_string(),
        "integer" => value.is_i64() || value.is_u64(),
        "boolean" => value.is_boolean(),
        "array" => {
            let items = value.as_array().ok_or("must be a list")?;
            return items
                .iter()
                .try_for_each(|item| check_value(&property["items"], item));
        }
        _ => false,
    };
    if !fits {
        return Err(format!("must be of type {kind}"));
    }
    if value.as_str().is_some_and(|text| text.trim().is_empty()) {
        return Err("cannot be empty".to_owned());
    }
    if let Some(options) = property["enum"].as_array()
        && !options.contains(value)
    {
        return Err(format!("must be one of {}", property["enum"]));
    }
    if let Some(number) = value.as_i64() {
        let within = property["minimum"].as_i64().is_none_or(|min| number >= min)
            && property["maximum"].as_i64().is_none_or(|max| number <= max);
        if !within {
            return Err(format!(
                "must be from {} to {}",
                property["minimum"], property["maximum"]
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_what_the_tool_accepts_passes() {
        let schema = json!({
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["get", "set"] },
                "percent": { "type": "integer", "minimum": 0, "maximum": 100 },
                "names": { "type": "array", "items": { "type": "string" } },
            },
            "required": ["action"],
            "additionalProperties": false,
        });
        for good in [
            json!({ "action": "get" }),
            json!({ "action": "set", "percent": 30 }),
            json!({ "action": "get", "names": ["a", "b"] }),
        ] {
            assert_eq!(check(&schema, &good), Ok(()));
        }
        for bad in [
            json!(null),
            json!({}),
            json!({ "action": "explode" }),
            json!({ "action": 3 }),
            json!({ "action": "get", "names": "a" }),
            json!({ "action": "get", "names": [1] }),
            json!({ "action": "set", "percent": "30" }),
            json!({ "action": "set", "percent": 101 }),
            json!({ "action": "get", "confirmed": true }),
        ] {
            assert!(check(&schema, &bad).is_err(), "{bad}");
        }
    }
}
