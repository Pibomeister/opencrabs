//! Self-Healing Module
//!
//! Provides automatic error recovery for failed tool executions and LLM calls.
//! After a failure, analyzes the error and attempts modified approaches.
//!
//! ## Features
//!
//! - **Error Analysis**: Classify errors by type (timeout, connection, selector, etc.)
//! - **Retry Strategies**: Apply different strategies based on error type
//! - **Tool Healing**: Try different selectors, add waits, simplify commands
//! - **LLM Healing**: Simplify prompts, extend timeouts, reduce context
//! - **Logging**: Track all self-healing attempts for debugging

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;
use tracing::{debug, error, info, warn};

/// Classification of errors for healing strategy selection
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ErrorCategory {
    /// Timeout errors (execution took too long)
    Timeout,
    /// Connection/network errors
    Connection,
    /// Rate limiting (too many requests)
    RateLimit,
    /// Selector not found (Playwright/UI automation)
    SelectorNotFound,
    /// Authentication/authorization errors
    Authentication,
    /// Resource not found (404)
    NotFound,
    /// Invalid input or parameters
    InvalidInput,
    /// Permission denied
    PermissionDenied,
    /// Server errors (5xx)
    ServerError,
    /// Unknown or other errors
    Unknown,
}

impl ErrorCategory {
    /// Classify an error string/message into an error category
    pub fn classify(error_message: &str) -> Self {
        let msg_lower = error_message.to_lowercase();

        // Check for timeout
        if msg_lower.contains("timeout")
            || msg_lower.contains("timed out")
            || msg_lower.contains("took too long")
            || msg_lower.contains("deadline exceeded")
        {
            return ErrorCategory::Timeout;
        }

        // Check for connection errors
        if msg_lower.contains("connection")
            || msg_lower.contains("network")
            || msg_lower.contains("dns")
            || msg_lower.contains("refused")
            || msg_lower.contains("reset")
            || msg_lower.contains("unreachable")
        {
            return ErrorCategory::Connection;
        }

        // Check for rate limiting
        if msg_lower.contains("rate limit")
            || msg_lower.contains("too many requests")
            || msg_lower.contains("429")
            || msg_lower.contains("throttle")
        {
            return ErrorCategory::RateLimit;
        }

        // Check for selector not found
        if msg_lower.contains("selector")
            || msg_lower.contains("element not found")
            || msg_lower.contains("no such element")
            || msg_lower.contains("not visible")
            || msg_lower.contains("click intercepted")
        {
            return ErrorCategory::SelectorNotFound;
        }

        // Check for authentication errors
        if msg_lower.contains("auth")
            || msg_lower.contains("unauthorized")
            || msg_lower.contains("invalid api key")
            || msg_lower.contains("forbidden")
            || msg_lower.contains("401")
            || msg_lower.contains("403")
        {
            return ErrorCategory::Authentication;
        }

        // Check for not found
        if msg_lower.contains("not found")
            || msg_lower.contains("404")
            || msg_lower.contains("does not exist")
            || msg_lower.contains("no such file")
        {
            return ErrorCategory::NotFound;
        }

        // Check for permission denied
        if msg_lower.contains("permission")
            || msg_lower.contains("denied")
            || msg_lower.contains("access denied")
            || msg_lower.contains("eacces")
        {
            return ErrorCategory::PermissionDenied;
        }

        // Check for server errors
        if msg_lower.contains("500")
            || msg_lower.contains("502")
            || msg_lower.contains("503")
            || msg_lower.contains("504")
            || msg_lower.contains("internal server")
        {
            return ErrorCategory::ServerError;
        }

        // Check for invalid input
        if msg_lower.contains("invalid")
            || msg_lower.contains("malformed")
            || msg_lower.contains("parse error")
            || msg_lower.contains("400")
        {
            return ErrorCategory::InvalidInput;
        }

        ErrorCategory::Unknown
    }

    /// Check if this error category is retryable
    pub fn is_retryable(&self) -> bool {
        matches!(
            self,
            ErrorCategory::Timeout
                | ErrorCategory::Connection
                | ErrorCategory::RateLimit
                | ErrorCategory::ServerError
        )
    }
}

