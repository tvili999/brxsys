//! The shape of some data: which keys and kinds of values it has, without the values. A UI is
//! written for a shape, so it works with other data of the same one.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

/// What was seen in one place of the data. In a list's items that may be more than one kind.
#[derive(Default)]
struct Shape {
    scalars: BTreeSet<&'static str>,
    /// What's in the lists seen here; an empty shape when they were all empty.
    list: Option<Box<Shape>>,
    object: Option<BTreeMap<String, Field>>,
}

#[derive(Default)]
struct Field {
    shape: Shape,
    /// Not every object seen here has it.
    optional: bool,
}

/// The shape of `value`, as JSON: `"number"` for a number, `["string"]` for a list of texts, and an
/// object with the shape of each key's value for an object. A key that only some objects of a list
/// have is `key?`, and a place with several kinds of values is `{"anyOf": [...]}`. Data of the same
/// shape gives equal JSON.
pub fn of(value: &Value) -> Value {
    Shape::seen(value).into_json()
}

impl Shape {
    fn seen(value: &Value) -> Self {
        let mut shape = Self::default();
        match value {
            Value::Null => _ = shape.scalars.insert("null"),
            Value::Bool(_) => _ = shape.scalars.insert("boolean"),
            Value::Number(_) => _ = shape.scalars.insert("number"),
            Value::String(_) => _ = shape.scalars.insert("string"),
            Value::Array(items) => {
                let mut all = Self::default();
                for item in items {
                    all.add(Self::seen(item));
                }
                shape.list = Some(Box::new(all));
            }
            Value::Object(fields) => {
                let field = |(key, value): (&String, &Value)| {
                    let shape = Self::seen(value);
                    let optional = false;
                    (key.clone(), Field { shape, optional })
                };
                shape.object = Some(fields.iter().map(field).collect());
            }
        }
        shape
    }

    fn add(&mut self, other: Self) {
        self.scalars.extend(other.scalars);
        match (&mut self.list, other.list) {
            (Some(list), Some(more)) => list.add(*more),
            (list @ None, more) => *list = more,
            _ => {}
        }
        match (&mut self.object, other.object) {
            (Some(fields), Some(more)) => {
                for (key, field) in fields.iter_mut() {
                    field.optional |= !more.contains_key(key);
                }
                for (key, field) in more {
                    let known = fields.entry(key).or_insert_with(|| Field {
                        shape: Self::default(),
                        optional: true,
                    });
                    known.optional |= field.optional;
                    known.shape.add(field.shape);
                }
            }
            (fields @ None, more) => *fields = more,
            _ => {}
        }
    }

    fn into_json(self) -> Value {
        let mut kinds: Vec<Value> = self.scalars.into_iter().map(Value::from).collect();
        if let Some(items) = self.list {
            kinds.push(match items.into_json() {
                Value::Null => json!([]),
                items => json!([items]),
            });
        }
        if let Some(fields) = self.object {
            let field = |(key, field): (String, Field)| {
                let key = if field.optional { format!("{key}?") } else { key };
                (key, field.shape.into_json())
            };
            kinds.push(Value::Object(fields.into_iter().map(field).collect::<Map<_, _>>()));
        }
        match kinds.len() {
            0 => Value::Null,
            1 => kinds.remove(0),
            _ => json!({ "anyOf": kinds }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_keys_and_kinds_without_the_values() {
        let data = json!({ "unit": "GB", "max": 1.5, "on": true, "note": null, "days": ["Mon", "Tue"] });
        let shape = json!({
            "unit": "string", "max": "number", "on": "boolean", "note": "null", "days": ["string"],
        });
        assert_eq!(of(&data), shape);
    }

    #[test]
    fn the_items_of_a_list_have_one_shape() {
        let data = json!([
            { "id": 1, "tags": [], "size": { "w": 1 } },
            { "id": "b", "tags": ["x"], "size": { "w": 2, "h": 3 }, "note": "n" },
        ]);
        let shape = json!([{
            "id": { "anyOf": ["number", "string"] }, "tags": ["string"],
            "size": { "w": "number", "h?": "number" }, "note?": "string",
        }]);
        assert_eq!(of(&data), shape);
    }

    #[test]
    fn is_the_same_for_other_values_and_another_order() {
        let one = json!({ "rows": [{ "a": 1 }, { "a": 2, "b": "x" }, { "a": 1 }], "n": 1 });
        let other = json!({ "n": 7, "rows": [{ "b": "", "a": 0 }, { "a": 5 }] });
        assert_eq!(of(&one).to_string(), of(&other).to_string());
        assert_ne!(of(&one), of(&json!({ "rows": [{ "a": 1 }], "n": 1 })));
        assert_ne!(of(&one), of(&json!({ "rows": [], "n": 1 })), "nothing is known of its items");
        assert_eq!(of(&json!([])), json!([]));
        assert_eq!(of(&json!([[], [null, 1]])), json!([[{ "anyOf": ["null", "number"] }]]));
    }
}
