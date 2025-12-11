//! Agentic Parameter Bounds - SINGLE SOURCE OF TRUTH
//!
//! All agentic optimization features MUST use these bounds:
//! - Self-Optimizer (genetic algorithm tuning)
//! - Threshold Adjuster (autonomous threshold optimization)
//! - Adaptive Sizer (Kelly criterion sizing)
//!
//! These bounds define both:
//! - Safety floors (minimums that protect against over-aggressive settings)
//! - Safety ceilings (maximums that prevent excessive risk)
//!
//! NOTE: Profile switching is DISABLED for live trading.
//! Profiles are used for backtesting analysis only.

use tracing::{info, warn};

/// Bounds for Kelly fraction (position sizing)
#[derive(Debug, Clone)]
pub struct KellyBounds {
    pub min: f64,
    pub max: f64,
    pub default: f64,
}

impl Default for KellyBounds {
    fn default() -> Self {
        Self {
            min: 0.05,    // 5% minimum (more conservative for meme coins)
            max: 0.25,    // 25% maximum (more conservative for meme coins)
            default: 0.10, // 10% default (more conservative)
        }
    }
}

/// Bounds for leverage
#[derive(Debug, Clone)]
pub struct LeverageBounds {
    pub min: f64,
    pub max: f64,
    pub default: f64,
    pub step: f64,
}

impl Default for LeverageBounds {
    fn default() -> Self {
        Self {
            min: 1.0,     // No leverage minimum
            max: 1.5,     // 1.5x maximum (lower for meme coins)
            default: 1.0, // 1x default (no leverage)
            step: 0.25,   // Leverage adjustment step
        }
    }
}

/// Bounds for stop loss percentage
#[derive(Debug, Clone)]
pub struct StopLossBounds {
    pub min_pct: f64,
    pub max_pct: f64,
    pub default_pct: f64,
    pub min_usd: f64,
    pub max_usd: f64,
    pub default_usd: f64,
}

impl Default for StopLossBounds {
    fn default() -> Self {
        Self {
            min_pct: 1.0,
            max_pct: 5.0,
            default_pct: 2.0,
            min_usd: 50.0,
            max_usd: 500.0,
            default_usd: 100.0
        }
    }
}

/// Bounds for entry thresholds
#[derive(Debug, Clone)]
pub struct EntryThresholdBounds {
    pub min_basis_spread_pct: (f64, f64),  // (min, max) - stored as percentage (e.g., 0.02 = 0.02%)
    pub min_funding_apr_pct: (f64, f64),   // (min, max) - stored as percentage (e.g., 5.0 = 5%)
    pub confidence_threshold: (f64, f64),   // (min, max) - stored as fraction (e.g., 0.50 = 50%)
}

impl Default for EntryThresholdBounds {
    fn default() -> Self {
        Self {
            min_basis_spread_pct: (0.03, 0.20),  // 0.03% to 0.20% (wider for meme coins)
            min_funding_apr_pct: (20.0, 80.0),   // 20% to 80% APR (higher for meme coins)
            confidence_threshold: (0.50, 0.90),  // 50% to 90%
        }
    }
}



/// Bounds for position sizing multiplier
#[derive(Debug, Clone)]
pub struct SizingBounds {
    pub min_multiplier: f64,
    pub max_multiplier: f64,
    pub default_kelly: f64,
}

impl Default for SizingBounds {
    fn default() -> Self {
        Self {
            min_multiplier: 0.25,
            max_multiplier: 2.0,
            default_kelly: 0.25,
        }
    }
}

/// Bounds for funding-based exit thresholds
#[derive(Debug, Clone)]
pub struct FundingExitBounds {
    pub contango_exit: f64,
    pub backwardation_exit: f64,
    pub flip_threshold: f64,
}

impl Default for FundingExitBounds {
    fn default() -> Self {
        Self {
            contango_exit: 5.0,
            backwardation_exit: -5.0,
            flip_threshold: 5.0,
        }
    }
}
/// Bounds for exit thresholds
#[derive(Debug, Clone)]
pub struct ExitThresholdBounds {
    pub basis_close_pct: (f64, f64),
    pub min_hold_hours: (f64, f64),
    pub max_hold_hours: (f64, f64),
}

impl Default for ExitThresholdBounds {
    fn default() -> Self {
        Self {
            basis_close_pct: (0.003, 0.02),  // 0.003% to 0.02%
            min_hold_hours: (0.5, 4.0),       // 30 min to 4 hours
            max_hold_hours: (4.0, 72.0),      // 4 to 72 hours
        }
    }
}

