//! Adaptive Position Sizing
//!
//! Implements Kelly criterion with adaptive multiplier based on streaks.
//! Formula: position_sol = (current_equity × kelly × adaptive_multiplier) / sol_price
//!
//! Uses AgenticBounds as SINGLE SOURCE OF TRUTH for all sizing limits.
//! Uses EquityTracker for TRUE KELLY COMPOUNDING - position size grows with equity.

use std::sync::Arc;
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;
use tracing::info;

use crate::config::AppConfig;
use crate::agentic::performance_db::{PerformanceDb, PerformanceMetrics};
use crate::agentic::bounds::AgenticBounds;
use crate::agentic::equity_tracker::EquityTracker;

/// Sizing recommendation from the adaptive sizer
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SizingRecommendation {
    /// Recommended position size in SOL
    pub size_sol: f64,
    /// Recommended position size as percentage of equity
    pub size_pct_of_equity: f64,
    /// Kelly fraction used (from performance metrics)
    pub kelly_fraction: f64,
    /// Adaptive multiplier (0.5-1.5 based on streaks)
    pub adaptive_multiplier: f64,
    /// Current equity used for calculation
    pub equity_used: f64,
    /// Confidence level
    pub confidence: f64,
    /// Adjustments applied
    pub adjustments: Vec<String>,
}

impl Default for SizingRecommendation {
    fn default() -> Self {
        Self {
            size_sol: 10.0,
            size_pct_of_equity: 20.0,
            kelly_fraction: 0.20,
            adaptive_multiplier: 1.0,
            equity_used: 10000.0,
            confidence: 0.5,
            adjustments: vec![],
        }
    }
}

/// Adaptive position sizer using Kelly criterion with streak-based multiplier
/// Uses AgenticBounds as SINGLE SOURCE OF TRUTH
/// Uses EquityTracker for TRUE KELLY COMPOUNDING
pub struct AdaptiveSizer {
    /// App config
    config: Arc<AppConfig>,
    /// Performance database
    performance_db: Arc<PerformanceDb>,
    /// Equity tracker for compounding (CRITICAL FOR KELLY)
    equity_tracker: Arc<EquityTracker>,
    /// Cached metrics
    cached_metrics: RwLock<Option<PerformanceMetrics>>,
    /// Bounds from AgenticBounds (SINGLE SOURCE OF TRUTH)
    bounds: AgenticBounds,
}

impl AdaptiveSizer {
    /// Create a new adaptive sizer with equity tracker for Kelly compounding
    pub fn new(
        config: Arc<AppConfig>,
        performance_db: Arc<PerformanceDb>,
        equity_tracker: Arc<EquityTracker>,
    ) -> Self {
        let bounds = AgenticBounds::default();
        info!("AdaptiveSizer with KELLY COMPOUNDING initialized");
        info!("  Kelly bounds: {:.0}% - {:.0}%", bounds.kelly.min * 100.0, bounds.kelly.max * 100.0);
        info!("  Adaptive multiplier: 0.5x - 1.5x (based on streaks)");
        info!("  Starting equity: ${:.2}", equity_tracker.get_current_equity());

        Self {
            config,
            performance_db,
            equity_tracker,
            cached_metrics: RwLock::new(None),
            bounds,
        }
    }

