//! What every rule set a JSON document may change shares: the overrides laid
//! over the set's own values, the checks of a value and the error that names
//! its field. The sets are [`crate::SettlementRules`] and
//! [`crate::BiomeRules`] (`docs/studio-producer.md`).

use std::{fmt, ops::RangeInclusive};

use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

/// What is wrong with a rule set, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RulesError {
    /// The field, such as `kinds[0].green.radius`; empty for the whole.
    pub field: String,
    pub problem: String,
}

pub(crate) type Checked = Result<(), RulesError>;

impl RulesError {
    pub(crate) fn new(field: impl Into<String>, problem: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            problem: problem.into(),
        }
    }

    /// The error with its field named from the document `parent` is in.
    pub fn inside(mut self, parent: &str) -> Self {
        self.field = match self.field.as_str() {
            "" => parent.into(),
            field => format!("{parent}.{field}"),
        };
        self
    }
}

impl fmt::Display for RulesError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.field.is_empty() {
            write!(formatter, "{}: ", self.field)?;
        }
        formatter.write_str(&self.problem)
    }
}

impl std::error::Error for RulesError {}

/// `over` laid over `value`: objects field by field, anything else, lists
/// too, whole.
fn merge(value: &mut Value, over: &Value) {
    match (value, over) {
        (Value::Object(fields), Value::Object(over)) => {
            for (name, over) in over {
                merge(fields.entry(name).or_insert(Value::Null), over);
            }
        }
        (value, over) => *value = over.clone(),
    }
}

/// `rules` with the fields `overrides` gives in place of their own, not yet
/// checked: an object is merged field by field, a list replaces the whole
/// list.
pub(crate) fn overridden<T: Serialize + DeserializeOwned>(
    rules: &T,
    overrides: &Value,
) -> Result<T, RulesError> {
    let mut merged =
        serde_json::to_value(rules).map_err(|error| RulesError::new("", error.to_string()))?;
    merge(&mut merged, overrides);
    serde_path_to_error::deserialize(merged).map_err(|error| {
        let field = match error.path().to_string() {
            root if root == "." => String::new(),
            field => field,
        };
        RulesError::new(field, error.inner().to_string())
    })
}

pub(crate) fn within(field: &str, value: f32, range: RangeInclusive<f32>) -> Checked {
    if range.contains(&value) {
        return Ok(());
    }
    let (least, most) = range.into_inner();
    let problem = if most < f32::MAX {
        format!("must be {least} to {most}")
    } else {
        format!("must be {least} or more")
    };
    Err(RulesError::new(field, problem))
}
