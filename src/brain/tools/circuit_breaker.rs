//! Circuit Breaker for Tool Execution
//!
//! Prevents repeated tool failures from blocking the agent by tracking
//! failure counts and temporarily disabling failing tools.

use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;
use tokio::time::{Duration, Instant};

/// Circuit breaker states
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CircuitState {
    /// Circuit is closed - normal operation
    Closed,
    /// Circuit is open - tool is temporarily disabled
    Open,
    /// Circuit is half-open - testing if tool recovered
    HalfOpen,
}

/// Circuit breaker configuration
#[derive(Debug, Clone)]
pub struct CircuitBreakerConfig {
    /// Number of failures before opening the circuit
    pub failure_threshold: u32,
    /// Number of successes needed to close the circuit after half-open
    pub success_threshold: u32,
    /// Duration to wait before trying again after opening
    pub reset_timeout_secs: u64,
    /// Maximum time a tool can run before being considered hung
    pub max_execution_secs: u64,
}

impl Default for CircuitBreakerConfig {
    fn default() -> Self {
        Self {
            failure_threshold: 3,
            success_threshold: 2,
            reset_timeout_secs: 30,
            max_execution_secs: 300, // 5 minutes max
        }
    }
}

/// Circuit breaker state for a single tool
#[derive(Debug)]
pub struct ToolCircuitBreaker {
    /// Current state
    pub state: CircuitState,
    /// Number of consecutive failures
    failure_count: u32,
    /// Number of consecutive successes (in half-open state)
    success_count: u32,
    /// Time when circuit was opened
    opened_at: Option<Instant>,
    /// Last execution start time (for timeout detection)
    last_execution_start: Option<Instant>,
}

impl ToolCircuitBreaker {
    pub fn new() -> Self {
        Self {
            state: CircuitState::Closed,
            failure_count: 0,
            success_count: 0,
            opened_at: None,
            last_execution_start: None,
        }
    }

    /// Check if tool execution is allowed
    pub fn can_execute(&self, config: &CircuitBreakerConfig) -> bool {
        match self.state {
            CircuitState::Closed => true,
            CircuitState::Open => {
                // Check if enough time has passed to try again
                if let Some(opened_at) = self.opened_at {
                    opened_at.elapsed() > Duration::from_secs(config.reset_timeout_secs)
                } else {
                    true // No opened_at means close it
                }
            }
            CircuitState::HalfOpen => true,
        }
    }

    /// Record a successful execution
    pub fn record_success(&mut self, config: &CircuitBreakerConfig) {
        self.last_execution_start = None;

        match self.state {
            CircuitState::Closed => {
                // Reset failure count on success
                self.failure_count = 0;
            }
            CircuitState::HalfOpen => {
                self.success_count += 1;
                if self.success_count >= config.success_threshold {
                    // Recovery successful - close the circuit
                    self.state = CircuitState::Closed;
                    self.failure_count = 0;
                    self.success_count = 0;
                    tracing::info!("Circuit breaker CLOSED - tool recovered");
                }
            }
            CircuitState::Open => {
                // Unexpected success in open state - move to half-open
                self.state = CircuitState::HalfOpen;
                self.success_count = 1;
            }
        }
    }

    /// Record a failed execution
    pub fn record_failure(&mut self, config: &CircuitBreakerConfig) {
        self.last_execution_start = None;

        match self.state {
            CircuitState::Closed => {
                self.failure_count += 1;
                if self.failure_count >= config.failure_threshold {
                    // Open the circuit
                    self.state = CircuitState::Open;
                    self.opened_at = Some(Instant::now());
                    tracing::warn!(
                        "Circuit breaker OPENED - tool '{}' failed {} times",
                        config.failure_threshold,
                        self.failure_count
                    );
                }
            }
            CircuitState::HalfOpen => {
                // Any failure in half-open means go back to open
                self.state = CircuitState::Open;
                self.opened_at = Some(Instant::now());
                self.success_count = 0;
                tracing::warn!("Circuit breaker re-OPENED - tool failed during recovery");
            }
            CircuitState::Open => {
                // Already open, just update timestamp
                self.opened_at = Some(Instant::now());
            }
        }
    }

    /// Record that execution started (for timeout tracking)
    pub fn execution_started(&mut self) {
        self.last_execution_start = Some(Instant::now());
    }

    /// Check if current execution is timing out
    pub fn is_timed_out(&self, config: &CircuitBreakerConfig) -> bool {
        if let Some(start) = self.last_execution_start {
            start.elapsed() > Duration::from_secs(config.max_execution_secs)
        } else {
            false
        }
    }

    /// Get remaining time before circuit closes automatically
    pub fn remaining_timeout(&self, config: &CircuitBreakerConfig) -> Option<u64> {
        if let (CircuitState::Open, Some(opened_at)) = (&self.state, self.opened_at) {
            let elapsed = opened_at.elapsed().as_secs();
            if elapsed < config.reset_timeout_secs {
                return Some(config.reset_timeout_secs - elapsed);
            }
        }
        None
    }
}

impl Default for ToolCircuitBreaker {
    fn default() -> Self {
        Self::new()
    }
}

/// Circuit breaker manager for all tools
pub struct CircuitBreakerManager {
    /// Per-tool circuit breakers
    breakers: HashMap<String, ToolCircuitBreaker>,
    /// Configuration
    config: CircuitBreakerConfig,
}