/// Self-healing strategy for tool execution
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ToolHealingStrategy {
    /// Retry with extended timeout
    ExtendTimeout {
        original_timeout: u64,
        new_timeout: u64,
    },
    /// Retry with exponential backoff
    RetryWithBackoff {
        attempt: u32,
        max_attempts: u32,
        delay_ms: u64,
    },
    /// Try alternative selector (for UI automation)
    AlternativeSelector {
        original_selector: String,
        alternative_selectors: Vec<String>,
        current_index: usize,
    },
    /// Add wait before retry
    AddWait {
        wait_duration_ms: u64,
        reason: String,
    },
    /// Simplify the command
    SimplifyCommand {
        original_command: String,
        simplified_command: String,
    },
    /// Add error handling or fallback
    AddFallback { fallback_value: String },
    /// Skip the failing step
    SkipStep { reason: String },
    /// No healing possible
    NoHealing { reason: String },
}

/// Self-healing strategy for LLM calls
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum LlmHealingStrategy {
    /// Retry with extended timeout
    ExtendTimeout {
        original_timeout_secs: u64,
        new_timeout_secs: u64,
    },
    /// Retry with exponential backoff
    RetryWithBackoff {
        attempt: u32,
        max_attempts: u32,
        delay_ms: u64,
    },
    /// Simplify the prompt (reduce complexity)
    SimplifyPrompt {
        original_length: usize,
        reason: String,
    },
    /// Reduce context size
    ReduceContext {
        removed_messages: usize,
        reason: String,
    },
    /// Use a faster model
    UseFasterModel {
        original_model: String,
        fallback_model: String,
    },
    /// Disable streaming
    DisableStreaming,
    /// No healing possible
    NoHealing { reason: String },
}

/// Record of a self-healing attempt
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealingAttempt {
    /// Timestamp of the attempt (ISO 8601)
    pub timestamp: String,
    /// Original error message
    pub original_error: String,
    /// Error category
    pub error_category: ErrorCategory,
    /// Strategy applied
    pub strategy: String,
    /// Whether healing was successful
    pub success: bool,
    /// Error message after healing attempt (if failed)
    pub error_after_attempt: Option<String>,
    /// Additional metadata
    pub metadata: HashMap<String, String>,
}

impl HealingAttempt {
    pub fn new(original_error: String, error_category: ErrorCategory, strategy: &str) -> Self {
        Self {
            timestamp: chrono::Utc::now().to_rfc3339(),
            original_error,
            error_category,
            strategy: strategy.to_string(),
            success: false,
            error_after_attempt: None,
            metadata: HashMap::new(),
        }
    }

    pub fn with_metadata(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.metadata.insert(key.into(), value.into());
        self
    }

    pub fn mark_success(mut self) -> Self {
        self.success = true;
        self
    }

    pub fn mark_failed(mut self, error_after: impl Into<String>) -> Self {
        self.success = false;
        self.error_after_attempt = Some(error_after.into());
        self
    }
}

/// Self-healer for tool and LLM execution errors
#[derive(Debug, Clone)]
pub struct SelfHealer {
    /// Maximum number of healing attempts
    pub max_attempts: u32,
    /// Default timeout extension multiplier
    pub timeout_multiplier: f64,
    /// Default wait time before retry (ms)
    pub default_wait_ms: u64,
    /// Alternative selectors to try for UI automation
    pub alternative_selectors: Vec<String>,
    /// Fallback models for LLM calls
    pub fallback_models: Vec<String>,
    /// Log of healing attempts
    healing_log: Vec<HealingAttempt>,
}

impl Default for SelfHealer {
    fn default() -> Self {
        Self {
            max_attempts: 3,
            timeout_multiplier: 2.0,
            default_wait_ms: 1000,
            alternative_selectors: vec![
                // Common CSS selector alternatives
                "[data-testid]".to_string(),
                "[data-test]".to_string(),
                "[id]".to_string(),
                "[class]".to_string(),
                "button".to_string(),
                "a".to_string(),
                "input".to_string(),
            ],
            fallback_models: vec![],
            healing_log: Vec::new(),
        }
    }
}