/// All parameter bounds for agentic optimization - SINGLE SOURCE OF TRUTH
#[derive(Debug, Clone)]
pub struct AgenticBounds {
    pub kelly: KellyBounds,
    pub leverage: LeverageBounds,
    pub stop_loss: StopLossBounds,
    pub sizing: SizingBounds,
    pub funding_exit: FundingExitBounds,
    pub entry: EntryThresholdBounds,
    pub exit: ExitThresholdBounds,
}

impl Default for AgenticBounds {
    fn default() -> Self {
        Self {
            kelly: KellyBounds::default(),
            leverage: LeverageBounds::default(),
            stop_loss: StopLossBounds::default(),
            sizing: SizingBounds::default(),
            funding_exit: FundingExitBounds::default(),
            entry: EntryThresholdBounds::default(),
            exit: ExitThresholdBounds::default(),
        }
    }
}

impl AgenticBounds {
    pub fn new() -> Self {
        let bounds = Self::default();
        info!("AgenticBounds initialized (SINGLE SOURCE OF TRUTH):");
        info!("  Kelly fraction: {:.0}% - {:.0}%", bounds.kelly.min * 100.0, bounds.kelly.max * 100.0);
        info!("  Leverage: {:.1}x - {:.1}x", bounds.leverage.min, bounds.leverage.max);
        info!("  Stop loss: {:.0}% - {:.0}% | ${:.0} - ${:.0}", 
            bounds.stop_loss.min_pct, bounds.stop_loss.max_pct,
            bounds.stop_loss.min_usd, bounds.stop_loss.max_usd);
        info!("  Sizing: {:.2}x - {:.2}x", bounds.sizing.min_multiplier, bounds.sizing.max_multiplier);
        info!("  Basis spread: {:.2}% - {:.2}%", bounds.entry.min_basis_spread_pct.0, bounds.entry.min_basis_spread_pct.1);
        info!("  Funding APR: {:.0}% - {:.0}%", bounds.entry.min_funding_apr_pct.0, bounds.entry.min_funding_apr_pct.1);
        info!("  Confidence: {:.0}% - {:.0}%", bounds.entry.confidence_threshold.0 * 100.0, bounds.entry.confidence_threshold.1 * 100.0);
        info!("  Max hold hours: {:.0}h - {:.0}h", bounds.exit.max_hold_hours.0, bounds.exit.max_hold_hours.1);
        bounds
    }

    // ============ LOGGING CLAMP FUNCTIONS ============
    // These log when a value is clamped to bounds

    /// Clamp a Kelly fraction to bounds with logging
    pub fn clamp_kelly(&self, value: f64) -> f64 {
        let clamped = value.clamp(self.kelly.min, self.kelly.max);
        if (clamped - value).abs() > 0.001 {
            warn!(
                "BOUNDS: Kelly clamped from {:.2} to {:.2} ({})",
                value, clamped,
                if value < self.kelly.min { "min" } else { "max" }
            );
        }
        clamped
    }

    /// Clamp leverage to bounds with logging
    pub fn clamp_leverage(&self, value: f64) -> f64 {
        let clamped = value.clamp(self.leverage.min, self.leverage.max);
        if (clamped - value).abs() > 0.01 {
            warn!(
                "BOUNDS: Leverage clamped from {:.2}x to {:.2}x ({})",
                value, clamped,
                if value < self.leverage.min { "min" } else { "max" }
            );
        }
        clamped
    }

    /// Clamp stop loss pct to bounds with logging
    pub fn clamp_stop_loss_pct(&self, value: f64) -> f64 {
        let clamped = value.clamp(self.stop_loss.min_pct, self.stop_loss.max_pct);
        if (clamped - value).abs() > 0.01 {
            warn!(
                "BOUNDS: Stop loss clamped from {:.2}% to {:.2}% ({})",
                value, clamped,
                if value < self.stop_loss.min_pct { "min" } else { "max" }
            );
        }
        clamped
    }
    
    /// Clamp stop loss USD to bounds
    pub fn clamp_stop_loss_usd(&self, value: f64) -> f64 {
        value.clamp(self.stop_loss.min_usd, self.stop_loss.max_usd)
    }
    
    /// Clamp sizing multiplier to bounds
    pub fn clamp_sizing_multiplier(&self, value: f64) -> f64 {
        value.clamp(self.sizing.min_multiplier, self.sizing.max_multiplier)
    }

    /// Clamp basis spread threshold to bounds with logging
    pub fn clamp_basis_threshold(&self, value: f64) -> f64 {
        let clamped = value.clamp(self.entry.min_basis_spread_pct.0, self.entry.min_basis_spread_pct.1);
        if (clamped - value).abs() > 0.001 {
            warn!(
                "BOUNDS: Basis threshold clamped from {:.4}% to {:.4}% ({})",
                value, clamped,
                if value < self.entry.min_basis_spread_pct.0 { "min" } else { "max" }
            );
        }
        clamped
    }