    /// Get recommended position size using TRUE KELLY COMPOUNDING with ADAPTIVE MULTIPLIER
    /// 
    /// Formula: position_sol = (current_equity × kelly × adaptive_multiplier) / sol_price
    /// 
    /// Where:
    /// - current_equity: Current account equity (compounds with profits)
    /// - kelly: Kelly fraction from win rate and profit factor (10%-50%)
    /// - adaptive_multiplier: Streak-based adjustment (0.5-1.5)
    /// - sol_price: Current SOL price in USD
    pub async fn get_recommended_size(
        &self,
        basis_spread: f64,
        funding_apr: f64,
        signal_confidence: f64,
        sol_price: f64,
    ) -> SizingRecommendation {
        let mut adjustments = Vec::new();

        // === STEP 1: Get current equity for Kelly compounding ===
        let current_equity = self.equity_tracker.get_current_equity();
        let starting_capital = self.equity_tracker.get_starting_capital();
        let equity_growth_pct = ((current_equity / starting_capital) - 1.0) * 100.0;
        
        // === STEP 2: Calculate Kelly fraction from performance metrics ===
        let metrics = self.cached_metrics.read().await.clone();
        
        let (kelly_fraction, adaptive_multiplier) = if let Some(ref m) = metrics {
            let kelly = self.calculate_kelly(m);
            let adaptive = self.calculate_adaptive_multiplier(m);
            
            adjustments.push(format!("Win rate: {:.1}%", m.win_rate * 100.0));
            adjustments.push(format!("Profit factor: {:.2}", m.profit_factor));
            adjustments.push(format!("Streak: {}", m.current_streak));
            
            (kelly, adaptive)
        } else {
            adjustments.push("No history, using defaults".to_string());
            (self.bounds.sizing.default_kelly, 1.0)
        };
        
        // Clamp Kelly to bounds
        let kelly_clamped = self.bounds.clamp_kelly(kelly_fraction);
        if (kelly_clamped - kelly_fraction).abs() > 0.001 {
            adjustments.push(format!("Kelly clamped: {:.1}% -> {:.1}%", 
                kelly_fraction * 100.0, kelly_clamped * 100.0));
        }
        
        // === STEP 3: Apply market condition adjustments ===
        let mut market_adjustment = 1.0;
        
        if basis_spread.abs() > 2.0 {
            market_adjustment *= 1.1;
            adjustments.push("High spread: +10%".to_string());
        }

        if funding_apr.abs() > 50.0 {
            market_adjustment *= 1.1;
            adjustments.push("High funding: +10%".to_string());
        }
        
        // Apply signal confidence
        let confidence_adj = signal_confidence;
        
        // === STEP 4: Calculate final position ===
        // Formula: position_usd = equity × kelly × adaptive × market × confidence
        let position_usd = current_equity 
            * kelly_clamped 
            * adaptive_multiplier 
            * market_adjustment 
            * confidence_adj;
        
        // Convert to SOL
        let mut size_sol = position_usd / sol_price;
        
        // === STEP 5: Apply safety limits ===
        let max_position = self.config.trading.max_position_size_sol;
        let min_position = 10.0; // 10 SOL minimum
        
        if size_sol > max_position {
            adjustments.push(format!("Capped: {:.0} -> {:.0} SOL", size_sol, max_position));
            size_sol = max_position;
        }
        
        if size_sol < min_position {
            adjustments.push(format!("Min: {:.0} -> {:.0} SOL", size_sol, min_position));
            size_sol = min_position;
        }

        let size_pct_of_equity = (position_usd / current_equity) * 100.0;

        // === DETAILED LOGGING ===
        info!("╔══════════════════════════════════════════════════════════════════╗");
        info!("║  POSITION SIZING: Kelly Compounding with Adaptive Multiplier     ║");
        info!("╠══════════════════════════════════════════════════════════════════╣");
        info!("║  Equity: ${:.2} ({:+.1}% from start)", current_equity, equity_growth_pct);
        info!("║  Kelly:  {:.1}% (from performance metrics)", kelly_clamped * 100.0);
        info!("║  Adaptive: {:.2}x (from streak)", adaptive_multiplier);
        info!("║  Market:   {:.2}x (basis/funding)", market_adjustment);
        info!("║  Confidence: {:.0}%", confidence_adj * 100.0);
        info!("╠══════════════════════════════════════════════════════════════════╣");
        info!("║  Calculation:");
        info!("║    ${:.2} × {:.1}% × {:.2} × {:.2} × {:.0}% = ${:.2}", 
            current_equity, kelly_clamped * 100.0, adaptive_multiplier, 
            market_adjustment, confidence_adj * 100.0, position_usd);
        info!("║    ${:.2} / ${:.2} = {:.2} SOL", position_usd, sol_price, size_sol);
        info!("╠══════════════════════════════════════════════════════════════════╣");
        info!("║  FINAL: {:.2} SOL ({:.1}% of equity)", size_sol, size_pct_of_equity);
        info!("╚══════════════════════════════════════════════════════════════════╝");

        SizingRecommendation {
            size_sol,
            size_pct_of_equity,
            kelly_fraction: kelly_clamped,
            adaptive_multiplier,
            equity_used: current_equity,
            confidence: signal_confidence,
            adjustments,
        }
    }

    /// Calculate adaptive multiplier based on win/loss streaks
    /// Range: 0.5 (losing streak) to 1.5 (winning streak)
    fn calculate_adaptive_multiplier(&self, metrics: &PerformanceMetrics) -> f64 {
        let streak = metrics.current_streak;
        
        if streak >= 5 {
            // Strong winning streak: increase size
            1.5
        } else if streak >= 3 {
            // Moderate winning streak
            1.25
        } else if streak >= 1 {
            // Small winning streak
            1.1
        } else if streak == 0 {
            // Neutral
            1.0
        } else if streak >= -2 {
            // Small losing streak
            0.9
        } else if streak >= -4 {
            // Moderate losing streak: reduce size
            0.75
        } else {
            // Strong losing streak: reduce significantly
            0.5
        }
    }

    /// Recalculate metrics from performance database
    pub async fn recalculate(&self) {
        let metrics = self.performance_db.get_metrics().await;
        *self.cached_metrics.write().await = Some(metrics.clone());
        
        let adaptive = self.calculate_adaptive_multiplier(&metrics);
        info!("Recalculated sizing: equity=${:.2}, streak={}, adaptive={:.2}x", 
            self.equity_tracker.get_current_equity(), 
            metrics.current_streak,
            adaptive);
    }

    /// Calculate Kelly fraction from metrics
    /// Returns fractional Kelly (quarter-Kelly for safety)
    fn calculate_kelly(&self, metrics: &PerformanceMetrics) -> f64 {
        if metrics.total_trades < 10 {
            return self.bounds.sizing.default_kelly;
        }

        let win_rate = metrics.win_rate;
        let avg_win = metrics.avg_win;
        let avg_loss = metrics.avg_loss.abs();

        if avg_loss == 0.0 {
            return self.bounds.sizing.default_kelly;
        }

        // Kelly criterion: f = (bp - q) / b
        // where b = avg_win/avg_loss, p = win_rate, q = 1 - p
        let b = avg_win / avg_loss;
        let p = win_rate;
        let q = 1.0 - p;

        let full_kelly = (b * p - q) / b;

        // Use quarter-Kelly for safety (full Kelly is too aggressive)
        let quarter_kelly = full_kelly * 0.25;
        
        // Return clamped value
        quarter_kelly.max(0.10).min(0.50)
    }
    
    /// Get current equity from tracker
    pub fn get_current_equity(&self) -> f64 {
        self.equity_tracker.get_current_equity()
    }
    
    /// Get current adaptive multiplier
    pub async fn get_adaptive_multiplier(&self) -> f64 {
        let metrics = self.cached_metrics.read().await.clone();
        if let Some(ref m) = metrics {
            self.calculate_adaptive_multiplier(m)
        } else {
            1.0
        }
    }
}
