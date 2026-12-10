//! Classify provider outcomes only at protocol sites that report model work.
use regex::Regex;
use serde_json::Value;
use std::{io, sync::LazyLock};

pub(super) fn harness(value: &Value, fallback: &str) -> io::Error {
    io::Error::other(
        value
            .as_str()
            .unwrap_or(fallback)
            .chars()
            .take(2048)
            .collect::<String>(),
    )
}

pub(super) fn codex(error: &Value, model: Option<&str>, fallback: &str) -> io::Error {
    let info = &error["codexErrorInfo"];
    let code = info
        .as_str()
        .or_else(|| info.as_object()?.keys().next().map(String::as_str));
    let status = code
        .and_then(|code| info[code]["httpStatusCode"].as_u64())
        .map(|status| status.to_string());
    let class = match code {
        Some("contextWindowExceeded") => Some("context_overflow"),
        Some("usageLimitExceeded") => Some("usage_limit"),
        Some("unauthorized") => Some("credentials"),
        Some("badRequest") => Some("validation_error"),
        Some(
            "httpConnectionFailed"
            | "responseStreamConnectionFailed"
            | "responseStreamDisconnected"
            | "responseTooManyFailedAttempts",
        ) => Some("transport_error"),
        // Sandbox, rollback, overloaded turn queues, and other local errors
        // do not become provider errors just because they contain a status.
        Some(_) => return harness(&error["message"], fallback),
        None => None,
    };
    describe(
        error["message"].as_str().unwrap_or_default(),
        model,
        class,
        status.as_deref(),
    )
    .unwrap_or_else(|| harness(&error["message"], fallback))
}

pub(super) fn acp_prompt(reply: &Value, model: Option<&str>) -> crate::EngineResult<Value> {
    let failure = &reply["error"]["data"]["providerFailure"];
    if let Some(
        class @ ("provider_error" | "permission_error" | "usage_limit" | "validation_error"
        | "transport_error"),
    ) = failure["class"].as_str()
        && let Some(error) = describe(
            reply["error"]["message"].as_str().unwrap_or_default(),
            model,
            Some(class),
            failure["code"].as_str(),
        )
    {
        return Err(error.into());
    }
    crate::process::result(reply)
}

pub(super) fn claude_result(value: &Value, model: Option<&str>) -> io::Error {
    crate::claude_login::terminal_error(value)
        .or_else(|| describe(value.as_str()?, model, None, None))
        .unwrap_or_else(|| harness(value, "Claude Code did not complete the turn."))
}

pub(super) fn pi_message(message: &Value, model: Option<&str>) -> io::Error {
    if message["stopReason"] == "aborted" {
        return io::Error::other(
            "The harness interrupted this turn. Continue to pick up where it stopped.",
        );
    }
    let text = message["errorMessage"].as_str().unwrap_or_default();
    describe(text, model, Some("provider_error"), None)
        .unwrap_or_else(|| io::Error::other("Pi did not complete the turn."))
}

fn status(message: &str) -> Option<u16> {
    static PATTERNS: LazyLock<[Regex; 4]> = LazyLock::new(|| {
        [
        r"(?i)^\s*(?:[a-z][\w ]{0,40}(?:failed|error):\s*)?(?:HTTP(?:/[\d.]+)?\s+)?(4\d\d|5\d\d)\b",
        r"(?i)\bAPI error \((4\d\d|5\d\d)\)",
        r"(?i)\b(4\d\d|5\d\d) status code\b",
        r#""(?:code|status|statusCode)"\s*:\s*"?(4\d\d|5\d\d)\b"#,
    ].map(|pattern| Regex::new(pattern).expect("compiled provider HTTP status pattern"))
    });
    PATTERNS
        .iter()
        .find_map(|pattern| pattern.captures(message)?.get(1)?.as_str().parse().ok())
}

