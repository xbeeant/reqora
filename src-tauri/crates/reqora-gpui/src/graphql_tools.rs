//! GraphQL introspection query and response outline parsing (Web `lib/graphql.ts`).

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Standard introspection query (GraphQL Introspection subset).
pub const INTROSPECTION_QUERY: &str = r#"query IntrospectionQuery {
  __schema {
    queryType { name }
    mutationType { name }
    types {
      name
      kind
      description
      fields {
        name
        description
        type { name kind ofType { name kind ofType { name kind } } }
        args { name type { name kind ofType { name kind ofType { name kind } } } }
      }
    }
  }
}"#;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct GqlField {
    pub name: String,
    pub description: String,
    #[serde(rename = "type")]
    pub field_type: String,
    pub args: Vec<GqlArg>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct GqlArg {
    pub name: String,
    #[serde(rename = "type")]
    pub arg_type: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct GqlType {
    pub name: String,
    pub kind: String,
    pub description: String,
    pub fields: Vec<GqlField>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct GqlSchema {
    #[serde(rename = "queryType")]
    pub query_type: String,
    #[serde(rename = "mutationType")]
    pub mutation_type: Option<String>,
    pub types: Vec<GqlType>,
}

fn type_name(value: Option<&Value>) -> String {
    let Some(Value::Object(record)) = value else {
        return "?".into();
    };
    if let Some(name) = record.get("name").and_then(Value::as_str) {
        return name.to_string();
    }
    let inner = type_name(record.get("ofType"));
    match record.get("kind").and_then(Value::as_str) {
        Some("NON_NULL") => format!("{inner}!"),
        Some("LIST") => format!("[{inner}]"),
        _ => inner,
    }
}

fn js_string(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => number.to_string(),
        Some(other) => other.to_string(),
    }
}

/// Parse an introspection response body into a readable schema outline.
pub fn parse_introspection(body: &str) -> Result<GqlSchema, String> {
    let payload: Value =
        serde_json::from_str(body).map_err(|_| "GraphQL 响应不是合法 JSON".to_string())?;
    let record = payload.as_object().ok_or_else(|| "响应中没有 data.__schema，请确认目标是一个 GraphQL 端点".to_string())?;
    if let Some(errors) = record.get("errors").and_then(Value::as_array)
        && !errors.is_empty()
    {
        let message = errors
            .first()
            .and_then(|first| first.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("introspection 失败");
        return Err(format!("GraphQL 错误：{message}"));
    }
    let schema = record
        .get("data")
        .and_then(|data| data.get("__schema"))
        .and_then(Value::as_object)
        .ok_or_else(|| "响应中没有 data.__schema，请确认目标是一个 GraphQL 端点".to_string())?;

    let query_type = schema
        .get("queryType")
        .and_then(|query| query.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("?")
        .to_string();
    let mutation_type = schema
        .get("mutationType")
        .and_then(|mutation| mutation.get("name"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let raw_types = schema.get("types").and_then(Value::as_array).cloned().unwrap_or_default();

    let mut types: Vec<GqlType> = raw_types
        .iter()
        .filter_map(|raw| {
            let type_record = raw.as_object()?;
            let fields_array = type_record.get("fields").and_then(Value::as_array);
            let fields: Vec<GqlField> = fields_array
                .map(|list| {
                    list.iter()
                        .filter_map(|raw_field| {
                            let field = raw_field.as_object()?;
                            let args = field
                                .get("args")
                                .and_then(Value::as_array)
                                .map(|list| {
                                    list.iter()
                                        .filter_map(|raw_arg| {
                                            let arg = raw_arg.as_object()?;
                                            Some(GqlArg {
                                                name: js_string(arg.get("name")),
                                                arg_type: type_name(arg.get("type")),
                                            })
                                        })
                                        .collect()
                                })
                                .unwrap_or_default();
                            Some(GqlField {
                                name: js_string(field.get("name")),
                                description: field
                                    .get("description")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_string(),
                                field_type: type_name(field.get("type")),
                                args,
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some(GqlType {
                name: js_string(type_record.get("name")),
                kind: js_string(type_record.get("kind")),
                description: type_record
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                fields,
            })
        })
        .filter(|item| !item.name.starts_with("__") && item.kind != "SCALAR" && !item.fields.is_empty())
        .collect();
    types.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.name.cmp(&b.name)));

    Ok(GqlSchema { query_type, mutation_type, types })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn introspection_query_is_the_standard_document() {
        assert!(INTROSPECTION_QUERY.starts_with("query IntrospectionQuery {\n  __schema {"));
        assert!(INTROSPECTION_QUERY.contains("queryType { name }"));
        assert!(INTROSPECTION_QUERY.contains("types {"));
    }

    #[test]
    fn parses_schema_outline_filters_builtins_and_formats_types() {
        let body = json!({
            "data": { "__schema": {
                "queryType": { "name": "Query" },
                "mutationType": { "name": "Mutation" },
                "types": [
                    { "name": "__Schema", "kind": "OBJECT", "fields": [{ "name": "types" }] },
                    { "name": "String", "kind": "SCALAR", "fields": null },
                    { "name": "User", "kind": "OBJECT", "description": "a user", "fields": [
                        { "name": "id", "description": "", "type": { "name": "ID", "kind": "SCALAR" }, "args": [] },
                        { "name": "posts", "description": "", "type": { "kind": "LIST", "ofType": { "kind": "NON_NULL", "ofType": { "name": "Post" } } }, "args": [{ "name": "first", "type": { "kind": "NON_NULL", "ofType": { "name": "Int" } } }] }
                    ] },
                    { "name": "Empty", "kind": "OBJECT", "fields": [] }
                ]
            } }
        }).to_string();
        let schema = parse_introspection(&body).unwrap();
        assert_eq!(schema.query_type, "Query");
        assert_eq!(schema.mutation_type.as_deref(), Some("Mutation"));
        assert_eq!(schema.types.len(), 1);
        let user = &schema.types[0];
        assert_eq!(user.name, "User");
        assert_eq!(user.fields[0].field_type, "ID");
        assert_eq!(user.fields[1].field_type, "[Post!]");
        assert_eq!(user.fields[1].args[0].name, "first");
        assert_eq!(user.fields[1].args[0].arg_type, "Int!");
    }

    #[test]
    fn reports_json_errors_and_missing_schema() {
        assert_eq!(parse_introspection("not json").unwrap_err(), "GraphQL 响应不是合法 JSON");
        assert_eq!(
            parse_introspection(r#"{"errors":[{"message":"boom"}]}"#).unwrap_err(),
            "GraphQL 错误：boom"
        );
        assert_eq!(
            parse_introspection(r#"{"errors":[{}]}"#).unwrap_err(),
            "GraphQL 错误：introspection 失败"
        );
        assert_eq!(
            parse_introspection(r#"{"data":{}}"#).unwrap_err(),
            "响应中没有 data.__schema，请确认目标是一个 GraphQL 端点"
        );
    }
}
