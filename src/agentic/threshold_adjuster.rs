//! Autonomous Threshold Adjuster
//!
//! Monitors trading activity and automatically adjusts entry thresholds
//! when good opportunities are being missed due to overly strict parameters.
//!
//! IMPORTANT: Uses AgenticBounds from bounds.rs as SINGLE SOURCE OF TRUTH

use std::sync::Arc;
use std::collections::VecDeque;
use tokio::sync::RwLock;
use chrono::{DateTime, Utc, Duration};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::agentic::bounds::AgenticBounds;

/// A missed trading opportunity
#[derive(Debug, Clone)]
pub struct MissedOpportunity {
    pub timestamp: DateTime<Utc>,
    pub funding_apr: f64,
    pub basis_spread: f64,
    pub blocker: OpportunityBlocker,
}

#[derive(Debug, Clone, PartialEq)]
pub enum OpportunityBlocker {
    BasisTooLow,
    FundingTooLow,
    ConfidenceTooLow,
    Multiple(Vec<String>),
}

/// Threshold adjustment event
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThresholdAdjustment {
    pub timestamp: DateTime<Utc>,
    pub parameter: String,
    pub old_value: f64,
    pub new_value: f64,
    pub reason: String,
    pub missed_opportunities: usize,
}

/// Current trading thresholds (loaded from config)
#[derive(Debug, Clone)]
pub struct TradingThresholds {
    pub min_basis_spread_pct: f64,
    pub min_funding_apr_pct: f64,
    pub confidence_threshold: f64,
}

pub struct ThresholdAdjuster {
    /// Missed opportunities in the monitoring window
    missed_opportunities: Arc<RwLock<VecDeque<MissedOpportunity>>>,
    /// Current thresholds
    current_thresholds: Arc<RwLock<TradingThresholds>>,
    /// History of adjustments
    adjustment_history: Arc<RwLock<Vec<ThresholdAdjustment>>>,
    /// Last adjustment time
    last_adjustment: Arc<RwLock<Option<DateTime<Utc>>>>,
    /// Bounds from AgenticBounds - SINGLE SOURCE OF TRUTH
    bounds: AgenticBounds,
    /// Monitoring window in minutes
    monitoring_window_minutes: i64,
    /// Minimum missed opportunities to trigger adjustment
    min_missed_for_adjustment: usize,
    /// Cooldown between adjustments in minutes
    adjustment_cooldown_minutes: i64,
    /// Adjustment factor (reduce by this percentage)
    adjustment_factor: f64,
    /// Trade count in monitoring window
    trade_count: Arc<RwLock<u32>>,
    /// Start time of current monitoring window
    window_start: Arc<RwLock<DateTime<Utc>>>,
}

impl ThresholdAdjuster {
    pub fn new(initial_thresholds: TradingThresholds) -> Self {
        let bounds = AgenticBounds::default();
        info!("ThresholdAdjuster using AgenticBounds (SINGLE SOURCE OF TRUTH)");
        info!("  Basis floor: {:.2}%, ceiling: {:.2}%",
            bounds.entry.min_basis_spread_pct.0, bounds.entry.min_basis_spread_pct.1);
        info!("  Funding floor: {:.0}%, ceiling: {:.0}%",
            bounds.entry.min_funding_apr_pct.0, bounds.entry.min_funding_apr_pct.1);
        info!("  Confidence floor: {:.0}%, ceiling: {:.0}%",
            bounds.entry.confidence_threshold.0 * 100.0, bounds.entry.confidence_threshold.1 * 100.0);

        Self {
            missed_opportunities: Arc::new(RwLock::new(VecDeque::with_capacity(100))),
            current_thresholds: Arc::new(RwLock::new(initial_thresholds)),
            adjustment_history: Arc::new(RwLock::new(Vec::new())),
            last_adjustment: Arc::new(RwLock::new(None)),
            bounds,
            monitoring_window_minutes: 60,
            min_missed_for_adjustment: 5,
            adjustment_cooldown_minutes: 60,
            adjustment_factor: 0.25, // Reduce by 25%
            trade_count: Arc::new(RwLock::new(0)),
            window_start: Arc::new(RwLock::new(Utc::now())),
        }
    }