    /// Clamp funding APR threshold to bounds with logging
    pub fn clamp_funding_threshold(&self, value: f64) -> f64 {
        let clamped = value.clamp(self.entry.min_funding_apr_pct.0, self.entry.min_funding_apr_pct.1);
        if (clamped - value).abs() > 0.1 {
            warn!(
                "BOUNDS: Funding APR threshold clamped from {:.2}% to {:.2}% ({})",
                value, clamped,
                if value < self.entry.min_funding_apr_pct.0 { "min" } else { "max" }
            );
        }
        clamped
    }

    /// Clamp confidence threshold to bounds with logging
    pub fn clamp_confidence(&self, value: f64) -> f64 {
        let clamped = value.clamp(self.entry.confidence_threshold.0, self.entry.confidence_threshold.1);
        if (clamped - value).abs() > 0.01 {
            warn!(
                "BOUNDS: Confidence clamped from {:.2} to {:.2} ({})",
                value, clamped,
                if value < self.entry.confidence_threshold.0 { "min" } else { "max" }
            );
        }
        clamped
    }

    /// Clamp max hold hours to bounds with logging
    pub fn clamp_max_hold_hours(&self, value: f64) -> f64 {
        let clamped = value.clamp(self.exit.max_hold_hours.0, self.exit.max_hold_hours.1);
        if (clamped - value).abs() > 0.1 {
            warn!(
                "BOUNDS: Max hold hours clamped from {:.1}h to {:.1}h ({})",
                value, clamped,
                if value < self.exit.max_hold_hours.0 { "min" } else { "max" }
            );
        }
        clamped
    }

    // ============ NORMALIZE/DENORMALIZE FOR GENETIC ALGORITHM ============
    // These convert values to/from 0.0-1.0 range for chromosome representation

    /// Normalize a value to 0.0-1.0 range within bounds
    pub fn normalize(&self, value: f64, bounds: (f64, f64)) -> f64 {
        (value - bounds.0) / (bounds.1 - bounds.0)
    }

    /// Denormalize a 0.0-1.0 value back to original range
    pub fn denormalize(&self, normalized: f64, bounds: (f64, f64)) -> f64 {
        bounds.0 + normalized.clamp(0.0, 1.0) * (bounds.1 - bounds.0)
    }

    // ============ BOUNDS TUPLES FOR SELF-OPTIMIZER ============

    pub fn basis_bounds(&self) -> (f64, f64) {
        self.entry.min_basis_spread_pct
    }

    pub fn funding_bounds(&self) -> (f64, f64) {
        self.entry.min_funding_apr_pct
    }

    pub fn confidence_bounds(&self) -> (f64, f64) {
        self.entry.confidence_threshold
    }

    pub fn kelly_bounds(&self) -> (f64, f64) {
        (self.kelly.min, self.kelly.max)
    }

    pub fn max_hold_bounds(&self) -> (f64, f64) {
        self.exit.max_hold_hours
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_kelly_bounds() {
        let bounds = AgenticBounds::default();
        assert_eq!(bounds.clamp_kelly(0.05), 0.10);  // Below min
        assert_eq!(bounds.clamp_kelly(0.30), 0.30);  // Within bounds
        assert_eq!(bounds.clamp_kelly(0.80), 0.50);  // Above max
    }

    #[test]
    fn test_leverage_bounds() {
        let bounds = AgenticBounds::default();
        assert_eq!(bounds.clamp_leverage(0.5), 1.0);  // Below min
        assert_eq!(bounds.clamp_leverage(2.0), 2.0);  // Within bounds
        assert_eq!(bounds.clamp_leverage(5.0), 3.0);  // Above max
    }

    #[test]
    fn test_normalize_denormalize() {
        let bounds = AgenticBounds::default();
        let kelly_bounds = bounds.kelly_bounds();

        // 0.30 is 50% between 0.10 and 0.50
        let normalized = bounds.normalize(0.30, kelly_bounds);
        assert!((normalized - 0.5).abs() < 0.001);

        let denormalized = bounds.denormalize(0.5, kelly_bounds);
        assert!((denormalized - 0.30).abs() < 0.001);
    }

    #[test]
    fn test_funding_bounds() {
        let bounds = AgenticBounds::default();
        assert_eq!(bounds.clamp_funding_threshold(3.0), 5.0);   // Below min
        assert_eq!(bounds.clamp_funding_threshold(20.0), 20.0); // Within bounds
        assert_eq!(bounds.clamp_funding_threshold(50.0), 40.0); // Above max
    }
}
