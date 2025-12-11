//! Self-Healing Module
//!
//! Detects anomalous values and automatically corrects or falls back to safe defaults.
//! Tracks error frequency and alerts if issues persist.

use std::collections::VecDeque;
use std::sync::Arc;
use tokio::sync::RwLock;
use chrono::{DateTime, Utc, Duration};
use tracing::{warn, error, info, debug};

/// Thresholds for anomaly detection
pub struct AnomalyThresholds {
    /// Maximum acceptable funding APR (absolute value)
    pub max_funding_apr: f64,
    /// Minimum acceptable price
    pub min_price: f64,
    /// Maximum acceptable basis spread (absolute value)
    pub max_basis_spread: f64,
    /// Maximum price change per tick (percentage)
    pub max_price_change_pct: f64,
}

impl Default for AnomalyThresholds {
    fn default() -> Self {
        Self {
            max_funding_apr: 500.0,      // 500% APR is extreme
            min_price: 0.01,              // Price must be positive
            max_basis_spread: 10.0,       // 10% basis is suspicious
            max_price_change_pct: 0.05,   // 5% price jump per tick
        }
    }
}

#[derive(Debug, Clone)]
pub struct Anomaly {
    pub timestamp: DateTime<Utc>,
    pub anomaly_type: AnomalyType,
    pub raw_value: f64,
    pub corrected_value: Option<f64>,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AnomalyType {
    FundingAprOutOfRange,
    InvalidPrice,
    BasisSpreadOutOfRange,
    PriceJump,
    DataMissing,
}

impl AnomalyType {
    pub fn severity(&self) -> u8 {
        match self {
            AnomalyType::InvalidPrice => 3,        // Critical
            AnomalyType::FundingAprOutOfRange => 2, // High
            AnomalyType::PriceJump => 2,           // High
            AnomalyType::BasisSpreadOutOfRange => 1, // Medium
            AnomalyType::DataMissing => 1,         // Medium
        }
    }
}

/// Tracks recent values for smoothing and anomaly detection
struct ValueHistory {
    values: VecDeque<(DateTime<Utc>, f64)>,
    max_size: usize,
}

impl ValueHistory {
    fn new(max_size: usize) -> Self {
        Self {
            values: VecDeque::with_capacity(max_size),
            max_size,
        }
    }

    fn push(&mut self, value: f64) {
        let now = Utc::now();
        if self.values.len() >= self.max_size {
            self.values.pop_front();
        }
        self.values.push_back((now, value));
    }

    fn last(&self) -> Option<f64> {
        self.values.back().map(|(_, v)| *v)
    }

    fn average(&self) -> Option<f64> {
        if self.values.is_empty() {
            return None;
        }
        let sum: f64 = self.values.iter().map(|(_, v)| v).sum();
        Some(sum / self.values.len() as f64)
    }

    fn median(&self) -> Option<f64> {
        if self.values.is_empty() {
            return None;
        }
        let mut sorted: Vec<f64> = self.values.iter().map(|(_, v)| *v).collect();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mid = sorted.len() / 2;
        if sorted.len() % 2 == 0 {
            Some((sorted[mid - 1] + sorted[mid]) / 2.0)
        } else {
            Some(sorted[mid])
        }
    }
}

pub struct SelfHealer {
    thresholds: AnomalyThresholds,
    anomaly_history: Arc<RwLock<VecDeque<Anomaly>>>,
    price_history: Arc<RwLock<ValueHistory>>,
    funding_history: Arc<RwLock<ValueHistory>>,
    basis_history: Arc<RwLock<ValueHistory>>,
    consecutive_errors: Arc<RwLock<u32>>,
    last_alert_time: Arc<RwLock<Option<DateTime<Utc>>>>,
    alert_cooldown_minutes: i64,
}

impl SelfHealer {
    pub fn new() -> Self {
        Self {
            thresholds: AnomalyThresholds::default(),
            anomaly_history: Arc::new(RwLock::new(VecDeque::with_capacity(1000))),
            price_history: Arc::new(RwLock::new(ValueHistory::new(100))),
            funding_history: Arc::new(RwLock::new(ValueHistory::new(100))),
            basis_history: Arc::new(RwLock::new(ValueHistory::new(100))),
            consecutive_errors: Arc::new(RwLock::new(0)),
            last_alert_time: Arc::new(RwLock::new(None)),
            alert_cooldown_minutes: 15,
        }
    }