    /// Record a missed opportunity
    pub async fn record_missed_opportunity(
        &self,
        funding_apr: f64,
        basis_spread: f64,
        blocker: OpportunityBlocker,
    ) {
        let opportunity = MissedOpportunity {
            timestamp: Utc::now(),
            funding_apr,
            basis_spread,
            blocker: blocker.clone(),
        };

        let mut opportunities = self.missed_opportunities.write().await;
        if opportunities.len() >= 100 {
            opportunities.pop_front();
        }
        opportunities.push_back(opportunity);

        // Log the missed opportunity
        let blocker_str = match &blocker {
            OpportunityBlocker::BasisTooLow => "basis too low",
            OpportunityBlocker::FundingTooLow => "funding too low",
            OpportunityBlocker::ConfidenceTooLow => "confidence too low",
            OpportunityBlocker::Multiple(_) => "multiple blockers",
        };

        info!(
            "Missed opportunity: Funding {:.2}% APR, Basis {:.4}%, blocked by: {}",
            funding_apr, basis_spread * 100.0, blocker_str
        );
    }

    /// Record a successful trade
    pub async fn record_trade(&self) {
        let mut count = self.trade_count.write().await;
        *count += 1;
    }

    /// Check if adjustment is needed and perform it
    pub async fn check_and_adjust(&self) -> Option<ThresholdAdjustment> {
        // Check if we're in cooldown
        if !self.can_adjust().await {
            return None;
        }

        // Check if monitoring window has elapsed
        let window_start = *self.window_start.read().await;
        let elapsed_minutes = (Utc::now() - window_start).num_minutes();

        if elapsed_minutes < self.monitoring_window_minutes {
            return None;
        }

        // Check trade count - only adjust if zero trades in window
        let trade_count = *self.trade_count.read().await;
        if trade_count > 0 {
            // Reset window and continue
            self.reset_monitoring_window().await;
            return None;
        }

        // Count recent missed opportunities
        let opportunities = self.missed_opportunities.read().await;
        let cutoff = Utc::now() - Duration::minutes(self.monitoring_window_minutes);
        let recent: Vec<_> = opportunities
            .iter()
            .filter(|o| o.timestamp > cutoff)
            .collect();

        if recent.len() < self.min_missed_for_adjustment {
            self.reset_monitoring_window().await;
            return None;
        }

        // Analyze blockers
        let mut basis_blocks = 0;
        let mut funding_blocks = 0;
        let mut confidence_blocks = 0;

        for opp in &recent {
            match &opp.blocker {
                OpportunityBlocker::BasisTooLow => basis_blocks += 1,
                OpportunityBlocker::FundingTooLow => funding_blocks += 1,
                OpportunityBlocker::ConfidenceTooLow => confidence_blocks += 1,
                OpportunityBlocker::Multiple(_) => {
                    basis_blocks += 1;
                    funding_blocks += 1;
                }
            }
        }

        // Determine which threshold to adjust
        let adjustment = if basis_blocks >= self.min_missed_for_adjustment {
            self.adjust_basis_threshold().await
        } else if funding_blocks >= self.min_missed_for_adjustment {
            self.adjust_funding_threshold().await
        } else if confidence_blocks >= self.min_missed_for_adjustment {
            self.adjust_confidence_threshold().await
        } else {
            None
        };

        // Reset monitoring window
        self.reset_monitoring_window().await;

        adjustment
    }

