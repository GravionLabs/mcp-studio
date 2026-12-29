//! The file a mock is shared as: its text, and the checks of a text that is imported.
//!
//! The text is pretty printed and holds no time and no id, so an unchanged mock gives the same
//! bytes. Secrets are masked as in an exported session. [`crate::mock`] reads and stores the mocks
//! and the files.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};

use crate::{
    db::{DbError, DbResult},
    mock::MockOptions,
    session_file::{mask_values, parse_file, refused},
};

const FORMAT: &str = "mcp-studio-mock";
const VERSION: u32 = 1;

/// What a file holds of a mock.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct MockFile {
    pub name: String,
    pub options: MockOptions,
    /// In the order they were recorded.
    pub responses: Vec<FileResponse>,
}

/// A request with its response, which is either a `result` or an `error`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FileResponse {
    pub method: String,
    pub params: Value,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub result: Option<Value>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub error: Option<Value>,
    pub duration_ms: i64,
}

/// Keeps a `null` in the file apart from a missing field.
fn present<'de, D: Deserializer<'de>>(value: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(value).map(Some)
}

/// The text of the file of a mock.
pub(crate) fn to_text(mock: MockFile) -> DbResult<String> {
    let invalid = |e: serde_json::Error| DbError::Invalid(e.to_string());
    let mut name = [Value::String(mock.name)];
    let mut responses = mock
        .responses
        .into_iter()
        .map(serde_json::to_value)
        .collect::<serde_json::Result<Vec<_>>>()
        .map_err(invalid)?;
    // A mock has no server whose secrets are known. Those were masked when it was recorded.
    mask_values(Vec::new(), &mut name);
    mask_values(Vec::new(), &mut responses);
    let [name] = name;
    serde_json::to_string_pretty(&json!({
        "format": FORMAT,
        "version": VERSION,
        "name": name,
        "options": mock.options,
        "responses": responses,
    }))
    .map_err(invalid)
}

