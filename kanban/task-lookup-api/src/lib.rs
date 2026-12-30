//! The contract of the package that has the tasks: how others ask it which tasks have a value in
//! their metadata. The README tells the whole of it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The label of a package that can be asked, set to [`VERSION`] in its manifest.
pub const LABEL: &str = "brxsys.task-lookup";
pub const VERSION: &str = "1";
/// `POST` a [`Lookup`] to get its [`Found`]. It only reads.
pub const TASKS_PATH: &str = "/task-lookup/v1/tasks";

/// How many values one call can ask for.
pub const MAX_VALUES: usize = 100;

/// Which tasks to find: those whose metadata has one of the values under the name.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Lookup {
    pub name: String,
    /// Compared exactly. At most [`MAX_VALUES`].
    pub values: Vec<String>,
}

/// The tasks for each value that was asked for.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// By value; an empty list when no task has it. Those that aren't done come first, then the
    /// newest.
    pub tasks: BTreeMap<String, Vec<Task>>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Task {
    pub id: i64,
    pub title: String,
    /// The board's name.
    pub board: String,
    /// The column's name.
    pub column: String,
    pub done: bool,
    /// Its page in the package, to put after `/pages/<package>`. Starts with `/`.
    pub path: String,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// The JSON in the README is what the types read and write.
    #[test]
    fn the_readme_has_the_types_json() {
        let blocks: Vec<serde_json::Value> = include_str!("../README.md")
            .split("```json\n")
            .skip(1)
            .filter_map(|rest| serde_json::from_str(rest.split("```").next()?).ok())
            .collect();
        let [lookup, found] = &blocks[..] else {
            panic!("the README should have a question and an answer: {blocks:?}");
        };
        let read: Lookup = serde_json::from_value(lookup.clone()).unwrap();
        assert_eq!(&json!(read), lookup);
        let read: Found = serde_json::from_value(found.clone()).unwrap();
        assert_eq!(&json!(read), found);
    }
}