    async fn adjust_basis_threshold(&self) -> Option<ThresholdAdjustment> {
        let mut thresholds = self.current_thresholds.write().await;
        let old_value = thresholds.min_basis_spread_pct;

        // Calculate new value (reduce by adjustment_factor)
        let new_value = old_value * (1.0 - self.adjustment_factor);

        // Apply bounds from AgenticBounds (SINGLE SOURCE OF TRUTH)
        let new_value = self.bounds.clamp_basis_threshold(new_value);

        // Only adjust if there's meaningful change
        if (new_value - old_value).abs() < 0.001 {
            info!("BOUNDS: Basis threshold at floor {:.4}%, cannot reduce further", new_value);
            return None;
        }

        thresholds.min_basis_spread_pct = new_value;

        let adjustment = ThresholdAdjustment {
            timestamp: Utc::now(),
            parameter: "min_basis_spread_pct".to_string(),
            old_value,
            new_value,
            reason: format!(
                "Auto-adjusted due to {} missed opportunities in {} minutes with zero trades",
                self.min_missed_for_adjustment, self.monitoring_window_minutes
            ),
            missed_opportunities: self.min_missed_for_adjustment,
        };

        warn!(
            "AUTO-ADJUST: min_basis_spread_pct {:.4}% -> {:.4}% (missed {} opportunities)",
            old_value * 100.0, new_value * 100.0, self.min_missed_for_adjustment
        );

        self.record_adjustment(adjustment.clone()).await;
        Some(adjustment)
    }

    async fn adjust_funding_threshold(&self) -> Option<ThresholdAdjustment> {
        let mut thresholds = self.current_thresholds.write().await;
        let old_value = thresholds.min_funding_apr_pct;

        // Calculate new value (reduce by adjustment_factor)
        let new_value = old_value * (1.0 - self.adjustment_factor);

        // Apply bounds from AgenticBounds (SINGLE SOURCE OF TRUTH)
        let new_value = self.bounds.clamp_funding_threshold(new_value);

        // Only adjust if there's meaningful change
        if (new_value - old_value).abs() < 0.1 {
            info!("BOUNDS: Funding threshold at floor {:.2}%, cannot reduce further", new_value);
            return None;
        }

        thresholds.min_funding_apr_pct = new_value;

        let adjustment = ThresholdAdjustment {
            timestamp: Utc::now(),
            parameter: "min_funding_apr_pct".to_string(),
            old_value,
            new_value,
            reason: format!(
                "Auto-adjusted due to {} missed opportunities in {} minutes with zero trades",
                self.min_missed_for_adjustment, self.monitoring_window_minutes
            ),
            missed_opportunities: self.min_missed_for_adjustment,
        };

        warn!(
            "AUTO-ADJUST: min_funding_apr_pct {:.2}% -> {:.2}% (missed {} opportunities)",
            old_value, new_value, self.min_missed_for_adjustment
        );

        self.record_adjustment(adjustment.clone()).await;
        Some(adjustment)
    }

    async fn adjust_confidence_threshold(&self) -> Option<ThresholdAdjustment> {
        let mut thresholds = self.current_thresholds.write().await;
        let old_value = thresholds.confidence_threshold;

        // Calculate new value (reduce by adjustment_factor)
        let new_value = old_value * (1.0 - self.adjustment_factor);

        // Apply bounds from AgenticBounds (SINGLE SOURCE OF TRUTH)
        let new_value = self.bounds.clamp_confidence(new_value);

        // Only adjust if there's meaningful change
        if (new_value - old_value).abs() < 0.01 {
            info!("BOUNDS: Confidence threshold at floor {:.2}, cannot reduce further", new_value);
            return None;
        }

        thresholds.confidence_threshold = new_value;

        let adjustment = ThresholdAdjustment {
            timestamp: Utc::now(),
            parameter: "confidence_threshold".to_string(),
            old_value,
            new_value,
            reason: format!(
                "Auto-adjusted due to {} missed opportunities in {} minutes with zero trades",
                self.min_missed_for_adjustment, self.monitoring_window_minutes
            ),
            missed_opportunities: self.min_missed_for_adjustment,
        };

        warn!(
            "AUTO-ADJUST: confidence_threshold {:.2}% -> {:.2}% (missed {} opportunities)",
            old_value * 100.0, new_value * 100.0, self.min_missed_for_adjustment
        );

        self.record_adjustment(adjustment.clone()).await;
        Some(adjustment)
    }

    async fn can_adjust(&self) -> bool {
        let last = self.last_adjustment.read().await;
        match *last {
            None => true,
            Some(last_time) => {
                let minutes_since = (Utc::now() - last_time).num_minutes();
                minutes_since >= self.adjustment_cooldown_minutes
            }
        }
    }