impl SelfHealer {
    /// Create a new self-healer with custom config
    pub fn new(max_attempts: u32, timeout_multiplier: f64) -> Self {
        Self {
            max_attempts,
            timeout_multiplier,
            default_wait_ms: 1000,
            alternative_selectors: vec![],
            fallback_models: vec![],
            healing_log: Vec::new(),
        }
    }

    /// Analyze an error and determine the appropriate healing strategy for tools
    pub fn analyze_tool_error(&self, error: &str, context: &HealingContext) -> ToolHealingStrategy {
        let category = ErrorCategory::classify(error);

        info!(
            "Analyzing tool error: category={:?}, error={}",
            category, error
        );

        match category {
            ErrorCategory::Timeout => {
                let new_timeout = (context.timeout_secs as f64 * self.timeout_multiplier) as u64;
                ToolHealingStrategy::ExtendTimeout {
                    original_timeout: context.timeout_secs,
                    new_timeout,
                }
            }
            ErrorCategory::Connection | ErrorCategory::RateLimit | ErrorCategory::ServerError => {
                ToolHealingStrategy::RetryWithBackoff {
                    attempt: context.attempt,
                    max_attempts: self.max_attempts,
                    delay_ms: self.default_wait_ms * (2_u64.pow(context.attempt)),
                }
            }
            ErrorCategory::SelectorNotFound => {
                if let Some(selectors) = &context.alternative_selectors {
                    let current = context.selector_index.unwrap_or(0);
                    if current < selectors.len() {
                        return ToolHealingStrategy::AlternativeSelector {
                            original_selector: context.selector.clone().unwrap_or_default(),
                            alternative_selectors: selectors.clone(),
                            current_index: current,
                        };
                    }
                }
                // Fallback: add wait and retry
                ToolHealingStrategy::AddWait {
                    wait_duration_ms: 2000,
                    reason: "Selector not found, waiting for element".to_string(),
                }
            }
            ErrorCategory::PermissionDenied => ToolHealingStrategy::NoHealing {
                reason: "Permission errors require manual intervention".to_string(),
            },
            ErrorCategory::Authentication => ToolHealingStrategy::NoHealing {
                reason: "Authentication errors require manual intervention".to_string(),
            },
            _ => {
                // For unknown errors, try with backoff
                ToolHealingStrategy::RetryWithBackoff {
                    attempt: context.attempt,
                    max_attempts: self.max_attempts,
                    delay_ms: self.default_wait_ms,
                }
            }
        }
    }

    /// Analyze an error and determine the appropriate healing strategy for LLM calls
    pub fn analyze_llm_error(
        &self,
        error: &str,
        context: &LlmHealingContext,
    ) -> LlmHealingStrategy {
        let category = ErrorCategory::classify(error);

        info!(
            "Analyzing LLM error: category={:?}, error={}",
            category, error
        );

        match category {
            ErrorCategory::Timeout => {
                let new_timeout = (context.timeout_secs as f64 * self.timeout_multiplier) as u64;
                LlmHealingStrategy::ExtendTimeout {
                    original_timeout_secs: context.timeout_secs,
                    new_timeout_secs: new_timeout,
                }
            }
            ErrorCategory::Connection | ErrorCategory::RateLimit | ErrorCategory::ServerError => {
                LlmHealingStrategy::RetryWithBackoff {
                    attempt: context.attempt,
                    max_attempts: self.max_attempts,
                    delay_ms: self.default_wait_ms * (2_u64.pow(context.attempt)),
                }
            }
            ErrorCategory::NotFound => {
                // Context length exceeded - reduce context
                if error.to_lowercase().contains("context")
                    || error.to_lowercase().contains("token")
                {
                    LlmHealingStrategy::ReduceContext {
                        removed_messages: 5,
                        reason: "Context length exceeded".to_string(),
                    }
                } else {
                    LlmHealingStrategy::NoHealing {
                        reason: "Resource not found".to_string(),
                    }
                }
            }
            ErrorCategory::InvalidInput => {
                // Try simplifying the prompt
                LlmHealingStrategy::SimplifyPrompt {
                    original_length: context.prompt_length,
                    reason: "Invalid input - prompt may be malformed".to_string(),
                }
            }
            _ => LlmHealingStrategy::RetryWithBackoff {
                attempt: context.attempt,
                max_attempts: self.max_attempts,
                delay_ms: self.default_wait_ms,
            },
        }
    }

