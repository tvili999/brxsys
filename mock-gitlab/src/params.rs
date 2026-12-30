//! The parameters of a call, which GitLab takes from the query and from a JSON, form or multipart
//! body alike. `position[new_line]=3` in a form is `{"position": {"new_line": 3}}` in JSON.

use axum::{
    Form, RequestExt,
    extract::{FromRequest, Multipart, Query, Request, rejection::FormRejection},
    http::{StatusCode, header},
};
use serde_json::{Map, Value, json};

use crate::{
    Shared,
    error::{ApiError, ApiResult},
};

/// Some parameters: all of a call, or those inside another one.
pub struct Params {
    values: Value,
    /// The parameter these are in, e.g. `position[line_range]`. Empty for the call's.
    name: String,
}

type Pairs = Vec<(String, String)>;

impl FromRequest<Shared> for Params {
    type Rejection = ApiError;

    async fn from_request(request: Request, _: &Shared) -> Result<Self, ApiError> {
        let Query(mut pairs) =
            Query::<Pairs>::try_from_uri(request.uri()).map_err(|_| unreadable())?;
        let kind = request
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(|value| value.split(';').next().unwrap_or_default().trim())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let mut values = json!({});
        match kind.as_str() {
            "application/json" => {
                let body: String = request.extract().await.map_err(|_| unreadable())?;
                if !body.trim().is_empty() {
                    values = serde_json::from_str(&body).map_err(|_| unreadable())?;
                }
                if !values.is_object() {
                    return Err(unreadable());
                }
            }
            "application/x-www-form-urlencoded" => {
                let form: Result<Form<Pairs>, FormRejection> = request.extract().await;
                pairs.extend(form.map_err(|_| unreadable())?.0);
            }
            "multipart/form-data" => {
                let form: Result<Multipart, _> = request.extract().await;
                let mut form = form.map_err(|_| unreadable())?;
                while let Some(field) = form.next_field().await.map_err(|_| unreadable())? {
                    let name = field.name().unwrap_or_default().to_owned();
                    pairs.push((name, field.text().await.map_err(|_| unreadable())?));
                }
            }
            "" => {}
            _ => {
                let error = format!("The provided content-type '{kind}' is not supported.");
                let status = StatusCode::UNSUPPORTED_MEDIA_TYPE;
                return Err(ApiError::new(status, json!({ "error": error })));
            }
        }
        for (name, value) in pairs {
            let path: Vec<&str> = name
                .split('[')
                .map(|key| key.trim_end_matches(']'))
                .collect();
            insert(&mut values, &path, value);
        }
        Ok(Self {
            values,
            name: String::new(),
        })
    }
}

fn unreadable() -> ApiError {
    ApiError::invalid("Problem processing message body")
}

/// Puts a value where its name says. One that's inside a plain value replaces it.
fn insert(values: &mut Value, path: &[&str], value: String) {
    if !values.is_object() {
        *values = Value::Object(Map::new());
    }
    match path {
        [] => {}
        [key] => values[*key] = value.into(),
        [key, rest @ ..] => insert(&mut values[*key], rest, value),
    }
}

impl Params {
    fn name(&self, key: &str) -> String {
        if self.name.is_empty() {
            key.to_owned()
        } else {
            format!("{}[{key}]", self.name)
        }
    }

    fn get(&self, key: &str) -> Option<&Value> {
        self.values.get(key).filter(|value| !value.is_null())
    }

    fn invalid(&self, key: &str) -> ApiError {
        ApiError::invalid(&format!("{} is invalid", self.name(key)))
    }

    /// Refuses the call when one of `keys` isn't there, naming all that aren't.
    pub fn require(&self, keys: &[&str]) -> ApiResult<()> {
        let missing: Vec<String> = keys
            .iter()
            .filter(|key| self.get(key).is_none())
            .map(|key| format!("{} is missing", self.name(key)))
            .collect();
        if missing.is_empty() {
            Ok(())
        } else {
            Err(ApiError::invalid(&missing.join(", ")))
        }
    }

    pub fn has(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    pub fn text(&self, key: &str) -> ApiResult<Option<String>> {
        match self.get(key) {
            None => Ok(None),
            Some(Value::String(text)) => Ok(Some(text.clone())),
            Some(value @ (Value::Number(_) | Value::Bool(_))) => Ok(Some(value.to_string())),
            Some(_) => Err(self.invalid(key)),
        }
    }

    /// An empty text counts as no number.
    pub fn number(&self, key: &str) -> ApiResult<Option<u32>> {
        match self.text(key)?.as_deref() {
            None | Some("") => Ok(None),
            Some(text) => text.parse().map(Some).map_err(|_| self.invalid(key)),
        }
    }

    pub fn flag(&self, key: &str) -> ApiResult<Option<bool>> {
        match self.text(key)?.as_deref() {
            None => Ok(None),
            Some("true" | "t" | "1" | "on") => Ok(Some(true)),
            Some("false" | "f" | "0" | "off") => Ok(Some(false)),
            Some(_) => Err(self.invalid(key)),
        }
    }

    pub fn choice(&self, key: &str, choices: &[&'static str]) -> ApiResult<&'static str> {
        let Some(sent) = self.text(key)? else {
            return Ok(choices[0]);
        };
        let mut choices = choices.iter();
        choices
            .find(|choice| **choice == sent)
            .copied()
            .ok_or_else(|| {
                ApiError::invalid(&format!("{} does not have a valid value", self.name(key)))
            })
    }

    pub fn words(&self, key: &str) -> ApiResult<Vec<String>> {
        let text = self.text(key)?.unwrap_or_default().to_lowercase();
        Ok(text.split_whitespace().map(str::to_owned).collect())
    }

    /// The parameters inside another one.
    pub fn inside(&self, key: &str) -> ApiResult<Option<Params>> {
        match self.get(key) {
            None => Ok(None),
            Some(values @ Value::Object(_)) => Ok(Some(Self {
                values: values.clone(),
                name: self.name(key),
            })),
            Some(_) => Err(self.invalid(key)),
        }
    }
}