    /// Validate and potentially correct a funding APR value
    pub async fn validate_funding_apr(&self, raw_apr: f64) -> (f64, bool) {
        let mut history = self.funding_history.write().await;

        // Check for obviously wrong values
        if raw_apr.abs() > self.thresholds.max_funding_apr {
            let corrected = self.correct_funding_apr(raw_apr, &history).await;

            self.record_anomaly(Anomaly {
                timestamp: Utc::now(),
                anomaly_type: AnomalyType::FundingAprOutOfRange,
                raw_value: raw_apr,
                corrected_value: Some(corrected),
                description: format!(
                    "Funding APR {:.2}% exceeds threshold {:.2}%, corrected to {:.2}%",
                    raw_apr, self.thresholds.max_funding_apr, corrected
                ),
            }).await;

            warn!(
                "Self-healer: Funding APR {:.2}% out of range, using {:.2}%",
                raw_apr, corrected
            );

            history.push(corrected);
            return (corrected, true);
        }

        // Check for NaN or infinity
        if raw_apr.is_nan() || raw_apr.is_infinite() {
            let fallback = history.average().unwrap_or(0.0);
            warn!("Self-healer: Invalid funding APR detected, using fallback {:.2}%", fallback);
            history.push(fallback);
            return (fallback, true);
        }

        history.push(raw_apr);
        (raw_apr, false)
    }

    async fn correct_funding_apr(&self, raw_apr: f64, history: &ValueHistory) -> f64 {
        // Strategy 1: Try to use recent median
        if let Some(median) = history.median() {
            if median.abs() <= self.thresholds.max_funding_apr {
                return median;
            }
        }

        // Strategy 2: Try to use recent average
        if let Some(avg) = history.average() {
            if avg.abs() <= self.thresholds.max_funding_apr {
                return avg;
            }
        }

        // Strategy 3: Clamp to reasonable range
        let sign = if raw_apr >= 0.0 { 1.0 } else { -1.0 };
        sign * self.thresholds.max_funding_apr.min(raw_apr.abs() / 100.0)
    }

    /// Validate and potentially correct a price value
    pub async fn validate_price(&self, raw_price: f64, price_type: &str) -> (f64, bool) {
        let mut history = self.price_history.write().await;

        // Check for invalid prices
        if raw_price <= self.thresholds.min_price || raw_price.is_nan() || raw_price.is_infinite() {
            let fallback = history.last().unwrap_or(100.0); // Default SOL price fallback

            self.record_anomaly(Anomaly {
                timestamp: Utc::now(),
                anomaly_type: AnomalyType::InvalidPrice,
                raw_value: raw_price,
                corrected_value: Some(fallback),
                description: format!(
                    "{} price {:.4} is invalid, using fallback {:.4}",
                    price_type, raw_price, fallback
                ),
            }).await;

            error!(
                "Self-healer: Invalid {} price {:.4}, using fallback {:.4}",
                price_type, raw_price, fallback
            );

            return (fallback, true);
        }

        // Check for sudden price jumps
        if let Some(last_price) = history.last() {
            let change_pct = ((raw_price - last_price) / last_price).abs();
            if change_pct > self.thresholds.max_price_change_pct {
                self.record_anomaly(Anomaly {
                    timestamp: Utc::now(),
                    anomaly_type: AnomalyType::PriceJump,
                    raw_value: raw_price,
                    corrected_value: None, // We still use the value but flag it
                    description: format!(
                        "{} price jumped {:.2}% from {:.4} to {:.4}",
                        price_type, change_pct * 100.0, last_price, raw_price
                    ),
                }).await;

                warn!(
                    "Self-healer: {} price jumped {:.2}% - monitoring closely",
                    price_type, change_pct * 100.0
                );
            }
        }

        history.push(raw_price);
        (raw_price, false)
    }

    /// Validate and potentially correct a basis spread value
    pub async fn validate_basis(&self, raw_basis: f64) -> (f64, bool) {
        let mut history = self.basis_history.write().await;

        // Check for extremely large basis
        if raw_basis.abs() > self.thresholds.max_basis_spread {
            let corrected = history.median().unwrap_or(0.0);

            self.record_anomaly(Anomaly {
                timestamp: Utc::now(),
                anomaly_type: AnomalyType::BasisSpreadOutOfRange,
                raw_value: raw_basis,
                corrected_value: Some(corrected),
                description: format!(
                    "Basis spread {:.4}% exceeds threshold {:.2}%, using {:.4}%",
                    raw_basis * 100.0, self.thresholds.max_basis_spread * 100.0, corrected * 100.0
                ),
            }).await;

            warn!(
                "Self-healer: Basis {:.4}% suspicious, using median {:.4}%",
                raw_basis * 100.0, corrected * 100.0
            );

            history.push(corrected);
            return (corrected, true);
        }

        // Check for NaN
        if raw_basis.is_nan() || raw_basis.is_infinite() {
            let fallback = history.average().unwrap_or(0.0);
            history.push(fallback);
            return (fallback, true);
        }

        history.push(raw_basis);
        (raw_basis, false)
    }

    async fn record_anomaly(&self, anomaly: Anomaly) {
        let mut history = self.anomaly_history.write().await;
        if history.len() >= 1000 {
            history.pop_front();
        }
        history.push_back(anomaly.clone());

        // Update consecutive errors
        let mut errors = self.consecutive_errors.write().await;
        *errors += 1;

        // Check if we should alert
        if *errors >= 10 {
            self.maybe_send_alert(*errors).await;
        }
    }