impl CircuitBreakerManager {
    pub fn new(config: CircuitBreakerConfig) -> Self {
        Self {
            breakers: HashMap::new(),
            config,
        }
    }

    /// Get or create a circuit breaker for a tool
    fn get_or_create(&mut self, tool_name: &str) -> &mut ToolCircuitBreaker {
        self.breakers
            .entry(tool_name.to_string())
            .or_insert_with(ToolCircuitBreaker::new)
    }

    /// Check if a tool can be executed
    pub fn can_execute(&mut self, tool_name: &str) -> bool {
        let config = self.config.clone();
        if let Some(breaker) = self.breakers.get_mut(tool_name) {
            breaker.can_execute(&config)
        } else {
            true
        }
    }

    /// Record a successful execution
    pub fn record_success(&mut self, tool_name: &str) {
        let config = self.config.clone();
        if let Some(breaker) = self.breakers.get_mut(tool_name) {
            breaker.record_success(&config);
        }
    }

    /// Record a failed execution
    pub fn record_failure(&mut self, tool_name: &str) {
        let config = self.config.clone();
        if let Some(breaker) = self.breakers.get_mut(tool_name) {
            breaker.record_failure(&config);
        }
    }

    /// Record that execution started
    pub fn execution_started(&mut self, tool_name: &str) {
        // Get or create the breaker
        self.breakers
            .entry(tool_name.to_string())
            .or_insert_with(|| ToolCircuitBreaker::new());

        if let Some(breaker) = self.breakers.get_mut(tool_name) {
            breaker.execution_started();
        }
    }

    /// Check if a tool's execution is timing out
    pub fn is_timed_out(&mut self, tool_name: &str) -> bool {
        let config = self.config.clone();
        if let Some(breaker) = self.breakers.get_mut(tool_name) {
            breaker.is_timed_out(&config)
        } else {
            false
        }
    }

    /// Get the reason why a tool cannot execute (if any)
    pub fn get_blocked_reason(&mut self, tool_name: &str) -> Option<String> {
        let config = self.config.clone();
        if let Some(breaker) = self.breakers.get_mut(tool_name) {
            if let Some(remaining) = breaker.remaining_timeout(&config) {
                return Some(format!(
                    "Tool '{}' is temporarily disabled due to repeated failures. Try again in {}s.",
                    tool_name, remaining
                ));
            }
        }
        None
    }

    /// Reset circuit breaker for a specific tool
    pub fn reset(&mut self, tool_name: &str) {
        if let Some(breaker) = self.breakers.get_mut(tool_name) {
            breaker.state = CircuitState::Closed;
            breaker.failure_count = 0;
            breaker.success_count = 0;
            breaker.opened_at = None;
            tracing::info!("Circuit breaker manually reset for tool '{}'", tool_name);
        }
    }

    /// Reset all circuit breakers
    pub fn reset_all(&mut self) {
        self.breakers.clear();
        tracing::info!("All circuit breakers reset");
    }

    /// Get status of all breakers (for debugging)
    pub fn get_status(&self) -> HashMap<String, String> {
        self.breakers
            .iter()
            .map(|(name, breaker)| {
                let state = match breaker.state {
                    CircuitState::Closed => "closed",
                    CircuitState::Open => "open",
                    CircuitState::HalfOpen => "half-open",
                };
                (
                    name.clone(),
                    format!("{} (failures: {})", state, breaker.failure_count),
                )
            })
            .collect()
    }
}

impl Default for CircuitBreakerManager {
    fn default() -> Self {
        Self::new(CircuitBreakerConfig::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_circuit_breaker_closed_to_open() {
        let config = CircuitBreakerConfig {
            failure_threshold: 3,
            ..Default::default()
        };
        let mut breaker = ToolCircuitBreaker::new();

        // First two failures shouldn't open
        breaker.record_failure(&config);
        assert_eq!(breaker.state, CircuitState::Closed);
        breaker.record_failure(&config);
        assert_eq!(breaker.state, CircuitState::Closed);

        // Third failure opens
        breaker.record_failure(&config);
        assert_eq!(breaker.state, CircuitState::Open);
    }

    #[test]
    fn test_circuit_breaker_recovery() {
        let config = CircuitBreakerConfig::default();
        let mut breaker = ToolCircuitBreaker::new();

        // Open the circuit
        for _ in 0..3 {
            breaker.record_failure(&config);
        }
        assert_eq!(breaker.state, CircuitState::Open);

        // Move to half-open
        breaker.opened_at = Some(Instant::now() - Duration::from_secs(31));
        breaker.can_execute(&config); // This should transition to half-open

        // Two successes should close it
        breaker.record_success(&config);
        breaker.record_success(&config);
        assert_eq!(breaker.state, CircuitState::Closed);
    }

    #[test]
    fn test_circuit_breaker_manager() {
        let config = CircuitBreakerConfig::default();
        let mut manager = CircuitBreakerManager::new(config);

        assert!(manager.can_execute("test_tool"));

        // Record failures to open circuit
        for _ in 0..3 {
            manager.record_failure("test_tool");
        }

        assert!(!manager.can_execute("test_tool"));
        assert!(manager.get_blocked_reason("test_tool").is_some());
    }
}
