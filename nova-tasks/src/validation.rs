use crate::errors::TaskError;
use serde_json::Value;

/// Validates a useful subset of JSON Schema. Tool schemas are authored by NOVA,
/// not by the model, so this intentionally stays small and predictable.
pub fn validate_value(schema: &Value, value: &Value, path: &str) -> Result<(), TaskError> {
    let Some(schema_obj) = schema.as_object() else {
        return Ok(());
    };

    if let Some(enum_values) = schema_obj.get("enum").and_then(Value::as_array) {
        if !enum_values.iter().any(|v| v == value) {
            return Err(TaskError::Invalid(format!(
                "{path} must be one of the allowed values"
            )));
        }
    }

    if let Some(types) = schema_obj.get("type") {
        let matches = match types {
            Value::String(name) => type_matches(name, value),
            Value::Array(names) => names
                .iter()
                .filter_map(Value::as_str)
                .any(|name| type_matches(name, value)),
            _ => true,
        };
        if !matches {
            let described = match types {
                Value::String(s) => s.clone(),
                Value::Array(a) => a
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" | "),
                _ => "valid type".to_string(),
            };
            return Err(TaskError::Invalid(format!(
                "{path} expected {described}"
            )));
        }
    }

    if let Some(min) = schema_obj.get("minLength").and_then(Value::as_u64) {
        if let Some(s) = value.as_str() {
            if (s.chars().count() as u64) < min {
                return Err(TaskError::Invalid(format!("{path} is too short")));
            }
        }
    }

    if let Some(min) = schema_obj.get("minItems").and_then(Value::as_u64) {
        if let Some(items) = value.as_array() {
            if (items.len() as u64) < min {
                return Err(TaskError::Invalid(format!("{path} has too few items")));
            }
        }
    }

    if value.is_object() {
        let obj = value.as_object().expect("checked object");
        if let Some(required) = schema_obj.get("required").and_then(Value::as_array) {
            for key in required.iter().filter_map(Value::as_str) {
                if !obj.contains_key(key) {
                    return Err(TaskError::Invalid(format!("{path}.{key} is required")));
                }
            }
        }
        if let Some(properties) = schema_obj.get("properties").and_then(Value::as_object) {
            for (key, child) in properties {
                if let Some(child_value) = obj.get(key) {
                    validate_value(child, child_value, &format!("{path}.{key}"))?;
                }
            }
            if schema_obj
                .get("additionalProperties")
                .and_then(Value::as_bool)
                == Some(false)
            {
                for key in obj.keys() {
                    if !properties.contains_key(key) {
                        return Err(TaskError::Invalid(format!("{path}.{key} is not allowed")));
                    }
                }
            }
        }
    }

    if let (Some(items_schema), Some(items)) = (
        schema_obj.get("items"),
        value.as_array().map(|a| a.iter().collect::<Vec<_>>()),
    ) {
        for (index, item) in items.iter().enumerate() {
            validate_value(items_schema, item, &format!("{path}[{index}]"))?;
        }
    }

    Ok(())
}

fn type_matches(name: &str, value: &Value) -> bool {
    match name {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "number" => value.is_number(),
        "integer" => value.as_i64().is_some() || value.as_u64().is_some(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        _ => true,
    }
}

pub fn string_schema(min_length: u64) -> Value {
    serde_json::json!({ "type": "string", "minLength": min_length })
}

pub fn object_schema(
    properties: serde_json::Map<String, Value>,
    required: Vec<&str>,
) -> Value {
    serde_json::json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    })
}