/// Reads and checks the content of a file. Every refusal names its reason.
pub(crate) fn from_text(bytes: &[u8]) -> DbResult<MockFile> {
    let value = parse_file(bytes, FORMAT, VERSION)?;
    let mock: MockFile = serde_json::from_value(value)
        .map_err(|e| refused(format!("the file is not a complete mock: {e}")))?;
    if mock.responses.is_empty() {
        return Err(refused(
            "the file holds no response, so there is nothing to serve",
        ));
    }
    for (number, response) in (1..).zip(&mock.responses) {
        if response.result.is_some() == response.error.is_some() {
            return Err(refused(format!(
                "the file is not a complete mock: response {number} needs either a result or an error"
            )));
        }
        if response.duration_ms < 0 {
            return Err(refused(format!(
                "response {number} has a negative duration"
            )));
        }
    }
    Ok(mock)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::Unmatched;

    fn response(method: &str, params: Value, result: Value) -> FileResponse {
        FileResponse {
            method: method.into(),
            params,
            result: Some(result),
            error: None,
            duration_ms: 5,
        }
    }

    fn mock(responses: Vec<FileResponse>) -> MockFile {
        MockFile {
            name: "Shop".into(),
            options: MockOptions {
                unmatched: Unmatched::FirstResponse,
                latency: true,
            },
            responses,
        }
    }

    /// The text of version 1. Files of users have this form, so a change of it needs a new version.
    const TEXT: &str = r#"{
  "format": "mcp-studio-mock",
  "version": 1,
  "name": "Shop",
  "options": {
    "unmatched": "firstResponse",
    "latency": true
  },
  "responses": [
    {
      "method": "tools/list",
      "params": {},
      "result": {
        "z": 1,
        "a": "ä"
      },
      "durationMs": 5
    },
    {
      "method": "tools/call",
      "params": {
        "name": "broken"
      },
      "error": {
        "code": -32000,
        "message": "boom"
      },
      "durationMs": 1200
    }
  ]
}"#;

    fn shop() -> MockFile {
        mock(vec![
            response("tools/list", json!({}), json!({"z": 1, "a": "ä"})),
            FileResponse {
                method: "tools/call".into(),
                params: json!({"name": "broken"}),
                result: None,
                error: Some(json!({"code": -32000, "message": "boom"})),
                duration_ms: 1200,
            },
        ])
    }

    #[test]
    fn a_mock_has_the_same_pretty_text_every_time() {
        assert_eq!(to_text(shop()).unwrap(), TEXT);
        assert_eq!(to_text(shop()).unwrap(), TEXT);
    }

    #[test]
    fn the_text_of_a_mock_reads_back_as_the_same_mock() {
        assert_eq!(from_text(TEXT.as_bytes()).unwrap(), shop());

        // `null` is a result, and numbers keep every digit.
        let numbers = json!([
            0.1,
            1e-7,
            5e-324,
            122.416_294_033_786_58,
            u64::MAX,
            i64::MIN
        ]);
        let unusual = mock(vec![
            response("a", json!([]), Value::Null),
            response("b", json!({"n": numbers}), numbers),
        ]);
        let text = to_text(unusual.clone()).unwrap();
        assert_eq!(from_text(text.as_bytes()).unwrap(), unusual);
    }

    #[test]
    fn secrets_are_masked_in_requests_responses_and_the_name() {
        let mut secret = mock(vec![
            response(
                "tools/call",
                json!({"name": "login", "arguments": {
                    "password": "secret-1", "user": "kept-1",
                    "headers": {"Authorization": "Basic secret-2", "Cookie": "id=secret-3"},
                }}),
                json!({"content": [
                    {"type": "text", "text": "Authorization: Bearer secret-4\nkept-2"},
                    {"type": "text", "text": "{\"apiKey\": \"secret-5\", \"b\": \"kept-3\"}"},
                    {"type": "text", "text": "use Bearer secret-6 here"},
                ], "headers": [["X-API-Key", "secret-7"]]}),
            ),
            FileResponse {
                result: None,
                error: Some(json!({"code": 1, "message": "no", "data": {"token": "secret-8"}})),
                ..response("tools/call", json!({"name": "kept-4"}), Value::Null)
            },
        ]);
        secret.name = "Bearer secret-9".into();

        let text = to_text(secret).unwrap();

        assert!(!text.contains("secret-"), "{text}");
        for kept in ["kept-1", "kept-2", "kept-3", "kept-4", "X-API-Key", "login"] {
            assert!(text.contains(kept), "{kept}: {text}");
        }
        // What is masked already stays as it is.
        let again = from_text(text.as_bytes()).unwrap();
        assert_eq!(to_text(again).unwrap(), text);
    }

    #[test]
    fn a_text_that_is_no_mock_is_refused_with_the_reason() {
        let with = |pointer: &str, value: Value| {
            let mut file: Value = serde_json::from_str(TEXT).unwrap();
            *file.pointer_mut(pointer).unwrap() = value;
            file.to_string()
        };
        let without = |parent: &str, field: &str| {
            let mut file: Value = serde_json::from_str(TEXT).unwrap();
            let parent = file.pointer_mut(parent).unwrap().as_object_mut().unwrap();
            parent.remove(field).unwrap();
            file.to_string()
        };
        for (text, reason) in [
            (
                with("/format", json!("mcp-studio-session")),
                "another format",
            ),
            (without("", "format"), "another format"),
            ("[]".into(), "another format"),
            (with("/version", json!(2)), "newer version 2"),
            (with("/version", json!(0)), "does not name the version"),
            (without("", "version"), "does not name the version"),
            (String::new(), "not valid JSON"),
            (TEXT[..TEXT.len() - 1].into(), "not valid JSON"),
            (without("", "name"), "missing field `name`"),
            (without("", "options"), "missing field `options`"),
            (without("", "responses"), "missing field `responses`"),
            (
                without("/options", "unmatched"),
                "missing field `unmatched`",
            ),
            (without("/options", "latency"), "missing field `latency`"),
            (without("/responses/1", "method"), "missing field `method`"),
            (without("/responses/1", "params"), "missing field `params`"),
            (
                without("/responses/1", "durationMs"),
                "missing field `durationMs`",
            ),
            (
                without("/responses/1", "error"),
                "response 2 needs either a result or an error",
            ),
            (
                with(
                    "/responses/0",
                    json!({"method": "a", "params": {}, "result": 1, "error": 1, "durationMs": 1}),
                ),
                "response 1 needs either a result or an error",
            ),
            (
                with("/options/unmatched", json!("other")),
                "unknown variant",
            ),
            (
                with("/responses/1/durationMs", json!(-1)),
                "negative duration",
            ),
            (with("/responses", json!([])), "holds no response"),
        ] {
            let error = from_text(text.as_bytes()).unwrap_err().to_string();
            assert!(error.contains("not imported: "), "{error}");
            assert!(error.contains(reason), "{text}: {error}");
        }
    }
}
