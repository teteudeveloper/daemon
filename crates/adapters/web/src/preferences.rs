use std::{collections::BTreeMap, fmt::Debug};

use serde_json::Value;

pub type Values = BTreeMap<String, Value>;

pub trait Preferences: Debug + Send + Sync {
    fn current(&self) -> Result<Values, String>;

    fn change(&self, values: &Values) -> Result<(), String>;

    fn apply(&self);
}