    async fn maybe_send_alert(&self, error_count: u32) {
        let mut last_alert = self.last_alert_time.write().await;
        let now = Utc::now();

        let should_alert = match *last_alert {
            None => true,
            Some(last) => now - last > Duration::minutes(self.alert_cooldown_minutes),
        };

        if should_alert {
            error!(
                "SELF-HEALER ALERT: {} consecutive anomalies detected! Review system health.",
                error_count
            );
            *last_alert = Some(now);
        }
    }

    /// Reset consecutive error count (call when things are working normally)
    pub async fn reset_error_count(&self) {
        let mut errors = self.consecutive_errors.write().await;
        if *errors > 0 {
            debug!("Self-healer: Error count reset after {} consecutive errors", *errors);
            *errors = 0;
        }
    }

    /// Get recent anomaly count for monitoring
    pub async fn recent_anomaly_count(&self, minutes: i64) -> usize {
        let history = self.anomaly_history.read().await;
        let cutoff = Utc::now() - Duration::minutes(minutes);
        history.iter().filter(|a| a.timestamp > cutoff).count()
    }

    /// Get health status
    pub async fn health_status(&self) -> HealthStatus {
        let recent_count = self.recent_anomaly_count(5).await;
        let consecutive = *self.consecutive_errors.read().await;

        if consecutive >= 100 || recent_count >= 200 {
            HealthStatus::Critical
        } else if consecutive >= 50 || recent_count >= 100 {
            HealthStatus::Degraded
        } else if consecutive >= 20 || recent_count >= 50 {
            HealthStatus::Warning
        } else {
            HealthStatus::Healthy
        }
    }

    /// Log health summary
    pub async fn log_health_summary(&self) {
        let status = self.health_status().await;
        let recent = self.recent_anomaly_count(5).await;
        let consecutive = *self.consecutive_errors.read().await;

        match status {
            HealthStatus::Healthy => {
                debug!("Self-healer: System healthy (recent anomalies: {})", recent);
            }
            HealthStatus::Warning => {
                info!("Self-healer: Warning - {} recent anomalies, {} consecutive errors", recent, consecutive);
            }
            HealthStatus::Degraded => {
                warn!("Self-healer: Degraded - {} recent anomalies, {} consecutive errors", recent, consecutive);
            }
            HealthStatus::Critical => {
                error!("Self-healer: CRITICAL - {} recent anomalies, {} consecutive errors", recent, consecutive);
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum HealthStatus {
    Healthy,
    Warning,
    Degraded,
    Critical,
}

impl Default for SelfHealer {
    fn default() -> Self {
        Self::new()
    }
}

/// Standalone validation functions for use without SelfHealer instance
pub fn is_valid_price(price: f64) -> bool {
    price > 0.01 && price < 100000.0 && !price.is_nan() && !price.is_infinite()
}

pub fn is_valid_funding_apr(apr: f64) -> bool {
    apr.abs() < 500.0 && !apr.is_nan() && !apr.is_infinite()
}

pub fn is_valid_basis(basis: f64) -> bool {
    basis.abs() < 0.10 && !basis.is_nan() && !basis.is_infinite()
}

pub fn clamp_funding_apr(apr: f64) -> f64 {
    if apr.is_nan() || apr.is_infinite() {
        return 0.0;
    }
    apr.clamp(-500.0, 500.0)
}

pub fn safe_divide(numerator: f64, denominator: f64) -> f64 {
    if denominator.abs() < 1e-10 || denominator.is_nan() || denominator.is_infinite() {
        return 0.0;
    }
    let result = numerator / denominator;
    if result.is_nan() || result.is_infinite() {
        return 0.0;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_funding_apr_validation() {
        let healer = SelfHealer::new();

        // Normal value should pass through
        let (value, corrected) = healer.validate_funding_apr(25.0).await;
        assert!(!corrected);
        assert_eq!(value, 25.0);

        // Extreme value should be corrected
        let (value, corrected) = healer.validate_funding_apr(10000.0).await;
        assert!(corrected);
        assert!(value.abs() <= 500.0);
    }

    #[tokio::test]
    async fn test_price_validation() {
        let healer = SelfHealer::new();

        // Valid price
        let (value, corrected) = healer.validate_price(150.0, "spot").await;
        assert!(!corrected);
        assert_eq!(value, 150.0);

        // Invalid price
        let (value, corrected) = healer.validate_price(-10.0, "spot").await;
        assert!(corrected);
        assert!(value > 0.0);
    }

    #[test]
    fn test_validation_functions() {
        assert!(is_valid_price(150.0));
        assert!(!is_valid_price(-1.0));
        assert!(!is_valid_price(f64::NAN));

        assert!(is_valid_funding_apr(25.0));
        assert!(!is_valid_funding_apr(1000.0));

        assert!(is_valid_basis(0.005));
        assert!(!is_valid_basis(0.5));
    }
}