    /// Log a healing attempt
    pub fn log_attempt(&mut self, attempt: HealingAttempt) {
        debug!("Self-healing attempt logged: {:?}", attempt);
        self.healing_log.push(attempt);
    }

    /// Get healing log
    pub fn get_log(&self) -> &[HealingAttempt] {
        &self.healing_log
    }

    /// Clear healing log
    pub fn clear_log(&mut self) {
        self.healing_log.clear();
    }

    /// Apply a tool healing strategy and return modified execution parameters
    pub fn apply_tool_strategy(
        &self,
        strategy: &ToolHealingStrategy,
        original_input: &serde_json::Value,
    ) -> (serde_json::Value, Option<Duration>) {
        match strategy {
            ToolHealingStrategy::ExtendTimeout { new_timeout, .. } => {
                let mut input = original_input.clone();
                if let Some(obj) = input.as_object_mut() {
                    obj.insert("timeout_secs".to_string(), serde_json::json!(new_timeout));
                }
                (input, None)
            }
            ToolHealingStrategy::RetryWithBackoff { delay_ms, .. } => (
                original_input.clone(),
                Some(Duration::from_millis(*delay_ms)),
            ),
            ToolHealingStrategy::AlternativeSelector {
                alternative_selectors,
                current_index,
                ..
            } => {
                let mut input = original_input.clone();
                if let Some(obj) = input.as_object_mut() {
                    if let Some(selector) = alternative_selectors.get(*current_index) {
                        // Try the next alternative selector
                        obj.insert("selector".to_string(), serde_json::json!(selector));
                    }
                }
                (input, Some(Duration::from_millis(500))) // Brief wait for element
            }
            ToolHealingStrategy::AddWait {
                wait_duration_ms, ..
            } => (
                original_input.clone(),
                Some(Duration::from_millis(*wait_duration_ms)),
            ),
            ToolHealingStrategy::SimplifyCommand {
                simplified_command, ..
            } => {
                let mut input = original_input.clone();
                if let Some(obj) = input.as_object_mut() {
                    obj.insert("command".to_string(), serde_json::json!(simplified_command));
                }
                (input, None)
            }
            ToolHealingStrategy::SkipStep { .. } => {
                // Return empty input to signal skip
                (serde_json::Value::Null, None)
            }
            ToolHealingStrategy::NoHealing { .. } | ToolHealingStrategy::AddFallback { .. } => {
                (original_input.clone(), None)
            }
        }
    }

    /// Apply an LLM healing strategy and return modified request parameters
    pub fn apply_llm_strategy(
        &self,
        strategy: &LlmHealingStrategy,
        original_messages: &[serde_json::Value],
    ) -> (Vec<serde_json::Value>, Option<Duration>, Option<String>) {
        match strategy {
            LlmHealingStrategy::ExtendTimeout {
                new_timeout_secs, ..
            } => (
                original_messages.to_vec(),
                None,
                Some(new_timeout_secs.to_string()),
            ),
            LlmHealingStrategy::RetryWithBackoff { delay_ms, .. } => (
                original_messages.to_vec(),
                Some(Duration::from_millis(*delay_ms)),
                None,
            ),
            LlmHealingStrategy::SimplifyPrompt { reason, .. } => {
                warn!("Simplifying prompt due to: {}", reason);
                // For now, just return original - caller should implement simplification
                (original_messages.to_vec(), None, None)
            }
            LlmHealingStrategy::ReduceContext {
                removed_messages,
                reason,
            } => {
                warn!(
                    "Reducing context by {} messages due to: {}",
                    removed_messages, reason
                );
                let new_messages: Vec<_> = original_messages
                    .iter()
                    .skip(*removed_messages)
                    .cloned()
                    .collect();
                (new_messages, None, None)
            }
            LlmHealingStrategy::UseFasterModel { fallback_model, .. } => (
                original_messages.to_vec(),
                None,
                Some(fallback_model.clone()),
            ),
            LlmHealingStrategy::DisableStreaming => (
                original_messages.to_vec(),
                None,
                Some("streaming_disabled".to_string()),
            ),
            LlmHealingStrategy::NoHealing { reason } => {
                error!("No healing possible: {}", reason);
                (original_messages.to_vec(), None, None)
            }
        }
    }
}