    async fn record_adjustment(&self, adjustment: ThresholdAdjustment) {
        *self.last_adjustment.write().await = Some(Utc::now());

        let mut history = self.adjustment_history.write().await;
        history.push(adjustment);
    }

    async fn reset_monitoring_window(&self) {
        *self.window_start.write().await = Utc::now();
        *self.trade_count.write().await = 0;
        self.missed_opportunities.write().await.clear();
    }

    /// Get current thresholds
    pub async fn get_thresholds(&self) -> TradingThresholds {
        self.current_thresholds.read().await.clone()
    }

    /// Update thresholds (e.g., from config reload)
    /// Clamps values to AgenticBounds
    pub async fn update_thresholds(&self, thresholds: TradingThresholds) {
        let clamped = TradingThresholds {
            min_basis_spread_pct: self.bounds.clamp_basis_threshold(thresholds.min_basis_spread_pct),
            min_funding_apr_pct: self.bounds.clamp_funding_threshold(thresholds.min_funding_apr_pct),
            confidence_threshold: self.bounds.clamp_confidence(thresholds.confidence_threshold),
        };
        *self.current_thresholds.write().await = clamped;
    }

    /// Get adjustment history
    pub async fn get_history(&self) -> Vec<ThresholdAdjustment> {
        self.adjustment_history.read().await.clone()
    }

    /// Get stats for monitoring
    pub async fn get_stats(&self) -> ThresholdAdjusterStats {
        let opportunities = self.missed_opportunities.read().await;
        let cutoff = Utc::now() - Duration::minutes(self.monitoring_window_minutes);
        let recent_missed = opportunities.iter().filter(|o| o.timestamp > cutoff).count();

        ThresholdAdjusterStats {
            recent_missed_opportunities: recent_missed,
            trades_in_window: *self.trade_count.read().await,
            window_elapsed_minutes: (Utc::now() - *self.window_start.read().await).num_minutes(),
            total_adjustments: self.adjustment_history.read().await.len(),
            can_adjust: self.can_adjust().await,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ThresholdAdjusterStats {
    pub recent_missed_opportunities: usize,
    pub trades_in_window: u32,
    pub window_elapsed_minutes: i64,
    pub total_adjustments: usize,
    pub can_adjust: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_threshold_adjuster_creation() {
        let thresholds = TradingThresholds {
            min_basis_spread_pct: 0.10,
            min_funding_apr_pct: 15.0,
            confidence_threshold: 0.70,
        };
        let adjuster = ThresholdAdjuster::new(thresholds.clone());

        let current = adjuster.get_thresholds().await;
        assert_eq!(current.min_basis_spread_pct, 0.10);
    }

    #[tokio::test]
    async fn test_record_missed_opportunity() {
        let thresholds = TradingThresholds {
            min_basis_spread_pct: 0.10,
            min_funding_apr_pct: 15.0,
            confidence_threshold: 0.70,
        };
        let adjuster = ThresholdAdjuster::new(thresholds);

        adjuster.record_missed_opportunity(
            25.0,
            0.05,
            OpportunityBlocker::BasisTooLow,
        ).await;

        let stats = adjuster.get_stats().await;
        assert_eq!(stats.recent_missed_opportunities, 1);
    }

    #[tokio::test]
    async fn test_bounds_enforcement() {
        let thresholds = TradingThresholds {
            min_basis_spread_pct: 0.001, // Below min
            min_funding_apr_pct: 1.0,    // Below min
            confidence_threshold: 0.30,   // Below min
        };
        let adjuster = ThresholdAdjuster::new(thresholds);

        // Update should clamp to bounds
        adjuster.update_thresholds(TradingThresholds {
            min_basis_spread_pct: 0.001,
            min_funding_apr_pct: 1.0,
            confidence_threshold: 0.30,
        }).await;

        let current = adjuster.get_thresholds().await;
        // Should be clamped to minimums from AgenticBounds
        assert!(current.min_basis_spread_pct >= 0.02);
        assert!(current.min_funding_apr_pct >= 5.0);
        assert!(current.confidence_threshold >= 0.50);
    }
}