fn describe(
    message: &str,
    model: Option<&str>,
    class: Option<&str>,
    code: Option<&str>,
) -> Option<io::Error> {
    static OVERFLOW: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"(?i)prompt (?:is )?too long|prompt exceeds max length|request_too_large|input is too long for requested model|",
        r"exceeds (?:the )?context window|exceeds (?:the )?(?:model'?s )?maximum context length|context window exceed|",
        r"input token count.*exceeds the maximum|maximum (?:prompt|context) length is \d+|reduce the length of the messages|",
        r"exceeds (?:the )?maximum allowed input length|longer than the model'?s context length|exceeds the available context size|",
        r"greater than the context length|exceeded model token limit|maximum context length|context[_ ]length[_ ]exceeded|",
        r"too many tokens|token limit exceeded|^(?:[\w -]+ API error \(413\):|413(?:\s|:|$))",
    )).expect("compiled context overflow pattern")
    });
    static NOT_OVERFLOW: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)rate limit|too many requests|^(?:Throttling error|Service unavailable):")
            .expect("compiled rate-limit exception")
    });
    static BILLING: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)credit balance|insufficient[_ ](?:credit|balance|funds|quota)|billing hard limit|payment required").expect("compiled billing pattern")
    });
    static MODEL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)model[_ ]not[_ ]found|model\b.{0,120}\b(?:does not exist|not found|not available)").expect("compiled model error pattern")
    });
    static RATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)rate[_ -]?limit|too many requests|quota")
            .expect("compiled rate-limit pattern")
    });
    static IMAGE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\bimages?\b|image_url|vision|multimodal")
            .expect("compiled image input pattern")
    });
    static TRANSPORT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)overloaded|unavailable|timed? ?out|ECONNRESET|ECONNREFUSED|ETIMEDOUT|ENOTFOUND|fetch failed|network|socket hang up|stream (?:ended|closed)").expect("compiled provider transport pattern")
    });

    let status = code.and_then(status).or_else(|| status(message));
    let at = status.map(|n| format!(" (HTTP {n})")).unwrap_or_default();
    let model = model
        .map(|m| format!("the model \"{m}\""))
        .unwrap_or_else(|| "this model".into());
    let text = if class == Some("context_overflow")
        || code == Some("contextWindowExceeded")
        || (!NOT_OVERFLOW.is_match(message) && OVERFLOW.is_match(message))
    {
        "The conversation is too long for this model's context window. Start a new Chat with a short summary of the work, or choose a model with a larger context window.".into()
    } else if status == Some(402) || BILLING.is_match(message) {
        format!(
            "The model provider reported a credit or billing limit{at}. Check its available credit or reduce the maximum response length before trying again."
        )
    } else if status == Some(401) || class == Some("credentials") {
        "The model provider rejected the harness’s sign-in (HTTP 401). Check the AI agent app in Settings → AI Providers, then try again.".into()
    } else if status == Some(404) || MODEL.is_match(message) {
        format!(
            "The model provider says {model} does not exist or this account cannot use it{at}. Choose another model in Settings → AI Models, or give the step its own model; trying again with the same model will fail the same way."
        )
    } else if status == Some(403) || class == Some("permission_error") {
        format!(
            "The model provider refused this request for this account{at}; the account or key may not have access to {model}. Choose another model, or check the account's access with the provider."
        )
    } else if status == Some(429) || class == Some("usage_limit") || RATE.is_match(message) {
        format!(
            "The model provider is limiting requests for this account or its usage quota is used up{at}. Wait before trying again, or choose a model from another provider."
        )
    } else if matches!(status, Some(400 | 413 | 415 | 422)) && IMAGE.is_match(message) {
        format!(
            "The model provider rejected an image in this request for {model}{at}. If the work needs to look at pictures, choose a model that accepts images (`{} automations models` and Settings → AI Models say which do); otherwise leave images out.",
            amplefile_core::identity::CLI_COMMAND
        )
    } else if class == Some("validation_error") || matches!(status, Some(400..=407 | 409..=499)) {
        format!(
            "The model provider rejected the request as invalid{at} for {model}. Sending the same request again will fail the same way; a different model, or a shorter or simpler request, may succeed."
        )
    } else if class == Some("transport_error")
        || matches!(status, Some(408 | 500..=599))
        || (class.is_some() && TRANSPORT.is_match(message))
    {
        format!(
            "The model provider failed or could not be reached{at}. This is usually temporary: try again later, or choose a model from another provider."
        )
    } else if class.is_some() {
        format!(
            "The model provider returned an error AmpleFile does not recognize{at}. Trying again may work; if it fails the same way, choose another model."
        )
    } else {
        return None;
    };
    Some(io::Error::other(text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn model_failures_follow_released_error_shapes_without_exposing_the_body() {
        // Provider message cases from linux-0.4.1 tests/turn-failure-visibility.test.ts.
        let cases = [
            (
                "402 {\"error\":{\"message\":\"needs credits\"}}",
                "credit or billing limit (HTTP 402)",
            ),
            (
                "400 {\"error\":{\"type\":\"invalid_request_error\",\"message\":\"Your credit balance is too low to access the API.\"}}",
                "credit or billing limit (HTTP 400)",
            ),
            (
                "Summarization failed: 401 Incorrect API key provided",
                "rejected the harness’s sign-in (HTTP 401)",
            ),
            (
                "404: {\"message\":\"The model `x` does not exist or you do not have access to it.\",\"code\":\"model_not_found\"}",
                "says the model \"probe-model\" does not exist",
            ),
            (
                "403 status code (no body)",
                "refused this request for this account (HTTP 403)",
            ),
            (
                "429 {\"error\":{\"message\":\"Rate limit reached\"}}",
                "usage quota is used up (HTTP 429)",
            ),
            (
                "400 {\"error\":{\"message\":\"Image input is not supported for this model\"}}",
                "rejected an image in this request for the model \"probe-model\"",
            ),
            (
                "400 {\"error\":{\"message\":\"Unrecognized request argument\"}}",
                "rejected the request as invalid (HTTP 400)",
            ),
            (
                "503 {\"error\":{\"message\":\"overloaded\"}}",
                "failed or could not be reached (HTTP 503)",
            ),
            (
                "Anthropic API error (400): prompt is too long: 250000 tokens > 200000 maximum",
                "conversation is too long for this model's context window",
            ),
        ];
        for (body, expected) in cases {
            let message = format!("{body} acct_private_123");
            let failure = describe(&message, Some("probe-model"), Some("provider_error"), None)
                .unwrap()
                .to_string();
            assert!(failure.contains(expected), "{body}: {failure}");
            assert!(!failure.contains("acct_private_123"));
        }
        let failure = acp_prompt(
            &json!({
                "error": {
                    "code": -32603,
                    "message": "Denied",
                    "data": {
                        "providerFailure": {
                            "class": "usage_limit"
                        }
                    }
                }
            }),
            None,
        )
        .unwrap_err();
        assert!(failure.to_string().contains("limiting requests"));
        let failure = codex(
            &json!({
                "message": "Connection lost",
                "codexErrorInfo": {
                    "responseStreamDisconnected": {
                        "httpStatusCode": 503
                    }
                }
            }),
            None,
            "Codex failed",
        );
        assert!(
            failure
                .to_string()
                .contains("could not be reached (HTTP 503)")
        );
    }

    #[test]
    fn protocol_and_local_errors_keep_their_own_diagnostic() {
        for (code, message) in [
            (-32602, "Invalid params: {\"statusCode\":401}"),
            (-32603, "Session restore failed: 503 database unavailable"),
            (-32601, "404 status code: no ACP route"),
        ] {
            let reply = json!({"id":1,"error":{"code":code,"message":message}});
            assert_eq!(
                crate::process::result(&reply).unwrap_err().to_string(),
                message
            );
            assert_eq!(acp_prompt(&reply, None).unwrap_err().to_string(), message);
        }
        let message = "Thread rollback failed: 500 journal unavailable";
        assert_eq!(
            codex(
                &json!({"message":message,"codexErrorInfo":"threadRollbackFailed"}),
                None,
                "Codex failed"
            )
            .to_string(),
            message
        );
    }
}