/// Context information for tool healing decisions
#[derive(Debug, Clone)]
pub struct HealingContext {
    /// Current attempt number
    pub attempt: u32,
    /// Tool name
    pub tool_name: String,
    /// Original timeout in seconds
    pub timeout_secs: u64,
    /// Current selector (for UI automation)
    pub selector: Option<String>,
    /// Alternative selectors to try
    pub alternative_selectors: Option<Vec<String>>,
    /// Selector index for retry
    pub selector_index: Option<usize>,
    /// Original command (for bash tools)
    pub command: Option<String>,
}

impl HealingContext {
    pub fn new(attempt: u32, tool_name: &str, timeout_secs: u64) -> Self {
        Self {
            attempt,
            tool_name: tool_name.to_string(),
            timeout_secs,
            selector: None,
            alternative_selectors: None,
            selector_index: None,
            command: None,
        }
    }

    pub fn with_selector(mut self, selector: impl Into<String>) -> Self {
        self.selector = Some(selector.into());
        self
    }

    pub fn with_alternative_selectors(mut self, selectors: Vec<String>) -> Self {
        self.alternative_selectors = Some(selectors);
        self
    }

    pub fn with_command(mut self, command: impl Into<String>) -> Self {
        self.command = Some(command.into());
        self
    }
}

/// Context information for LLM healing decisions
#[derive(Debug, Clone)]
pub struct LlmHealingContext {
    /// Current attempt number
    pub attempt: u32,
    /// Model being used
    pub model: String,
    /// Timeout in seconds
    pub timeout_secs: u64,
    /// Prompt/message length
    pub prompt_length: usize,
    /// Whether streaming is enabled
    pub streaming: bool,
}

impl LlmHealingContext {
    pub fn new(attempt: u32, model: &str, timeout_secs: u64, prompt_length: usize) -> Self {
        Self {
            attempt,
            model: model.to_string(),
            timeout_secs,
            prompt_length,
            streaming: true,
        }
    }

    pub fn with_streaming(mut self, streaming: bool) -> Self {
        self.streaming = streaming;
        self
    }
}

