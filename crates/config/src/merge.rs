use toml::{Table, Value};

use crate::Problem;

const VOICES: &str = "tts.voices";
const ROUTINES: &str = "routines";

pub(crate) fn layer(defaults: Table, user: Table) -> Result<Table, Vec<Problem>> {
    let mut merged = defaults;
    let mut problems = Vec::new();
    layer_table(&mut merged, user, "", &mut problems);
    if problems.is_empty() {
        Ok(merged)
    } else {
        Err(problems)
    }
}

fn layer_table(base: &mut Table, user: Table, prefix: &str, problems: &mut Vec<Problem>) {
    for (key, value) in user {
        let field = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        };
        match (base.get_mut(&key), value) {
            (Some(Value::Table(inner)), Value::Table(value)) => {
                layer_table(inner, value, &field, problems);
            }
            (Some(current), value) => match mismatch(current, &value) {
                Some(message) => problems.push(Problem::new(field, message)),
                None => *current = widen(current, value),
            },
            (None, value @ Value::String(_)) if prefix == VOICES => {
                base.insert(key, value);
            }
            (None, _) if prefix == VOICES => {
                problems.push(Problem::new(field, "deveria ser um texto"));
            }
            (None, Value::Array(items))
                if prefix == ROUTINES && items.iter().all(Value::is_str) =>
            {
                base.insert(key, Value::Array(items));
            }
            (None, _) if prefix == ROUTINES => {
                problems.push(Problem::new(field, "deveria ser uma lista de textos"));
            }
            (None, _) => problems.push(Problem::new(field, "este campo não existe")),
        }
    }
}

fn widen(default: &Value, value: Value) -> Value {
    match (default, value) {
        (Value::Float(_), Value::Integer(number)) => Value::Float(number as f64),
        (_, value) => value,
    }
}

fn mismatch(default: &Value, value: &Value) -> Option<&'static str> {
    match (default, value) {
        (Value::Integer(_), Value::Integer(number)) if *number < 0 => Some("não pode ser negativo"),
        (Value::Integer(_), Value::Integer(_))
        | (Value::Float(_), Value::Float(_) | Value::Integer(_))
        | (Value::Boolean(_), Value::Boolean(_))
        | (Value::String(_), Value::String(_)) => None,
        (Value::Array(_), Value::Array(items)) if items.iter().all(Value::is_str) => None,
        (Value::Integer(_), _) => Some("deveria ser um número inteiro"),
        (Value::Float(_), _) => Some("deveria ser um número"),
        (Value::Boolean(_), _) => Some("deveria ser true ou false"),
        (Value::String(_), _) => Some("deveria ser um texto"),
        (Value::Array(_), _) => Some("deveria ser uma lista de textos"),
        (Value::Table(_), _) => Some("deveria ser uma seção"),
        _ => Some("tem um tipo inesperado"),
    }
}