/// Execute a tool with self-healing
pub async fn execute_with_healing<F, Fut>(
    healer: &mut SelfHealer,
    context: HealingContext,
    mut execute: F,
) -> Result<serde_json::Value, String>
where
    F: FnMut(serde_json::Value) -> Fut,
    Fut: std::future::Future<Output = Result<serde_json::Value, String>>,
{
    let mut attempt = 0;
    let max_attempts = healer.max_attempts;
    let mut last_error = String::new();
    let mut current_input = serde_json::Value::Null;

    while attempt < max_attempts {
        let attempt_context = HealingContext {
            attempt,
            ..context.clone()
        };

        // Analyze error if this isn't the first attempt
        if attempt > 0 {
            let strategy = healer.analyze_tool_error(&last_error, &attempt_context);

            info!(
                "Self-healing attempt {}: strategy={:?}",
                attempt + 1,
                strategy
            );

            // Apply strategy
            let (new_input, wait_time) = healer.apply_tool_strategy(&strategy, &current_input);
            current_input = new_input;

            // Wait if strategy requires it
            if let Some(delay) = wait_time {
                tokio::time::sleep(delay).await;
            }

            // Log the attempt
            let healing_attempt = HealingAttempt::new(
                last_error.clone(),
                ErrorCategory::classify(&last_error),
                &format!("{:?}", strategy),
            );
            healer.log_attempt(healing_attempt);
        }

        // Execute the tool
        match execute(current_input.clone()).await {
            Ok(result) => {
                // Success - mark last attempt as successful if there was a previous error
                if attempt > 0 {
                    if let Some(last_log) = healer.healing_log.last_mut() {
                        *last_log = last_log.clone().mark_success();
                    }
                }
                return Ok(result);
            }
            Err(e) => {
                last_error = e;
                attempt += 1;

                // If no healing possible, return error
                let strategy = healer.analyze_tool_error(&last_error, &attempt_context);
                if matches!(strategy, ToolHealingStrategy::NoHealing { .. }) {
                    return Err(last_error);
                }
            }
        }
    }

    Err(format!(
        "Max healing attempts ({}) exceeded. Last error: {}",
        max_attempts, last_error
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_error_classification() {
        assert_eq!(
            ErrorCategory::classify("Request timed out after 30s"),
            ErrorCategory::Timeout
        );
        assert_eq!(
            ErrorCategory::classify("Connection refused"),
            ErrorCategory::Connection
        );
        assert_eq!(
            ErrorCategory::classify("Rate limit exceeded"),
            ErrorCategory::RateLimit
        );
        assert_eq!(
            ErrorCategory::classify("Element not found: #button"),
            ErrorCategory::SelectorNotFound
        );
        assert_eq!(
            ErrorCategory::classify("Invalid API key"),
            ErrorCategory::Authentication
        );
        assert_eq!(
            ErrorCategory::classify("404 Not Found"),
            ErrorCategory::NotFound
        );
        assert_eq!(
            ErrorCategory::classify("Permission denied"),
            ErrorCategory::PermissionDenied
        );
        assert_eq!(
            ErrorCategory::classify("500 Internal Server Error"),
            ErrorCategory::ServerError
        );
    }

    #[test]
    fn test_error_retryable() {
        assert!(ErrorCategory::Timeout.is_retryable());
        assert!(ErrorCategory::Connection.is_retryable());
        assert!(ErrorCategory::RateLimit.is_retryable());
        assert!(ErrorCategory::ServerError.is_retryable());

        assert!(!ErrorCategory::SelectorNotFound.is_retryable());
        assert!(!ErrorCategory::Authentication.is_retryable());
        assert!(!ErrorCategory::PermissionDenied.is_retryable());
    }

    #[test]
    fn test_healer_config() {
        let healer = SelfHealer::new(5, 3.0);
        assert_eq!(healer.max_attempts, 5);
        assert_eq!(healer.timeout_multiplier, 3.0);
    }

    #[test]
    fn test_healing_context() {
        let ctx = HealingContext::new(1, "bash", 30)
            .with_selector("#submit-button")
            .with_command("ls -la");

        assert_eq!(ctx.attempt, 1);
        assert_eq!(ctx.tool_name, "bash");
        assert_eq!(ctx.timeout_secs, 30);
        assert_eq!(ctx.selector, Some("#submit-button".to_string()));
        assert_eq!(ctx.command, Some("ls -la".to_string()));
    }

    #[test]
    fn test_llm_healing_context() {
        let ctx = LlmHealingContext::new(0, "claude-3-sonnet", 60, 5000).with_streaming(false);

        assert_eq!(ctx.attempt, 0);
        assert_eq!(ctx.model, "claude-3-sonnet");
        assert_eq!(ctx.timeout_secs, 60);
        assert_eq!(ctx.prompt_length, 5000);
        assert!(!ctx.streaming);
    }

    #[test]
    fn test_apply_tool_strategy_timeout() {
        let healer = SelfHealer::default();
        let strategy = ToolHealingStrategy::ExtendTimeout {
            original_timeout: 30,
            new_timeout: 60,
        };

        let input = serde_json::json!({
            "command": "ls",
            "timeout_secs": 30
        });

        let (new_input, wait) = healer.apply_tool_strategy(&strategy, &input);
        assert_eq!(new_input["timeout_secs"], 60);
        assert!(wait.is_none());
    }

    #[test]
    fn test_apply_tool_strategy_backoff() {
        let healer = SelfHealer::default();
        let strategy = ToolHealingStrategy::RetryWithBackoff {
            attempt: 1,
            max_attempts: 3,
            delay_ms: 1000,
        };

        let input = serde_json::json!({"command": "ls"});
        let (_, wait) = healer.apply_tool_strategy(&strategy, &input);

        assert!(wait.is_some());
        assert_eq!(wait.unwrap().as_millis(), 1000);
    }

    #[test]
    fn test_healing_log() {
        let mut healer = SelfHealer::default();

        let attempt = HealingAttempt::new(
            "Connection refused".to_string(),
            ErrorCategory::Connection,
            "RetryWithBackoff",
        );

        healer.log_attempt(attempt);
        assert_eq!(healer.get_log().len(), 1);

        healer.clear_log();
        assert!(healer.get_log().is_empty());
    }
}
